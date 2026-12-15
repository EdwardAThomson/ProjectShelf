//! Details panel: header, tabs, overview, tags, notes.

use super::*;
use crate::theme;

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
        let icon_color = match project.primary_language.as_deref() {
            Some(lang) => language_color(lang),
            None => icon_kind_color(project.icon_kind.as_str()),
        };
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(theme::kind_icon(&project.icon_kind))
                    .size(24.0)
                    .color(icon_color),
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.heading(&project.name);
                    if project.dirty {
                        theme::dot(ui, theme::WARN, 4.0).on_hover_text("Uncommitted changes");
                    }
                });
                let mut sub = abbreviate_home(&project.path);
                if let Some(b) = &project.branch {
                    sub.push_str(&format!("   {}  {b}", theme::icon::GIT_BRANCH));
                }
                ui.label(theme::caption(sub));
            });
            // Pin floats to the top-right of the panel.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pin_label = if is_pinned {
                    format!("{}  Pinned", theme::icon::PUSH_PIN)
                } else {
                    format!("{}  Pin", theme::icon::PUSH_PIN)
                };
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

        ui.add_space(8.0);

        ui.horizontal(|ui| {
            if theme::icon_button(ui, theme::icon::FOLDER_OPEN, "Open folder").clicked() {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&project.path)
                    .spawn();
            }
            if theme::icon_button(ui, theme::icon::TERMINAL_WINDOW, "Terminal").clicked() {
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
            if theme::icon_button(ui, theme::icon::CODE, "Open in IDE").clicked() {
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
                if theme::icon_button(ui, theme::icon::GITHUB_LOGO, "GitHub").clicked() {
                    let _ = std::process::Command::new("xdg-open")
                        .arg(github_url)
                        .spawn();
                }
            }
        });

        ui.add_space(14.0);

        // Per-project tabs. Own the project so the tab bodies can take `&mut self`.
        let project = project.clone();
        let board_label = match self.board.counts_for(project.github_url.as_deref()) {
            Some(c) => format!("Board  {}", c.open),
            None => "Board".to_string(),
        };
        theme::tabs(
            ui,
            &mut self.detail_tab,
            &[
                (DetailTab::Overview, "Overview".to_string()),
                (DetailTab::Roadmap, "Roadmap".to_string()),
                (DetailTab::Board, board_label),
                (DetailTab::Notes, "Notes".to_string()),
            ],
        );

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

        ui.label(crate::theme::section("Description"));
        ui.add_space(4.0);
        match roadmap_desc {
            Some((desc, source)) => {
                ui.label(
                    egui::RichText::new(desc)
                        .color(crate::theme::TEXT),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!("from {source}"))
                        .small()
                        .italics()
                        .color(crate::theme::FAINT),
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
            theme::card(&mut cols[0], |ui| {
                ui.label(theme::section("Activity"));
                ui.add_space(4.0);
                egui::Grid::new("activity_grid")
                    .num_columns(2)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        let row = |ui: &mut egui::Ui, k: &str, v: String| {
                            ui.label(theme::muted(k));
                            ui.label(v);
                            ui.end_row();
                        };
                        if let Some(ts) = project.last_commit_ts {
                            row(ui, "Last commit", format_timestamp(ts));
                        }
                        if let Some(ts) = project.last_fs_activity_ts {
                            row(ui, "Last file change", format_timestamp(ts));
                        }
                        row(ui, "Last scanned", format_timestamp(project.last_seen));
                        if let Some(branch) = &project.branch {
                            row(ui, "Branch", branch.clone());
                        }
                        ui.label(theme::muted("Working tree"));
                        if project.dirty {
                            ui.label(egui::RichText::new("Uncommitted changes").color(theme::WARN));
                        } else {
                            ui.label(egui::RichText::new("Clean").color(theme::GOOD));
                        }
                        ui.end_row();
                    });
            });

            theme::card(&mut cols[1], |ui| {
                ui.label(theme::section("Health"));
                ui.add_space(4.0);
                let health = project.health;
                health_badge(ui, "README", health.has_readme);
                health_badge(ui, "License", health.has_license);
                health_badge(ui, "Tests", health.has_tests);
                health_badge(ui, "CI", health.has_ci);
            });
        });

        ui.add_space(8.0);
        theme::card(ui, |ui| {
        ui.label(theme::section("Languages"));
        ui.add_space(4.0);

        if let Some(breakdown) = self.languages.get(&project.project_id) {
            let top_langs = breakdown.top_n(5);
            if top_langs.is_empty() {
                ui.label("No code files detected");
            } else {
                // One stacked bar, then a legend.
                let w = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 8.0), egui::Sense::hover());
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, 4.0, theme::BORDER);
                let mut x = rect.left();
                for (lang, _, pct) in &top_langs {
                    let seg_w = w * (pct / 100.0);
                    let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(seg_w, rect.height()));
                    painter.rect_filled(seg, 0.0, language_color(lang));
                    x += seg_w;
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    for (lang, bytes, pct) in &top_langs {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            theme::dot(ui, language_color(lang), 4.5);
                            ui.label(lang.to_string());
                            ui.label(theme::caption(format!("{pct:.1}%  ·  {}", format_bytes(*bytes))));
                        });
                    }
                });
            }
        } else if let Some(lang) = &project.primary_language {
            ui.label(lang);
        } else {
            ui.label("No language data");
        }
        });

        ui.add_space(6.0);
        ui.menu_button(format!("{}  Export", theme::icon::DOWNLOAD_SIMPLE), |ui| {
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
                if ui.small_button(theme::icon::X).clicked() {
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
            ui.label(crate::theme::section("Notes"));
            if ui.small_button(format!("{}  Save to file", theme::icon::FLOPPY_DISK)).clicked() {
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
