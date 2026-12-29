#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use eframe::egui;
use fingerprint_remover_gui::App;

fn main() -> eframe::Result {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Fingerprint Remover")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1040.0, 620.0])
            .with_icon(fingerprint_remover_gui::icon()),
        ..Default::default()
    };
    eframe::run_native(
        "fingerprint-remover",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, paths)))),
    )
}
