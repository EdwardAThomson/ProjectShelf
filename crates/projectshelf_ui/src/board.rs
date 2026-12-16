//! The GitHub board: background sync, the top-level Board screen, the
//! per-project Board tab, and the list-row badge counts.
//!
//! Data comes from the `board_items` cache that `projectshelf_github` fills;
//! the UI never blocks on the network. Read-only unless "Allow changes to
//! the board" is on in Settings: then a right-click on a card can move it to
//! another Status or toggle waiting-on-ed, on a background thread.

use eframe::egui;
use projectshelf_github::{
    BoardCache, BoardItem, BoardMeta, BoardRef, IssueProgress, ItemFilter, ItemKind, RepoCounts,
    STATUS_ORDER, SyncSummary, WAITING_LABEL, active_repos, counts_by_repo, group_by_status,
    now_unix, progress_by_repo, spawn_sync,
};
use std::collections::HashMap;
use std::sync::mpsc::Receiver;

/// Sync on startup when the cache is older than this.
const STALE_AFTER_SECS: i64 = 15 * 60;

const CARD_WIDTH: f32 = 260.0;

pub struct BoardState {
    pub board: BoardRef,
    cache: Option<BoardCache>,
    pub items: Vec<BoardItem>,
    pub meta: Option<BoardMeta>,
    pub counts: HashMap<String, RepoCounts>,
    /// Issue-based roadmap progress per repo (lowercased `owner/name`).
    pub progress: HashMap<String, IssueProgress>,
    repos: Vec<String>,
    /// Statuses for the "Move to" menu: those in use on this board, in
    /// board order.
    statuses: Vec<String>,
    sync_rx: Option<Receiver<Result<SyncSummary, String>>>,
    pub last_error: Option<String>,
    pub warnings: Vec<String>,
    /// Board-screen filters.
    filter: ItemFilter,
    /// Bumped whenever `items` change, so the project list can rebuild badges.
    pub version: u64,
    /// "Allow changes to the board" from Settings.
    pub allow_writes: bool,
    write_rx: Option<Receiver<Result<String, String>>>,
    /// Item id of the change in flight, to show a spinner on its card.
    writing: Option<String>,
    /// Result of the last change, shown under the sync bar.
    write_notice: Option<Result<String, String>>,
}

/// A change picked from a card's right-click menu.
#[derive(Debug, Clone)]
enum Change {
    Status(BoardItem, String),
    Waiting(BoardItem, bool),
}

impl Change {
    fn describe(&self) -> String {
        match self {
            Change::Status(i, s) => format!("{} moved to {s}", i.reference()),
            Change::Waiting(i, true) => format!("{} marked waiting on Ed", i.reference()),
            Change::Waiting(i, false) => format!("{} no longer waiting on Ed", i.reference()),
        }
    }

    /// Apply on GitHub and mirror into the cache. Runs off the UI thread.
    fn run(self, board: BoardRef) -> Result<String, String> {
        let done = self.describe();
        let reference = match &self {
            Change::Status(i, _) | Change::Waiting(i, _) => i.reference(),
        };
        let failed = |e: String| format!("Couldn't update {reference}: {e}");
        let token = projectshelf_github::find_token().map_err(|e| failed(e.to_string()))?;
        let client = projectshelf_github::GithubClient::with_token(token);
        let mut cache = BoardCache::open_default().map_err(|e| failed(e.to_string()))?;
        match self {
            Change::Status(item, status) => {
                projectshelf_github::apply_status(&client, &mut cache, &board, &item, &status)
                    .map(|_| ())
            }
            Change::Waiting(item, on) => projectshelf_github::apply_label(
                &client,
                &mut cache,
                &board,
                &item,
                WAITING_LABEL,
                on,
            ),
        }
        .map(|()| done)
        .map_err(|e| failed(e.to_string()))
    }
}

impl BoardState {
    /// Load the cache, and start a sync if it's missing or stale.
    pub fn new() -> Self {
        let board =
            BoardRef::from_env_or_default().unwrap_or_else(|_| BoardRef::new("EdwardAThomson", 1));
        let mut state = BoardState {
            board,
            cache: None,
            items: Vec::new(),
            meta: None,
            counts: HashMap::new(),
            progress: HashMap::new(),
            repos: Vec::new(),
            statuses: Vec::new(),
            sync_rx: None,
            last_error: None,
            warnings: Vec::new(),
            filter: ItemFilter::default(),
            version: 0,
            allow_writes: false,
            write_rx: None,
            writing: None,
            write_notice: None,
        };
        match BoardCache::open_default() {
            Ok(c) => state.cache = Some(c),
            Err(e) => state.last_error = Some(format!("Could not open the board cache: {e}")),
        }
        state.reload();
        let stale = state
            .meta
            .as_ref()
            .is_none_or(|m| now_unix() - m.synced_at > STALE_AFTER_SECS);
        if stale {
            state.start_sync();
        }
        state
    }

    pub fn with_writes(allow_writes: bool) -> Self {
        BoardState {
            allow_writes,
            ..Self::new()
        }
    }

    pub fn is_syncing(&self) -> bool {
        self.sync_rx.is_some()
    }

    pub fn start_sync(&mut self) {
        if self.sync_rx.is_none() {
            self.sync_rx = Some(spawn_sync(self.board.clone()));
        }
    }

    /// Re-read the cache into memory.
    fn reload(&mut self) {
        let Some(cache) = &self.cache else { return };
        self.items = cache.items(&self.board).unwrap_or_default();
        self.meta = cache.meta(&self.board).ok().flatten();
        self.counts = counts_by_repo(&self.items);
        self.progress = progress_by_repo(&self.items);
        self.repos = active_repos(&self.items);
        self.statuses = statuses_in_use(&self.items);
        self.version = self.version.wrapping_add(1);
    }

    /// Start a change on a background thread (one at a time).
    fn start_write(&mut self, change: Change) {
        if self.write_rx.is_some() || !self.allow_writes {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let board = self.board.clone();
        self.writing = Some(match &change {
            Change::Status(i, _) | Change::Waiting(i, _) => i.item_id.clone(),
        });
        self.write_notice = None;
        std::thread::spawn(move || {
            let _ = tx.send(change.run(board));
        });
        self.write_rx = Some(rx);
    }

    fn poll_write(&mut self) {
        let Some(rx) = &self.write_rx else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("The change stopped unexpectedly.".into())
            }
        };
        self.write_rx = None;
        self.writing = None;
        if result.is_ok() {
            self.reload();
        }
        self.write_notice = Some(result);
    }

    /// Drain the sync and write channels. Call once per frame.
    pub fn poll(&mut self) {
        self.poll_write();
        let Some(rx) = &self.sync_rx else { return };
        match rx.try_recv() {
            Ok(Ok(summary)) => {
                self.sync_rx = None;
                self.last_error = None;
                self.warnings = summary.warnings;
                self.reload();
            }
            Ok(Err(e)) => {
                self.sync_rx = None;
                self.last_error = Some(e);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.sync_rx = None;
                self.last_error = Some("The board sync stopped unexpectedly.".into());
            }
        }
    }

    /// Items for one project, by its GitHub web URL.
    pub fn counts_for(&self, github_url: Option<&str>) -> Option<RepoCounts> {
        projectshelf_github::counts_for_url(&self.counts, github_url?)
    }

    /// Issue progress for one project, by its GitHub web URL.
    pub fn progress_for(&self, github_url: Option<&str>) -> Option<&IssueProgress> {
        let slug = projectshelf_github::repo_slug_from_url(github_url?)?;
        self.progress.get(&slug.to_lowercase())
    }

    /// Sync status line plus Sync button.
    fn render_sync_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.is_syncing() {
                ui.spinner();
                ui.label(muted("Syncing with GitHub…"));
            } else {
                if ui
                    .button(format!("{}  Sync", crate::theme::icon::ARROWS_CLOCKWISE))
                    .on_hover_text("Fetch the board from GitHub")
                    .clicked()
                {
                    self.start_sync();
                }
                let when = match &self.meta {
                    Some(m) => format!("Synced {}", ago(m.synced_at)),
                    None => "Never synced".to_string(),
                };
                ui.label(muted(&when));
            }
        });
        if let Some(e) = &self.last_error {
            ui.label(egui::RichText::new(e).color(crate::theme::ALERT));
        }
        if self.write_rx.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(muted("Updating GitHub…"));
            });
        }
        match &self.write_notice {
            Some(Ok(done)) => {
                ui.label(egui::RichText::new(format!("{done}.")).color(crate::theme::GOOD));
            }
            Some(Err(e)) => {
                ui.label(egui::RichText::new(e).color(crate::theme::ALERT));
            }
            None => {}
        }
    }

    fn card_opts(&self, show_repo: bool) -> CardOpts<'_> {
        CardOpts {
            show_repo,
            statuses: &self.statuses,
            editable: self.allow_writes && self.write_rx.is_none(),
            writing: self.writing.as_deref(),
        }
    }

    /// The top-level Board screen: filters, then one column per status.
    pub fn render_screen(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let title = self
                .meta
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_else(|| "Board".into());
            ui.heading(title);
            if let Some(m) = &self.meta
                && ui.link(muted("open on GitHub")).clicked()
            {
                open_url(&m.url);
            }
        });
        self.render_sync_bar(ui);
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label("Project:");
            let current = self.filter.repo.as_deref().map(short_repo).unwrap_or("All");
            egui::ComboBox::from_id_source("board_repo_filter")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.filter.repo.is_none(), "All")
                        .clicked()
                    {
                        self.filter.repo = None;
                    }
                    for repo in &self.repos {
                        let selected = self.filter.repo.as_deref() == Some(repo.as_str());
                        if ui.selectable_label(selected, short_repo(repo)).clicked() {
                            self.filter.repo = Some(repo.clone());
                        }
                    }
                });
            ui.add_space(8.0);
            ui.checkbox(&mut self.filter.waiting_only, "Waiting on Ed");
            ui.checkbox(&mut self.filter.include_done, "Show done");
        });
        ui.separator();

        if self.items.is_empty() {
            ui.add_space(20.0);
            ui.label(if self.is_syncing() {
                "Loading the board…"
            } else {
                "Nothing cached yet. Press Sync once a GitHub token is set up (see the README)."
            });
            return;
        }

        let groups = group_by_status(&self.items, &self.filter);
        if groups.is_empty() {
            ui.label(muted("No items match these filters."));
            return;
        }
        let opts = self.card_opts(self.filter.repo.is_none());
        let mut change = None;
        egui::ScrollArea::horizontal()
            .id_source("board_columns")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for (status, items) in &groups {
                        ui.vertical(|ui| {
                            ui.set_width(CARD_WIDTH);
                            column_header(ui, status, items.len());
                            egui::ScrollArea::vertical()
                                .id_source(("board_col", status.as_str()))
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for item in items {
                                        if let Some(c) = item_card(ui, item, &opts) {
                                            change = Some(c);
                                        }
                                    }
                                });
                        });
                        ui.add_space(6.0);
                    }
                });
            });
        drop(groups);
        if let Some(c) = change {
            self.start_write(c);
        }
    }

    /// The per-project Board tab.
    pub fn render_project_tab(&mut self, ui: &mut egui::Ui, github_url: Option<&str>) {
        self.render_sync_bar(ui);
        ui.add_space(4.0);
        let Some(repo) = github_url.and_then(projectshelf_github::repo_slug_from_url) else {
            ui.label(muted(
                "This project has no GitHub remote, so it has nothing on the board.",
            ));
            return;
        };
        let filter = ItemFilter {
            repo: Some(repo.clone()),
            ..Default::default()
        };
        let groups = group_by_status(&self.items, &filter);
        if groups.is_empty() {
            ui.label(muted(&format!("No open items from {repo} on the board.")));
            return;
        }
        let opts = self.card_opts(false);
        let mut change = None;
        for (status, items) in &groups {
            column_header(ui, status, items.len());
            for item in items {
                if let Some(c) = item_card(ui, item, &opts) {
                    change = Some(c);
                }
            }
            ui.add_space(8.0);
        }
        drop(groups);
        if let Some(c) = change {
            self.start_write(c);
        }
    }
}

/// Status values seen on the board, the usual ones first in their usual
/// order, then any others. Falls back to the usual list for an empty board.
fn statuses_in_use(items: &[BoardItem]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for s in items.iter().filter_map(|i| i.status.as_deref()) {
        if !seen.iter().any(|x| x.eq_ignore_ascii_case(s)) {
            seen.push(s.to_string());
        }
    }
    if seen.is_empty() {
        return STATUS_ORDER.iter().map(|s| s.to_string()).collect();
    }
    let rank = |s: &str| {
        STATUS_ORDER
            .iter()
            .position(|o| o.eq_ignore_ascii_case(s))
            .unwrap_or(STATUS_ORDER.len())
    };
    seen.sort_by_key(|s| rank(s));
    seen
}

fn muted(text: &str) -> egui::RichText {
    crate::theme::caption(text)
}

fn short_repo(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

/// Accent colour per status, so columns read at a glance.
pub fn status_color(status: &str) -> egui::Color32 {
    match status.to_lowercase().as_str() {
        "in progress" => crate::theme::WARN,
        "in review" => crate::theme::PURPLE,
        "ready" | "todo" => crate::theme::INFO,
        "done" => crate::theme::GOOD,
        _ => crate::theme::MUTED,
    }
}

const WAITING_COLOR: egui::Color32 = crate::theme::ALERT;

fn column_header(ui: &mut egui::Ui, status: &str, count: usize) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 5.0, status_color(status));
        ui.label(egui::RichText::new(status).strong());
        ui.label(muted(&count.to_string()));
    });
}

struct CardOpts<'a> {
    show_repo: bool,
    statuses: &'a [String],
    /// Offer the right-click menu.
    editable: bool,
    /// Item id with a change in flight.
    writing: Option<&'a str>,
}

/// One card. Returns a change picked from its right-click menu.
fn item_card(ui: &mut egui::Ui, item: &BoardItem, opts: &CardOpts) -> Option<Change> {
    let show_repo = opts.show_repo;
    let waiting = item.has_label(WAITING_LABEL);
    let stroke_color = if waiting {
        WAITING_COLOR
    } else {
        crate::theme::BORDER
    };
    let frame = egui::Frame::none()
        .fill(crate::theme::SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, stroke_color))
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(10.0, 8.0));
    let resp = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let reference = if show_repo {
                    item.reference()
                } else {
                    item.number
                        .map(|n| format!("#{n}"))
                        .unwrap_or_else(|| item.reference())
                };
                ui.label(muted(&reference));
                match item.kind {
                    ItemKind::PullRequest => {
                        ui.label(pill(
                            if item.is_draft { "draft PR" } else { "PR" },
                            crate::theme::PURPLE,
                        ));
                    }
                    ItemKind::DraftIssue => {
                        ui.label(pill("draft", crate::theme::MUTED));
                    }
                    ItemKind::Redacted => {
                        ui.label(pill("hidden", crate::theme::MUTED));
                    }
                    ItemKind::Issue => {}
                }
                if let Some(state) = item
                    .state
                    .as_deref()
                    .filter(|s| !s.eq_ignore_ascii_case("OPEN"))
                {
                    ui.label(pill(&state.to_lowercase(), crate::theme::MUTED));
                }
                if opts.writing == Some(item.item_id.as_str()) {
                    ui.spinner();
                }
            });
            ui.add(egui::Label::new(egui::RichText::new(&item.title)).wrap());
            let labels: Vec<&String> = item
                .labels
                .iter()
                .filter(|l| !l.to_lowercase().starts_with("area:"))
                .collect();
            if !labels.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for l in labels {
                        let color = if l.eq_ignore_ascii_case(WAITING_LABEL) {
                            WAITING_COLOR
                        } else {
                            crate::theme::MUTED
                        };
                        ui.label(pill(l, color));
                    }
                });
            }
        })
        .response
        .interact(egui::Sense::click());
    let hint = match (&item.url, opts.editable) {
        (Some(url), true) => Some(format!("Open {url}\nRight-click to change")),
        (Some(url), false) => Some(format!("Open {url}")),
        (None, true) => Some("Right-click to change".to_string()),
        (None, false) => None,
    };
    let resp = match hint {
        Some(h) => resp.on_hover_text(h),
        None => resp,
    };
    let mut change = None;
    if opts.editable {
        resp.context_menu(|ui| {
            ui.label(muted("Move to"));
            let current = item.status.as_deref().unwrap_or("");
            for s in opts.statuses {
                let here = s.eq_ignore_ascii_case(current);
                let text = egui::RichText::new(format!("{}  {s}", crate::theme::icon::CIRCLE))
                    .color(if here { crate::theme::FAINT } else { status_color(s) });
                if ui.add_enabled(!here, egui::Button::new(text)).clicked() {
                    change = Some(Change::Status(item.clone(), s.clone()));
                    ui.close_menu();
                }
            }
            if matches!(item.kind, ItemKind::Issue | ItemKind::PullRequest) {
                ui.separator();
                let waiting = item.has_label(WAITING_LABEL);
                let text = if waiting {
                    "No longer waiting on Ed"
                } else {
                    "Mark waiting on Ed"
                };
                if ui.button(text).clicked() {
                    change = Some(Change::Waiting(item.clone(), !waiting));
                    ui.close_menu();
                }
            }
        });
    }
    if resp.clicked()
        && let Some(url) = &item.url
    {
        open_url(url);
    }
    if resp.hovered() && item.url.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.add_space(4.0);
    change
}

fn pill(text: &str, color: egui::Color32) -> egui::RichText {
    egui::RichText::new(format!(" {text} "))
        .small()
        .color(color)
        .background_color(color.gamma_multiply(0.15))
}

fn open_url(url: &str) {
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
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

/// The "from issues" block at the top of the Roadmap tab.
pub fn render_issue_progress(ui: &mut egui::Ui, p: &IssueProgress) {
    let frac = if p.total > 0 {
        p.done as f32 / p.total as f32
    } else {
        0.0
    };
    progress_bar(ui, frac);
    ui.add_space(3.0);
    let mut line = format!(
        "{} / {} issues done · {}%",
        p.done,
        p.total,
        (frac * 100.0).round() as u32
    );
    if p.waiting > 0 {
        line.push_str(&format!(" · {} waiting on Ed", p.waiting));
    }
    ui.label(egui::RichText::new(line).color(crate::theme::MUTED).small());
    if !p.open_by_status.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (status, n) in &p.open_by_status {
                ui.label(pill(&format!("{status} {n}"), status_color(status)));
            }
        });
    }
}

/// The roadmap progress bar (shared look with the ROADMAP.md checkbox bar).
pub fn progress_bar(ui: &mut egui::Ui, frac: f32) {
    let bar_w = ui.available_width().min(380.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, 10.0), egui::Sense::hover());
    let rounding = egui::Rounding::same(5.0);
    ui.painter()
        .rect_filled(rect, rounding, crate::theme::BORDER);
    if frac > 0.0 {
        let filled = egui::Rect::from_min_size(rect.min, egui::vec2(bar_w * frac, rect.height()));
        ui.painter()
            .rect_filled(filled, rounding, crate::theme::GOOD);
    }
}
