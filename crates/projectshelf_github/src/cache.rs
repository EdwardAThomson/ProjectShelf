//! SQLite cache of board items. Lives in ProjectShelf's own database file,
//! next to the `projects` table, and follows `db.rs`'s conventions
//! (idempotent `CREATE TABLE IF NOT EXISTS`, WAL).

use crate::error::GithubError;
use crate::model::{Board, BoardItem, BoardRef, ItemKind};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::BTreeMap;
use std::path::Path;

pub struct BoardCache {
    conn: Connection,
}

/// When a board was last synced, and what it held.
#[derive(Debug, Clone, PartialEq)]
pub struct BoardMeta {
    pub board: String,
    pub title: String,
    pub url: String,
    /// Unix seconds.
    pub synced_at: i64,
    pub item_count: i64,
}

const ITEM_COLUMNS: &str = "item_id, kind, number, title, state, is_draft, url, repository, status, \
                            labels, assignees, fields, updated_at, archived";

impl BoardCache {
    /// Open the cache inside ProjectShelf's main database.
    pub fn open_default() -> Result<Self, GithubError> {
        std::fs::create_dir_all(projectshelf_core::data_dir())?;
        Self::open(&projectshelf_core::db_path())
    }

    pub fn open(path: &Path) -> Result<Self, GithubError> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
        )?;
        Self::with_connection(conn)
    }

    pub fn in_memory() -> Result<Self, GithubError> {
        Self::with_connection(Connection::open_in_memory()?)
    }

    fn with_connection(conn: Connection) -> Result<Self, GithubError> {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS board_meta (
                board TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                url TEXT NOT NULL,
                synced_at INTEGER NOT NULL,
                item_count INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS board_items (
                board TEXT NOT NULL,
                item_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                number INTEGER,
                title TEXT NOT NULL,
                state TEXT,
                is_draft INTEGER NOT NULL DEFAULT 0,
                url TEXT,
                repository TEXT,
                status TEXT,
                labels TEXT NOT NULL DEFAULT '[]',
                assignees TEXT NOT NULL DEFAULT '[]',
                fields TEXT NOT NULL DEFAULT '{}',
                updated_at TEXT,
                archived INTEGER NOT NULL DEFAULT 0,
                position INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (board, item_id)
            );

            CREATE INDEX IF NOT EXISTS board_items_repository
                ON board_items (repository COLLATE NOCASE);
            "#,
        )?;
        Ok(BoardCache { conn })
    }

    /// Replace everything cached for this board with a fresh fetch, atomically.
    pub fn replace_board(&mut self, board: &Board, synced_at: i64) -> Result<(), GithubError> {
        let key = board.board.key();
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM board_items WHERE board = ?1", params![key])?;
        {
            let mut stmt = tx.prepare(&format!(
                "INSERT INTO board_items (board, {ITEM_COLUMNS}, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
            ))?;
            for (pos, item) in board.items.iter().enumerate() {
                stmt.execute(params![
                    key,
                    item.item_id,
                    item.kind.as_str(),
                    item.number,
                    item.title,
                    item.state,
                    item.is_draft as i32,
                    item.url,
                    item.repository,
                    item.status,
                    serde_json::to_string(&item.labels).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&item.assignees).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&item.fields).unwrap_or_else(|_| "{}".into()),
                    item.updated_at,
                    item.archived as i32,
                    pos as i64,
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO board_meta (board, title, url, synced_at, item_count)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(board) DO UPDATE SET
                title = excluded.title, url = excluded.url,
                synced_at = excluded.synced_at, item_count = excluded.item_count",
            params![
                key,
                board.title,
                board.url,
                synced_at,
                board.items.len() as i64
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn meta(&self, board: &BoardRef) -> Result<Option<BoardMeta>, GithubError> {
        Ok(self
            .conn
            .query_row(
                "SELECT board, title, url, synced_at, item_count FROM board_meta WHERE board = ?1",
                params![board.key()],
                |r| {
                    Ok(BoardMeta {
                        board: r.get(0)?,
                        title: r.get(1)?,
                        url: r.get(2)?,
                        synced_at: r.get(3)?,
                        item_count: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// All cached items on a board, in board order.
    pub fn items(&self, board: &BoardRef) -> Result<Vec<BoardItem>, GithubError> {
        self.query_items(
            &format!("SELECT {ITEM_COLUMNS} FROM board_items WHERE board = ?1 ORDER BY position"),
            params![board.key()],
        )
    }

    /// Cached items from one repository (`owner/name`, case-insensitive), across boards.
    pub fn items_for_repo(&self, repo: &str) -> Result<Vec<BoardItem>, GithubError> {
        self.query_items(
            &format!(
                "SELECT {ITEM_COLUMNS} FROM board_items
                 WHERE repository = ?1 COLLATE NOCASE ORDER BY board, position"
            ),
            params![repo],
        )
    }

    /// Mirror a Status change made on GitHub.
    pub fn set_item_status(
        &mut self,
        board: &BoardRef,
        item_id: &str,
        status: &str,
    ) -> Result<(), GithubError> {
        self.conn.execute(
            "UPDATE board_items SET status = ?3 WHERE board = ?1 AND item_id = ?2",
            params![board.key(), item_id, status],
        )?;
        Ok(())
    }

    /// Mirror a label change made on GitHub.
    pub fn set_item_labels(
        &mut self,
        board: &BoardRef,
        item_id: &str,
        labels: &[String],
    ) -> Result<(), GithubError> {
        self.conn.execute(
            "UPDATE board_items SET labels = ?3 WHERE board = ?1 AND item_id = ?2",
            params![
                board.key(),
                item_id,
                serde_json::to_string(labels).unwrap_or_else(|_| "[]".into())
            ],
        )?;
        Ok(())
    }

    fn query_items(
        &self,
        sql: &str,
        p: impl rusqlite::Params,
    ) -> Result<Vec<BoardItem>, GithubError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(p, row_to_item)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn row_to_item(r: &Row) -> rusqlite::Result<BoardItem> {
    let labels: String = r.get(9)?;
    let assignees: String = r.get(10)?;
    let fields: String = r.get(11)?;
    let kind: String = r.get(1)?;
    Ok(BoardItem {
        item_id: r.get(0)?,
        kind: ItemKind::parse(&kind),
        number: r.get(2)?,
        title: r.get(3)?,
        state: r.get(4)?,
        is_draft: r.get::<_, i32>(5)? != 0,
        url: r.get(6)?,
        repository: r.get(7)?,
        status: r.get(8)?,
        labels: serde_json::from_str(&labels).unwrap_or_default(),
        assignees: serde_json::from_str(&assignees).unwrap_or_default(),
        fields: serde_json::from_str::<BTreeMap<String, String>>(&fields).unwrap_or_default(),
        updated_at: r.get(12)?,
        archived: r.get::<_, i32>(13)? != 0,
    })
}
