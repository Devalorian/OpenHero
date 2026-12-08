//! Ability and weapon sounds.
//!
//! The program reads each ability's sounds when it reads the abilities (see
//! `swtor_world::sfx`) and keeps them in [`AbilitySounds`]. Each frame this
//! plays the cues the sim's events left in `Game::sound_cues`: the sounds an
//! ability makes when it is used, and the ones it makes when it hits. A
//! sound is quieter the farther it is from the camera, and silent beyond
//! `effects_reach` in `data/tuning/music.txt`.

use bevy::audio::{ChannelCount, Decodable, Sample, SampleRate, Source};
use bevy::prelude::*;
use viewer::tune::Tunable;
use viewer::{Game, MainCamera};

/// An [`AudioSource`] wrapper that scales every decoded PCM sample by `gain`
/// starting from sample 0.
///
/// Bevy 0.19's `bevy_audio` appends a decoder to a live `rodio::Player` before
/// calling `sink.set_volume(...)`, which lets the initial 20–45 ms transient of
/// short one-shot sounds (such as footsteps) play at full `1.0` volume. Scaling
/// samples inside the decoder eliminates that full-volume transient completely.
#[derive(Asset, TypePath, Clone)]
pub struct ScaledAudio {
    pub source: AudioSource,
    pub gain: f32,
}

/// Sample-scaling wrapper around [`AudioSource`]'s Ogg/Vorbis decoder.
pub struct ScaledDecoder {
    inner: <AudioSource as Decodable>::Decoder,
    gain: f32,
}

impl Iterator for ScaledDecoder {
    type Item = Sample;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|s| s * self.gain)
    }
}

impl Source for ScaledDecoder {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        self.inner.total_duration()
    }
}

impl Decodable for ScaledAudio {
    type Decoder = ScaledDecoder;

    fn decoder(&self) -> Self::Decoder {
        ScaledDecoder {
            inner: self.source.decoder(),
            gain: self.gain,
        }
    }
}

/// One sound an ability plays: one of these variants, picked at random.
pub type Choices = Vec<Handle<AudioSource>>;

/// Each ability's sounds.
#[derive(Resource, Default)]
pub struct AbilitySounds {
    /// The sounds played when the ability is used, and when it hits.
    pub by_ability: std::collections::HashMap<play::AbilityId, (Vec<Choices>, Vec<Choices>)>,
    /// Individual Wwise event sounds indexed by lowercase event name (for 3D FX sound cues).
    pub by_event: std::collections::HashMap<String, Choices>,
    /// Each sound file already read, or `None` when it could not be.
    pub files: std::collections::HashMap<swtor_world::sfx::SoundRef, Option<Handle<AudioSource>>>,
    /// How many sound files could not be read.
    pub failed: usize,
}

/// The sound banks, kept so an enemy placed later gets its sounds too.
#[derive(Resource)]
pub struct SfxBanks(pub std::sync::Arc<swtor_world::sfx::SoundBanks>);

/// Marks a playing ability sound.
#[derive(Component)]
pub struct AbilitySound;

/// The most ability sounds that play at once; a cue past it is dropped, so
/// a big fight cannot pile up hundreds of sounds. This is our choice.
pub const MOST_SOUNDS: usize = 24;

/// Plays this frame's ability sound cues.
pub fn play_ability_sounds(
    mut commands: Commands,
    mut game: ResMut<Game>,
    sounds: Option<Res<AbilitySounds>>,
    camera: Query<&GlobalTransform, With<MainCamera>>,
    playing: Query<(), With<AbilitySound>>,
) {
    let cues = std::mem::take(&mut game.sound_cues);
    let Some(sounds) = sounds else {
        return;
    };
    if !crate::music_enabled() {
        return;
    }
    let tune = viewer::tune::Music::current();
    let ear = camera
        .single()
        .map(|t| t.translation())
        .unwrap_or(Vec3::ZERO);
    let mut count = playing.iter().count();
    for cue in cues {
        let Some((used, hit)) = sounds.by_ability.get(&cue.ability) else {
            continue;
        };
        let distance = viewer::to_bevy(cue.at).distance(ear);
        let fade = (1.0 - distance / tune.effects_reach.max(1.0)).clamp(0.0, 1.0);
        let volume = tune.effects_volume * fade * fade;
        if volume <= 0.01 {
            continue;
        }
        for choices in if cue.on_hit { hit } else { used } {
            if choices.is_empty() || count >= MOST_SOUNDS {
                continue;
            }
            let pick = fastrand_index(choices.len());
            commands.spawn((
                AbilitySound,
                AudioPlayer(choices[pick].clone()),
                PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(volume)),
            ));
            count += 1;
        }
    }
}

/// A random index below `n`, from the clock: good enough to vary a swing.
fn fastrand_index(n: usize) -> usize {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
    let mut x = STATE.load(Ordering::Relaxed)
        ^ std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as u64);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    (x % n as u64) as usize
}
