//! Zips the player hands to the browser client ([`crate::instance_zip`],
//! [`crate::world_zip`]): their files by path, and why one is refused.

use std::io::{Cursor, Read};

use zip::ZipArchive;

/// Files by `/`-separated path.
pub type Files = Vec<(String, Vec<u8>)>;

/// Why a zip is refused. The texts are for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZipError {
    /// Not a zip, damaged, encrypted, or packed with an unknown method.
    Unreadable(String),
    /// An entry's path contains `..`.
    ParentPath(String),
    /// No `instance.cfg` at any depth.
    NotAnInstance,
    /// An instance without sounds: it was never launched.
    NeverLaunched,
    /// The sounds unpack to far more than the game's.
    TooLarge,
    /// No `level.dat` at any depth.
    NoWorld,
    /// Several worlds side by side.
    SeveralWorlds(Vec<String>),
    /// The world unpacks to more than [`crate::world_zip::MAX_UNPACKED`].
    WorldTooLarge,
}

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZipError::Unreadable(reason) => {
                write!(f, "This file cannot be read as a zip: {reason}.")
            }
            ZipError::ParentPath(path) => write!(
                f,
                "This zip was refused because of an unsafe path in it: {path}"
            ),
            ZipError::NotAnInstance => write!(
                f,
                "This zip is not a Prism Launcher instance: there is no instance.cfg in it. \
                 Zip the whole b1.7.3 folder, not only the minecraft folder inside it."
            ),
            ZipError::NeverLaunched => write!(
                f,
                "This instance has no sounds yet: there is nothing in its minecraft/resources \
                 folder. Prism Launcher downloads them when the instance first starts. Launch \
                 it once, then zip the folder again."
            ),
            ZipError::TooLarge => write!(
                f,
                "This zip was refused because the sounds in it are far larger than the game's."
            ),
            ZipError::NoWorld => write!(f, "There is no world in this zip: no level.dat."),
            ZipError::SeveralWorlds(names) => write!(
                f,
                "There are several worlds in this zip: {}. Zip one world folder at a time.",
                names.join(", ")
            ),
            ZipError::WorldTooLarge => write!(
                f,
                "This world is too large to import: more than {} MB unpacked.",
                crate::world_zip::MAX_UNPACKED >> 20
            ),
        }
    }
}

impl std::error::Error for ZipError {}

/// An opened zip.
#[derive(Debug)]
pub struct ZipFiles {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    /// Every file's index and path.
    pub files: Vec<(usize, String)>,
}

impl ZipFiles {
    /// Opens a zip and refuses unsafe paths.
    pub fn open(bytes: Vec<u8>) -> Result<Self, ZipError> {
        let zip =
            ZipArchive::new(Cursor::new(bytes)).map_err(|e| ZipError::Unreadable(e.to_string()))?;
        let mut files = Vec::new();
        for i in 0..zip.len() {
            let name = zip.name_for_index(i).unwrap_or_default();
            // Some Windows tools write `\`.
            let parts: Vec<&str> = name
                .split(['/', '\\'])
                .filter(|c| !c.is_empty() && *c != ".")
                .collect();
            if parts.contains(&"..") {
                return Err(ZipError::ParentPath(name.to_string()));
            }
            if !name.ends_with(['/', '\\']) {
                files.push((i, parts.join("/")));
            }
        }
        Ok(ZipFiles { zip, files })
    }

    /// The folders ("" or "…/") with a file `name` in them, outermost first.
    pub fn folders_with(&self, name: &str) -> Vec<&str> {
        let mut roots: Vec<&str> = self
            .files
            .iter()
            .filter_map(|(_, p)| p.strip_suffix(name))
            .filter(|root| root.is_empty() || root.ends_with('/'))
            .collect();
        roots.sort_by_key(|root| (root.matches('/').count(), *root));
        roots.dedup();
        roots
    }

    /// The bytes of the file at index `i`; `Ok(None)` when they are more
    /// than `left`, from which they are taken off. (The sizes in the zip's
    /// directory may lie: this counts what comes out.)
    pub fn read(&mut self, i: usize, left: &mut u64) -> Result<Option<Vec<u8>>, ZipError> {
        let unreadable = |e: &dyn std::fmt::Display| ZipError::Unreadable(e.to_string());
        let file = self.zip.by_index(i).map_err(|e| unreadable(&e))?;
        let mut data = Vec::new();
        file.take(*left + 1)
            .read_to_end(&mut data)
            .map_err(|e| unreadable(&e))?;
        match left.checked_sub(data.len() as u64) {
            Some(rest) => {
                *left = rest;
                Ok(Some(data))
            }
            None => Ok(None),
        }
    }

    /// The files in the folder `root` ("" or "…/"), by path in it; `Ok(None)`
    /// when they unpack to more than `max`.
    pub fn read_folder(&mut self, root: &str, max: u64) -> Result<Option<Files>, ZipError> {
        let wanted: Vec<(usize, String)> = self
            .files
            .iter()
            .filter_map(|(i, p)| Some((*i, p.strip_prefix(root)?.to_string())))
            .collect();
        let mut left = max;
        let mut out = Files::new();
        for (i, path) in wanted {
            let Some(data) = self.read(i, &mut left)? else {
                return Ok(None);
            };
            out.push((path, data));
        }
        Ok(Some(out))
    }
}

/// A zip of `entries` in memory, for tests.
#[cfg(test)]
pub(crate) fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        w.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}
