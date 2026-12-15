use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// Identifies a Projects (v2) board: its owner's login and its number.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BoardRef {
    pub owner: String,
    pub number: u32,
}

/// The Octonion HQ board, used when no other board is configured.
pub const DEFAULT_BOARD: &str = "EdwardAThomson/1";

impl BoardRef {
    pub fn new(owner: impl Into<String>, number: u32) -> Self {
        BoardRef {
            owner: owner.into(),
            number,
        }
    }

    /// `$PROJECTSHELF_BOARD` if set (as `owner/number`), else [`DEFAULT_BOARD`].
    pub fn from_env_or_default() -> Result<Self, String> {
        match std::env::var("PROJECTSHELF_BOARD") {
            Ok(v) if !v.trim().is_empty() => v.parse(),
            _ => DEFAULT_BOARD.parse(),
        }
    }

    /// Key used in the cache tables.
    pub fn key(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for BoardRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.number)
    }
}

impl FromStr for BoardRef {
    type Err = String;

    /// Accepts `owner/number` or a board URL such as
    /// `https://github.com/users/owner/projects/1`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim().trim_end_matches('/');
        let bad = || format!("expected a board as owner/number, got {s:?}");
        let parts: Vec<&str> = s.split('/').collect();
        if let Some(i) = parts.iter().position(|p| *p == "projects") {
            if i >= 1 && i + 1 < parts.len() {
                let owner = parts[i - 1];
                let number = parts[i + 1].parse().map_err(|_| bad())?;
                return Ok(BoardRef::new(owner, number));
            }
            return Err(bad());
        }
        match parts.as_slice() {
            [owner, number] if !owner.is_empty() => {
                Ok(BoardRef::new(*owner, number.parse().map_err(|_| bad())?))
            }
            _ => Err(bad()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Issue,
    PullRequest,
    DraftIssue,
    /// The token can't see the item (usually an item in a private repo).
    Redacted,
}

impl ItemKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemKind::Issue => "issue",
            ItemKind::PullRequest => "pull_request",
            ItemKind::DraftIssue => "draft_issue",
            ItemKind::Redacted => "redacted",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "issue" | "ISSUE" | "Issue" => ItemKind::Issue,
            "pull_request" | "PULL_REQUEST" | "PullRequest" => ItemKind::PullRequest,
            "draft_issue" | "DRAFT_ISSUE" | "DraftIssue" => ItemKind::DraftIssue,
            _ => ItemKind::Redacted,
        }
    }
}

/// One item on a board, flattened from GraphQL.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardItem {
    /// The project item's node id (stable across syncs).
    pub item_id: String,
    pub kind: ItemKind,
    pub number: Option<i64>,
    pub title: String,
    /// `OPEN`, `CLOSED` or `MERGED`; `None` for drafts and redacted items.
    pub state: Option<String>,
    pub is_draft: bool,
    pub url: Option<String>,
    /// `owner/name` as GitHub spells it.
    pub repository: Option<String>,
    /// The board's "Status" single-select value.
    pub status: Option<String>,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    /// Every other custom field value, by field name.
    pub fields: BTreeMap<String, String>,
    pub updated_at: Option<String>,
    pub archived: bool,
}

impl BoardItem {
    /// Open issue/PR or draft (drafts have no state and count as open).
    pub fn is_open(&self) -> bool {
        match self.state.as_deref() {
            Some(s) => s.eq_ignore_ascii_case("OPEN"),
            None => self.kind == ItemKind::DraftIssue,
        }
    }

    pub fn has_label(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l.eq_ignore_ascii_case(label))
    }

    /// True if the item belongs to the repo at `github_url`
    /// (as stored on a ProjectShelf `Project`).
    pub fn in_repo(&self, github_url: &str) -> bool {
        match (&self.repository, repo_slug_from_url(github_url)) {
            (Some(repo), Some(slug)) => repo.eq_ignore_ascii_case(&slug),
            _ => false,
        }
    }

    /// `repo#12` style reference, or the kind for drafts.
    pub fn reference(&self) -> String {
        match (&self.repository, self.number) {
            (Some(repo), Some(n)) => {
                let short = repo.rsplit('/').next().unwrap_or(repo);
                format!("{short}#{n}")
            }
            _ => self.kind.as_str().replace('_', " "),
        }
    }
}

/// A board and all its items, as fetched.
#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    pub board: BoardRef,
    pub title: String,
    pub url: String,
    pub items: Vec<BoardItem>,
}

/// `https://github.com/Owner/Repo(.git)` → `Owner/Repo`.
pub fn repo_slug_from_url(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://github.com/")
        .or_else(|| url.trim().strip_prefix("http://github.com/"))
        .or_else(|| url.trim().strip_prefix("git@github.com:"))?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let owner = parts.next().filter(|s| !s.is_empty())?;
    let repo = parts.next().filter(|s| !s.is_empty())?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    Some(format!("{owner}/{repo}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_board_refs() {
        assert_eq!(
            "EdwardAThomson/1".parse(),
            Ok(BoardRef::new("EdwardAThomson", 1))
        );
        assert_eq!(
            "https://github.com/users/EdwardAThomson/projects/1/views/2".parse(),
            Ok(BoardRef::new("EdwardAThomson", 1))
        );
        assert_eq!(
            "https://github.com/orgs/acme/projects/7".parse(),
            Ok(BoardRef::new("acme", 7))
        );
        assert!("EdwardAThomson".parse::<BoardRef>().is_err());
        assert!("a/b/c".parse::<BoardRef>().is_err());
        assert!("a/x".parse::<BoardRef>().is_err());
    }

    #[test]
    fn repo_slugs() {
        assert_eq!(
            repo_slug_from_url("https://github.com/A/b"),
            Some("A/b".into())
        );
        assert_eq!(
            repo_slug_from_url("https://github.com/A/b.git/"),
            Some("A/b".into())
        );
        assert_eq!(
            repo_slug_from_url("git@github.com:A/b.git"),
            Some("A/b".into())
        );
        assert_eq!(repo_slug_from_url("https://gitlab.com/A/b"), None);
        assert_eq!(repo_slug_from_url("https://github.com/A"), None);
    }
}
