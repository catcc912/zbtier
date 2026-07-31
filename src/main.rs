#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod download;
mod embedded;
mod gui;
mod lan;
mod launcher;
mod metrics;

fn main() -> eframe::Result {
    let icon = eframe::egui::IconData {
        rgba: include_bytes!("../assets/window-icon.rgba").to_vec(),
        width: 128,
        height: 128,
    };
    eframe::run_native(
        "zbtier",
        eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_icon(icon)
                .with_inner_size([1100.0, 760.0])
                .with_min_inner_size([900.0, 640.0]),
            ..Default::default()
        },
        Box::new(|context| Ok(Box::new(gui::App::new(context)))),
    )
}
