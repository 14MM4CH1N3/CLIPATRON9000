#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anim_export;
mod app;
mod batch;
mod caption;
mod combine;
mod effects;
mod export;
mod export_common;
mod image_export;
mod loader;
mod media;
mod overlay;
mod platform;
mod player;
mod project;
mod theme;

use std::sync::Arc;

use eframe::egui;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

fn load_app_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    platform::init_bundled_tools();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("CLIPATRON9000")
        .with_inner_size([1240.0, 760.0])
        .with_min_inner_size([980.0, 620.0])
        .with_drag_and_drop(true);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    #[cfg(target_os = "linux")]
    {
        // winit 0.30 does not implement drag-and-drop on its native Wayland backend;
        // prefer X11/XWayland when DISPLAY is available so file drag-and-drop works on Wayland too.
        let has_x11_display = std::env::var("DISPLAY")
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let force_wayland = std::env::var("CLIPATRON_WAYLAND")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if has_x11_display && !force_wayland {
            use winit::platform::x11::EventLoopBuilderExtX11;
            options.event_loop_builder = Some(Box::new(|builder| {
                builder.with_x11();
            }));
        }
    }

    eframe::run_native(
        "CLIPATRON9000",
        options,
        Box::new(|cc| Ok(Box::new(app::ClipatronApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_app_icon_decodes_cleanly() {
        let icon = load_app_icon().expect("embedded icon.png should decode");
        assert_eq!(icon.width, 512);
        assert_eq!(icon.height, 512);
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
    }
}
