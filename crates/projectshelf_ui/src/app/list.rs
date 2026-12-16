//! Project list: filtering, sorting, rows.

use super::*;
use crate::theme;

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
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.heading("Projects");
            ui.label(theme::caption(self.projects.len().to_string()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(theme::icon::GEAR_SIX).frame(false))
                    .on_hover_text("Settings")
                    .clicked()
                {
                    self.show_settings = !self.show_settings;
                }
                if self.is_scanning {
                    ui.spinner();
                } else if ui
                    .add(egui::Button::new(theme::icon::ARROWS_CLOCKWISE).frame(false))
                    .on_hover_text("Rescan ~/Projects")
                    .clicked()
                {
                    self.start_scan();
                }
            });
        });
        ui.add_space(2.0);

        ui.add(
            egui::TextEdit::singleline(&mut self.search_query)
                .hint_text(format!("{}  Search projects", theme::icon::MAGNIFYING_GLASS))
                .desired_width(f32::INFINITY),
        );

        ui.horizontal(|ui| {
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

            ui.menu_button(format!("{}  Export", theme::icon::DOWNLOAD_SIMPLE), |ui| {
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
                    .color(theme::GOOD)
                    .small(),
            );
        }

        if !self.all_tags.is_empty() {
            ui.horizontal(|ui| {
                let current = self.tag_filter.as_deref().unwrap_or("All tags");
                egui::ComboBox::from_id_source("tag_filter")
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(self.tag_filter.is_none(), "All tags").clicked() {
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
        if new_selection.is_none() {
            new_selection = self.list_cache.first().map(|r| r.idx);
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for row in &self.list_cache {
                    let is_selected = new_selection == Some(row.idx);
                    if list_row(ui, row, is_selected).clicked() {
                        new_selection = Some(row.idx);
                        self.main_view = MainView::Project;
                    }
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
                icon: theme::kind_icon(&p.icon_kind),
                subtitle: {
                    let lang = p.primary_language.as_deref().unwrap_or("No code");
                    match p.activity_ts() {
                        ts if ts > 0 => format!("{lang} · {}", format_timestamp(ts)),
                        _ => lang.to_string(),
                    }
                },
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

const ROW_HEIGHT: f32 = 46.0;

/// One project row: icon, name and a muted subtitle on the left; badges
/// right-aligned so they line up down the list. Painted directly so every
/// row has the same height and the columns align.
fn list_row(ui: &mut egui::Ui, row: &ListRow, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
    let resp = resp.on_hover_ui(|ui| tooltip_body(ui, &row.tip));
    let painter = ui.painter_at(rect);
    let fill = if selected {
        theme::ACCENT_DIM
    } else if resp.hovered() {
        theme::SURFACE
    } else {
        egui::Color32::TRANSPARENT
    };
    painter.rect_filled(rect, egui::Rounding::same(6.0), fill);
    if selected {
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 8.0), egui::vec2(3.0, rect.height() - 16.0));
        painter.rect_filled(bar, egui::Rounding::same(2.0), theme::ACCENT);
    }

    let left = rect.left() + 12.0;
    let mid = rect.center().y;
    painter.text(
        egui::pos2(left + 9.0, mid),
        egui::Align2::CENTER_CENTER,
        row.icon,
        egui::FontId::proportional(18.0),
        row.icon_color,
    );

    // Right-hand badges: roadmap on the name line, board on the subtitle
    // line, both right-aligned so they form columns down the list.
    let small = egui::FontId::proportional(12.0);
    let badge = |text: String, color: egui::Color32, right: f32, y: f32| -> f32 {
        let galley = painter.layout_no_wrap(text, small.clone(), color);
        let size = galley.size() + egui::vec2(12.0, 2.0);
        let r = egui::Rect::from_min_size(egui::pos2(right - size.x, y - size.y / 2.0), size);
        painter.rect_filled(r, egui::Rounding::same(8.0), color.gamma_multiply(0.15));
        painter.galley(r.min + egui::vec2(6.0, 1.0), galley, color);
        r.left()
    };
    let right = rect.right() - 10.0;
    let line1 = mid - 9.0;
    let line2 = mid + 10.0;
    let mut x1 = right;
    let mut x2 = right;
    if !row.task_badge.is_empty() {
        x1 = badge(format!("{} {}", theme::icon::LIST_CHECKS, row.task_badge), row.task_color, right, line1) - 6.0;
    }
    if let Some(c) = row.board_counts {
        let (text, color) = if c.waiting > 0 {
            (format!("{} open · {} waiting", c.open, c.waiting), theme::ALERT)
        } else {
            (format!("{} open", c.open), theme::PURPLE)
        };
        x2 = badge(text, color, right, line2) - 6.0;
    }

    // Name and subtitle, clipped before the badges.
    let text_left = left + 28.0;
    let name_painter = painter.with_clip_rect(egui::Rect::from_x_y_ranges(
        text_left..=x1.max(text_left + 40.0),
        rect.y_range(),
    ));
    let sub_painter = painter.with_clip_rect(egui::Rect::from_x_y_ranges(
        text_left..=x2.max(text_left + 40.0),
        rect.y_range(),
    ));
    let mut name = row.name.clone();
    if row.pinned {
        name = format!("{} {name}", theme::icon::PUSH_PIN);
    }
    let name_color = if selected { theme::TEXT_STRONG } else { theme::TEXT };
    let name_galley = name_painter.layout_no_wrap(
        name,
        egui::FontId::new(14.0, theme::semibold()),
        name_color,
    );
    let name_w = name_galley.size().x;
    let name_h = name_galley.size().y;
    name_painter.galley(egui::pos2(text_left, line1 - name_h / 2.0), name_galley, name_color);
    if row.dirty {
        name_painter.circle_filled(
            egui::pos2(text_left + name_w + 8.0, line1),
            3.5,
            theme::WARN,
        );
    }
    sub_painter.text(
        egui::pos2(text_left, line2),
        egui::Align2::LEFT_CENTER,
        &row.subtitle,
        egui::FontId::proportional(12.0),
        theme::MUTED,
    );
    resp
}
