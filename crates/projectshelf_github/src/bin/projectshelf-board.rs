//! Command-line access to the board cache. Phase 1 of the board viewer: it
//! proves the token, the GraphQL fetch and the cache before any UI exists.

use projectshelf_github::{
    BoardCache, BoardItem, BoardRef, FINE_GRAINED_HINT, GithubClient, GithubError, TokenKind,
    find_token, now_unix, store_token_in_keyring, sync_board,
};
use std::collections::BTreeMap;
use std::io::Read;
use std::process::ExitCode;

const USAGE: &str = "\
projectshelf-board: read a GitHub Projects board into ProjectShelf's cache

USAGE:
    projectshelf-board check [BOARD]          Show which token is used and whether it can read the board
    projectshelf-board sync  [BOARD]          Fetch the board from GitHub into the local cache
    projectshelf-board list  [BOARD] [--all] [--repo OWNER/NAME]
                                              Print cached items grouped by status
                                              (closed items and Done are hidden unless --all)
    projectshelf-board set-token              Read a token from stdin and save it in the OS keyring

BOARD is owner/number or a board URL. Default: $PROJECTSHELF_BOARD, else EdwardAThomson/1.

Token lookup order: $PROJECTSHELF_GITHUB_TOKEN, the OS keyring, $GITHUB_TOKEN, $GH_TOKEN, `gh auth token`.";

/// Display order for the usual Status values; anything else follows, then no status.
const STATUS_ORDER: &[&str] = &[
    "In progress",
    "In review",
    "Ready",
    "Todo",
    "Backlog",
    "Done",
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let Some(cmd) = args.first() else {
        println!("{USAGE}");
        return Ok(());
    };
    let rest = &args[1..];
    let mut all = false;
    let mut repo = None;
    let mut board_arg = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--all" => all = true,
            "--repo" => repo = Some(it.next().ok_or("--repo needs OWNER/NAME")?.clone()),
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => board_arg = Some(s.to_string()),
        }
    }
    let board = match board_arg {
        Some(b) => b.parse()?,
        None => BoardRef::from_env_or_default()?,
    };

    match cmd.as_str() {
        "check" => check(&board),
        "sync" => sync(&board),
        "list" => list(&board, all, repo.as_deref()),
        "set-token" => set_token(),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(format!("unknown command {other}\n\n{USAGE}")),
    }
}

fn err(e: GithubError) -> String {
    e.to_string()
}

fn check(board: &BoardRef) -> Result<(), String> {
    let token = find_token().map_err(err)?;
    println!("Token:  {} from {}", token.kind().describe(), token.source);
    if token.kind() == TokenKind::FineGrained {
        println!("Note:   {FINE_GRAINED_HINT}");
    }
    let client = GithubClient::with_token(token);
    let info = client.transport().token_info().map_err(err)?;
    println!("User:   {}", info.login);
    match &info.scopes {
        Some(s) => {
            println!("Scopes: {}", if s.is_empty() { "(none)" } else { s });
            let has = |name: &str| s.split(',').any(|x| x.trim() == name);
            if !has("read:project") && !has("project") {
                println!("        Missing read:project (or project): boards will not be readable.");
            }
            if !has("repo") {
                println!("        No repo scope: items from private repos will show as hidden.");
            }
        }
        None => println!("Scopes: not reported (fine-grained tokens don't list scopes)"),
    }
    print!("Board:  {board} ... ");
    match client.fetch_board(board) {
        Ok(r) => {
            println!(
                "readable: \"{}\", {} items",
                r.board.title,
                r.board.items.len()
            );
            let hidden = r
                .board
                .items
                .iter()
                .filter(|i| i.kind == projectshelf_github::ItemKind::Redacted)
                .count();
            if hidden > 0 {
                println!(
                    "        {hidden} items are hidden from this token (private repos without repo scope?)"
                );
            }
            Ok(())
        }
        Err(e) => {
            println!("NOT readable");
            Err(err(e))
        }
    }
}

fn sync(board: &BoardRef) -> Result<(), String> {
    let client = GithubClient::with_token(find_token().map_err(err)?);
    let mut cache = BoardCache::open_default().map_err(err)?;
    let s = sync_board(&client, &mut cache, board).map_err(err)?;
    println!(
        "Synced \"{}\" ({}): {} items in {} page(s).",
        s.title, s.board, s.item_count, s.pages
    );
    if let Some(rl) = &s.rate_limit {
        println!(
            "GraphQL rate limit: {} points left (resets {}).",
            rl.remaining, rl.reset_at
        );
    }
    for w in &s.warnings {
        println!("warning: {w}");
    }
    Ok(())
}

fn ago(ts: i64) -> String {
    let d = (now_unix() - ts).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86399 => format!("{} h ago", d / 3600),
        _ => format!("{} days ago", d / 86400),
    }
}

fn list(board: &BoardRef, all: bool, repo: Option<&str>) -> Result<(), String> {
    let cache = BoardCache::open_default().map_err(err)?;
    let Some(meta) = cache.meta(board).map_err(err)? else {
        return Err(format!(
            "{board} is not cached yet; run `projectshelf-board sync` first"
        ));
    };
    let items = match repo {
        Some(r) => cache.items_for_repo(r).map_err(err)?,
        None => cache.items(board).map_err(err)?,
    };
    println!(
        "{} ({}), synced {}",
        meta.title,
        meta.url,
        ago(meta.synced_at)
    );

    let shown: Vec<&BoardItem> = items
        .iter()
        .filter(|i| all || (!i.archived && i.is_open() && i.status.as_deref() != Some("Done")))
        .collect();

    let mut groups: BTreeMap<(usize, String), Vec<&BoardItem>> = BTreeMap::new();
    for item in &shown {
        let status = item.status.clone().unwrap_or_else(|| "No status".into());
        let rank = STATUS_ORDER
            .iter()
            .position(|s| s.eq_ignore_ascii_case(&status))
            .unwrap_or(if item.status.is_some() {
                STATUS_ORDER.len()
            } else {
                usize::MAX
            });
        groups.entry((rank, status)).or_default().push(item);
    }

    for ((_, status), group) in &groups {
        println!("\n{status} ({})", group.len());
        for i in group {
            let mut tags: Vec<String> = Vec::new();
            if i.kind == projectshelf_github::ItemKind::PullRequest {
                tags.push(if i.is_draft {
                    "draft PR".into()
                } else {
                    "PR".into()
                });
            }
            if let Some(s) = i.state.as_ref().filter(|s| !s.eq_ignore_ascii_case("OPEN")) {
                tags.push(s.to_lowercase());
            }
            tags.extend(i.labels.iter().cloned());
            let tags = if tags.is_empty() {
                String::new()
            } else {
                format!("  [{}]", tags.join(", "))
            };
            println!("  {:<24} {}{}", i.reference(), i.title, tags);
        }
    }
    println!(
        "\n{} shown of {} cached{}",
        shown.len(),
        items.len(),
        if all {
            ""
        } else {
            " (use --all to include closed and Done)"
        }
    );
    Ok(())
}

fn set_token() -> Result<(), String> {
    eprintln!("Paste the token, then press Enter and Ctrl-D:");
    let mut s = String::new();
    std::io::stdin()
        .read_to_string(&mut s)
        .map_err(|e| e.to_string())?;
    let s = s.trim();
    if s.is_empty() {
        return Err("no token given".into());
    }
    if TokenKind::of(s) == TokenKind::FineGrained {
        eprintln!("warning: {FINE_GRAINED_HINT}");
    }
    store_token_in_keyring(s).map_err(err)?;
    println!("Saved in the OS keyring (service=projectshelf account=github).");
    Ok(())
}
