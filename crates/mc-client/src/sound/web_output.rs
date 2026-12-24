//! The output: [`library`](super::library)'s commands into
//! Web Audio (docs/WEB_PORT_PLAN.md Phase 5), by `web_output.js`. The effects'
//! files are in memory; music and records are played from their files in the
//! browser's private file system ([`RESOURCES`]). Without files of the player's,
//! all are played from Mojang's server ([`ResourcesDir::remote_url`]), where
//! they have no pan.
//!
//! Not kira: in a browser it mixes on the main thread, a twentieth of a second
//! ahead, so sounds broke up whenever a frame took longer.

use bevy::ecs::system::{RunSystemError, RunSystemOnce};
use bevy::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::future_to_promise;

use super::SoundManager;
use super::library::Command;
use crate::assets::{ResourcesDir, SoundPoolKind};
use crate::platform::{RESOURCES, opfs};

#[wasm_bindgen(module = "/src/sound/web_output.js")]
extern "C" {
    fn needs_effect(name: &str) -> bool;
    fn load_effect(name: &str, file: &[u8]);
    fn play_effect(id: f64, name: &str, gain: f32, pan: f32, pitch: f32);
    fn play_track(id: f64, name: &str, file: js_sys::Promise, gain: f32, pan: f32, pitch: f32);
    fn play_remote(id: f64, name: &str, url: &str, gain: f32, pitch: f32, streaming: bool);
    fn preload_remote(urls: Vec<String>);
    fn set_levels(id: f64, gain: f32, pan: f32);
    fn stop(id: f64) -> Option<f64>;
    fn take_ended() -> Vec<f64>;
}

/// Adds the output to the app.
pub(super) fn build(app: &mut App) {
    app.add_systems(Startup, preload_common_effects)
        .add_systems(PostUpdate, apply_sound_commands);
}

/// Has the effects that are heard all the time loaded from Mojang's server, if
/// they come from there: about 70 files, 0.6 MB. The others are loaded at their
/// first play.
fn preload_common_effects(resources: Res<ResourcesDir>) {
    const COMMON: [&str; 4] = ["step/", "random/", "damage/", "tile/"];
    let names = resources.list().into_iter().filter(|name| {
        matches!(
            ResourcesDir::install_resource_kind(name),
            Some((SoundPoolKind::Sound, rest)) if COMMON.iter().any(|c| rest.starts_with(c))
        )
    });
    preload_remote(names.filter_map(|n| resources.remote_url(&n)).collect());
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
                    preload_remote(resources.remote_url(&travel).into_iter().collect());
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
