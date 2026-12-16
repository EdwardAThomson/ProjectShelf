//! Settings panel and settings.toml.

use super::*;

impl ProjectShelfApp {
    pub(crate) fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Settings");
        ui.separator();

        ui.label("Projects Root Directory:");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.settings_projects_root);
        });
        ui.label(
            egui::RichText::new("Leave empty to use default ~/Projects")
                .color(crate::theme::MUTED)
                .small(),
        );

        ui.add_space(10.0);

        ui.label("Preferred IDE (command name):");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.settings_preferred_ide);
        });
        ui.label(
            egui::RichText::new("e.g. windsurf, cursor, code, codium, subl")
                .color(crate::theme::MUTED)
                .small(),
        );

        ui.add_space(10.0);

        ui.checkbox(&mut self.board.allow_writes, "Allow changes to the board");
        ui.label(
            egui::RichText::new(
                "Right-click a card on the Board to move it or mark it waiting on Ed. \
                 Needs a token with the project scope (gh auth refresh -s project,repo).",
            )
            .color(crate::theme::MUTED)
            .small(),
        );

        ui.add_space(15.0);

        ui.horizontal(|ui| {
            if ui.button(format!("{}  Save settings", crate::theme::icon::FLOPPY_DISK)).clicked() {
                save_app_settings(&AppSettings {
                    projects_root: self.settings_projects_root.clone(),
                    preferred_ide: self.settings_preferred_ide.clone(),
                    allow_board_writes: self.board.allow_writes,
                });
            }
            if ui.button("Close").clicked() {
                self.show_settings = false;
            }
        });
    }
}

pub(crate) struct AppSettings {
    pub(crate) projects_root: String,
    pub(crate) preferred_ide: String,
    /// Off unless the user turns it on.
    pub(crate) allow_board_writes: bool,
}

pub(crate) fn settings_path() -> std::path::PathBuf {
    config::data_dir().join("settings.toml")
}

pub(crate) fn load_app_settings() -> AppSettings {
    let path = settings_path();
    if let Ok(content) = std::fs::read_to_string(&path) {
        let mut projects_root = String::new();
        let mut preferred_ide = String::new();
        let mut allow_board_writes = false;
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("allow_board_writes = ") {
                allow_board_writes = val.trim() == "true";
            }
            if let Some(val) = line.strip_prefix("projects_root = ") {
                projects_root = val.trim_matches('"').to_string();
            }
            if let Some(val) = line.strip_prefix("preferred_ide = ") {
                preferred_ide = val.trim_matches('"').to_string();
            }
        }
        AppSettings {
            projects_root,
            preferred_ide,
            allow_board_writes,
        }
    } else {
        AppSettings {
            projects_root: config::projects_root().to_string_lossy().to_string(),
            preferred_ide: String::new(),
            allow_board_writes: false,
        }
    }
}

pub(crate) fn save_app_settings(settings: &AppSettings) {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let content = format!(
        "projects_root = \"{}\"\npreferred_ide = \"{}\"\nallow_board_writes = {}\n",
        settings.projects_root, settings.preferred_ide, settings.allow_board_writes
    );
    let _ = std::fs::write(path, content);
}
