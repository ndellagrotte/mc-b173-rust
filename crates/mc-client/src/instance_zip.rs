//! The player's zipped Prism Launcher instance folder, the browser client's
//! source of sounds and music (docs/WEB_PORT_PLAN.md W3): finds the instance
//! in the zip and takes the files of `resources/` that the sound manager
//! uses, and the worlds of `saves/` when asked. Nothing here is the browser's own, so it is tested on the host; the
//! page and the storing are `mc-app`'s.

use std::collections::BTreeMap;

use crate::assets::ResourcesDir;
use crate::sound::mus::decode_resource;
use crate::world_zip;
use crate::zip_files::{Files, ZipError, ZipFiles};

/// The most the kept files may unpack to. The real ones take 45 MB.
pub const MAX_UNPACKED: u64 = 256 << 20;
/// The most files kept. There are 326 real ones.
pub const MAX_FILES: usize = 5000;

/// What an instance zip holds for the game.
#[derive(Debug, Default)]
pub struct InstanceFiles {
    /// The files [`ResourcesDir::install_resource_kind`] accepts, by resource
    /// name (`"newsound/random/click.ogg"`). `.mus` records keep their names
    /// but are already decoded ([`decode_resource`]).
    pub sounds: BTreeMap<String, Vec<u8>>,
    /// The folders of `saves/` that hold a `level.dat`, sorted.
    pub worlds: Vec<String>,
    /// The zip and the path of its `saves/`, for
    /// [`InstanceFiles::read_world`].
    saves: Option<(ZipFiles, String)>,
}

impl InstanceFiles {
    /// The files of one of `worlds`, by path in its folder.
    pub fn read_world(&mut self, name: &str) -> Result<Files, ZipError> {
        let (zip, saves) = self.saves.as_mut().ok_or(ZipError::NoWorld)?;
        zip.read_folder(&format!("{saves}{name}/"), world_zip::MAX_UNPACKED)?
            .ok_or(ZipError::WorldTooLarge)
    }
}

/// Reads an instance zip (module docs). With several instances in it, the
/// outermost one that has sounds counts.
pub fn read_instance_zip(bytes: Vec<u8>) -> Result<InstanceFiles, ZipError> {
    read_limited(bytes, MAX_UNPACKED, MAX_FILES)
}

fn read_limited(
    bytes: Vec<u8>,
    max_unpacked: u64,
    max_files: usize,
) -> Result<InstanceFiles, ZipError> {
    let mut zip = ZipFiles::open(bytes)?;
    let roots = zip.folders_with("instance.cfg");
    if roots.is_empty() {
        return Err(ZipError::NotAnInstance);
    }

    // The game folder, as `paths::prism_resources` picks it.
    let (game, kept) = roots
        .iter()
        .flat_map(|root| [format!("{root}minecraft/"), format!("{root}.minecraft/")])
        .map(|game| {
            let resources = format!("{game}resources/");
            let kept: Vec<(usize, String)> = zip
                .files
                .iter()
                .filter_map(|(i, p)| Some((*i, p.strip_prefix(&resources)?)))
                .filter(|(_, name)| ResourcesDir::install_resource_kind(name).is_some())
                .map(|(i, name)| (i, name.to_string()))
                .collect();
            (game, kept)
        })
        .find(|(_, kept)| !kept.is_empty())
        .ok_or(ZipError::NeverLaunched)?;
    if kept.len() > max_files {
        return Err(ZipError::TooLarge);
    }

    let saves = format!("{game}saves/");
    let mut worlds: Vec<String> = zip
        .files
        .iter()
        .filter_map(|(_, p)| p.strip_prefix(&saves)?.strip_suffix("/level.dat"))
        .filter(|world| !world.contains('/'))
        .map(str::to_string)
        .collect();
    worlds.sort();
    worlds.dedup();

    let mut left = max_unpacked;
    let mut sounds = BTreeMap::new();
    for (i, name) in kept {
        let data = zip.read(i, &mut left)?.ok_or(ZipError::TooLarge)?;
        let data = decode_resource(&name, data);
        sounds.insert(name, data);
    }
    Ok(InstanceFiles {
        sounds,
        worlds,
        saves: Some((zip, saves)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip_files::zip_of;

    fn refusal(zip: Vec<u8>) -> ZipError {
        read_instance_zip(zip).unwrap_err()
    }

    fn names(f: &InstanceFiles) -> Vec<&str> {
        f.sounds.keys().map(String::as_str).collect()
    }

    #[test]
    fn takes_the_sound_folders_and_names_the_worlds() {
        let mut f = read_instance_zip(zip_of(&[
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
        assert_eq!(
            f.read_world("World1").unwrap(),
            [
                ("level.dat".to_string(), b"x".to_vec()),
                ("region/r.0.0.mcr".to_string(), b"x".to_vec())
            ]
        );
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
        use ZipError as E;
        let sound = ("minecraft/resources/sound/a.ogg", &b"12345"[..]);
        let cfg = ("instance.cfg", &b""[..]);
        assert!(matches!(refusal(b"not a zip".to_vec()), E::Unreadable(_)));
        assert_eq!(refusal(zip_of(&[sound])), E::NotAnInstance);
        assert_eq!(
            refusal(zip_of(&[("myinstance.cfg", b""), sound])),
            E::NotAnInstance
        );
        assert_eq!(
            refusal(zip_of(&[cfg, ("mmc-pack.json", b"")])),
            E::NeverLaunched
        );
        for bad in ["a/../../x", "..\\x", ".."] {
            assert_eq!(
                refusal(zip_of(&[cfg, sound, (bad, b"")])),
                E::ParentPath(bad.to_string())
            );
        }
        assert!(read_instance_zip(zip_of(&[cfg, sound, ("a..b/x..", b"")])).is_ok());
        let two = zip_of(&[cfg, sound, ("minecraft/resources/sound/b.ogg", b"67890")]);
        assert!(read_limited(two.clone(), 10, 2).is_ok());
        assert_eq!(read_limited(two.clone(), 9, 2).unwrap_err(), E::TooLarge);
        assert_eq!(read_limited(two, 10, 1).unwrap_err(), E::TooLarge);
    }

    /// The instance export the page links to is not enough by itself: it has
    /// to be launched.
    #[test]
    fn the_projects_instance_export_was_never_launched() {
        let zip = include_bytes!("../../../b1.7.3-mmc-instance/b1.7.3.zip");
        assert_eq!(refusal(zip.to_vec()), ZipError::NeverLaunched);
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
