use std::collections::VecDeque;
#[cfg(target_arch = "wasm32")]
use std::sync::{Mutex, OnceLock};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use eframe::egui;
use eframe::egui::epaint::{Color32, ColorImage};
use eframe::egui::{
    Align, Align2, Layout, Margin, PointerButton, Pos2, Rect, Sense, Vec2, menu, pos2, vec2,
};
use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

const MAX_SWATCHES: usize = 12;

#[cfg(target_arch = "wasm32")]
static WEB_UPLOAD_QUEUE: OnceLock<Mutex<VecDeque<QueuedImage>>> = OnceLock::new();

pub struct PixelPickerApp {
    image: Option<ImageState>,
    zoom: f32,
    pan: Vec2,
    show_magnifier: bool,
    show_grid: bool,
    hovered_file_label: Option<String>,
    decode_queue: VecDeque<QueuedImage>,
    recent_swatches: VecDeque<ColorSample>,
    active_sample: Option<ColorSample>,
    last_error: Option<String>,
    texture_version: u64,
    loading: bool,
    tile_horizontally: bool,
    tile_vertically: bool,
    original_image: Option<(DecodedImage, Option<String>)>,
}

struct ImageState {
    color_image: ColorImage,
    texture: egui::TextureHandle,
    size: [usize; 2],
    name: Option<String>,
    format: Option<String>,
}

#[derive(Clone)]
struct QueuedImage {
    bytes: Vec<u8>,
    name: Option<String>,
}

#[derive(Clone)]
struct ColorSample {
    coords: [usize; 2],
    color: Color32,
    hex: String,
    rgb: String,
    hsl: String,
    luminance: f32,
}

#[cfg(target_arch = "wasm32")]
fn web_upload_queue() -> &'static Mutex<VecDeque<QueuedImage>> {
    WEB_UPLOAD_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn queue_web_file(bytes: Vec<u8>, name: Option<String>) {
    web_upload_queue()
        .lock()
        .unwrap()
        .push_back(QueuedImage { bytes, name });
}

#[cfg(target_arch = "wasm32")]
fn drain_web_uploads(queue: &mut VecDeque<QueuedImage>) {
    let mut shared = web_upload_queue().lock().unwrap();
    while let Some(job) = shared.pop_front() {
        queue.push_back(job);
    }
}

impl PixelPickerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::apply_theme(&cc.egui_ctx);

        Self {
            image: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            show_magnifier: true,
            show_grid: true,
            hovered_file_label: None,
            decode_queue: VecDeque::new(),
            recent_swatches: VecDeque::with_capacity(12),
            active_sample: None,
            last_error: None,
            texture_version: 0,
            loading: false,
            tile_horizontally: false,
            tile_vertically: false,
            original_image: None,
        }
    }

    fn apply_theme(ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        // Vercel / Geist Dark Theme
        // Background: #000000
        // Surface: #111111
        // Border: #333333
        // Text Primary: #EDEDED
        // Text Secondary: #888888
        // Accent: #EDEDED (or #0070F3 for brand)

        style.visuals = egui::Visuals::dark();
        style.visuals.override_text_color = Some(Color32::from_rgb(237, 237, 237)); // #EDEDED
        style.visuals.window_fill = Color32::BLACK;
        style.visuals.panel_fill = Color32::BLACK;
        style.visuals.window_stroke = egui::Stroke::new(1.0, Color32::from_rgb(51, 51, 51)); // #333333
        
        style.spacing.item_spacing = vec2(16.0, 16.0);
        style.spacing.button_padding = vec2(12.0, 8.0);
        style.spacing.window_margin = Margin::symmetric(24.0, 24.0);
        
        // Selection
        style.visuals.selection.bg_fill = Color32::from_rgb(237, 237, 237);
        style.visuals.selection.stroke = egui::Stroke::new(1.0, Color32::from_rgb(237, 237, 237));
        
        ctx.set_style(style);

        let mut visuals = egui::style::Widgets::default();
        
        // Non-interactive (labels etc)
        visuals.noninteractive.bg_fill = Color32::BLACK;
        visuals.noninteractive.fg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(136, 136, 136)); // #888888

        // Inactive (buttons)
        visuals.inactive.fg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(237, 237, 237));
        visuals.inactive.bg_fill = Color32::BLACK;
        visuals.inactive.weak_bg_fill = Color32::BLACK;
        visuals.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(51, 51, 51)); // #333333
        visuals.inactive.rounding = egui::Rounding::same(6.0);

        // Hovered
        visuals.hovered.fg_stroke = egui::Stroke::new(1.0, Color32::WHITE);
        visuals.hovered.bg_fill = Color32::from_rgb(20, 20, 20);
        visuals.hovered.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(100, 100, 100));
        visuals.hovered.rounding = egui::Rounding::same(6.0);

        // Active (Pressed)
        visuals.active.fg_stroke = egui::Stroke::new(1.0, Color32::BLACK);
        visuals.active.bg_fill = Color32::from_rgb(237, 237, 237);
        visuals.active.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(237, 237, 237));
        visuals.active.rounding = egui::Rounding::same(6.0);

        let mut style = (*ctx.style()).clone();
        style.visuals.widgets = visuals;
        
        // Font sizes
        // We'll stick to default fonts but maybe adjust sizes if needed, 
        // but for now let's just keep standard sizes.
        
        ctx.set_style(style);
    }

    fn reset_pan_zoom(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    fn enqueue_bytes(&mut self, bytes: Vec<u8>, name: Option<String>) {
        self.decode_queue.push_back(QueuedImage { bytes, name });
        self.loading = true;
    }

    fn process_decode_queue(&mut self, ctx: &egui::Context) {
        #[cfg(target_arch = "wasm32")]
        {
            drain_web_uploads(&mut self.decode_queue);
        }

        if let Some(job) = self.decode_queue.pop_front() {
            match decode_image(&job.bytes) {
                Ok(decoded) => {
                    self.set_image(decoded, job.name, ctx);
                    self.last_error = None;
                }
                Err(err) => {
                    self.last_error = Some(err);
                }
            }
        }
        self.loading = !self.decode_queue.is_empty();
    }

    fn set_image(&mut self, decoded: DecodedImage, name: Option<String>, ctx: &egui::Context) {
        self.original_image = Some((decoded.clone(), name.clone()));
        self.tile_horizontally = false;
        self.tile_vertically = false;
        self.update_displayed_image(ctx);
        self.reset_pan_zoom();
    }

    fn update_displayed_image(&mut self, ctx: &egui::Context) {
        if let Some((decoded, name)) = &self.original_image {
            let width = decoded.dim[0];
            let height = decoded.dim[1];
            
            let new_width = if self.tile_horizontally { width * 2 } else { width };
            let new_height = if self.tile_vertically { height * 2 } else { height };

            let mut new_pixels = vec![Color32::BLACK; new_width * new_height];

            for y in 0..height {
                for x in 0..width {
                    let pixel = decoded.color_image.pixels[y * width + x];
                    
                    // Top-Left (Original)
                    new_pixels[y * new_width + x] = pixel;

                    // Top-Right (Horizontal Mirror)
                    if self.tile_horizontally {
                        new_pixels[y * new_width + (new_width - 1 - x)] = pixel;
                    }

                    // Bottom-Left (Vertical Mirror)
                    if self.tile_vertically {
                        new_pixels[(new_height - 1 - y) * new_width + x] = pixel;
                    }

                    // Bottom-Right (Both)
                    if self.tile_horizontally && self.tile_vertically {
                        new_pixels[(new_height - 1 - y) * new_width + (new_width - 1 - x)] = pixel;
                    }
                }
            }

            let new_color_image = ColorImage {
                size: [new_width, new_height],
                pixels: new_pixels,
            };

            self.texture_version += 1;
            let texture_id = format!("pixel-picker-image-{}", self.texture_version);
            let texture = ctx.load_texture(
                &texture_id,
                new_color_image.clone(),
                egui::TextureOptions::NEAREST,
            );

            self.image = Some(ImageState {
                size: [new_width, new_height],
                color_image: new_color_image,
                texture,
                name: name.clone(),
                format: decoded.format_label.clone(),
            });
        }
    }

    fn capture_inputs(&mut self, ctx: &egui::Context) {
        let (hovered_files, dropped_files, events) = ctx.input(|i| {
            (
                i.raw.hovered_files.clone(),
                i.raw.dropped_files.clone(),
                i.events.clone(),
            )
        });

        if hovered_files.is_empty() {
            self.hovered_file_label = None;
        } else {
            let names: Vec<String> = hovered_files
                .iter()
                .map(|f| {
                    f.path
                        .as_ref()
                        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| {
                            if f.mime.is_empty() {
                                "File".into()
                            } else {
                                f.mime.clone()
                            }
                        })
                })
                .collect();
            self.hovered_file_label = Some(names.join(", "));
        }

        for file in dropped_files {
            self.ingest_dropped_file(file);
        }

        for event in events {
            if let egui::Event::Paste(text) = event
                && let Some(bytes) = extract_data_url_bytes(&text)
            {
                self.enqueue_bytes(bytes, Some("Clipboard".into()));
            }
        }
    }

    fn ingest_dropped_file(&mut self, file: egui::DroppedFile) {
        if let Some(bytes) = file.bytes {
            self.enqueue_bytes(bytes.as_ref().to_vec(), Some(file.name.clone()));
        } else if let Some(path) = file.path.clone() {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let name = path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| file.name.clone());
                    self.enqueue_bytes(bytes, Some(name));
                }
                Err(err) => {
                    self.last_error = Some(format!("Failed to read {:?}: {}", path, err));
                }
            }
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui) {
        menu::bar(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Pixel Picker").heading().strong());
                ui.separator();
                ui.label(
                    egui::RichText::new(
                        "Drop, paste, or open an image to inspect pixel-perfect colors.",
                    )
                    .small(),
                );

                if let Some(label) = self.hovered_file_label.as_ref() {
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(format!("Hovering: {}", label))
                            .italics()
                            .small()
                            .color(Color32::from_rgb(136, 136, 136)),
                    );
                }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Reset View").clicked() {
                    self.reset_pan_zoom();
                }

                if ui.button("Open Image").clicked() {
                    self.handle_open_image();
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Paste with ⌘V / Ctrl+V")
                        .small()
                        .color(Color32::from_rgb(136, 136, 136)),
                );
            });
        });
    }

    fn render_inspector(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        ui.add_space(4.0);
        ui.heading("Inspector");
        if let Some(sample) = &self.active_sample {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_at_least(vec2(72.0, 72.0), Sense::hover());
                ui.painter().rect_filled(rect, 8.0, sample.color);
                ui.painter().rect_stroke(
                    rect,
                    8.0,
                    egui::Stroke::new(1.5, Color32::from_rgb(51, 51, 51)),
                );
                ui.vertical(|ui| {
                    ui.label(format!(
                        "Position: {}, {}",
                        sample.coords[0], sample.coords[1]
                    ));
                    ui.label(format!("HEX: {}", sample.hex));
                });
            });
            ui.horizontal(|ui| {
                if ui.button("Copy HEX").clicked() {
                    ui.output_mut(|o| o.copied_text = sample.hex.clone());
                }
                if ui.button("Copy RGB").clicked() {
                    ui.output_mut(|o| o.copied_text = sample.rgb.clone());
                }
                if ui.button("Copy HSL").clicked() {
                    ui.output_mut(|o| o.copied_text = sample.hsl.clone());
                }
            });
            ui.label(format!("RGB: {}", sample.rgb));
            ui.label(format!("HSL: {}", sample.hsl));
            ui.label(format!("Luminance: {:.3}", sample.luminance));

            if ui.button("Add to swatches").clicked() {
                self.push_swatch(sample.clone());
            }
        } else {
            ui.label("Hover over the image to sample a pixel.");
        }

        if let Some(image) = &self.image {
            ui.separator();
            ui.label("Image");
            let name = image.name.clone().unwrap_or_else(|| "Unnamed".into());
            ui.label(format!("Name: {}", name));
            ui.label(format!("Dimensions: {} × {}", image.size[0], image.size[1]));
            if let Some(format) = &image.format {
                ui.label(format!("Format: {}", format));
            }
        }

        ui.separator();
        ui.label("Controls");
        ui.add(egui::Slider::new(&mut self.zoom, 0.5..=32.0).text("Zoom"));
        ui.checkbox(&mut self.show_magnifier, "Show magnifier");
        ui.checkbox(&mut self.show_grid, "Show grid overlay");

        if !self.recent_swatches.is_empty() {
            ui.separator();
            ui.label("Recent swatches");
            ui.horizontal_wrapped(|ui| {
                for swatch in self.recent_swatches.iter() {
                    let (rect, response) = ui.allocate_at_least(vec2(36.0, 36.0), Sense::click());
                    ui.painter().rect_filled(rect, 6.0, swatch.color);
                    if response.clicked() {
                        self.active_sample = Some(swatch.clone());
                    }
                }
            });
        }

        if ui.button("Clear swatches").clicked() {
            self.recent_swatches.clear();
        }

        if self.image.is_some() {
            ui.separator();
            ui.label("Image Modifiers");
            
            if ui.button("Invert Colors").clicked() {
                self.invert_image(ui.ctx());
            }

            ui.label("Tiling");
            if ui.checkbox(&mut self.tile_horizontally, "Tile Horizontally").changed() {
                self.update_displayed_image(ui.ctx());
            }
            if ui.checkbox(&mut self.tile_vertically, "Tile Vertically").changed() {
                self.update_displayed_image(ui.ctx());
            }

            ui.separator();
            if ui.button("Save Image").clicked() {
                self.save_image();
            }
        }
    }

    fn render_canvas(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.set_min_height(ui.available_height());
        let available = ui.available_size();
        let (canvas_rect, response) = ui.allocate_at_least(available, Sense::click_and_drag());

        ui.painter().rect(
            canvas_rect,
            12.0,
            Color32::BLACK,
            egui::Stroke::new(1.0, Color32::from_rgb(51, 51, 51)),
        );

        if let Some(image) = &self.image {
            let texture_size = vec2(image.size[0] as f32, image.size[1] as f32) * self.zoom;
            let dest_rect = Rect::from_center_size(canvas_rect.center() + self.pan, texture_size);
            ui.painter().image(
                image.texture.id(),
                dest_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );

            if response.dragged() {
                let delta = ctx.input(|i| i.pointer.delta());
                self.pan += delta;
            }

            if response.hovered() {
                let scroll = ctx.input(|i| i.raw_scroll_delta.y);
                if scroll.abs() > f32::EPSILON {
                    let factor = 1.0 + scroll * 0.0015;
                    self.zoom = (self.zoom * factor).clamp(0.5, 32.0);
                }
            }

            if let Some(pointer) = response.hover_pos()
                && dest_rect.contains(pointer)
            {
                let rel = (pointer - dest_rect.min) / dest_rect.size();
                let px = (rel.x * image.size[0] as f32)
                    .floor()
                    .clamp(0.0, (image.size[0] - 1) as f32) as usize;
                let py = (rel.y * image.size[1] as f32)
                    .floor()
                    .clamp(0.0, (image.size[1] - 1) as f32) as usize;
                if let Some(color) = image.pixel(px, py) {
                    let sample = ColorSample::new(color, [px, py]);
                    self.active_sample = Some(sample.clone());
                    if self.show_grid {
                        self.draw_crosshair(ui.painter(), pointer, dest_rect);
                    }
                    if self.show_magnifier {
                        self.draw_magnifier(ui.painter(), image, [px, py], pointer, ctx);
                    }
                }
            }

            if response.clicked_by(PointerButton::Primary)
                && let Some(pointer) = response.interact_pointer_pos()
                && dest_rect.contains(pointer)
                && let Some(sample) = self.active_sample.clone()
            {
                self.push_swatch(sample);
            }
        } else {
            let text = "Drop an image here or use Open Image";
            ui.painter().text(
                canvas_rect.center(),
                Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(18.0),
                Color32::from_rgb(136, 136, 136),
            );
        }
    }

    fn draw_crosshair(&self, painter: &egui::Painter, pointer: Pos2, rect: Rect) {
        let stroke = egui::Stroke::new(1.0, Color32::from_rgb(237, 237, 237));
        painter.line_segment(
            [pos2(rect.left(), pointer.y), pos2(rect.right(), pointer.y)],
            stroke,
        );
        painter.line_segment(
            [pos2(pointer.x, rect.top()), pos2(pointer.x, rect.bottom())],
            stroke,
        );
    }

    fn draw_magnifier(
        &self,
        painter: &egui::Painter,
        image: &ImageState,
        focus_pixel: [usize; 2],
        pointer: Pos2,
        ctx: &egui::Context,
    ) {
        let grid = 9;
        let magnifier_size = 180.0;
        let cell = magnifier_size / grid as f32;
        let offset = if pointer.x > ctx.input(|i| i.screen_rect().center().x) {
            vec2(-magnifier_size - 24.0, -magnifier_size - 24.0)
        } else {
            vec2(24.0, -magnifier_size - 24.0)
        };
        let top_left = pointer + offset;
        let rect = Rect::from_min_size(top_left, vec2(magnifier_size, magnifier_size));
        painter.rect(
            rect,
            10.0,
            Color32::BLACK,
            egui::Stroke::new(1.0, Color32::from_rgb(51, 51, 51)),
        );

        let center = grid / 2;
        for gy in 0..grid {
            for gx in 0..grid {
                let sx = focus_pixel[0] as isize + gx as isize - center as isize;
                let sy = focus_pixel[1] as isize + gy as isize - center as isize;
                let color = image
                    .pixel_clamped(sx, sy)
                    .unwrap_or(Color32::from_rgba_unmultiplied(0, 0, 0, 0));
                let cell_rect = Rect::from_min_size(
                    rect.min + vec2(gx as f32 * cell, gy as f32 * cell),
                    vec2(cell, cell),
                );
                painter.rect_filled(cell_rect, 2.0, color);
                painter.rect_stroke(
                    cell_rect,
                    2.0,
                    egui::Stroke::new(0.5, Color32::from_rgb(51, 51, 51)),
                );
            }
        }

        let focus_rect = Rect::from_min_size(
            rect.min + vec2(center as f32 * cell, center as f32 * cell),
            vec2(cell, cell),
        );
        painter.rect_stroke(
            focus_rect,
            3.0,
            egui::Stroke::new(2.0, Color32::from_rgb(237, 237, 237)),
        );
    }

    fn render_status(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            if self.loading {
                ui.add(egui::Spinner::new().size(18.0));
                ui.label("Decoding image...");
            }
            if let Some(error) = &self.last_error {
                ui.colored_label(
                    Color32::from_rgb(248, 113, 113),
                    format!("Error: {}", error),
                );
            }
        });
    }

    fn push_swatch(&mut self, sample: ColorSample) {
        if self.recent_swatches.len() >= MAX_SWATCHES {
            self.recent_swatches.pop_front();
        }
        if !self
            .recent_swatches
            .iter()
            .any(|s| s.color == sample.color && s.coords == sample.coords)
        {
            self.recent_swatches.push_back(sample);
        }
    }

    fn handle_open_image(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dialog = rfd::FileDialog::new()
                .add_filter(
                    "Images",
                    &["png", "jpg", "jpeg", "gif", "bmp", "ico", "webp"],
                )
                .pick_file();

            if let Some(path) = dialog {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        let name = path.file_name().map(|s| s.to_string_lossy().into_owned());
                        self.enqueue_bytes(bytes, name);
                    }
                    Err(err) => {
                        self.last_error = Some(format!("Failed to read {:?}: {}", path, err));
                    }
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            crate::web::request_file_dialog();
        }
    }

    fn invert_image(&mut self, ctx: &egui::Context) {
        if let Some((decoded, _)) = &mut self.original_image {
            let mut new_pixels = decoded.color_image.pixels.clone();
            for pixel in &mut new_pixels {
                let r = 255 - pixel.r();
                let g = 255 - pixel.g();
                let b = 255 - pixel.b();
                *pixel = Color32::from_rgba_premultiplied(r, g, b, pixel.a());
            }
            decoded.color_image.pixels = new_pixels;
            self.update_displayed_image(ctx);
        }
    }



    fn save_image(&mut self) {
        if let Some(image_state) = &self.image {
            let width = image_state.size[0] as u32;
            let height = image_state.size[1] as u32;
            
            let mut img_buffer: RgbaImage = RgbaImage::new(width, height);
            for (i, pixel) in image_state.color_image.pixels.iter().enumerate() {
                let x = (i % image_state.size[0]) as u32;
                let y = (i / image_state.size[0]) as u32;
                img_buffer.put_pixel(x, y, Rgba([pixel.r(), pixel.g(), pixel.b(), pixel.a()]));
            }

            let mut bytes: Vec<u8> = Vec::new();
            let mut cursor = Cursor::new(&mut bytes);
            if let Err(e) = img_buffer.write_to(&mut cursor, image::ImageFormat::Png) {
                self.last_error = Some(format!("Failed to encode image: {}", e));
                return;
            }

            let filename = if let Some(name) = &image_state.name {
                format!("modified_{}", name)
            } else {
                "modified_image.png".to_string()
            };

            #[cfg(target_arch = "wasm32")]
            {
                download_file(&filename, &bytes);
            }

            #[cfg(not(target_arch = "wasm32"))]
            {
                let path = rfd::FileDialog::new()
                    .set_file_name(&filename)
                    .save_file();
                
                if let Some(path) = path {
                    if let Err(e) = std::fs::write(path, bytes) {
                        self.last_error = Some(format!("Failed to save file: {}", e));
                    }
                }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn download_file(filename: &str, bytes: &[u8]) {
    use wasm_bindgen::JsCast;
    use web_sys::{Blob, Url, HtmlAnchorElement};

    let window = web_sys::window().unwrap();
    let document = window.document().unwrap();
    let body = document.body().unwrap();

    let uint8arr = js_sys::Uint8Array::from(bytes);
    let array = js_sys::Array::new();
    array.push(&uint8arr.buffer());

    let blob = Blob::new_with_u8_array_sequence(&array).unwrap();
    let url = Url::create_object_url_with_blob(&blob).unwrap();

    let a = document.create_element("a").unwrap().dyn_into::<HtmlAnchorElement>().unwrap();
    a.set_href(&url);
    a.set_download(filename);
    a.style().set_property("display", "none").unwrap();
    
    body.append_child(&a).unwrap();
    a.click();
    body.remove_child(&a).unwrap();
    Url::revoke_object_url(&url).unwrap();
}

impl eframe::App for PixelPickerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.capture_inputs(ctx);
        self.process_decode_queue(ctx);

        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::none()
                    .fill(Color32::BLACK)
                    .inner_margin(Margin::symmetric(18.0, 12.0)),
            )
            .show(ctx, |ui| {
                self.render_top_bar(ui);
            });

        egui::SidePanel::right("inspector")
            .frame(
                egui::Frame::none()
                    .fill(Color32::BLACK)
                    .inner_margin(Margin::symmetric(20.0, 20.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.render_inspector(ui);
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::BLACK)
                    .inner_margin(Margin::symmetric(18.0, 16.0)),
            )
            .show(ctx, |ui| {
                self.render_canvas(ui, ctx);
            });

        egui::TopBottomPanel::bottom("status_bar")
            .frame(
                egui::Frame::none()
                    .fill(Color32::BLACK)
                    .inner_margin(Margin::symmetric(18.0, 10.0)),
            )
            .show(ctx, |ui| {
                self.render_status(ui);
            });
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {}
}



#[derive(Clone)]
struct DecodedImage {
    color_image: ColorImage,
    dim: [usize; 2],
    format_label: Option<String>,
}

impl ColorSample {
    fn new(color: Color32, coords: [usize; 2]) -> Self {
        let hex = format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
        let rgb = format!("rgb({}, {}, {})", color.r(), color.g(), color.b());
        let (h, s, l) = rgb_to_hsl(color);
        let hsl = format!("hsl({:.0}, {:.0}%, {:.0}%)", h, s * 100.0, l * 100.0);
        let luminance = compute_luminance(color);
        Self {
            coords,
            color,
            hex,
            rgb,
            hsl,
            luminance,
        }
    }
}

impl ImageState {
    fn pixel(&self, x: usize, y: usize) -> Option<Color32> {
        if x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        Some(self.color_image.pixels[y * self.size[0] + x])
    }

    fn pixel_clamped(&self, x: isize, y: isize) -> Option<Color32> {
        if self.size[0] == 0 || self.size[1] == 0 {
            return None;
        }
        let x = x.clamp(0, (self.size[0] - 1) as isize) as usize;
        let y = y.clamp(0, (self.size[1] - 1) as isize) as usize;
        self.pixel(x, y)
    }
}

fn decode_image(bytes: &[u8]) -> Result<DecodedImage, String> {
    let format = image::guess_format(bytes).ok();
    let dyn_img =
        image::load_from_memory(bytes).map_err(|err| format!("Failed to decode image: {}", err))?;
    let rgba = dyn_img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let color_image = ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
    Ok(DecodedImage {
        color_image,
        dim: [width as usize, height as usize],
        format_label: format.map(image_format_label).map(|s| s.to_string()),
    })
}

fn image_format_label(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "PNG",
        ImageFormat::Jpeg => "JPEG",
        ImageFormat::Gif => "GIF",
        ImageFormat::Bmp => "BMP",
        ImageFormat::Ico => "ICO",
        ImageFormat::WebP => "WEBP",
        _ => "Image",
    }
}

fn extract_data_url_bytes(input: &str) -> Option<Vec<u8>> {
    if !input.starts_with("data:image/") {
        return None;
    }
    let (_, data_part) = input.split_once(";base64,")?;
    BASE64_STANDARD.decode(data_part.as_bytes()).ok()
}

fn rgb_to_hsl(color: Color32) -> (f32, f32, f32) {
    let r = color.r() as f32 / 255.0;
    let g = color.g() as f32 / 255.0;
    let b = color.b() as f32 / 255.0;
    let max = r.max(g.max(b));
    let min = r.min(g.min(b));
    let l = (max + min) / 2.0;

    if max == min {
        return (0.0, 0.0, l);
    }

    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h * 360.0, s, l)
}

fn compute_luminance(color: Color32) -> f32 {
    let r = srgb_to_linear(color.r() as f32 / 255.0);
    let g = srgb_to_linear(color.g() as f32 / 255.0);
    let b = srgb_to_linear(color.b() as f32 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(target_arch = "wasm32")]
pub mod web;
