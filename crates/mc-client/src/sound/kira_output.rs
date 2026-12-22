//! The native client's output: [`library`](super::library)'s commands into
//! kira, on `bevy_kira_audio`, with music and records streamed by
//! [`MusicOutput`].

use std::collections::BTreeMap;
use std::io::Cursor;

use bevy::ecs::system::{RunSystemError, RunSystemOnce};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use bevy_kira_audio::prelude::{Decibels, StaticSoundData};
use bevy_kira_audio::{
    Audio, AudioControl, AudioInstance, AudioPlugin, AudioSource, AudioSystemSet, AudioTween,
    PlaybackState,
};
use kira::Tween;
use kira::sound::PlaybackState as KiraState;
use kira::sound::static_sound::StaticSoundHandle;

use super::library::Command;
use super::music::{Levels, MusicHandle, MusicOutput};
use super::pool::SoundPoolEntry;
use super::{SoundManager, mus};
use crate::assets::ResourcesDir;

/// Adds the output to the app.
pub(super) fn build(app: &mut App) {
    if !app.is_plugin_added::<AudioPlugin>() {
        app.add_plugins(AudioPlugin);
    }
    app.init_resource::<KiraBackend>()
        .insert_non_send(MusicOutput::default())
        .add_systems(
            PostUpdate,
            apply_sound_commands.before(AudioSystemSet::PlayTypedChannels),
        );
}

/// Carries out the library's commands now ([`super::play_client_sounds_now`]).
/// The static plays among them start on kira's own audio thread
/// ([`MusicOutput`]'s manager) rather than as `bevy_kira_audio` commands,
/// which only `PostUpdate` would run.
pub(super) fn play_now(bw: &mut World) -> Result<(), RunSystemError> {
    bw.run_system_once(
        |m: ResMut<SoundManager>,
         be: ResMut<KiraBackend>,
         out: NonSendMut<MusicOutput>,
         resources: Res<ResourcesDir>,
         audio: Res<Audio>,
         sources: ResMut<Assets<AudioSource>>,
         instances: ResMut<Assets<AudioInstance>>| {
            apply_commands(m, be, out, resources, audio, sources, instances, true);
        },
    )
}

/// A sound the backend has started (or is reading).
struct Live {
    /// A static sound's `bevy_kira_audio` instance.
    instance: Option<Handle<AudioInstance>>,
    /// A streaming sound (music, records) on [`MusicOutput`].
    stream: Option<MusicHandle>,
    /// A static sound started at once ([`play_now`]) on
    /// [`MusicOutput`].
    direct: Option<StaticSoundHandle>,
    /// A streaming sound's file being read off the main thread.
    reading: Option<Task<Result<FileBytes, String>>>,
    mono: bool,
    gain: f32,
    pan: f32,
    pitch: f32,
    /// An `Update` arrived while the instance was still a queued
    /// `bevy_kira_audio` command (it becomes an asset in
    /// `AudioSystemSet::PlayTypedChannels`, after this frame's commands);
    /// `gain`/`pan` are applied once the asset exists.
    pending_update: bool,
    queued_frames: u32,
    name: String,
}

impl Live {
    fn levels(&self) -> Levels {
        Levels {
            gain: self.gain,
            pan: self.mono.then_some(self.pan),
            pitch: self.pitch,
        }
    }
}

/// A file's bytes (`.mus` already decoded) and whether it is mono.
struct FileBytes {
    bytes: Vec<u8>,
    mono: bool,
}

/// The kira side of [`library`]: decoded sounds (cached by `soundName`, as
/// paulscode caches its buffers by identifier), the playing instances, and
/// the output check.
#[derive(Resource, Default)]
pub struct KiraBackend {
    cache: BTreeMap<String, Option<(Handle<AudioSource>, bool)>>,
    live: BTreeMap<u64, Live>,
    /// No audio output: plays never leave the queue (kira could not open a
    /// device). Decisions are still made and logged.
    pub output_dead: bool,
}

/// After this many frames still queued, a play counts as never starting.
const DEAD_OUTPUT_FRAMES: u32 = 300;

/// Linear amplitude → kira decibels (≤ -60 dB is silence).
pub(super) fn decibels(gain: f32) -> Decibels {
    if gain <= 0.001 {
        Decibels::SILENCE
    } else {
        Decibels((20.0 * gain.log10()).max(Decibels::SILENCE.0))
    }
}

/// Reads a file (`.mus` through [`mus::decode_resource`]).
fn read_file(resources: &ResourcesDir, entry: &SoundPoolEntry) -> Result<FileBytes, String> {
    let bytes = resources
        .read(&entry.resource)
        .map_err(|e| format!("{}: {e}", entry.resource))?;
    let bytes = mus::decode_resource(&entry.resource, bytes);
    let mono = vorbis_channels(&bytes) == Some(1);
    Ok(FileBytes { bytes, mono })
}

/// Reads and fully decodes a static sound; `(sound, mono)`.
fn decode_file(
    resources: &ResourcesDir,
    entry: &SoundPoolEntry,
) -> Result<(StaticSoundData, bool), String> {
    let f = read_file(resources, entry)?;
    let sound = StaticSoundData::from_cursor(Cursor::new(f.bytes))
        .map_err(|e| format!("{}: {e}", entry.resource))?;
    Ok((sound, f.mono))
}

/// The channel count of an OGG Vorbis stream's identification header.
pub fn vorbis_channels(bytes: &[u8]) -> Option<u8> {
    let head = &bytes[..bytes.len().min(4096)];
    let i = head.windows(7).position(|w| w == b"\x01vorbis")?;
    // packet type, "vorbis", u32 version, u8 channels
    head.get(i + 11).copied()
}

fn is_playing_state(s: &PlaybackState) -> bool {
    !matches!(s, PlaybackState::Stopped | PlaybackState::Stopping { .. })
}

/// The library's commands into kira (module docs).
fn apply_sound_commands(
    m: ResMut<SoundManager>,
    be: ResMut<KiraBackend>,
    out: NonSendMut<MusicOutput>,
    resources: Res<ResourcesDir>,
    audio: Res<Audio>,
    sources: ResMut<Assets<AudioSource>>,
    instances: ResMut<Assets<AudioInstance>>,
) {
    apply_commands(m, be, out, resources, audio, sources, instances, false);
}

/// [`apply_sound_commands`]; with `direct`, static plays start at once on
/// [`MusicOutput`]'s manager ([`play_now`]).
#[allow(clippy::too_many_arguments)]
fn apply_commands(
    mut m: ResMut<SoundManager>,
    mut be: ResMut<KiraBackend>,
    mut out: NonSendMut<MusicOutput>,
    resources: Res<ResourcesDir>,
    audio: Res<Audio>,
    mut sources: ResMut<Assets<AudioSource>>,
    mut instances: ResMut<Assets<AudioInstance>>,
    direct: bool,
) {
    let log = m.log;
    let Some(lib) = m.snd_system.as_mut() else {
        return;
    };
    let be = &mut *be;
    let out = &mut *out;
    // 1. ended sounds, the output check, updates left pending last frame
    let mut ended = Vec::new();
    for (&id, l) in be.live.iter_mut() {
        if let Some(h) = l.direct.as_ref() {
            if h.state() == KiraState::Stopped {
                ended.push(id);
            }
            continue;
        }
        if let Some(h) = l.stream.as_mut() {
            if let Some(e) = h.pop_error() {
                warn!("sound: cannot decode {}: {e}", l.name);
            }
            if h.is_stopped() {
                ended.push(id);
            }
            continue;
        }
        let Some(h) = &l.instance else {
            continue;
        };
        if l.pending_update
            && let Some(mut i) = instances.get_mut(h)
        {
            l.pending_update = false;
            i.set_decibels(decibels(l.gain), AudioTween::default());
            if l.mono {
                i.set_panning(l.pan, AudioTween::default());
            }
        }
        let st = audio.state(h);
        if matches!(st, PlaybackState::Queued) {
            l.queued_frames += 1;
            if l.queued_frames > DEAD_OUTPUT_FRAMES && !be.output_dead {
                be.output_dead = true;
                warn!(
                    "sound: no audio output (kira could not open a device?); sounds are decided and logged but not heard"
                );
            }
        } else if !is_playing_state(&st) {
            ended.push(id);
        }
    }
    if be.output_dead {
        ended.extend(be.live.keys().copied());
    }
    for id in ended {
        be.live.remove(&id);
        lib.on_finished(id);
    }
    // 2. streaming files that finished reading
    let mut done = Vec::new();
    for (&id, l) in be.live.iter_mut() {
        if let Some(t) = l.reading.as_mut()
            && let Some(r) = check_ready(t)
        {
            l.reading = None;
            done.push((id, r));
        }
    }
    for (id, r) in done {
        let l = be.live.get_mut(&id).expect("live");
        let r = r.and_then(|f| {
            l.mono = f.mono;
            out.play(f.bytes, l.levels())
                .map_err(|e| format!("{}: {e}", l.name))
        });
        match r {
            Ok(h) => l.stream = Some(h),
            Err(e) => {
                warn!("sound: cannot decode {e}");
                be.live.remove(&id);
                lib.on_finished(id);
            }
        }
    }
    // 3. the listener's movement, then the queued commands
    lib.frame_update();
    for c in lib.take_commands() {
        match c {
            Command::Play {
                id,
                entry,
                streaming,
                gain,
                pan,
                pitch,
            } => {
                if be.output_dead {
                    lib.on_finished(id);
                    continue;
                }
                let mut l = Live {
                    instance: None,
                    direct: None,
                    stream: None,
                    reading: None,
                    mono: false,
                    gain,
                    pan,
                    pitch,
                    pending_update: false,
                    queued_frames: 0,
                    name: entry.sound_name.clone(),
                };
                if streaming {
                    // music and records: read off the main thread, then
                    // streamed (MusicOutput), not cached
                    let e = entry.clone();
                    let res = resources.clone();
                    let pool = AsyncComputeTaskPool::get_or_init(Default::default);
                    l.reading = Some(pool.spawn(async move { read_file(&res, &e) }));
                } else {
                    let cached =
                        be.cache.entry(entry.sound_name.clone()).or_insert_with(
                            || match decode_file(&resources, &entry) {
                                Ok((sound, mono)) => {
                                    Some((sources.add(AudioSource { sound }), mono))
                                }
                                Err(e) => {
                                    warn!("sound: cannot decode {e}");
                                    None
                                }
                            },
                        );
                    let Some((h, mono)) = cached.clone() else {
                        lib.on_finished(id);
                        continue;
                    };
                    l.mono = mono;
                    let started = if direct {
                        sources
                            .get(&h)
                            .map(|a| a.sound.clone())
                            .and_then(|data| start_direct(out, data, &l))
                    } else {
                        None
                    };
                    match started {
                        Some(handle) => {
                            if log {
                                info!("sound: {} started at once", l.name);
                            }
                            l.direct = Some(handle);
                        }
                        None => l.instance = Some(start(&audio, h, &l)),
                    }
                }
                be.live.insert(id, l);
            }
            Command::Update { id, gain, pan } => {
                if let Some(l) = be.live.get_mut(&id) {
                    l.gain = gain;
                    l.pan = pan;
                    let levels = l.levels();
                    if let Some(s) = l.stream.as_mut() {
                        s.set_levels(levels);
                    } else if let Some(s) = l.direct.as_mut() {
                        s.set_volume(decibels(gain), Tween::default());
                        if l.mono {
                            s.set_panning(pan, Tween::default());
                        }
                    } else if let Some(h) = &l.instance {
                        if let Some(mut i) = instances.get_mut(h) {
                            i.set_decibels(decibels(gain), AudioTween::default());
                            if l.mono {
                                i.set_panning(pan, AudioTween::default());
                            }
                        } else {
                            // still a queued play command: apply next frame
                            l.pending_update = true;
                        }
                    }
                    // (still reading: the play uses gain/pan)
                }
            }
            Command::Stop { id } => {
                if let Some(mut l) = be.live.remove(&id) {
                    if let Some(s) = l.stream.as_mut() {
                        let position = s.stop();
                        if log {
                            info!("sound: stream {} stopped at {position:.2} s", l.name);
                        }
                    }
                    if let Some(h) = &l.instance
                        && let Some(mut i) = instances.get_mut(h)
                    {
                        i.stop(AudioTween::default());
                    }
                    if let Some(s) = l.direct.as_mut() {
                        s.stop(Tween::default());
                    }
                    if log {
                        info!("sound: stop {}", l.name);
                    }
                }
            }
        }
    }
}

/// Starts a static sound at once on [`MusicOutput`] with its current levels
/// (`None` without an output there).
fn start_direct(
    out: &mut MusicOutput,
    data: StaticSoundData,
    l: &Live,
) -> Option<StaticSoundHandle> {
    match out.play_static(data, l.levels())? {
        Ok(h) => Some(h),
        Err(e) => {
            warn!("sound: cannot play {}: {e}", l.name);
            None
        }
    }
}

/// Queues the kira play of a sound with its current gain, pan and pitch.
fn start(audio: &Audio, h: Handle<AudioSource>, l: &Live) -> Handle<AudioInstance> {
    let mut cmd = audio.play(h);
    cmd.with_volume(decibels(l.gain))
        .with_playback_rate(l.pitch as f64);
    if l.mono {
        cmd.with_panning(l.pan);
    }
    cmd.handle()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibel_mapping() {
        assert_eq!(decibels(1.0).0, 0.0);
        assert!((decibels(0.5).0 + 6.0206).abs() < 1e-3);
        assert_eq!(decibels(0.0), Decibels::SILENCE);
    }

    #[test]
    fn vorbis_channel_count() {
        let mut b = b"OggS\0\x02xxxxxxxxxxxxxxxxxxxxx\x01vorbis\0\0\0\0\x01\x44\xac".to_vec();
        assert_eq!(vorbis_channels(&b), Some(1));
        let i = b.len() - 3;
        b[i] = 2;
        assert_eq!(vorbis_channels(&b), Some(2));
        assert_eq!(vorbis_channels(b"nothing"), None);
    }

    /// A click of the user's `resources/`, when present (D8), decodes.
    #[test]
    fn a_real_sound_decodes_when_present() {
        let Ok(res) = ResourcesDir::open(&crate::paths::default_resources()) else {
            return;
        };
        let click = SoundPoolEntry {
            sound_name: "random/click.ogg".into(),
            resource: "newsound/random/click.ogg".into(),
        };
        assert!(decode_file(&res, &click).is_ok());
    }
}
