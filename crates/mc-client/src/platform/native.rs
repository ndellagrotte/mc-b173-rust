//! The native half of [`crate::platform`].

#![allow(clippy::disallowed_methods)]

use std::path::Path;
use std::time::Duration;

use bevy::winit::WinitSettings;
use mc_sim::save::{SharedSaveStore, Storage, StorageError};

use super::ImportState;
use crate::export::{self, ExportError, ExportReport};
use crate::paths::SAVES_DIR;
use crate::screenshot::{LocalTime, utc_time};
use crate::storage::FsStorage;

/// The game's storage: the data directory, written behind, region files
/// incrementally (WP-4.3, [`crate::storage`] module docs).
pub fn open_storage(data_dir: &Path) -> Result<Box<dyn Storage>, String> {
    let fs = FsStorage::new(data_dir)
        .map_err(|e| format!("cannot use the data directory: {e}"))?
        .with_write_behind();
    Ok(Box::new(fs))
}

/// Waits until the game's writes are on the disk; the first error, if any.
pub fn flush_writes() -> Result<(), StorageError> {
    crate::storage::flush_writes()
}

/// Whether the game is about to be stopped from outside: a page's business.
pub fn take_leaving() -> bool {
    false
}

/// A world's files being made ready: here they always are.
#[derive(Clone, Debug)]
pub struct WorldFiles;

impl WorldFiles {
    /// `Some` when they are there, or cannot be read.
    pub fn poll(&self) -> Option<Result<(), String>> {
        Some(Ok(()))
    }

    /// How much of them is there, in percent.
    pub fn percent(&self) -> i32 {
        100
    }
}

/// Makes the files of the world folder `name` ready for the storage.
pub fn read_world_files(_name: &str) -> WorldFiles {
    WorldFiles
}

/// Whether worlds come and go as zips, by the browser's file dialog and
/// downloads, instead of folders the player names.
pub const WORLDS_AS_ZIPS: bool = false;

/// An import that was started ([`import_world`]).
#[derive(Debug)]
pub struct WorldImport(Option<ImportState>);

impl WorldImport {
    /// How it stands. `Done` comes once.
    pub fn poll(&mut self) -> ImportState {
        self.0.take().unwrap_or(ImportState::Waiting)
    }
}

/// Imports the save folder `src` ([`crate::import::import_world`]).
pub fn import_world(data_dir: &Path, src: &Path) -> WorldImport {
    WorldImport(Some(ImportState::Done {
        src: src.to_path_buf(),
        result: crate::import::import_world(data_dir, src),
    }))
}

/// Exports the world folder `name` to `target` ([`export::export_world`]).
pub fn export_world(
    _store: &SharedSaveStore,
    data_dir: &Path,
    name: &str,
    target: &Path,
) -> Result<ExportReport, ExportError> {
    // The game's storage writes behind (WP-4.3, `storage` module docs); the
    // export reads the folder with `std::fs`, so the queued writes of this
    // save (or of a world closed just before) must be on disk first.
    crate::storage::wait_writes();
    export::export_world(&data_dir.join(SAVES_DIR), name, target)
}

/// Makes the directory of files later given to [`save_file`].
pub fn create_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())
}

/// Hands the player a finished file: written at `path`.
pub fn save_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

/// The local time of `millis` since the epoch (`new Date()` formatted in
/// the default time zone). Uses `localtime_r` on Unix; elsewhere UTC.
pub fn local_time(millis: i64) -> LocalTime {
    let secs = millis.div_euclid(1000);
    #[cfg(unix)]
    {
        let t: libc::time_t = secs as libc::time_t;
        // SAFETY: `tm` is plain data, fully written by `localtime_r` on
        // success; both pointers are valid for the call.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
        if ok {
            return LocalTime {
                year: tm.tm_year + 1900,
                month: (tm.tm_mon + 1) as u32,
                day: tm.tm_mday as u32,
                hour: tm.tm_hour as u32,
                minute: tm.tm_min as u32,
                second: tm.tm_sec as u32,
            };
        }
    }
    utc_time(secs)
}

/// The frame-rate limit's wait at the end of a frame
/// ([`crate::terrain::power_saver_sleep`]): sleeps `sleep_ms`, if any.
/// `limited` (whether the limit applies at all) is for the browser, which
/// cannot sleep.
pub fn limit_frame_rate(_settings: &mut WinitSettings, _limited: bool, sleep_ms: Option<i64>) {
    if let Some(ms) = sleep_ms {
        std::thread::sleep(Duration::from_millis(ms as u64));
    }
}
