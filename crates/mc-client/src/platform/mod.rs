//! What differs between the native client and the browser one
//! (docs/WEB_PORT_PLAN.md, Phase 1): the storage behind the data directory,
//! files handed to the player, the local time zone and the frame-rate
//! limit's wait. [`native`] and [`web`] have the same functions; this module
//! re-exports the target's. `opfs` is the browser's file system, for the
//! browser only.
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
