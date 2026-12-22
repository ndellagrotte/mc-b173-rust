//! A world as a zip, the browser client's way in and out for saves
//! (docs/WEB_PORT_PLAN.md Phase 3; the native client copies folders). The
//! zip holds the world folder, so it unpacks into `.minecraft/saves` and can
//! be imported again. Nothing here is the browser's own, so it is tested on
//! the host.

use std::io::{Cursor, Write};
use std::path::PathBuf;

use mc_sim::save::{Storage, StorageError, path_join};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::cached_storage::world_dir;
use crate::export::{ExportError, ExportReport, world_digest};
use crate::zip_files::{Files, ZipError, ZipFiles};

/// The most a world may unpack to: it is held in wasm memory more than once.
pub const MAX_UNPACKED: u64 = 512 << 20;

/// Reads a zip with one world in it, at any depth: the world folder's name
/// (`zip_name`'s when the world is not in a folder) and its files.
pub fn read_world_zip(zip_name: &str, bytes: Vec<u8>) -> Result<(String, Files), ZipError> {
    let mut zip = ZipFiles::open(bytes)?;
    let roots = zip.folders_with("level.dat");
    let depth = |root: &str| root.matches('/').count();
    let root = *roots.first().ok_or(ZipError::NoWorld)?;
    let side_by_side = roots.iter().filter(|r| depth(r) == depth(root));
    let names: Vec<String> = side_by_side.map(|r| folder_name(r).to_string()).collect();
    if names.len() > 1 {
        return Err(ZipError::SeveralWorlds(names));
    }
    let name = match folder_name(root) {
        "" => zip_name.strip_suffix(".zip").unwrap_or(zip_name),
        name => name,
    };
    let (name, root) = (name.to_string(), root.to_string());
    let files = zip
        .read_folder(&root, MAX_UNPACKED)?
        .ok_or(ZipError::WorldTooLarge)?;
    Ok((name, files))
}

/// The last component of "…/".
fn folder_name(root: &str) -> &str {
    let root = root.trim_end_matches('/');
    root.rsplit('/').next().unwrap_or(root)
}

/// The zip of the world folder `name` with `files` in it.
pub fn zip_world(name: &str, files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let zip = || -> zip::result::ZipResult<Vec<u8>> {
        // Chunks are compressed already; only their padding is to be won.
        let options = SimpleFileOptions::default().compression_level(Some(1));
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (path, bytes) in files {
            w.start_file(format!("{name}/{path}"), options)?;
            w.write_all(bytes)?;
        }
        Ok(w.finish()?.into_inner())
    };
    zip().map_err(|e| e.to_string())
}

/// The files of the world `name` in `storage`, by path in its folder.
pub fn read_world(storage: &mut dyn Storage, name: &str) -> Result<Files, StorageError> {
    let root = world_dir(name);
    let mut out = Files::new();
    let mut dirs = vec![root.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in storage.list(&dir)? {
            let path = path_join(&dir, &entry);
            // A directory reads as absent.
            match storage.read(&path)? {
                Some(bytes) => out.push((path[root.len() + 1..].to_string(), bytes)),
                None => dirs.push(path),
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Checks the world `name` as the folder export does
/// ([`crate::export::world_digest`]) and zips it. The zip is read back and
/// compared with the world.
pub fn export_world_zip(
    storage: &mut dyn Storage,
    name: &str,
) -> Result<(ExportReport, Vec<u8>), ExportError> {
    let files = read_world(storage, name).map_err(|e| ExportError::Read(e.to_string()))?;
    if files.is_empty() {
        return Err(ExportError::NoWorld(name.to_string()));
    }
    let digest = world_digest(&files)?;
    let zip = zip_world(name, &files).map_err(ExportError::Write)?;
    let back = ZipFiles::open(zip.clone())
        .and_then(|mut z| z.read_folder(&format!("{name}/"), u64::MAX - 1))
        .map_err(|e| ExportError::Mismatch(e.to_string()))?;
    if back.as_ref() != Some(&files) {
        return Err(ExportError::Mismatch(
            "the zip reads back differently".into(),
        ));
    }
    let report = ExportReport {
        path: PathBuf::from(format!("{name}.zip")),
        files: files.len(),
        bytes: files.iter().map(|(_, b)| b.len() as u64).sum(),
        digest,
    };
    Ok((report, zip))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use mc_sim::save::MemoryStorage;

    use super::*;
    use crate::cached_storage::CachedStorage;
    use crate::import::{ImportError, import_files};
    use crate::zip_files::zip_of;

    #[test]
    fn finds_the_world_anywhere() {
        for (prefix, want) in [
            ("", "My zip"),
            ("World/", "World"),
            ("a/minecraft/saves/World/", "World"),
            ("a\\saves\\World\\", "World"),
        ] {
            let level = format!("{prefix}level.dat");
            let region = format!("{prefix}region/r.0.0.mcr").replace('/', "\\");
            let zip = zip_of(&[
                (&level, b"1"),
                (&region, b"2"),
                ("__MACOSX/World/._level.dat", b"x"),
            ]);
            let (name, files) = read_world_zip("My zip.zip", zip).unwrap();
            assert_eq!(name, want, "{prefix}");
            assert!(files.contains(&("level.dat".into(), b"1".to_vec())));
            assert!(files.contains(&("region/r.0.0.mcr".into(), b"2".to_vec())));
        }
    }

    #[test]
    fn refusals() {
        assert!(matches!(
            read_world_zip("a.zip", b"no".to_vec()),
            Err(ZipError::Unreadable(_))
        ));
        for no_world in ["World/level.dat_old", "World/mylevel.dat", "a.txt"] {
            assert_eq!(
                read_world_zip("a.zip", zip_of(&[(no_world, b"")])),
                Err(ZipError::NoWorld)
            );
        }
        assert_eq!(
            read_world_zip(
                "a.zip",
                zip_of(&[("s/B/level.dat", b""), ("s/A/level.dat", b"")])
            ),
            Err(ZipError::SeveralWorlds(vec!["A".into(), "B".into()]))
        );
    }

    /// Real worlds of the original game: imported, exported, imported again.
    #[test]
    fn round_trip_of_the_fixture_world() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/save/testworld/world");
        let mut files = crate::export::read_tree(&dir).unwrap();
        files.sort();
        let zip = zip_world("testWorld", &files).unwrap();
        let (name, read) = read_world_zip("x.zip", zip).unwrap();
        assert_eq!((name.as_str(), &read), ("testWorld", &files));

        let s = CachedStorage::default();
        assert_eq!(import_files(Box::new(s.clone()), &name, read), Ok(name));
        let (report, zip) = export_world_zip(&mut s.clone(), "testWorld").unwrap();
        assert_eq!(report.path, Path::new("testWorld.zip"));
        assert_eq!(report.files, files.len());
        assert!(!report.digest.chunks.is_empty());
        let (name, again) = read_world_zip("x.zip", zip).unwrap();
        assert_eq!(again, files);
        // The name is taken now.
        assert_eq!(
            import_files(Box::new(s.clone()), &name, again),
            Ok("testWorld-".to_string())
        );
        assert!(matches!(
            export_world_zip(&mut s.clone(), "nope"),
            Err(ExportError::NoWorld(_))
        ));
    }

    #[test]
    fn a_refused_world_leaves_nothing() {
        let s = CachedStorage::default();
        let files = vec![("level.dat".to_string(), b"junk".to_vec())];
        let e = import_files(Box::new(s.clone()), "Bad", files).unwrap_err();
        assert!(matches!(e, ImportError::Refused(_)), "{e}");
        assert!(!s.has_pending());
        assert!(
            read_world(&mut MemoryStorage::default(), "Bad")
                .unwrap()
                .is_empty()
        );
    }
}
