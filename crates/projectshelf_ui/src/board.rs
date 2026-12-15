//! The GitHub board: background sync, the top-level Board screen, the
//! per-project Board tab, and the list-row badge counts.
//!
//! Read-only. Data comes from the `board_items` cache that
//! `projectshelf_github` fills; the UI never blocks on the network.

use eframe::egui;
use projectshelf_github::{
    BoardCache, BoardItem, BoardMeta, BoardRef, IssueProgress, ItemFilter, ItemKind, RepoCounts,
    SyncSummary, WAITING_LABEL, active_repos, counts_by_repo, group_by_status, now_unix,
    progress_by_repo, spawn_sync,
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
    sync_rx: Option<Receiver<Result<SyncSummary, String>>>,
    pub last_error: Option<String>,
    pub warnings: Vec<String>,
    /// Board-screen filters.
    filter: ItemFilter,
    /// Bumped whenever `items` change, so the project list can rebuild badges.
    pub version: u64,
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
            sync_rx: None,
            last_error: None,
            warnings: Vec::new(),
            filter: ItemFilter::default(),
            version: 0,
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
        self.version = self.version.wrapping_add(1);
    }

    /// Drain the sync channel. Call once per frame.
    pub fn poll(&mut self) {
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
                    .button("⟳ Sync")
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
            ui.label(egui::RichText::new(e).color(egui::Color32::from_rgb(230, 120, 110)));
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
        let show_repo = self.filter.repo.is_none();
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
                                        item_card(ui, item, show_repo);
                                    }
                                });
                        });
                        ui.add_space(6.0);
                    }
                });
            });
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
        for (status, items) in &groups {
            column_header(ui, status, items.len());
            for item in items {
                item_card(ui, item, false);
            }
            ui.add_space(8.0);
        }
    }
}

fn muted(text: &str) -> egui::RichText {
    egui::RichText::new(text).color(egui::Color32::GRAY).small()
}

fn short_repo(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

/// Accent colour per status, so columns read at a glance.
pub fn status_color(status: &str) -> egui::Color32 {
    match status.to_lowercase().as_str() {
        "in progress" => egui::Color32::from_rgb(225, 190, 90),
        "in review" => egui::Color32::from_rgb(170, 130, 230),
        "ready" | "todo" => egui::Color32::from_rgb(110, 160, 240),
        "done" => egui::Color32::from_rgb(120, 190, 130),
        _ => egui::Color32::from_gray(150),
    }
}

const WAITING_COLOR: egui::Color32 = egui::Color32::from_rgb(230, 120, 110);

fn column_header(ui: &mut egui::Ui, status: &str, count: usize) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 5.0, status_color(status));
        ui.label(egui::RichText::new(status).strong());
        ui.label(muted(&count.to_string()));
    });
}

fn item_card(ui: &mut egui::Ui, item: &BoardItem, show_repo: bool) {
    let waiting = item.has_label(WAITING_LABEL);
    let stroke_color = if waiting {
        WAITING_COLOR
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    };
    let frame = egui::Frame::none()
        .fill(ui.visuals().faint_bg_color)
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
                            egui::Color32::from_rgb(170, 130, 230),
                        ));
                    }
                    ItemKind::DraftIssue => {
                        ui.label(pill("draft", egui::Color32::from_gray(150)));
                    }
                    ItemKind::Redacted => {
                        ui.label(pill("hidden", egui::Color32::from_gray(150)));
                    }
                    ItemKind::Issue => {}
                }
                if let Some(state) = item
                    .state
                    .as_deref()
                    .filter(|s| !s.eq_ignore_ascii_case("OPEN"))
                {
                    ui.label(pill(&state.to_lowercase(), egui::Color32::from_gray(150)));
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
                            egui::Color32::from_gray(160)
                        };
                        ui.label(pill(l, color));
                    }
                });
            }
        })
        .response
        .interact(egui::Sense::click());
    let resp = if let Some(url) = &item.url {
        resp.on_hover_text(format!("Open {url}"))
    } else {
        resp
    };
    if resp.clicked()
        && let Some(url) = &item.url
    {
        open_url(url);
    }
    if resp.hovered() && item.url.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.add_space(4.0);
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
    ui.label(
        egui::RichText::new(line)
            .color(egui::Color32::from_rgb(165, 165, 170))
            .small(),
    );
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
        .rect_filled(rect, rounding, egui::Color32::from_rgb(48, 50, 54));
    if frac > 0.0 {
        let filled = egui::Rect::from_min_size(rect.min, egui::vec2(bar_w * frac, rect.height()));
        ui.painter()
            .rect_filled(filled, rounding, egui::Color32::from_rgb(96, 176, 112));
    }
}
