use projectshelf_github::query::parse_board_page;
use projectshelf_github::{
    Board, BoardCache, BoardRef, GithubClient, GithubError, ItemKind, Transport, sync_board,
};
use serde_json::Value;
use std::cell::RefCell;

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Replays canned responses and records the `after` cursor of each request.
struct Replay {
    responses: RefCell<Vec<Value>>,
    cursors: RefCell<Vec<Option<String>>>,
}

impl Replay {
    fn new(names: &[&str]) -> Self {
        Replay {
            responses: RefCell::new(names.iter().rev().map(|n| fixture(n)).collect()),
            cursors: RefCell::new(Vec::new()),
        }
    }
}

impl Transport for Replay {
    fn post_graphql(&self, body: &Value) -> Result<Value, GithubError> {
        assert_eq!(body["variables"]["owner"], "EdwardAThomson");
        assert_eq!(body["variables"]["number"], 1);
        self.cursors
            .borrow_mut()
            .push(body["variables"]["after"].as_str().map(str::to_string));
        Ok(self
            .responses
            .borrow_mut()
            .pop()
            .expect("unexpected extra request"))
    }
}

fn hq() -> BoardRef {
    BoardRef::new("EdwardAThomson", 1)
}

fn fetch_two_pages() -> (Board, Vec<String>, Vec<Option<String>>) {
    let client = GithubClient::new(Replay::new(&["board_page1.json", "board_page2.json"]));
    let r = client.fetch_board(&hq()).unwrap();
    assert_eq!(r.pages, 2);
    let cursors = client.transport().cursors.borrow().clone();
    (r.board, r.warnings, cursors)
}

#[test]
fn follows_pagination() {
    let (board, warnings, cursors) = fetch_two_pages();
    assert_eq!(cursors, vec![None, Some("Y3Vyc29yOjI=".to_string())]);
    assert_eq!(board.title, "Octonion HQ");
    assert_eq!(
        board.url,
        "https://github.com/users/EdwardAThomson/projects/1"
    );
    // The null node is skipped.
    assert_eq!(board.items.len(), 5);
    // Partial-data errors are kept as warnings, not failures.
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("FORBIDDEN"));
}

#[test]
fn flattens_issue_fields() {
    let (board, _, _) = fetch_two_pages();
    let issue = &board.items[0];
    assert_eq!(issue.kind, ItemKind::Issue);
    assert_eq!(issue.number, Some(2));
    assert_eq!(issue.status.as_deref(), Some("In progress"));
    assert_eq!(
        issue.repository.as_deref(),
        Some("EdwardAThomson/ProjectShelf")
    );
    assert_eq!(issue.labels, vec!["area:projectshelf"]);
    assert_eq!(issue.assignees, vec!["EdwardAThomson"]);
    assert_eq!(
        issue.fields.get("Target").map(String::as_str),
        Some("2026-12-20")
    );
    assert!(
        !issue.fields.contains_key("Title"),
        "Title duplicates the issue title"
    );
    assert!(issue.is_open());
    assert!(issue.in_repo("https://github.com/edwardathomson/projectshelf"));
    assert_eq!(issue.reference(), "ProjectShelf#2");
}

#[test]
fn flattens_prs_drafts_and_hidden_items() {
    let (board, _, _) = fetch_two_pages();
    let pr = &board.items[1];
    assert_eq!(pr.kind, ItemKind::PullRequest);
    assert!(pr.is_draft);
    assert!(pr.has_label("Waiting-On-Ed"));
    assert_eq!(pr.fields.get("Estimate").map(String::as_str), Some("3"));

    let draft = &board.items[2];
    assert_eq!(draft.kind, ItemKind::DraftIssue);
    assert_eq!(draft.title, "Think about Steam tags");
    assert!(draft.is_open());
    assert_eq!(draft.status, None);

    let closed = &board.items[3];
    assert!(!closed.is_open());
    assert!(closed.archived);

    let hidden = &board.items[4];
    assert_eq!(hidden.kind, ItemKind::Redacted);
    assert_eq!(hidden.title, "(hidden item)");
    assert_eq!(hidden.status.as_deref(), Some("Ready"));
}

#[test]
fn missing_board_is_board_not_found() {
    let r = parse_board_page(&fixture("board_not_found.json"), "EdwardAThomson/99");
    match r {
        Err(e @ GithubError::BoardNotFound(_)) => {
            let msg = e.to_string();
            assert!(msg.contains("EdwardAThomson/99"));
            assert!(msg.contains("read:project"), "hint about token type: {msg}");
        }
        other => panic!("expected BoardNotFound, got {other:?}"),
    }
}

#[test]
fn other_errors_are_graphql_errors() {
    let r = parse_board_page(&fixture("graphql_error.json"), "x/1");
    assert!(matches!(r, Err(GithubError::GraphQl(m)) if m.contains("bogus")));
}

#[test]
fn sync_caches_and_replaces() {
    let mut cache = BoardCache::in_memory().unwrap();
    let client = GithubClient::new(Replay::new(&["board_page1.json", "board_page2.json"]));
    let summary = sync_board(&client, &mut cache, &hq()).unwrap();
    assert_eq!(summary.item_count, 5);
    assert_eq!(summary.rate_limit.unwrap().remaining, 4998);

    let (fetched, _, _) = fetch_two_pages();
    let cached = cache.items(&hq()).unwrap();
    assert_eq!(
        cached, fetched.items,
        "cache round-trips every field, in board order"
    );

    let meta = cache.meta(&hq()).unwrap().unwrap();
    assert_eq!(meta.title, "Octonion HQ");
    assert_eq!(meta.item_count, 5);

    let ps = cache.items_for_repo("edwardathomson/PROJECTSHELF").unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!(ps[0].number, Some(2));

    // A later sync with fewer items drops the ones that left the board.
    let mut smaller = fetched.clone();
    smaller.items.truncate(2);
    cache.replace_board(&smaller, 123).unwrap();
    assert_eq!(cache.items(&hq()).unwrap().len(), 2);
    assert_eq!(cache.meta(&hq()).unwrap().unwrap().synced_at, 123);

    // Other boards are untouched.
    assert!(
        cache
            .items(&BoardRef::new("someone", 2))
            .unwrap()
            .is_empty()
    );
    assert!(cache.meta(&BoardRef::new("someone", 2)).unwrap().is_none());
}

#[test]
fn query_names_every_field_the_parser_reads() {
    let q = projectshelf_github::query::BOARD_QUERY;
    for needle in [
        "repositoryOwner",
        "ProjectV2Owner",
        "projectV2(number: $number)",
        "pageInfo",
        "endCursor",
        "isArchived",
        "nameWithOwner",
        "isDraft",
        "ProjectV2ItemFieldSingleSelectValue",
        "rateLimit",
    ] {
        assert!(q.contains(needle), "query lacks {needle}");
    }
}
