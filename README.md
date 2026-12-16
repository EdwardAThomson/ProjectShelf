# ProjectShelf

A local-first desktop application that indexes projects inside `~/Projects` and provides a fast UI to browse, search, sort, and inspect them.

![Rust](https://img.shields.io/badge/Rust-000000?style=flat&logo=rust&logoColor=white)
![License](https://img.shields.io/badge/License-MIT-blue.svg)

## Features

- **Fast Project Discovery** — Automatically scans `~/Projects` for git repos and marked projects
- **Git Integration** — Shows branch, dirty status, and last commit time
- **Activity Tracking** — Tracks filesystem activity and sorts by most recent/stale
- **Smart Icons** — Detects project type (Rust, Python, Node, Go, C++) from manifest files
- **Quick Actions** — Open folder, terminal, or IDE with one click
- **Search & Sort** — Fuzzy search and multiple sort modes
- **Local Cache** — SQLite database for instant startup
- **Tags** — Assign tags to projects and filter the list by tag
- **Pinned Projects** — Pin favourites so they float to the top of the list
- **YAML Import** — Milestones and notes are imported from `.projman/project.yaml` on scan
- **Settings** — Configurable projects root directory and preferred IDE

## Screenshots

![ProjectShelf: project overview](docs/screenshots/overview.png)

![ProjectShelf: the board](docs/screenshots/board.png)

The sample projects and board items in these screenshots are test data.

## Requirements

- **Rust** 1.75+ (2024 edition)
- **Git** (for git metadata extraction)
- **Linux** (Ubuntu/Kubuntu primary; other distros should work)

### Linux Dependencies

On Ubuntu/Debian, you may need:

```bash
sudo apt install libgtk-3-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libssl-dev
```

## Installation

### From Source

```bash
# Clone the repository
git clone https://github.com/EdwardAThomson/ProjectShelf.git
cd ProjectShelf

# Build release binary
cargo build --release

# Run the application
./target/release/projectshelf
```

### Development Build

```bash
# Quick development build
cargo run -p projectshelf_ui --bin projectshelf
```

## Usage

1. **Launch the app** — It will automatically scan `~/Projects` on startup
2. **Browse projects** — Use the left panel to see all discovered projects
3. **Search** — Type in the search box to filter by name or path
4. **Sort** — Use the dropdown to sort by:
   - Recent Activity (default)
   - Most Stale
   - Alphabetical
5. **View details** — Click a project to see git status, timestamps, and more
6. **Quick actions** — Use buttons to open folder, terminal, or VS Code

### Project Detection

A directory is recognized as a project if it contains:
- `.git/` directory (git repository)
- `.projman/project.yaml` (explicit marker file)

### Ignored Directories

The scanner skips these directories for performance:
`node_modules`, `target`, `dist`, `build`, `.venv`, `.tox`, `.git`, `.next`, `.cache`, `out`, `vendor`, `__pycache__`

## Project Structure

```
ProjectShelf/
├── Cargo.toml                  # Workspace manifest
├── crates/
│   ├── projectshelf_core/      # Core library (no UI deps)
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── checklist.rs    # ROADMAP.md checkbox parser
│   │       ├── config.rs       # Configuration constants and paths
│   │       ├── db.rs           # SQLite database
│   │       ├── discover.rs     # Project discovery and health checks
│   │       ├── fs_activity.rs  # Filesystem mtime scanning
│   │       ├── git.rs          # Git CLI integration
│   │       ├── languages.rs    # Language breakdown
│   │       ├── models.rs       # Data structures
│   │       └── projfile.rs     # .projman/project.yaml sync
│   ├── projectshelf_github/    # GitHub Projects board client + cache
│   │   └── src/
│   │       ├── client.rs       # GraphQL over HTTP
│   │       ├── query.rs        # Board query and response parsing
│   │       ├── cache.rs        # board_items / board_meta tables
│   │       ├── token.rs        # Token lookup (env, keyring, gh CLI)
│   │       ├── sync.rs         # Fetch-and-cache, background helper
│   │       ├── write.rs        # Status, waiting-on-ed and comments (behind a switch)
│   │       └── bin/projectshelf-board.rs  # CLI
│   ├── projectshelf_mcp/       # Local MCP server (read-only by default)
│   │   └── src/
│   │       ├── lib.rs          # JSON-RPC over stdio, MCP handshake
│   │       ├── tools.rs        # The tools
│   │       └── bin/projectshelf-mcp.rs
│   └── projectshelf_ui/        # Desktop UI
│       └── src/
│           ├── main.rs
│           └── app.rs          # egui application
└── docs/
    ├── spec_and_plan.md        # Design specification
    └── roadmap-format.md       # ROADMAP.md convention
```

The crates were renamed from `projman_*`; the data directory keeps the old `projman` name (below).

## GitHub board

ProjectShelf shows a read-only view of a GitHub Projects board (by default Ed's "Octonion HQ", `EdwardAThomson/1`):

- **Board** (top of the main panel): every open item in columns by status, with filters for project, "Waiting on Ed" and done items. Click a card to open it on GitHub.
- **Board tab** on each project: that repo's items on the board, matched by its `git remote` URL.
- **List badge**: "3 open" under each project's name, with "· 1 waiting" in red when some wait on Ed.
- **Roadmap progress from issues**: when a repo has issues on the board, the Roadmap tab and the ☑ list badge count those issues (closed or in Done = done; PRs are not counted, since they close issues). `ROADMAP.md` is still shown below as the narrative. Repos with no issues on the board keep using `ROADMAP.md` checkboxes.

The app syncs on start when the cache is more than 15 minutes old, and on the Sync button. Syncing runs in the background; the last good copy stays on screen if it fails.

The `projectshelf-board` CLI does the same fetch from a terminal:

```bash
cargo run -p projectshelf_github --bin projectshelf-board -- check   # which token, can it read the board?
cargo run -p projectshelf_github --bin projectshelf-board -- sync    # fetch into the cache
cargo run -p projectshelf_github --bin projectshelf-board -- list    # open items grouped by status
cargo run -p projectshelf_github --bin projectshelf-board -- list --repo EdwardAThomson/ProjectShelf
```

Pick another board with an argument (`owner/number` or the board URL) or `PROJECTSHELF_BOARD`.

**Token.** Looked up in this order: `$PROJECTSHELF_GITHUB_TOKEN`, the OS keyring (`projectshelf-board set-token`, which uses `secret-tool` from `libsecret-tools`), `$GITHUB_TOKEN`, `$GH_TOKEN`, then `gh auth token`.

GitHub does not let fine-grained tokens (`github_pat_…`) read boards owned by a user account, only boards owned by an organization. For a personal board, use one of:

- the gh CLI, after `gh auth refresh -s read:project` (nothing else to store), or
- a classic token with `read:project`, plus `repo` if the board has items from private repos (without it those items show as hidden).

**Changing the board (off by default).** Turn on **Allow changes to the board** in Settings, then right-click a card on the Board screen or a project's Board tab to move it to another status or mark it waiting on Ed (or not). The change is made on GitHub in the background and shows at once; if GitHub refuses it, the card stays put and the error shows under the Sync button. Changes need a token that can write: with the gh CLI, `gh auth refresh -s project,repo`; with a classic token, the `project` and `repo` scopes. With the switch off, ProjectShelf only reads.

## Local MCP server (for AI models)

`projectshelf-mcp` lets any local MCP client (Claude Desktop, Claude Code, Cursor, local models behind an MCP-capable runner) ask about your projects and the board. It reads ProjectShelf's local cache, so the client needs no GitHub token or setup of its own. By default it is read-only: it changes nothing on disk or on GitHub.

Build it once:

```bash
cargo build --release -p projectshelf_mcp
# binary: target/release/projectshelf-mcp
```

**Claude Code:**

```bash
claude mcp add projectshelf -- /path/to/ProjectShelf/target/release/projectshelf-mcp
```

**Claude Desktop** (`~/.config/Claude/claude_desktop_config.json`) or **Cursor** (`~/.cursor/mcp.json`):

```json
{
  "mcpServers": {
    "projectshelf": {
      "command": "/path/to/ProjectShelf/target/release/projectshelf-mcp"
    }
  }
}
```

Tools:

| Tool | What it answers |
|---|---|
| `board_summary` | When the board was last synced, open items per status, what's waiting on Ed, which repos are busiest |
| `list_board_items` | Board items, filtered by `status`, `repo`, `waiting_on_ed`, `include_done`, `limit` |
| `waiting_on_ed` | Open items labelled `waiting-on-ed`, by repo |
| `list_projects` | Projects in `~/Projects` with git state, language, roadmap progress and open board items (`query` filters by name) |
| `get_project` | One project in full: health, languages, notes, tags, open `ROADMAP.md` sections and its board items |
| `sync_board` | Fetch a fresh copy of the board from GitHub (read-only; needs the token described above) |

**Letting a model change the board.** Add `--allow-writes` to the command, for example `claude mcp add projectshelf -- /path/to/projectshelf-mcp --allow-writes`, or `"args": ["--allow-writes"]` in the JSON config. Three more tools appear, acting on GitHub as the token's owner (the token needs the scopes above):

| Tool | What it does |
|---|---|
| `set_item_status` | Move an item (`ProjectShelf#10`, `owner/repo#10` or its URL) to another status |
| `set_waiting_on_ed` | Add or remove the `waiting-on-ed` label |
| `comment_on_item` | Comment on the item's issue or PR |

Without the flag these tools aren't offered, and calls to them are refused.

Data is as fresh as the last sync by the app, `projectshelf-board sync` or `sync_board`; `board_summary` says when the copy is more than 6 hours old. Projects come from the app's last scan, so open ProjectShelf once before using it.

## Data Storage

- **Database**: `~/.local/share/projman/projman.sqlite`
- **Settings**: `~/.local/share/projman/settings.toml`

## Roadmap

See [`ROADMAP.md`](ROADMAP.md) — the canonical roadmap (M1–M10 shipped; what's next + backlog).

## Tech Stack

- **Look**: a custom dark theme (`crates/projectshelf_ui/src/theme.rs`), Noto Sans bundled (SIL OFL, `crates/projectshelf_ui/assets/fonts/OFL.txt`) and [Phosphor](https://phosphoricons.com) icons via `egui-phosphor`, so nothing depends on an emoji font

- **UI**: [egui](https://github.com/emilk/egui) via eframe
- **Database**: [rusqlite](https://github.com/rusqlite/rusqlite) (SQLite)
- **GitHub**: GraphQL API via [ureq](https://github.com/algesten/ureq) (blocking, no async runtime)
- **Git**: CLI subprocess calls (reliable across systems)

## License

MIT