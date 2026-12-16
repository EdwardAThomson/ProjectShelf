//! Drives the server the way an MCP client does, over a seeded temporary
//! database. No network: `allow_network` is off.

use projectshelf_core::{Database, HealthChecks, IconKind, Project, TaskProgress};
use projectshelf_github::{Board, BoardCache, BoardItem, BoardRef, ItemKind, now_unix};
use projectshelf_mcp::{PROTOCOL_VERSIONS, Server, tools::Store};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    // No "shelf" in the name: list_projects also matches on path.
    let dir = std::env::temp_dir().join(format!(
        "psmcp-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn item(n: i64, repo: &str, title: &str, status: &str, state: &str, labels: &[&str]) -> BoardItem {
    BoardItem {
        item_id: format!("PVTI_{repo}_{n}"),
        kind: ItemKind::Issue,
        number: Some(n),
        title: title.into(),
        state: Some(state.into()),
        is_draft: false,
        url: Some(format!("https://github.com/{repo}/issues/{n}")),
        repository: Some(repo.into()),
        status: Some(status.into()),
        labels: labels.iter().map(|l| l.to_string()).collect(),
        assignees: vec![],
        fields: BTreeMap::new(),
        updated_at: None,
        archived: false,
    }
}

fn project(dir: &std::path::Path, name: &str, repo: Option<&str>) -> Project {
    let path = dir.join(name);
    std::fs::create_dir_all(&path).unwrap();
    Project {
        project_id: format!("id-{name}"),
        name: name.into(),
        path: path.to_string_lossy().into_owned(),
        icon_kind: IconKind::Rust,
        last_seen: now_unix(),
        last_commit_ts: Some(now_unix() - 3600),
        last_fs_activity_ts: None,
        dirty: false,
        branch: Some("main".into()),
        primary_language: Some("Rust".into()),
        github_url: repo.map(|r| format!("https://github.com/{r}")),
        health: HealthChecks {
            has_readme: true,
            ..Default::default()
        },
        tasks: TaskProgress::default(),
    }
}

/// A server over: two projects (one with a ROADMAP.md, one without a
/// repo) and a board with items in two repos.
fn server(synced: bool) -> Server {
    let dir = temp_dir("srv");
    let db_path = dir.join("projman.sqlite");
    let db = Database::open_at(&db_path).unwrap();
    let shelf = project(&dir, "ProjectShelf", Some("EdwardAThomson/ProjectShelf"));
    std::fs::write(
        PathBuf::from(&shelf.path).join("ROADMAP.md"),
        "# ProjectShelf\n\nA shelf for projects.\n\n## Now\n- [x] Board view\n- [ ] MCP server\n",
    )
    .unwrap();
    db.upsert_project(&shelf).unwrap();
    db.upsert_project(&project(&dir, "scratch", None)).unwrap();

    let mut cache = BoardCache::open(&db_path).unwrap();
    let board = projectshelf_github::DEFAULT_BOARD
        .parse::<BoardRef>()
        .unwrap();
    if synced {
        cache
            .replace_board(
                &Board {
                    board: board.clone(),
                    title: "Octonion HQ".into(),
                    url: "https://github.com/users/EdwardAThomson/projects/1".into(),
                    items: vec![
                        item(
                            8,
                            "EdwardAThomson/ProjectShelf",
                            "[ProjectShelf] MCP server",
                            "In progress",
                            "OPEN",
                            &["area:projectshelf"],
                        ),
                        item(
                            9,
                            "EdwardAThomson/ProjectShelf",
                            "[ProjectShelf] Test the token",
                            "Ready",
                            "OPEN",
                            &["waiting-on-ed"],
                        ),
                        item(
                            2,
                            "EdwardAThomson/ProjectShelf",
                            "[ProjectShelf] GitHub crate",
                            "Done",
                            "CLOSED",
                            &[],
                        ),
                        item(
                            35,
                            "EdwardAThomson/octonion-software",
                            "[Site] Contact form",
                            "Backlog",
                            "OPEN",
                            &[],
                        ),
                    ],
                },
                now_unix() - 60,
            )
            .unwrap();
    }
    Server::new(Store {
        db,
        cache,
        board,
        allow_network: false,
    })
}

fn rpc(server: &mut Server, id: i64, method: &str, params: Value) -> Value {
    server
        .handle(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
        .expect("requests get a response")
}

/// Call a tool and parse its text content back into JSON.
fn call(server: &mut Server, name: &str, args: Value) -> (bool, Value) {
    let r = rpc(
        server,
        99,
        "tools/call",
        json!({ "name": name, "arguments": args }),
    );
    let result = &r["result"];
    let text = result["content"][0]["text"].as_str().unwrap();
    let is_error = result["isError"].as_bool().unwrap();
    let body = serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.into()));
    (is_error, body)
}

#[test]
fn initialize_negotiates_version() {
    let mut s = server(true);
    let r = rpc(
        &mut s,
        1,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }),
    );
    assert_eq!(r["id"], 1);
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r["result"]["serverInfo"]["name"], "projectshelf");
    assert!(r["result"]["capabilities"]["tools"].is_object());

    // An unknown version gets our newest.
    let r = rpc(
        &mut s,
        2,
        "initialize",
        json!({ "protocolVersion": "1999-01-01" }),
    );
    assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
}

#[test]
fn notifications_get_no_reply() {
    let mut s = server(true);
    assert!(
        s.handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none()
    );
}

#[test]
fn unknown_method_and_tool_are_errors() {
    let mut s = server(true);
    assert_eq!(rpc(&mut s, 3, "nope", json!({}))["error"]["code"], -32601);
    let r = rpc(
        &mut s,
        4,
        "tools/call",
        json!({ "name": "delete_everything" }),
    );
    assert_eq!(r["error"]["code"], -32602);
}

#[test]
fn tools_are_listed_and_read_only() {
    let mut s = server(true);
    let r = rpc(&mut s, 5, "tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in [
        "board_summary",
        "list_board_items",
        "waiting_on_ed",
        "list_projects",
        "get_project",
        "sync_board",
    ] {
        assert!(names.contains(&n), "missing {n}");
    }
    for t in tools {
        assert_eq!(t["annotations"]["readOnlyHint"], true, "{}", t["name"]);
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
    }
}

#[test]
fn board_summary_counts_open_and_waiting() {
    let mut s = server(true);
    let (err, v) = call(&mut s, "board_summary", json!({}));
    assert!(!err);
    assert_eq!(v["board"], "Octonion HQ");
    assert_eq!(v["open_items"], 3);
    assert_eq!(v["waiting_on_ed"], 1);
    assert!(v.get("note").is_none(), "fresh data is not stale");
    assert_eq!(v["repos"][0]["repo"], "EdwardAThomson/ProjectShelf");
    assert_eq!(v["repos"][0]["open"], 2);
}

#[test]
fn board_summary_before_any_sync() {
    let mut s = server(false);
    let (err, v) = call(&mut s, "board_summary", json!({}));
    assert!(!err);
    assert_eq!(v["synced"], false);
}

#[test]
fn list_board_items_filters() {
    let mut s = server(true);
    let (_, v) = call(
        &mut s,
        "list_board_items",
        json!({ "repo": "projectshelf" }),
    );
    assert_eq!(v["total"], 2, "done items are hidden by default");
    let (_, v) = call(
        &mut s,
        "list_board_items",
        json!({ "repo": "ProjectShelf", "include_done": true }),
    );
    assert_eq!(v["total"], 3);
    let (_, v) = call(&mut s, "list_board_items", json!({ "status": "backlog" }));
    assert_eq!(v["total"], 1);
    assert_eq!(v["groups"][0]["items"][0]["ref"], "octonion-software#35");
    let (_, v) = call(&mut s, "list_board_items", json!({ "limit": 1 }));
    assert!(v["truncated"].is_string());
}

#[test]
fn waiting_on_ed_lists_only_labelled_open_items() {
    let mut s = server(true);
    let (_, v) = call(&mut s, "waiting_on_ed", json!({}));
    assert_eq!(v["total"], 1);
    assert_eq!(
        v["repos"][0]["items"][0]["title"],
        "[ProjectShelf] Test the token"
    );
}

#[test]
fn projects_list_and_detail() {
    let mut s = server(true);
    let (_, v) = call(&mut s, "list_projects", json!({}));
    assert_eq!(v["count"], 2);
    let (_, v) = call(&mut s, "list_projects", json!({ "query": "shelf" }));
    assert_eq!(v["count"], 1);
    let p = &v["projects"][0];
    assert_eq!(p["repo"], "EdwardAThomson/ProjectShelf");
    assert_eq!(p["open_board_items"], 2);
    // Roadmap progress comes from the board's issues when there are any.
    assert_eq!(p["roadmap"]["source"], "issues on the board");
    assert_eq!(p["roadmap"]["done"], 1);
    assert_eq!(p["roadmap"]["total"], 3);

    let (err, v) = call(&mut s, "get_project", json!({ "name": "projectshelf" }));
    assert!(!err);
    assert_eq!(v["description"], "A shelf for projects.");
    assert_eq!(v["roadmap_file"]["checkboxes_total"], 2);
    assert_eq!(
        v["roadmap_file"]["open_sections"][0]["open"][0],
        "MCP server"
    );
    assert_eq!(v["health"]["readme"], true);
    assert!(v["board_items"].as_array().unwrap().len() >= 2);

    let (err, msg) = call(&mut s, "get_project", json!({ "name": "nonexistent" }));
    assert!(err);
    assert!(msg.as_str().unwrap().contains("Known projects"));
}

#[test]
fn sync_is_refused_without_network() {
    let mut s = server(true);
    let (err, _) = call(&mut s, "sync_board", json!({}));
    assert!(err);
}
