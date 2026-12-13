#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim_export;
mod app;
mod caption;
mod export;
mod loader;
mod media;
mod overlay;
mod platform;
mod player;
mod theme;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CLIPATRON9000")
            .with_inner_size([1240.0, 760.0])
            .with_min_inner_size([980.0, 620.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "CLIPATRON9000",
        options,
        Box::new(|cc| Ok(Box::new(app::ClipatronApp::new(cc)))),
    )
}
