//! A [Model Context Protocol](https://modelcontextprotocol.io) server over
//! ProjectShelf's local cache. Read-only unless started with `--allow-writes`.
//!
//! It speaks JSON-RPC 2.0 over stdio, one message per line, which is how
//! Claude Desktop, Claude Code, Cursor and other local MCP clients launch
//! servers. It needs no GitHub token of its own for reading: it serves what
//! the ProjectShelf app (or `projectshelf-board sync`) last cached. The one
//! tool that talks to GitHub, `sync_board`, only reads from it.

pub mod time;
pub mod tools;

use serde_json::{Value, json};
use std::io::{BufRead, Write};
use tools::Store;

/// Protocol versions this server understands, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub const SERVER_NAME: &str = "projectshelf";

const INSTRUCTIONS: &str = "ProjectShelf knows Ed's local projects (~/Projects: git state, \
languages, roadmap progress) and caches his GitHub Projects board \"Octonion HQ\" (issues and PRs \
with a Status, and a waiting-on-ed label for things only Ed can do). Start with board_summary or list_projects. Data is as fresh as the last sync; call sync_board if \
board_summary says it is stale.";

const READ_ONLY_NOTE: &str = " Everything is read-only.";

const WRITES_NOTE: &str = " Ed has allowed changes: set_item_status, set_waiting_on_ed and \
comment_on_item act on GitHub as him. Change only what he asked for, and say what you changed.";

pub struct Server {
    store: Store,
}

impl Server {
    pub fn new(store: Store) -> Self {
        Server { store }
    }

    /// Handle one JSON-RPC message. Returns the response, or `None` for
    /// notifications (which get no reply).
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        // Notifications (no id) and responses to us (no method): nothing
        // to send back.
        let id = msg.get("id").cloned()?;
        msg.get("method")?;
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::definitions(self.store.allow_writes) })),
            "tools/call" => self.call_tool(&params),
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            _ => Err((-32601, format!("Method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let requested = params.get("protocolVersion").and_then(Value::as_str);
        let version = requested
            .filter(|v| PROTOCOL_VERSIONS.contains(v))
            .unwrap_or(PROTOCOL_VERSIONS[0]);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": SERVER_NAME,
                "title": "ProjectShelf",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": format!(
                "{INSTRUCTIONS}{}",
                if self.store.allow_writes { WRITES_NOTE } else { READ_ONLY_NOTE }
            ),
        })
    }

    fn call_tool(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        if !tools::exists(name, self.store.allow_writes) {
            return Err((-32602, format!("Unknown tool: {name}")));
        }
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        Ok(match tools::call(&mut self.store, name, &args) {
            Ok(value) => json!({
                "content": [{ "type": "text", "text": to_text(&value) }],
                "isError": false,
            }),
            Err(message) => json!({
                "content": [{ "type": "text", "text": message }],
                "isError": true,
            }),
        })
    }
}

fn to_text(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// Serve on stdin/stdout until stdin closes. Logs go to stderr only:
/// stdout carries protocol messages and nothing else.
pub fn run_stdio(mut server: Server) -> std::io::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let out: Vec<Value> = batch.iter().filter_map(|m| server.handle(m)).collect();
                if out.is_empty() {
                    None
                } else {
                    Some(Value::Array(out))
                }
            }
            Ok(msg) => server.handle(&msg),
            Err(e) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") },
            })),
        };
        if let Some(r) = response {
            writeln!(stdout, "{r}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
