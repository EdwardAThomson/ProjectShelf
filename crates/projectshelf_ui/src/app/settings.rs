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

        ui.add_space(15.0);

        ui.horizontal(|ui| {
            if ui.button(format!("{}  Save settings", crate::theme::icon::FLOPPY_DISK)).clicked() {
                save_app_settings(&AppSettings {
                    projects_root: self.settings_projects_root.clone(),
                    preferred_ide: self.settings_preferred_ide.clone(),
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
}

pub(crate) fn settings_path() -> std::path::PathBuf {
    config::data_dir().join("settings.toml")
}

pub(crate) fn load_app_settings() -> AppSettings {
    let path = settings_path();
    if let Ok(content) = std::fs::read_to_string(&path) {
        let mut projects_root = String::new();
        let mut preferred_ide = String::new();
        for line in content.lines() {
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
        }
    } else {
        AppSettings {
            projects_root: config::projects_root().to_string_lossy().to_string(),
            preferred_ide: String::new(),
        }
    }
}

pub(crate) fn save_app_settings(settings: &AppSettings) {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let content = format!(
        "projects_root = \"{}\"\npreferred_ide = \"{}\"\n",
        settings.projects_root, settings.preferred_ide
    );
    let _ = std::fs::write(path, content);
}
