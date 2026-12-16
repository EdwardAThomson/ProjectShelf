//! `projectshelf-mcp`: an MCP server over stdio.
//!
//! Point an MCP client at this binary (see the README for Claude Desktop and
//! Claude Code). It reads ProjectShelf's local database. It changes nothing
//! on GitHub unless started with `--allow-writes`.

use projectshelf_mcp::{Server, run_stdio, tools::Store};
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().any(|a| a == "-h" || a == "--help") {
        eprintln!(
            "projectshelf-mcp: MCP server (stdio) over ProjectShelf's local cache.\n\
             Launched by an MCP client; see the README for setup.\n\
             Board: $PROJECTSHELF_BOARD (owner/number), default EdwardAThomson/1.\n\
             \n\
             --allow-writes  also offer tools that change the board (status, the\n\
                             waiting-on-ed label, comments). Off by default."
        );
        return ExitCode::SUCCESS;
    }
    let allow_writes = std::env::args().any(|a| a == "--allow-writes");
    let store = match Store::open_default() {
        Ok(s) => Store { allow_writes, ..s },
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
