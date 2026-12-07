use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use play::{AbilityId, EntityId};
use swtor_world::fx::ResolvedFx;

/// Active area wind velocity in metres per second applied to particles with
/// `.WindMultiplier != 0.0`.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct FxAreaWind(pub Vec3);

/// Resolved `.fxspec` effects per `(ability, on_hit)`, registered when kits load.
pub(super) static ABILITY_FX: std::sync::Mutex<Option<HashMap<(AbilityId, bool), Vec<Arc<ResolvedFx>>>>> =
    std::sync::Mutex::new(None);

/// Channel `(duration_secs, interval_secs)` per ability, registered when kits load.
pub(super) static ABILITY_CHANNEL: std::sync::Mutex<Option<HashMap<AbilityId, (f32, f32)>>> =
    std::sync::Mutex::new(None);

/// Cast duration (in seconds) for cast-time abilities, so cast-buildup loop FX
/// run for the cast bar and cancel cleanly on `CastBroken`.
pub(super) static ABILITY_CAST: std::sync::Mutex<Option<HashMap<AbilityId, f32>>> =
    std::sync::Mutex::new(None);

/// Buff/debuff duration (in seconds) for persistent aura FX.
pub(super) static ABILITY_BUFF: std::sync::Mutex<Option<HashMap<AbilityId, f32>>> =
    std::sync::Mutex::new(None);

pub(super) static CAST_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Records the channel duration and tick interval for a channeled ability so
/// loop FX stay alive across the full channel instead of expiring early.
pub fn set_ability_channel(id: AbilityId, duration_secs: f32, interval_secs: f32) {
    if duration_secs <= 0.0 {
        return;
    }
    let mut guard = ABILITY_CHANNEL.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(id, (duration_secs, interval_secs.max(0.25)));
}

/// Records the cast duration for a cast-time ability so buildup loop FX run
/// across the cast bar and stop on interruption.
pub fn set_ability_cast(id: AbilityId, duration_secs: f32) {
    if duration_secs <= 0.0 {
        return;
    }
    let mut guard = ABILITY_CAST.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(id, duration_secs);
}

/// Records the active buff or debuff duration for persistent aura FX.
pub fn set_ability_buff_duration(id: AbilityId, duration_secs: f32) {
    if duration_secs <= 0.0 {
        return;
    }
    let mut guard = ABILITY_BUFF.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(id, duration_secs.clamp(0.5, 12.0));
}

pub(super) fn ability_channel(id: AbilityId) -> Option<(f32, f32)> {
    let guard = ABILITY_CHANNEL.lock().unwrap();
    guard.as_ref().and_then(|m| m.get(&id).copied())
}

pub(super) fn ability_cast(id: AbilityId) -> Option<f32> {
    let guard = ABILITY_CAST.lock().unwrap();
    guard.as_ref().and_then(|m| m.get(&id).copied())
}

pub(super) fn ability_buff(id: AbilityId) -> Option<f32> {
    let guard = ABILITY_BUFF.lock().unwrap();
    guard.as_ref().and_then(|m| m.get(&id).copied())
}

/// Pending stop requests for active channeled FX (on `CastBroken` or `Died`).
#[derive(Resource, Default)]
pub struct FxStops(pub Vec<(EntityId, Option<AbilityId>)>);

/// Active damped camera shake impulses from `epp::CAMERA_SHAKE`.
#[derive(Resource, Default)]
pub struct FxCameraShake {
    pub active: Vec<ActiveShake>,
    pub last_offset: Vec3,
}

#[derive(Clone, Copy)]
pub struct ActiveShake {
    pub age: f32,
    pub duration: f32,
    pub magnitude: f32,
    pub seed: f32,
}

/// 3D-attenuated sound cues emitted by `_fx3DSoundList` / `_fxSoundList` nodes.
#[derive(Resource, Default)]
pub struct FxSoundQueue(pub Vec<AttenuatedSoundEvent>);

#[derive(Debug, Clone)]
pub struct AttenuatedSoundEvent {
    pub start_event: String,
    pub stop_event: String,
    pub gain: f32,
    pub fade_in: f32,
    pub fade_out: f32,
}

/// Applies active `epp::CAMERA_SHAKE` impulses as a damped micro-offset on the camera.
pub fn apply_camera_shake(
    time: Res<Time>,
    mut shake: ResMut<FxCameraShake>,
    mut cams: Query<&mut Transform, With<Camera3d>>,
) {
    let dt = time.delta_secs().min(0.05);
    let prev = shake.last_offset;
    shake.active.retain_mut(|s| {
        s.age += dt;
        s.age < s.duration
    });
    let mut offset = Vec3::ZERO;
    for s in &shake.active {
        let t = (s.age / s.duration.max(0.05)).clamp(0.0, 1.0);
        let damp = (1.0 - t) * (1.0 - t);
        let amp = (s.magnitude * 0.025).clamp(0.0, 0.14) * damp;
        let phase = s.age * 42.0 + s.seed;
        offset.x += phase.sin() * amp;
        offset.y += (phase * 1.37).cos() * amp * 0.8;
        offset.z += (phase * 0.73).sin() * amp * 0.5;
    }
    if let Ok(mut cam_tf) = cams.single_mut() {
        cam_tf.translation += offset - prev;
    }
    shake.last_offset = offset;
}

/// Records the resolved `.fxspec` effects for an ability on use or on hit.
pub fn set_ability_fx(id: AbilityId, on_hit: bool, fx: Vec<ResolvedFx>) {
    if fx.is_empty() {
        return;
    }
    let wrapped: Vec<Arc<ResolvedFx>> = fx.into_iter().map(Arc::new).collect();
    let mut guard = ABILITY_FX.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert((id, on_hit), wrapped);
}

pub(super) fn ability_fx(id: AbilityId, on_hit: bool) -> Vec<Arc<ResolvedFx>> {
    let guard = ABILITY_FX.lock().unwrap();
    guard
        .as_ref()
        .and_then(|m| m.get(&(id, on_hit)))
        .cloned()
        .unwrap_or_default()
}

/// Pending visual-effect triggers queued from simulation events.
#[derive(Resource, Default)]
pub struct FxCues(pub Vec<FxCue>);

/// A single visual-effect cue from an ability use or hit.
#[derive(Clone, Copy)]
pub struct FxCue {
    pub caster: EntityId,
    pub target: Option<EntityId>,
    pub ability: AbilityId,
    pub on_hit: bool,
    pub ground_pos: Option<Vec3>,
}

