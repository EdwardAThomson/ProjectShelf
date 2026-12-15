//! Fetch-and-cache, plus a background-thread helper for the UI.

use crate::cache::BoardCache;
use crate::client::{GithubClient, Transport};
use crate::error::GithubError;
use crate::model::BoardRef;
use crate::query::RateLimit;
use crate::token::find_token;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct SyncSummary {
    pub board: BoardRef,
    pub title: String,
    pub item_count: usize,
    pub pages: usize,
    pub synced_at: i64,
    pub rate_limit: Option<RateLimit>,
    pub warnings: Vec<String>,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Fetch the whole board and replace its cache. Blocking: call it off the UI thread.
pub fn sync_board<T: Transport>(
    client: &GithubClient<T>,
    cache: &mut BoardCache,
    board: &BoardRef,
) -> Result<SyncSummary, GithubError> {
    let fetched = client.fetch_board(board)?;
    let synced_at = now_unix();
    cache.replace_board(&fetched.board, synced_at)?;
    Ok(SyncSummary {
        board: board.clone(),
        title: fetched.board.title,
        item_count: fetched.board.items.len(),
        pages: fetched.pages,
        synced_at,
        rate_limit: fetched.rate_limit,
        warnings: fetched.warnings,
    })
}

/// Run a sync on a background thread with the default token and cache.
/// The UI polls the receiver with `try_recv()`, like the scan channel.
pub fn spawn_sync(board: BoardRef) -> Receiver<Result<SyncSummary, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| {
            let client = GithubClient::with_token(find_token()?);
            let mut cache = BoardCache::open_default()?;
            sync_board(&client, &mut cache, &board)
        })();
        let _ = tx.send(result.map_err(|e| e.to_string()));
    });
    rx
}
