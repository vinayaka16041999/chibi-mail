#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod error;
mod mail;
mod state;
mod types;
mod ui;

fn main() -> eframe::Result<()> {
    eprintln!("[chibi-mail] main() start");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Chibi Mail")
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Chibi Mail",
        options,
        Box::new(|cc| Ok(Box::new(app::ChibiApp::new(cc)))),
    )
}
