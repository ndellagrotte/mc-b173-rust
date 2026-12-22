//! What differs between the native client and the browser one
//! (docs/WEB_PORT_PLAN.md): the storage behind the data directory, worlds
//! taken from and handed to the player, other files for them, the local time
//! zone and the frame-rate limit's wait. [`native`] and [`web`] have the same
//! functions; this module re-exports the target's. `opfs`, the browser's file
//! system, and `web_storage`, the saves in it, are for the browser only.
//!
//! Outside this module only the audio output ([`crate::sound::music`]) and
//! the binary (`mc-app`) look at the target. The clocks need no switch:
//! [`crate::clock`] and [`crate::perf`] use `web-time`, which is `std::time`
//! on native targets and `performance.now()` / `Date.now()` in a browser.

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
pub mod web_storage;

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
