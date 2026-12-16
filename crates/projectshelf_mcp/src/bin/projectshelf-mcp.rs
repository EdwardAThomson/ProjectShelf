//! `projectshelf-mcp`: a read-only MCP server over stdio.
//!
//! Point an MCP client at this binary (see the README for Claude Desktop and
//! Claude Code). It reads ProjectShelf's local database; it never writes to
//! GitHub.

use projectshelf_mcp::{Server, run_stdio, tools::Store};
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().any(|a| a == "-h" || a == "--help") {
        eprintln!(
            "projectshelf-mcp: read-only MCP server (stdio) over ProjectShelf's local cache.\n\
             Launched by an MCP client; see the README for setup.\n\
             Board: $PROJECTSHELF_BOARD (owner/number), default EdwardAThomson/1."
        );
        return ExitCode::SUCCESS;
    }
    let store = match Store::open_default() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("projectshelf-mcp: cannot open the ProjectShelf database: {e}");
            return ExitCode::FAILURE;
        }
    };
    match run_stdio(Server::new(store)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("projectshelf-mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
