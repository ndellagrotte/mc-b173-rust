//! Files in the browser's private file system (OPFS, docs/WEB_PORT_PLAN.md
//! W6), by `/`-separated path from its root. Errors are texts for the player.

use std::collections::BTreeMap;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use web_sys::{
    DomException, File, FileSystemDirectoryHandle, FileSystemFileHandle,
    FileSystemGetDirectoryOptions, FileSystemGetFileOptions, FileSystemHandle,
    FileSystemHandleKind, FileSystemRemoveOptions, FileSystemWritableFileStream,
};

use super::js_message;

/// The bytes of the file at `path`; `None` when there is none.
pub async fn read(path: &str) -> Result<Option<Vec<u8>>, String> {
    found(async { read_file(&open(path).await?).await }.await)
}

/// The files at `paths` with their bytes, read side by side; without those
/// that are not there.
pub async fn read_all(paths: Vec<String>) -> Result<BTreeMap<String, Vec<u8>>, String> {
    // The JavaScript side keeps the bytes until all are there.
    let reads = js_sys::Array::new();
    for path in &paths {
        let path = path.clone();
        reads.push(&future_to_promise(async move {
            match found(open(&path).await)? {
                Some(file) => JsFuture::from(file.array_buffer()).await,
                None => Ok(JsValue::NULL),
            }
        }));
    }
    let read = JsFuture::from(js_sys::Promise::all(&reads))
        .await
        .map_err(js_message)?;
    let read: js_sys::Array = read.unchecked_into();
    Ok(paths
        .into_iter()
        .zip(read.iter())
        .filter(|(_, buffer)| !buffer.is_null())
        .map(|(path, buffer)| (path, js_sys::Uint8Array::new(&buffer).to_vec()))
        .collect())
}

/// The file at `path`, not read yet.
pub async fn open(path: &str) -> Result<File, JsValue> {
    let (dir, name) = parent(path, false).await?;
    let handle = JsFuture::from(dir.get_file_handle(name)).await?;
    let file = JsFuture::from(handle.unchecked_into::<FileSystemFileHandle>().get_file());
    Ok(file.await?.unchecked_into())
}

/// The bytes of a file handle's or a file picker's `file`.
pub async fn read_file(file: &File) -> Result<Vec<u8>, JsValue> {
    let buffer = JsFuture::from(file.array_buffer()).await?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Writes the file at `path`, making its directories. The file changes only
/// when all of it is written: until then the old one, if any, stays.
pub async fn write(path: &str, bytes: &[u8]) -> Result<(), String> {
    let r: Result<(), JsValue> = async {
        let (dir, name) = parent(path, true).await?;
        let create = FileSystemGetFileOptions::new();
        create.set_create(true);
        let handle = JsFuture::from(dir.get_file_handle_with_options(name, &create)).await?;
        let handle: FileSystemFileHandle = handle.unchecked_into();
        let out = JsFuture::from(handle.create_writable()).await?;
        let out: FileSystemWritableFileStream = out.unchecked_into();
        // A copy: wasm memory may move while the browser writes.
        let bytes = js_sys::Uint8Array::from(bytes);
        JsFuture::from(out.write_with_buffer_source(&bytes)?).await?;
        JsFuture::from(out.close()).await?;
        Ok(())
    }
    .await;
    r.map_err(js_message)
}

/// The paths of all files in the directory `path`, relative to it, sorted;
/// none when there is no such directory.
pub async fn list_files(path: &str) -> Result<Vec<String>, String> {
    let r = async {
        let (parent, name) = parent(path, false).await?;
        let root = JsFuture::from(parent.get_directory_handle(name)).await?;
        let mut dirs: Vec<(FileSystemDirectoryHandle, String)> =
            vec![(root.unchecked_into(), String::new())];
        let mut files = Vec::new();
        while let Some((dir, prefix)) = dirs.pop() {
            let entries = dir.values();
            loop {
                let next: js_sys::IteratorNext =
                    JsFuture::from(entries.next()?).await?.unchecked_into();
                if next.done() {
                    break;
                }
                let entry: FileSystemHandle = next.value().unchecked_into();
                let path = format!("{prefix}{}", entry.name());
                if entry.kind() == FileSystemHandleKind::Directory {
                    dirs.push((entry.unchecked_into(), format!("{path}/")));
                } else {
                    files.push(path);
                }
            }
        }
        files.sort();
        Ok(files)
    };
    Ok(found(r.await)?.unwrap_or_default())
}

/// Removes the directory at `path` if it is there and empty.
pub async fn remove_if_empty(path: &str) {
    let _: Result<(), JsValue> = async {
        let (dir, name) = parent(path, false).await?;
        JsFuture::from(dir.remove_entry(name)).await?;
        Ok(())
    }
    .await;
}

/// Removes the file or the whole directory at `path`, if there is one.
pub async fn remove(path: &str) -> Result<(), String> {
    let r = async {
        let (dir, name) = parent(path, false).await?;
        let recursive = FileSystemRemoveOptions::new();
        recursive.set_recursive(true);
        JsFuture::from(dir.remove_entry_with_options(name, &recursive)).await?;
        Ok(())
    };
    found(r.await).map(|_| ())
}

/// The directory of `path` and the name in it.
async fn parent(path: &str, create: bool) -> Result<(FileSystemDirectoryHandle, &str), JsValue> {
    let storage = web_sys::window().ok_or("no window")?.navigator().storage();
    let root = JsFuture::from(storage.get_directory()).await?;
    let mut dir: FileSystemDirectoryHandle = root.unchecked_into();
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let options = FileSystemGetDirectoryOptions::new();
    options.set_create(create);
    for d in dirs.split('/').filter(|d| !d.is_empty()) {
        let sub = JsFuture::from(dir.get_directory_handle_with_options(d, &options)).await?;
        dir = sub.unchecked_into();
    }
    Ok((dir, name))
}

/// Turns "there is no such file" into `None`.
fn found<T>(r: Result<T, JsValue>) -> Result<Option<T>, String> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e)
            if e.dyn_ref::<DomException>()
                .is_some_and(|e| e.name() == "NotFoundError") =>
        {
            Ok(None)
        }
        Err(e) => Err(js_message(e)),
    }
}
