//! The tools. By default all read-only: they read ProjectShelf's SQLite
//! cache and the projects' own files; `sync_board` reads from GitHub into the
//! cache. With `--allow-writes`, three more tools change the board: an
//! item's Status, its waiting-on-ed label, and comments.

use crate::time::{ago, iso_utc};
use projectshelf_core::{Database, Project, parse_checklist};
use projectshelf_github::{
    BoardCache, BoardItem, BoardRef, GithubClient, HttpTransport, ItemFilter, STATUS_ORDER,
    Transport, WAITING_LABEL, apply_comment, apply_label, apply_status, find_item, find_token,
    group_by_status, is_active, issue_progress, now_unix, repo_slug_from_url, sync_board,
};
use serde_json::{Value, json};
use std::path::Path;

/// Board data older than this is flagged as stale in `board_summary`.
const STALE_SECS: i64 = 6 * 3600;

pub struct Store {
    pub db: Database,
    pub cache: BoardCache,
    pub board: BoardRef,
    /// Whether tools may reach GitHub at all (off in tests).
    pub allow_network: bool,
    /// Whether the write tools are offered (`--allow-writes`).
    pub allow_writes: bool,
    /// How to reach GitHub. `None` until first needed, then a token-backed
    /// HTTP transport; tests put a fake here.
    pub transport: Option<Box<dyn Transport>>,
}

impl Store {
    /// The user's real ProjectShelf database and board.
    pub fn open_default() -> Result<Self, String> {
        Ok(Store {
            db: Database::open().map_err(|e| e.to_string())?,
            cache: BoardCache::open_default().map_err(|e| e.to_string())?,
            board: BoardRef::from_env_or_default()?,
            allow_network: true,
            allow_writes: false,
            transport: None,
        })
    }

    /// A client for GitHub, looking up the token on first use.
    fn client(&mut self) -> Result<GithubClient<&dyn Transport>, String> {
        if self.transport.is_none() {
            if !self.allow_network {
                return Err("This server is not allowed to reach GitHub.".into());
            }
            let token = find_token().map_err(|e| e.to_string())?;
            self.transport = Some(Box::new(HttpTransport::new(token)));
        }
        Ok(GithubClient::new(
            self.transport.as_deref().expect("set above"),
        ))
    }

    fn projects(&self) -> Result<Vec<Project>, String> {
        self.db.get_all_projects().map_err(|e| e.to_string())
    }

    fn items(&self) -> Result<Vec<BoardItem>, String> {
        self.cache.items(&self.board).map_err(|e| e.to_string())
    }
}

fn read_only(title: &str, open_world: bool) -> Value {
    json!({
        "title": title,
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": open_world,
    })
}

fn writes(title: &str, idempotent: bool) -> Value {
    json!({
        "title": title,
        "readOnlyHint": false,
        "destructiveHint": false,
        "idempotentHint": idempotent,
        "openWorldHint": true,
    })
}

/// The tools on offer: the read tools, plus the write tools when allowed.
pub fn definitions(allow_writes: bool) -> Value {
    let mut tools = read_definitions();
    if allow_writes && let Some(list) = tools.as_array_mut() {
        list.extend(write_definitions().as_array().cloned().unwrap_or_default());
    }
    tools
}

const ITEM_ARG: &str = "The board item: \"repo#12\" or \"owner/repo#12\" (as in the ref field of \
list_board_items), or its GitHub URL.";

fn write_definitions() -> Value {
    json!([
        {
            "name": "set_item_status",
            "description": "Move a board item to another Status column (e.g. \"In progress\", \
                \"In review\", \"Done\") on GitHub. Only change what Ed asked for.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "item": { "type": "string", "description": ITEM_ARG },
                    "status": { "type": "string", "description": "The new Status, as the board names it" }
                },
                "required": ["item", "status"],
                "additionalProperties": false
            },
            "annotations": writes("Set item status", true),
        },
        {
            "name": "set_waiting_on_ed",
            "description": "Add or remove the waiting-on-ed label on an issue or PR, which puts it in \
                or takes it out of Ed's \"Waiting on Ed\" view.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "item": { "type": "string", "description": ITEM_ARG },
                    "waiting": { "type": "boolean", "description": "true to add the label, false to remove it" }
                },
                "required": ["item", "waiting"],
                "additionalProperties": false
            },
            "annotations": writes("Set waiting on Ed", true),
        },
        {
            "name": "comment_on_item",
            "description": "Post a comment on an issue or PR on the board, as the owner of the token \
                (Ed). Comments are public on public repos; keep secrets and email addresses out.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "item": { "type": "string", "description": ITEM_ARG },
                    "body": { "type": "string", "description": "Markdown comment" }
                },
                "required": ["item", "body"],
                "additionalProperties": false
            },
            "annotations": writes("Comment on item", false),
        },
    ])
}

fn read_definitions() -> Value {
    json!([
        {
            "name": "board_summary",
            "description": "Overview of the GitHub Projects board: title, when it was last synced, \
                open items per status, how many are waiting on Ed, and which repos have open items.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": read_only("Board summary", false),
        },
        {
            "name": "list_board_items",
            "description": "Items on the board (issues and PRs), grouped by status. By default only \
                open items not in Done. Filter by status, repo, or waiting-on-ed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": { "type": "string", "description": "e.g. \"In progress\", \"In review\", \"Ready\", \"Backlog\", \"Done\"" },
                    "repo": { "type": "string", "description": "Repository as owner/name or just name, e.g. \"ProjectShelf\"" },
                    "waiting_on_ed": { "type": "boolean", "description": "Only items labelled waiting-on-ed" },
                    "include_done": { "type": "boolean", "description": "Include closed items and the Done column" },
                    "limit": { "type": "integer", "minimum": 1, "description": "Max items to return (default 200)" }
                },
                "additionalProperties": false
            },
            "annotations": read_only("List board items", false),
        },
        {
            "name": "waiting_on_ed",
            "description": "Open board items that are waiting on Ed (label waiting-on-ed), grouped by repository.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": read_only("Waiting on Ed", false),
        },
        {
            "name": "list_projects",
            "description": "Ed's local projects (from ~/Projects as last scanned by ProjectShelf), most \
                recently active first: language, git branch and dirty state, last activity, roadmap \
                progress and open board items.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Case-insensitive filter on name or path" }
                },
                "additionalProperties": false
            },
            "annotations": read_only("List projects", false),
        },
        {
            "name": "get_project",
            "description": "One project in detail: git state, health checks, languages, roadmap \
                progress (from board issues, else ROADMAP.md checkboxes), open ROADMAP.md items, and \
                its open board items.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Project name or repo (case-insensitive)" }
                },
                "required": ["name"],
                "additionalProperties": false
            },
            "annotations": read_only("Get project", false),
        },
        {
            "name": "sync_board",
            "description": "Fetch the board from GitHub into the local cache, then return the new \
                summary. Reads from GitHub only; never changes anything there.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": read_only("Sync board from GitHub", true),
        },
    ])
}

/// Whether `name` is one of the tools on offer.
pub fn exists(name: &str, allow_writes: bool) -> bool {
    definitions(allow_writes)
        .as_array()
        .is_some_and(|tools| tools.iter().any(|t| t["name"] == name))
}

pub fn call(store: &mut Store, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "board_summary" => board_summary(store),
        "list_board_items" => list_board_items(store, args),
        "waiting_on_ed" => waiting_on_ed(store),
        "list_projects" => list_projects(store, args),
        "get_project" => get_project(store, args),
        "sync_board" => sync(store),
        "set_item_status" | "set_waiting_on_ed" | "comment_on_item" if !store.allow_writes => Err(
            "Changing the board is turned off. Ed can turn it on by adding --allow-writes to this server's command.".into(),
        ),
        "set_item_status" => set_item_status(store, args),
        "set_waiting_on_ed" => set_waiting(store, args),
        "comment_on_item" => comment(store, args),
        other => Err(format!("Unknown tool: {other}")),
    }
}

fn item_json(i: &BoardItem) -> Value {
    let mut v = json!({
        "ref": i.reference(),
        "title": i.title,
        "kind": i.kind.as_str(),
        "status": i.status,
        "state": i.state,
        "repo": i.repository,
        "url": i.url,
        "labels": i.labels,
        "waiting_on_ed": i.has_label(WAITING_LABEL),
    });
    if i.is_draft {
        v["draft"] = json!(true);
    }
    if !i.assignees.is_empty() {
        v["assignees"] = json!(i.assignees);
    }
    if !i.fields.is_empty() {
        v["fields"] = json!(i.fields);
    }
    v
}

fn board_summary(store: &Store) -> Result<Value, String> {
    let Some(meta) = store.cache.meta(&store.board).map_err(|e| e.to_string())? else {
        return Ok(json!({
            "board": store.board.to_string(),
            "synced": false,
            "note": "The board has never been synced on this machine. Call sync_board, or open ProjectShelf.",
        }));
    };
    let items = store.items()?;
    let now = now_unix();
    let active: Vec<&BoardItem> = items.iter().filter(|i| is_active(i)).collect();
    let groups = group_by_status(&items, &ItemFilter::default());
    let by_status: Vec<Value> = groups
        .iter()
        .map(|(s, g)| json!({ "status": s, "open": g.len() }))
        .collect();
    let repos = projectshelf_github::counts_by_repo(&items);
    let mut repo_list: Vec<(String, usize, usize)> = items
        .iter()
        .filter_map(|i| i.repository.clone())
        .filter_map(|r| repos.get(&r.to_lowercase()).map(|c| (r, c.open, c.waiting)))
        .collect();
    repo_list.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    repo_list.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    let stale = now - meta.synced_at > STALE_SECS;
    let mut out = json!({
        "board": meta.title,
        "url": meta.url,
        "synced_at": iso_utc(meta.synced_at),
        "synced": ago(meta.synced_at, now),
        "open_items": active.len(),
        "waiting_on_ed": active.iter().filter(|i| i.has_label(WAITING_LABEL)).count(),
        "by_status": by_status,
        "repos": repo_list.iter().map(|(r, o, w)| json!({ "repo": r, "open": o, "waiting_on_ed": w })).collect::<Vec<_>>(),
    });
    if stale {
        out["note"] = json!("This copy is more than 6 hours old. Call sync_board for a fresh one.");
    }
    Ok(out)
}

/// Match `repo` against an item's `owner/name`: either the full slug or
/// just the name, case-insensitive.
fn repo_matches(item_repo: Option<&str>, wanted: &str) -> bool {
    let Some(r) = item_repo else { return false };
    r.eq_ignore_ascii_case(wanted)
        || r.rsplit('/')
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
}

fn list_board_items(store: &Store, args: &Value) -> Result<Value, String> {
    let items = store.items()?;
    let status = args.get("status").and_then(Value::as_str);
    let repo = args.get("repo").and_then(Value::as_str);
    let waiting = args
        .get("waiting_on_ed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let include_done = args
        .get("include_done")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || status.is_some_and(|s| s.eq_ignore_ascii_case("Done"));
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize;

    let filtered: Vec<BoardItem> = items
        .into_iter()
        .filter(|i| repo.is_none_or(|r| repo_matches(i.repository.as_deref(), r)))
        .collect();
    let filter = ItemFilter {
        repo: None,
        waiting_only: waiting,
        include_done,
    };
    let mut groups = group_by_status(&filtered, &filter);
    if let Some(s) = status {
        groups.retain(|(name, _)| name.eq_ignore_ascii_case(s));
        if groups.is_empty() {
            let known: Vec<&str> = STATUS_ORDER.to_vec();
            return Ok(
                json!({ "items": [], "note": format!("No items with status {s:?}. Usual statuses: {}", known.join(", ")) }),
            );
        }
    }
    let total: usize = groups.iter().map(|(_, g)| g.len()).sum();
    let mut remaining = limit;
    let out: Vec<Value> = groups
        .iter()
        .filter_map(|(s, g)| {
            if remaining == 0 {
                return None;
            }
            let take: Vec<Value> = g.iter().take(remaining).map(|i| item_json(i)).collect();
            remaining -= take.len();
            Some(json!({ "status": s, "count": g.len(), "items": take }))
        })
        .collect();
    let mut v = json!({ "total": total, "groups": out });
    if total > limit {
        v["truncated"] = json!(format!(
            "Showing {limit} of {total}; raise limit or filter."
        ));
    }
    Ok(v)
}

fn waiting_on_ed(store: &Store) -> Result<Value, String> {
    let items = store.items()?;
    let mut by_repo: Vec<(String, Vec<Value>)> = Vec::new();
    for i in items
        .iter()
        .filter(|i| is_active(i) && i.has_label(WAITING_LABEL))
    {
        let repo = i.repository.clone().unwrap_or_else(|| "(no repo)".into());
        match by_repo
            .iter_mut()
            .find(|(r, _)| r.eq_ignore_ascii_case(&repo))
        {
            Some((_, v)) => v.push(item_json(i)),
            None => by_repo.push((repo, vec![item_json(i)])),
        }
    }
    by_repo.sort_by(|a, b| {
        b.1.len()
            .cmp(&a.1.len())
            .then(a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    let total: usize = by_repo.iter().map(|(_, v)| v.len()).sum();
    Ok(json!({
        "total": total,
        "repos": by_repo.into_iter().map(|(r, v)| json!({ "repo": r, "items": v })).collect::<Vec<_>>(),
    }))
}

fn roadmap_progress(p: &Project, items: &[BoardItem]) -> Value {
    if let Some(slug) = p.github_url.as_deref().and_then(repo_slug_from_url)
        && let Some(ip) = issue_progress(items, &slug)
    {
        return json!({
            "source": "issues on the board",
            "done": ip.done,
            "total": ip.total,
            "waiting_on_ed": ip.waiting,
            "open_by_status": ip.open_by_status.iter().map(|(s, n)| json!({ "status": s, "open": n })).collect::<Vec<_>>(),
        });
    }
    if p.tasks.total > 0 {
        return json!({
            "source": p.tasks.source.clone().unwrap_or_else(|| "ROADMAP.md".into()),
            "done": p.tasks.done,
            "total": p.tasks.total,
        });
    }
    Value::Null
}

fn project_summary(p: &Project, items: &[BoardItem], now: i64) -> Value {
    let repo = p.github_url.as_deref().and_then(repo_slug_from_url);
    let open_items = repo.as_deref().map(|r| {
        items
            .iter()
            .filter(|i| is_active(i) && repo_matches(i.repository.as_deref(), r))
            .count()
    });
    let activity = p.activity_ts();
    json!({
        "name": p.name,
        "path": p.path,
        "repo": repo,
        "language": p.primary_language,
        "type": p.icon_kind.as_str(),
        "branch": p.branch,
        "uncommitted_changes": p.dirty,
        "last_activity": if activity > 0 { Value::from(ago(activity, now)) } else { Value::Null },
        "roadmap": roadmap_progress(p, items),
        "open_board_items": open_items,
    })
}

fn list_projects(store: &Store, args: &Value) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    let mut projects = store.projects()?;
    if let Some(q) = &query {
        projects.retain(|p| p.name.to_lowercase().contains(q) || p.path.to_lowercase().contains(q));
    }
    projects.sort_by_key(|p| std::cmp::Reverse(p.activity_ts()));
    let items = store.items()?;
    let now = now_unix();
    if projects.is_empty() {
        return Ok(json!({
            "projects": [],
            "note": if query.is_some() { "No project matches that query." } else {
                "No projects cached yet. Open ProjectShelf once so it scans ~/Projects." }
        }));
    }
    Ok(json!({
        "count": projects.len(),
        "projects": projects.iter().map(|p| project_summary(p, &items, now)).collect::<Vec<_>>(),
    }))
}

fn find_project<'a>(projects: &'a [Project], name: &str) -> Option<&'a Project> {
    let n = name.trim().to_lowercase();
    projects
        .iter()
        .find(|p| p.name.to_lowercase() == n)
        .or_else(|| {
            projects.iter().find(|p| {
                p.github_url
                    .as_deref()
                    .and_then(repo_slug_from_url)
                    .is_some_and(|s| repo_matches(Some(&s), &n))
            })
        })
        .or_else(|| projects.iter().find(|p| p.name.to_lowercase().contains(&n)))
}

fn get_project(store: &Store, args: &Value) -> Result<Value, String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or("get_project needs a \"name\"")?;
    let projects = store.projects()?;
    let Some(p) = find_project(&projects, name) else {
        let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).take(40).collect();
        return Err(format!(
            "No project called {name:?}. Known projects: {}",
            names.join(", ")
        ));
    };
    let items = store.items()?;
    let now = now_unix();
    let mut v = project_summary(p, &items, now);

    v["github_url"] = json!(p.github_url);
    v["last_commit"] = json!(p.last_commit_ts.map(iso_utc));
    v["health"] = json!({
        "readme": p.health.has_readme,
        "license": p.health.has_license,
        "tests": p.health.has_tests,
        "ci": p.health.has_ci,
    });
    if let Ok(langs) = store.db.get_languages(&p.project_id) {
        let total: u64 = langs.iter().map(|(_, b)| *b).sum();
        if total > 0 {
            v["languages"] = json!(
                langs
                    .iter()
                    .take(6)
                    .map(|(l, b)| json!({ "language": l, "percent": (*b as f64 * 1000.0 / total as f64).round() / 10.0 }))
                    .collect::<Vec<_>>()
            );
        }
    }
    if let Ok(meta) = store.db.get_user_meta(&p.project_id) {
        if !meta.notes.trim().is_empty() {
            v["notes"] = json!(meta.notes);
        }
        if !meta.description.trim().is_empty() {
            v["description"] = json!(meta.description);
        }
    }
    if let Ok(tags) = store.db.get_tags(&p.project_id)
        && !tags.is_empty()
    {
        v["tags"] = json!(tags);
    }

    // ROADMAP.md: the narrative and its open items.
    if let Some(c) = parse_checklist(Path::new(&p.path)) {
        if let Some(d) = &c.description {
            v["description"] = json!(d);
        }
        let sections: Vec<Value> = c
            .sections
            .iter()
            .filter(|s| s.items.iter().any(|i| !i.done))
            .map(|s| {
                json!({
                    "section": s.title,
                    "backlog": !s.counted,
                    "open": s.items.iter().filter(|i| !i.done).map(|i| i.text.clone()).collect::<Vec<_>>(),
                })
            })
            .collect();
        v["roadmap_file"] = json!({
            "file": c.source,
            "checkboxes_done": c.done(),
            "checkboxes_total": c.total(),
            "open_sections": sections,
        });
    }

    if let Some(repo) = p.github_url.as_deref().and_then(repo_slug_from_url) {
        let mine: Vec<BoardItem> = items
            .into_iter()
            .filter(|i| repo_matches(i.repository.as_deref(), &repo))
            .collect();
        let groups = group_by_status(&mine, &ItemFilter::default());
        v["board_items"] = json!(
            groups
                .iter()
                .map(|(s, g)| json!({ "status": s, "items": g.iter().map(|i| item_json(i)).collect::<Vec<_>>() }))
                .collect::<Vec<_>>()
        );
    }
    Ok(v)
}

fn sync(store: &mut Store) -> Result<Value, String> {
    let board = store.board.clone();
    let transport = take_transport(store)?;
    let result = sync_board(&GithubClient::new(&*transport), &mut store.cache, &board);
    store.transport = Some(transport);
    let s = result.map_err(|e| e.to_string())?;
    let mut summary = board_summary(store)?;
    summary["sync"] = json!({ "items": s.item_count, "pages": s.pages, "warnings": s.warnings });
    Ok(summary)
}

/// Borrow the transport out of the store so the cache can be borrowed
/// mutably alongside it; callers put it back.
fn take_transport(store: &mut Store) -> Result<Box<dyn Transport>, String> {
    store.client()?;
    Ok(store.transport.take().expect("client() sets it"))
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("missing \"{key}\""))
}

/// The cached item for `args.item`, with a hint when it isn't cached.
fn item_arg(store: &Store, args: &Value) -> Result<BoardItem, String> {
    let reference = str_arg(args, "item")?;
    let items = store.items()?;
    find_item(&items, reference).cloned().ok_or_else(|| {
        format!(
            "{reference:?} is not on the board as last synced. Use a ref from list_board_items \
             (like \"ProjectShelf#10\"), or call sync_board if it was added recently."
        )
    })
}

/// Run a write with the transport and the cache both available.
fn with_writer<R>(
    store: &mut Store,
    f: impl FnOnce(
        &GithubClient<&dyn Transport>,
        &mut BoardCache,
        &BoardRef,
    ) -> Result<R, projectshelf_github::GithubError>,
) -> Result<R, String> {
    let board = store.board.clone();
    let transport = take_transport(store)?;
    let result = f(&GithubClient::new(&*transport), &mut store.cache, &board);
    store.transport = Some(transport);
    result.map_err(|e| e.to_string())
}

fn set_item_status(store: &mut Store, args: &Value) -> Result<Value, String> {
    let item = item_arg(store, args)?;
    let status = str_arg(args, "status")?;
    let before = item.status.clone();
    let after = with_writer(store, |c, cache, board| {
        apply_status(c, cache, board, &item, status)
    })?;
    Ok(
        json!({ "item": item.reference(), "title": item.title, "status_before": before, "status": after, "url": item.url }),
    )
}

fn set_waiting(store: &mut Store, args: &Value) -> Result<Value, String> {
    let item = item_arg(store, args)?;
    let waiting = args
        .get("waiting")
        .and_then(Value::as_bool)
        .ok_or("missing \"waiting\" (true or false)")?;
    with_writer(store, |c, cache, board| {
        apply_label(c, cache, board, &item, WAITING_LABEL, waiting)
    })?;
    Ok(
        json!({ "item": item.reference(), "title": item.title, "waiting_on_ed": waiting, "url": item.url }),
    )
}

fn comment(store: &mut Store, args: &Value) -> Result<Value, String> {
    let item = item_arg(store, args)?;
    let body = str_arg(args, "body")?;
    let url = with_writer(store, |c, _, _| apply_comment(c, &item, body))?;
    Ok(json!({ "item": item.reference(), "title": item.title, "comment_url": url }))
}
