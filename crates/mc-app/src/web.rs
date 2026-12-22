//! The browser entry point (docs/WEB_PORT_PLAN.md, Phase 1): checks for
//! WebGPU, fetches the client jar from Mojang, checks its SHA-1 and starts
//! the game on the page's canvas (`web/index.html`). Start-up errors and
//! panics are shown on the page.
//!
//! For now there are no sounds and nothing is saved.

use bevy::app::PanicHandlerPlugin;
use bevy::prelude::*;
use mc_client::assets::ResourcesDir;
use mc_client::{ClientConfig, StartAction};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

/// The Beta 1.7.3 client jar at Mojang (WEB_PORT_PLAN W4). The path holds
/// its SHA-1.
const JAR_URL: &str =
    "https://launcher.mojang.com/v1/objects/43db9b498cb67058d2e12d394e6507722e71bb45/client.jar";
/// The jar's SHA-1.
const JAR_SHA1: &str = "43db9b498cb67058d2e12d394e6507722e71bb45";

/// The page's canvas.
const CANVAS: &str = "#game";

#[wasm_bindgen(inline_js = r#"
export async function webgpu_available() {
    return !!navigator.gpu && (await navigator.gpu.requestAdapter()) !== null;
}
"#)]
extern "C" {
    /// Whether the browser has WebGPU and an adapter for it.
    #[wasm_bindgen(catch)]
    async fn webgpu_available() -> Result<JsValue, JsValue>;
}

/// The browser `main`: returns at once, the start-up goes on as a task.
pub fn main() {
    mc_client::perf::mark_process_start();
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        show_error(&format!(
            "The game has crashed. Reload the page to start again.\n\n{info}"
        ));
    }));
    spawn_local(async {
        if let Err(e) = start().await {
            show_error(&e);
        }
    });
}

async fn start() -> Result<(), String> {
    let gpu = webgpu_available().await;
    if !gpu.is_ok_and(|v| v.is_truthy()) {
        return Err(
            "This game needs WebGPU, which this browser does not offer here. \
             Use a current version of Chrome, Edge, Firefox or Safari, and open the \
             page over HTTPS or from localhost. In Firefox on Linux, WebGPU may be \
             off: set dom.webgpu.enabled to true in about:config."
                .into(),
        );
    }
    show_status("Downloading the Beta 1.7.3 client from Mojang…");
    let jar = fetch_jar()
        .await
        .map_err(|e| format!("Could not download the Beta 1.7.3 client from Mojang: {e}"))?;
    let config = ClientConfig::from_memory(jar, ResourcesDir::default(), StartAction::Title)
        .map_err(|e| e.to_string())?;
    show_status("");
    crate::app(
        config,
        Window {
            canvas: Some(CANVAS.into()),
            fit_canvas_to_parent: true,
            prevent_default_event_handling: true,
            ..crate::window()
        },
        // It would replace the hook set in `main`.
        DefaultPlugins.build().disable::<PanicHandlerPlugin>(),
    )
    .run();
    Ok(())
}

/// [`JAR_URL`]'s bytes, checked against [`JAR_SHA1`].
async fn fetch_jar() -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("no window")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_str(JAR_URL))
        .await
        .map_err(js_message)?
        .unchecked_into();
    if !response.ok() {
        return Err(format!("the server answered {}", response.status()));
    }
    let body = response.array_buffer().map_err(js_message)?;
    let body = JsFuture::from(body).await.map_err(js_message)?;
    let jar = js_sys::Uint8Array::new(&body);
    let subtle = window.crypto().map_err(js_message)?.subtle();
    let digest = subtle
        .digest_with_str_and_buffer_source("SHA-1", &jar)
        .map_err(js_message)?;
    let digest = JsFuture::from(digest).await.map_err(js_message)?;
    let sha1: String = js_sys::Uint8Array::new(&digest)
        .to_vec()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if sha1 != JAR_SHA1 {
        return Err(format!("wrong file (SHA-1 {sha1}, expected {JAR_SHA1})"));
    }
    Ok(jar.to_vec())
}

/// A JavaScript exception's text.
fn js_message(e: JsValue) -> String {
    match e.dyn_ref::<js_sys::Error>() {
        Some(e) => String::from(e.message()),
        None => format!("{e:?}"),
    }
}

/// Shows `text` over the canvas; an empty one hides the line.
fn show_status(text: &str) {
    set_text("status", text);
}

/// Shows an error in place of the game.
fn show_error(text: &str) {
    set_text("status", "");
    set_text("error", text);
}

fn set_text(id: &str, text: &str) {
    if let Some(e) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(id))
    {
        e.set_text_content(Some(text));
    }
}
