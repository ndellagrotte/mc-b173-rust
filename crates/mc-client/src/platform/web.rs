//! The browser half of [`crate::platform`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bevy::winit::{UpdateMode, WinitSettings};
use mc_sim::save::{SharedSaveStore, Storage, StorageError};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::File;

pub use super::web_input::{
    FULLSCREEN_NEEDS_FOCUS, capture_mouse, clipboard_text, set_fullscreen, show_capture_hint,
    take_page_input,
};
use super::web_storage::storage;
pub use super::web_storage::{WorldFiles, read_world_files, take_leaving};
use super::{ImportState, opfs};
use crate::cached_storage::world_dir;
use crate::export::{ExportError, ExportReport};
use crate::gui::menu::create_world::sanitize_folder_name;
use crate::import::{ImportError, import_files};
use crate::screenshot::LocalTime;
use crate::world_zip::{export_world_zip, read_world_zip};

#[wasm_bindgen(module = "/src/platform/page.js")]
extern "C" {
    async fn pick_file(accept: &str) -> JsValue;
    fn limit_frames(rate: u32);
    fn script_output(path: &str, bytes: &[u8]);
    /// The JSON text of `window.mcScript`, which only a test can set
    /// (`page.js`): a script ([`crate::script`]) with what native takes from
    /// its command line.
    pub fn page_script() -> Option<String>;
    /// Tells the test that the script is through.
    pub fn script_done();
}

/// The game's storage: the browser's private file system. The page has
/// started it ([`super::web_storage::start_storage`]).
pub fn open_storage(_data_dir: &Path) -> Result<Box<dyn Storage>, String> {
    Ok(Box::new(storage().ok_or("the storage has not started")?))
}

/// Nothing to wait for: the page goes on writing by itself, and says so if
/// it cannot.
pub fn flush_writes() -> Result<(), StorageError> {
    Ok(())
}

/// Whether worlds come and go as zips, by the browser's file dialog and
/// downloads, instead of folders the player names.
pub const WORLDS_AS_ZIPS: bool = true;

/// Whether the title screen has no Quit Game button: a page has nothing to quit
/// to. Vanilla left it out in its browser applet.
pub const HIDE_QUIT_BUTTON: bool = true;

/// Where the first-run setup keeps the files of `resources/`, by resource name,
/// in the browser's private file system ([`opfs`]). The records among them are
/// decoded already ([`crate::instance_zip`]).
pub const RESOURCES: &str = "game/resources";

/// The largest zip read: it is held in memory.
pub const MAX_ZIP: f64 = (1u32 << 30) as f64;

/// An import that was started ([`import_world`]).
#[derive(Debug)]
pub struct WorldImport(Arc<Mutex<Option<ImportState>>>);

impl WorldImport {
    /// How it stands. `Done` and `Cancelled` come once.
    pub fn poll(&mut self) -> ImportState {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.take().unwrap_or(ImportState::Waiting)
    }
}

/// Lets the player choose a zipped world and imports it (`src` is not used).
pub fn import_world(_data_dir: &Path, _src: &Path) -> WorldImport {
    let state = Arc::new(Mutex::new(None));
    let import = WorldImport(state.clone());
    spawn_local(async move {
        let new = match pick_file(".zip,application/zip").await.dyn_into::<File>() {
            Ok(zip) => ImportState::Done {
                src: PathBuf::from(zip.name()),
                result: import_zip(&zip).await,
            },
            Err(_) => ImportState::Cancelled,
        };
        *state.lock().unwrap_or_else(|e| e.into_inner()) = Some(new);
    });
    import
}

async fn import_zip(zip: &File) -> Result<String, ImportError> {
    if zip.size() > MAX_ZIP {
        return Err(ImportError::Read("the zip is larger than 1 GB".into()));
    }
    let bytes = opfs::read_file(zip)
        .await
        .map_err(|e| ImportError::Read(js_message(e)))?;
    let (name, files) =
        read_world_zip(&zip.name(), bytes).map_err(|e| ImportError::Read(e.to_string()))?;
    import_world_files(&name, files)
}

/// Imports a world folder out of a zip.
pub fn import_world_files(
    name: &str,
    files: Vec<(String, Vec<u8>)>,
) -> Result<String, ImportError> {
    let storage = open_storage(Path::new("")).map_err(ImportError::Write)?;
    import_files(storage, &sanitize_folder_name(name), files)
}

/// Deletes the world folder `name`.
pub fn delete_world(name: &str) {
    if let Some(s) = storage() {
        s.delete_dir(&world_dir(name));
    }
}

/// Exports the world folder `name` as a zip the browser downloads (`target`
/// is not used). Its files have been read ([`read_world_files`]).
pub fn export_world(
    store: &SharedSaveStore,
    _data_dir: &Path,
    name: &str,
    _target: &Path,
) -> Result<ExportReport, ExportError> {
    let (report, zip) = export_world_zip(store.borrow_mut().storage.as_mut(), name)?;
    save_file(&report.path, &zip).map_err(ExportError::Write)?;
    Ok(report)
}

/// Nothing to make: [`save_file`] downloads.
pub fn create_dir(_dir: &Path) -> Result<(), String> {
    Ok(())
}

/// Hands the player a finished file: a download under `path`'s file name.
pub fn save_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    download(&name, bytes).map_err(|e| format!("cannot download {name}: {e:?}"))
}

/// Keeps an output of the scripted-input mode ([`crate::script`]) for the
/// test that drives the page.
pub fn save_output(path: &Path, bytes: &[u8]) -> Result<(), String> {
    script_output(&path.to_string_lossy(), bytes);
    Ok(())
}

/// A JavaScript exception's text.
pub fn js_message(e: JsValue) -> String {
    let full = e
        .dyn_ref::<web_sys::DomException>()
        .is_some_and(|e| e.name() == "QuotaExceededError");
    if full {
        return "the storage this browser has for the page is full".into();
    }
    match e.dyn_ref::<js_sys::Error>() {
        Some(e) => String::from(e.message()),
        None => format!("{e:?}"),
    }
}

fn download(name: &str, bytes: &[u8]) -> Result<(), JsValue> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let a: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    a.set_href(&url);
    a.set_download(name);
    a.click();
    // The click has already taken its reference to the blob.
    web_sys::Url::revoke_object_url(&url)
}

/// The local time of `millis` since the epoch (JavaScript's `Date`, in the
/// browser's time zone).
pub fn local_time(millis: i64) -> LocalTime {
    let d = js_sys::Date::new(&JsValue::from_f64(millis as f64));
    LocalTime {
        year: d.get_full_year() as i32,
        month: d.get_month() + 1,
        day: d.get_date(),
        hour: d.get_hours(),
        minute: d.get_minutes(),
        second: d.get_seconds(),
    }
}

/// The frame-rate limit ([`crate::terrain::power_saver_sleep`]). A page
/// cannot sleep, so while `limited` it leaves out animation frames instead, to
/// have 40 a second. `sleep_ms`, the native sleep, is not used (so neither is
/// its 10 ms menu quirk).
///
/// The event loop itself always runs once per animation frame, also without
/// the focus: a timer would leave no frame to save in when the page goes
/// (`page.js`).
pub fn limit_frame_rate(settings: &mut WinitSettings, limited: bool, _sleep_ms: Option<i64>) {
    limit_frames(if limited { 40 } else { 0 });
    let always = UpdateMode::Continuous;
    if settings.focused_mode != always || settings.unfocused_mode != always {
        settings.focused_mode = always;
        settings.unfocused_mode = always;
    }
}

/// Whether the page's address has the parameter `name` (`?name`, `?a&name`).
pub fn page_parameter(name: &str) -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|s| s.trim_start_matches('?').split('&').any(|p| p == name))
}

/// Whether every sound decision is to be logged, to the browser's console:
/// `?sound-log` in the address.
pub fn sound_log_wanted() -> bool {
    page_parameter("sound-log")
}

/// How long after its start a frame may go on rebuilding terrain sections, in
/// nanoseconds ([`crate::terrain`], "Without threads"). A page has one thread,
/// and what is left of a 60 Hz frame is for drawing it.
pub const MESH_SLICE: Option<i64> = Some(8_000_000);

/// The zlib level chunks are saved at. An autosave deflates up to 24 chunks
/// on the page's only thread. This level takes a third of the default's time
/// and makes files a third larger (docs/PERF.md §9).
pub const CHUNK_ZLIB_LEVEL: u32 = 2;

/// Whether the performance counters are to be logged ([`crate::perf::perf_log`]),
/// to the browser's console: `?perf-log` in the address.
pub fn perf_log_wanted() -> bool {
    page_parameter("perf-log")
}
