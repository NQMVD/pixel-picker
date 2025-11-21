#[cfg(not(target_arch = "wasm32"))]
use eframe::egui;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([600.0, 400.0])
            .with_title("Pixel Picker"),
        ..Default::default()
    };

    eframe::run_native(
        "Pixel Picker",
        native_options,
        Box::new(|cc| Ok(Box::new(pixel_picker::PixelPickerApp::new(cc)))),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {}
