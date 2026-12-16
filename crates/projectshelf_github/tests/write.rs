//! Board writes against a fake GitHub that answers by query and records
//! every request.

use projectshelf_github::{
    ADD_COMMENT_MUTATION, ADD_LABEL_MUTATION, Board, BoardCache, BoardItem, BoardRef,
    CONTENT_QUERY, GithubClient, GithubError, ItemKind, REMOVE_LABEL_MUTATION, SET_STATUS_MUTATION,
    STATUS_FIELD_QUERY, Transport, apply_comment, apply_label, apply_status, find_item,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Default)]
struct FakeGithub {
    sent: RefCell<Vec<Value>>,
    /// Answer every request with these GraphQL errors instead.
    errors: Option<Value>,
}

impl Transport for FakeGithub {
    fn post_graphql(&self, body: &Value) -> Result<Value, GithubError> {
        self.sent.borrow_mut().push(body.clone());
        if let Some(e) = &self.errors {
            return Ok(json!({ "data": null, "errors": e }));
        }
        let q = body["query"].as_str().unwrap();
        Ok(if q == STATUS_FIELD_QUERY {
            json!({ "data": { "repositoryOwner": { "projectV2": {
                "id": "PVT_board",
                "field": { "id": "PVTSSF_status", "options": [
                    { "id": "o1", "name": "Backlog" }, { "id": "o2", "name": "Ready" },
                    { "id": "o3", "name": "In progress" }, { "id": "o4", "name": "In review" },
                    { "id": "o5", "name": "Done" }
                ] }
            } } } })
        } else if q == CONTENT_QUERY {
            let label = body["variables"]["label"].as_str().unwrap();
            json!({ "data": { "repository": {
                "issueOrPullRequest": { "__typename": "Issue", "id": "I_issue" },
                "label": if label == "waiting-on-ed" { json!({ "id": "LA_waiting" }) } else { Value::Null }
            } } })
        } else if q == SET_STATUS_MUTATION {
            json!({ "data": { "updateProjectV2ItemFieldValue": { "projectV2Item": { "id": "PVTI_1" } } } })
        } else if q == ADD_LABEL_MUTATION || q == REMOVE_LABEL_MUTATION {
            json!({ "data": { "x": { "clientMutationId": null } } })
        } else if q == ADD_COMMENT_MUTATION {
            json!({ "data": { "addComment": { "commentEdge": { "node": {
                "url": "https://github.com/EdwardAThomson/ProjectShelf/issues/10#issuecomment-1"
            } } } } })
        } else {
            panic!("unexpected query: {q}")
        })
    }
}

fn board() -> BoardRef {
    "EdwardAThomson/1".parse().unwrap()
}

fn item() -> BoardItem {
    BoardItem {
        item_id: "PVTI_1".into(),
        kind: ItemKind::Issue,
        number: Some(10),
        title: "[ProjectShelf] Writes".into(),
        state: Some("OPEN".into()),
        is_draft: false,
        url: Some("https://github.com/EdwardAThomson/ProjectShelf/issues/10".into()),
        repository: Some("EdwardAThomson/ProjectShelf".into()),
        status: Some("Ready".into()),
        labels: vec!["area:projectshelf".into()],
        assignees: vec![],
        fields: BTreeMap::new(),
        updated_at: None,
        archived: false,
    }
}

fn cache_with_item() -> BoardCache {
    let mut cache = BoardCache::in_memory().unwrap();
    cache
        .replace_board(
            &Board {
                board: board(),
                title: "HQ".into(),
                url: String::new(),
                items: vec![item()],
            },
            1,
        )
        .unwrap();
    cache
}

#[test]
fn status_change_sends_option_id_and_updates_cache() {
    let client = GithubClient::new(FakeGithub::default());
    let mut cache = cache_with_item();
    let name = apply_status(&client, &mut cache, &board(), &item(), "in REVIEW").unwrap();
    assert_eq!(name, "In review");

    let sent = client.transport().sent.borrow();
    assert_eq!(sent.len(), 2);
    let vars = &sent[1]["variables"];
    assert_eq!(sent[1]["query"], SET_STATUS_MUTATION);
    assert_eq!(vars["project"], "PVT_board");
    assert_eq!(vars["item"], "PVTI_1");
    assert_eq!(vars["field"], "PVTSSF_status");
    assert_eq!(vars["option"], "o4");

    assert_eq!(
        cache.items(&board()).unwrap()[0].status.as_deref(),
        Some("In review")
    );
}

#[test]
fn unknown_status_is_refused_before_any_write() {
    let client = GithubClient::new(FakeGithub::default());
    let mut cache = cache_with_item();
    let err = apply_status(&client, &mut cache, &board(), &item(), "Shipped").unwrap_err();
    assert!(err.to_string().contains("In progress"), "{err}");
    let sent = client.transport().sent.borrow();
    assert!(sent.iter().all(|b| b["query"] != SET_STATUS_MUTATION));
    assert_eq!(
        cache.items(&board()).unwrap()[0].status.as_deref(),
        Some("Ready")
    );
}

#[test]
fn waiting_label_on_and_off() {
    let client = GithubClient::new(FakeGithub::default());
    let mut cache = cache_with_item();
    apply_label(
        &client,
        &mut cache,
        &board(),
        &item(),
        "waiting-on-ed",
        true,
    )
    .unwrap();
    let cached = cache.items(&board()).unwrap().remove(0);
    assert!(cached.has_label("waiting-on-ed"));
    assert!(cached.has_label("area:projectshelf"));
    {
        let sent = client.transport().sent.borrow();
        let last = sent.last().unwrap();
        assert_eq!(last["query"], ADD_LABEL_MUTATION);
        assert_eq!(
            last["variables"],
            json!({ "subject": "I_issue", "label": "LA_waiting" })
        );
    }

    apply_label(
        &client,
        &mut cache,
        &board(),
        &cached,
        "waiting-on-ed",
        false,
    )
    .unwrap();
    let cached = cache.items(&board()).unwrap().remove(0);
    assert!(!cached.has_label("waiting-on-ed"));
    assert_eq!(
        client.transport().sent.borrow().last().unwrap()["query"],
        REMOVE_LABEL_MUTATION
    );
}

#[test]
fn missing_label_is_an_error() {
    let client = GithubClient::new(FakeGithub::default());
    let mut cache = cache_with_item();
    let err = apply_label(&client, &mut cache, &board(), &item(), "nope", true).unwrap_err();
    assert!(err.to_string().contains("no label"), "{err}");
}

#[test]
fn comment_returns_url_and_refuses_drafts_and_empty() {
    let client = GithubClient::new(FakeGithub::default());
    let url = apply_comment(&client, &item(), "Done in PR #11").unwrap();
    assert!(url.ends_with("#issuecomment-1"));
    let last = client.transport().sent.borrow().last().unwrap().clone();
    assert_eq!(last["variables"]["body"], "Done in PR #11");

    assert!(apply_comment(&client, &item(), "   ").is_err());
    let mut draft = item();
    draft.kind = ItemKind::DraftIssue;
    draft.repository = None;
    draft.number = None;
    assert!(apply_comment(&client, &draft, "hi").is_err());
}

#[test]
fn scope_errors_carry_the_hint() {
    let client = GithubClient::new(FakeGithub {
        errors: Some(
            json!([{ "type": "INSUFFICIENT_SCOPES", "message": "Your token has not been granted the required scopes" }]),
        ),
        ..Default::default()
    });
    let mut cache = cache_with_item();
    let err = apply_status(&client, &mut cache, &board(), &item(), "Done").unwrap_err();
    assert!(
        err.to_string().contains("gh auth refresh -s project"),
        "{err}"
    );
}

#[test]
fn find_item_by_reference() {
    let mut other = item();
    other.item_id = "PVTI_2".into();
    other.number = Some(35);
    other.repository = Some("EdwardAThomson/octonion-software".into());
    let items = vec![item(), other];
    assert_eq!(
        find_item(&items, "ProjectShelf#10").unwrap().item_id,
        "PVTI_1"
    );
    assert_eq!(
        find_item(&items, "edwardathomson/octonion-software#35")
            .unwrap()
            .item_id,
        "PVTI_2"
    );
    assert_eq!(
        find_item(
            &items,
            "https://github.com/EdwardAThomson/ProjectShelf/issues/10"
        )
        .unwrap()
        .item_id,
        "PVTI_1"
    );
    assert_eq!(find_item(&items, "PVTI_2").unwrap().number, Some(35));
    assert!(find_item(&items, "ProjectShelf#99").is_none());
    assert!(find_item(&items, "nonsense").is_none());
}
