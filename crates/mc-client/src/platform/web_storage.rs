//! The browser client's saves, settings and statistics
//! (docs/WEB_PORT_PLAN.md Phase 3): `data/` in the browser's private file
//! system ([`super::opfs`]) behind a [`CachedStorage`]. The game reads and
//! writes memory; a task carries the changes to the disk in order.
//!
//! - [`start_storage`] comes first: it lists the files and reads those the
//!   title and world screens need. [`read_world_files`] reads a world's.
//! - A write that fails, mostly for lack of space, is tried again every few
//!   seconds for as long as the page is open, and the page says so.
//! - Only one tab may do this at a time ([`lock_saves`]).

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard};

use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::opfs;
use crate::cached_storage::{CachedStorage, world_dir};
use crate::write_queue::Op;

/// The directory of the files.
const DIR: &str = "data";
/// The time between two tries of a failed write, milliseconds.
const RETRY_MS: u32 = 3000;

#[wasm_bindgen(module = "/src/platform/page.js")]
extern "C" {
    fn notice(text: &str);
    async fn sleep(ms: u32);
    fn watch_leaving(unsaved: &Closure<dyn Fn() -> bool>);
    #[wasm_bindgen(js_name = lock_saves)]
    async fn js_lock_saves() -> JsValue;
    /// Whether the page has been hidden, or is about to be left, since the
    /// last call: the time to save.
    pub fn take_leaving() -> bool;
}

thread_local! {
    static STORAGE: OnceCell<CachedStorage> = const { OnceCell::new() };
    /// The writing task runs.
    static WRITING: Cell<bool> = const { Cell::new(false) };
    /// Why something is not on the disk, while that is so.
    static FAILURE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The storage, once [`start_storage`] is through.
pub(super) fn storage() -> Option<CachedStorage> {
    STORAGE.with(|s| s.get().cloned())
}

/// Reserves the saves for this tab. False when another one has them open.
pub async fn lock_saves() -> bool {
    js_lock_saves().await.is_truthy()
}

/// Makes the storage ready for [`super::open_storage`] (module docs). The
/// caller has the lock ([`lock_saves`]).
pub async fn start_storage() -> Result<(), String> {
    if storage().is_some() {
        return Ok(());
    }
    let storage = CachedStorage::default();
    for path in opfs::list_files(DIR).await? {
        storage.add_known(&path);
    }
    for world in storage.delete_leftovers() {
        log::warn!("storage: deleting what is left of the world folder {world}");
    }
    for path in storage.missing_at_start() {
        read_file(&storage, &path).await?;
    }
    storage.on_queued(start_writing);
    let unsaved = storage.clone();
    let unsaved = Closure::<dyn Fn() -> bool>::new(move || unsaved.has_pending());
    watch_leaving(&unsaved);
    unsaved.forget();
    let pending = storage.has_pending();
    STORAGE.with(|s| s.set(storage).ok());
    if pending {
        start_writing();
    }
    Ok(())
}

async fn read_file(storage: &CachedStorage, path: &str) -> Result<(), String> {
    let bytes = opfs::read(&format!("{DIR}/{path}"))
        .await
        .map_err(|e| format!("{path}: {e}"))?;
    if let Some(bytes) = bytes {
        storage.fill(path, bytes);
    }
    Ok(())
}

// ---- writing ----------------------------------------------------------------

/// Starts the writing task unless it runs.
fn start_writing() {
    if !WRITING.replace(true) {
        spawn_local(write_all());
    }
}

/// Empties the queue.
async fn write_all() {
    let storage = storage().expect("the storage has started");
    let mut failed = BTreeSet::new();
    loop {
        if let Some((group, op)) = storage.next_op(&failed) {
            let r = carry_out(&storage, &op).await;
            storage.finish(r.is_ok());
            if let Err(e) = r {
                log::error!("storage: {group}: {e}");
                notice(&format!(
                    "Your game is not being saved: {e}. Keep this page open. Free some disk \
                     space or delete a world, and the game will be saved after all."
                ));
                FAILURE.set(Some(e));
                failed.insert(group);
            }
        } else if failed.is_empty() {
            break;
        } else {
            sleep(RETRY_MS).await;
            failed.clear();
        }
    }
    if FAILURE.take().is_some() {
        notice("");
    }
    WRITING.set(false);
}

async fn carry_out(storage: &CachedStorage, op: &Op<String>) -> Result<(), String> {
    match op {
        Op::Write { path, bytes } => opfs::write(&format!("{DIR}/{path}"), bytes).await,
        Op::Delete { path } => {
            opfs::remove(&format!("{DIR}/{path}")).await?;
            // The directories that became empty.
            let mut dir = path.as_str();
            while let Some((parent, _)) = dir.rsplit_once('/') {
                dir = parent;
                if !storage.is_dir_empty(dir) {
                    break;
                }
                opfs::remove_if_empty(&format!("{DIR}/{dir}")).await;
            }
            Ok(())
        }
        Op::Rename { .. } => unreachable!("CachedStorage queues a write and a delete instead"),
    }
}

/// Waits until everything is on the disk, or fails to get there.
pub async fn flush_storage() -> Result<(), String> {
    while storage().is_some_and(|s| s.has_pending()) {
        if let Some(e) = FAILURE.with_borrow(Option::clone) {
            return Err(e);
        }
        sleep(20).await;
    }
    Ok(())
}

// ---- reading a world --------------------------------------------------------

/// A world's files on their way into memory ([`read_world_files`]).
#[derive(Clone, Debug)]
pub struct WorldFiles(Arc<Mutex<Reading>>);

#[derive(Debug, Default)]
struct Reading {
    done: usize,
    total: usize,
    result: Option<Result<(), String>>,
}

impl WorldFiles {
    fn state(&self) -> MutexGuard<'_, Reading> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `Some` when they are there, or cannot be read.
    pub fn poll(&self) -> Option<Result<(), String>> {
        self.state().result.clone()
    }

    /// How much of them is there, in percent.
    pub fn percent(&self) -> i32 {
        let s = self.state();
        (s.done * 100 / s.total.max(1)) as i32
    }
}

/// Reads all files of the world folder `name` into memory, and forgets those
/// of other worlds: their region files may be large.
pub fn read_world_files(name: &str) -> WorldFiles {
    let files = WorldFiles(Arc::default());
    let Some(storage) = storage() else {
        files.state().result = Some(Err("the storage has not started".into()));
        return files;
    };
    storage.forget_other_worlds(name);
    let missing = storage.missing_under(&world_dir(name));
    files.state().total = missing.len();
    if missing.is_empty() {
        files.state().result = Some(Ok(()));
        return files;
    }
    let reading = files.clone();
    spawn_local(async move {
        let mut result = Ok(());
        for path in missing {
            result = read_file(&storage, &path).await;
            if let Err(e) = &result {
                notice(&format!(
                    "This world cannot be read: {e}. Reload the page to try again."
                ));
                break;
            }
            reading.state().done += 1;
        }
        reading.state().result = Some(result);
    });
    files
}
