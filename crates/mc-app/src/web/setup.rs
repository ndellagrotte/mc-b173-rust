//! First-run setup (docs/WEB_PORT_PLAN.md, Phase 2): the page that takes the
//! player's zipped Prism instance, and the game files it leaves in the
//! browser's private file system:
//!
//! - `game/client.jar`: the client jar, from Mojang or the player;
//! - `game/resources/<name>` ([`RESOURCES`]): the sounds and music
//!   ([`mc_client::instance_zip::InstanceFiles::sounds`]; the `.mus` files
//!   are decoded already), if the player gave any;
//! - `game/sounds.json`: else, Mojang's list of them
//!   ([`ResourcesDir::from_index`]). The browser downloads the sounds from
//!   Mojang's server and keeps them in a cache, as the page cannot read them
//!   ([`mc_client::sound::download_effects`]);
//! - `game/version`: [`VERSION`]. Written last and removed first, so files
//!   of an interrupted setup do not count.

use std::collections::BTreeMap;

use mc_client::assets::{ResourcesDir, SoundPoolKind};
use mc_client::instance_zip::{InstanceFiles, read_instance_zip};
use mc_client::platform::web_storage::{flush_storage, start_storage};
use mc_client::platform::{MAX_ZIP, RESOURCES, delete_world, import_world_files, js_message, opfs};
use mc_client::sound::{clear_kept_sounds, download_effects, open_kept_sounds};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

/// The Beta 1.7.3 client jar at Mojang (WEB_PORT_PLAN W4). The path holds
/// its SHA-1.
const JAR_URL: &str =
    "https://launcher.mojang.com/v1/objects/43db9b498cb67058d2e12d394e6507722e71bb45/client.jar";
/// The jar's SHA-1.
const JAR_SHA1: &str = "43db9b498cb67058d2e12d394e6507722e71bb45";

/// The list of the sounds at Mojang, the asset index of the versions before
/// 1.6. The path holds its SHA-1.
const INDEX_URL: &str = "https://launchermeta.mojang.com/v1/packages/3d8e55480977e32acd9844e545177e69a52f594b/pre-1.6.json";
/// The list's SHA-1.
const INDEX_SHA1: &str = "3d8e55480977e32acd9844e545177e69a52f594b";
/// How long to wait for the list: the game starts without sound rather than late.
const INDEX_TIMEOUT_MS: u32 = 5000;

/// The game files' directory.
const DIR: &str = "game";
/// The marker of a finished setup.
const MARKER: &str = "game/version";
/// The marker's content: the layout described above.
const VERSION: &[u8] = b"1";
const JAR: &str = "game/client.jar";
const INDEX: &str = "game/sounds.json";

#[wasm_bindgen(module = "/src/web/setup.js")]
extern "C" {
    async fn ask(stage: &str, text: &str) -> JsValue;
    async fn busy(text: &str);
    async fn persist_answered();
    #[wasm_bindgen(catch)]
    async fn fetch_within(url: &str, ms: u32) -> Result<JsValue, JsValue>;
    /// Loads the page again, without `?setup`.
    pub fn reload();
}

/// The jar of a finished setup, or `None`: there was none, or its files are
/// damaged.
pub async fn installed_jar() -> Result<Option<Vec<u8>>, String> {
    let files = async {
        if opfs::read(MARKER).await?.as_deref() != Some(VERSION) {
            return Ok(None);
        }
        opfs::read(JAR).await
    };
    let jar = files.await.map_err(|e: String| {
        format!(
            "This browser does not let the page store files, which the game needs. \
             If this is a private window, use a normal one.\n\n({e})"
        )
    })?;
    match jar {
        Some(jar) if sha1(&jar).await? == JAR_SHA1 => Ok(Some(jar)),
        _ => Ok(None),
    }
}

/// The player's own sounds: the effects in memory, music and records by name
/// only (they are played from their files). Without any, Mojang's; without
/// Mojang's list, none.
pub async fn installed_sounds() -> Result<ResourcesDir, String> {
    let (effects, tracks): (Vec<String>, Vec<String>) = opfs::list_files(RESOURCES)
        .await?
        .into_iter()
        .partition(|name| {
            matches!(
                ResourcesDir::install_resource_kind(name),
                Some((SoundPoolKind::Sound, _))
            )
        });
    if effects.is_empty() && tracks.is_empty() {
        return Ok(match mojang_sounds().await {
            Ok(sounds) => {
                open_kept_sounds(&sounds).await;
                sounds
            }
            Err(e) => {
                // Bevy's log has not started yet.
                let text = format!("no sound: Mojang's list of the sounds is not to be had: {e}");
                web_sys::console::warn_1(&text.into());
                ResourcesDir::default()
            }
        });
    }
    let root = format!("{RESOURCES}/");
    let effects = effects.iter().map(|name| root.clone() + name).collect();
    let files = opfs::read_all(effects)
        .await?
        .into_iter()
        .map(|(path, bytes)| (path[root.len()..].to_string(), bytes))
        .collect();
    Ok(ResourcesDir::from_files(files, tracks))
}

/// The sounds on Mojang's server.
async fn mojang_sounds() -> Result<ResourcesDir, String> {
    ResourcesDir::from_index(&mojang_index().await?)
}

/// Mojang's list of the sounds: the stored one, or else a new one, which is
/// then stored.
async fn mojang_index() -> Result<Vec<u8>, String> {
    if let Some(index) = opfs::read(INDEX).await?
        && sha1(&index).await? == INDEX_SHA1
    {
        return Ok(index);
    }
    let index = fetch_within(INDEX_URL, INDEX_TIMEOUT_MS).await;
    let index = js_sys::Uint8Array::new(&index.map_err(js_message)?).to_vec();
    let sha1 = sha1(&index).await?;
    if sha1 != INDEX_SHA1 {
        return Err(format!("it is another file (SHA-1 {sha1})"));
    }
    opfs::write(INDEX, &index).await?;
    Ok(index)
}

/// Shows the setup page until the game files are stored. `jar` is the
/// installed one when they are being replaced.
pub async fn run(mut jar: Option<Vec<u8>>) {
    let stage = if jar.is_some() { "replace" } else { "files" };
    let mut problem = String::new();
    loop {
        // A file, or the button for the sounds on Mojang's server.
        let mut files = match ask(stage, &problem).await.dyn_into::<web_sys::File>() {
            Ok(zip) => match read_zip(&zip).await {
                Ok(files) => files,
                Err(e) => {
                    problem = e;
                    continue;
                }
            },
            Err(_) => InstanceFiles::default(),
        };
        // Before anything is stored: Firefox gives more room once it is allowed.
        busy("If the browser asks to keep this page's data, allow it.").await;
        persist_answered().await;
        let jar = match &mut jar {
            Some(jar) => jar,
            none => none.insert(get_jar().await),
        };
        if let Err(e) = store(jar, &files.sounds).await {
            // Leave nothing half done, least of all in a full storage.
            let _ = opfs::remove(DIR).await;
            problem = format!("The game files could not be stored in this browser: {e}");
            continue;
        }
        if files.sounds.is_empty() {
            // What fails here, the game tries again.
            download_sounds().await;
        } else {
            clear_kept_sounds().await;
        }
        if !files.worlds.is_empty() {
            let text = format!(
                "The game is ready. The zip also has worlds in it: {}. Import them too? They \
                 are copied, and the zip stays as it is.",
                files.worlds.join(", ")
            );
            // The button's value: "yes", or nothing.
            if ask("worlds", &text).await.is_string() {
                files.sounds.clear();
                let text = import_worlds(files).await;
                ask("done", &text).await;
            }
        }
        return;
    }
}

/// Downloads Mojang's effects. Music and records are ten times as much, and the
/// first is minutes away: the game downloads them while it runs.
async fn download_sounds() {
    busy("Downloading the sounds from Mojang…").await;
    let Ok(sounds) = mojang_sounds().await else {
        return;
    };
    if open_kept_sounds(&sounds).await {
        let progress = async |done, all| {
            let text = format!("Downloading the sounds from Mojang… {done} of {all}");
            busy(&text).await;
        };
        download_effects(&sounds, progress).await;
    }
}

/// Imports the worlds of an instance zip and says what became of them.
async fn import_worlds(mut files: InstanceFiles) -> String {
    let mut done = Vec::new();
    let mut problems = String::new();
    for world in files.worlds.clone() {
        busy(&format!("Importing the world {world}…")).await;
        let imported = async {
            start_storage().await?;
            let files = files.read_world(&world).map_err(|e| e.to_string())?;
            let name = import_world_files(&world, files).map_err(|e| e.to_string())?;
            if let Err(e) = flush_storage().await {
                // No half a world, and room for the next one.
                delete_world(&name);
                let _ = flush_storage().await;
                return Err(e);
            }
            Ok(name)
        };
        match imported.await {
            Ok(name) => done.push(name),
            Err(e) => problems += &format!("\n\n{world} was not imported: {e}"),
        }
    }
    let done = match done.as_slice() {
        [] => "No world was imported.".to_string(),
        names => format!("Imported: {}.", names.join(", ")),
    };
    done + &problems
}

async fn read_zip(zip: &web_sys::File) -> Result<InstanceFiles, String> {
    busy("Reading the zip…").await;
    if zip.size() > MAX_ZIP {
        return Err(
            "This zip is larger than 1 GB. Zip the instance again without its saves folder.".into(),
        );
    }
    let bytes = opfs::read_file(zip).await.map_err(|e| {
        format!(
            "This file cannot be read. If it is a folder, zip it first. ({})",
            js_message(e)
        )
    })?;
    read_instance_zip(bytes).map_err(|e| e.to_string())
}

/// The client jar from Mojang; while that fails, from the player.
async fn get_jar() -> Vec<u8> {
    busy("Downloading the Beta 1.7.3 client from Mojang…").await;
    let mut jar = fetch_jar().await;
    loop {
        let problem = match jar {
            Ok(jar) => return jar,
            Err(e) => e,
        };
        // A file, or the "try again" button.
        jar = match ask("jar", &problem).await.dyn_into::<web_sys::File>() {
            Ok(file) => {
                busy("Checking the file…").await;
                match opfs::read_file(&file).await {
                    Ok(bytes) => checked_jar(bytes).await,
                    Err(e) => Err(js_message(e)),
                }
                .map_err(|e| format!("{} cannot be used: {e}.", file.name()))
            }
            Err(_) => {
                busy("Downloading the Beta 1.7.3 client from Mojang…").await;
                fetch_jar().await
            }
        };
    }
}

async fn fetch_jar() -> Result<Vec<u8>, String> {
    let fetched = async {
        let window = web_sys::window().ok_or("no window")?;
        let response = JsFuture::from(window.fetch_with_str(JAR_URL));
        let response: web_sys::Response = response.await.map_err(js_message)?.unchecked_into();
        if !response.ok() {
            return Err(format!("the server answered {}", response.status()));
        }
        let body = response.array_buffer().map_err(js_message)?;
        let body = JsFuture::from(body).await.map_err(js_message)?;
        checked_jar(js_sys::Uint8Array::new(&body).to_vec()).await
    };
    fetched.await.map_err(|e: String| {
        // Some browser messages end in a full stop of their own.
        let e = e.trim_end_matches('.');
        format!("Could not download the Beta 1.7.3 client from Mojang: {e}.")
    })
}

/// `jar`, if it is the right one.
async fn checked_jar(jar: Vec<u8>) -> Result<Vec<u8>, String> {
    let sha1 = sha1(&jar).await?;
    if sha1 == JAR_SHA1 {
        Ok(jar)
    } else {
        Err(format!(
            "it is not the Beta 1.7.3 client (SHA-1 {sha1}, expected {JAR_SHA1})"
        ))
    }
}

async fn sha1(bytes: &[u8]) -> Result<String, String> {
    let digest = async {
        let subtle = web_sys::window().ok_or("no window")?.crypto()?.subtle();
        let bytes = js_sys::Uint8Array::from(bytes);
        JsFuture::from(subtle.digest_with_str_and_buffer_source("SHA-1", &bytes)?).await
    };
    let digest = digest.await.map_err(js_message)?;
    Ok(js_sys::Uint8Array::new(&digest)
        .to_vec()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Replaces the stored game files (module docs).
async fn store(jar: &[u8], sounds: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    busy("Storing the game files…").await;
    opfs::remove(MARKER).await?;
    opfs::remove(DIR).await?;
    opfs::write(JAR, jar).await?;
    for (i, (name, bytes)) in sounds.iter().enumerate() {
        if i % 20 == 0 {
            busy(&format!("Storing the sounds… {i} of {}", sounds.len())).await;
        }
        opfs::write(&format!("{RESOURCES}/{name}"), bytes).await?;
    }
    opfs::write(MARKER, VERSION).await
}
