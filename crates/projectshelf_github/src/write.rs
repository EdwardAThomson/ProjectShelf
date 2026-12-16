//! Changes to the board: an item's Status, the `waiting-on-ed` label, and
//! comments on issues and PRs.
//!
//! Nothing here runs unless the caller has been told it may: the app keeps
//! writes behind a setting and the MCP server behind `--allow-writes`. Each
//! change is applied on GitHub first and then mirrored into the local cache,
//! so the next read shows it without a full sync.
//!
//! Writes need more than reading: a token with the `project` scope (not
//! just `read:project`) to set a Status, and `repo` (or `public_repo`) to
//! label or comment.

use crate::cache::BoardCache;
use crate::client::{GithubClient, Transport};
use crate::error::GithubError;
use crate::model::{BoardItem, BoardRef, ItemKind};
use serde_json::{Value, json};

/// Shown when GitHub refuses a write for lack of scope.
pub const WRITE_SCOPE_HINT: &str = "Changing the board needs a token with the project scope \
(not only read:project), and repo to label or comment. With the gh CLI: \
`gh auth refresh -s project,repo`.";

/// The board's node id and its Status field, which a status change needs.
pub const STATUS_FIELD_QUERY: &str = r#"
query($owner: String!, $number: Int!) {
  repositoryOwner(login: $owner) {
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        id
        field(name: "Status") {
          ... on ProjectV2SingleSelectField { id options { id name } }
        }
      }
    }
  }
}
"#;

pub const SET_STATUS_MUTATION: &str = r#"
mutation($project: ID!, $item: ID!, $field: ID!, $option: String!) {
  updateProjectV2ItemFieldValue(input: {
    projectId: $project, itemId: $item, fieldId: $field,
    value: { singleSelectOptionId: $option }
  }) {
    projectV2Item { id }
  }
}
"#;

/// An issue or PR's node id, and a label's, by repo and number.
pub const CONTENT_QUERY: &str = r#"
query($owner: String!, $name: String!, $number: Int!, $label: String!) {
  repository(owner: $owner, name: $name) {
    issueOrPullRequest(number: $number) {
      __typename
      ... on Issue { id }
      ... on PullRequest { id }
    }
    label(name: $label) { id }
  }
}
"#;

pub const ADD_LABEL_MUTATION: &str = r#"
mutation($subject: ID!, $label: ID!) {
  addLabelsToLabelable(input: { labelableId: $subject, labelIds: [$label] }) { clientMutationId }
}
"#;

pub const REMOVE_LABEL_MUTATION: &str = r#"
mutation($subject: ID!, $label: ID!) {
  removeLabelsFromLabelable(input: { labelableId: $subject, labelIds: [$label] }) { clientMutationId }
}
"#;

pub const ADD_COMMENT_MUTATION: &str = r#"
mutation($subject: ID!, $body: String!) {
  addComment(input: { subjectId: $subject, body: $body }) {
    commentEdge { node { url } }
  }
}
"#;

/// The Status field's ids, from [`GithubClient::status_field`].
#[derive(Debug, Clone, PartialEq)]
pub struct StatusField {
    pub project_id: String,
    pub field_id: String,
    /// `(option id, name)` in board order.
    pub options: Vec<(String, String)>,
}

impl StatusField {
    /// The option matching `name`, case-insensitive.
    pub fn option(&self, name: &str) -> Option<&(String, String)> {
        let name = name.trim();
        self.options
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
    }

    pub fn names(&self) -> Vec<&str> {
        self.options.iter().map(|(_, n)| n.as_str()).collect()
    }
}

/// GraphQL errors as one message, with the scope hint when that's the cause.
fn write_error(resp: &Value) -> Option<GithubError> {
    let errors = resp.get("errors")?.as_array()?;
    if errors.is_empty() {
        return None;
    }
    let msgs: Vec<String> = errors
        .iter()
        .map(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
                .to_string()
        })
        .collect();
    let scope = errors.iter().any(|e| {
        e.get("type").and_then(Value::as_str) == Some("INSUFFICIENT_SCOPES")
            || e.get("type").and_then(Value::as_str) == Some("FORBIDDEN")
    }) || msgs
        .iter()
        .any(|m| m.contains("scope") || m.contains("Resource not accessible"));
    let mut text = msgs.join("; ");
    if scope {
        text.push(' ');
        text.push_str(WRITE_SCOPE_HINT);
    }
    Some(GithubError::GraphQl(text))
}

fn split_repo(repo: &str) -> Result<(&str, &str), GithubError> {
    repo.split_once('/')
        .filter(|(o, n)| !o.is_empty() && !n.is_empty())
        .ok_or_else(|| GithubError::Decode(format!("not an owner/name repo: {repo}")))
}

impl<T: Transport> GithubClient<T> {
    fn post(&self, query: &str, variables: Value) -> Result<Value, GithubError> {
        let resp = self
            .transport()
            .post_graphql(&json!({ "query": query, "variables": variables }))?;
        if let Some(e) = write_error(&resp) {
            return Err(e);
        }
        Ok(resp)
    }

    /// The board's Status field and its options.
    pub fn status_field(&self, board: &BoardRef) -> Result<StatusField, GithubError> {
        let resp = self.post(
            STATUS_FIELD_QUERY,
            json!({ "owner": board.owner, "number": board.number }),
        )?;
        let project = resp
            .pointer("/data/repositoryOwner/projectV2")
            .filter(|v| !v.is_null())
            .ok_or_else(|| GithubError::BoardNotFound(board.to_string()))?;
        let field = project
            .get("field")
            .filter(|f| f.get("id").is_some())
            .ok_or_else(|| {
                GithubError::Decode(format!("board {board} has no single-select Status field"))
            })?;
        let str_at = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Ok(StatusField {
            project_id: str_at(project, "id").unwrap_or_default(),
            field_id: str_at(field, "id").unwrap_or_default(),
            options: field
                .get("options")
                .and_then(Value::as_array)
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| Some((str_at(o, "id")?, str_at(o, "name")?)))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Set a board item's Status. Returns the option name as the board spells it.
    pub fn set_status(
        &self,
        board: &BoardRef,
        item_id: &str,
        status: &str,
    ) -> Result<String, GithubError> {
        let field = self.status_field(board)?;
        let (option_id, name) = field.option(status).cloned().ok_or_else(|| {
            GithubError::Decode(format!(
                "no status called {status:?} on {board}; it has: {}",
                field.names().join(", ")
            ))
        })?;
        self.post(
            SET_STATUS_MUTATION,
            json!({ "project": field.project_id, "item": item_id, "field": field.field_id, "option": option_id }),
        )?;
        Ok(name)
    }

    /// Node ids of an issue/PR and of a label in its repo (`None` if the
    /// repo has no such label).
    fn content_ids(
        &self,
        repo: &str,
        number: i64,
        label: &str,
    ) -> Result<(String, Option<String>), GithubError> {
        let (owner, name) = split_repo(repo)?;
        let resp = self.post(
            CONTENT_QUERY,
            json!({ "owner": owner, "name": name, "number": number, "label": label }),
        )?;
        let subject = resp
            .pointer("/data/repository/issueOrPullRequest/id")
            .and_then(Value::as_str)
            .ok_or_else(|| GithubError::Decode(format!("{repo}#{number} was not found")))?
            .to_string();
        let label_id = resp
            .pointer("/data/repository/label/id")
            .and_then(Value::as_str)
            .map(str::to_string);
        Ok((subject, label_id))
    }

    /// Add or remove a label that already exists in the repo.
    pub fn set_label(
        &self,
        repo: &str,
        number: i64,
        label: &str,
        on: bool,
    ) -> Result<(), GithubError> {
        let (subject, label_id) = self.content_ids(repo, number, label)?;
        let label_id = label_id
            .ok_or_else(|| GithubError::Decode(format!("{repo} has no label called {label:?}")))?;
        let m = if on {
            ADD_LABEL_MUTATION
        } else {
            REMOVE_LABEL_MUTATION
        };
        self.post(m, json!({ "subject": subject, "label": label_id }))?;
        Ok(())
    }

    /// Comment on an issue or PR. Returns the comment's URL.
    pub fn add_comment(&self, repo: &str, number: i64, body: &str) -> Result<String, GithubError> {
        if body.trim().is_empty() {
            return Err(GithubError::Decode("the comment is empty".into()));
        }
        let (subject, _) = self.content_ids(repo, number, "")?;
        let resp = self.post(
            ADD_COMMENT_MUTATION,
            json!({ "subject": subject, "body": body }),
        )?;
        Ok(resp
            .pointer("/data/addComment/commentEdge/node/url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }
}

/// Repo and number of an issue or PR item; drafts and hidden items have none.
fn issue_ref(item: &BoardItem) -> Result<(String, i64), GithubError> {
    match (&item.repository, item.number, item.kind) {
        (Some(r), Some(n), ItemKind::Issue | ItemKind::PullRequest) => Ok((r.clone(), n)),
        _ => Err(GithubError::Decode(format!(
            "{} is not an issue or PR, so it can't be labelled or commented on",
            item.reference()
        ))),
    }
}

/// Set an item's Status on GitHub, then in the cache. Returns the new status.
pub fn apply_status<T: Transport>(
    client: &GithubClient<T>,
    cache: &mut BoardCache,
    board: &BoardRef,
    item: &BoardItem,
    status: &str,
) -> Result<String, GithubError> {
    let name = client.set_status(board, &item.item_id, status)?;
    cache.set_item_status(board, &item.item_id, &name)?;
    Ok(name)
}

/// Add or remove a label on GitHub, then in the cache.
pub fn apply_label<T: Transport>(
    client: &GithubClient<T>,
    cache: &mut BoardCache,
    board: &BoardRef,
    item: &BoardItem,
    label: &str,
    on: bool,
) -> Result<(), GithubError> {
    let (repo, number) = issue_ref(item)?;
    client.set_label(&repo, number, label, on)?;
    let mut labels: Vec<String> = item
        .labels
        .iter()
        .filter(|l| !l.eq_ignore_ascii_case(label))
        .cloned()
        .collect();
    if on {
        labels.push(label.to_string());
    }
    cache.set_item_labels(board, &item.item_id, &labels)?;
    Ok(())
}

/// Comment on an item's issue or PR. Returns the comment's URL.
pub fn apply_comment<T: Transport>(
    client: &GithubClient<T>,
    item: &BoardItem,
    body: &str,
) -> Result<String, GithubError> {
    let (repo, number) = issue_ref(item)?;
    client.add_comment(&repo, number, body)
}

/// Find a cached item by `repo#12`, `owner/repo#12`, a GitHub URL, or its
/// item id.
pub fn find_item<'a>(items: &'a [BoardItem], reference: &str) -> Option<&'a BoardItem> {
    let r = reference.trim().trim_end_matches('/');
    if let Some(i) = items
        .iter()
        .find(|i| i.item_id == r || i.url.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(r)))
    {
        return Some(i);
    }
    let (repo, num) = r.rsplit_once('#')?;
    let num: i64 = num.trim().parse().ok()?;
    let repo = repo.trim();
    items.iter().find(|i| {
        i.number == Some(num)
            && i.repository.as_deref().is_some_and(|full| {
                full.eq_ignore_ascii_case(repo)
                    || full
                        .rsplit('/')
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case(repo))
            })
    })
}
