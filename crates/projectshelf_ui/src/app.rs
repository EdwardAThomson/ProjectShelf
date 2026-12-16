mod details;
mod export;
mod list;
mod roadmap;
mod settings;
mod watcher;
mod widgets;

use self::export::*;
use self::settings::*;
use self::watcher::*;
use self::widgets::*;
use crate::board::BoardState;
use eframe::egui;
use notify::{RecursiveMode, Watcher};
use projectshelf_core::{
    config, discover_projects, find_project_root, parse_checklist, scan_projects,
    scan_single_project, Checklist, Database, LanguageBreakdown, Project, ProjectFile, UserMeta,
    IGNORED_DIRS,
};
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub struct ProjectShelfApp {
    projects: Vec<Project>,
    languages: HashMap<String, LanguageBreakdown>,
    selected_idx: Option<usize>,
    search_query: String,
    db: Option<Database>,
    scan_rx: Option<Receiver<Vec<(Project, LanguageBreakdown)>>>,
    scan_tx: Option<Sender<()>>,
    is_scanning: bool,
    sort_mode: SortMode,
    detail_tab: DetailTab,
    user_meta: HashMap<String, UserMeta>,
    tags: HashMap<String, Vec<String>>,
    all_tags: Vec<String>,
    new_tag: String,
    tag_filter: Option<String>,
    show_settings: bool,
    settings_projects_root: String,
    settings_preferred_ide: String,
    export_status: String,
    watch_rx: Option<Receiver<Vec<(Project, LanguageBreakdown)>>>,
    /// Parsed checklist per project_id, re-read on scan/watch (None = no list).
    task_cache: HashMap<String, Option<Checklist>>,
    /// Cached project-list rows + the inputs they were built for. Bumping
    /// `list_version` (on data changes) or changing search/sort/filter rebuilds.
    list_version: u64,
    list_cache: Vec<ListRow>,
    list_key: Option<(u64, String, SortMode, Option<String>)>,
    /// When the user last interacted. While recent, we paint at the display's
    /// refresh rate so interactions land in a single frame; otherwise we idle.
    last_interaction: Option<Instant>,
    /// Background roadmap pre-warm results (project_id → parsed checklist),
    /// merged into `task_cache` so the first Roadmap view of any project is
    /// instant rather than parsing `ROADMAP.md` on the UI thread.
    prewarm_rx: Option<Receiver<Vec<(String, Option<Checklist>)>>>,
    /// Previous window-focus state, so we can force a repaint on focus-gain and
    /// not leave a stale frame after the window was occluded while idle.
    was_focused: bool,
    /// The GitHub board (cache, background sync, Board screen state).
    board: BoardState,
    /// `board.version` the list rows were last built for.
    board_version_seen: u64,
    /// What the central panel shows.
    main_view: MainView,
}

/// The central panel's content.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MainView {
    Project,
    Board,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortMode {
    RecentActivity,
    MostStale,
    Alphabetical,
}

/// Tabs within the details panel for the selected project.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DetailTab {
    Overview,
    Roadmap,
    Board,
    Notes,
}

/// Precomputed display data for one project-list row, so the list isn't rebuilt
/// (and tooltip strings re-allocated) on every frame — only when the underlying
/// data, search, sort, or filter changes.
struct ListRow {
    idx: usize,
    icon: &'static str,
    /// Muted second line: main language · last activity.
    subtitle: String,
    name: String,
    dirty: bool,
    icon_color: egui::Color32,
    pinned: bool,
    task_badge: String,
    task_color: egui::Color32,
    /// Open board items for this project's repo (and how many wait on Ed).
    board_counts: Option<projectshelf_github::RepoCounts>,
    tip: String,
}

impl SortMode {
    fn label(&self) -> &'static str {
        match self {
            SortMode::RecentActivity => "Recent Activity",
            SortMode::MostStale => "Most Stale",
            SortMode::Alphabetical => "Alphabetical",
        }
    }
}

impl ProjectShelfApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::theme::apply(&cc.egui_ctx);
        let db = Database::open().ok();
        let projects = db
            .as_ref()
            .and_then(|d| d.get_all_projects().ok())
            .unwrap_or_default();

        let all_tags = db
            .as_ref()
            .and_then(|d| d.get_all_tags().ok())
            .unwrap_or_default();

        let settings = load_app_settings();

        let mut app = Self {
            projects,
            languages: HashMap::new(),
            selected_idx: None,
            search_query: String::new(),
            db,
            scan_rx: None,
            scan_tx: None,
            is_scanning: false,
            sort_mode: SortMode::RecentActivity,
            detail_tab: DetailTab::Overview,
            user_meta: HashMap::new(),
            tags: HashMap::new(),
            all_tags,
            new_tag: String::new(),
            tag_filter: None,
            show_settings: false,
            settings_projects_root: settings.projects_root,
            settings_preferred_ide: settings.preferred_ide,
            export_status: String::new(),
            watch_rx: None,
            task_cache: HashMap::new(),
            list_version: 0,
            list_cache: Vec::new(),
            list_key: None,
            last_interaction: None,
            prewarm_rx: None,
            was_focused: false,
            board: BoardState::with_writes(settings.allow_board_writes),
            board_version_seen: 0,
            main_view: MainView::Project,
        };

        app.start_scan();
        app.start_watcher(cc.egui_ctx.clone());
        app
    }

    /// Spawn a background thread that watches the projects root and pushes
    /// incremental re-scans of changed projects over a channel.
    fn start_watcher(&mut self, ctx: egui::Context) {
        let root = if self.settings_projects_root.is_empty() {
            config::projects_root()
        } else {
            PathBuf::from(&self.settings_projects_root)
        };
        self.watch_rx = Some(spawn_watcher(root, ctx));
    }

    fn start_scan(&mut self) {
        if self.is_scanning {
            return;
        }

        let (result_tx, result_rx) = channel();
        let (trigger_tx, _trigger_rx) = channel::<()>();

        self.scan_rx = Some(result_rx);
        self.scan_tx = Some(trigger_tx);
        self.is_scanning = true;

        let root = if self.settings_projects_root.is_empty() {
            config::projects_root()
        } else {
            std::path::PathBuf::from(&self.settings_projects_root)
        };

        thread::spawn(move || {
            let projects = scan_projects(&root);
            let _ = result_tx.send(projects);
        });
    }

    fn check_scan_results(&mut self) {
        if let Some(rx) = &self.scan_rx {
            if let Ok(scan_results) = rx.try_recv() {
                let mut projects = Vec::new();
                let mut languages = HashMap::new();

                for (project, lang_breakdown) in scan_results {
                    if let Some(db) = &self.db {
                        let _ = db.upsert_project(&project);
                        let _ = db.upsert_languages(&project.project_id, &lang_breakdown);
                    }

                    // Import notes/description from YAML on scan (DB is otherwise
                    // the source of truth — only fill in fields the DB lacks).
                    if let Some(pf) = ProjectFile::load(Path::new(&project.path)) {
                        let yaml_meta = pf.to_user_meta(&project.project_id);
                        if let Some(db) = &self.db {
                            if let Some(merged) = merge_yaml_meta(db, &yaml_meta) {
                                let _ = db.upsert_user_meta(&merged);
                            }
                        }
                    }

                    languages.insert(project.project_id.clone(), lang_breakdown);
                    projects.push(project);
                }

                if let Some(db) = &self.db {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let _ = db.update_scan_state(now);

                    self.all_tags = db.get_all_tags().unwrap_or_default();
                }

                self.projects = projects;
                self.languages = languages;
                self.user_meta.clear();
                self.tags.clear();
                self.task_cache.clear();
                self.list_version = self.list_version.wrapping_add(1);
                self.is_scanning = false;
                self.scan_rx = None;
                self.start_roadmap_prewarm();
            }
        }
    }

    /// Parse every project's roadmap on a background thread and stash the results
    /// for `check_prewarm_results` to merge into `task_cache`. Keeps the first
    /// Roadmap view instant without doing disk I/O on the UI thread.
    fn start_roadmap_prewarm(&mut self) {
        let targets: Vec<(String, String)> = self
            .projects
            .iter()
            .map(|p| (p.project_id.clone(), p.path.clone()))
            .collect();
        let (tx, rx) = channel();
        self.prewarm_rx = Some(rx);
        thread::spawn(move || {
            let parsed: Vec<(String, Option<Checklist>)> = targets
                .into_iter()
                .map(|(id, path)| (id, parse_checklist(Path::new(&path))))
                .collect();
            let _ = tx.send(parsed);
        });
    }

    /// Merge pre-warmed roadmaps into `task_cache` without clobbering entries a
    /// click or watch update already filled.
    fn check_prewarm_results(&mut self) {
        let parsed = match &self.prewarm_rx {
            Some(rx) => match rx.try_recv() {
                Ok(p) => p,
                Err(_) => return,
            },
            None => return,
        };
        self.prewarm_rx = None;
        for (id, checklist) in parsed {
            self.task_cache.entry(id).or_insert(checklist);
        }
    }

    /// Drain incremental updates from the file watcher and merge them into the
    /// in-memory project list (and DB), without a full rescan.
    fn check_watch_results(&mut self) {
        let updates: Vec<Vec<(Project, LanguageBreakdown)>> = match &self.watch_rx {
            Some(rx) => rx.try_iter().collect(),
            None => return,
        };

        if !updates.is_empty() {
            self.list_version = self.list_version.wrapping_add(1);
        }
        for batch in updates {
            for (project, breakdown) in batch {
                if let Some(db) = &self.db {
                    let _ = db.upsert_project(&project);
                    let _ = db.upsert_languages(&project.project_id, &breakdown);

                    // Import notes/description from YAML, mirroring check_scan_results.
                    if let Some(pf) = ProjectFile::load(Path::new(&project.path)) {
                        let yaml_meta = pf.to_user_meta(&project.project_id);
                        if let Some(merged) = merge_yaml_meta(db, &yaml_meta) {
                            let _ = db.upsert_user_meta(&merged);
                        }
                    }
                }

                self.languages.insert(project.project_id.clone(), breakdown);
                self.task_cache.remove(&project.project_id);
                match self
                    .projects
                    .iter()
                    .position(|p| p.project_id == project.project_id)
                {
                    Some(idx) => self.projects[idx] = project,
                    None => self.projects.push(project),
                }
            }
        }
    }

}

impl eframe::App for ProjectShelfApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.check_scan_results();
        self.check_watch_results();
        self.check_prewarm_results();
        self.board.poll();
        if self.board.is_syncing() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        if self.is_scanning {
            ctx.request_repaint();
        }
        // Poll for the background roadmap pre-warm without spinning a core.
        if self.prewarm_rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        // Snappy interaction without burning CPU at idle. egui is reactive
        // (paints on input), so a click can cost an extra frame or two: waking
        // from idle, plus multi-pass layout settling on the *next* repaint.
        // After any input, keep painting at the display's refresh rate for a
        // short trailing window so the result lands in a single frame; once the
        // window lapses with no input, egui returns to idle (zero CPU).
        // Regaining window focus (e.g. after being occluded while idle) forces a
        // fresh paint so a stale frame can't linger.
        let focused = ctx.input(|i| i.focused);
        if (focused && !self.was_focused) || ctx.input(|i| !i.events.is_empty()) {
            self.last_interaction = Some(Instant::now());
        }
        self.was_focused = focused;
        if self
            .last_interaction
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
        {
            ctx.request_repaint();
        }

        egui::SidePanel::left("project_list")
            .resizable(true)
            .default_width(340.0)
            .min_width(240.0)
            .frame(
                egui::Frame::side_top_panel(&ctx.style())
                    .fill(crate::theme::BG)
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0)),
            )
            .show(ctx, |ui| {
                self.render_project_list(ui);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(20.0, 12.0)),
            )
            .show(ctx, |ui| {
            if !self.show_settings {
                let waiting: usize = self.board.counts.values().map(|c| c.waiting).sum();
                let mut board_label = format!("{}  Board", crate::theme::icon::KANBAN);
                if waiting > 0 {
                    board_label.push_str(&format!("  ·  {waiting} waiting on Ed"));
                }
                crate::theme::tabs(
                    ui,
                    &mut self.main_view,
                    &[
                        (MainView::Project, format!("{}  Project", crate::theme::icon::FOLDER_SIMPLE)),
                        (MainView::Board, board_label),
                    ],
                );
            }
            if self.show_settings {
                self.render_settings(ui);
            } else if self.main_view == MainView::Board {
                self.board.render_screen(ui);
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        self.render_project_details(ui);
                    });
            }
        });
    }
}

/// Fill any DB `user_meta` fields the YAML can supply but the DB is missing
/// (notes, description). Returns the merged meta to upsert, or `None` if the DB
/// already has everything (so no write is needed). The DB stays the source of
/// truth — YAML only seeds empty fields.
fn merge_yaml_meta(db: &Database, yaml_meta: &UserMeta) -> Option<UserMeta> {
    let mut existing = db.get_user_meta(&yaml_meta.project_id).ok()?;
    let mut changed = false;
    if existing.notes.is_empty() && !yaml_meta.notes.is_empty() {
        existing.notes = yaml_meta.notes.clone();
        changed = true;
    }
    if existing.description.is_empty() && !yaml_meta.description.is_empty() {
        existing.description = yaml_meta.description.clone();
        changed = true;
    }
    changed.then_some(existing)
}

