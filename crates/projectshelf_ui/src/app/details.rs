//! Details panel: header, tabs, overview, tags, notes.

use super::*;

impl ProjectShelfApp {
    pub(crate) fn render_project_details(&mut self, ui: &mut egui::Ui) {
        let project = match self.selected_idx.and_then(|i| self.projects.get(i)) {
            Some(p) => p,
            None => {
                ui.centered_and_justified(|ui| {
                    ui.label("Select a project to view details");
                });
                return;
            }
        };

        let pid = project.project_id.clone();
        let is_pinned = self.user_meta.get(&pid).map(|m| m.pinned).unwrap_or(false);
        let mut toggle_pin = false;
        ui.horizontal(|ui| {
            ui.heading(format!("{} {}", project.icon_kind.emoji(), project.name));
            if project.dirty {
                ui.label(egui::RichText::new("●").color(egui::Color32::from_rgb(255, 150, 50)));
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(abbreviate_home(&project.path))
                    .color(egui::Color32::GRAY)
                    .small(),
            );
            // Pin floats to the top-right of the panel.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pin_label = if is_pinned { "📌 Pinned" } else { "📌 Pin" };
                if ui.selectable_label(is_pinned, pin_label).clicked() {
                    toggle_pin = true;
                }
            });
        });

        if toggle_pin {
            let meta = self.user_meta.entry(pid.clone()).or_insert_with(|| UserMeta {
                project_id: pid.clone(),
                ..Default::default()
            });
            meta.pinned = !meta.pinned;
            if let Some(db) = &self.db {
                let _ = db.upsert_user_meta(meta);
            }
            self.list_version = self.list_version.wrapping_add(1);
        }

        ui.separator();

        ui.horizontal(|ui| {
            if colored_button(ui, "📂 Open Folder", egui::Color32::from_rgb(100, 149, 237)).clicked() {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&project.path)
                    .spawn();
            }
            if colored_button(ui, "💻 Terminal", egui::Color32::from_rgb(80, 80, 80)).clicked() {
                let _ = std::process::Command::new("x-terminal-emulator")
                    .current_dir(&project.path)
                    .spawn()
                    .or_else(|_| {
                        std::process::Command::new("gnome-terminal")
                            .arg("--working-directory")
                            .arg(&project.path)
                            .spawn()
                    })
                    .or_else(|_| {
                        std::process::Command::new("konsole")
                            .arg("--workdir")
                            .arg(&project.path)
                            .spawn()
                    });
            }
            if colored_button(ui, "📝 Open in IDE", egui::Color32::from_rgb(86, 156, 214)).clicked() {
                let path = &project.path;
                let preferred = &self.settings_preferred_ide;
                if !preferred.is_empty() {
                    let _ = std::process::Command::new(preferred)
                        .arg(path)
                        .spawn()
                        .or_else(|_| std::process::Command::new("code").arg(path).spawn());
                } else {
                    let _ = std::process::Command::new("windsurf")
                        .arg(path)
                        .spawn()
                        .or_else(|_| std::process::Command::new("cursor").arg(path).spawn())
                        .or_else(|_| std::process::Command::new("code").arg(path).spawn())
                        .or_else(|_| std::process::Command::new("codium").arg(path).spawn())
                        .or_else(|_| std::process::Command::new("subl").arg(path).spawn())
                        .or_else(|_| std::process::Command::new("atom").arg(path).spawn())
                        .or_else(|_| std::process::Command::new("gedit").arg(path).spawn());
                }
            }
            if let Some(github_url) = &project.github_url {
                if colored_button(ui, "🔗 GitHub", egui::Color32::from_rgb(110, 84, 148)).clicked() {
                    let _ = std::process::Command::new("xdg-open")
                        .arg(github_url)
                        .spawn();
                }
            }
        });

        ui.add_space(6.0);

        // Per-project tabs. Own the project so the tab bodies can take `&mut self`.
        let project = project.clone();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.detail_tab, DetailTab::Overview, "Overview");
            ui.selectable_value(&mut self.detail_tab, DetailTab::Roadmap, "Roadmap");
            let board_label = match self.board.counts_for(project.github_url.as_deref()) {
                Some(c) => format!("Board ({})", c.open),
                None => "Board".to_string(),
            };
            ui.selectable_value(&mut self.detail_tab, DetailTab::Board, board_label);
            ui.selectable_value(&mut self.detail_tab, DetailTab::Notes, "Notes");
        });
        ui.separator();

        match self.detail_tab {
            DetailTab::Overview => self.render_overview(ui, &project),
            DetailTab::Roadmap => self.render_roadmap(ui, &project),
            DetailTab::Board => self.board.render_project_tab(ui, project.github_url.as_deref()),
            DetailTab::Notes => self.render_notes(ui, &project.project_id, &project.path),
        }
    }

    /// "Overview" tab: activity + health side by side, languages, export, and a
    /// collapsed tags editor.
    pub(crate) fn render_overview(&mut self, ui: &mut egui::Ui, project: &Project) {
        // Description: prefer the ROADMAP.md preamble; fall back to a
        // user-editable box for projects whose roadmap has no preamble.
        let roadmap_desc: Option<(String, String)> = self
            .task_cache
            .entry(project.project_id.clone())
            .or_insert_with(|| parse_checklist(Path::new(&project.path)))
            .as_ref()
            .and_then(|c| c.description.clone().map(|d| (d, c.source.clone())));

        ui.add_space(2.0);
        ui.heading("Description");
        ui.add_space(6.0);
        match roadmap_desc {
            Some((desc, source)) => {
                ui.label(
                    egui::RichText::new(desc)
                        .color(egui::Color32::from_rgb(205, 205, 212)),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!("from {source}"))
                        .small()
                        .italics()
                        .color(egui::Color32::from_rgb(120, 120, 125)),
                );
            }
            None => {
                if !self.user_meta.contains_key(&project.project_id) {
                    if let Some(db) = &self.db {
                        if let Ok(meta) = db.get_user_meta(&project.project_id) {
                            self.user_meta.insert(project.project_id.clone(), meta);
                        }
                    }
                }
                let meta = self
                    .user_meta
                    .entry(project.project_id.clone())
                    .or_insert_with(|| UserMeta {
                        project_id: project.project_id.clone(),
                        ..Default::default()
                    });
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut meta.description)
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .hint_text("Add a short description (no ROADMAP.md preamble found)…"),
                );
                if resp.changed() {
                    if let Some(db) = &self.db {
                        let _ = db.upsert_user_meta(meta);
                    }
                }
            }
        }
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);

        // Activity (left) and Health (right), side by side.
        ui.columns(2, |cols| {
            cols[0].heading("Activity");
            egui::Grid::new("activity_grid")
                .num_columns(2)
                .spacing([16.0, 4.0])
                .show(&mut cols[0], |ui| {
                    ui.label("Last Seen:");
                    ui.label(format_timestamp(project.last_seen));
                    ui.end_row();

                    if let Some(ts) = project.last_commit_ts {
                        ui.label("Last Commit:");
                        ui.label(format_timestamp(ts));
                        ui.end_row();
                    }

                    if let Some(ts) = project.last_fs_activity_ts {
                        ui.label("Last FS Activity:");
                        ui.label(format_timestamp(ts));
                        ui.end_row();
                    }

                    if let Some(branch) = &project.branch {
                        ui.label("Branch:");
                        ui.label(branch);
                        ui.end_row();
                    }

                    ui.label("Dirty:");
                    if project.dirty {
                        ui.label(
                            egui::RichText::new("Yes ●")
                                .color(egui::Color32::from_rgb(255, 150, 50)),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("No ✓")
                                .color(egui::Color32::from_rgb(100, 200, 100)),
                        );
                    }
                    ui.end_row();
                });

            cols[1].heading("Health");
            let health = project.health;
            health_badge(&mut cols[1], "README", health.has_readme);
            health_badge(&mut cols[1], "License", health.has_license);
            health_badge(&mut cols[1], "Tests", health.has_tests);
            health_badge(&mut cols[1], "CI", health.has_ci);
        });

        ui.add_space(4.0);
        ui.separator();
        ui.heading("Languages");

        if let Some(breakdown) = self.languages.get(&project.project_id) {
            let top_langs = breakdown.top_n(5);
            if top_langs.is_empty() {
                ui.label("No code files detected");
            } else {
                for (lang, bytes, pct) in top_langs {
                    ui.horizontal(|ui| {
                        let bar_width = 100.0;
                        let filled_width = bar_width * (pct / 100.0);

                        let (rect, _response) = ui.allocate_exact_size(
                            egui::vec2(bar_width, 14.0),
                            egui::Sense::hover(),
                        );

                        ui.painter().rect_filled(
                            rect,
                            2.0,
                            egui::Color32::from_rgb(60, 60, 60),
                        );

                        let filled_rect = egui::Rect::from_min_size(
                            rect.min,
                            egui::vec2(filled_width, rect.height()),
                        );
                        ui.painter().rect_filled(
                            filled_rect,
                            2.0,
                            language_color(lang),
                        );

                        ui.label(format!("{} ({:.1}%)", lang, pct));
                        ui.label(egui::RichText::new(format_bytes(bytes)).color(egui::Color32::GRAY));
                    });
                }
            }
        } else if let Some(lang) = &project.primary_language {
            ui.label(lang);
        } else {
            ui.label("No language data");
        }

        ui.add_space(6.0);
        ui.menu_button("⬇ Export", |ui| {
            if ui.button("Markdown (.md)").clicked() {
                self.export_single(ExportFormat::Markdown, project);
                ui.close_menu();
            }
            if ui.button("CSV (.csv)").clicked() {
                self.export_single(ExportFormat::Csv, project);
                ui.close_menu();
            }
        });

        ui.add_space(8.0);
        egui::CollapsingHeader::new("Tags")
            .default_open(false)
            .show(ui, |ui| {
                self.render_tags(ui, &project.project_id);
            });
    }

    /// Tags editor for a project. Tucked into a collapsed section at the bottom
    /// of the details panel — low-priority for now.
    pub(crate) fn render_tags(&mut self, ui: &mut egui::Ui, project_id: &str) {
        let pid = project_id.to_string();
        if !self.tags.contains_key(&pid) {
            if let Some(db) = &self.db {
                if let Ok(t) = db.get_tags(&pid) {
                    self.tags.insert(pid.clone(), t);
                }
            }
        }

        let current_tags: Vec<String> = self.tags.get(&pid).cloned().unwrap_or_default();

        ui.horizontal_wrapped(|ui| {
            let mut tag_to_remove = None;
            for tag in &current_tags {
                ui.label(
                    egui::RichText::new(tag)
                        .background_color(egui::Color32::from_rgb(60, 80, 120))
                        .color(egui::Color32::from_rgb(200, 210, 230)),
                );
                if ui.small_button("×").clicked() {
                    tag_to_remove = Some(tag.clone());
                }
            }
            if let Some(tag) = tag_to_remove {
                if let Some(db) = &self.db {
                    let _ = db.remove_tag(&pid, &tag);
                }
                if let Some(t) = self.tags.get_mut(&pid) {
                    t.retain(|x| x != &tag);
                }
                self.all_tags = self
                    .db
                    .as_ref()
                    .and_then(|d| d.get_all_tags().ok())
                    .unwrap_or_default();
                self.list_version = self.list_version.wrapping_add(1);
            }
        });

        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.new_tag);
            if ui.small_button("+ Tag").clicked() && !self.new_tag.trim().is_empty() {
                let tag = self.new_tag.trim().to_lowercase();
                if let Some(db) = &self.db {
                    let _ = db.add_tag(&pid, &tag);
                }
                self.tags.entry(pid.clone()).or_default().push(tag.clone());
                if !self.all_tags.contains(&tag) {
                    self.all_tags.push(tag);
                    self.all_tags.sort();
                }
                self.new_tag.clear();
                self.list_version = self.list_version.wrapping_add(1);
            }
        });
    }

    /// Read-only view of the project's `ROADMAP.md` checklist. The file is the
    /// source of truth; we never write back. Parsed result is cached per project
    /// and invalidated on scan/watch. The item list is independently scrollable.
    pub(crate) fn render_notes(&mut self, ui: &mut egui::Ui, project_id: &str, project_path: &str) {
        ui.horizontal(|ui| {
            ui.heading("Notes");
            if ui.small_button("💾 Save to file").clicked() {
                self.save_project_file(project_id, project_path);
            }
        });

        if !self.user_meta.contains_key(project_id) {
            if let Some(db) = &self.db {
                if let Ok(meta) = db.get_user_meta(project_id) {
                    self.user_meta.insert(project_id.to_string(), meta);
                }
            }
        }

        let meta = self
            .user_meta
            .entry(project_id.to_string())
            .or_insert_with(|| UserMeta {
                project_id: project_id.to_string(),
                ..Default::default()
            });

        let response = ui.add(
            egui::TextEdit::multiline(&mut meta.notes)
                .desired_width(f32::INFINITY)
                .desired_rows(4)
                .hint_text("Add notes about this project..."),
        );

        if response.changed() {
            if let Some(db) = &self.db {
                let _ = db.upsert_user_meta(meta);
            }
        }
    }

    pub(crate) fn save_project_file(&self, project_id: &str, project_path: &str) {
        let user_meta = self
            .user_meta
            .get(project_id)
            .cloned()
            .unwrap_or_else(|| UserMeta {
                project_id: project_id.to_string(),
                ..Default::default()
            });

        // Preserve any existing milestones in the YAML; update notes/description/pinned.
        let mut proj_file = ProjectFile::load(Path::new(project_path)).unwrap_or_default();
        proj_file.notes = user_meta.notes;
        proj_file.description = user_meta.description;
        proj_file.pinned = user_meta.pinned;
        let _ = proj_file.save(Path::new(project_path));
    }

}
