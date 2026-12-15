mod app;
mod board;
mod theme;

use app::ProjectShelfApp;
use eframe::NativeOptions;

fn main() -> eframe::Result<()> {
    let options = NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ProjectShelf",
        options,
        Box::new(|cc| Ok(Box::new(ProjectShelfApp::new(cc)))),
    )
}
