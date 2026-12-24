//! The browser entry point (docs/WEB_PORT_PLAN.md): checks for WebGPU, then
//! starts the game on the page's canvas (`web/index.html`) with the files the
//! first-run [`setup`] stored. Without them, or with `?setup` in the address,
//! the setup page comes first. Start-up errors and panics are shown on the
//! page. Worlds and settings are kept by
//! [`mc_client::platform::web_storage`], for one tab at a time.

mod setup;

use bevy::app::PanicHandlerPlugin;
use bevy::prelude::*;
use mc_client::app::ScreenKind;
use mc_client::platform::{page_parameter, page_script, web_storage};
use mc_client::script::Script;
use mc_client::{ClientConfig, Game, StartAction};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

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

unsafe extern "C" {
    /// Runs the constructors that the linker has collected.
    safe fn __wasm_call_ctors();
}

/// The browser `main`: returns at once, the start-up goes on as a task.
pub fn main() {
    // Unless the program does this itself, the linker makes every call from
    // JavaScript run the constructors again, and Bevy has thousands: it
    // registers its reflected types with them. In a build with LTO that took a
    // third of the time (docs/PERF.md §9).
    __wasm_call_ctors();
    mc_client::perf::mark_process_start();
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        show_error(&format!(
            "The game has crashed. Reload the page to start again. Your world is as it was \
             saved last, a few seconds ago at most.\n\n{info}"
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
    if !web_storage::lock_saves().await {
        return Err(
            "The game is already open in another tab or window. Two at once would damage \
             your worlds. Close the other one, then reload this page."
                .into(),
        );
    }
    let jar = match setup::installed_jar().await? {
        Some(jar) if !page_parameter("setup") => jar,
        jar => {
            show_status("");
            setup::run(jar).await;
            // Wasm memory never shrinks, and setup may have used a lot.
            setup::reload();
            return Ok(());
        }
    };
    web_storage::start_storage()
        .await
        .map_err(|e| format!("Your worlds cannot be read: {e}\n\nReload the page to try again."))?;
    let sounds = setup::installed_sounds()
        .await
        .map_err(|e| format!("The sounds cannot be read: {e}\n\nReload the page to try again."))?;
    let mut config =
        ClientConfig::from_memory(jar, sounds, StartAction::Title).map_err(|e| e.to_string())?;
    if let Some(text) = page_script() {
        take_script(&mut config, &text)?;
    }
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
    .add_systems(Update, update_setup_link)
    .run();
    Ok(())
}

/// Sets what a browser test asks for: a script, and what native takes from its
/// command line (`--world`, `--seed`, `--username`).
fn take_script(config: &mut ClientConfig, text: &str) -> Result<(), String> {
    config.script = Some(Script::parse(text)?);
    let v = js_sys::JSON::parse(text).map_err(|_| "the script is not JSON")?;
    let field = |name: &str| js_sys::Reflect::get(&v, &name.into()).ok()?.as_string();
    if let Some(name) = field("username") {
        config.username = Some(name);
    }
    if let Some(name) = field("world") {
        config.start = StartAction::World {
            name,
            seed: field("seed"),
        };
    }
    Ok(())
}

/// Shows "Replace game files" on the main menu only: other screens have
/// buttons in its corner.
fn update_setup_link(game: NonSend<Game>, mut shown: Local<bool>) {
    let menu = game.current_screen.as_ref().map(|s| &s.kind) == Some(&ScreenKind::MainMenu);
    let show = menu && game.the_world.is_none() && !game.is_loading();
    if *shown != show {
        *shown = show;
        show_setup_link(show);
    }
}

fn show_setup_link(shown: bool) {
    if let Some(e) = element("setup-link") {
        e.unchecked_into::<web_sys::HtmlElement>()
            .set_hidden(!shown);
    }
}

/// Shows `text` over the canvas; an empty one hides the line.
fn show_status(text: &str) {
    set_text("status", text);
}

/// Shows an error in place of the game.
fn show_error(text: &str) {
    show_setup_link(false);
    set_text("status", "");
    set_text("error", text);
}

fn set_text(id: &str, text: &str) {
    if let Some(e) = element(id) {
        e.set_text_content(Some(text));
    }
}

fn element(id: &str) -> Option<web_sys::Element> {
    web_sys::window()?.document()?.get_element_by_id(id)
}
