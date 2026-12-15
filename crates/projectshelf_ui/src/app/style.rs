//! Theme and fonts.

use super::*;

/// Global spacing / visual tweaks to give the UI more breathing room.
pub(crate) fn configure_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.indent = 16.0;
    style.spacing.interact_size.y = 24.0;
    // Cleaner indents (no left guide-line on the roadmap item groups).
    style.visuals.indent_has_left_vline = false;
    // Lighter border on tooltips / popups / menus so it's easier to see.
    style.visuals.window_stroke = egui::Stroke::new(1.0, egui::Color32::from_gray(140));
    // More breathing room inside tooltips / menus.
    style.spacing.menu_margin = egui::Margin::same(8.0);
    // Slightly rounder widgets.
    let rounding = egui::Rounding::same(4.0);
    style.visuals.widgets.noninteractive.rounding = rounding;
    style.visuals.widgets.inactive.rounding = rounding;
    style.visuals.widgets.hovered.rounding = rounding;
    style.visuals.widgets.active.rounding = rounding;
    ctx.set_style(style);
}

pub(crate) fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let candidates = [
        "/usr/share/fonts/truetype/noto/NotoEmoji-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/opentype/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf",
        "/usr/share/fonts/truetype/ancient-scripts/Symbola.ttf",
        "/usr/share/fonts/truetype/ttf-ancient-fonts/Symbola.ttf",
    ];

    if let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert(
            "emoji".to_string(),
            egui::FontData::from_owned(bytes),
        );

        if let Some(family) = fonts
            .families
            .get_mut(&egui::FontFamily::Proportional)
        {
            family.push("emoji".to_string());
        }

        if let Some(family) = fonts
            .families
            .get_mut(&egui::FontFamily::Monospace)
        {
            family.push("emoji".to_string());
        }

        ctx.set_fonts(fonts);
    }
}
