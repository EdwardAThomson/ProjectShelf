//! The GraphQL query for a board page, and turning its JSON into [`BoardItem`]s.

use crate::error::GithubError;
use crate::model::{BoardItem, ItemKind};
use serde_json::Value;
use std::collections::BTreeMap;

/// Items per page. GitHub's maximum for a connection.
pub const PAGE_SIZE: u32 = 100;

/// One page of a board's items. `repositoryOwner` + `ProjectV2Owner` works
/// for both user- and organization-owned boards.
pub const BOARD_QUERY: &str = r#"
query($owner: String!, $number: Int!, $first: Int!, $after: String) {
  rateLimit { cost remaining resetAt }
  repositoryOwner(login: $owner) {
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        title
        url
        items(first: $first, after: $after) {
          pageInfo { hasNextPage endCursor }
          nodes {
            id
            type
            isArchived
            updatedAt
            fieldValues(first: 30) {
              nodes {
                __typename
                ... on ProjectV2ItemFieldSingleSelectValue { name field { ... on ProjectV2FieldCommon { name } } }
                ... on ProjectV2ItemFieldTextValue { text field { ... on ProjectV2FieldCommon { name } } }
                ... on ProjectV2ItemFieldNumberValue { number field { ... on ProjectV2FieldCommon { name } } }
                ... on ProjectV2ItemFieldDateValue { date field { ... on ProjectV2FieldCommon { name } } }
                ... on ProjectV2ItemFieldIterationValue { title field { ... on ProjectV2FieldCommon { name } } }
              }
            }
            content {
              __typename
              ... on Issue {
                number title issueState: state url updatedAt
                repository { nameWithOwner }
                labels(first: 20) { nodes { name } }
                assignees(first: 10) { nodes { login } }
              }
              ... on PullRequest {
                number title prState: state isDraft url updatedAt
                repository { nameWithOwner }
                labels(first: 20) { nodes { name } }
                assignees(first: 10) { nodes { login } }
              }
              ... on DraftIssue { title updatedAt }
            }
          }
        }
      }
    }
  }
}
"#;

/// Request body for one page.
pub fn board_request(owner: &str, number: u32, after: Option<&str>) -> Value {
    serde_json::json!({
        "query": BOARD_QUERY,
        "variables": { "owner": owner, "number": number, "first": PAGE_SIZE, "after": after },
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct RateLimit {
    pub cost: i64,
    pub remaining: i64,
    pub reset_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardPage {
    pub title: String,
    pub url: String,
    pub items: Vec<BoardItem>,
    pub next_cursor: Option<String>,
    pub rate_limit: Option<RateLimit>,
    /// GraphQL errors that came with usable data (e.g. items the token can't see).
    pub warnings: Vec<String>,
}

fn error_messages(resp: &Value) -> Vec<String> {
    resp.get("errors")
        .and_then(Value::as_array)
        .map(|errs| {
            errs.iter()
                .map(|e| {
                    let msg = e
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error");
                    match e.get("type").and_then(Value::as_str) {
                        Some(t) => format!("{t}: {msg}"),
                        None => msg.to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Parse one GraphQL response. `board` is only used in error messages.
pub fn parse_board_page(resp: &Value, board: &str) -> Result<BoardPage, GithubError> {
    let errors = error_messages(resp);
    let project = resp
        .pointer("/data/repositoryOwner/projectV2")
        .filter(|v| !v.is_null());
    let Some(project) = project else {
        // No usable data. Distinguish "can't see it" from other failures.
        let not_found = errors.is_empty()
            || errors.iter().any(|e| {
                e.starts_with("NOT_FOUND")
                    || e.starts_with("FORBIDDEN")
                    || e.contains("Could not resolve")
            });
        return Err(if not_found {
            GithubError::BoardNotFound(board.to_string())
        } else {
            GithubError::GraphQl(errors.join("; "))
        });
    };

    let str_at = |v: &Value, p: &str| v.pointer(p).and_then(Value::as_str).map(str::to_string);

    let items_conn = project
        .get("items")
        .ok_or_else(|| GithubError::Decode("projectV2.items missing".into()))?;
    let nodes = items_conn
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| GithubError::Decode("projectV2.items.nodes missing".into()))?;

    let items = nodes
        .iter()
        .filter(|n| !n.is_null())
        .map(parse_item)
        .collect::<Result<_, _>>()?;

    let has_next = items_conn
        .pointer("/pageInfo/hasNextPage")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let next_cursor = if has_next {
        str_at(items_conn, "/pageInfo/endCursor")
    } else {
        None
    };

    let rate_limit = resp
        .pointer("/data/rateLimit")
        .filter(|v| !v.is_null())
        .map(|r| RateLimit {
            cost: r.get("cost").and_then(Value::as_i64).unwrap_or(0),
            remaining: r.get("remaining").and_then(Value::as_i64).unwrap_or(0),
            reset_at: str_at(r, "/resetAt").unwrap_or_default(),
        });

    Ok(BoardPage {
        title: str_at(project, "/title").unwrap_or_default(),
        url: str_at(project, "/url").unwrap_or_default(),
        items,
        next_cursor,
        rate_limit,
        warnings: errors,
    })
}

fn names(v: Option<&Value>, key: &str) -> Vec<String> {
    v.and_then(|c| c.get("nodes"))
        .and_then(Value::as_array)
        .map(|ns| {
            ns.iter()
                .filter_map(|n| n.get(key).and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_item(node: &Value) -> Result<BoardItem, GithubError> {
    let item_id = node
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| GithubError::Decode("item without id".into()))?
        .to_string();

    let content = node.get("content").filter(|c| !c.is_null());
    let kind = match content
        .and_then(|c| c.get("__typename"))
        .and_then(Value::as_str)
    {
        Some("Issue") => ItemKind::Issue,
        Some("PullRequest") => ItemKind::PullRequest,
        Some("DraftIssue") => ItemKind::DraftIssue,
        _ => ItemKind::parse(
            node.get("type")
                .and_then(Value::as_str)
                .unwrap_or("REDACTED"),
        ),
    };
    // Content can be null even when `type` says ISSUE (no access): treat as redacted.
    let kind = if content.is_none() {
        ItemKind::Redacted
    } else {
        kind
    };

    let c_str = |key: &str| {
        content
            .and_then(|c| c.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    };

    let mut status = None;
    let mut fields = BTreeMap::new();
    let field_nodes = node
        .pointer("/fieldValues/nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for fv in &field_nodes {
        let Some(field_name) = fv.pointer("/field/name").and_then(Value::as_str) else {
            continue;
        };
        let value = ["name", "text", "date", "title"]
            .iter()
            .find_map(|k| fv.get(*k).and_then(Value::as_str).map(str::to_string))
            .or_else(|| {
                fv.get("number")
                    .and_then(Value::as_f64)
                    .map(|n| n.to_string())
            });
        let Some(value) = value else { continue };
        if field_name.eq_ignore_ascii_case("Status") {
            status = Some(value);
        } else if !field_name.eq_ignore_ascii_case("Title") {
            fields.insert(field_name.to_string(), value);
        }
    }

    let title = c_str("title")
        .or_else(|| fields.get("Title").cloned())
        .unwrap_or_else(|| "(hidden item)".to_string());

    Ok(BoardItem {
        item_id,
        kind,
        number: content
            .and_then(|c| c.get("number"))
            .and_then(Value::as_i64),
        title,
        // `state` is aliased per type: GraphQL forbids one field name with two enum types.
        state: c_str("issueState").or_else(|| c_str("prState")),
        is_draft: content
            .and_then(|c| c.get("isDraft"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        url: c_str("url"),
        repository: content
            .and_then(|c| c.pointer("/repository/nameWithOwner"))
            .and_then(Value::as_str)
            .map(str::to_string),
        status,
        labels: names(content.and_then(|c| c.get("labels")), "name"),
        assignees: names(content.and_then(|c| c.get("assignees")), "login"),
        fields,
        updated_at: c_str("updatedAt").or_else(|| {
            node.get("updatedAt")
                .and_then(Value::as_str)
                .map(str::to_string)
        }),
        archived: node
            .get("isArchived")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}
