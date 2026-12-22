//! The player's zipped Prism Launcher instance folder, the browser client's
//! source of sounds and music (docs/WEB_PORT_PLAN.md W3): finds the instance
//! in the zip and takes the files of `resources/` that the sound manager
//! uses. Nothing here is the browser's own, so it is tested on the host; the
//! page and the storing are `mc-app`'s.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use zip::ZipArchive;

use crate::assets::ResourcesDir;
use crate::sound::mus::decode_resource;

/// The most the kept files may unpack to. The real ones take 45 MB.
pub const MAX_UNPACKED: u64 = 256 << 20;
/// The most files kept. There are 326 real ones.
pub const MAX_FILES: usize = 5000;

/// What an instance zip holds for the game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstanceFiles {
    /// The files [`ResourcesDir::install_resource_kind`] accepts, by resource
    /// name (`"newsound/random/click.ogg"`). `.mus` records keep their names
    /// but are already decoded ([`decode_resource`]).
    pub sounds: BTreeMap<String, Vec<u8>>,
    /// The folders of `saves/` that hold a `level.dat`, sorted.
    pub worlds: Vec<String>,
}

/// Why a zip is refused. The texts are for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceZipError {
    /// Not a zip, damaged, encrypted, or packed with an unknown method.
    Unreadable(String),
    /// An entry's path contains `..`.
    ParentPath(String),
    /// No `instance.cfg` at any depth.
    NotAnInstance,
    /// An instance without sounds: it was never launched.
    NeverLaunched,
    /// Over [`MAX_UNPACKED`] or [`MAX_FILES`].
    TooLarge,
}

impl std::fmt::Display for InstanceZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InstanceZipError::Unreadable(reason) => {
                write!(f, "This file cannot be read as a zip: {reason}.")
            }
            InstanceZipError::ParentPath(path) => write!(
                f,
                "This zip was refused because of an unsafe path in it: {path}"
            ),
            InstanceZipError::NotAnInstance => write!(
                f,
                "This zip is not a Prism Launcher instance: there is no instance.cfg in it. \
                 Zip the whole b1.7.3 folder, not only the minecraft folder inside it."
            ),
            InstanceZipError::NeverLaunched => write!(
                f,
                "This instance has no sounds yet: there is nothing in its minecraft/resources \
                 folder. Prism Launcher downloads them when the instance first starts. Launch \
                 it once, then zip the folder again."
            ),
            InstanceZipError::TooLarge => write!(
                f,
                "This zip was refused because the sounds in it are far larger than the game's."
            ),
        }
    }
}

impl std::error::Error for InstanceZipError {}

/// Reads an instance zip (module docs). With several instances in it, the
/// outermost one that has sounds counts.
pub fn read_instance_zip(bytes: Vec<u8>) -> Result<InstanceFiles, InstanceZipError> {
    read_limited(bytes, MAX_UNPACKED, MAX_FILES)
}

fn read_limited(
    bytes: Vec<u8>,
    max_unpacked: u64,
    max_files: usize,
) -> Result<InstanceFiles, InstanceZipError> {
    let unreadable = |e: &dyn std::fmt::Display| InstanceZipError::Unreadable(e.to_string());
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|e| unreadable(&e))?;

    // Every file's index and path. Some Windows tools write `\`.
    let mut files: Vec<(usize, String)> = Vec::new();
    for i in 0..zip.len() {
        let name = zip.name_for_index(i).unwrap_or_default();
        let parts: Vec<&str> = name
            .split(['/', '\\'])
            .filter(|c| !c.is_empty() && *c != ".")
            .collect();
        if parts.contains(&"..") {
            return Err(InstanceZipError::ParentPath(name.to_string()));
        }
        if !name.ends_with(['/', '\\']) {
            files.push((i, parts.join("/")));
        }
    }

    // The folders with an instance.cfg ("" or "…/"), outermost first.
    let mut roots: Vec<&str> = files
        .iter()
        .filter_map(|(_, p)| p.strip_suffix("instance.cfg"))
        .filter(|root| root.is_empty() || root.ends_with('/'))
        .collect();
    if roots.is_empty() {
        return Err(InstanceZipError::NotAnInstance);
    }
    roots.sort_by_key(|root| (root.matches('/').count(), *root));

    // The game folder, as `paths::prism_resources` picks it.
    let (game, kept) = roots
        .iter()
        .flat_map(|root| [format!("{root}minecraft/"), format!("{root}.minecraft/")])
        .map(|game| {
            let resources = format!("{game}resources/");
            let kept: Vec<(usize, String)> = files
                .iter()
                .filter_map(|(i, p)| Some((*i, p.strip_prefix(&resources)?)))
                .filter(|(_, name)| ResourcesDir::install_resource_kind(name).is_some())
                .map(|(i, name)| (i, name.to_string()))
                .collect();
            (game, kept)
        })
        .find(|(_, kept)| !kept.is_empty())
        .ok_or(InstanceZipError::NeverLaunched)?;
    if kept.len() > max_files {
        return Err(InstanceZipError::TooLarge);
    }

    let saves = format!("{game}saves/");
    let mut worlds: Vec<String> = files
        .iter()
        .filter_map(|(_, p)| p.strip_prefix(&saves)?.strip_suffix("/level.dat"))
        .filter(|world| !world.contains('/'))
        .map(str::to_string)
        .collect();
    worlds.sort();
    worlds.dedup();

    // The sizes in the zip's directory may lie: count what comes out.
    let mut left = max_unpacked;
    let mut sounds = BTreeMap::new();
    for (i, name) in kept {
        let file = zip.by_index(i).map_err(|e| unreadable(&e))?;
        let mut data = Vec::new();
        file.take(left + 1)
            .read_to_end(&mut data)
            .map_err(|e| unreadable(&e))?;
        left = left
            .checked_sub(data.len() as u64)
            .ok_or(InstanceZipError::TooLarge)?;
        let data = decode_resource(&name, data);
        sounds.insert(name, data);
    }
    Ok(InstanceFiles { sounds, worlds })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            w.start_file(*name, SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn names(f: &InstanceFiles) -> Vec<&str> {
        f.sounds.keys().map(String::as_str).collect()
    }

    #[test]
    fn takes_the_sound_folders_and_names_the_worlds() {
        let f = read_instance_zip(zip_of(&[
            ("b1.7.3/instance.cfg", b""),
            ("b1.7.3/minecraft/options.txt", b"x"),
            ("b1.7.3/minecraft/resources/READ_ME", b"x"),
            ("b1.7.3/minecraft/resources/icons/a.png", b"x"),
            ("b1.7.3/minecraft/resources/sound3/a.ogg", b"x"),
            ("b1.7.3/minecraft/resources/sound/step/a.ogg", b"1"),
            ("b1.7.3/minecraft/resources/newsound/a.ogg", b"2"),
            ("b1.7.3/minecraft/resources/music/a.ogg", b"3"),
            ("b1.7.3/minecraft/resources/newmusic/a.ogg", b"4"),
            ("b1.7.3/minecraft/resources/streaming/a.ogg", b"5"),
            ("b1.7.3/minecraft/saves/World2/level.dat", b"x"),
            ("b1.7.3/minecraft/saves/World1/level.dat", b"x"),
            ("b1.7.3/minecraft/saves/World1/region/r.0.0.mcr", b"x"),
            ("b1.7.3/minecraft/saves/notaworld/a.txt", b"x"),
            ("__MACOSX/b1.7.3/minecraft/resources/sound/._a.ogg", b"x"),
        ]))
        .unwrap();
        assert_eq!(
            names(&f),
            [
                "music/a.ogg",
                "newmusic/a.ogg",
                "newsound/a.ogg",
                "sound/step/a.ogg",
                "streaming/a.ogg"
            ]
        );
        assert_eq!(f.sounds["sound/step/a.ogg"], b"1");
        assert_eq!(f.worlds, ["World1", "World2"]);
    }

    /// At the zip's top, far down, with the old folder name, with `\`.
    #[test]
    fn finds_the_instance_anywhere() {
        for (cfg, sound) in [
            ("instance.cfg", "minecraft/resources/sound/a.ogg"),
            ("instance.cfg", ".minecraft/resources/sound/a.ogg"),
            (
                "a/b/c/instance.cfg",
                "a/b/c/.minecraft/resources/sound/a.ogg",
            ),
            (
                "b1.7.3\\instance.cfg",
                "b1.7.3\\minecraft\\resources\\sound\\a.ogg",
            ),
        ] {
            let f = read_instance_zip(zip_of(&[(cfg, b""), (sound, b"1")])).unwrap();
            assert_eq!(names(&f), ["sound/a.ogg"], "{cfg}");
        }
        // The whole instances folder: one without sounds is passed over.
        let f = read_instance_zip(zip_of(&[
            ("instances/a/instance.cfg", b""),
            ("instances/b/instance.cfg", b""),
            ("instances/b/minecraft/resources/sound/b.ogg", b"1"),
        ]))
        .unwrap();
        assert_eq!(names(&f), ["sound/b.ogg"]);
    }

    #[test]
    fn refusals() {
        use InstanceZipError as E;
        let sound = ("minecraft/resources/sound/a.ogg", &b"12345"[..]);
        let cfg = ("instance.cfg", &b""[..]);
        assert!(matches!(
            read_instance_zip(b"not a zip".to_vec()),
            Err(E::Unreadable(_))
        ));
        assert_eq!(read_instance_zip(zip_of(&[sound])), Err(E::NotAnInstance));
        assert_eq!(
            read_instance_zip(zip_of(&[("myinstance.cfg", b""), sound])),
            Err(E::NotAnInstance)
        );
        assert_eq!(
            read_instance_zip(zip_of(&[cfg, ("mmc-pack.json", b"")])),
            Err(E::NeverLaunched)
        );
        for bad in ["a/../../x", "..\\x", ".."] {
            assert_eq!(
                read_instance_zip(zip_of(&[cfg, sound, (bad, b"")])),
                Err(E::ParentPath(bad.to_string()))
            );
        }
        assert!(read_instance_zip(zip_of(&[cfg, sound, ("a..b/x..", b"")])).is_ok());
        let two = zip_of(&[cfg, sound, ("minecraft/resources/sound/b.ogg", b"67890")]);
        assert!(read_limited(two.clone(), 10, 2).is_ok());
        assert_eq!(read_limited(two.clone(), 9, 2), Err(E::TooLarge));
        assert_eq!(read_limited(two, 10, 1), Err(E::TooLarge));
    }

    /// The instance export the page links to is not enough by itself: it has
    /// to be launched.
    #[test]
    fn the_projects_instance_export_was_never_launched() {
        let zip = include_bytes!("../../../b1.7.3-mmc-instance/b1.7.3.zip");
        assert_eq!(
            read_instance_zip(zip.to_vec()),
            Err(InstanceZipError::NeverLaunched)
        );
    }

    /// The user's instance when present (D8): what comes out of its zip is
    /// what the native client reads, records decoded.
    #[test]
    fn the_real_instance_when_present() {
        let Ok(dir) = ResourcesDir::open(&crate::paths::default_resources()) else {
            return;
        };
        let want: BTreeMap<String, Vec<u8>> = dir
            .list()
            .into_iter()
            .filter(|n| ResourcesDir::install_resource_kind(n).is_some())
            .map(|n| {
                let data = decode_resource(&n, dir.read(&n).unwrap());
                (n, data)
            })
            .collect();
        let mut entries = vec![("b1.7.3/instance.cfg".to_string(), Vec::new())];
        for n in dir.list() {
            entries.push((
                format!("b1.7.3/minecraft/resources/{n}"),
                dir.read(&n).unwrap(),
            ));
        }
        let entries: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(n, d)| (n.as_str(), d.as_slice()))
            .collect();
        let f = read_instance_zip(zip_of(&entries)).unwrap();
        assert!(f.sounds == want, "the zip's sounds differ");
        assert_eq!(&f.sounds["streaming/13.mus"][..4], b"OggS");
    }
}
