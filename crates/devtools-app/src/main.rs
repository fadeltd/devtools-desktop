// Without this, Windows opens a console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod files;
mod job;
mod notice;
mod palette;
mod registry;
mod theme;
mod tools;
mod widgets;

use eframe::egui::ViewportBuilder;

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .expect("the bundled icon is a valid PNG");
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("DevTools")
            .with_icon(icon)
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([420.0, 420.0]),
        // Nothing is written to disk, not even the window's position.
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "DevTools",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx)))),
    )
}
