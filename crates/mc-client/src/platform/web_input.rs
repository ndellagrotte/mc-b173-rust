//! The browser client's mouse capture, wheel, clipboard and full screen
//! (docs/WEB_PORT_PLAN.md Phase 4): the game's side of `input.js`. winit asks
//! for the pointer lock and the full screen too, but does not tell when the
//! browser refuses or ends them, so it is not asked here.

use bevy::prelude::*;
use bevy::window::CursorOptions;
use wasm_bindgen::prelude::*;

use super::{MouseCapture, PageInput};

#[wasm_bindgen(module = "/src/platform/input.js")]
extern "C" {
    #[wasm_bindgen(js_name = capture_mouse)]
    fn js_capture_mouse(on: bool);
    fn mouse_state() -> u32;
    fn capture_hint(shown: bool);
    fn take_wheel() -> Vec<f64>;
    fn take_pasted() -> Option<String>;
    fn take_let_go() -> bool;
    #[wasm_bindgen(js_name = set_fullscreen)]
    fn js_set_fullscreen(on: bool);
    fn take_fullscreen_ended() -> bool;
}

/// What has come in since the last call.
pub fn take_page_input() -> PageInput {
    PageInput {
        mouse: match mouse_state() {
            1 => MouseCapture::Held,
            2 => MouseCapture::Lost,
            3 => MouseCapture::Refused,
            _ => MouseCapture::Free,
        },
        wheel: Some(
            take_wheel()
                .as_chunks()
                .0
                .iter()
                .map(|&[delta, time]| (delta as f32, time))
                .collect(),
        ),
        pasted: take_pasted(),
        let_go: take_let_go(),
        fullscreen_ended: take_fullscreen_ended(),
    }
}

/// Takes the mouse for the game or gives it back. The pointer lock hides the
/// pointer; a page cannot move it, so it is not centred. `cursor` stays as it
/// is: any change to it makes winit end the lock.
pub fn capture_mouse(
    _window: Mut<Window>,
    _cursor: Mut<CursorOptions>,
    grab: bool,
    _recenter: bool,
) {
    js_capture_mouse(grab);
}

/// Tells the player to click while the game has no mouse but wants it.
pub fn show_capture_hint(shown: bool) {
    capture_hint(shown);
}

/// Changes to or from the full screen.
pub fn set_fullscreen(_window: Mut<Window>, on: bool) {
    js_set_fullscreen(on);
}

/// A window keeps the full screen without the focus: the browser decides.
pub const FULLSCREEN_NEEDS_FOCUS: bool = false;

/// Nothing: the text comes with [`PageInput::pasted`]. Reading the clipboard
/// would make the browser ask the player.
pub fn clipboard_text(_clipboard: &mut bevy::clipboard::Clipboard) -> Option<String> {
    None
}
