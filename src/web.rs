#![cfg(target_arch = "wasm32")]

use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    self, ClipboardEvent, Document, Event, FileList, FileReader, HtmlCanvasElement,
    HtmlInputElement, ProgressEvent,
};

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();

    spawn_local(async {
        if let Err(err) = boot().await {
            web_sys::console::error_1(&err);
        }
    });

    Ok(())
}

async fn boot() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("missing window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("missing document"))?;
    let canvas = canvas_element(&document)?;

    let web_options = eframe::WebOptions::default();
    let runner = eframe::WebRunner::new();
    install_paste_listener()?;

    runner
        .start(
            canvas,
            web_options,
            Box::new(|cc| Ok(Box::new(crate::PixelPickerApp::new(cc)))),
        )
        .await
}

fn canvas_element(document: &Document) -> Result<HtmlCanvasElement, JsValue> {
    document
        .get_element_by_id("app")
        .ok_or_else(|| JsValue::from_str("canvas element with id 'app' not found"))?
        .dyn_into::<HtmlCanvasElement>()
        .map_err(|_| JsValue::from_str("failed to cast element to HtmlCanvasElement"))
}

#[wasm_bindgen]
pub fn request_file_dialog() {
    if let Err(err) = request_file_dialog_impl() {
        web_sys::console::error_1(&err);
    }
}

fn request_file_dialog_impl() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("missing window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("missing document"))?;
    let body = document
        .body()
        .ok_or_else(|| JsValue::from_str("missing document body"))?;

    let input: HtmlInputElement = document
        .create_element("input")?
        .dyn_into::<HtmlInputElement>()
        .map_err(|_| JsValue::from_str("failed to create file input"))?;
    input.set_type("file");
    input.set_accept("image/*");
    input.set_multiple(true);
    input.style().set_property("display", "none")?;

    let input_clone = input.clone();
    let onchange = Closure::<dyn FnMut(Event)>::wrap(Box::new(move |_event: Event| {
        if let Some(files) = input_clone.files() {
            process_files(files);
        }

        input_clone.set_value("");
        if let Some(parent) = input_clone.parent_node() {
            if let Err(err) = parent.remove_child(&input_clone) {
                web_sys::console::error_1(&err);
            }
        }
    }));

    input.set_onchange(Some(onchange.as_ref().unchecked_ref()));
    onchange.forget();

    body.append_child(&input)?;
    input.click();
    Ok(())
}

fn process_files(file_list: FileList) {
    let length = file_list.length();
    for idx in 0..length {
        if let Some(file) = file_list.item(idx) {
            let file_name = file.name();
            let reader = match FileReader::new() {
                Ok(reader) => reader,
                Err(err) => {
                    web_sys::console::error_1(&err);
                    continue;
                }
            };

            let reader_clone = reader.clone();
            let name_clone = file_name.clone();
            let onload =
                Closure::<dyn FnMut(ProgressEvent)>::wrap(Box::new(move |_evt: ProgressEvent| {
                    if let Ok(result) = reader_clone.result() {
                        if let Some(buffer) = result.dyn_ref::<ArrayBuffer>() {
                            let bytes = Uint8Array::new(buffer).to_vec();
                            crate::queue_web_file(
                                bytes,
                                if name_clone.is_empty() {
                                    None
                                } else {
                                    Some(name_clone.clone())
                                },
                            );
                        }
                    }
                }));

            reader.set_onload(Some(onload.as_ref().unchecked_ref()));
            if let Err(err) = reader.read_as_array_buffer(&file) {
                web_sys::console::error_1(&err);
            }
            onload.forget();
        }
    }
}

fn install_paste_listener() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("missing window"))?;
    let closure = Closure::<dyn FnMut(ClipboardEvent)>::wrap(Box::new(move |event| {
        if let Some(data) = event.clipboard_data() {
            if let Some(files) = data.files() {
                if files.length() > 0 {
                    event.prevent_default();
                    process_files(files);
                    return;
                }
            }

            if let Ok(text) = data.get_data("text/plain") {
                if let Some(bytes) = crate::extract_data_url_bytes(&text) {
                    event.prevent_default();
                    crate::queue_web_file(bytes, Some("Clipboard".into()));
                }
            }
        }
    }));

    window.add_event_listener_with_callback("paste", closure.as_ref().unchecked_ref())?;
    closure.forget();
    Ok(())
}
