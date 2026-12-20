mod app;
mod icon;
mod saver;
mod styles;
mod theme;
mod workbook;

use std::path::PathBuf;

use app::RxlsxApp;

fn main() -> eframe::Result<()> {
    let initial_file = std::env::args().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Rxlsx Viewer")
            .with_icon(icon::window_icon())
            .with_inner_size([1280.0, 780.0])
            .with_min_inner_size([720.0, 460.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "Rxlsx Viewer",
        options,
        Box::new(move |_cc| Ok(Box::new(RxlsxApp::new(initial_file)))),
    )
}
