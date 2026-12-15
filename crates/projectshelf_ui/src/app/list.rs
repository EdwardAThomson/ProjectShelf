//! Project list: filtering, sorting, rows.

use super::*;

impl ProjectShelfApp {
    pub(crate) fn filtered_project_indices(&self) -> Vec<usize> {
        let query = self.search_query.to_lowercase();
        let mut filtered: Vec<_> = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                let text_match = query.is_empty()
                    || p.name.to_lowercase().contains(&query)
                    || p.path.to_lowercase().contains(&query);

                let tag_match = match &self.tag_filter {
                    Some(tag) => self
                        .tags
                        .get(&p.project_id)
                        .map(|t| t.contains(tag))
                        .unwrap_or(false),
                    None => true,
                };

                text_match && tag_match
            })
            .collect();

        match self.sort_mode {
            SortMode::RecentActivity => {
                filtered.sort_by(|a, b| b.1.activity_ts().cmp(&a.1.activity_ts()));
            }
            SortMode::MostStale => {
                filtered.sort_by(|a, b| a.1.activity_ts().cmp(&b.1.activity_ts()));
            }
            SortMode::Alphabetical => {
                filtered.sort_by(|a, b| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()));
            }
        }

        // Pinned projects float to top
        let pinned_set: HashSet<String> = self
            .user_meta
            .iter()
            .filter(|(_, m)| m.pinned)
            .map(|(id, _)| id.clone())
            .collect();

        filtered.sort_by(|a, b| {
            let a_pinned = pinned_set.contains(&a.1.project_id);
            let b_pinned = pinned_set.contains(&b.1.project_id);
            b_pinned.cmp(&a_pinned)
        });

        filtered.into_iter().map(|(idx, _)| idx).collect()
    }

    pub(crate) fn render_project_list(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Projects");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("⚙").clicked() {
                    self.show_settings = !self.show_settings;
                }
            });
        });

        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.text_edit_singleline(&mut self.search_query);
        });

        ui.horizontal(|ui| {
            ui.label("Sort:");
            egui::ComboBox::from_id_source("sort_mode")
                .selected_text(self.sort_mode.label())
                .show_ui(ui, |ui: &mut egui::Ui| {
                    ui.selectable_value(
                        &mut self.sort_mode,
                        SortMode::RecentActivity,
                        "Recent Activity",
                    );
                    ui.selectable_value(&mut self.sort_mode, SortMode::MostStale, "Most Stale");
                    ui.selectable_value(
                        &mut self.sort_mode,
                        SortMode::Alphabetical,
                        "Alphabetical",
                    );
                });

            if self.is_scanning {
                ui.spinner();
            } else if ui.button("⟳ Refresh").clicked() {
                self.start_scan();
            }
            ui.menu_button("⬇ Export", |ui| {
                if ui.button("Markdown (.md)").clicked() {
                    self.export_report(ExportFormat::Markdown);
                    ui.close_menu();
                }
                if ui.button("CSV (.csv)").clicked() {
                    self.export_report(ExportFormat::Csv);
                    ui.close_menu();
                }
            });
        });

        if !self.export_status.is_empty() {
            ui.label(
                egui::RichText::new(&self.export_status)
                    .color(egui::Color32::from_rgb(100, 200, 100))
                    .small(),
            );
        }

        if !self.all_tags.is_empty() {
            ui.horizontal(|ui| {
                ui.label("Tag:");
                let current = self.tag_filter.as_deref().unwrap_or("All");
                egui::ComboBox::from_id_source("tag_filter")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(self.tag_filter.is_none(), "All").clicked() {
                            self.tag_filter = None;
                        }
                        for tag in &self.all_tags.clone() {
                            let selected = self.tag_filter.as_deref() == Some(tag.as_str());
                            if ui.selectable_label(selected, tag).clicked() {
                                self.tag_filter = Some(tag.clone());
                            }
                        }
                    });
            });
        }

        ui.separator();

        // Load each project's tags once. Insert an entry for every project (even
        // when it has no tags) so the map becomes non-empty after the first pass —
        // otherwise, when no project has tags, this would re-query the DB for all
        // projects on every frame and make scrolling janky.
        if self.tags.is_empty() && !self.projects.is_empty() {
            if let Some(db) = &self.db {
                for p in &self.projects {
                    let t = db.get_tags(&p.project_id).unwrap_or_default();
                    self.tags.insert(p.project_id.clone(), t);
                }
            }
        }

        // Lazy-load user_meta for pinned sorting
        if self.user_meta.is_empty() {
            if let Some(db) = &self.db {
                for p in &self.projects {
                    if let Ok(meta) = db.get_user_meta(&p.project_id) {
                        self.user_meta.insert(p.project_id.clone(), meta);
                    }
                }
            }
        }

        // Rebuild the cached rows only when the data / search / sort / filter
        // changed — not every frame.
        if self.board.version != self.board_version_seen {
            self.board_version_seen = self.board.version;
            self.list_version = self.list_version.wrapping_add(1);
        }
        let key = (
            self.list_version,
            self.search_query.clone(),
            self.sort_mode,
            self.tag_filter.clone(),
        );
        if self.list_key.as_ref() != Some(&key) {
            self.rebuild_list_rows();
            self.list_key = Some(key);
        }

        let mut new_selection = self.selected_idx;

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                for row in &self.list_cache {
                    let is_selected = new_selection == Some(row.idx);
                    let resp = ui.horizontal(|ui| {
                        if row.pinned {
                            ui.label(egui::RichText::new("📌").size(12.0));
                        }
                        ui.label(egui::RichText::new(&row.emoji).color(row.icon_color).size(16.0))
                            .on_hover_ui(|ui| tooltip_body(ui, &row.tip));
                        if ui
                            .selectable_label(is_selected, &row.name)
                            .on_hover_ui(|ui| tooltip_body(ui, &row.tip))
                            .clicked()
                        {
                            new_selection = Some(row.idx);
                            self.main_view = MainView::Project;
                        }
                        if row.dirty {
                            ui.label(
                                egui::RichText::new("●")
                                    .color(egui::Color32::from_rgb(255, 150, 50)),
                            );
                        }
                        if !row.task_badge.is_empty() {
                            ui.label(
                                egui::RichText::new(format!("☑ {}", row.task_badge))
                                    .color(row.task_color)
                                    .small(),
                            );
                        }
                        if let Some(c) = row.board_counts {
                            let (text, color) = if c.waiting > 0 {
                                (
                                    format!("{} on board · {} waiting", c.open, c.waiting),
                                    egui::Color32::from_rgb(230, 120, 110),
                                )
                            } else {
                                (
                                    format!("{} on board", c.open),
                                    egui::Color32::from_rgb(170, 130, 230),
                                )
                            };
                            ui.label(egui::RichText::new(text).color(color).small());
                        }
                    });
                    // Whole-row hover (covers the gaps between widgets too).
                    resp.response.on_hover_ui(|ui| tooltip_body(ui, &row.tip));
                }
            });

        self.selected_idx = new_selection;
    }

    /// Rebuild `list_cache` from the current projects / filter / sort. Called
    /// only when inputs change (tracked by `list_key`), so the per-row work —
    /// including building the tooltip strings — doesn't run every frame.
    pub(crate) fn rebuild_list_rows(&mut self) {
        let indices = self.filtered_project_indices();
        let mut rows = Vec::with_capacity(indices.len());
        for idx in indices {
            let Some(p) = self.projects.get(idx) else {
                continue;
            };
            let pinned = self
                .user_meta
                .get(&p.project_id)
                .map(|m| m.pinned)
                .unwrap_or(false);
            // Roadmap progress: from the repo's board issues when it has any,
            // else from ROADMAP.md checkboxes.
            let issue_progress = self.board.progress_for(p.github_url.as_deref());
            let (done, total, from_issues) = match issue_progress {
                Some(ip) => (ip.done as u32, ip.total as u32, true),
                None => (p.tasks.done, p.tasks.total, false),
            };
            let task_badge = if total > 0 {
                format!("{done}/{total}")
            } else {
                String::new()
            };
            let task_color = roadmap_badge_color(done, total);
            let icon_color = match p.primary_language.as_deref() {
                Some(lang) => language_color(lang),
                None => icon_kind_color(p.icon_kind.as_str()),
            };

            let mut tip = p.name.clone();
            tip.push_str(&format!(
                "\nLanguage: {}",
                p.primary_language.as_deref().unwrap_or("—")
            ));
            if let Some(b) = &p.branch {
                tip.push_str(&format!("\nBranch: {b}"));
            }
            let when = p
                .last_commit_ts
                .map(format_timestamp)
                .unwrap_or_else(|| "—".to_string());
            tip.push_str(&format!("\nLast commit: {when}"));
            if total > 0 {
                tip.push_str(&format!("\nRoadmap: {done}/{total}"));
                tip.push_str(if from_issues {
                    "\n  (issues on the board)"
                } else {
                    "\n  (ROADMAP.md checkboxes)"
                });
            }
            let board_counts = self.board.counts_for(p.github_url.as_deref());
            if let Some(c) = board_counts {
                tip.push_str(&format!("\nBoard: {} open", c.open));
                if c.waiting > 0 {
                    tip.push_str(&format!(", {} waiting on Ed", c.waiting));
                }
            }
            if p.dirty {
                tip.push_str("\n● Uncommitted changes");
            }

            rows.push(ListRow {
                idx,
                emoji: p.icon_kind.emoji().to_string(),
                name: p.name.clone(),
                dirty: p.dirty,
                icon_color,
                pinned,
                task_badge,
                task_color,
                board_counts,
                tip,
            });
        }
        self.list_cache = rows;
    }

}
