//! File watcher thread.

use super::*;

/// Spawn the filesystem watcher thread. Returns a receiver over which batches
/// of re-scanned (changed) projects arrive. The watcher debounces bursts and
/// only re-scans the projects whose files actually changed.
pub(crate) fn spawn_watcher(root: PathBuf, ctx: egui::Context) -> Receiver<Vec<(Project, LanguageBreakdown)>> {
    let (update_tx, update_rx) = channel::<Vec<(Project, LanguageBreakdown)>>();

    thread::spawn(move || {
        let (event_tx, event_rx) = channel::<notify::Event>();
        let mut watcher = match notify::recommended_watcher(
            move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res {
                    let _ = event_tx.send(event);
                }
            },
        ) {
            Ok(w) => w,
            Err(_) => return,
        };
        // Lightweight watching: only each project's root dir (non-recursive)
        // and its `.git` dir, instead of recursively watching the whole tree.
        // Recursive watching of ~/Projects would register one inotify watch per
        // directory — ~100k of them, most inside node_modules/target/.git — which
        // is a huge resource cost and a likely cause of crashes under FS bursts.
        // Trade-off: edits deep inside a project (e.g. src/) won't auto-refresh;
        // commits, dirty state, and project-root changes still do. Use Refresh
        // for a full re-scan.
        let mut watch_count = 0;
        for d in discover_projects(&root) {
            if watcher.watch(&d.path, RecursiveMode::NonRecursive).is_ok() {
                watch_count += 1;
            }
            let git = d.path.join(".git");
            if git.is_dir() && watcher.watch(&git, RecursiveMode::NonRecursive).is_ok() {
                watch_count += 1;
            }
        }
        if watch_count == 0 {
            return;
        }

        loop {
            // Block until something changes, then drain a quiet window so a
            // burst of events (e.g. a git commit or save-all) collapses into
            // one re-scan.
            let first = match event_rx.recv() {
                Ok(e) => e,
                Err(_) => return,
            };
            let mut changed: HashSet<PathBuf> = HashSet::new();
            collect_changed_paths(&first, &mut changed);
            while let Ok(e) = event_rx.recv_timeout(Duration::from_millis(600)) {
                collect_changed_paths(&e, &mut changed);
            }

            let mut project_dirs: HashSet<PathBuf> = HashSet::new();
            for p in &changed {
                if let Some(dir) = find_project_root(p, &root) {
                    project_dirs.insert(dir);
                }
            }
            if project_dirs.is_empty() {
                continue;
            }

            let results: Vec<_> = project_dirs.iter().map(|d| scan_single_project(d)).collect();
            if update_tx.send(results).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });

    update_rx
}

/// Record an event's paths, skipping build/vendor dirs but keeping `.git` so
/// commit and dirty-state changes are still picked up.
pub(crate) fn collect_changed_paths(event: &notify::Event, changed: &mut HashSet<PathBuf>) {
    for path in &event.paths {
        let in_ignored_dir = path.components().any(|c| {
            let s = c.as_os_str().to_string_lossy();
            s != ".git" && IGNORED_DIRS.contains(&s.as_ref())
        });
        if !in_ignored_dir {
            changed.insert(path.clone());
        }
    }
}
