//! Asset access (D8, PLAN_v4 §3.5): the user's `minecraft.jar`, read as a
//! zip at start-up ([`JarAssets`]), and the `resources/` directory of sounds
//! and music ([`ResourcesDir`]). Nothing of Mojang's is embedded or
//! committed.
//!
//! Resource names are the vanilla ones, absolute in the jar
//! (`TexturePackBase.getResourceAsStream("/terrain.png")`,
//! TexturePackBase.java:28-29: the default pack reads the client jar's own
//! resources). Texture packs (`TexturePackCustom`, `TexturePackList`) are
//! deferred (D3); the default pack's thumbnail and name are only its
//! `/pack.png` and `"Default"` (TexturePackDefault.java:13-18).
//!
//! The jar's resources are indexed into memory once (≈1.5 MB without the
//! classes), so readers need no file handle and the resource is `Send +
//! Sync`.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::image::Image;
use bevy::prelude::Resource;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::lang::{EN_US_LANG, STATS_US_LANG, StringTranslate};

/// The terrain atlas (`RenderEngine.getTexture("/terrain.png")`,
/// Minecraft.java:967).
pub const TERRAIN_PNG: &str = "/terrain.png";
/// The font (Minecraft.java:241).
pub const FONT_DEFAULT_PNG: &str = "/font/default.png";
/// The default texture pack's thumbnail (TexturePackDefault.java:18).
pub const PACK_PNG: &str = "/pack.png";
/// The loading screen's background (LoadingScreenRenderer.java:80,
/// GuiScreen.java:151).
pub const GUI_BACKGROUND_PNG: &str = "/gui/background.png";
/// The missing-thumbnail texture (TexturePackDefault.java:40).
pub const GUI_UNKNOWN_PACK_PNG: &str = "/gui/unknown_pack.png";
/// The splash logo drawn by `loadScreen` (Minecraft.java:319).
pub const TITLE_MOJANG_PNG: &str = "/title/mojang.png";
/// The colour maps (Minecraft.java:242-244).
pub const MISC_WATERCOLOR_PNG: &str = "/misc/watercolor.png";
/// See [`MISC_WATERCOLOR_PNG`].
pub const MISC_GRASSCOLOR_PNG: &str = "/misc/grasscolor.png";
/// See [`MISC_WATERCOLOR_PNG`].
pub const MISC_FOLIAGECOLOR_PNG: &str = "/misc/foliagecolor.png";
/// The achievement GUID map (`AchievementMap`, AchievementMap.java).
pub const ACHIEVEMENT_MAP_TXT: &str = "/achievement/map.txt";

/// A problem with the game files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetError {
    /// The jar is unreadable: why.
    Jar(String),
    /// A resource of this name is not in the jar.
    Missing(String),
    /// A resource did not decode.
    Decode {
        /// The resource name.
        name: String,
        /// Why.
        reason: String,
    },
}

impl std::fmt::Display for AssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AssetError::Jar(reason) => write!(
                f,
                "The Beta 1.7.3 client jar cannot be read ({reason}). Add ?setup to the \
                 page's address to replace the game files."
            ),
            AssetError::Missing(name) => write!(f, "{name} is not in the client jar"),
            AssetError::Decode { name, reason } => write!(f, "cannot decode {name}: {reason}"),
        }
    }
}

impl std::error::Error for AssetError {}

/// [`TERRAIN_PNG`]'s zip entry name (no leading `/`).
fn terrain_entry() -> &'static str {
    TERRAIN_PNG.trim_start_matches('/')
}

/// The jar's resources (module docs).
#[derive(Resource, Clone, Debug)]
pub struct JarAssets {
    /// Every non-class, non-directory entry, by name without a leading `/`.
    entries: BTreeMap<String, Vec<u8>>,
}

impl JarAssets {
    /// Indexes the jar with these bytes.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, AssetError> {
        let err = |e: String| AssetError::Jar(e);
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| err(e.to_string()))?;
        let mut entries = BTreeMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| err(e.to_string()))?;
            if f.is_dir() || f.name().ends_with(".class") {
                continue;
            }
            let name = f.name().trim_start_matches('/').to_string();
            let mut buf = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut buf)
                .map_err(|e| err(format!("{name}: {e}")))?;
            entries.insert(name, buf);
        }
        if !entries.contains_key(terrain_entry()) {
            return Err(err("there is no terrain.png in it".into()));
        }
        Ok(JarAssets { entries })
    }

    /// `getResourceAsStream(name)`'s bytes (`name` with or without the
    /// leading `/`), `None` when absent (Java: null).
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries
            .get(name.trim_start_matches('/'))
            .map(|v| v.as_slice())
    }

    /// The bytes, or [`AssetError::Missing`].
    pub fn require(&self, name: &str) -> Result<&[u8], AssetError> {
        self.get(name)
            .ok_or_else(|| AssetError::Missing(name.to_string()))
    }

    /// The names of the indexed resources (with a leading `/`).
    pub fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.entries.keys().map(|k| format!("/{k}"))
    }

    /// A PNG as 8-bit RGBA (`ImageIO.read` then `getRGB`'s ARGB, in RGBA
    /// byte order), `(width, height, pixels)`.
    pub fn rgba(&self, name: &str) -> Result<(u32, u32, Vec<u8>), AssetError> {
        let bytes = self.require(name)?;
        let img =
            image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(|e| {
                AssetError::Decode {
                    name: name.to_string(),
                    reason: e.to_string(),
                }
            })?;
        let img = img.to_rgba8();
        let (w, h) = img.dimensions();
        Ok((w, h, img.into_raw()))
    }

    /// A PNG as a Bevy [`Image`] (`Rgba8UnormSrgb`; sampling and atlas
    /// layout are WP-3.2's).
    pub fn bevy_image(&self, name: &str) -> Result<Image, AssetError> {
        let (w, h, data) = self.rgba(name)?;
        Ok(Image::new(
            Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        ))
    }

    /// `StringTranslate`'s table from `/lang/en_US.lang` and
    /// `/lang/stats_US.lang` (a missing file loads nothing, as
    /// `Properties.load` of a null stream throws and is printed).
    // src: StringTranslate.java:10-18
    pub fn string_translate(&self) -> StringTranslate {
        StringTranslate::parse(
            self.get(EN_US_LANG).unwrap_or_default(),
            self.get(STATS_US_LANG).unwrap_or_default(),
        )
    }
}

/// The translation table (`StringTranslate.getInstance()`).
#[derive(Resource, Clone, Debug, Default)]
pub struct Lang(pub StringTranslate);

/// The `resources/` directory: vanilla's `ThreadDownloadResources` target
/// (`<mcDataDir>/resources`), whose `sound/`, `newsound/`, `streaming/`,
/// `music/`, `newmusic/` subdirectories `Minecraft.installResource`
/// (Minecraft.java:1380-1396) hands to the sound manager.
///
/// The user's own files are in memory, except music and records, which are
/// only named: they are too large to be held (docs/WEB_PORT_PLAN.md). Without
/// files of the user's, the directory is the one on Mojang's server
/// ([`Self::from_index`]). The default is empty.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourcesDir {
    /// Every file, by resource name.
    files: Arc<BTreeMap<String, Place>>,
}

/// Where a file of [`ResourcesDir`] is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// Here.
    Memory(Vec<u8>),
    /// Kept elsewhere, under its resource name.
    Named,
    /// On Mojang's server ([`ResourcesDir::remote_url`]), by its SHA-1.
    Remote(String),
}

/// Mojang's list of files: what [`ResourcesDir::from_index`] reads.
#[derive(serde::Deserialize)]
struct AssetIndex {
    objects: BTreeMap<String, AssetObject>,
}

#[derive(serde::Deserialize)]
struct AssetObject {
    hash: String,
}

impl ResourcesDir {
    /// The directory with `files` by resource name
    /// (`"newsound/random/click.ogg"`), and the names of files that are kept
    /// elsewhere. Those are listed but cannot be [read](Self::read).
    pub fn from_files(
        files: BTreeMap<String, Vec<u8>>,
        elsewhere: impl IntoIterator<Item = String>,
    ) -> Self {
        let files = files
            .into_iter()
            .map(|(name, bytes)| (name, Place::Memory(bytes)));
        let elsewhere = elsewhere.into_iter().map(|name| (name, Place::Named));
        ResourcesDir {
            files: Arc::new(elsewhere.chain(files).collect()),
        }
    }

    /// The directory on Mojang's server, by the asset index that lists it
    /// (`pre-1.6.json`). The browser can play these files but not read them, so
    /// the scrambled `.mus` files are left out: of the records of Beta 1.7.3,
    /// `13` and `cat`, the server has `.ogg` files too.
    pub fn from_index(json: &[u8]) -> Result<Self, String> {
        let index: AssetIndex = serde_json::from_slice(json).map_err(|e| e.to_string())?;
        let is_sha1 = |hash: &str| hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        let files = index
            .objects
            .into_iter()
            .filter(|(name, object)| {
                Self::install_resource_kind(name).is_some()
                    && !name.to_ascii_lowercase().ends_with(".mus")
                    && is_sha1(&object.hash)
            })
            .map(|(name, object)| (name, Place::Remote(object.hash)));
        Ok(ResourcesDir {
            files: Arc::new(files.collect()),
        })
    }

    /// The address of a file that is on Mojang's server.
    pub fn remote_url(&self, name: &str) -> Option<String> {
        match self.files.get(name)? {
            Place::Remote(hash) => Some(format!(
                "https://resources.download.minecraft.net/{}/{hash}",
                &hash[..2]
            )),
            _ => None,
        }
    }

    /// The names of all files as `installResource` receives them
    /// (`/`-separated, relative), each directory's entries sorted by name.
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = self.files.keys().cloned().collect();
        names.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        names
    }

    /// The bytes of a file of [`Self::list`], if they are here.
    pub fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        match self.files.get(name) {
            Some(Place::Memory(bytes)) => Ok(bytes.clone()),
            _ => Err(std::io::ErrorKind::NotFound.into()),
        }
    }

    /// `installResource`'s routing (Minecraft.java:1380-1396): the
    /// subdirectory before the first `/` decides the sound pool, and the
    /// rest is the sound's name. `None` for other directories.
    // src: Minecraft.java:1380-1396
    pub fn install_resource_kind(name: &str) -> Option<(SoundPoolKind, &str)> {
        let var3 = name.find('/')?;
        let var4 = &name[..var3];
        let var1 = &name[var3 + 1..];
        let kind = if var4.eq_ignore_ascii_case("sound") || var4.eq_ignore_ascii_case("newsound") {
            SoundPoolKind::Sound
        } else if var4.eq_ignore_ascii_case("streaming") {
            SoundPoolKind::Streaming
        } else if var4.eq_ignore_ascii_case("music") || var4.eq_ignore_ascii_case("newmusic") {
            SoundPoolKind::Music
        } else {
            return None;
        };
        Some((kind, var1))
    }
}

/// The three `SoundManager` pools a resource can go to
/// (`addSound`/`addStreaming`/`addMusic`; WP-3.8 owns them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundPoolKind {
    /// `soundPoolSounds`.
    Sound,
    /// `soundPoolStreaming`.
    Streaming,
    /// `soundPoolMusic`.
    Music,
}

/// The developer's own game files, in the usual places of a Prism Launcher
/// `b1.7.3` instance (D8: never committed). Tests that want them skip without.
#[cfg(test)]
#[allow(clippy::disallowed_methods)]
pub(crate) mod local {
    use std::path::{Path, PathBuf};

    use super::*;

    fn prism() -> Option<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let roots = [
            std::env::var_os("XDG_DATA_HOME").map(|d| PathBuf::from(d).join("PrismLauncher")),
            Some(home.join(".local/share/PrismLauncher")),
            Some(home.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher")),
            Some(home.join("Library/Application Support/PrismLauncher")),
        ];
        let mut roots = roots.into_iter().flatten();
        roots.find(|r| r.join("instances/b1.7.3").is_dir())
    }

    /// The client jar.
    pub(crate) fn jar() -> Option<JarAssets> {
        let path = "libraries/com/mojang/minecraft/b1.7.3/minecraft-b1.7.3-client.jar";
        let bytes = std::fs::read(prism()?.join(path)).ok()?;
        Some(JarAssets::from_bytes(bytes).unwrap())
    }

    /// `resources/`, all of it in memory.
    pub(crate) fn resources() -> Option<ResourcesDir> {
        let instance = prism()?.join("instances/b1.7.3");
        let dirs = ["minecraft/resources", ".minecraft/resources"];
        let root = dirs
            .map(|d| instance.join(d))
            .into_iter()
            .find(|d| d.is_dir())?;
        let files = crate::export::tests::read_tree(Path::new(&root));
        Some(ResourcesDir::from_files(files.into_iter().collect(), []))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_jar_is_refused() {
        let e = JarAssets::from_bytes(b"no".to_vec()).unwrap_err();
        assert!(e.to_string().contains("?setup"), "{e}");
        let e = JarAssets::from_bytes(crate::zip_files::zip_of(&[("a.txt", b"")])).unwrap_err();
        assert!(e.to_string().contains("terrain.png"), "{e}");
    }

    #[test]
    fn install_resource_routing() {
        assert_eq!(
            ResourcesDir::install_resource_kind("newsound/random/click.ogg"),
            Some((SoundPoolKind::Sound, "random/click.ogg"))
        );
        assert_eq!(
            ResourcesDir::install_resource_kind("Music/calm1.ogg"),
            Some((SoundPoolKind::Music, "calm1.ogg"))
        );
        assert_eq!(
            ResourcesDir::install_resource_kind("streaming/13.ogg"),
            Some((SoundPoolKind::Streaming, "13.ogg"))
        );
        assert_eq!(ResourcesDir::install_resource_kind("sound3/x.ogg"), None);
        assert_eq!(ResourcesDir::install_resource_kind("nodir"), None);
    }

    /// Each directory's entries come in name order (`a.b` after `a/`, although
    /// `.` sorts before `/`).
    #[test]
    fn resources_in_order() {
        let names = ["sound/a/x.ogg", "sound/a.ogg", "sound/b1.ogg"];
        let files = names.map(|n| (n.to_string(), n.as_bytes().to_vec()));
        let r = ResourcesDir::from_files(files.into(), ["music/m.ogg".to_string()]);
        assert_eq!(r.list()[0], "music/m.ogg");
        assert_eq!(r.list()[1..], names);
        assert_eq!(r.read(names[0]).unwrap(), names[0].as_bytes());
        assert!(r.read("music/m.ogg").is_err());
        assert!(r.read("sound/none.ogg").is_err());
        assert!(ResourcesDir::default().list().is_empty());
    }

    #[test]
    fn resources_on_mojangs_server() {
        let hash = "50a59a4f56e4046701b758ddbb1c1587efa4cadf";
        let object =
            |name: &str, hash: &str| format!(r#""{name}": {{"hash": "{hash}", "size": 1}}"#);
        let objects = [
            object("music/calm1.ogg", hash),
            object("newsound/random/click.ogg", hash),
            object("streaming/13.ogg", hash),
            // Not playable, not the game's, and not hashes.
            object("streaming/13.mus", hash),
            object("sound3/random/click.ogg", hash),
            object("pack.mcmeta", hash),
            object("sound/short.ogg", "50a5"),
            object("sound/path.ogg", &format!("../{}", &hash[3..])),
        ];
        let json = format!(
            r#"{{"map_to_resources": true, "objects": {{{}}}}}"#,
            objects.join(",")
        );
        let r = ResourcesDir::from_index(json.as_bytes()).unwrap();
        let names = [
            "music/calm1.ogg",
            "newsound/random/click.ogg",
            "streaming/13.ogg",
        ];
        assert_eq!(r.list(), names);
        let url = format!("https://resources.download.minecraft.net/50/{hash}");
        assert_eq!(r.remote_url(names[0]), Some(url));
        assert_eq!(r.remote_url("streaming/13.mus"), None);
        assert!(r.read(names[0]).is_err());

        let own = ResourcesDir::from_files([(names[1].to_string(), vec![1])].into(), []);
        assert_eq!(own.remote_url(names[1]), None);
        assert!(ResourcesDir::from_index(b"<html>").is_err());
    }

    /// Against the real jar when it is present (D8: it is never committed).
    #[test]
    fn the_default_jar_when_present() {
        let Some(jar) = local::jar() else {
            return;
        };
        let (w, h, px) = jar.rgba(TERRAIN_PNG).unwrap();
        assert_eq!((w, h), (256, 256));
        assert_eq!(px.len(), 256 * 256 * 4);
        let t = jar.string_translate();
        assert_eq!(t.translate_key("gui.done"), "Done");
        assert_eq!(t.translate_key("key.forward"), "Forward");
        assert_eq!(t.translate_key("stat.generalButton"), "General");
        assert!(jar.get(ACHIEVEMENT_MAP_TXT).is_some());
        assert!(jar.get("/net/minecraft/client/Minecraft.class").is_none());
    }
}
