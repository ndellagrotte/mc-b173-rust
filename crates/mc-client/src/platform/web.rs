//! The browser half of [`crate::platform`].

use std::path::Path;
use std::time::Duration;

use bevy::winit::{UpdateMode, WinitSettings};
use mc_sim::save::{MemoryStorage, Storage};
use wasm_bindgen::{JsCast, JsValue};

use crate::screenshot::LocalTime;

/// The game's storage: memory only, so nothing outlives the page
/// (docs/WEB_PORT_PLAN.md Phase 3 puts it on the browser's private file
/// system).
pub fn open_storage(_data_dir: &Path) -> Result<Box<dyn Storage>, String> {
    Ok(Box::new(MemoryStorage::default()))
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

/// A JavaScript exception's text.
pub fn js_message(e: JsValue) -> String {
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
/// cannot sleep, so while `limited` the event loop skips display frames
/// instead: it updates every 1/40 s on a timer, whatever the input, and
/// otherwise once per display frame. `sleep_ms`, the native sleep, is not
/// used (so neither is its 10 ms menu quirk).
pub fn limit_frame_rate(settings: &mut WinitSettings, limited: bool, _sleep_ms: Option<i64>) {
    let mode = if limited {
        UpdateMode::Reactive {
            wait: Duration::from_millis(1000 / 40),
            react_to_device_events: false,
            react_to_user_events: false,
            react_to_window_events: false,
        }
    } else {
        UpdateMode::Continuous
    };
    if settings.focused_mode != mode {
        settings.focused_mode = mode;
    }
}
