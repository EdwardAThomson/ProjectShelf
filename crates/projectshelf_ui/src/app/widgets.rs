//! Small formatting helpers and reusable widgets.

use super::*;

pub(crate) fn format_timestamp(ts: i64) -> String {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let time = UNIX_EPOCH + Duration::from_secs(ts as u64);
    let now = SystemTime::now();

    if let Ok(elapsed) = now.duration_since(time) {
        let secs = elapsed.as_secs();
        if secs < 60 {
            return "just now".to_string();
        }
        let mins = secs / 60;
        if mins < 60 {
            return format!("{} min ago", mins);
        }
        let hours = mins / 60;
        if hours < 24 {
            return format!("{} hours ago", hours);
        }
        let days = hours / 24;
        if days < 30 {
            return format!("{} days ago", days);
        }
        let months = days / 30;
        if months < 12 {
            return format!("{} months ago", months);
        }
        let years = months / 12;
        return format!("{} years ago", years);
    }

    "unknown".to_string()
}

/// Replace the home-directory prefix of a path with `~` for display.
pub(crate) fn abbreviate_home(path: &str) -> String {
    let home = match std::env::var_os("HOME") {
        Some(h) => h.to_string_lossy().into_owned(),
        None => return path.to_string(),
    };
    if path == home {
        return "~".to_string();
    }
    match path.strip_prefix(&format!("{home}/")) {
        Some(rest) => format!("~/{rest}"),
        None => path.to_string(),
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{} B", bytes);
    }
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 {
        return format!("{:.1} KB", kb);
    }
    let mb = kb / 1024.0;
    if mb < 1024.0 {
        return format!("{:.1} MB", mb);
    }
    let gb = mb / 1024.0;
    format!("{:.1} GB", gb)
}

pub(crate) fn language_color(lang: &str) -> egui::Color32 {
    match lang {
        "Rust" => egui::Color32::from_rgb(222, 165, 132),
        "Python" => egui::Color32::from_rgb(53, 114, 165),
        "JavaScript" => egui::Color32::from_rgb(241, 224, 90),
        "TypeScript" => egui::Color32::from_rgb(49, 120, 198),
        "Go" => egui::Color32::from_rgb(0, 173, 216),
        "C" => egui::Color32::from_rgb(85, 85, 85),
        "C++" => egui::Color32::from_rgb(243, 75, 125),
        "Java" => egui::Color32::from_rgb(176, 114, 25),
        "Ruby" => egui::Color32::from_rgb(204, 52, 45),
        "PHP" => egui::Color32::from_rgb(79, 93, 149),
        "C#" => egui::Color32::from_rgb(23, 134, 0),
        "Swift" => egui::Color32::from_rgb(255, 172, 69),
        "Kotlin" => egui::Color32::from_rgb(169, 123, 255),
        "Shell" => egui::Color32::from_rgb(137, 224, 81),
        "HTML" => egui::Color32::from_rgb(227, 76, 38),
        "CSS" => egui::Color32::from_rgb(86, 61, 124),
        "SCSS" => egui::Color32::from_rgb(198, 83, 140),
        "Vue" => egui::Color32::from_rgb(65, 184, 131),
        "Svelte" => egui::Color32::from_rgb(255, 62, 0),
        "Markdown" => egui::Color32::from_rgb(8, 63, 161),
        "JSON" => egui::Color32::from_rgb(41, 41, 41),
        "YAML" => egui::Color32::from_rgb(203, 23, 30),
        "TOML" => egui::Color32::from_rgb(156, 66, 33),
        _ => egui::Color32::from_rgb(100, 100, 100),
    }
}

pub(crate) fn icon_kind_color(kind: &str) -> egui::Color32 {
    match kind {
        "rust" => egui::Color32::from_rgb(222, 165, 132),
        "python" => egui::Color32::from_rgb(55, 118, 171),
        "node" => egui::Color32::from_rgb(104, 159, 99),
        "go" => egui::Color32::from_rgb(0, 173, 216),
        "cpp" => egui::Color32::from_rgb(243, 75, 125),
        "git" => egui::Color32::from_rgb(240, 80, 51),
        "marked" => egui::Color32::from_rgb(255, 193, 7),
        _ => egui::Color32::from_rgb(150, 150, 150),
    }
}

pub(crate) fn colored_button(ui: &mut egui::Ui, text: &str, color: egui::Color32) -> egui::Response {
    let button = egui::Button::new(
        egui::RichText::new(text).color(egui::Color32::from_rgb(230, 230, 230))
    ).fill(color);
    ui.add(button)
}

/// Color for the list roadmap badge by completion: amber when there's lots to
/// do, blue when almost done, green when complete.
pub(crate) fn roadmap_badge_color(done: u32, total: u32) -> egui::Color32 {
    let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
    if total > 0 && done >= total {
        egui::Color32::from_rgb(120, 190, 130) // done
    } else if frac >= 0.70 {
        egui::Color32::from_rgb(110, 160, 240) // almost done
    } else {
        egui::Color32::from_rgb(225, 190, 90) // lots to do
    }
}

/// Render a multi-line project tooltip with spaced-out lines (first line — the
/// project name — emphasized).
pub(crate) fn tooltip_body(ui: &mut egui::Ui, tip: &str) {
    ui.spacing_mut().item_spacing.y = 5.0;
    for (i, line) in tip.lines().enumerate() {
        if i == 0 {
            ui.label(egui::RichText::new(line).strong());
        } else if let Some(rest) = line.strip_prefix("● ") {
            // Dirty-state line: paint the marker (font may lack the ● glyph).
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    egui::Rounding::same(2.0),
                    egui::Color32::from_rgb(255, 150, 50),
                );
                ui.label(rest);
            });
        } else if let Some(rest) = line.strip_prefix("Roadmap: ") {
            // Color the roadmap line by completion, matching the list badge.
            let color = rest.split_once('/').and_then(|(d, t)| {
                let d = d.trim().parse::<u32>().ok()?;
                let t = t.trim().parse::<u32>().ok()?;
                Some(roadmap_badge_color(d, t))
            });
            match color {
                Some(c) => ui.label(egui::RichText::new(line).color(c)),
                None => ui.label(line),
            };
        } else {
            ui.label(line);
        }
    }
}

pub(crate) fn health_badge(ui: &mut egui::Ui, label: &str, present: bool) {
    let (mark, color) = if present {
        ("✓", egui::Color32::from_rgb(100, 200, 100))
    } else {
        ("✗", egui::Color32::from_rgb(150, 150, 150))
    };
    ui.label(
        egui::RichText::new(format!("{mark} {label}"))
            .color(color)
            .background_color(egui::Color32::from_rgb(45, 45, 45)),
    );
}
