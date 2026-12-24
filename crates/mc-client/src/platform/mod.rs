//! What differs between the native client and the browser one
//! (docs/WEB_PORT_PLAN.md): the storage behind the data directory, worlds
//! taken from and handed to the player, other files for them, the local time
//! zone, the frame-rate limit's wait, the mouse capture, the full screen, the
//! clipboard and what a script writes. [`native`] and [`web`] have the same functions; this module
//! re-exports the target's. `opfs`, the browser's file system, `web_storage`,
//! the saves in it, and `web_input` are for the browser only.
//!
//! Outside this module only the audio output (`kira_output` and `web_output`
//! in [`crate::sound`]) and the binary (`mc-app`) look at the target. The
//! clocks need no switch: [`crate::clock`] and [`crate::perf`] use `web-time`,
//! which is `std::time` on native targets and `performance.now()` /
//! `Date.now()` in a browser.

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;
#[cfg(target_arch = "wasm32")]
pub mod opfs;
#[cfg(target_arch = "wasm32")]
mod web_input;
#[cfg(target_arch = "wasm32")]
pub mod web_storage;

/// How the capture of the mouse stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseCapture {
    /// The game has the mouse: its motion turns the player.
    Held,
    /// It has not, or not yet.
    Free,
    /// The browser has just taken it back: the player pressed Esc, which the
    /// browser keeps to itself, or left the window.
    Lost,
    /// The browser has just refused it: it wants the player to click first.
    Refused,
}

/// What only a page can tell about the player's input, and winit does not
/// ([`take_page_input`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PageInput {
    /// The mouse capture.
    pub mouse: MouseCapture,
    /// The turns of the wheel: size (120 per notch, up positive) and time in
    /// milliseconds. `None`: the window's own wheel events count.
    pub wheel: Option<Vec<(f32, f64)>>,
    /// Text the player has pasted.
    pub pasted: Option<String>,
    /// Keys and buttons held until now count as released: their release may
    /// have gone elsewhere.
    pub let_go: bool,
    /// The full screen has ended, or was refused, without the game asking.
    pub fullscreen_ended: bool,
}

/// How an import that was started stands (`import_world`'s `poll`).
#[derive(Debug)]
pub enum ImportState {
    /// The player is choosing, or the file is being read.
    Waiting,
    /// The player chose nothing.
    Cancelled,
    /// It is over.
    Done {
        /// What the player gave: a folder, or the name of a zip.
        src: std::path::PathBuf,
        /// The new world's folder name.
        result: Result<String, crate::import::ImportError>,
    },
}
