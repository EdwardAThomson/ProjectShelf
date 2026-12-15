//! Roadmap tab: issue progress and ROADMAP.md checklist.

use super::*;

impl ProjectShelfApp {
    pub(crate) fn render_roadmap(&mut self, ui: &mut egui::Ui, project: &Project) {
        let (project_id, project_path) = (project.project_id.as_str(), project.path.as_str());
        // Status comes from the repo's issues on the board when it has any;
        // ROADMAP.md is then shown below as the narrative.
        let issue_progress = self.board.progress_for(project.github_url.as_deref()).cloned();
        if let Some(ip) = &issue_progress {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.heading("Roadmap");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new("from issues on the board")
                            .color(egui::Color32::from_rgb(120, 120, 120))
                            .small(),
                    );
                });
            });
            ui.add_space(4.0);
            crate::board::render_issue_progress(ui, ip);
            ui.add_space(4.0);
            if ui.small_button("Show the issues").clicked() {
                self.detail_tab = DetailTab::Board;
            }
            ui.add_space(10.0);
        }
        let checklist = self
            .task_cache
            .entry(project_id.to_string())
            .or_insert_with(|| parse_checklist(Path::new(project_path)));

        let checklist = match checklist {
            Some(c) => c,
            None => {
                if issue_progress.is_some() {
                    return;
                }
                ui.add_space(2.0);
                ui.heading("Roadmap");
                ui.label(
                    egui::RichText::new("No ROADMAP.md found, and no issues on the board")
                        .color(egui::Color32::from_rgb(130, 130, 130))
                        .italics(),
                );
                return;
            }
        };

        let has_issues = issue_progress.is_some();
        ui.horizontal(|ui| {
            if has_issues {
                ui.label(egui::RichText::new(&checklist.source).strong());
            } else {
                ui.heading("Roadmap");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(if has_issues { "narrative and checkboxes" } else { checklist.source.as_str() })
                        .color(egui::Color32::from_rgb(120, 120, 120))
                        .small(),
                );
            });
        });

        // Progress summary + bar.
        let total = checklist.total();
        let done = checklist.done();
        let pct = if total > 0 {
            (done as f32 / total as f32 * 100.0).round() as u32
        } else {
            0
        };
        ui.add_space(4.0);
        let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
        let bar_w = ui.available_width().min(380.0);
        let (rect, _r) = ui.allocate_exact_size(egui::vec2(bar_w, 10.0), egui::Sense::hover());
        let rounding = egui::Rounding::same(5.0);
        ui.painter()
            .rect_filled(rect, rounding, crate::theme::BORDER);
        if frac > 0.0 {
            let filled =
                egui::Rect::from_min_size(rect.min, egui::vec2(bar_w * frac, rect.height()));
            ui.painter()
                .rect_filled(filled, rounding, crate::theme::GOOD);
        }
        ui.add_space(3.0);
        ui.label(
            egui::RichText::new(format!("{done} / {total} done · {pct}%"))
                .color(crate::theme::MUTED)
                .small(),
        );
        ui.add_space(6.0);

        // Scrollable item list, filling the remaining height of the Roadmap tab.
        egui::ScrollArea::vertical()
            .id_source(("roadmap", project_id))
            .max_height(ui.available_height().max(160.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Open items first, grouped by section. Sections are flat but
                // carry a heading `level`; a deeper section is a sub-phase of
                // the nearest shallower one. Show every section with open items
                // plus its ancestor headers (for context), indented by depth so
                // the hierarchy reads clearly.
                let secs = &checklist.sections;
                let parent: Vec<Option<usize>> = (0..secs.len())
                    .map(|i| (0..i).rev().find(|&j| secs[j].level < secs[i].level))
                    .collect();
                let mut show = vec![false; secs.len()];
                for i in 0..secs.len() {
                    if secs[i].items.iter().any(|it| !it.done) {
                        show[i] = true;
                        let mut p = parent[i];
                        while let Some(pi) = p {
                            show[pi] = true;
                            p = parent[pi];
                        }
                    }
                }
                let any_open = show.iter().any(|&s| s);

                let mut first = true;
                for (i, section) in secs.iter().enumerate() {
                    if !show[i] {
                        continue;
                    }
                    if !first {
                        ui.add_space(8.0);
                    }
                    first = false;
                    let depth = section.level.saturating_sub(2);
                    let has_open = section.items.iter().any(|it| !it.done);
                    ui.horizontal(|ui| {
                        if depth > 0 {
                            ui.add_space(16.0 * depth as f32);
                        }
                        ui.vertical(|ui| {
                            if let Some(title) = &section.title {
                                let (text, color) = if section.counted {
                                    (title.clone(), egui::Color32::from_rgb(214, 214, 220))
                                } else {
                                    (
                                        format!("{title}  ·  backlog"),
                                        egui::Color32::from_rgb(135, 135, 140),
                                    )
                                };
                                ui.label(egui::RichText::new(text).strong().color(color));
                                if let Some(desc) = &section.description {
                                    ui.label(
                                        egui::RichText::new(desc)
                                            .small()
                                            .italics()
                                            .color(egui::Color32::from_rgb(140, 140, 146)),
                                    );
                                }
                            }
                            if has_open {
                                ui.add_space(3.0);
                                ui.indent(("todo", project_id, i), |ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    for item in section.items.iter().filter(|it| !it.done) {
                                        ui.label(
                                            egui::RichText::new(format!("{}  {}", crate::theme::icon::CIRCLE, item.text))
                                                .color(egui::Color32::from_rgb(205, 205, 212)),
                                        );
                                        if let Some(detail) = &item.detail {
                                            ui.label(
                                                egui::RichText::new(format!("     {detail}"))
                                                    .small()
                                                    .color(egui::Color32::from_rgb(140, 140, 146)),
                                            );
                                        }
                                    }
                                });
                            }
                        });
                    });
                }
                if !any_open {
                    ui.label(
                        egui::RichText::new(format!("{}  All tasks complete", crate::theme::icon::CHECK_CIRCLE))
                            .color(crate::theme::GOOD),
                    );
                }

                // Completed items, split out below and collapsed by default.
                let done_total = checklist
                    .sections
                    .iter()
                    .flat_map(|s| &s.items)
                    .filter(|it| it.done)
                    .count();
                if done_total > 0 {
                    ui.add_space(10.0);
                    egui::CollapsingHeader::new(format!("Completed ({done_total})"))
                        .id_source(("completed", project_id))
                        .default_open(false)
                        .show(ui, |ui| {
                            for (i, section) in checklist.sections.iter().enumerate() {
                                if !section.items.iter().any(|it| it.done) {
                                    continue;
                                }
                                let depth = section.level.saturating_sub(2);
                                ui.horizontal(|ui| {
                                    if depth > 0 {
                                        ui.add_space(16.0 * depth as f32);
                                    }
                                    ui.vertical(|ui| {
                                        if let Some(title) = &section.title {
                                            ui.add_space(4.0);
                                            ui.label(
                                                egui::RichText::new(title)
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(150, 150, 156)),
                                            );
                                            if let Some(desc) = &section.description {
                                                ui.label(
                                                    egui::RichText::new(desc)
                                                        .small()
                                                        .italics()
                                                        .color(egui::Color32::from_rgb(120, 120, 126)),
                                                );
                                            }
                                            ui.add_space(2.0);
                                        }
                                        ui.indent(("done", project_id, i), |ui| {
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            for item in section.items.iter().filter(|it| it.done) {
                                                ui.label(
                                                    egui::RichText::new(format!("{}  {}", crate::theme::icon::CHECK, item.text))
                                                        .color(egui::Color32::from_rgb(120, 128, 122))
                                                        .strikethrough(),
                                                );
                                            }
                                        });
                                    });
                                });
                            }
                        });
                }
            });
    }

}
