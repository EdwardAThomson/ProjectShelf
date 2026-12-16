//! ProjectShelf's look: palette, fonts, icons and a few shared widgets.
//!
//! Everything visual that more than one screen uses lives here, so the
//! colours and sizes stay consistent. Icons come from Phosphor (bundled via
//! `egui-phosphor`), so nothing depends on an emoji font being installed.

use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle};
pub use egui_phosphor::regular as icon;
use projectshelf_core::IconKind;

// Palette (dark). Named by role, not by hue.
pub const BG: Color32 = Color32::from_rgb(0x14, 0x16, 0x1b);
pub const PANEL: Color32 = Color32::from_rgb(0x18, 0x1b, 0x21);
pub const SURFACE: Color32 = Color32::from_rgb(0x20, 0x24, 0x2c);
pub const SURFACE_HOVER: Color32 = Color32::from_rgb(0x28, 0x2d, 0x37);
pub const BORDER: Color32 = Color32::from_rgb(0x2c, 0x31, 0x3b);
pub const TEXT: Color32 = Color32::from_rgb(0xdd, 0xe1, 0xe8);
pub const TEXT_STRONG: Color32 = Color32::from_rgb(0xf4, 0xf6, 0xfa);
pub const MUTED: Color32 = Color32::from_rgb(0x8d, 0x94, 0xa1);
pub const FAINT: Color32 = Color32::from_rgb(0x5f, 0x66, 0x73);
pub const ACCENT: Color32 = Color32::from_rgb(0x8b, 0x93, 0xff);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x2e, 0x33, 0x5e);
pub const GOOD: Color32 = Color32::from_rgb(0x6c, 0xc4, 0x86);
pub const WARN: Color32 = Color32::from_rgb(0xe8, 0xb8, 0x5c);
pub const ALERT: Color32 = Color32::from_rgb(0xec, 0x7d, 0x72);
pub const INFO: Color32 = Color32::from_rgb(0x6f, 0xa8, 0xf5);
pub const PURPLE: Color32 = Color32::from_rgb(0xb3, 0x8b, 0xf2);

/// Font family for headings and emphasis.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);

    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, FontId::new(20.0, semibold())),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();

    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 6.0);
    s.button_padding = egui::vec2(10.0, 5.0);
    s.indent = 16.0;
    s.interact_size.y = 28.0;
    s.menu_margin = egui::Margin::same(8.0);
    s.window_margin = egui::Margin::same(12.0);

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = SURFACE;
    v.extreme_bg_color = BG;
    v.faint_bg_color = SURFACE;
    v.code_bg_color = BG;
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_rounding = Rounding::same(8.0);
    v.menu_rounding = Rounding::same(8.0);
    v.indent_has_left_vline = false;
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.override_text_color = None;

    let r = Rounding::same(6.0);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.noninteractive.rounding = r;
    w.inactive.bg_fill = SURFACE;
    w.inactive.weak_bg_fill = SURFACE;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.rounding = r;
    w.hovered.bg_fill = SURFACE_HOVER;
    w.hovered.weak_bg_fill = SURFACE_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, FAINT);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_STRONG);
    w.hovered.rounding = r;
    w.active.bg_fill = ACCENT_DIM;
    w.active.weak_bg_fill = ACCENT_DIM;
    w.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0_f32, TEXT_STRONG);
    w.active.rounding = r;
    w.open = w.active;

    ctx.set_style(style);
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "noto-sans".into(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/NotoSans-Regular.ttf")),
    );
    fonts.font_data.insert(
        "noto-sans-semibold".into(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/NotoSans-SemiBold.ttf")),
    );
    // Noto Sans first; egui's defaults stay as fallbacks for symbols.
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "noto-sans".into());
    let mut semibold_chain = vec!["noto-sans-semibold".to_string()];
    semibold_chain.extend(
        fonts.families[&FontFamily::Proportional]
            .iter()
            .skip(1)
            .cloned(),
    );
    fonts.families.insert(semibold(), semibold_chain);
    // Phosphor icons as a fallback in both families, so icons can sit inline
    // in any text. (It must come after Noto: Phosphor also maps ASCII.)
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    if let Some(ph) = fonts.families[&FontFamily::Proportional].last().cloned() {
        fonts.families.get_mut(&semibold()).unwrap().push(ph);
    }
    ctx.set_fonts(fonts);
}

/// Icon for a project type.
pub fn kind_icon(kind: &IconKind) -> &'static str {
    match kind {
        IconKind::Rust => icon::FILE_RS,
        IconKind::Python => icon::FILE_PY,
        IconKind::Node => icon::FILE_JS,
        IconKind::Go => icon::FILE_CODE,
        IconKind::Cpp => icon::FILE_CPP,
        IconKind::Git => icon::GIT_BRANCH,
        IconKind::Marked => icon::PUSH_PIN,
    }
}

/// Muted secondary text.
pub fn muted(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(MUTED)
}

/// Small muted text.
pub fn caption(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(MUTED).small()
}

/// Section heading inside a panel (smaller than the page heading).
pub fn section(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .family(semibold())
        .size(15.0)
        .color(TEXT_STRONG)
}

/// A neutral button with a leading icon.
pub fn icon_button(ui: &mut egui::Ui, icon: &str, label: &str) -> egui::Response {
    ui.button(format!("{icon}  {label}"))
}

/// Underlined tab bar. Returns true when the selection changed.
pub fn tabs<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    current: &mut T,
    options: &[(T, String)],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        for (value, label) in options {
            let selected = *current == *value;
            let text = egui::RichText::new(label)
                .family(if selected {
                    semibold()
                } else {
                    FontFamily::Proportional
                })
                .color(if selected { TEXT_STRONG } else { MUTED });
            let resp = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if selected {
                let r = resp.rect;
                let y = r.bottom() + 5.0;
                ui.painter().line_segment(
                    [egui::pos2(r.left(), y), egui::pos2(r.right(), y)],
                    Stroke::new(2.0_f32, ACCENT),
                );
            }
            if resp.clicked() && !selected {
                *current = *value;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    let line_y = ui.cursor().top();
    let x = ui.max_rect().x_range();
    ui.painter().line_segment(
        [egui::pos2(x.min, line_y), egui::pos2(x.max, line_y)],
        Stroke::new(1.0_f32, BORDER),
    );
    ui.add_space(10.0);
    changed
}

/// A filled dot, drawn rather than typed so no font is needed.
pub fn dot(ui: &mut egui::Ui, color: Color32, radius: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(radius * 2.0 + 2.0, radius * 2.0 + 2.0),
        egui::Sense::hover(),
    );
    ui.painter().circle_filled(rect.center(), radius, color);
    resp
}

/// A bordered card. Content gets the full available width.
pub fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::none()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}
