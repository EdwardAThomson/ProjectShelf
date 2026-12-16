//! GraphQL client. HTTP sits behind [`Transport`] so tests can replay
//! canned responses.

use crate::error::GithubError;
use crate::model::{Board, BoardRef};
use crate::query::{RateLimit, board_request, parse_board_page};
use crate::token::Token;
use serde_json::Value;
use std::time::Duration;

pub const GRAPHQL_ENDPOINT: &str = "https://api.github.com/graphql";

/// Stop paging after this many pages (10,000 items), as a guard against loops.
const MAX_PAGES: usize = 100;

pub trait Transport {
    /// POST a GraphQL request body and return the parsed JSON response.
    fn post_graphql(&self, body: &Value) -> Result<Value, GithubError>;
}

impl<T: Transport + ?Sized> Transport for &T {
    fn post_graphql(&self, body: &Value) -> Result<Value, GithubError> {
        (**self).post_graphql(body)
    }
}

impl<T: Transport + ?Sized> Transport for Box<T> {
    fn post_graphql(&self, body: &Value) -> Result<Value, GithubError> {
        (**self).post_graphql(body)
    }
}

/// Response headers that matter for diagnosing a token.
#[derive(Debug, Clone, Default)]
pub struct TokenInfo {
    pub login: String,
    /// `X-OAuth-Scopes`: present for classic and OAuth tokens only.
    pub scopes: Option<String>,
}

pub struct HttpTransport {
    agent: ureq::Agent,
    token: Token,
    endpoint: String,
}

impl HttpTransport {
    pub fn new(token: Token) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .try_proxy_from_env(true)
            .user_agent(concat!("ProjectShelf/", env!("CARGO_PKG_VERSION")))
            .build();
        HttpTransport {
            agent,
            token,
            endpoint: GRAPHQL_ENDPOINT.to_string(),
        }
    }

    pub fn token(&self) -> &Token {
        &self.token
    }

    fn send(&self, body: &Value) -> Result<ureq::Response, GithubError> {
        let result = self
            .agent
            .post(&self.endpoint)
            .set("Authorization", &format!("bearer {}", self.token.secret()))
            .set("Content-Type", "application/json")
            .send_string(&body.to_string());
        match result {
            Ok(resp) => Ok(resp),
            Err(ureq::Error::Status(code, resp)) => Err(status_error(code, resp)),
            Err(e) => Err(GithubError::Http(e.to_string())),
        }
    }

    /// Who the token belongs to and, for classic/OAuth tokens, its scopes.
    pub fn token_info(&self) -> Result<TokenInfo, GithubError> {
        let resp = self.send(&serde_json::json!({ "query": "query { viewer { login } }" }))?;
        let scopes = resp.header("x-oauth-scopes").map(str::to_string);
        let json: Value = resp
            .into_json()
            .map_err(|e| GithubError::Decode(e.to_string()))?;
        let login = json
            .pointer("/data/viewer/login")
            .and_then(Value::as_str)
            .ok_or_else(|| GithubError::Decode(json.to_string()))?
            .to_string();
        Ok(TokenInfo { login, scopes })
    }
}

fn status_error(code: u16, resp: ureq::Response) -> GithubError {
    let remaining = resp.header("x-ratelimit-remaining").map(str::to_string);
    let reset = resp.header("x-ratelimit-reset").map(str::to_string);
    let message = resp
        .into_json::<Value>()
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    if (code == 403 || code == 429) && remaining.as_deref() == Some("0") {
        return GithubError::RateLimited {
            reset: reset
                .map(|r| format!("unix time {r}"))
                .unwrap_or_else(|| "an unknown time".into()),
        };
    }
    if code == 401 || code == 403 {
        return GithubError::Auth {
            status: code,
            message,
        };
    }
    GithubError::Http(format!("HTTP {code}: {message}"))
}

impl Transport for HttpTransport {
    fn post_graphql(&self, body: &Value) -> Result<Value, GithubError> {
        self.send(body)?
            .into_json()
            .map_err(|e| GithubError::Decode(e.to_string()))
    }
}

/// The result of a full fetch.
#[derive(Debug, Clone)]
pub struct FetchResult {
    pub board: Board,
    pub pages: usize,
    pub rate_limit: Option<RateLimit>,
    pub warnings: Vec<String>,
}

pub struct GithubClient<T: Transport> {
    transport: T,
}

impl GithubClient<HttpTransport> {
    pub fn with_token(token: Token) -> Self {
        GithubClient::new(HttpTransport::new(token))
    }
}

impl<T: Transport> GithubClient<T> {
    pub fn new(transport: T) -> Self {
        GithubClient { transport }
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// Fetch every item on the board, following pagination.
    pub fn fetch_board(&self, board: &BoardRef) -> Result<FetchResult, GithubError> {
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        let mut after: Option<String> = None;
        let (mut title, mut url, mut rate_limit) = (String::new(), String::new(), None);
        let mut pages = 0;

        loop {
            let resp = self.transport.post_graphql(&board_request(
                &board.owner,
                board.number,
                after.as_deref(),
            ))?;
            let page = parse_board_page(&resp, &board.to_string())?;
            pages += 1;
            if pages == 1 {
                title = page.title;
                url = page.url;
            }
            items.extend(page.items);
            warnings.extend(page.warnings);
            rate_limit = page.rate_limit.or(rate_limit);
            match page.next_cursor {
                Some(cursor) if pages < MAX_PAGES => after = Some(cursor),
                Some(_) => {
                    warnings.push(format!("stopped after {MAX_PAGES} pages"));
                    break;
                }
                None => break,
            }
        }

        Ok(FetchResult {
            board: Board {
                board: board.clone(),
                title,
                url,
                items,
            },
            pages,
            rate_limit,
            warnings,
        })
    }
}
