mod app;
mod loader;
mod media;
mod player;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CLIPATRON9000")
            .with_inner_size([1060.0, 720.0])
            .with_min_inner_size([820.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "CLIPATRON9000",
        options,
        Box::new(|cc| Ok(Box::new(app::ClipatronApp::new(cc)))),
    )
}
