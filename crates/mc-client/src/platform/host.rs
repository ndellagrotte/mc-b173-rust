//! The host's stand-in for [`crate::platform`]'s browser half: enough for the
//! unit tests to build and run. The game itself runs in a browser only.

use std::path::Path;

use bevy::clipboard::Clipboard;
use bevy::prelude::*;
use bevy::window::CursorOptions;
use bevy::winit::WinitSettings;
use mc_sim::save::{SharedSaveStore, Storage};

use super::{ImportState, MouseCapture, PageInput};
use crate::cached_storage::CachedStorage;
use crate::export::{ExportError, ExportReport};
use crate::screenshot::{LocalTime, utc_time};
use crate::world_zip::export_world_zip;

/// An empty storage in memory.
pub fn open_storage() -> Result<Box<dyn Storage>, String> {
    Ok(Box::new(CachedStorage::default()))
}

/// Never: nothing stops a test from outside.
pub fn take_leaving() -> bool {
    false
}

/// A world's files, which are in memory already.
#[derive(Clone, Debug)]
pub struct WorldFiles;

impl WorldFiles {
    /// They are there.
    pub fn poll(&self) -> Option<Result<(), String>> {
        Some(Ok(()))
    }

    /// All of them.
    pub fn percent(&self) -> i32 {
        100
    }
}

/// Nothing to read.
pub fn read_world_files(_name: &str) -> WorldFiles {
    WorldFiles
}

/// An import that was started ([`import_world`]).
#[derive(Debug)]
pub struct WorldImport;

impl WorldImport {
    /// Cancelled.
    pub fn poll(&mut self) -> ImportState {
        ImportState::Cancelled
    }
}

/// There is nobody to choose a zip.
pub fn import_world() -> WorldImport {
    WorldImport
}

/// Exports the world folder `name`; the zip goes nowhere.
pub fn export_world(store: &SharedSaveStore, name: &str) -> Result<ExportReport, ExportError> {
    let (report, _) = export_world_zip(store.borrow_mut().storage.as_mut(), name)?;
    Ok(report)
}

/// The file goes nowhere.
pub fn save_file(_path: &Path, _bytes: &[u8]) -> Result<(), String> {
    Ok(())
}

/// The output goes nowhere.
pub fn save_output(_path: &Path, _bytes: &[u8]) -> Result<(), String> {
    Ok(())
}

/// Nobody waits for a script.
pub fn script_done() {}

/// UTC: std has no time zones.
pub fn local_time(millis: i64) -> LocalTime {
    utc_time(millis.div_euclid(1000))
}

/// No limit.
pub fn limit_frame_rate(_settings: &mut WinitSettings, _limited: bool, _sleep_ms: Option<i64>) {}

/// The mouse is always there, and there is no page.
pub fn take_page_input() -> PageInput {
    PageInput {
        mouse: MouseCapture::Held,
        wheel: None,
        pasted: None,
        let_go: false,
        fullscreen_ended: false,
    }
}

/// There is no mouse.
pub fn capture_mouse(
    _window: Mut<Window>,
    _cursor: Mut<CursorOptions>,
    _grab: bool,
    _recenter: bool,
) {
}

/// There is no page.
pub fn show_capture_hint(_shown: bool) {}

/// There is no screen.
pub fn set_fullscreen(_window: Mut<Window>, _on: bool) {}

/// Nothing.
pub fn clipboard_text(_clipboard: &mut Clipboard) -> Option<String> {
    None
}

/// No.
pub fn sound_log_wanted() -> bool {
    false
}

/// See `web`'s.
pub const MESH_SLICE: Option<i64> = None;

/// No.
pub fn perf_log_wanted() -> bool {
    false
}
