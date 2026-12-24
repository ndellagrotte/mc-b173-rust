//! The output: [`library`](super::library)'s commands into
//! Web Audio (docs/WEB_PORT_PLAN.md Phase 5), by `web_output.js`. The effects'
//! files are in memory; music and records are played from their files in the
//! browser's private file system ([`RESOURCES`]). Without files of the player's,
//! all come from Mojang's server ([`ResourcesDir::remote_url`]): the browser
//! downloads them once and keeps them ([`download_effects`]). They have no pan.
//!
//! Not kira: in a browser it mixes on the main thread, a twentieth of a second
//! ahead, so sounds broke up whenever a frame took longer.

use bevy::ecs::system::{RunSystemError, RunSystemOnce};
use bevy::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{future_to_promise, spawn_local};

use super::SoundManager;
use super::library::Command;
use super::pool::is_of_later_version;
use crate::assets::{ResourcesDir, SoundPoolKind};
use crate::platform::{RESOURCES, opfs};

#[wasm_bindgen(module = "/src/sound/web_output.js")]
extern "C" {
    fn needs_effect(name: &str) -> bool;
    fn load_effect(name: &str, file: &[u8]);
    fn play_effect(id: f64, name: &str, gain: f32, pan: f32, pitch: f32);
    fn play_track(id: f64, name: &str, file: js_sys::Promise, gain: f32, pan: f32, pitch: f32);
    fn play_remote(id: f64, name: &str, url: &str, gain: f32, pitch: f32, streaming: bool);
    fn preload_remote(effects: Vec<String>, common: Vec<String>);
    async fn open_cache(sample: &str) -> JsValue;
    async fn download_sounds(urls: Vec<String>, at_once: u32, check: bool) -> JsValue;
    async fn clear_cache();
    fn set_levels(id: f64, gain: f32, pan: f32);
    fn stop(id: f64) -> Option<f64>;
    fn take_ended() -> Vec<f64>;
}

/// Adds the output to the app.
pub(super) fn build(app: &mut App) {
    app.add_systems(Startup, prepare_remote_sounds)
        .add_systems(PostUpdate, apply_sound_commands);
}

/// The addresses at Mojang of the sounds that the game has a use for: the
/// effects, then music and records. Empty with files of the player's own. Each
/// comes once, though some footsteps are both in `sound/` and in `newsound/`.
fn remote_sounds(resources: &ResourcesDir) -> (Vec<String>, Vec<String>) {
    let (mut effects, mut tracks) = (Vec::new(), Vec::new());
    for name in resources.list() {
        let Some(url) = resources.remote_url(&name) else {
            continue;
        };
        if effects.contains(&url) {
            continue;
        }
        match ResourcesDir::install_resource_kind(&name) {
            Some((SoundPoolKind::Sound, rest)) if !is_of_later_version(rest) => effects.push(url),
            Some((SoundPoolKind::Music | SoundPoolKind::Streaming, _)) => tracks.push(url),
            _ => {}
        }
    }
    (effects, tracks)
}

/// Makes the sounds that this browser keeps ready to be played. Without this,
/// or if it fails, they are played from Mojang's server.
pub async fn open_kept_sounds(resources: &ResourcesDir) -> bool {
    match remote_sounds(resources).0.first() {
        Some(sample) => open_cache(sample).await.is_truthy(),
        None => false,
    }
}

/// Downloads the effects from Mojang's server into this browser, about 170 files
/// of 2 MB together. `progress` is told how many of how many are done. What is
/// missing in the end, the game downloads while it runs.
pub async fn download_effects(
    resources: &ResourcesDir,
    mut progress: impl AsyncFnMut(usize, usize),
) {
    let (effects, _) = remote_sounds(resources);
    let mut done = 0;
    for some in effects.chunks(24) {
        progress(done, effects.len()).await;
        if !download_sounds(some.to_vec(), 12, false).await.is_truthy() {
            return;
        }
        done += some.len();
    }
}

/// Deletes Mojang's sounds from this browser.
pub async fn clear_kept_sounds() {
    clear_cache().await;
}

/// Has the effects from Mojang loaded ahead of their first play: all that the
/// browser keeps, and those that are heard all the time in any case. Then
/// downloads what is missing, effects first, two at a time beside the game.
fn prepare_remote_sounds(resources: Res<ResourcesDir>) {
    const COMMON: [&str; 3] = ["step/", "random/", "tile/"];
    let (effects, tracks) = remote_sounds(&resources);
    let common = resources.list().into_iter().filter(|name| {
        ResourcesDir::install_resource_kind(name).is_some_and(|(_, rest)| {
            COMMON.iter().any(|c| rest.starts_with(c)) && !is_of_later_version(rest)
        })
    });
    let common = common.filter_map(|n| resources.remote_url(&n)).collect();
    preload_remote(effects.clone(), common);
    spawn_local(async move {
        // The effects are tried out by being loaded.
        if download_sounds(effects, 2, false).await.is_truthy() {
            download_sounds(tracks, 2, true).await;
        }
    });
}

/// Carries out the library's commands now ([`super::play_client_sounds_now`]).
pub(super) fn play_now(bw: &mut World) -> Result<(), RunSystemError> {
    bw.run_system_once(apply_sound_commands)
}

/// Has the effect `name` decoded from its file `resource`, unless it is.
fn load(resources: &ResourcesDir, name: &str, resource: &str) -> std::io::Result<()> {
    if needs_effect(name) {
        load_effect(name, &resources.read(resource)?);
    }
    Ok(())
}

/// The library's commands into Web Audio (module docs). Ids go as `f64`,
/// JavaScript's number.
fn apply_sound_commands(mut m: ResMut<SoundManager>, resources: Res<ResourcesDir>) {
    let log = m.log;
    let Some(lib) = m.snd_system.as_mut() else {
        return;
    };
    for id in take_ended() {
        lib.on_finished(id as u64);
    }
    lib.frame_update();
    for c in lib.take_commands() {
        match c {
            Command::Play {
                id,
                entry,
                streaming,
                gain,
                pitch,
                ..
            } if let Some(url) = resources.remote_url(&entry.resource) => {
                let name = &entry.sound_name;
                play_remote(id as f64, name, &url, gain, pitch, streaming);
                // As below: the sound of the journey is to be there in time.
                if name == "portal/trigger.ogg" {
                    let travel = entry.resource.replace("trigger", "travel");
                    preload_remote(vec![], resources.remote_url(&travel).into_iter().collect());
                }
            }
            Command::Play {
                id,
                entry,
                streaming: true,
                gain,
                pan,
                pitch,
            } => {
                let path = format!("{RESOURCES}/{}", entry.resource);
                let file = future_to_promise(async move { Ok(opfs::open(&path).await?.into()) });
                play_track(id as f64, &entry.sound_name, file, gain, pan, pitch);
            }
            Command::Play {
                id,
                entry,
                streaming: false,
                gain,
                pan,
                pitch,
            } => {
                let name = &entry.sound_name;
                if let Err(e) = load(&resources, name, &entry.resource) {
                    warn!("sound: cannot read {}: {e}", entry.resource);
                    lib.on_finished(id);
                    continue;
                }
                play_effect(id as f64, name, gain, pan, pitch);
                // The long sound of the journey, 4 seconds later, is to start
                // before the world change (PARITY_CHECKLIST P7). Decoding it
                // only then would take a fifth of a second.
                if name == "portal/trigger.ogg" {
                    let travel = entry.resource.replace("trigger", "travel");
                    let _ = load(&resources, "portal/travel.ogg", &travel);
                }
            }
            Command::Update { id, gain, pan } => set_levels(id as f64, gain, pan),
            Command::Stop { id } => {
                if let Some(position) = stop(id as f64)
                    && log
                {
                    info!("sound: stream stopped at {position:.2} s");
                }
            }
        }
    }
}
