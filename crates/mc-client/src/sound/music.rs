//! The native client's output for music and records, [`MusicOutput`], and one
//! playing track, [`MusicHandle`]: a second kira manager that streams the
//! file, as paulscode did (`backgroundMusic` / `newStreamingSource`,
//! SoundManager.java:103, :148). `bevy_kira_audio` only plays fully decoded
//! `StaticSoundData`, which for a 3-6 minute track is 60-130 MB of PCM and
//! seconds of decoding before the first sample.

use std::io::Cursor;

use bevy::log::warn;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::sound::streaming::{StreamingSoundData, StreamingSoundHandle};
use kira::sound::{FromFileError, PlaybackState};
use kira::{AudioManager, AudioManagerSettings, DefaultBackend, Tween};

use super::kira_output::decibels;

/// How a sound is played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Levels {
    /// Linear gain.
    pub gain: f32,
    /// -1 (left) to 1 (right), for a mono file; `None` leaves the file's
    /// own channels alone.
    pub pan: Option<f32>,
    /// Playback rate.
    pub pitch: f32,
}

/// See the module docs. Opened on the first play (non-send: it owns the
/// output stream).
#[derive(Default)]
pub struct MusicOutput {
    manager: Option<AudioManager<DefaultBackend>>,
    /// Opening the manager failed (no device): plays end at once.
    failed: bool,
}

impl MusicOutput {
    fn manager(&mut self) -> Option<&mut AudioManager<DefaultBackend>> {
        if self.manager.is_none() && !self.failed {
            match AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()) {
                Ok(m) => self.manager = Some(m),
                Err(e) => {
                    warn!("sound: cannot open the streaming output: {e:?}");
                    self.failed = true;
                }
            }
        }
        self.manager.as_mut()
    }

    /// Starts streaming the OGG file `bytes`.
    pub fn play(&mut self, bytes: Vec<u8>, l: Levels) -> Result<MusicHandle, String> {
        let mut data = StreamingSoundData::from_cursor(Cursor::new(bytes))
            .map_err(|e| e.to_string())?
            .volume(decibels(l.gain))
            .playback_rate(l.pitch as f64);
        if let Some(pan) = l.pan {
            data = data.panning(pan);
        }
        let m = self.manager().ok_or("no streaming output")?;
        m.play(data).map(MusicHandle).map_err(|e| e.to_string())
    }

    /// Starts a decoded sound at once, ahead of `bevy_kira_audio`'s
    /// queue ([`super::play_client_sounds_now`]); `None` without
    /// an output.
    pub fn play_static(
        &mut self,
        data: StaticSoundData,
        l: Levels,
    ) -> Option<Result<StaticSoundHandle, String>> {
        let mut data = data.volume(decibels(l.gain)).playback_rate(l.pitch as f64);
        if let Some(pan) = l.pan {
            data = data.panning(pan);
        }
        Some(self.manager()?.play(data).map_err(|e| e.to_string()))
    }
}

/// A playing track.
pub struct MusicHandle(StreamingSoundHandle<FromFileError>);

impl MusicHandle {
    /// Whether the track has ended.
    pub fn is_stopped(&self) -> bool {
        self.0.state() == PlaybackState::Stopped
    }

    /// The next decoding error, if any.
    pub fn pop_error(&mut self) -> Option<String> {
        self.0.pop_error().map(|e| e.to_string())
    }

    /// Changes the gain and the pan (the pitch is fixed at the start).
    pub fn set_levels(&mut self, l: Levels) {
        self.0.set_volume(decibels(l.gain), Tween::default());
        if let Some(pan) = l.pan {
            self.0.set_panning(pan, Tween::default());
        }
    }

    /// Stops the track; its position then, seconds.
    pub fn stop(&mut self) -> f64 {
        self.0.stop(Tween::default());
        self.0.position()
    }
}
