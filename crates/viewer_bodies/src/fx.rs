//! Universal combat visual effect runner driven by `_FxSpec` and `.prt` files.
//!
//! Executes HeroEngine `_FxSpec` node graphs with live dummy entities,
//! `_fxSpeed` projectile flight + `ONTARGETINGCOMPLETE` events, `_fxAttacherList`
//! dynamic re-parenting, `_fxTransformerList` (absolute and relative offset),
//! `_fxTransformArcList`, `_fxModelFaderList`, billboard particles (with
//! `.ParticleHueColors` luminance baking, flipbook UVs, `.OrientationAxis`,
//! `.LieFlat`, and `.LinkChildren`), textured 3D `.gr2` effect models (opaque,
//! alpha-blended, or additive from `.mat`), ground projectors with UV scrolling,
//! temporary point lights, lightning beams, and blade-locked saber trails.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use bevy::light::NotShadowCaster;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use fmt_swtor::fxspec::Curve;
use play::{AbilityId, EntityId};
use swtor_world::fx::{
    AttachTarget, CollisionResponse, EmitterShape, FxTimerType, FxTrigger, ModelBlend,
    OrientationAxis, ResolvedArc, ResolvedDummy, ResolvedEmitter, ResolvedFx, ResolvedLight,
    ResolvedLightning, ResolvedModel, ResolvedModelFader, ResolvedProjector, ResolvedSubFxSpawner,
    ResolvedTransformer, TransformCurve,
};
use viewer::state::{Game, SharedInstall, Walk};

use crate::{Body, SkinnedBody};

/// Resolved `.fxspec` effects per `(ability, on_hit)`, registered when kits load.
static ABILITY_FX: std::sync::Mutex<Option<HashMap<(AbilityId, bool), Vec<Arc<ResolvedFx>>>>> =
    std::sync::Mutex::new(None);

/// Channel `(duration_secs, interval_secs)` per ability, registered when kits load.
static ABILITY_CHANNEL: std::sync::Mutex<Option<HashMap<AbilityId, (f32, f32)>>> =
    std::sync::Mutex::new(None);

/// Cast duration (in seconds) for cast-time abilities, so cast-buildup loop FX
/// run for the cast bar and cancel cleanly on `CastBroken`.
static ABILITY_CAST: std::sync::Mutex<Option<HashMap<AbilityId, f32>>> =
    std::sync::Mutex::new(None);

/// Buff/debuff duration (in seconds) for persistent aura FX.
static ABILITY_BUFF: std::sync::Mutex<Option<HashMap<AbilityId, f32>>> =
    std::sync::Mutex::new(None);

static CAST_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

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

fn ability_channel(id: AbilityId) -> Option<(f32, f32)> {
    let guard = ABILITY_CHANNEL.lock().unwrap();
    guard.as_ref().and_then(|m| m.get(&id).copied())
}

fn ability_cast(id: AbilityId) -> Option<f32> {
    let guard = ABILITY_CAST.lock().unwrap();
    guard.as_ref().and_then(|m| m.get(&id).copied())
}

fn ability_buff(id: AbilityId) -> Option<f32> {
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

fn ability_fx(id: AbilityId, on_hit: bool) -> Vec<Arc<ResolvedFx>> {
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

/// Cached `.dds` effect textures (including hue-baked and masked variants) and `.gr2` meshes.
#[derive(Resource, Default)]
pub struct FxTextureCache {
    by_key: HashMap<(String, u64), Option<Handle<Image>>>,
    models: HashMap<String, Option<Vec<(String, Handle<Mesh>)>>>,
    quad: Option<Handle<Mesh>>,
}

fn hash_ramp(ramp: Option<&Curve<[f32; 4]>>) -> u64 {
    let Some(ramp) = ramp else {
        return 0;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for k in &ramp.keys {
        k.t.to_bits().hash(&mut h);
        for c in k.value {
            c.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

fn hash_str_opt(s: Option<&str>) -> u64 {
    let Some(s) = s else {
        return 0;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    0x4d41_534bu64.hash(&mut h);
    s.hash(&mut h);
    h.finish()
}

impl FxTextureCache {
    fn quad_mesh(&mut self, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.quad
            .get_or_insert_with(|| meshes.add(Mesh::from(Rectangle::new(1.0, 1.0))))
            .clone()
    }

    fn texture_opt(
        &mut self,
        path: Option<&str>,
        hue_ramp: Option<&Curve<[f32; 4]>>,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let path = path?;
        let key = (path.to_string(), hash_ramp(hue_ramp));
        if let Some(cached) = self.by_key.get(&key) {
            return cached.clone();
        }
        let decoded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
            .map(|mut dds| {
                if let Some(ramp) = hue_ramp {
                    let has_alpha = dds.rgba.chunks_exact(4).any(|px| px[3] < 250);
                    for px in dds.rgba.chunks_exact_mut(4) {
                        let lum = crate::fx_eval::eval_hue_luminance(
                            px[0] as f32 / 255.0,
                            px[1] as f32 / 255.0,
                            px[2] as f32 / 255.0,
                        );
                        let c = ramp.sample(lum);
                        px[0] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                        px[1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                        px[2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
                        let src_a = if has_alpha { px[3] as f32 / 255.0 } else { lum };
                        px[3] = (src_a * c[3].clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                }
                images.add(Image::new(
                    Extent3d {
                        width: dds.width,
                        height: dds.height,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    dds.rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    bevy::asset::RenderAssetUsages::RENDER_WORLD,
                ))
            });
        self.by_key.insert(key, decoded.clone());
        decoded
    }

    /// Loads a ground projector texture and bakes an optional hue ramp using
    /// the `(0.33, 0.34, 0.33)` luminance weights. Edge falloff is executed
    /// in `projector_decal.wgsl` rather than baked on the CPU.
    fn texture_projector(
        &mut self,
        path: Option<&str>,
        hue_ramp: Option<&Curve<[f32; 4]>>,
        _scrolling: bool,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        self.texture_opt(path, hue_ramp, install, images)
    }

    fn texture_masked(
        &mut self,
        path: Option<&str>,
        mask_path: Option<&str>,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let Some(mask_path) = mask_path else {
            return self.texture_opt(path, None, install, images);
        };
        let path = path?;
        let key = (path.to_string(), hash_str_opt(Some(mask_path)));
        if let Some(cached) = self.by_key.get(&key) {
            return cached.clone();
        }
        let mask_dds = install
            .and_then(|s| s.0.read(mask_path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok());
        let decoded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
            .map(|mut dds| {
                if let Some(mask) = &mask_dds
                    && mask.width > 0
                    && mask.height > 0
                    && dds.width > 0
                    && dds.height > 0
                {
                    let dw = dds.width as usize;
                    let dh = dds.height as usize;
                    let mw = mask.width as usize;
                    let mh = mask.height as usize;
                    for y in 0..dh {
                        let my = (y * mh) / dh;
                        for x in 0..dw {
                            let mx = (x * mw) / dw;
                            let mi = (my * mw + mx) * 4;
                            let m_lum = (0.299 * mask.rgba[mi] as f32
                                + 0.587 * mask.rgba[mi + 1] as f32
                                + 0.114 * mask.rgba[mi + 2] as f32)
                                / 255.0;
                            let m_alpha = mask.rgba[mi + 3] as f32 / 255.0;
                            let m_factor = m_lum * m_alpha;
                            let di = (y * dw + x) * 4;
                            dds.rgba[di] = (dds.rgba[di] as f32 * m_factor).round() as u8;
                            dds.rgba[di + 1] = (dds.rgba[di + 1] as f32 * m_factor).round() as u8;
                            dds.rgba[di + 2] = (dds.rgba[di + 2] as f32 * m_factor).round() as u8;
                            dds.rgba[di + 3] = (dds.rgba[di + 3] as f32 * m_factor).round() as u8;
                        }
                    }
                }
                images.add(Image::new(
                    Extent3d {
                        width: dds.width,
                        height: dds.height,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    dds.rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    bevy::asset::RenderAssetUsages::RENDER_WORLD,
                ))
            });
        self.by_key.insert(key, decoded.clone());
        decoded
    }

    fn model_meshes(
        &mut self,
        path: &str,
        install: Option<&SharedInstall>,
        meshes: &mut Assets<Mesh>,
    ) -> Option<Vec<(String, Handle<Mesh>)>> {
        if let Some(cached) = self.models.get(path) {
            return cached.clone();
        }
        let loaded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::gr2::read(&bytes).ok())
            .map(|model| {
                viewer::model::meshes(&model)
                    .into_iter()
                    .map(|(mat_name, m)| (mat_name, meshes.add(m)))
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty());
        self.models.insert(path.to_string(), loaded.clone());
        loaded
    }
}

fn flipbook_uv(
    grid: [u32; 2],
    texture_number: u32,
    start_frame: f32,
    frame_move_dir: i8,
    anim_speed: f32,
    elapsed: f32,
    t: f32,
) -> bevy::math::Affine2 {
    let cols = grid[0].max(1);
    let rows = grid[1].max(1);
    if cols == 1 && rows == 1 {
        return bevy::math::Affine2::IDENTITY;
    }
    let total = cols * rows;
    let dir = if frame_move_dir < 0 { -1.0 } else { 1.0 };
    let frame = if texture_number > 0 {
        // HeroEngine `TextureNumber` is a cell bitmask on 2x2/4x4 sheets (e.g. 15 = 0b1111).
        if total <= 16 && texture_number >= total && (texture_number & ((1u32 << total) - 1)) != 0 {
            let mask = texture_number & ((1u32 << total) - 1);
            let mut choices = [0u32; 16];
            let mut count = 0usize;
            for bit in 0..total {
                if (mask & (1u32 << bit)) != 0 {
                    choices[count] = bit;
                    count += 1;
                }
            }
            let pick = (start_frame.max(0.0) as usize) % count.max(1);
            choices[pick]
        } else {
            (texture_number - 1) % total
        }
    } else if anim_speed > 0.0 {
        let raw = (start_frame + dir * elapsed * anim_speed).floor() as i64;
        raw.rem_euclid(total as i64) as u32
    } else {
        let frac = ((start_frame / total as f32) + dir * t.clamp(0.0, 0.9999)).rem_euclid(1.0);
        (frac * total as f32).floor() as u32 % total
    };
    let col = frame % cols;
    let row = frame / cols;
    let sx = 1.0 / cols as f32;
    let sy = 1.0 / rows as f32;
    bevy::math::Affine2::from_scale_angle_translation(
        Vec2::new(sx, sy),
        0.0,
        Vec2::new(col as f32 * sx, row as f32 * sy),
    )
}

fn rot_deg_yxz(deg: [f32; 3]) -> Quat {
    crate::fx_eval::rot_deg_yxz(deg)
}

/// Marker for scene-graph node entities owned by an [`FxInstance`].
#[derive(Component)]
pub struct FxNode;

#[derive(Clone, Debug)]
enum FxEvent {
    FxStart,
    Started(String),
    ProjectileNear(String),
    TargetComplete(String),
    Stopped(String),
    TimedOut(String),
    Expired(String),
    TransformStart(String),
    TransformStop(String),
    TransformReverse(String),
    TransformRepeat(String),
    TransformArcApex(String),
    ModelFaderRepeat(String),
    ModelFaderReverse(String),
    Tick(u32),
}

#[derive(Clone, Debug)]
enum ActionKind {
    StartGroup(usize),
    StartDummy(usize),
    StartModel(usize),
    StartProjector(usize),
    StartEmitter(usize),
    StartSubFxSpawner(usize),
    StartLight(usize),
    StartLightning(usize),
    StartAttacher(usize),
    StartTransformer(usize),
    StartArc(usize),
    StartModelFader(usize),
    StopGroup(String),
    StopNode(String),
}

impl ActionKind {
    fn priority(&self) -> u8 {
        match self {
            ActionKind::StartGroup(_) => 0,
            ActionKind::StartDummy(_) => 1,
            ActionKind::StartModel(_) => 2,
            ActionKind::StartProjector(_) => 3,
            ActionKind::StartEmitter(_) => 4,
            ActionKind::StartSubFxSpawner(_) => 4,
            ActionKind::StartLight(_) => 5,
            ActionKind::StartLightning(_) => 6,
            ActionKind::StartAttacher(_) => 7,
            ActionKind::StartTransformer(_) => 8,
            ActionKind::StartArc(_) => 9,
            ActionKind::StartModelFader(_) => 10,
            ActionKind::StopGroup(_) => 11,
            ActionKind::StopNode(_) => 12,
        }
    }
}

struct PendingAction {
    fire_at: f32,
    kind: ActionKind,
}

const FIRED_GRP: u8 = 0;
const FIRED_STOP_GRP: u8 = 1;
const FIRED_DUM: u8 = 2;
const FIRED_MOD: u8 = 3;
const FIRED_EMT: u8 = 4;
const FIRED_SUB: u8 = 5;
const FIRED_PRJ: u8 = 6;
const FIRED_LGT: u8 = 7;
const FIRED_ZAP: u8 = 8;
const FIRED_TR: u8 = 9;
const FIRED_ARC: u8 = 10;
const FIRED_ATT: u8 = 11;
const FIRED_MF: u8 = 12;

fn build_group_names(spec: &ResolvedFx) -> HashSet<String> {
    spec.groups
        .iter()
        .filter(|g| !g.name.is_empty())
        .map(|g| g.name.to_ascii_lowercase())
        .collect()
}

struct ActiveMover {
    name: String,
    entity: Entity,
    target_kind: AttachTarget,
    target_bone: String,
    cached_target: Option<Entity>,
    fallback_pos: Vec3,
    speed: f32,
    tolerance: f32,
    move_speed: [f32; 3],
    move_mode_none: [bool; 3],
    max_drift_distance: [f32; 3],
    drift_min: [f32; 3],
    drift_max: [f32; 3],
    rotation_mode_none: bool,
    velocity_curve: Option<TransformCurve>,
    velocity_curve_radius: f32,
    rotation_speed: f32,
}

struct ActiveTransformer {
    entity: Entity,
    tr: ResolvedTransformer,
    age: f32,
    last_cycle: u32,
    base_pos: Vec3,
    base_rot: Quat,
    base_scale: Vec3,
    initialized: bool,
}

struct ActiveArc {
    entity: Entity,
    arc: ResolvedArc,
    age: f32,
    apex_fired: bool,
    start_pos: Vec3,
    end_pos: Vec3,
    initialized: bool,
}

struct ActiveFader {
    material: Handle<StandardMaterial>,
    fader: ResolvedModelFader,
    age: f32,
    last_cycle: u32,
}

/// Live runtime execution of a single `_FxSpec` node graph.
#[derive(Component)]
pub struct FxInstance {
    spec: Arc<ResolvedFx>,
    /// Original ability caster for channel cancellation matching.
    owner_caster: EntityId,
    caster: EntityId,
    target: Option<EntityId>,
    ability: AbilityId,
    on_hit: bool,
    channel: Option<(f32, f32)>,
    anchor_override: Option<Vec3>,
    ground_pos: Option<Vec3>,
    age: f32,
    tick_accum: f32,
    tick_count: u32,
    oneshot_fired: bool,
    sounds_fired: bool,
    start_delay: f32,
    started: bool,
    implicit_applied: bool,
    stopping: bool,
    max_age: f32,
    target_bone_override: Option<String>,
    nodes: HashMap<String, Entity>,
    /// Cached world `(pos, rot, prefer_over_places)` for newly spawned or just-arrived nodes.
    node_world: HashMap<String, (Vec3, Quat, bool)>,
    node_materials: HashMap<String, Handle<StandardMaterial>>,
    fired: HashSet<(u8, u16)>,
    group_names: HashSet<String>,
    events: Vec<FxEvent>,
    group_timeouts: Vec<(String, f32)>,
    node_timeouts: Vec<(String, f32)>,
    pending: Vec<PendingAction>,
    movers: Vec<ActiveMover>,
    facing_dummies: Vec<Entity>,
    transformers: Vec<ActiveTransformer>,
    arcs: Vec<ActiveArc>,
    faders: Vec<ActiveFader>,
    owned: Vec<Entity>,
    debris_picks: HashMap<(String, String), usize>,
}

impl FxInstance {
    pub fn spec_name(&self) -> &str {
        &self.spec.name
    }
    pub fn age(&self) -> f32 {
        self.age
    }
    pub fn max_age(&self) -> f32 {
        self.max_age
    }
    pub fn caster_id(&self) -> EntityId {
        self.caster
    }
    pub fn target_id(&self) -> Option<EntityId> {
        self.target
    }
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
    pub fn mover_count(&self) -> usize {
        self.movers.len()
    }
    pub fn stopping(&self) -> bool {
        self.stopping
    }
    pub fn owned_count(&self) -> usize {
        self.owned.len()
    }
    fn effective_bone<'a>(&'a self, target: AttachTarget, bone: &'a str) -> &'a str {
        if bone.is_empty() && target == AttachTarget::Target {
            self.target_bone_override.as_deref().unwrap_or(bone)
        } else {
            bone
        }
    }
}

struct DeathBurst {
    texture: Handle<Image>,
    quad: Handle<Mesh>,
    additive: bool,
    lifespan: f32,
    scale: [f32; 2],
    color: [f32; 4],
}

/// Samples a four-component colour curve into three GPU hue-ramp stops
/// (`xyz` = RGB colour, `w` = luminance stop position).
fn curve_to_three_hue_stops(ramp: &Curve<[f32; 4]>) -> (Vec4, Vec4, Vec4) {
    let s0 = ramp.sample(0.0);
    let s1 = ramp.sample(0.5);
    let s2 = ramp.sample(1.0);
    (
        Vec4::new(s0[0], s0[1], s0[2], 0.0),
        Vec4::new(s1[0], s1[1], s1[2], 0.5),
        Vec4::new(s2[0], s2[1], s2[2], 1.0),
    )
}

/// A `StandardMaterial` extended with per-pixel depth-buffer soft particle fading,
/// optional GPU three-stop hue ramp, bloom gain, and second-texture masking/erosion.
pub type SoftParticleMaterial = ExtendedMaterial<StandardMaterial, SoftParticleExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SoftParticleUniform {
    pub max_depth: f32,
    pub is_additive: u32,
    pub sharpness: f32,
    pub blur_factor: f32,
    pub normal_curvature: f32,
    pub reflect_strength: f32,
    pub has_mask: u32,
    pub tex2_atlassed: u32,
    pub mask_uv_scale: Vec2,
    pub mask_uv_offset: Vec2,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub use_hue_ramp: u32,
    pub bloom_gain: f32,
    pub erode_threshold: f32,
    pub lit_intensity: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, SoftParticleUniform)]
pub struct SoftParticleExt {
    pub max_depth: f32,
    pub is_additive: u32,
    pub sharpness: f32,
    pub blur_factor: f32,
    pub normal_curvature: f32,
    pub reflect_strength: f32,
    pub has_mask: u32,
    pub tex2_atlassed: u32,
    pub mask_uv_scale: Vec2,
    pub mask_uv_offset: Vec2,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub use_hue_ramp: u32,
    pub bloom_gain: f32,
    pub erode_threshold: f32,
    pub lit_intensity: f32,
    #[texture(101)]
    #[sampler(102)]
    pub mask_texture: Option<Handle<Image>>,
}

impl From<&SoftParticleExt> for SoftParticleUniform {
    fn from(ext: &SoftParticleExt) -> Self {
        Self {
            max_depth: ext.max_depth,
            is_additive: ext.is_additive,
            sharpness: ext.sharpness,
            blur_factor: ext.blur_factor,
            normal_curvature: ext.normal_curvature,
            reflect_strength: ext.reflect_strength,
            has_mask: ext.has_mask,
            tex2_atlassed: ext.tex2_atlassed,
            mask_uv_scale: ext.mask_uv_scale,
            mask_uv_offset: ext.mask_uv_offset,
            hue0: ext.hue0,
            hue1: ext.hue1,
            hue2: ext.hue2,
            use_hue_ramp: ext.use_hue_ramp,
            bloom_gain: ext.bloom_gain,
            erode_threshold: ext.erode_threshold,
            lit_intensity: ext.lit_intensity,
        }
    }
}

impl MaterialExtension for SoftParticleExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/soft_particle.wgsl".into()
    }
}

/// Fresnel-modulated character/UVSPACE, planar, and 3D volume projector decal material.
pub type ProjectorDecalMaterial = ExtendedMaterial<StandardMaterial, ProjectorDecalExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct ProjectorDecalUniform {
    pub fresnel_edge: f32,
    pub fresnel_facing: f32,
    pub is_additive: u32,
    pub intensity: f32,
    pub project_two_sided: u32,
    pub box_falloff: u32,
    pub use_hue_ramp: u32,
    pub has_layer1: u32,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub world_to_proj: Mat4,
    pub layer1_blend_mode: u32,
    pub layer1_use_hue_ramp: u32,
    pub layer1_intensity: f32,
    pub _pad1: u32,
    pub layer1_uv_scale_offset: Vec4,
    pub layer1_color: Vec4,
    pub layer1_hue0: Vec4,
    pub layer1_hue1: Vec4,
    pub layer1_hue2: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(101, ProjectorDecalUniform)]
pub struct ProjectorDecalExt {
    pub fresnel_edge: f32,
    pub fresnel_facing: f32,
    pub is_additive: u32,
    pub intensity: f32,
    pub project_two_sided: u32,
    pub box_falloff: u32,
    pub use_hue_ramp: u32,
    pub has_layer1: u32,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub world_to_proj: Mat4,
    pub layer1_blend_mode: u32,
    pub layer1_use_hue_ramp: u32,
    pub layer1_intensity: f32,
    pub layer1_uv_scale_offset: Vec4,
    pub layer1_color: Vec4,
    pub layer1_hue0: Vec4,
    pub layer1_hue1: Vec4,
    pub layer1_hue2: Vec4,
    #[texture(102)]
    #[sampler(103)]
    pub layer1_texture: Option<Handle<Image>>,
}

impl From<&ProjectorDecalExt> for ProjectorDecalUniform {
    fn from(ext: &ProjectorDecalExt) -> Self {
        Self {
            fresnel_edge: ext.fresnel_edge,
            fresnel_facing: ext.fresnel_facing,
            is_additive: ext.is_additive,
            intensity: ext.intensity,
            project_two_sided: ext.project_two_sided,
            box_falloff: ext.box_falloff,
            use_hue_ramp: ext.use_hue_ramp,
            has_layer1: ext.has_layer1,
            hue0: ext.hue0,
            hue1: ext.hue1,
            hue2: ext.hue2,
            world_to_proj: ext.world_to_proj,
            layer1_blend_mode: ext.layer1_blend_mode,
            layer1_use_hue_ramp: ext.layer1_use_hue_ramp,
            layer1_intensity: ext.layer1_intensity,
            _pad1: 0,
            layer1_uv_scale_offset: ext.layer1_uv_scale_offset,
            layer1_color: ext.layer1_color,
            layer1_hue0: ext.layer1_hue0,
            layer1_hue1: ext.layer1_hue1,
            layer1_hue2: ext.layer1_hue2,
        }
    }
}

impl MaterialExtension for ProjectorDecalExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/projector_decal.wgsl".into()
    }
}

/// Active Fresnel character-decal shell controller from a `UVSPACE` or character-only projector.
#[derive(Component)]
pub struct FxDecalShell {
    age: f32,
    duration: f32,
    u_scroll: f32,
    v_scroll: f32,
    u_tile: f32,
    v_tile: f32,
    base_intensity: f32,
    fade_in: Option<Curve<f32>>,
    fade_out: Option<Curve<f32>>,
    material: Handle<ProjectorDecalMaterial>,
    overlays: Vec<Entity>,
}

/// Tag placed on skinned decal overlay entities pointing back to their [`FxDecalShell`] controller.
#[derive(Component)]
pub struct FxDecalOverlay(Entity);

enum BillboardMat {
    Standard(Handle<StandardMaterial>),
    Soft(Handle<SoftParticleMaterial>),
}

/// Marker component for FX models that opt out of external surface projectors.
#[derive(Component)]
pub struct IgnoreExternalProjectors;

/// Surface inclusion flags for an active world projector.
#[derive(Component)]
pub struct ProjectorSurfaceMask {
    pub speed_tree: bool,
    pub water: bool,
}

/// An active billboard particle driven by `.prt` size and colour curves.
#[derive(Component)]
pub struct FxBillboard {
    age: f32,
    delay: f32,
    lifespan: f32,
    velocity: Vec3,
    buoyancy_vel: f32,
    buoyancy_curve: Curve<f32>,
    drag_curve: Curve<f32>,
    trajectory_curve: Option<Curve<[f32; 3]>>,
    attractor_pos: Vec3,
    attractor_strength: f32,
    collide_with_attractor: bool,
    chase_target: Option<Entity>,
    death_burst: Option<DeathBurst>,
    follow: Option<Entity>,
    follow_offset: Vec3,
    follow_disp: Vec3,
    base_rot: Quat,
    lie_flat: bool,
    lock_rotation: bool,
    link_to_camera: bool,
    resize_each_update: bool,
    scale_each_update: bool,
    distance_scale_adj: f32,
    scale_clamp_distance: f32,
    alpha_test_ref: Option<Curve<f32>>,
    alpha_threshold_range: f32,
    alpha_ref_uses_emitter_lifespan: bool,
    emitter_age: f32,
    emitter_duration: f32,
    wind_multiplier: f32,
    orientation: OrientationAxis,
    align_to_trajectory: bool,
    rot_2d: f32,
    delta_rot_2d: f32,
    u_pivot: f32,
    v_pivot: f32,
    pivot_applied: Vec3,
    size: Curve<f32>,
    x_scale: Curve<f32>,
    y_scale: Curve<f32>,
    init_size: f32,
    init_x_scale: f32,
    init_y_scale: f32,
    emitter_scale: [f32; 2],
    color: Curve<[f32; 4]>,
    animated_tint: Option<Curve<[f32; 4]>>,
    tint: [f32; 3],
    bloom_boost: f32,
    motion: Option<Curve<[f32; 3]>>,
    grid: [u32; 2],
    texture_number: u32,
    start_frame: f32,
    frame_move_dir: i8,
    anim_speed: f32,
    additive: bool,
    src_one: bool,
    min_camera_dist: f32,
    max_camera_dist: f32,
    alpha_falloff: f32,
    far_alpha_falloff: f32,
    collision_response: CollisionResponse,
    ground_y: f32,
    material: BillboardMat,
}

/// An active 3D `.gr2` effect model or ground projector animation.
#[derive(Component)]
pub struct FxTimedMesh {
    age: f32,
    delay: f32,
    duration: f32,
    base_pos: Vec3,
    base_scale: Vec3,
    velocity: Vec3,
    delta_rot_3d: Vec3,
    delta_rot_local: bool,
    buoyancy: f32,
    drag: f32,
    animated_position: Option<Curve<[f32; 3]>>,
    animated_scale: Option<Curve<[f32; 3]>>,
    animated_rotation: Option<Curve<f32>>,
    animated_full_rotation_deg: Option<Curve<[f32; 3]>>,
    base_rot: Quat,
    fade_in: Option<Curve<f32>>,
    fade_out: Option<Curve<f32>>,
    color: Option<Curve<[f32; 4]>>,
    tint: [f32; 4],
    u_scroll: f32,
    v_scroll: f32,
    u_tile: f32,
    v_tile: f32,
    is_opaque: bool,
    additive: bool,
    material: Option<Handle<StandardMaterial>>,
    decal_material: Option<Handle<ProjectorDecalMaterial>>,
    batched_mesh: Option<Handle<Mesh>>,
}

/// An active temporary point light from `_fxLightList`.
#[derive(Component)]
pub struct FxPointLight {
    age: f32,
    delay: f32,
    duration: f32,
    base_intensity: f32,
    fade_in: Option<Curve<f32>>,
    fade_out: Option<Curve<f32>>,
}

/// An active lightning arc strip between two live endpoints.
#[derive(Component)]
pub struct FxBeam {
    caster_id: EntityId,
    ability: AbilityId,
    is_channel: bool,
    age: f32,
    duration: f32,
    jolt_timer: f32,
    seed: u32,
    width: f32,
    width_shape: Option<Curve<f32>>,
    tile_dist: f32,
    envelope_min_radius: f32,
    envelope_max_radius: f32,
    envelope_length: f32,
    envelope_shape: Option<Curve<f32>>,
    cpoint_tension: f32,
    tessellation_dist: f32,
    cpoint_spacing: f32,
    cpoint_recreate_time: f32,
    cpoint_rise_per_sec: f32,
    cpoint_rotate_deg_per_sec: f32,
    cpoint_travel_dist_per_sec: f32,
    cpoint_simulation_influence: Option<Curve<f32>>,
    random_width_percent: f32,
    eval_random_width_per_frame: bool,
    eval_uv_scroll_per_frame: bool,
    eval_cpoint_rotate_per_frame: bool,
    start_delay: f32,
    uv_offset: f32,
    animate_texture: bool,
    texture_anim_timer: f32,
    tex_anim_accum: f32,
    envelope_width_amt: f32,
    envelope_height_amt: f32,
    envelope_depth_amt: f32,
    color: Option<Curve<[f32; 4]>>,
    color_ramp_start: f32,
    color_range: f32,
    dynamic_color: Option<Curve<[f32; 4]>>,
    reset_dynamic_color_on_regen: bool,
    dyn_color_age: f32,
    hdr_boost: f32,
    additive: bool,
    linked_light: Option<Entity>,
    uv_scroll_rate: f32,
    material: Handle<StandardMaterial>,
    from_entity: Option<Entity>,
    to_entity: Option<Entity>,
    from_pos: Vec3,
    to_pos: Vec3,
}

/// A continuous particle emitter driven by `.EmitFrequency`.
#[derive(Component)]
pub struct FxContinuousEmitter {
    caster_id: EntityId,
    caster_entity: Option<Entity>,
    ability: AbilityId,
    is_channel: bool,
    age: f32,
    duration: f32,
    interval: f32,
    accum: f32,
    emitter: ResolvedEmitter,
    follow: Option<Entity>,
    chase_target: Option<Entity>,
    link_children: bool,
    tint: [f32; 3],
    base_pos: Vec3,
    last_origin: Option<Vec3>,
    ground_y: f32,
    body_rot: Quat,
    offset_vec: Vec3,
    texture: Handle<Image>,
    death_tex: Option<Handle<Image>>,
    gpu_mask_tex: Option<Handle<Image>>,
    batched_style: Option<Arc<BatchedParticleStyle>>,
    quad: Handle<Mesh>,
    emitted_total: u32,
    seq: u32,
}

/// Shared curves and rendering flags for a group of pooled billboard particles.
/// Stored in an [`Arc`] so continuous and burst emitters never clone curve
/// vectors per particle.
struct BatchedParticleStyle {
    size: Curve<f32>,
    x_scale: Curve<f32>,
    y_scale: Curve<f32>,
    emitter_scale: [f32; 2],
    color: Curve<[f32; 4]>,
    animated_tint: Option<Curve<[f32; 4]>>,
    tint: [f32; 3],
    bloom_boost: f32,
    motion: Option<Curve<[f32; 3]>>,
    alpha_test_ref: Option<Curve<f32>>,
    alpha_threshold_range: f32,
    alpha_ref_uses_emitter_lifespan: bool,
    grid: [u32; 2],
    texture_number: u32,
    frame_move_dir: i8,
    anim_speed: f32,
    additive: bool,
    src_one: bool,
    min_camera_dist: f32,
    max_camera_dist: f32,
    alpha_falloff: f32,
    far_alpha_falloff: f32,
    buoyancy_curve: Curve<f32>,
    drag_curve: Curve<f32>,
    trajectory_curve: Option<Curve<[f32; 3]>>,
    sort: bool,
    min_emit_alpha: f32,
    max_emit_alpha: f32,
    color_influence: f32,
    attractor_strength: f32,
    collide_with_attractor: bool,
    wind_multiplier: f32,
    lie_flat: bool,
    lock_rotation: bool,
    link_to_camera: bool,
    resize_each_update: bool,
    scale_each_update: bool,
    distance_scale_adj: f32,
    scale_clamp_distance: f32,
    orientation: OrientationAxis,
    align_to_trajectory: bool,
    u_pivot: f32,
    v_pivot: f32,
    collision_response: CollisionResponse,
}

impl BatchedParticleStyle {
    fn from_emitter(e: &ResolvedEmitter, tint: [f32; 3], body_scale: Vec3) -> Self {
        Self {
            size: e.size.clone(),
            x_scale: e.x_scale.clone(),
            y_scale: e.y_scale.clone(),
            emitter_scale: [e.scale[0] * body_scale.x, e.scale[1] * body_scale.y],
            color: e.color.clone(),
            animated_tint: e.animated_tint.clone(),
            tint,
            bloom_boost: e.bloom_boost,
            motion: e.motion.clone(),
            alpha_test_ref: e.alpha_test_ref.clone(),
            alpha_threshold_range: e.alpha_threshold_range,
            alpha_ref_uses_emitter_lifespan: e.alpha_ref_uses_emitter_lifespan,
            grid: e.grid,
            texture_number: e.texture_number,
            frame_move_dir: e.frame_move_dir,
            anim_speed: e.anim_speed,
            additive: e.additive,
            src_one: e.src_one,
            min_camera_dist: e.min_camera_dist,
            max_camera_dist: e.max_camera_dist,
            alpha_falloff: e.alpha_falloff,
            far_alpha_falloff: e.far_alpha_falloff,
            buoyancy_curve: e.buoyancy_curve.clone(),
            drag_curve: e.drag_curve.clone(),
            trajectory_curve: e.trajectory_curve.clone(),
            sort: e.sort || e.slow_z_sort || e.is_sortable,
            min_emit_alpha: e.min_emit_alpha,
            max_emit_alpha: e.max_emit_alpha,
            color_influence: e.color_influence,
            attractor_strength: e.attractor_strength,
            collide_with_attractor: e.collide_with_attractor,
            wind_multiplier: e.wind_multiplier,
            lie_flat: e.lie_flat,
            lock_rotation: e.lock_rotation,
            link_to_camera: e.link_to_camera,
            resize_each_update: e.resize_each_update,
            scale_each_update: e.scale_each_update,
            distance_scale_adj: e.distance_scale_adj,
            scale_clamp_distance: e.scale_clamp_distance,
            orientation: e.orientation,
            align_to_trajectory: e.align_to_trajectory,
            u_pivot: e.u_pivot_offset,
            v_pivot: e.v_pivot_offset,
            collision_response: e.collision_response,
        }
    }
}

struct BatchedParticle {
    style: Arc<BatchedParticleStyle>,
    pos: Vec3,
    rot: Quat,
    scale: Vec2,
    age: f32,
    lifespan: f32,
    emitter_age: f32,
    emitter_duration: f32,
    velocity: Vec3,
    buoyancy_vel: f32,
    init_size: f32,
    init_x_scale: f32,
    init_y_scale: f32,
    attractor_pos: Vec3,
    chase_target: Option<Entity>,
    follow: Option<Entity>,
    follow_offset: Vec3,
    follow_disp: Vec3,
    base_rot: Quat,
    rot_2d: f32,
    delta_rot_2d: f32,
    pivot_applied: Vec3,
    start_frame: f32,
    ground_y: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ParticleBatchKey {
    texture: AssetId<Image>,
    additive: bool,
    cull_back: bool,
    fog_enabled: bool,
    depth_bias_bits: u32,
    hue_hash: u64,
    lit_bits: u32,
}

struct ParticleBatch {
    entity: Entity,
    mesh: Handle<Mesh>,
    _texture: Handle<Image>,
    was_visible: bool,
    last_vert_count: usize,
    particles: Vec<BatchedParticle>,
}

/// Pooled dynamic billboard batcher that collapses unlit combat particles
/// sharing the same texture and blend state into one draw call per batch.
#[derive(Resource, Default)]
pub struct FxParticleBatches {
    batches: HashMap<ParticleBatchKey, ParticleBatch>,
}

impl FxParticleBatches {
    pub fn active_count(&self) -> usize {
        self.batches.values().map(|b| b.particles.len()).sum()
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        texture: &Handle<Image>,
        additive: bool,
        cull_back: bool,
        fog_enabled: bool,
        depth_bias: f32,
        hue_stops: Option<(Vec4, Vec4, Vec4)>,
        lit_intensity: f32,
        particle: BatchedParticle,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        soft_materials: &mut Assets<SoftParticleMaterial>,
    ) {
        let hue_hash = hue_stops.map_or(0u64, |(h0, h1, h2)| {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for f in [
                h0.x, h0.y, h0.z, h0.w, h1.x, h1.y, h1.z, h1.w, h2.x, h2.y, h2.z, h2.w,
            ] {
                h ^= f.to_bits() as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h
        });
        let key = ParticleBatchKey {
            texture: texture.id(),
            additive,
            cull_back,
            fog_enabled,
            depth_bias_bits: depth_bias.to_bits(),
            hue_hash,
            lit_bits: lit_intensity.to_bits(),
        };
        let (use_hue_ramp, hue0, hue1, hue2) = match hue_stops {
            Some((h0, h1, h2)) => (1u32, h0, h1, h2),
            None => (
                0u32,
                Vec4::new(0.0, 0.0, 0.0, 0.0),
                Vec4::new(0.5, 0.5, 0.5, 0.5),
                Vec4::new(1.0, 1.0, 1.0, 1.0),
            ),
        };
        let batch = self.batches.entry(key).or_insert_with(|| {
            let mut mesh = Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::MAIN_WORLD
                    | bevy::asset::RenderAssetUsages::RENDER_WORLD,
            );
            // Seed with one degenerate triangle so Bevy's MeshAllocator never sees a 0-byte slab.
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 3]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; 3]);
            mesh.insert_indices(bevy::mesh::Indices::U32(vec![0, 0, 0]));
            let mesh_handle = meshes.add(mesh);
            let mat_handle = soft_materials.add(SoftParticleMaterial {
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    base_color_texture: Some(texture.clone()),
                    emissive: LinearRgba::BLACK,
                    unlit: true,
                    fog_enabled,
                    alpha_mode: if additive {
                        AlphaMode::Add
                    } else {
                        AlphaMode::Blend
                    },
                    depth_bias,
                    cull_mode: if cull_back {
                        Some(bevy::render::render_resource::Face::Back)
                    } else {
                        None
                    },
                    ..default()
                },
                extension: SoftParticleExt {
                    max_depth: 0.0,
                    is_additive: u32::from(additive),
                    sharpness: 1.0,
                    blur_factor: 0.0,
                    normal_curvature: 0.0,
                    reflect_strength: 0.0,
                    has_mask: 0,
                    tex2_atlassed: 0,
                    mask_uv_scale: Vec2::ONE,
                    mask_uv_offset: Vec2::ZERO,
                    hue0,
                    hue1,
                    hue2,
                    use_hue_ramp,
                    bloom_gain: 1.0,
                    erode_threshold: 0.0,
                    lit_intensity,
                    mask_texture: None,
                },
            });
            let entity = commands
                .spawn((
                    Mesh3d(mesh_handle.clone()),
                    MeshMaterial3d(mat_handle),
                    Transform::IDENTITY,
                    Visibility::Visible,
                    NotShadowCaster,
                    bevy::camera::visibility::NoFrustumCulling,
                ))
                .id();
            ParticleBatch {
                entity,
                mesh: mesh_handle,
                _texture: texture.clone(),
                was_visible: true,
                last_vert_count: 3,
                particles: Vec::with_capacity(32),
            }
        });
        batch.particles.push(particle);
    }
}

/// A periodic nested `.fxspec` spawner (e.g. Force Storm sky-to-ground lightning
/// strikes or Mortar Volley shells distributed across an AoE radius).
#[derive(Component)]
pub struct FxSubSpawner {
    caster_id: EntityId,
    target: Option<EntityId>,
    ability: AbilityId,
    is_channel: bool,
    age: f32,
    duration: f32,
    interval: f32,
    accum: f32,
    center: Vec3,
    radius: [f32; 3],
    sub_fx: Arc<ResolvedFx>,
    seq: u32,
}

/// An active ribbon trail following a weapon blade over an attack swing.
#[derive(Component)]
pub struct FxTrail {
    age: f32,
    max_duration: f32,
    min_duration: f32,
    decay: f32,
    add_rate: f32,
    add_accum: f32,
    width: f32,
    secondary_width: f32,
    caster: Entity,
    follow: Entity,
    is_blade: bool,
    head_color: [f32; 4],
    tail_color: [f32; 4],
    texture: Option<Handle<Image>>,
    samples: Vec<(Vec3, Vec3, f32)>,
    secondary_samples: Vec<(Vec3, Vec3, f32)>,
}

/// Maps an RGB weapon crystal colour to the nearest SWTOR `.Texture_<Color>` bucket.
fn classify_weapon_color(rgb: [f32; 3]) -> &'static str {
    const PALETTE: [(&str, [f32; 3]); 7] = [
        ("red", [1.0, 0.1, 0.1]),
        ("orange", [1.0, 0.5, 0.05]),
        ("yellow", [1.0, 0.95, 0.1]),
        ("green", [0.1, 1.0, 0.15]),
        ("blue", [0.1, 0.4, 1.0]),
        ("purple", [0.65, 0.15, 1.0]),
        ("white", [0.95, 0.95, 0.95]),
    ];
    let mut best = "white";
    let mut best_d2 = f32::MAX;
    for (name, p) in PALETTE {
        let dr = rgb[0] - p[0];
        let dg = rgb[1] - p[1];
        let db = rgb[2] - p[2];
        let d2 = dr * dr + dg * dg + db * db;
        if d2 < best_d2 {
            best_d2 = d2;
            best = name;
        }
    }
    best
}

/// Selects the emitter's texture and RGB tint for `.SpecifyTexturePerWeaponColor`
/// and `.UseWeaponColor` / `.WeaponColor_*`.
fn resolve_emitter_texture_and_tint<'a>(
    e: &'a ResolvedEmitter,
    blade_rgb: Option<[f32; 3]>,
) -> (Option<&'a str>, [f32; 3]) {
    let bucket = blade_rgb.map(classify_weapon_color);
    let mut matched_per_color_tex = false;
    let tex_path = if !e.weapon_color_textures.is_empty() {
        let picked = bucket
            .and_then(|b| e.weapon_color_textures.iter().find(|(k, _)| k == b))
            .or_else(|| {
                e.weapon_color_textures
                    .iter()
                    .find(|(k, _)| k == "white" || k == "blue")
            })
            .or_else(|| e.weapon_color_textures.first())
            .map(|(_, p)| p.as_str());
        if picked.is_some() {
            matched_per_color_tex = true;
            picked
        } else {
            e.texture.as_deref()
        }
    } else {
        e.texture.as_deref()
    };
    let tint = if e.use_weapon_color {
        if let Some(b) = bucket
            && let Some((_, c)) = e.weapon_color_tints.iter().find(|(k, _)| k == b)
        {
            [c[0], c[1], c[2]]
        } else if matched_per_color_tex {
            [1.0, 1.0, 1.0]
        } else {
            blade_rgb.unwrap_or([1.0, 1.0, 1.0])
        }
    } else {
        [1.0, 1.0, 1.0]
    };
    (tex_path, tint)
}

fn is_weapon_bone(bone: &str) -> bool {
    let lower = bone.to_ascii_lowercase();
    lower.starts_with("fx_saber")
        || lower == "fx_muzzle"
        || lower == "rightweapon"
        || lower == "leftweapon"
}

fn is_ground_bone(bone: &str) -> bool {
    let lower = bone.to_ascii_lowercase();
    lower.contains("ground") || lower == "fxroot" || lower == "root"
}

/// Maps HeroEngine/SWTOR `.fxspec` bone aliases (including comma-separated
/// fallback lists like `"vfx_chest,root"`) to the bones actually present in
/// humanoid skeletons (`bmanew_skeleton.gr2`), avoiding stomach fallbacks.
fn bone_candidates(bone: &str) -> Vec<&str> {
    crate::fx_eval::resolve_bone_candidates(bone)
}

fn find_attach(
    target: AttachTarget,
    bone: &str,
    caster: EntityId,
    target_id: Option<EntityId>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) -> Option<(Vec3, Option<Entity>, Entity, Quat)> {
    let want = match target {
        AttachTarget::Caster => caster,
        AttachTarget::Target => match target_id {
            Some(id) => id,
            None if is_weapon_bone(bone) => caster,
            None => {
                // Untargeted ground AoE fallback: place 6m ahead of the caster.
                let (caster_ent, _, _, root_xf) =
                    bodies.iter().find(|(_, b, _, _)| b.0 == caster)?;
                let (_, body_rot, root_pos) = root_xf.to_scale_rotation_translation();
                let forward = (body_rot * Vec3::Z).normalize_or_zero();
                return Some((root_pos + forward * 6.0, None, caster_ent, body_rot));
            }
        },
    };
    let (body_entity, _, skinned, root_xf) = bodies.iter().find(|(_, b, _, _)| b.0 == want)?;
    let (_, body_rot, root_pos) = root_xf.to_scale_rotation_translation();
    if is_ground_bone(bone) {
        return Some((root_pos, None, body_entity, body_rot));
    }
    if bone.trim().is_empty() {
        if let Some(skinned) = skinned {
            for candidate in ["vfx_aim01", "vfx_chest", "Chest", "Bip01"] {
                if let Some(idx) = skinned
                    .set
                    .skeleton
                    .skeleton
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(candidate))
                    && let Some(&joint_entity) = skinned.joints.get(idx)
                    && let Ok(xf) = places.get(joint_entity)
                {
                    let (_, _, mut pos) = xf.to_scale_rotation_translation();
                    if (pos.y - root_pos.y).abs() < 0.15 {
                        pos.y += 1.05;
                    }
                    return Some((pos, Some(joint_entity), body_entity, body_rot));
                }
            }
        }
        return Some((root_pos + Vec3::Y * 1.1, None, body_entity, body_rot));
    }
    if let Some(skinned) = skinned {
        let bone_lower = bone.to_ascii_lowercase();
        if (bone_lower.starts_with("fx_muzzle") || bone_lower.starts_with("fx_scope"))
            && let Some(muzzle) = skinned.muzzle
            && let Ok(xf) = places.get(muzzle)
        {
            let (_, r, p) = xf.to_scale_rotation_translation();
            return Some((p, Some(muzzle), body_entity, r));
        }
        for candidate in bone_candidates(bone) {
            if let Some(idx) = skinned
                .set
                .skeleton
                .skeleton
                .iter()
                .position(|b| b.name.eq_ignore_ascii_case(candidate))
                && let Some(&joint_entity) = skinned.joints.get(idx)
                && let Ok(xf) = places.get(joint_entity)
            {
                let (_, jrot, mut pos) = xf.to_scale_rotation_translation();
                if (pos.y - root_pos.y).abs() < 0.15 && candidate.eq_ignore_ascii_case("bip01") {
                    pos.y += 1.05;
                }
                let attach_rot = if is_weapon_bone(bone) || is_weapon_bone(candidate) {
                    jrot
                } else {
                    body_rot
                };
                return Some((pos, Some(joint_entity), body_entity, attach_rot));
            }
        }
    }
    Some((root_pos + Vec3::Y * 1.1, None, body_entity, body_rot))
}

fn fx_hash_f32(seed: u32, salt: u32) -> f32 {
    let mut x = seed ^ salt.wrapping_mul(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / ((1u32 << 24) as f32)
}

fn shape_offset_and_vel(
    shape: EmitterShape,
    radius: [f32; 3],
    shell_thickness: f32,
    spray_angle: f32,
    speed: f32,
    i: u32,
    count: u32,
) -> (Vec3, Vec3) {
    crate::fx_eval::eval_emitter_shape(
        shape,
        radius,
        shell_thickness,
        spray_angle,
        speed,
        count.wrapping_mul(31) ^ i,
        i,
    )
}

fn trigger_matches(
    trigger: FxTrigger,
    target_name: &str,
    owner_name: &str,
    event: &FxEvent,
    master_name: &str,
    group_names: &HashSet<String>,
    want_tick: u32,
) -> bool {
    match (trigger, event) {
        (FxTrigger::Never, _) => false,
        (FxTrigger::OnFxStart, FxEvent::FxStart) => {
            let t = target_name.trim();
            if t.is_empty() {
                owner_name.is_empty()
                    || owner_name.eq_ignore_ascii_case("root")
                    || owner_name.eq_ignore_ascii_case("main")
                    || (!master_name.is_empty() && owner_name.eq_ignore_ascii_case(master_name))
                    || !group_names.contains(&owner_name.to_ascii_lowercase())
            } else {
                (!master_name.is_empty() && t.eq_ignore_ascii_case(master_name))
                    || (master_name.is_empty()
                        && (t.eq_ignore_ascii_case("root")
                            || t.eq_ignore_ascii_case("main")
                            || t.eq_ignore_ascii_case("master")))
            }
        }
        (FxTrigger::OnFxStart, FxEvent::Started(src)) => {
            let t = target_name.trim();
            if t.is_empty() {
                !owner_name.is_empty() && src.eq_ignore_ascii_case(owner_name)
            } else {
                src.eq_ignore_ascii_case(t)
            }
        }
        (FxTrigger::OnTargetComplete, FxEvent::TargetComplete(src) | FxEvent::ProjectileNear(src)) => {
            let t = target_name.trim();
            if t.is_empty() {
                (!owner_name.is_empty() && src.eq_ignore_ascii_case(owner_name))
                    || (!master_name.is_empty() && src.eq_ignore_ascii_case(master_name))
            } else {
                src.eq_ignore_ascii_case(t)
            }
        }
        (FxTrigger::OnFxStop, FxEvent::Stopped(src)) => {
            let t = target_name.trim();
            if t.is_empty() {
                (!owner_name.is_empty() && src.eq_ignore_ascii_case(owner_name))
                    || (!master_name.is_empty() && src.eq_ignore_ascii_case(master_name))
            } else {
                src.eq_ignore_ascii_case(t)
            }
        }
        (FxTrigger::OnFxTimeout, FxEvent::TimedOut(src))
        | (FxTrigger::OnExpire, FxEvent::Expired(src))
        | (FxTrigger::OnTransformStart, FxEvent::TransformStart(src))
        | (FxTrigger::OnTransformStop, FxEvent::TransformStop(src))
        | (FxTrigger::OnTransformReverse, FxEvent::TransformReverse(src))
        | (FxTrigger::OnTransformRepeat, FxEvent::TransformRepeat(src))
        | (FxTrigger::OnTransformArcApex, FxEvent::TransformArcApex(src))
        | (FxTrigger::OnModelFaderRepeat, FxEvent::ModelFaderRepeat(src))
        | (FxTrigger::OnModelFaderReverse, FxEvent::ModelFaderReverse(src)) => {
            let t = target_name.trim();
            if t.is_empty() {
                (!owner_name.is_empty() && src.eq_ignore_ascii_case(owner_name))
                    || (!master_name.is_empty() && src.eq_ignore_ascii_case(master_name))
            } else {
                src.eq_ignore_ascii_case(t)
            }
        }
        (FxTrigger::OnFxTick, FxEvent::Tick(n)) => want_tick == 0 || *n == want_tick,
        _ => false,
    }
}

/// Computes random-debris group picks so groups with >= 4 models stacked on the
/// same attach node (e.g. `g_DebrisChunk`) pick one model per cast instead of all.
fn build_debris_picks(spec: &ResolvedFx, seed: u32) -> HashMap<(String, String), usize> {
    let mut buckets: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (idx, m) in spec.models.iter().enumerate() {
        let Some(attach_node) = m.attach_to_node.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        let key = (
            m.owner_name.to_ascii_lowercase(),
            attach_node.to_ascii_lowercase(),
        );
        buckets.entry(key).or_default().push(idx);
    }
    let mut picks = HashMap::new();
    for (key, indices) in buckets {
        if indices.len() >= 4 {
            let chosen = indices[(seed as usize) % indices.len()];
            picks.insert(key, chosen);
        }
    }
    picks
}

/// Spawns queued ability visual effects as live [`FxInstance`] node graphs,
/// and cancels active channeled FX when `FxStops` receives a break or death.
pub fn spawn_fx(
    mut commands: Commands,
    mut cues: ResMut<FxCues>,
    mut stops: ResMut<FxStops>,
    mut shake: ResMut<FxCameraShake>,
    mut sound_queue: ResMut<FxSoundQueue>,
    mut instances: Query<(Entity, &mut FxInstance)>,
    beams: Query<(Entity, &FxBeam)>,
    cont_emitters: Query<(Entity, &FxContinuousEmitter)>,
    sub_spawners: Query<(Entity, &FxSubSpawner)>,
) {
    if !stops.0.is_empty() {
        for (caster, ability) in stops.0.drain(..) {
            for (ent, mut inst) in &mut instances {
                if inst.owner_caster == caster
                    && inst.channel.is_some()
                    && ability.is_none_or(|a| a == inst.ability)
                {
                    if inst.sounds_fired {
                        for snd in &inst.spec.sounds {
                            if !snd.audio_stop_event.is_empty() {
                                sound_queue.0.push(AttenuatedSoundEvent {
                                    start_event: String::new(),
                                    stop_event: snd.audio_stop_event.clone(),
                                    gain: 0.0,
                                    fade_in: 0.0,
                                    fade_out: snd.fade_out_length,
                                });
                            }
                        }
                    }
                    for child in inst.owned.drain(..) {
                        commands.entity(child).try_despawn();
                    }
                    commands.entity(ent).try_despawn();
                }
            }
            for (ent, beam) in &beams {
                if beam.caster_id == caster
                    && beam.is_channel
                    && ability.is_none_or(|a| a == beam.ability)
                {
                    commands.entity(ent).try_despawn();
                }
            }
            for (ent, ce) in &cont_emitters {
                if ce.caster_id == caster
                    && ce.is_channel
                    && ability.is_none_or(|a| a == ce.ability)
                {
                    commands.entity(ent).try_despawn();
                }
            }
            for (ent, sp) in &sub_spawners {
                if sp.caster_id == caster
                    && sp.is_channel
                    && ability.is_none_or(|a| a == sp.ability)
                {
                    commands.entity(ent).try_despawn();
                }
            }
        }
    }
    if cues.0.is_empty() {
        return;
    }
    for cue in cues.0.drain(..) {
        let specs = ability_fx(cue.ability, cue.on_hit);
        if specs.is_empty() {
            continue;
        }
        let channel = ability_channel(cue.ability);
        let cast_dur = ability_cast(cue.ability);
        let buff_dur = ability_buff(cue.ability);
        let cancellable_channel = channel.or_else(|| {
            if !cue.on_hit {
                cast_dur.map(|d| (d, d))
            } else {
                None
            }
        });
        for spec in specs {
            let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            // If the epp script used `ROLL` on `varTargetBone`, pick a weighted
            // bone per cast so multi-hit/barrage abilities distribute impacts.
            let target_bone_override = if !spec.rolled_target_bones.is_empty() {
                let total_w: i64 = spec
                    .rolled_target_bones
                    .iter()
                    .map(|(_, w)| (*w).max(1))
                    .sum();
                let pick_w = (seed as i64) % total_w.max(1);
                let mut acc = 0i64;
                let mut chosen = spec.rolled_target_bones[0].0.as_str();
                for (bone, w) in &spec.rolled_target_bones {
                    acc += (*w).max(1);
                    if pick_w < acc {
                        chosen = bone.as_str();
                        break;
                    }
                }
                Some(chosen.to_string())
            } else {
                None
            };
            for &(mag, dur) in &spec.camera_shakes {
                shake.active.push(ActiveShake {
                    age: 0.0,
                    duration: dur.clamp(0.05, 2.5),
                    magnitude: mag.clamp(0.05, 5.0),
                    seed: (seed as f32) * 1.73,
                });
            }
            let start_delay = spec.instance_start_delay.max(0.0);
            let run_time = if let Some((chan_dur, chan_int)) = channel {
                if cue.on_hit {
                    chan_int.max(spec.master_timeout).clamp(0.4, 6.0)
                } else if spec.master_timeout <= 0.0 {
                    chan_dur.clamp(0.5, 16.0)
                } else {
                    spec.master_timeout.clamp(0.5, 6.0)
                }
            } else if !cue.on_hit
                && let Some(cd) = cast_dur
                && spec.master_timeout <= 0.0
            {
                cd.clamp(0.3, 6.0)
            } else if let Some(bd) = buff_dur
                && spec.master_timeout <= 0.0
            {
                bd.clamp(0.5, 12.0)
            } else if spec.master_timeout > 0.0 {
                spec.master_timeout.clamp(0.5, 6.0)
            } else if spec.is_looping {
                spec.stop_after.unwrap_or(10.0).clamp(0.5, 16.0)
            } else {
                4.0
            };
            let mut max_age = start_delay + run_time;
            if let Some(stop_after) = spec.stop_after {
                max_age = max_age.min(stop_after.max(start_delay + 0.05));
            }
            let debris_picks = build_debris_picks(&spec, seed);
            let mut initial_events = Vec::new();
            let started = start_delay <= 0.0;
            if started {
                initial_events.push(FxEvent::FxStart);
                if !spec.master_name.is_empty() {
                    initial_events.push(FxEvent::Started(spec.master_name.clone()));
                }
            }
            let fx_caster = match spec.caster_override {
                Some(AttachTarget::Target) => cue.target.unwrap_or(cue.caster),
                _ => cue.caster,
            };
            let fx_target = match spec.target_override {
                Some(AttachTarget::Caster) => Some(cue.caster),
                Some(AttachTarget::Target) => cue.target,
                None => cue.target,
            };
            let group_names = build_group_names(&spec);
            commands.spawn(FxInstance {
                spec,
                owner_caster: cue.caster,
                caster: fx_caster,
                target: fx_target,
                ability: cue.ability,
                on_hit: cue.on_hit,
                channel: cancellable_channel,
                anchor_override: None,
                ground_pos: cue.ground_pos,
                age: 0.0,
                tick_accum: 0.0,
                tick_count: 0,
                oneshot_fired: false,
                sounds_fired: false,
                start_delay,
                started,
                implicit_applied: false,
                stopping: false,
                max_age,
                target_bone_override,
                nodes: HashMap::new(),
                node_world: HashMap::new(),
                node_materials: HashMap::new(),
                fired: HashSet::new(),
                group_names,
                events: initial_events,
                group_timeouts: Vec::new(),
                node_timeouts: Vec::new(),
                pending: Vec::new(),
                movers: Vec::new(),
                facing_dummies: Vec::new(),
                transformers: Vec::new(),
                arcs: Vec::new(),
                faders: Vec::new(),
                owned: Vec::new(),
                debris_picks,
            });
        }
    }
}

fn try_add_child(commands: &mut Commands, parent: Entity, child: Entity) {
    commands.queue(move |world: &mut World| {
        if world.get_entity(parent).is_ok() && world.get_entity(child).is_ok() {
            world.entity_mut(parent).add_child(child);
        }
    });
}

fn is_stop_or_timeout(t: FxTrigger) -> bool {
    matches!(t, FxTrigger::OnFxStop | FxTrigger::OnFxTimeout)
}

fn has_unfired_stop_or_timeout(spec: &ResolvedFx, fired: &HashSet<(u8, u16)>) -> bool {
    spec.groups
        .iter()
        .enumerate()
        .any(|(i, g)| is_stop_or_timeout(g.when_to_start) && !fired.contains(&(FIRED_GRP, i as u16)))
        || spec.dummies.iter().enumerate().any(|(i, d)| {
            is_stop_or_timeout(d.when_to_start) && !fired.contains(&(FIRED_DUM, i as u16))
        })
        || spec.models.iter().enumerate().any(|(i, m)| {
            is_stop_or_timeout(m.when_to_start) && !fired.contains(&(FIRED_MOD, i as u16))
        })
        || spec.emitters.iter().enumerate().any(|(i, e)| {
            is_stop_or_timeout(e.when_to_start) && !fired.contains(&(FIRED_EMT, i as u16))
        })
        || spec.projectors.iter().enumerate().any(|(i, p)| {
            is_stop_or_timeout(p.when_to_start) && !fired.contains(&(FIRED_PRJ, i as u16))
        })
        || spec.lights.iter().enumerate().any(|(i, l)| {
            is_stop_or_timeout(l.when_to_start) && !fired.contains(&(FIRED_LGT, i as u16))
        })
        || spec.lightning.iter().enumerate().any(|(i, ln)| {
            is_stop_or_timeout(ln.when_to_start) && !fired.contains(&(FIRED_ZAP, i as u16))
        })
        || spec.sub_spawners.iter().enumerate().any(|(i, s)| {
            is_stop_or_timeout(s.when_to_start) && !fired.contains(&(FIRED_SUB, i as u16))
        })
}

/// Steps all active [`FxInstance`] node graphs (events, dummies, movers,
/// attachers, transformers, arcs, faders, models, projectors, emitters, lights,
/// and lightning).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn step_fx_instances(
    mut commands: Commands,
    time: Res<Time>,
    (install, lighting_tune, walk, game): (
        Option<Res<SharedInstall>>,
        Option<Res<viewer::tune::Tuned<viewer::tune::Lighting>>>,
        Option<Res<Walk>>,
        Option<Res<Game>>,
    ),
    (mut cache, mut particle_batches, mut budget, mut oracle, mut blaster_sys): (
        ResMut<FxTextureCache>,
        ResMut<FxParticleBatches>,
        ResMut<crate::fx_budget::FxRelevanceBudget>,
        ResMut<crate::projectile_oracle::ProjectileOracle>,
        ResMut<crate::blaster::BlasterBatchSystem>,
    ),
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    (mut soft_materials, mut decal_materials): (
        ResMut<Assets<SoftParticleMaterial>>,
        ResMut<Assets<ProjectorDecalMaterial>>,
    ),
    mut sound_queue: ResMut<FxSoundQueue>,
    mut images: ResMut<Assets<Image>>,
    cameras: Query<(&GlobalTransform, Option<&Projection>), With<Camera3d>>,
    bodies: Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: Query<&GlobalTransform>,
    children: Query<&Children>,
    blades: Query<&crate::driven::SaberBlade>,
    mut node_transforms: Query<&mut Transform, With<FxNode>>,
    mut instances: Query<(Entity, &mut FxInstance)>,
) {
    let dt = time.delta_secs();
    let (cam_pos, cam_fov) = cameras
        .iter()
        .next()
        .map(|(xf, proj)| {
            let fov = match proj {
                Some(Projection::Perspective(p)) => p.fov,
                _ => std::f32::consts::FRAC_PI_3,
            };
            (Some(xf.translation()), fov)
        })
        .unwrap_or((None, std::f32::consts::FRAC_PI_3));
    let active_fx_count = instances.iter().len();
    if let Some(g) = game.as_ref()
        && g.is_changed()
    {
        budget.set_tier(g.menu.gameplay.fx_quality.min(4));
        budget.set_fx_limit(g.menu.gameplay.fx_limit);
    }
    if let Some(lt) = lighting_tune.as_ref()
        && lt.is_changed()
    {
        budget.set_tier(lt.fx_relevance_tier.round().clamp(0.0, 4.0) as usize);
        budget.set_fx_limit(lt.fx_limit.round() as i32);
    }
    budget.update(
        active_fx_count,
        dt,
        cam_pos.unwrap_or(Vec3::ZERO),
        cam_fov,
    );
    // Step the transaction-keyed projectile oracle against live body positions.
    oracle.step(dt, |eid| {
        bodies
            .iter()
            .find(|(_, b, _, _)| b.0 == eid)
            .map(|(_, _, _, xf)| xf.translation() + Vec3::Y * 1.1)
    });
    let oracle_events = oracle.drain_events();
    if !oracle_events.is_empty() {
        for ev in &oracle_events {
            for (_, mut inst) in &mut instances {
                if inst.owner_caster == ev.caster && inst.ability == ev.ability {
                    match ev.kind {
                        crate::projectile_oracle::ProjectileTriggerKind::Collide => {
                            inst.events.push(FxEvent::TargetComplete(ev.projectile_name.clone()));
                        }
                        crate::projectile_oracle::ProjectileTriggerKind::Timeout => {
                            inst.events.push(FxEvent::TimedOut(ev.projectile_name.clone()));
                        }
                        crate::projectile_oracle::ProjectileTriggerKind::Near => {
                            inst.events.push(FxEvent::ProjectileNear(ev.projectile_name.clone()));
                        }
                    }
                }
            }
        }
    }
    let quad = cache.quad_mesh(&mut meshes);

    for (inst_entity, mut inst) in &mut instances {
        let prev_age = inst.age;
        inst.age += dt;
        // Fire mid-ability `epp` weapon draw/stow/toggle events at their scheduled delay.
        for &(wkind, delay) in &inst.spec.weapon_events {
            if prev_age <= delay && inst.age > delay {
                if let Some((caster_ent, _, _, _)) =
                    bodies.iter().find(|(_, b, _, _)| b.0 == inst.caster)
                {
                    commands.queue(move |world: &mut World| {
                        use fmt_swtor::gom::epp::{
                            DRAW_WEAPON, POP_WEAPON_IN, POP_WEAPON_OUT, STOW_WEAPON,
                            TURN_WEAPON_OFF, TURN_WEAPON_ON,
                        };
                        let draw = matches!(wkind, DRAW_WEAPON | TURN_WEAPON_ON | POP_WEAPON_OUT);
                        let stow = matches!(wkind, STOW_WEAPON | TURN_WEAPON_OFF | POP_WEAPON_IN);
                        if let Some(mut sb) = world.get_mut::<SkinnedBody>(caster_ent) {
                            if draw {
                                sb.weapon_drawn = true;
                                sb.stowed = false;
                            } else if stow {
                                sb.weapon_drawn = false;
                                sb.stowed = true;
                            }
                        }
                    });
                }
            }
        }
        // Fire mid-ability combat grunt / bark voice cues into `FxSoundQueue`.
        for (vc_evt, delay) in &inst.spec.voice_cues {
            if prev_age <= *delay && inst.age > *delay {
                sound_queue.0.push(AttenuatedSoundEvent {
                    start_event: vc_evt.clone(),
                    stop_event: String::new(),
                    gain: 0.9,
                    fade_in: 0.0,
                    fade_out: 0.0,
                });
            }
        }
        if !inst.sounds_fired && !inst.spec.sounds.is_empty() {
            inst.sounds_fired = true;
            let src_pos = bodies
                .iter()
                .find(|(_, b, _, _)| b.0 == inst.caster)
                .map(|(_, _, _, xf)| xf.translation());
            for snd in &inst.spec.sounds {
                let mut gain = snd.volume.clamp(0.0, 2.0);
                if snd.is_3d
                    && !snd.listener.eq_ignore_ascii_case("CAMERA")
                    && let (Some(cp), Some(sp)) = (cam_pos, src_pos)
                {
                    let dist = cp.distance(sp);
                    let cut = if snd.cutoff_distance > 0.1 {
                        snd.cutoff_distance
                    } else if snd.max_distance > 0.1 {
                        snd.max_distance
                    } else {
                        60.0
                    };
                    if dist >= cut {
                        gain = 0.0;
                    } else if dist > snd.min_distance {
                        let span = (cut - snd.min_distance).max(1.0);
                        gain *= (1.0 - (dist - snd.min_distance) / span).clamp(0.0, 1.0);
                    }
                }
                if gain > 0.01 {
                    let size_mult = match snd.sound_size.trim().to_ascii_uppercase().as_str() {
                        "TINY" => 0.65,
                        "SMALL" => 0.85,
                        "LARGE" => 1.15,
                        "EXTRALARGE" | "MASSIVE" => 1.35,
                        _ => 1.0,
                    };
                    sound_queue.0.push(AttenuatedSoundEvent {
                        start_event: snd.audio_start_event.clone(),
                        stop_event: snd.audio_stop_event.clone(),
                        gain: (gain * size_mult).clamp(0.0, 2.0),
                        fade_in: snd.fade_in_length,
                        fade_out: snd.fade_out_length,
                    });
                }
            }
            if sound_queue.0.len() > 64 {
                let drain_n = sound_queue.0.len() - 64;
                sound_queue.0.drain(0..drain_n);
            }
        }
        if !inst.implicit_applied && !inst.spec.implicit_bindings.is_empty() {
            inst.implicit_applied = true;
            let live_dist = {
                let c_pos = bodies
                    .iter()
                    .find(|(_, b, _, _)| b.0 == inst.caster)
                    .map(|(_, _, _, xf)| xf.translation());
                let t_pos = inst.target.and_then(|tid| {
                    bodies
                        .iter()
                        .find(|(_, b, _, _)| b.0 == tid)
                        .map(|(_, _, _, xf)| xf.translation())
                });
                match (c_pos, t_pos) {
                    (Some(a), Some(b)) => Some(a.distance(b)),
                    _ => None,
                }
            };
            let live_travel = inst
                .spec
                .dynamic_travel_speed
                .filter(|&spd| spd > 0.01)
                .and_then(|spd| live_dist.map(|d| (d / spd).clamp(0.08, 2.0)))
                .or(inst.spec.fallback_travel_time);
            let live_range_he = live_dist.map(|d| d / 10.0);
            let live_color = bodies
                .iter()
                .find(|(_, b, _, _)| b.0 == inst.owner_caster)
                .and_then(|(body_ent, _, _, _)| {
                    children
                        .iter_descendants(body_ent)
                        .find_map(|c| blades.get(c).ok().map(|sb| classify_weapon_color(sb.color)))
                });
            let bindings = inst.spec.implicit_bindings.clone();
            let prev_delay = inst.spec.instance_start_delay;
            let prev_timeout = inst.spec.master_timeout;
            Arc::make_mut(&mut inst.spec).apply_implicit_bindings(
                &bindings,
                live_travel,
                live_range_he,
                live_color,
            );
            let new_delay = inst.spec.instance_start_delay.max(0.0);
            if (new_delay - prev_delay).abs() > 1e-4 {
                inst.start_delay = new_delay;
                if new_delay > inst.age {
                    inst.started = false;
                    inst.events.clear();
                }
            }
            if (inst.spec.master_timeout - prev_timeout).abs() > 1e-4
                && inst.spec.master_timeout > 0.0
            {
                let mut new_max = inst.start_delay + inst.spec.master_timeout.clamp(0.5, 6.0);
                if let Some(stop_after) = inst.spec.stop_after {
                    new_max = new_max.min(stop_after.max(inst.start_delay + 0.05));
                }
                inst.max_age = new_max;
            }
        }
        if !inst.started {
            if inst.age < inst.start_delay {
                continue;
            }
            inst.started = true;
            inst.events.push(FxEvent::FxStart);
            if !inst.spec.master_name.is_empty() {
                let master = inst.spec.master_name.clone();
                inst.events.push(FxEvent::Started(master));
            }
        }
        if inst.age >= inst.max_age {
            if !inst.stopping && has_unfired_stop_or_timeout(&inst.spec, &inst.fired) {
                inst.stopping = true;
                let master = inst.spec.master_name.clone();
                inst.events.push(FxEvent::TimedOut(master.clone()));
                inst.events.push(FxEvent::Stopped(master));
                inst.max_age = inst.age + 1.5;
            } else {
                if inst.sounds_fired {
                    for snd in &inst.spec.sounds {
                        if !snd.audio_stop_event.is_empty() {
                            sound_queue.0.push(AttenuatedSoundEvent {
                                start_event: String::new(),
                                stop_event: snd.audio_stop_event.clone(),
                                gain: 0.0,
                                fade_in: 0.0,
                                fade_out: snd.fade_out_length,
                            });
                        }
                    }
                }
                for e in inst.owned.drain(..) {
                    commands.entity(e).try_despawn();
                }
                commands.entity(inst_entity).try_despawn();
                continue;
            }
        }

        // Emit `ONFXTICK` events driven by `_fxMasterGroup` (`_fxTimerType`,
        // `_fxFireRate`, `_fxControlScript`) or active channel ticks.
        let ctrl = inst.spec.master_control_script.as_deref().unwrap_or("");
        let ctrl_rate = match ctrl {
            "LightsaberSparks" => Some(0.1),
            "Hatred" | "effFxControlScript" => Some(0.5),
            _ => None,
        };
        let authored_rate = if inst.spec.master_fire_rate > 0.0 {
            Some(inst.spec.master_fire_rate.clamp(0.08, 5.0))
        } else {
            ctrl_rate
        };
        match inst.spec.master_timer_type {
            FxTimerType::OneShot if inst.channel.is_none() => {
                if !inst.oneshot_fired
                    && let Some(rate) = authored_rate
                    && (inst.age - inst.start_delay) >= rate
                {
                    inst.oneshot_fired = true;
                    inst.tick_count = inst.tick_count.saturating_add(1);
                    let tc = inst.tick_count;
                    inst.events.push(FxEvent::Tick(tc));
                }
            }
            FxTimerType::Ticker => {
                let tick_period = authored_rate
                    .or_else(|| inst.channel.map(|(_, i)| i.clamp(0.25, 1.0)))
                    .unwrap_or(0.5);
                inst.tick_accum += dt;
                if inst.tick_accum >= tick_period {
                    inst.tick_accum -= tick_period;
                    inst.tick_count = inst.tick_count.saturating_add(1);
                    let tc = inst.tick_count;
                    inst.events.push(FxEvent::Tick(tc));
                }
            }
            _ => {
                if let Some(tick_period) = inst
                    .channel
                    .map(|(_, i)| i.clamp(0.25, 1.0))
                    .or(ctrl_rate)
                {
                    inst.tick_accum += dt;
                    if inst.tick_accum >= tick_period {
                        inst.tick_accum -= tick_period;
                        inst.tick_count = inst.tick_count.saturating_add(1);
                        let tc = inst.tick_count;
                        inst.events.push(FxEvent::Tick(tc));
                    }
                }
            }
        }

        // Check group timeouts.
        let now = inst.age;
        let mut timed_out = Vec::new();
        inst.group_timeouts.retain(|(gname, end_t)| {
            if now >= *end_t {
                timed_out.push(gname.clone());
                false
            } else {
                true
            }
        });
        for g in timed_out {
            inst.events.push(FxEvent::TimedOut(g.clone()));
            inst.events.push(FxEvent::Stopped(g));
        }

        // Check timed node expirations so chained `ONFXSTOP` / `ONFXTIMEOUT`
        // listeners fire when a model, projector, light, beam, or emitter ends.
        let mut nodes_ended = Vec::new();
        inst.node_timeouts.retain(|(nname, end_t)| {
            if now >= *end_t {
                nodes_ended.push(nname.clone());
                false
            } else {
                true
            }
        });
        for n in nodes_ended {
            inst.events.push(FxEvent::TimedOut(n.clone()));
            inst.events.push(FxEvent::Expired(n.clone()));
            inst.events.push(FxEvent::Stopped(n));
        }

        // Advance projectile movers (`_fxSpeed > 0`).
        let mut arrived = Vec::new();
        let mut mover_idx = 0;
        let caster_id = inst.caster;
        let target_id = inst.target;
        while mover_idx < inst.movers.len() {
            let m = &mut inst.movers[mover_idx];
            let dest = if let Some(ent) = m.cached_target
                && let Ok(xf) = places.get(ent)
            {
                xf.translation()
            } else if let Some((p, joint, body, _)) = find_attach(
                m.target_kind,
                &m.target_bone,
                caster_id,
                target_id,
                &bodies,
                &places,
            ) {
                m.cached_target = Some(joint.unwrap_or(body));
                p
            } else {
                m.cached_target = None;
                m.fallback_pos
            };

            let mut done = false;
            let mut arrived_rot = Quat::IDENTITY;
            if let Ok(mut tf) = node_transforms.get_mut(m.entity) {
                let res = crate::fx_eval::eval_mover_step(
                    tf.translation,
                    tf.rotation,
                    dest,
                    m.speed,
                    m.tolerance,
                    m.velocity_curve,
                    m.velocity_curve_radius,
                    m.move_speed,
                    m.move_mode_none,
                    m.max_drift_distance,
                    m.rotation_mode_none,
                    m.rotation_speed,
                    m.drift_min,
                    m.drift_max,
                    dt,
                );
                tf.translation = res.pos;
                tf.rotation = res.rot;
                if res.arrived {
                    arrived_rot = res.rot;
                    done = true;
                }
            } else {
                done = true;
            }
            if done {
                let removed = inst.movers.swap_remove(mover_idx);
                if !removed.name.is_empty() {
                    inst.node_world
                        .insert(removed.name.to_ascii_lowercase(), (dest, arrived_rot, true));
                }
                arrived.push(removed.name);
            } else {
                mover_idx += 1;
            }
        }
        for name in arrived {
            inst.events.push(FxEvent::TargetComplete(name));
        }

        // Keep stationary `_fxFacing=true` dummies (e.g. Telekinetic Throw `d_BaseLookAt`)
        // aimed toward their live target throughout channeled abilities.
        let facing_list = inst.facing_dummies.clone();
        for f_ent in facing_list {
            if let Ok(mut tf) = node_transforms.get_mut(f_ent) {
                let wp = tf.translation;
                tf.rotation = facing_toward_target(wp, &inst, &bodies, &places, tf.rotation);
            }
        }

        // Advance active `_fxTransformerList` animations on live node entities.
        let mut tr_ended: Vec<String> = Vec::new();
        let mut tr_events: Vec<FxEvent> = Vec::new();
        inst.transformers.retain_mut(|at| {
            let Ok(mut tf) = node_transforms.get_mut(at.entity) else {
                return false;
            };
            if !at.initialized {
                at.base_pos = tf.translation;
                at.base_rot = tf.rotation;
                at.base_scale = tf.scale;
                at.initialized = true;
            }
            at.age += dt;
            let res = crate::fx_eval::eval_transformer_step(
                at.age,
                at.last_cycle,
                at.tr.duration,
                at.tr.repeat_count,
                at.tr.reverse,
                at.tr.forward_curve,
                at.tr.reverse_curve,
                at.tr.pos_curves,
                at.tr.rev_pos_curves,
                at.tr.rot_curves,
                at.tr.rev_rot_curves,
                at.tr.scale_curves,
                at.tr.rev_scale_curves,
                at.base_pos,
                at.base_rot,
                at.base_scale,
                at.tr.ignore_position,
                at.tr.use_offset_position,
                at.tr.start_position,
                at.tr.target_position,
                at.tr.offset_position,
                at.tr.ignore_rotation,
                at.tr.use_offset_rotation,
                at.tr.start_rotation,
                at.tr.target_rotation,
                at.tr.offset_rotation,
                at.tr.ignore_scale,
                at.tr.use_offset_scale,
                at.tr.start_scale,
                at.tr.target_scale,
                at.tr.offset_scale,
            );
            if res.repeated {
                at.last_cycle = res.cycle_idx;
                if !at.tr.name.is_empty() {
                    tr_events.push(FxEvent::TransformRepeat(at.tr.name.clone()));
                    if res.reversed {
                        tr_events.push(FxEvent::TransformReverse(at.tr.name.clone()));
                    }
                }
            }
            if let Some(p) = res.pos {
                tf.translation = p;
            }
            if let Some(r) = res.rot {
                tf.rotation = r;
            }
            if let Some(s) = res.scale {
                tf.scale = s;
            }
            if res.finished && !at.tr.name.is_empty() {
                tr_ended.push(at.tr.name.clone());
            }
            !res.finished
        });
        inst.events.extend(tr_events);
        for name in tr_ended {
            inst.events.push(FxEvent::TransformStop(name.clone()));
            inst.events.push(FxEvent::TimedOut(name.clone()));
            inst.events.push(FxEvent::Stopped(name));
        }

        // Advance active `_fxTransformArcList` parabolic trajectories.
        let mut arcs_ended: Vec<(String, String)> = Vec::new();
        let mut arc_apex_events: Vec<String> = Vec::new();
        inst.arcs.retain_mut(|aa| {
            let Ok(mut tf) = node_transforms.get_mut(aa.entity) else {
                return false;
            };
            if !aa.initialized {
                aa.start_pos = tf.translation;
                aa.initialized = true;
            }
            aa.age += dt;
            let u = (aa.age / aa.arc.duration.max(0.01)).clamp(0.0, 1.0);
            if !aa.apex_fired && u >= 0.5 {
                aa.apex_fired = true;
                if !aa.arc.name.is_empty() {
                    arc_apex_events.push(aa.arc.name.clone());
                }
                if !aa.arc.asset_name.is_empty()
                    && !aa.arc.asset_name.eq_ignore_ascii_case(&aa.arc.name)
                {
                    arc_apex_events.push(aa.arc.asset_name.clone());
                }
            }
            let (arc_pos, tangent) =
                crate::fx_eval::eval_transform_arc(aa.start_pos, aa.end_pos, aa.arc.arc_size, u);
            tf.translation = arc_pos;
            if aa.arc.rotate_with_arc {
                let dir = tangent.normalize_or_zero();
                if dir.length_squared() > 1e-4 {
                    tf.look_to(-dir, Vec3::Y);
                }
            }
            if u >= 1.0 {
                arcs_ended.push((aa.arc.name.clone(), aa.arc.asset_name.clone()));
                false
            } else {
                true
            }
        });
        for name in arc_apex_events {
            inst.events.push(FxEvent::TransformArcApex(name));
        }
        for (arc_name, asset_name) in arcs_ended {
            if !asset_name.is_empty() {
                inst.events.push(FxEvent::TargetComplete(asset_name));
            }
            if !arc_name.is_empty() {
                inst.events.push(FxEvent::TransformStop(arc_name.clone()));
                inst.events.push(FxEvent::Stopped(arc_name));
            }
        }

        // Advance active `_fxModelFaderList` alpha fades.
        let mut fader_events: Vec<FxEvent> = Vec::new();
        inst.faders.retain_mut(|af| {
            af.age += dt;
            let res = crate::fx_eval::eval_model_fader_step(
                af.age,
                af.last_cycle,
                af.fader.duration,
                af.fader.repeat_count,
                af.fader.reverse,
                af.fader.curve,
                af.fader.reverse_curve,
                af.fader.start,
                af.fader.target,
            );
            if res.repeated {
                af.last_cycle = res.cycle_idx;
                if !af.fader.name.is_empty() {
                    fader_events.push(FxEvent::ModelFaderRepeat(af.fader.name.clone()));
                    if res.reversed {
                        fader_events.push(FxEvent::ModelFaderReverse(af.fader.name.clone()));
                    }
                }
            }
            if let Some(mut mat) = materials.get_mut(&af.material) {
                mat.base_color.set_alpha(res.alpha);
            }
            !res.finished
        });
        inst.events.extend(fader_events);

        // Drain events and schedule matching actions (bounded passes to handle chained starts).
        for _pass in 0..8 {
            let events: Vec<FxEvent> = inst.events.drain(..).collect();
            if events.is_empty() && inst.pending.iter().all(|p| p.fire_at > now) {
                break;
            }
            let spec = inst.spec.clone();
            let master_name = spec.master_name.as_str();
            let inst_ref = &mut *inst;
            let group_names = &inst_ref.group_names;
            for ev in &events {
                for (i, g) in spec.groups.iter().enumerate() {
                    let key = (FIRED_GRP, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            g.when_to_start,
                            &g.start_fx_name,
                            &g.owner_name,
                            ev,
                            master_name,
                            group_names,
                            g.start_tick,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + g.start_delay,
                            kind: ActionKind::StartGroup(i),
                        });
                    }
                    let stop_key = (FIRED_STOP_GRP, i as u16);
                    if g.when_to_stop != FxTrigger::Never
                        && !inst_ref.fired.contains(&stop_key)
                        && trigger_matches(
                            g.when_to_stop,
                            &g.stop_fx_name,
                            &g.owner_name,
                            ev,
                            master_name,
                            group_names,
                            g.stop_tick,
                        )
                    {
                        inst_ref.fired.insert(stop_key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + g.stop_delay,
                            kind: ActionKind::StopGroup(g.name.clone()),
                        });
                    }
                }
                for (i, d) in spec.dummies.iter().enumerate() {
                    let key = (FIRED_DUM, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            d.when_to_start,
                            &d.start_fx_name,
                            &d.owner_name,
                            ev,
                            master_name,
                            group_names,
                            d.start_tick,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + d.start_delay,
                            kind: ActionKind::StartDummy(i),
                        });
                    }
                    if d.when_to_stop != FxTrigger::Never
                        && trigger_matches(
                            d.when_to_stop,
                            &d.stop_fx_name,
                            &d.owner_name,
                            ev,
                            master_name,
                            group_names,
                            d.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + d.stop_delay,
                            kind: ActionKind::StopNode(d.name.clone()),
                        });
                    }
                }
                for (i, m) in spec.models.iter().enumerate() {
                    if !inst_ref.debris_picks.is_empty() {
                        let pick_key = (
                            m.owner_name.to_ascii_lowercase(),
                            m.attach_to_node
                                .as_deref()
                                .unwrap_or("")
                                .to_ascii_lowercase(),
                        );
                        if let Some(&chosen) = inst_ref.debris_picks.get(&pick_key)
                            && chosen != i
                        {
                            continue;
                        }
                    }
                    let key = (FIRED_MOD, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            m.when_to_start,
                            &m.start_fx_name,
                            &m.owner_name,
                            ev,
                            master_name,
                            group_names,
                            m.start_tick,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + m.start_delay,
                            kind: ActionKind::StartModel(i),
                        });
                    }
                    if m.when_to_stop != FxTrigger::Never
                        && trigger_matches(
                            m.when_to_stop,
                            &m.stop_fx_name,
                            &m.owner_name,
                            ev,
                            master_name,
                            group_names,
                            m.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + m.stop_delay,
                            kind: ActionKind::StopNode(m.name.clone()),
                        });
                    }
                }
                for (i, e) in spec.emitters.iter().enumerate() {
                    let key = (FIRED_EMT, i as u16);
                    let repeatable = e.when_to_start == FxTrigger::OnFxTick && e.start_tick == 0;
                    if (repeatable || !inst_ref.fired.contains(&key))
                        && trigger_matches(
                            e.when_to_start,
                            &e.start_fx_name,
                            &e.owner_name,
                            ev,
                            master_name,
                            group_names,
                            e.start_tick,
                        )
                    {
                        if !repeatable {
                            inst_ref.fired.insert(key);
                        }
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + e.start_delay,
                            kind: ActionKind::StartEmitter(i),
                        });
                    }
                    if e.when_to_stop != FxTrigger::Never
                        && !e.name.is_empty()
                        && trigger_matches(
                            e.when_to_stop,
                            &e.stop_fx_name,
                            &e.owner_name,
                            ev,
                            master_name,
                            group_names,
                            e.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + e.stop_delay,
                            kind: ActionKind::StopNode(e.name.clone()),
                        });
                    }
                }
                for (i, sp) in spec.sub_spawners.iter().enumerate() {
                    let key = (FIRED_SUB, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            sp.when_to_start,
                            &sp.start_fx_name,
                            &sp.owner_name,
                            ev,
                            master_name,
                            group_names,
                            sp.start_tick,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + sp.start_delay,
                            kind: ActionKind::StartSubFxSpawner(i),
                        });
                    }
                    if sp.when_to_stop != FxTrigger::Never
                        && !sp.name.is_empty()
                        && trigger_matches(
                            sp.when_to_stop,
                            &sp.stop_fx_name,
                            &sp.owner_name,
                            ev,
                            master_name,
                            group_names,
                            sp.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + sp.stop_delay,
                            kind: ActionKind::StopNode(sp.name.clone()),
                        });
                    }
                }
                for (i, p) in spec.projectors.iter().enumerate() {
                    let key = (FIRED_PRJ, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            p.when_to_start,
                            &p.start_fx_name,
                            &p.owner_name,
                            ev,
                            master_name,
                            group_names,
                            p.start_tick,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + p.start_delay,
                            kind: ActionKind::StartProjector(i),
                        });
                    }
                    if p.when_to_stop != FxTrigger::Never
                        && !p.name.is_empty()
                        && trigger_matches(
                            p.when_to_stop,
                            &p.stop_fx_name,
                            &p.owner_name,
                            ev,
                            master_name,
                            group_names,
                            p.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + p.stop_delay,
                            kind: ActionKind::StopNode(p.name.clone()),
                        });
                    }
                }
                for (i, l) in spec.lights.iter().enumerate() {
                    let key = (FIRED_LGT, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            l.when_to_start,
                            &l.start_fx_name,
                            &l.owner_name,
                            ev,
                            master_name,
                            group_names,
                            l.start_tick,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + l.start_delay,
                            kind: ActionKind::StartLight(i),
                        });
                    }
                    if l.when_to_stop != FxTrigger::Never
                        && !l.name.is_empty()
                        && trigger_matches(
                            l.when_to_stop,
                            &l.stop_fx_name,
                            &l.owner_name,
                            ev,
                            master_name,
                            group_names,
                            l.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + l.stop_delay,
                            kind: ActionKind::StopNode(l.name.clone()),
                        });
                    }
                }
                for (i, z) in spec.lightning.iter().enumerate() {
                    let key = (FIRED_ZAP, i as u16);
                    let repeatable = z.when_to_start == FxTrigger::OnFxTick && z.start_tick == 0;
                    if (repeatable || !inst_ref.fired.contains(&key))
                        && trigger_matches(
                            z.when_to_start,
                            &z.start_fx_name,
                            &z.owner_name,
                            ev,
                            master_name,
                            group_names,
                            z.start_tick,
                        )
                    {
                        if !repeatable {
                            inst_ref.fired.insert(key);
                        }
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + z.start_delay,
                            kind: ActionKind::StartLightning(i),
                        });
                    }
                    if z.when_to_stop != FxTrigger::Never
                        && !z.name.is_empty()
                        && trigger_matches(
                            z.when_to_stop,
                            &z.stop_fx_name,
                            &z.owner_name,
                            ev,
                            master_name,
                            group_names,
                            z.stop_tick,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + z.stop_delay,
                            kind: ActionKind::StopNode(z.name.clone()),
                        });
                    }
                }
                for (i, t) in spec.transformers.iter().enumerate() {
                    let key = (FIRED_TR, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            t.when_to_start,
                            &t.start_fx_name,
                            &t.owner_name,
                            ev,
                            master_name,
                            group_names,
                            0,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + t.start_delay,
                            kind: ActionKind::StartTransformer(i),
                        });
                    }
                }
                for (i, a) in spec.arcs.iter().enumerate() {
                    let key = (FIRED_ARC, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            a.when_to_start,
                            &a.start_fx_name,
                            &a.owner_name,
                            ev,
                            master_name,
                            group_names,
                            0,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + a.start_delay,
                            kind: ActionKind::StartArc(i),
                        });
                    }
                }
                for (i, att) in spec.attachers.iter().enumerate() {
                    let key = (FIRED_ATT, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            att.when_to_start,
                            &att.start_fx_name,
                            &att.owner_name,
                            ev,
                            master_name,
                            group_names,
                            0,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + att.start_delay,
                            kind: ActionKind::StartAttacher(i),
                        });
                    }
                }
                for (i, mf) in spec.model_faders.iter().enumerate() {
                    let key = (FIRED_MF, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            mf.when_to_start,
                            &mf.start_fx_name,
                            &mf.owner_name,
                            ev,
                            master_name,
                            group_names,
                            0,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + mf.start_delay,
                            kind: ActionKind::StartModelFader(i),
                        });
                    }
                }
            }

            // Execute due pending actions in dependency order (groups -> dummies -> visuals -> modifiers).
            let mut due = Vec::new();
            inst.pending.retain(|p| {
                if p.fire_at <= now {
                    due.push(p.kind.clone());
                    false
                } else {
                    true
                }
            });
            due.sort_by_key(ActionKind::priority);

            for action in due {
                match action {
                    ActionKind::StartGroup(i) => {
                        let g = &spec.groups[i];
                        if !g.name.is_empty() {
                            inst.events.push(FxEvent::Started(g.name.clone()));
                            if g.time_out > 0.0 {
                                inst.group_timeouts
                                    .push((g.name.clone(), now + g.time_out));
                            }
                        }
                    }
                    ActionKind::StartDummy(i) => {
                        let d = &spec.dummies[i];
                        if d.speed > 0.0 && !d.target_node.is_empty() {
                            let start_pos = bodies
                                .iter()
                                .find(|(_, b, _, _)| b.0 == inst.caster)
                                .map(|(_, _, _, xf)| xf.translation() + Vec3::Y * 1.1)
                                .unwrap_or(Vec3::ZERO);
                            let target_pos = inst
                                .target
                                .and_then(|tid| {
                                    bodies
                                        .iter()
                                        .find(|(_, b, _, _)| b.0 == tid)
                                        .map(|(_, _, _, xf)| xf.translation() + Vec3::Y * 1.1)
                                })
                                .or(inst.ground_pos)
                                .unwrap_or(start_pos + Vec3::Z * 10.0);
                            let proj_name = inst
                                .spec
                                .projectile_name
                                .as_deref()
                                .unwrap_or(&d.name)
                                .to_string();
                            if inst.spec.is_blaster_bolt {
                                let cfg_id = crate::blaster::config_id_from_name(&inst.spec.name);
                                blaster_sys.fire_bolt(
                                    cfg_id,
                                    None,
                                    start_pos,
                                    target_pos,
                                    0.0,
                                    Some(d.speed),
                                    Some((
                                        inst.owner_caster,
                                        inst.target,
                                        inst.ability,
                                        inst.spec.projectile_near_distance,
                                    )),
                                    Some(&mut oracle),
                                );
                            } else {
                                oracle.register(
                                    inst.owner_caster,
                                    inst.target,
                                    inst.ability,
                                    proj_name,
                                    start_pos,
                                    target_pos,
                                    d.speed,
                                    inst.spec.projectile_near_distance,
                                    inst.max_age.max(1.0),
                                );
                            }
                        }
                        spawn_dummy_node(
                            &mut commands,
                            &mut inst,
                            d,
                            &bodies,
                            &places,
                        );
                    }
                    ActionKind::StartModel(i) => {
                        let m = &spec.models[i];
                        let model_pos = bodies
                            .iter()
                            .find(|(_, b, _, _)| {
                                b.0 == match m.attach_target {
                                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                    AttachTarget::Caster => inst.caster,
                                }
                            })
                            .map(|(_, _, _, xf)| xf.translation())
                            .or(inst.ground_pos)
                            .unwrap_or(Vec3::ZERO);
                        let est_radius = m.scale.iter().copied().fold(1.5f32, f32::max).max(1.5);
                        if budget.passes(model_pos, est_radius) {
                            spawn_model_node(
                                &mut commands,
                                &mut inst,
                                m,
                                install.as_deref(),
                                &mut cache,
                                &mut meshes,
                                &mut materials,
                                &mut images,
                                &bodies,
                                &places,
                            );
                        }
                        if !m.name.is_empty() && m.duration > 0.0 {
                            inst.node_timeouts.push((m.name.clone(), now + m.duration));
                        }
                    }
                    ActionKind::StartEmitter(i) => {
                        let e = &spec.emitters[i];
                        let emitter_pos = bodies
                            .iter()
                            .find(|(_, b, _, _)| {
                                b.0 == match e.attach_target {
                                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                    AttachTarget::Caster => inst.caster,
                                }
                            })
                            .map(|(_, _, _, xf)| xf.translation())
                            .or(inst.ground_pos)
                            .unwrap_or(Vec3::ZERO);
                        let est_radius = e
                            .scale
                            .iter()
                            .copied()
                            .fold(1.5f32, f32::max)
                            .max(1.5);
                        if budget.passes(emitter_pos, est_radius) {
                            spawn_emitter_node(
                                &mut commands,
                                &mut inst,
                                e,
                                &quad,
                                cam_pos,
                                install.as_deref(),
                                &mut cache,
                                &mut particle_batches,
                                &mut meshes,
                                &mut materials,
                                &mut soft_materials,
                                &mut images,
                                &bodies,
                                &places,
                                &children,
                                &blades,
                            );
                        }
                        if !e.name.is_empty() && e.lifespan > 0.0 {
                            inst.node_timeouts.push((e.name.clone(), now + e.lifespan));
                        }
                    }
                    ActionKind::StartSubFxSpawner(i) => {
                        let sp = &spec.sub_spawners[i];
                        let sp_pos = bodies
                            .iter()
                            .find(|(_, b, _, _)| {
                                b.0 == match sp.attach_target {
                                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                    AttachTarget::Caster => inst.caster,
                                }
                            })
                            .map(|(_, _, _, xf)| xf.translation())
                            .or(inst.ground_pos)
                            .unwrap_or(Vec3::ZERO);
                        let est_radius = sp.radius.iter().copied().fold(2.0f32, f32::max).max(2.0);
                        if budget.passes(sp_pos, est_radius) {
                            spawn_sub_fx_spawner(
                                &mut commands,
                                &mut inst,
                                sp,
                                &bodies,
                                &places,
                            );
                        }
                    }
                    ActionKind::StartProjector(i) => {
                        let p = &spec.projectors[i];
                        let proj_pos = bodies
                            .iter()
                            .find(|(_, b, _, _)| {
                                b.0 == match p.attach_target {
                                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                    AttachTarget::Caster => inst.caster,
                                }
                            })
                            .map(|(_, _, _, xf)| xf.translation())
                            .or(inst.ground_pos)
                            .unwrap_or(Vec3::ZERO);
                        let est_radius = p.scale.iter().copied().fold(2.0f32, f32::max).max(2.0);
                        if budget.passes(proj_pos, est_radius) {
                            spawn_projector_node(
                                &mut commands,
                                &mut inst,
                                p,
                                &quad,
                                install.as_deref(),
                                walk.as_deref(),
                                &mut cache,
                                &mut meshes,
                                &mut materials,
                                &mut decal_materials,
                                &mut images,
                                &bodies,
                                &places,
                                &children,
                                &blades,
                            );
                        }
                        if !p.name.is_empty() && p.duration > 0.0 {
                            inst.node_timeouts.push((p.name.clone(), now + p.duration));
                        }
                    }
                    ActionKind::StartLight(i) => {
                        let l = &spec.lights[i];
                        let light_pos = bodies
                            .iter()
                            .find(|(_, b, _, _)| {
                                b.0 == match l.attach_target {
                                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                    AttachTarget::Caster => inst.caster,
                                }
                            })
                            .map(|(_, _, _, xf)| xf.translation())
                            .or(inst.ground_pos)
                            .unwrap_or(Vec3::ZERO);
                        if budget.passes(light_pos, l.range.max(3.0)) {
                            spawn_light_node(
                                &mut commands,
                                &mut inst,
                                l,
                                &bodies,
                                &places,
                            );
                        }
                        if !l.name.is_empty() && l.duration > 0.0 {
                            inst.node_timeouts.push((l.name.clone(), now + l.duration));
                        }
                    }
                    ActionKind::StartLightning(i) => {
                        let ln = &spec.lightning[i];
                        let ln_pos = bodies
                            .iter()
                            .find(|(_, b, _, _)| b.0 == inst.caster)
                            .map(|(_, _, _, xf)| xf.translation())
                            .or(inst.ground_pos)
                            .unwrap_or(Vec3::ZERO);
                        if budget.passes(ln_pos, 6.0) {
                            spawn_lightning_node(
                                &mut commands,
                                &mut inst,
                                ln,
                                install.as_deref(),
                                &mut cache,
                                &mut meshes,
                                &mut materials,
                                &mut images,
                                &bodies,
                                &places,
                            );
                        }
                        if !ln.name.is_empty() && ln.duration > 0.0 {
                            inst.node_timeouts.push((ln.name.clone(), now + ln.duration));
                        }
                    }
                    ActionKind::StartTransformer(i) => {
                        let tr = spec.transformers[i].clone();
                        if let Some(&entity) = inst.nodes.get(&tr.asset_name.to_ascii_lowercase()) {
                            if !tr.name.is_empty() {
                                inst.events.push(FxEvent::Started(tr.name.clone()));
                                inst.events.push(FxEvent::TransformStart(tr.name.clone()));
                            }
                            inst.transformers.push(ActiveTransformer {
                                entity,
                                tr,
                                age: 0.0,
                                last_cycle: 0,
                                base_pos: Vec3::ZERO,
                                base_rot: Quat::IDENTITY,
                                base_scale: Vec3::ONE,
                                initialized: false,
                            });
                        }
                    }
                    ActionKind::StartArc(i) => {
                        let arc = spec.arcs[i].clone();
                        if let Some(&entity) = inst.nodes.get(&arc.asset_name.to_ascii_lowercase()) {
                            let target_bone = if arc.target_loc_bone.is_empty() {
                                "vfx_aim01"
                            } else {
                                arc.target_loc_bone.as_str()
                            };
                            let end_base = arc
                                .target_loc_node
                                .as_deref()
                                .and_then(|n| resolve_node_world(&inst, n, &places).map(|(p, _)| p))
                                .or_else(|| {
                                    find_attach(
                                        arc.target_loc,
                                        target_bone,
                                        inst.caster,
                                        inst.target,
                                        &bodies,
                                        &places,
                                    )
                                    .map(|(p, _, _, _)| p)
                                });
                            if let Some(base_end) = end_base {
                                if !arc.name.is_empty() {
                                    inst.events.push(FxEvent::Started(arc.name.clone()));
                                    inst.events.push(FxEvent::TransformStart(arc.name.clone()));
                                }
                                inst.arcs.push(ActiveArc {
                                    entity,
                                    end_pos: base_end + Vec3::from_array(arc.target_offset),
                                    arc,
                                    age: 0.0,
                                    apex_fired: false,
                                    start_pos: Vec3::ZERO,
                                    initialized: false,
                                });
                            }
                        }
                    }
                    ActionKind::StartAttacher(i) => {
                        let att = &spec.attachers[i];
                        let child_key = att.attach_this.to_ascii_lowercase();
                        let parent_key = att.attach_to.trim().to_ascii_lowercase();
                        if let Some(&child_ent) = inst.nodes.get(&child_key) {
                            let child_world = resolve_node_world(&inst, &child_key, &places);
                            let target_parent = if parent_key.is_empty()
                                || parent_key == "default"
                                || parent_key == "nothing"
                            {
                                commands.entity(child_ent).remove_parent_in_place();
                                None
                            } else if parent_key == "caster" || parent_key == "target" {
                                let tgt = if parent_key == "target" {
                                    AttachTarget::Target
                                } else {
                                    AttachTarget::Caster
                                };
                                find_attach(tgt, "", inst.caster, inst.target, &bodies, &places)
                                    .map(|(p, j, b, r)| (j.unwrap_or(b), Some((p, r))))
                            } else {
                                inst.nodes
                                    .get(&parent_key)
                                    .copied()
                                    .map(|pe| (pe, resolve_node_world(&inst, &parent_key, &places)))
                            };
                            if let Some((parent_ent, parent_world)) = target_parent {
                                try_add_child(&mut commands, parent_ent, child_ent);
                                let new_tf = if !att.attach_relative {
                                    Some((
                                        Vec3::from_array(att.attach_position),
                                        rot_deg_yxz(att.attach_rotation),
                                    ))
                                } else if let (Some((cw, cr)), Some((pw, pr))) =
                                    (child_world, parent_world)
                                {
                                    let inv = pr.inverse();
                                    Some((inv * (cw - pw), inv * cr))
                                } else {
                                    None
                                };
                                if let Some((new_pos, new_rot)) = new_tf {
                                    if let Ok(mut tf) = node_transforms.get_mut(child_ent) {
                                        tf.translation = new_pos;
                                        tf.rotation = new_rot;
                                        for at in &mut inst.transformers {
                                            if at.entity == child_ent {
                                                at.base_pos = tf.translation;
                                                at.base_rot = tf.rotation;
                                                at.base_scale = tf.scale;
                                            }
                                        }
                                    } else {
                                        commands.queue(move |world: &mut World| {
                                            if let Ok(mut e) = world.get_entity_mut(child_ent)
                                                && let Some(mut tf) = e.get_mut::<Transform>()
                                            {
                                                tf.translation = new_pos;
                                                tf.rotation = new_rot;
                                            }
                                        });
                                    }
                                }
                            }
                        }
                    }
                    ActionKind::StartModelFader(i) => {
                        let mf = spec.model_faders[i].clone();
                        if let Some(mat) = inst
                            .node_materials
                            .get(&mf.asset_name.to_ascii_lowercase())
                            .cloned()
                        {
                            inst.faders.push(ActiveFader {
                                material: mat,
                                fader: mf,
                                age: 0.0,
                                last_cycle: 0,
                            });
                        }
                    }
                    ActionKind::StopGroup(name) => {
                        if !name.is_empty() {
                            inst.events.push(FxEvent::Stopped(name));
                        }
                    }
                    ActionKind::StopNode(name) => {
                        let key = name.to_ascii_lowercase();
                        if let Some(ent) = inst.nodes.remove(&key) {
                            commands.entity(ent).try_despawn();
                            inst.movers.retain(|m| m.entity != ent);
                            inst.node_timeouts
                                .retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
                            inst.node_world.remove(&key);
                            inst.node_materials.remove(&key);
                            inst.events.push(FxEvent::Stopped(name));
                        }
                    }
                }
            }
        }
    }
}

fn resolve_node_world(
    inst: &FxInstance,
    name: &str,
    places: &Query<&GlobalTransform>,
) -> Option<(Vec3, Quat)> {
    let key = name.to_ascii_lowercase();
    if let Some(&(p, r, true)) = inst.node_world.get(&key) {
        return Some((p, r));
    }
    if let Some(&ent) = inst.nodes.get(&key)
        && let Ok(xf) = places.get(ent)
    {
        let (_, r, p) = xf.to_scale_rotation_translation();
        return Some((p, r));
    }
    inst.node_world.get(&key).map(|&(p, r, _)| (p, r))
}

fn fx_log_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("OPENHERO_FX_LOG").is_ok_and(|v| v == "1"))
}

fn facing_toward_target(
    from: Vec3,
    inst: &FxInstance,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
    fallback: Quat,
) -> Quat {
    let Some((to, _, _, _)) = find_attach(
        AttachTarget::Target,
        "vfx_aim01",
        inst.caster,
        inst.target,
        bodies,
        places,
    ) else {
        return fallback;
    };
    let dir = (to - from).normalize_or_zero();
    if dir.length_squared() < 1e-4 {
        return fallback;
    }
    Transform::from_translation(from).looking_to(-dir, Vec3::Y).rotation
}

fn spawn_dummy_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    d: &ResolvedDummy,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let mut parent_ent = d
        .attach_to_node
        .as_deref()
        .and_then(|n| inst.nodes.get(&n.to_ascii_lowercase()).copied());

    let (tf, world_pos, world_rot) = if let (Some(parent_name), Some(_)) =
        (d.attach_to_node.as_deref(), parent_ent)
    {
        let (pp, pr) = resolve_node_world(inst, parent_name, places)
            .unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        let wp = pp + pr * Vec3::from_array(d.offset);
        let mut wr = pr * rot_deg_yxz(d.rotation);
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        let local_rot = if d.facing {
            pr.inverse() * wr
        } else {
            rot_deg_yxz(d.rotation)
        };
        let local_tf = Transform::from_translation(Vec3::from_array(d.offset))
            .with_rotation(local_rot)
            .with_scale(Vec3::from_array(d.scale));
        (local_tf, wp, wr)
    } else if let Some(src_name) = d.start_loc_node.as_deref()
        && let Some((sp, sr)) = resolve_node_world(inst, src_name, places)
    {
        let wp = sp + sr * Vec3::from_array(d.offset);
        let mut wr = sr * rot_deg_yxz(d.rotation);
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        (
            Transform::from_translation(wp)
                .with_rotation(wr)
                .with_scale(Vec3::from_array(d.scale)),
            wp,
            wr,
        )
    } else if let Some(anchor) = inst.anchor_override {
        let wp = anchor + Vec3::from_array(d.offset);
        let wr = rot_deg_yxz(d.rotation);
        (
            Transform::from_translation(wp)
                .with_rotation(wr)
                .with_scale(Vec3::from_array(d.scale)),
            wp,
            wr,
        )
    } else {
        let Some((pos, joint_ent, _, body_rot)) = find_attach(
            d.start_loc,
            inst.effective_bone(d.start_loc, &d.attach_bone),
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        let wp = pos + body_rot * Vec3::from_array(d.offset);
        let rand_rot = if d.name.to_ascii_lowercase().contains("rand_rotation") {
            let s = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let yaw = ((s.wrapping_mul(1103515245) & 0xfff) as f32 / 4096.0) * std::f32::consts::TAU;
            let pitch = 0.6 + (((s.wrapping_mul(2654435761) >> 12) & 0xfff) as f32 / 4096.0) * 1.2;
            Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
        } else {
            Quat::IDENTITY
        };
        let mut wr = body_rot * rot_deg_yxz(d.rotation) * rand_rot;
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        let mut wp = wp;
        if d.speed > 0.01 && inst.spec.projectile_start_offset > 0.01 {
            wp += (wr * Vec3::Z) * inst.spec.projectile_start_offset;
        }
        if d.speed <= 0.01
            && !d.facing
            && let Some(joint) = joint_ent
            && let Ok(jxf) = places.get(joint)
        {
            parent_ent = Some(joint);
            let (_, jrot, jpos) = jxf.to_scale_rotation_translation();
            let inv = jrot.inverse();
            let local_tf = Transform::from_translation(inv * (wp - jpos))
                .with_rotation(inv * wr)
                .with_scale(Vec3::from_array(d.scale));
            (local_tf, wp, wr)
        } else {
            (
                Transform::from_translation(wp)
                    .with_rotation(wr)
                    .with_scale(Vec3::from_array(d.scale)),
                wp,
                wr,
            )
        }
    };

    let ent = commands
        .spawn((tf, Visibility::Visible, FxNode))
        .id();
    if let Some(parent) = parent_ent {
        try_add_child(commands, parent, ent);
    } else if d.facing && d.speed <= 0.01 {
        inst.facing_dummies.push(ent);
    }
    inst.owned.push(ent);
    if !d.name.is_empty() {
        let key = d.name.to_ascii_lowercase();
        inst.nodes.insert(key.clone(), ent);
        inst.node_world.insert(key, (world_pos, world_rot, false));
        inst.events.push(FxEvent::Started(d.name.clone()));
        if fx_log_enabled() {
            println!("fx[{}] dummy '{}' @ {:?} speed={:.1}", inst.spec.name, d.name, world_pos, d.speed);
        }
    }
    if d.speed > 0.01 {
        let target_kind = if d.target_node.eq_ignore_ascii_case("CASTER") {
            AttachTarget::Caster
        } else {
            AttachTarget::Target
        };
        let target_bone = if d.target_bone.is_empty() {
            "vfx_aim01".to_string()
        } else {
            d.target_bone.clone()
        };
        let fallback_pos = world_pos + world_rot * Vec3::Z * 12.0;
        inst.movers.push(ActiveMover {
            name: d.name.clone(),
            entity: ent,
            target_kind,
            target_bone,
            cached_target: None,
            fallback_pos,
            speed: d.speed,
            tolerance: d.tolerance,
            move_speed: d.move_speed,
            move_mode_none: d.move_mode_none,
            max_drift_distance: d.max_drift_distance,
            drift_min: d.drift_min,
            drift_max: d.drift_max,
            rotation_mode_none: d.rotation_mode_none,
            velocity_curve: d.velocity_curve,
            velocity_curve_radius: d.velocity_curve_radius,
            rotation_speed: d.rotation_speed,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_model_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    m: &ResolvedModel,
    install: Option<&SharedInstall>,
    cache: &mut FxTextureCache,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let mut parent_ent = m
        .attach_to_node
        .as_deref()
        .and_then(|n| inst.nodes.get(&n.to_ascii_lowercase()).copied());

    let (tf, world_pos, world_rot, body_rot) = if let (Some(parent_name), Some(_)) =
        (m.attach_to_node.as_deref(), parent_ent)
    {
        let (pp, pr) = resolve_node_world(inst, parent_name, places)
            .unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        (
            Transform::from_translation(Vec3::from_array(m.local_offset))
                .with_rotation(rot_deg_yxz(m.local_rotation))
                .with_scale(Vec3::from_array(m.scale)),
            pp + pr * Vec3::from_array(m.local_offset),
            pr * rot_deg_yxz(m.local_rotation),
            Quat::IDENTITY,
        )
    } else if let Some(anchor) = inst.anchor_override {
        let wp = anchor + Vec3::from_array(m.offset);
        let wr = rot_deg_yxz(m.rotation);
        (
            Transform::from_translation(wp)
                .with_rotation(wr)
                .with_scale(Vec3::from_array(m.scale)),
            wp,
            wr,
            Quat::IDENTITY,
        )
    } else {
        let Some((pos, joint_ent, _, body_rot)) = find_attach(
            m.attach_target,
            inst.effective_bone(m.attach_target, &m.attach_bone),
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        let wp = pos + body_rot * Vec3::from_array(m.offset);
        let mut wr = body_rot * rot_deg_yxz(m.rotation);
        if m.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        if !m.facing
            && let Some(joint) = joint_ent
            && let Ok(jxf) = places.get(joint)
        {
            parent_ent = Some(joint);
            let (_, jrot, jpos) = jxf.to_scale_rotation_translation();
            let inv = jrot.inverse();
            (
                Transform::from_translation(inv * (wp - jpos))
                    .with_rotation(inv * wr)
                    .with_scale(Vec3::from_array(m.scale)),
                wp,
                wr,
                body_rot,
            )
        } else {
            (
                Transform::from_translation(wp)
                    .with_rotation(wr)
                    .with_scale(if m.use_body_type_scale {
                        let body_s = bodies
                            .iter()
                            .find(|(_, b, _, _)| {
                                b.0 == match m.attach_target {
                                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                    AttachTarget::Caster => inst.caster,
                                }
                            })
                            .map(|(_, _, _, xf)| xf.to_scale_rotation_translation().0)
                            .unwrap_or(Vec3::ONE);
                        Vec3::from_array(m.scale) * body_s
                    } else {
                        Vec3::from_array(m.scale)
                    }),
                wp,
                wr,
                body_rot,
            )
        }
    };

    // `fx_dummy_cube.gr2` is used as an invisible attachment anchor; spawn only the FxNode.
    if m.resource
        .to_ascii_lowercase()
        .ends_with("fx_dummy_cube.gr2")
    {
        let root = commands.spawn((tf, Visibility::Visible, FxNode)).id();
        if let Some(parent) = parent_ent {
            try_add_child(commands, parent, root);
        }
        if m.ignore_external_projectors {
            commands.entity(root).insert(IgnoreExternalProjectors);
        }
        if let Some(tr) = &m.transformer {
            inst.transformers.push(ActiveTransformer {
                entity: root,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
        inst.owned.push(root);
        if !m.name.is_empty() {
            let key = m.name.to_ascii_lowercase();
            inst.nodes.insert(key.clone(), root);
            inst.node_world.insert(key, (world_pos, world_rot, false));
            inst.events.push(FxEvent::Started(m.name.clone()));
        }
        return;
    }

    let Some(mesh_list) = cache.model_meshes(&m.resource, install, meshes) else {
        return;
    };
    let mut c0 = m
        .color
        .as_ref()
        .map(|c| c.sample(0.0))
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
    if m.fade_in > 0.005 {
        c0[3] = 0.0;
    }

    let mut build_mat = |diffuse: Option<&str>,
                         mask: Option<&str>,
                         tint: [f32; 4],
                         blend: ModelBlend|
     -> Option<(Handle<StandardMaterial>, bool, bool)> {
        let tex = cache.texture_masked(diffuse, mask, install, images);
        if tex.is_none() && blend != ModelBlend::Opaque {
            return None;
        }
        let (alpha_mode, unlit, is_opaque, additive) = match blend {
            ModelBlend::Opaque => (AlphaMode::Opaque, false, true, false),
            ModelBlend::AlphaBlend => (AlphaMode::Blend, true, false, false),
            ModelBlend::Additive => (AlphaMode::Add, true, false, true),
        };
        let fade = if additive { (c0[3] * tint[3]).clamp(0.0, 1.0) } else { 1.0 };
        let handle = materials.add(StandardMaterial {
            base_color: Color::srgba(
                c0[0] * tint[0] * fade,
                c0[1] * tint[1] * fade,
                c0[2] * tint[2] * fade,
                if additive { 1.0 } else { c0[3] * tint[3] },
            ),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit,
            alpha_mode,
            cull_mode: if is_opaque {
                Some(bevy::render::render_resource::Face::Back)
            } else {
                None
            },
            ..default()
        });
        Some((handle, is_opaque, additive))
    };

    let slot_mats: Vec<(
        String,
        Option<(Handle<StandardMaterial>, [f32; 4], [f32; 2], bool, bool)>,
    )> = m
        .materials
        .iter()
        .map(|slot| {
            let built = build_mat(
                slot.diffuse_texture.as_deref(),
                slot.mask_texture.as_deref(),
                slot.tint,
                slot.blend,
            )
            .map(|(h, op, add)| (h, slot.tint, slot.uv_scroll, op, add));
            (slot.material_name.to_ascii_lowercase(), built)
        })
        .collect();

    let Some((primary_mat, primary_opaque, primary_additive)) = build_mat(
        m.diffuse_texture.as_deref(),
        m.mask_texture.as_deref(),
        m.tint,
        m.blend,
    )
    .or_else(|| {
        slot_mats
            .iter()
            .find_map(|(_, s)| s.as_ref().map(|(h, _, _, op, add)| (h.clone(), *op, *add)))
    }) else {
        return;
    };

    if !m.name.is_empty() {
        inst.events.push(FxEvent::Started(m.name.clone()));
    }

    if fx_log_enabled() {
        println!(
            "fx[{}] model '{}' res={} parent={:?} slots={} blend={:?} pos={:?} scale={:?}",
            inst.spec.name,
            m.name,
            m.resource,
            m.attach_to_node,
            slot_mats.len(),
            m.blend,
            tf.translation,
            tf.scale
        );
    }
    let dur = m.duration.max(0.05);
    let to_interp = |tc: TransformCurve| match tc {
        TransformCurve::Smooth | TransformCurve::Twist => fmt_swtor::fxspec::Interp::Smooth,
        TransformCurve::EaseIn | TransformCurve::Square => fmt_swtor::fxspec::Interp::EaseIn,
        TransformCurve::EaseOut | TransformCurve::InvSquare => fmt_swtor::fxspec::Interp::EaseOut,
        TransformCurve::Hold => fmt_swtor::fxspec::Interp::Hold,
        TransformCurve::Linear => fmt_swtor::fxspec::Interp::Linear,
    };
    let has_explicit_alpha_curve = m
        .color
        .as_ref()
        .is_some_and(|c| c.keys.len() > 1 && c.keys.iter().any(|k| k.value[3] < 0.99));
    let model_fade_in = (m.fade_in > 0.005 && m.fade_in < dur * 0.9 && !has_explicit_alpha_curve)
        .then(|| {
            let t_in = (m.fade_in / dur).clamp(0.01, 0.9);
            let interp = to_interp(m.fade_in_curve);
            Curve {
                keys: vec![
                fmt_swtor::fxspec::Keyframe { t: 0.0, value: 0.0, interp },
                fmt_swtor::fxspec::Keyframe { t: t_in, value: 1.0, interp: fmt_swtor::fxspec::Interp::Linear },
                fmt_swtor::fxspec::Keyframe { t: 1.0, value: 1.0, interp: fmt_swtor::fxspec::Interp::Linear },
            ],
            loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
            cycle_duration: None,
        }
    });
    let model_fade_out = (m.fade_out > 0.005).then(|| {
        let t_out = (1.0 - m.fade_out / dur).clamp(0.0, 0.99);
        let interp = to_interp(m.fade_out_curve);
        Curve {
            keys: vec![
                fmt_swtor::fxspec::Keyframe { t: 0.0, value: 1.0, interp: fmt_swtor::fxspec::Interp::Linear },
                fmt_swtor::fxspec::Keyframe { t: t_out, value: 1.0, interp },
                fmt_swtor::fxspec::Keyframe { t: 1.0, value: 0.0, interp: fmt_swtor::fxspec::Interp::Linear },
            ],
            loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
            cycle_duration: None,
        }
    });
    let burst_count = m.burst_count.clamp(1, 12);
    let burst_seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let is_burst = burst_count > 1 || m.initial_speed > 0.01 || m.delta_rot_3d != [0.0; 3];
    for burst_idx in 0..burst_count {
        let mut piece_tf = tf;
        let p_seed = burst_seed.wrapping_add(burst_idx.wrapping_mul(2654435761));
        let ir = [
            m.initial_rot_3d[0].sample(fx_hash_f32(p_seed, 11)),
            m.initial_rot_3d[1].sample(fx_hash_f32(p_seed, 12)),
            m.initial_rot_3d[2].sample(fx_hash_f32(p_seed, 13)),
        ];
        if ir[0].abs() > 1e-4 || ir[1].abs() > 1e-4 || ir[2].abs() > 1e-4 {
            piece_tf.rotation *= rot_deg_yxz(ir);
        }
        let piece_vel = if is_burst {
            let (spread, vel) = shape_offset_and_vel(
                EmitterShape::Ellipsoid,
                m.emitter_radius,
                0.0,
                45.0,
                m.initial_speed,
                burst_idx,
                burst_count,
            );
            piece_tf.translation += body_rot * spread;
            body_rot * vel
        } else {
            Vec3::ZERO
        };
        let root = commands
            .spawn((
                piece_tf,
                Visibility::Visible,
                FxNode,
                FxTimedMesh {
                    age: 0.0,
                    delay: 0.0,
                    duration: m.duration,
                    base_pos: piece_tf.translation,
                    base_scale: Vec3::from_array(m.scale)
                        * if m.use_group_scale { 1.0 } else { 1.0 },
                    velocity: piece_vel,
                    delta_rot_3d: Vec3::from_array(m.delta_rot_3d),
                    delta_rot_local: m.delta_rot_local,
                    buoyancy: m.buoyancy,
                    drag: m.drag,
                    animated_position: None,
                    animated_scale: None,
                    animated_rotation: None,
                    animated_full_rotation_deg: None,
                    base_rot: piece_tf.rotation,
                    fade_in: model_fade_in.clone(),
                    fade_out: model_fade_out.clone(),
                    color: m.color.clone(),
                    tint: m.tint,
                    u_scroll: m.uv_scroll[0],
                    v_scroll: m.uv_scroll[1],
                    u_tile: 1.0,
                    v_tile: 1.0,
                    is_opaque: primary_opaque,
                    additive: primary_additive,
                    material: Some(primary_mat.clone()),
                    decal_material: None,
                    batched_mesh: if mesh_list.len() == 1 && parent_ent.is_none() {
                        Some(mesh_list[0].1.clone())
                    } else {
                        None
                    },
                },
            ))
            .id();
        if let Some(parent) = parent_ent {
            try_add_child(commands, parent, root);
        }
        if m.ignore_external_projectors {
            commands.entity(root).insert(IgnoreExternalProjectors);
        }
        if let Some(tr) = &m.transformer {
            inst.transformers.push(ActiveTransformer {
                entity: root,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
        if !(mesh_list.len() == 1 && parent_ent.is_none()) {
            let mut animated_extra_slots: HashSet<String> = HashSet::new();
            for (mat_name, mesh) in &mesh_list {
                let mat_key = mat_name.trim().to_ascii_lowercase();
                let chosen = slot_mats
                    .iter()
                    .find(|(k, _)| *k == mat_key)
                    .and_then(|(_, s)| s.as_ref());
                let child_mat = chosen
                    .map(|(h, _, _, _, _)| h.clone())
                    .unwrap_or_else(|| primary_mat.clone());
                let mut child_cmd = commands.spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(child_mat.clone()),
                    Transform::IDENTITY,
                ));
                if !(m.cast_shadows && primary_opaque) {
                    child_cmd.insert(NotShadowCaster);
                }
                if burst_idx == 0
                    && let Some((_, tint, uv_scroll, is_opaque, additive)) = chosen
                    && animated_extra_slots.insert(mat_key)
                {
                    child_cmd.insert(FxTimedMesh {
                        age: 0.0,
                        delay: 0.0,
                        duration: m.duration,
                        base_pos: Vec3::ZERO,
                        base_scale: Vec3::ONE,
                        velocity: Vec3::ZERO,
                        delta_rot_3d: Vec3::ZERO,
                        delta_rot_local: true,
                        buoyancy: 0.0,
                        drag: 0.0,
                        animated_position: None,
                        animated_scale: None,
                        animated_rotation: None,
                        animated_full_rotation_deg: None,
                        base_rot: Quat::IDENTITY,
                        fade_in: model_fade_in.clone(),
                        fade_out: model_fade_out.clone(),
                        color: m.color.clone(),
                        tint: *tint,
                        u_scroll: uv_scroll[0],
                        v_scroll: uv_scroll[1],
                        u_tile: 1.0,
                        v_tile: 1.0,
                        is_opaque: *is_opaque,
                        additive: *additive,
                        material: Some(child_mat),
                        decal_material: None,
                        batched_mesh: None,
                    });
                }
                let child = child_cmd.id();
                try_add_child(commands, root, child);
            }
        }
        inst.owned.push(root);
        if burst_idx == 0 && !m.name.is_empty() {
            let key = m.name.to_ascii_lowercase();
            inst.nodes.insert(key.clone(), root);
            inst.node_world
                .insert(key.clone(), (world_pos, world_rot, false));
            inst.node_materials.insert(key, primary_mat.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_emitter_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    e: &ResolvedEmitter,
    quad: &Handle<Mesh>,
    cam_pos: Option<Vec3>,
    install: Option<&SharedInstall>,
    cache: &mut FxTextureCache,
    particle_batches: &mut FxParticleBatches,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    soft_materials: &mut Assets<SoftParticleMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
    children: &Query<&Children>,
    blades: &Query<&crate::driven::SaberBlade>,
) {
    if !e.name.is_empty() {
        inst.events.push(FxEvent::Started(e.name.clone()));
    }
    if e.do_trail {
        let Some((_, Some(joint), caster_entity, _)) = find_attach(
            e.attach_target,
            &e.attach_bone,
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        let want_second_blade = e.attach_bone.to_ascii_lowercase().contains("saber_02")
            || e.attach_bone.to_ascii_lowercase().contains("saber02");
        let blade_list: Vec<Entity> = children
            .iter_descendants(joint)
            .filter(|&child| blades.contains(child))
            .collect();
        let blade_entity = if want_second_blade && blade_list.len() >= 2 {
            Some(blade_list[1])
        } else {
            blade_list.first().copied()
        };
        let (follow, is_blade, blade_color) = match blade_entity {
            Some(b) => {
                let c = blades
                    .get(b)
                    .map(|sb| sb.color)
                    .unwrap_or([0.5, 0.85, 1.0]);
                (b, true, c)
            }
            None => {
                let fallback_c = children
                    .iter_descendants(caster_entity)
                    .find_map(|c| blades.get(c).ok().map(|sb| sb.color))
                    .unwrap_or([1.0, 1.0, 1.0]);
                (joint, false, fallback_c)
            }
        };
        let chosen_trail_tex = if !e.weapon_color_trail_textures.is_empty() {
            let bucket = classify_weapon_color(blade_color);
            e.weapon_color_trail_textures
                .iter()
                .find(|(k, _)| k == bucket)
                .or_else(|| e.weapon_color_trail_textures.first())
                .map(|(_, p)| p.as_str())
                .or(e.trail_texture.as_deref())
        } else {
            e.trail_texture.as_deref()
        };
        let Some(tex) = cache.texture_opt(chosen_trail_tex, None, install, images) else {
            return;
        };
        let tc = e.trail_color;
        let tt = e.trail_color_tail;
        let use_blade_tint = is_blade || e.use_weapon_color || is_weapon_bone(&e.attach_bone);
        let head_color = [
            if use_blade_tint { tc[0] * blade_color[0] } else { tc[0] },
            if use_blade_tint { tc[1] * blade_color[1] } else { tc[1] },
            if use_blade_tint { tc[2] * blade_color[2] } else { tc[2] },
            tc[3].clamp(0.0, 1.0),
        ];
        let tail_color = [
            if use_blade_tint { tt[0] * blade_color[0] } else { tt[0] },
            if use_blade_tint { tt[1] * blade_color[1] } else { tt[1] },
            if use_blade_tint { tt[2] * blade_color[2] } else { tt[2] },
            tt[3].clamp(0.0, 1.0),
        ];
        let trail_ent = commands
            .spawn((
                Transform::IDENTITY,
                NotShadowCaster,
                FxTrail {
                    age: 0.0,
                    max_duration: 1.2,
                    min_duration: 0.25,
                    decay: e.trail_decay,
                    add_rate: e.trail_add_rate,
                    add_accum: 0.0,
                    width: e.trail_width,
                    secondary_width: if e.do_secondary_trail && !is_blade {
                        e.secondary_trail_width
                    } else {
                        0.0
                    },
                    caster: caster_entity,
                    follow,
                    is_blade,
                    head_color,
                    tail_color,
                    texture: Some(tex),
                    samples: Vec::new(),
                    secondary_samples: Vec::new(),
                },
            ))
            .id();
        inst.owned.push(trail_ent);
        if is_blade || e.texture.is_none() {
            return;
        }
    }
    if (e.attach_bone.eq_ignore_ascii_case("fx_saber_01")
        || e.attach_bone.contains("fx_saber_02"))
        && e.lifespan >= 10.0
        && e.group_timeout <= 0.0
    {
        return;
    }
    let blade_rgb = if e.use_weapon_color
        || !e.weapon_color_textures.is_empty()
        || !e.weapon_color_texture_nums.is_empty()
    {
        bodies
            .iter()
            .find(|(_, b, _, _)| b.0 == inst.owner_caster)
            .and_then(|(body_ent, _, _, _)| {
                children
                    .iter_descendants(body_ent)
                    .find_map(|c| blades.get(c).ok().map(|sb| sb.color))
            })
    } else {
        None
    };
    let (resolved_tex_path, mut weapon_tint) = resolve_emitter_texture_and_tint(e, blade_rgb);
    if e.use_lighting && (e.light_multiplier - 1.0).abs() > 1e-3 {
        let lm = e.light_multiplier.clamp(0.1, 4.0);
        weapon_tint = [weapon_tint[0] * lm, weapon_tint[1] * lm, weapon_tint[2] * lm];
    }
    let eff_texture_number = blade_rgb
        .and_then(|rgb| {
            let bucket = classify_weapon_color(rgb);
            e.weapon_color_texture_nums
                .iter()
                .find(|(k, _)| k == bucket)
                .map(|(_, n)| *n)
        })
        .unwrap_or(e.texture_number);
    if resolved_tex_path.is_some_and(|t| t.ends_with("/black.dds")) {
        return;
    }
    let gpu_mask_tex = if e.texture2_atlassed && e.mask_texture.is_some() {
        cache.texture_opt(e.mask_texture.as_deref(), None, install, images)
    } else {
        None
    };
    let tex = if e.mask_texture.is_some() && e.hue_ramp.is_none() && gpu_mask_tex.is_none() {
        cache.texture_masked(
            resolved_tex_path,
            e.mask_texture.as_deref(),
            install,
            images,
        )
    } else {
        // Pass `None` for hue_ramp so the GPU 3-stop hue ramp in `soft_particle.wgsl`
        // evaluates the exact (0.33, 0.34, 0.33) luminance curve directly on the GPU.
        cache.texture_opt(resolved_tex_path, None, install, images)
    };
    let Some(tex) = tex else {
        return;
    };

    let parent_ent = e
        .attach_to_node
        .as_deref()
        .and_then(|n| inst.nodes.get(&n.to_ascii_lowercase()).copied());

    let (pos, follow_ent, body_rot, offset_vec) = if let Some(parent_name) =
        e.attach_to_node.as_deref()
        && let Some((ppos, prot)) = resolve_node_world(inst, parent_name, places)
    {
        (ppos, parent_ent, prot, prot * Vec3::from_array(e.local_offset))
    } else if let Some(anchor) = inst.anchor_override {
        (anchor, None, Quat::IDENTITY, Vec3::from_array(e.offset))
    } else {
        let Some((pos, follow_ent, _, body_rot)) = find_attach(
            e.attach_target,
            &e.attach_bone,
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        (pos, follow_ent, body_rot, body_rot * Vec3::from_array(e.offset))
    };

    let follow = if e.link_children || parent_ent.is_some() {
        follow_ent
    } else {
        None
    };
    let is_continuous = e.emit_frequency > 0.0 && e.emit_frequency < 1.5;
    let base_rot = body_rot * rot_deg_yxz(e.rotation);
    let c0 = e.color.sample(0.0);
    let alpha_mode = if e.additive {
        AlphaMode::Add
    } else {
        AlphaMode::Blend
    };
    let uv_transform = flipbook_uv(
        e.grid,
        eff_texture_number,
        e.start_frame,
        e.frame_move_dir,
        e.anim_speed,
        0.0,
        0.0,
    );
    let body_scale = if e.use_body_type_scale {
        bodies
            .iter()
            .find(|(_, b, _, _)| {
                b.0 == match e.attach_target {
                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                    AttachTarget::Caster => inst.caster,
                }
            })
            .map(|(_, _, _, xf)| xf.to_scale_rotation_translation().0)
            .unwrap_or(Vec3::ONE)
    } else {
        Vec3::ONE
    };
    let s0 = e.size.sample(0.0).max(0.01);
    let group_scale = if e.use_group_scale { 1.0 } else { 1.0 };
    let w0 = (e.x_scale.sample(0.0).max(0.01) * s0 * 10.0 * e.scale[0] * body_scale.x * group_scale)
        .clamp(0.01, 8192.0);
    let h0 = (e.y_scale.sample(0.0).max(0.01) * s0 * 10.0 * e.scale[1] * body_scale.y * group_scale)
        .clamp(0.01, 8192.0);
    let weapon_tint = if e.wind_color_variation > 1e-4 {
        let wv = (1.0 - e.wind_color_variation.clamp(0.0, 0.5) * 0.2).clamp(0.5, 1.0);
        [weapon_tint[0] * wv, weapon_tint[1] * wv, weapon_tint[2] * wv]
    } else {
        weapon_tint
    };
    let offset_scale = if e.offset_scale_influence > 1e-4 {
        let bs = if e.uniform_offset_scale {
            Vec3::splat((body_scale.x + body_scale.y + body_scale.z) / 3.0)
        } else {
            body_scale
        };
        Vec3::ONE.lerp(bs, e.offset_scale_influence.clamp(0.0, 1.0))
    } else {
        Vec3::ONE
    };
    let offset_vec = offset_vec * offset_scale;
    let death_tex = cache.texture_opt(e.death_burst_texture.as_deref(), None, install, images);
    let attractor_pos = pos + offset_vec + body_rot * Vec3::from_array(e.attractor_position);
    let chase_target = if e.use_chase_target {
        find_attach(
            AttachTarget::Target,
            "vfx_aim01",
            inst.caster,
            inst.target,
            bodies,
            places,
        )
        .map(|(_, joint, body, _)| joint.unwrap_or(body))
    } else {
        None
    };
    let emit_seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let count = (e.count_range.sample(fx_hash_f32(emit_seed, 0)).round() as u32).clamp(1, 24);
    let ground_y = inst
        .ground_pos
        .map(|g| g.y)
        .or_else(|| {
            find_attach(
                e.attach_target,
                "root",
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(rp, _, _, _)| rp.y)
        })
        .unwrap_or(pos.y - 1.0);
    let mat_depth_bias = ((if e.soft_particle_depth > 0.0 { 0.02 } else { 0.0 })
        + ((e.depth_bias - 1.0).max(0.0) * 0.005)
        + (e.draw_order.clamp(-10, 10) as f32) * 0.0002)
        .clamp(0.0, 0.05);
    let mat_cull = if e.back_face {
        None
    } else {
        Some(bevy::render::render_resource::Face::Back)
    };
    let needs_soft_ext = e.soft_particle_depth > 0.0
        || e.blur_factor > 0.01
        || e.normal_curvature > 0.01
        || e.reflect
        || gpu_mask_tex.is_some();
    let can_batch_style = !needs_soft_ext && (e.additive || !e.use_lighting) && death_tex.is_none();
    let batched_style = if can_batch_style {
        Some(Arc::new(BatchedParticleStyle::from_emitter(
            e,
            weapon_tint,
            body_scale,
        )))
    } else {
        None
    };
    let count = if count == 0 && e.number_to_plant > 0 {
        e.number_to_plant.min(64)
    } else if e.suppression > 1e-3 && count > 1 {
        ((count as f32) * (1.0 - e.suppression.clamp(0.0, 0.95))).round().max(1.0) as u32
    } else {
        count
    };
    let use_batched_burst = batched_style.is_some() && !e.hide_on_stop;
    for i in 0..count {
        let p_seed = emit_seed.wrapping_add(i.wrapping_mul(2654435761));
        let p_rot = e.initial_rot_2d_range.sample(fx_hash_f32(p_seed, 1));
        let p_drot = e.delta_rot_2d_range.sample(fx_hash_f32(p_seed, 2));
        let mut p_life = e.lifespan_range.sample(fx_hash_f32(p_seed, 3));
        if e.group_timeout > 0.0 {
            p_life = p_life.min(e.group_timeout.max(0.05));
        }
        p_life = p_life.clamp(0.01, 30.0);
        let p_speed = e.initial_speed_range.sample(fx_hash_f32(p_seed, 4));
        let p_traj = Vec3::new(
            e.trajectory_range[0].sample(fx_hash_f32(p_seed, 5)),
            e.trajectory_range[1].sample(fx_hash_f32(p_seed, 6)),
            e.trajectory_range[2].sample(fx_hash_f32(p_seed, 7)),
        );
        let (spread, shape_vel) = shape_offset_and_vel(
            e.shape,
            e.emitter_radius,
            e.shell_thickness,
            e.spray_angle,
            p_speed,
            i,
            count,
        );
        let sub_step = if e.sub_frame_dist && count > 1 {
            body_rot * (p_traj + shape_vel) * (i as f32 / count as f32) * 0.016
        } else {
            Vec3::ZERO
        };
        let world_pos = pos + offset_vec + body_rot * spread + sub_step;
        let init_age = if e.run_up && count > 1 {
            (i as f32 / count as f32) * p_life * 0.5
        } else {
            0.0
        };
        let mut tf = Transform::from_translation(world_pos).with_scale(Vec3::new(w0, h0, 1.0));
        if e.align_to_normal && spread.length_squared() > 1e-4 {
            let n = (body_rot * spread).normalize_or_zero();
            tf.look_to(-n, Vec3::Y);
            tf.rotate_local_z(p_rot);
        } else if e.lie_flat {
            tf.rotation = base_rot
                * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
                * Quat::from_rotation_z(p_rot);
        } else if matches!(
            e.orientation,
            OrientationAxis::None | OrientationAxis::X | OrientationAxis::Z
        ) {
            tf.rotation = base_rot * Quat::from_rotation_z(p_rot);
        } else if let Some(cam) = cam_pos {
            let look = (cam - world_pos).normalize_or_zero();
            if look.length_squared() > 0.0 {
                tf.look_to(-look, Vec3::Y);
                tf.rotate_local_z(p_rot);
            }
        }
        let particle_start_frame = if e.random_start_frame {
            ((i as u32).wrapping_mul(7).wrapping_add(3) % (e.grid[0].max(1) * e.grid[1].max(1)))
                as f32
        } else {
            e.start_frame
        };
        if use_batched_burst
            && let Some(style) = &batched_style
        {
            let batch_hue = e.hue_ramp.as_ref().map(curve_to_three_hue_stops);
            let batch_lit = if e.use_lighting && !e.additive {
                e.light_multiplier.clamp(0.25, 4.0)
            } else {
                0.0
            };
            particle_batches.push(
                &tex,
                e.additive,
                !e.back_face,
                e.fog_enabled,
                mat_depth_bias,
                batch_hue,
                batch_lit,
                BatchedParticle {
                    style: Arc::clone(style),
                    pos: tf.translation,
                    rot: tf.rotation,
                    scale: Vec2::new(w0, h0),
                    age: init_age,
                    lifespan: p_life,
                    emitter_age: 0.0,
                    emitter_duration: e.group_timeout.max(e.lifespan).max(0.1),
                    velocity: body_rot * (p_traj + shape_vel),
                    buoyancy_vel: 0.0,
                    init_size: e.size.sample(0.0).max(0.01),
                    init_x_scale: e.x_scale.sample(0.0).max(0.01),
                    init_y_scale: e.y_scale.sample(0.0).max(0.01),
                    attractor_pos,
                    chase_target,
                    follow,
                    follow_offset: offset_vec + body_rot * spread,
                    follow_disp: Vec3::ZERO,
                    base_rot,
                    rot_2d: p_rot,
                    delta_rot_2d: p_drot,
                    pivot_applied: Vec3::ZERO,
                    start_frame: particle_start_frame,
                    ground_y,
                },
                commands,
                meshes,
                soft_materials,
            );
            continue;
        }
        let init_fade = if e.additive { c0[3].clamp(0.0, 1.0) } else { 1.0 };
        let base_mat = StandardMaterial {
            base_color: Color::srgba(
                c0[0] * weapon_tint[0] * e.bloom_boost * init_fade,
                c0[1] * weapon_tint[1] * e.bloom_boost * init_fade,
                c0[2] * weapon_tint[2] * e.bloom_boost * init_fade,
                if e.additive { 1.0 } else { c0[3] },
            ),
            base_color_texture: Some(tex.clone()),
            emissive: LinearRgba::BLACK,
            uv_transform,
            unlit: e.additive || !e.use_lighting,
            fog_enabled: e.fog_enabled,
            alpha_mode,
            depth_bias: mat_depth_bias,
            cull_mode: mat_cull,
            ..default()
        };
        let bb_mat = if needs_soft_ext {
            let mask_scale = Vec2::new(
                1.0 / e.grid[0].max(1) as f32,
                1.0 / e.grid[1].max(1) as f32,
            );
            BillboardMat::Soft(soft_materials.add(SoftParticleMaterial {
                base: base_mat,
                extension: {
                    let (use_hue, hue0, hue1, hue2) = match e.hue_ramp.as_ref() {
                        Some(ramp) => {
                            let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
                            (1u32, h0, h1, h2)
                        }
                        None => (
                            0u32,
                            Vec4::new(0.0, 0.0, 0.0, 0.0),
                            Vec4::new(0.5, 0.5, 0.5, 0.5),
                            Vec4::new(1.0, 1.0, 1.0, 1.0),
                        ),
                    };
                    let mask_mode = if gpu_mask_tex.is_some() {
                        if e.alpha_test_ref.is_some() { 2u32 } else { 1u32 }
                    } else {
                        0u32
                    };
                    let init_erode = e
                        .alpha_test_ref
                        .as_ref()
                        .map_or(0.0, |c| c.sample(0.0).clamp(0.0, 1.0));
                    let lit_intensity = if e.use_lighting && !e.additive {
                        e.light_multiplier.clamp(0.25, 4.0)
                    } else {
                        0.0
                    };
                    SoftParticleExt {
                        max_depth: e.soft_particle_depth,
                        is_additive: u32::from(e.additive),
                        sharpness: e.soft_particle_sharpness,
                        blur_factor: e.blur_factor,
                        normal_curvature: e.normal_curvature,
                        reflect_strength: if e.reflect { 1.0 } else { 0.0 },
                        has_mask: mask_mode,
                        tex2_atlassed: u32::from(e.texture2_atlassed)
                        | (u32::from(e.texture2_anim_blend) << 1),
                        mask_uv_scale: mask_scale,
                        mask_uv_offset: uv_transform.translation,
                        hue0,
                        hue1,
                        hue2,
                        use_hue_ramp: use_hue,
                        bloom_gain: 1.0,
                        erode_threshold: init_erode,
                        lit_intensity,
                        mask_texture: gpu_mask_tex.clone(),
                    }
                },
            }))
        } else {
            BillboardMat::Standard(materials.add(base_mat))
        };
        let mut ent = commands.spawn((
            Mesh3d(quad.clone()),
            tf,
            Visibility::Visible,
            NotShadowCaster,
            FxBillboard {
                age: init_age,
                delay: 0.0,
                lifespan: p_life,
                velocity: body_rot * (p_traj + shape_vel),
                buoyancy_vel: 0.0,
                buoyancy_curve: e.buoyancy_curve.clone(),
                drag_curve: e.drag_curve.clone(),
                trajectory_curve: e.trajectory_curve.clone(),
                attractor_pos,
                attractor_strength: e.attractor_strength,
                collide_with_attractor: e.collide_with_attractor,
                chase_target,
                death_burst: death_tex.as_ref().map(|dt| DeathBurst {
                    texture: dt.clone(),
                    quad: quad.clone(),
                    additive: e.death_burst_additive,
                    lifespan: e.death_burst_lifespan,
                    scale: e.death_burst_scale,
                    color: e.death_burst_color,
                }),
                follow,
                follow_offset: offset_vec + body_rot * spread,
                follow_disp: Vec3::ZERO,
                base_rot,
                lie_flat: e.lie_flat,
                lock_rotation: e.lock_rotation,
                link_to_camera: e.link_to_camera,
                resize_each_update: e.resize_each_update,
                scale_each_update: e.scale_each_update,
                distance_scale_adj: e.distance_scale_adj,
                scale_clamp_distance: e.scale_clamp_distance,
                alpha_test_ref: e.alpha_test_ref.clone(),
                alpha_threshold_range: e.alpha_threshold_range,
                alpha_ref_uses_emitter_lifespan: e.alpha_ref_uses_emitter_lifespan,
                emitter_age: 0.0,
                emitter_duration: e.group_timeout.max(e.lifespan).max(0.1),
                wind_multiplier: e.wind_multiplier,
                orientation: e.orientation,
                align_to_trajectory: e.align_to_trajectory,
                rot_2d: p_rot,
                delta_rot_2d: p_drot,
                u_pivot: e.u_pivot_offset,
                v_pivot: e.v_pivot_offset,
                pivot_applied: Vec3::ZERO,
                size: e.size.clone(),
                x_scale: e.x_scale.clone(),
                y_scale: e.y_scale.clone(),
                init_size: e.size.sample(0.0).max(0.01),
                init_x_scale: e.x_scale.sample(0.0).max(0.01),
                init_y_scale: e.y_scale.sample(0.0).max(0.01),
                emitter_scale: [e.scale[0], e.scale[1]],
                color: e.color.clone(),
                animated_tint: e.animated_tint.clone(),
                tint: weapon_tint,
                bloom_boost: e.bloom_boost,
                motion: e.motion.clone(),
                grid: e.grid,
                texture_number: e.texture_number,
                start_frame: particle_start_frame,
                frame_move_dir: e.frame_move_dir,
                anim_speed: e.anim_speed,
                additive: e.additive,
                src_one: e.src_one,
                min_camera_dist: e.min_camera_dist,
                max_camera_dist: e.max_camera_dist,
                alpha_falloff: e.alpha_falloff,
                far_alpha_falloff: e.far_alpha_falloff,
                collision_response: e.collision_response,
                ground_y,
                material: match &bb_mat {
                    BillboardMat::Standard(h) => BillboardMat::Standard(h.clone()),
                    BillboardMat::Soft(h) => BillboardMat::Soft(h.clone()),
                },
            },
        ));
        match bb_mat {
            BillboardMat::Standard(h) => {
                ent.insert(MeshMaterial3d(h));
            }
            BillboardMat::Soft(h) => {
                ent.insert(MeshMaterial3d(h));
            }
        }
        let ent_id = ent.id();
        if e.hide_on_stop {
            inst.owned.push(ent_id);
        }
        if i == 0
            && let Some(tr) = &e.transformer
        {
            inst.transformers.push(ActiveTransformer {
                entity: ent_id,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
    }
    if is_continuous {
        let emit_dur = if let Some((chan_dur, chan_int)) = inst.channel {
            if inst.on_hit {
                chan_int.clamp(0.4, 4.0)
            } else {
                chan_dur.clamp(0.5, 16.0)
            }
        } else if e.group_timeout > 0.0 {
            e.group_timeout.clamp(0.2, 2.0)
        } else {
            1.0
        };
        let interval = (e.emit_frequency * e.update_rate_mult).clamp(0.016, 1.5);
        let caster_entity = bodies
            .iter()
            .find(|(_, b, _, _)| b.0 == inst.caster)
            .map(|(ent, _, _, _)| ent);
        let ce_ent = commands
            .spawn(FxContinuousEmitter {
                caster_id: inst.owner_caster,
                caster_entity,
                ability: inst.ability,
                is_channel: inst.channel.is_some(),
                age: 0.0,
                duration: emit_dur,
                interval,
                accum: 0.0,
                emitter: e.clone(),
                follow,
                chase_target,
                link_children: e.link_children,
                tint: weapon_tint,
                base_pos: pos,
                last_origin: Some(pos),
                ground_y,
                body_rot,
                offset_vec,
                texture: tex,
                death_tex,
                gpu_mask_tex,
                batched_style,
                quad: quad.clone(),
                emitted_total: count,
                seq: count,
            })
            .id();
        inst.owned.push(ce_ent);
        if !e.name.is_empty() {
            inst.nodes.insert(e.name.to_ascii_lowercase(), ce_ent);
        }
    }
}

/// Starts an effect at a place in the world, on no unit: a cutscene's
/// `Play VFX` on an actor the sim does not hold. Answers its entity, so the
/// scene's `Stop Character VFX` can end it.
pub fn spawn_world_fx(commands: &mut Commands, fx: ResolvedFx, at: Vec3) -> Entity {
    spawn_sub_fx_instance(
        commands,
        Arc::new(fx),
        EntityId(u32::MAX),
        None,
        AbilityId(0),
        at,
    )
}

fn spawn_sub_fx_instance(
    commands: &mut Commands,
    sub_fx: Arc<ResolvedFx>,
    caster: EntityId,
    target: Option<EntityId>,
    ability: AbilityId,
    anchor: Vec3,
) -> Entity {
    let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let run_time = if sub_fx.master_timeout > 0.0 {
        sub_fx.master_timeout.clamp(0.5, 4.0)
    } else {
        1.5
    };
    let debris_picks = build_debris_picks(&sub_fx, seed);
    let mut initial_events = vec![FxEvent::FxStart];
    if !sub_fx.master_name.is_empty() {
        initial_events.push(FxEvent::Started(sub_fx.master_name.clone()));
    }
    let group_names = build_group_names(&sub_fx);
    commands.spawn(FxInstance {
        spec: sub_fx,
        owner_caster: caster,
        caster,
        target,
        ability,
        on_hit: false,
        channel: None,
        anchor_override: Some(anchor),
        ground_pos: Some(anchor),
        age: 0.0,
        tick_accum: 0.0,
        tick_count: 0,
        oneshot_fired: false,
        sounds_fired: false,
        start_delay: 0.0,
        started: true,
        implicit_applied: true,
        stopping: false,
        max_age: run_time,
        target_bone_override: None,
        nodes: HashMap::new(),
        node_world: HashMap::new(),
        node_materials: HashMap::new(),
        fired: HashSet::new(),
        group_names,
        events: initial_events,
        group_timeouts: Vec::new(),
        node_timeouts: Vec::new(),
        pending: Vec::new(),
        movers: Vec::new(),
        facing_dummies: Vec::new(),
        transformers: Vec::new(),
        arcs: Vec::new(),
        faders: Vec::new(),
        owned: Vec::new(),
        debris_picks,
    })
    .id()
}

fn random_in_radius(center: Vec3, radius: [f32; 3], seq: u32) -> Vec3 {
    let h1 = ((seq.wrapping_mul(2654435761)) as f32) / u32::MAX as f32;
    let h2 = ((seq.wrapping_mul(2246822519) ^ 0x9e37_79b9) as f32) / u32::MAX as f32;
    let angle = h1 * std::f32::consts::TAU;
    let dist = h2.sqrt();
    let rx = radius[0].min(8.0);
    let rz = radius[2].min(8.0);
    Vec3::new(
        center.x + angle.cos() * dist * rx,
        center.y,
        center.z + angle.sin() * dist * rz,
    )
}

fn spawn_sub_fx_spawner(
    commands: &mut Commands,
    inst: &mut FxInstance,
    sp: &ResolvedSubFxSpawner,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    if !sp.name.is_empty() {
        inst.events.push(FxEvent::Started(sp.name.clone()));
    }
    let center = if let Some(parent_name) = sp.attach_to_node.as_deref()
        && let Some((pp, _)) = resolve_node_world(inst, parent_name, places)
    {
        pp
    } else if let Some(gp) = inst.ground_pos
        && inst.target.is_none()
        && sp.attach_target == AttachTarget::Target
    {
        gp
    } else if let Some((pos, _, _, _)) = find_attach(
        sp.attach_target,
        inst.effective_bone(sp.attach_target, &sp.attach_bone),
        inst.caster,
        inst.target,
        bodies,
        places,
    ) {
        pos
    } else {
        return;
    };
    let sub_fx = Arc::new((*sp.sub_fx).clone());
    let first_seq = CAST_COUNTER.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
    for k in 0..2u32 {
        let spot = random_in_radius(center, sp.radius, first_seq.wrapping_add(k));
        spawn_sub_fx_instance(
            commands,
            sub_fx.clone(),
            inst.owner_caster,
            inst.target,
            inst.ability,
            spot,
        );
    }
    let is_continuous = sp.emit_frequency > 0.0 && sp.emit_frequency < 1.5;
    if is_continuous {
        let duration = if let Some((chan_dur, _)) = inst.channel {
            chan_dur.clamp(0.5, 16.0)
        } else if sp.group_timeout > 0.0 {
            sp.group_timeout.clamp(0.5, 6.0)
        } else {
            2.5
        };
        let ent = commands
            .spawn(FxSubSpawner {
                caster_id: inst.owner_caster,
                target: inst.target,
                ability: inst.ability,
                is_channel: inst.channel.is_some(),
                age: 0.0,
                duration,
                interval: sp.emit_frequency.clamp(0.08, 2.0),
                accum: 0.0,
                center,
                radius: sp.radius,
                sub_fx,
                seq: first_seq.wrapping_add(2),
            })
            .id();
        inst.owned.push(ent);
        if !sp.name.is_empty() {
            inst.nodes.insert(sp.name.to_ascii_lowercase(), ent);
        }
    }
}

/// Builds an 8x8 subdivided ground projector mesh draped onto the live area
/// collision/terrain surface so AoE telegraphs conform to hills, ramps, and stairs.
fn build_terrain_projector_mesh(
    base_pos: Vec3,
    base_rot: Quat,
    base_scale: Vec3,
    walk: Option<&Walk>,
    quad: &Handle<Mesh>,
    meshes: &mut Assets<Mesh>,
) -> Handle<Mesh> {
    let Some(walk) = walk.filter(|w| !w.collision.is_empty()) else {
        return quad.clone();
    };
    const N: usize = 8;
    let tf = Transform::from_translation(base_pos)
        .with_rotation(base_rot)
        .with_scale(base_scale);
    let inv_tf = tf.to_matrix().inverse();
    let mut positions = Vec::with_capacity((N + 1) * (N + 1));
    let mut normals = Vec::with_capacity((N + 1) * (N + 1));
    let mut uvs = Vec::with_capacity((N + 1) * (N + 1));
    let mut indices = Vec::with_capacity(N * N * 6);
    for iy in 0..=N {
        let v = iy as f32 / N as f32;
        let ly = v - 0.5;
        for ix in 0..=N {
            let u = ix as f32 / N as f32;
            let lx = u - 0.5;
            let mut world_p = tf.transform_point(Vec3::new(lx, ly, 0.0));
            let area_p = viewer::bevy_to_area(world_p);
            if let Some(area_y) = walk.collision.floor_y_near(area_p, 2.5) {
                let bevy_y = viewer::area_to_bevy(swtor_prep::math::V3::new(
                    area_p.x, area_y, area_p.z,
                ))
                .y;
                if (bevy_y - base_pos.y).abs() <= 2.5 {
                    world_p.y = bevy_y + 0.04;
                }
            }
            let local_p = inv_tf.transform_point3(world_p);
            positions.push(local_p.to_array());
            normals.push([0.0, 0.0, 1.0]);
            uvs.push([u, 1.0 - v]);
        }
    }
    for iy in 0..N {
        for ix in 0..N {
            let a = (iy * (N + 1) + ix) as u32;
            let b = a + 1;
            let c = a + (N + 1) as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let mut mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(bevy::mesh::Indices::U32(indices));
    meshes.add(mesh)
}

#[allow(clippy::too_many_arguments)]
fn spawn_projector_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    p: &ResolvedProjector,
    quad: &Handle<Mesh>,
    install: Option<&SharedInstall>,
    walk: Option<&Walk>,
    cache: &mut FxTextureCache,
    meshes: &mut Assets<Mesh>,
    _materials: &mut Assets<StandardMaterial>,
    decal_materials: &mut Assets<ProjectorDecalMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
    children: &Query<&Children>,
    blades: &Query<&crate::driven::SaberBlade>,
) {
    if !p.name.is_empty() {
        inst.events.push(FxEvent::Started(p.name.clone()));
    }
    // UVSPACE and character-only projectors paint rim/hit flashes and energy
    // shields onto character meshes. Render a Fresnel-modulated translucent
    // decal shell around the target/caster torso with the projector's actual
    // texture and scroll/tile UVs, paired with a subtle local rim PointLight.
    if p.projection_shape.eq_ignore_ascii_case("UVSPACE") || !p.project_on_world {
        if let Some((pos, joint, body, _)) = find_attach(
            p.attach_target,
            if p.attach_bone.is_empty() {
                "vfx_aim01"
            } else {
                &p.attach_bone
            },
            inst.caster,
            inst.target,
            bodies,
            places,
        ) {
            let c0 = p.color.sample(0.5);
            let lumens = (900.0 * p.color_intensity).clamp(300.0, 2800.0);
            let parent_ent = joint.unwrap_or(body);
            let local_tf = if joint.is_some() {
                Transform::from_translation(Vec3::Y * 0.15)
            } else {
                Transform::from_translation(pos + Vec3::Y * 0.15)
            };
            let ent = commands
                .spawn((
                    PointLight {
                        color: Color::srgb(c0[0].max(0.1), c0[1].max(0.1), c0[2].max(0.1)),
                        intensity: lumens,
                        range: 3.2,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    local_tf,
                    FxNode,
                    bevy::camera::visibility::RenderLayers::layer(2),
                    FxPointLight {
                        age: 0.0,
                        delay: 0.0,
                        duration: p.duration.clamp(0.12, 0.6),
                        base_intensity: lumens,
                        fade_in: p.fade_in.clone(),
                        fade_out: p.fade_out.clone(),
                    },
                ))
                .id();
            if joint.is_some() {
                try_add_child(commands, parent_ent, ent);
            }
            inst.owned.push(ent);
            if !p.name.is_empty() {
                inst.nodes.insert(p.name.to_ascii_lowercase(), ent);
            }
            let p_scrolling =
                p.u_scroll != 0.0 || p.v_scroll != 0.0 || p.u_tile != 1.0 || p.v_tile != 1.0;
            let (proj_use_hue, proj_hue0, proj_hue1, proj_hue2) = match p.hue_ramp.as_ref() {
                Some(ramp) => {
                    let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
                    (1u32, h0, h1, h2)
                }
                None => (
                    0u32,
                    Vec4::new(0.0, 0.0, 0.0, 0.0),
                    Vec4::new(0.5, 0.5, 0.5, 0.5),
                    Vec4::new(1.0, 1.0, 1.0, 1.0),
                ),
            };
            if let Some(tex) = cache.texture_projector(
                p.texture.as_deref(),
                None,
                p_scrolling,
                install,
                images,
            ) {
                let shell_mat = decal_materials.add(ProjectorDecalMaterial {
                    base: StandardMaterial {
                        base_color: Color::srgba(
                            c0[0].max(0.05),
                            c0[1].max(0.05),
                            c0[2].max(0.05),
                            (c0[3] * 0.72).clamp(0.05, 0.90),
                        ),
                        base_color_texture: Some(tex),
                        emissive: LinearRgba::BLACK,
                        unlit: true,
                        alpha_mode: if p.additive {
                            AlphaMode::Add
                        } else {
                            AlphaMode::Blend
                        },
                        cull_mode: None,
                        depth_bias: 0.02,
                        ..default()
                    },
                    extension: ProjectorDecalExt {
                        fresnel_edge: 1.4,
                        fresnel_facing: 0.25,
                        is_additive: u32::from(p.additive),
                        intensity: p.color_intensity.clamp(0.25, 2.5),
                        project_two_sided: 1,
                        box_falloff: 0,
                        use_hue_ramp: proj_use_hue,
                        has_layer1: 0,
                        hue0: proj_hue0,
                        hue1: proj_hue1,
                        hue2: proj_hue2,
                        world_to_proj: Mat4::IDENTITY,
                        layer1_blend_mode: 0,
                        layer1_use_hue_ramp: 0,
                        layer1_intensity: 1.0,
                        layer1_uv_scale_offset: Vec4::new(1.0, 1.0, 0.0, 0.0),
                        layer1_color: Vec4::ONE,
                        layer1_hue0: Vec4::ONE,
                        layer1_hue1: Vec4::ONE,
                        layer1_hue2: Vec4::ONE,
                        layer1_texture: None,
                    },
                });
                let shell_dur = p.duration.clamp(0.18, 4.0);
                let u_scroll = p.u_scroll;
                let v_scroll = p.v_scroll;
                let u_tile = p.u_tile;
                let v_tile = p.v_tile;
                let base_intensity = p.color_intensity.clamp(0.25, 2.5);
                let fade_in = p.fade_in.clone();
                let fade_out = p.fade_out.clone();
                // Project directly onto the target/caster's actual skinned armor/body meshes
                // (reusing their exact `Mesh3d` and `SkinnedMesh` handles, zero capsule approximation).
                // One controller entity drives the shared material and is registered in `inst.owned`.
                let controller_ent = commands
                    .spawn((
                        FxNode,
                        FxDecalShell {
                            age: 0.0,
                            duration: shell_dur,
                            u_scroll,
                            v_scroll,
                            u_tile,
                            v_tile,
                            base_intensity,
                            fade_in,
                            fade_out,
                            material: shell_mat.clone(),
                            overlays: Vec::new(),
                        },
                    ))
                    .id();
                inst.owned.push(controller_ent);
                commands.queue(move |world: &mut World| {
                    if world.get_entity(controller_ent).is_err() {
                        return;
                    }
                    let pieces: Vec<Entity> = world
                        .get::<SkinnedBody>(body)
                        .map(|sb| sb.pieces.clone())
                        .unwrap_or_default();
                    let mut overlays = Vec::new();
                    for piece_ent in pieces {
                        let mesh = world.get::<Mesh3d>(piece_ent).cloned();
                        let skin = world
                            .get::<bevy::mesh::skinning::SkinnedMesh>(piece_ent)
                            .cloned();
                        if let Some(m) = mesh {
                            overlays.push((m, skin));
                        }
                    }
                    let mut spawned_overlays = Vec::with_capacity(overlays.len());
                    let decal_layers = bevy::camera::visibility::RenderLayers::from_layers(&[0, 2]);
                    for (m, skin) in overlays {
                        let mut ec = world.spawn((
                            m,
                            MeshMaterial3d(shell_mat.clone()),
                            Transform::IDENTITY,
                            NotShadowCaster,
                            FxNode,
                            decal_layers.clone(),
                            FxDecalOverlay(controller_ent),
                        ));
                        if let Some(s) = skin {
                            ec.insert(s);
                        }
                        let overlay_ent = ec.id();
                        spawned_overlays.push(overlay_ent);
                        if let Ok(mut body_mut) = world.get_entity_mut(body) {
                            body_mut.add_child(overlay_ent);
                        }
                    }
                    if let Some(mut shell) = world.get_mut::<FxDecalShell>(controller_ent) {
                        shell.overlays = spawned_overlays;
                    }
                });
            }
        }
        return;
    }
    if p.texture.as_deref().is_some_and(|t| {
        let lower = t.to_ascii_lowercase();
        lower.ends_with("solidwhite_wrap.dds") || lower.ends_with("/white.dds")
    }) {
        return;
    }
    let p_scrolling = p.u_scroll != 0.0 || p.v_scroll != 0.0 || p.u_tile != 1.0 || p.v_tile != 1.0;
    let Some(tex) = cache.texture_projector(
        p.texture.as_deref(),
        None,
        p_scrolling,
        install,
        images,
    ) else {
        return;
    };
    let (pos, body_rot, offset) = if let Some(parent_name) = p.attach_to_node.as_deref()
        && let Some((pp, pr)) = resolve_node_world(inst, parent_name, places)
    {
        (pp, pr, pr * Vec3::from_array(p.local_offset))
    } else if let Some(anchor) = inst.anchor_override {
        (anchor, Quat::IDENTITY, Vec3::from_array(p.offset))
    } else {
        let Some((pos, _, _, body_rot)) = find_attach(
            p.attach_target,
            inst.effective_bone(p.attach_target, &p.attach_bone),
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        (pos, body_rot, body_rot * Vec3::from_array(p.offset))
    };
    let mut c0 = p.color.sample(0.0);
    if p.use_external_hue
        && let Some(rgb) = bodies
            .iter()
            .find(|(_, b, _, _)| b.0 == inst.owner_caster)
            .and_then(|(body_ent, _, _, _)| {
                children
                    .iter_descendants(body_ent)
                    .find_map(|c| blades.get(c).ok().map(|sb| sb.color))
            })
    {
        c0 = [c0[0] * rgb[0], c0[1] * rgb[1], c0[2] * rgb[2], c0[3]];
    }
    let proj_normal = (body_rot * rot_deg_yxz(p.rotation) * Vec3::Y).normalize_or_zero();
    let angle_deg = proj_normal.dot(Vec3::Y).clamp(-1.0, 1.0).acos().to_degrees();
    let angle_falloff = if p.falloff_angle_stop > p.falloff_angle_start + 0.5 && angle_deg > p.falloff_angle_start {
        (1.0 - (angle_deg - p.falloff_angle_start) / (p.falloff_angle_stop - p.falloff_angle_start))
            .clamp(0.0, 1.0)
    } else {
        1.0
    };
    let ci = p.color_intensity * angle_falloff;
    let (l0_use_hue, l0_h0, l0_h1, l0_h2) = match p.hue_ramp.as_ref() {
        Some(ramp) => {
            let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
            (1u32, h0, h1, h2)
        }
        None => (
            0u32,
            Vec4::new(0.0, 0.0, 0.0, 0.0),
            Vec4::new(0.5, 0.5, 0.5, 0.5),
            Vec4::new(1.0, 1.0, 1.0, 1.0),
        ),
    };
    let ground_y = inst
        .anchor_override
        .map(|a| a.y)
        .or_else(|| {
            find_attach(
                p.attach_target,
                "root",
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(rp, _, _, _)| rp.y)
        })
        .unwrap_or(pos.y);
    let base_pos = Vec3::new(pos.x + offset.x, ground_y + 0.04, pos.z + offset.z);
    let base_rot =
        body_rot * rot_deg_yxz(p.rotation) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let base_scale = Vec3::new(
        p.scale[0].clamp(0.3, 12.0),
        p.scale[1].clamp(0.3, 12.0),
        1.0,
    );
    let proj_volume_scale = Vec3::new(base_scale.x * 0.5, base_scale.y * 0.5, 2.0);
    let world_to_proj = Transform::from_translation(base_pos)
        .with_rotation(base_rot)
        .with_scale(proj_volume_scale)
        .to_matrix()
        .inverse();
    let mat = decal_materials.add(ProjectorDecalMaterial {
        base: StandardMaterial {
            base_color: Color::srgba(c0[0] * ci, c0[1] * ci, c0[2] * ci, c0[3]),
            base_color_texture: Some(tex),
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: if p.additive {
                AlphaMode::Add
            } else {
                AlphaMode::Blend
            },
            cull_mode: if p.project_two_sided {
                None
            } else {
                Some(bevy::render::render_resource::Face::Back)
            },
            ..default()
        },
        extension: ProjectorDecalExt {
            fresnel_edge: 1.0,
            fresnel_facing: 1.0,
            is_additive: u32::from(p.additive),
            intensity: 1.0,
            project_two_sided: u32::from(p.project_two_sided),
            box_falloff: if p.projection_shape.eq_ignore_ascii_case("CYLINDER") {
                3
            } else {
                2
            },
            use_hue_ramp: if p.use_hueing { l0_use_hue } else { 0 },
            has_layer1: 0,
            hue0: l0_h0,
            hue1: l0_h1,
            hue2: l0_h2,
            world_to_proj,
            layer1_blend_mode: 0,
            layer1_use_hue_ramp: 0,
            layer1_intensity: 1.0,
            layer1_uv_scale_offset: Vec4::new(1.0, 1.0, 0.0, 0.0),
            layer1_color: Vec4::ONE,
            layer1_hue0: Vec4::ONE,
            layer1_hue1: Vec4::ONE,
            layer1_hue2: Vec4::ONE,
            layer1_texture: None,
        },
    });
    let ground_mesh = build_terrain_projector_mesh(base_pos, base_rot, base_scale, walk, quad, meshes);
    let ent = commands
        .spawn((
            Mesh3d(ground_mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(base_pos)
                .with_rotation(base_rot)
                .with_scale(base_scale),
            Visibility::Visible,
            NotShadowCaster,
            FxNode,
            ProjectorSurfaceMask {
                speed_tree: p.project_on_speed_tree,
                water: p.project_on_water,
            },
            FxTimedMesh {
                age: 0.0,
                delay: 0.0,
                duration: p.duration,
                base_pos,
                base_scale,
                velocity: Vec3::ZERO,
                delta_rot_3d: Vec3::ZERO,
                delta_rot_local: false,
                buoyancy: 0.0,
                drag: 0.0,
                animated_position: p.animated_position.clone(),
                animated_scale: p.animated_scale.clone(),
                animated_rotation: p.animated_rotation.clone(),
                animated_full_rotation_deg: p.animated_full_rotation_deg.clone(),
                base_rot,
                fade_in: p.fade_in.clone(),
                fade_out: p.fade_out.clone(),
                color: Some(p.color.clone()),
                tint: [p.color_intensity, p.color_intensity, p.color_intensity, 1.0],
                u_scroll: p.u_scroll,
                v_scroll: p.v_scroll,
                u_tile: p.u_tile,
                v_tile: p.v_tile,
                is_opaque: false,
                additive: p.additive,
                material: None,
                decal_material: Some(mat.clone()),
                batched_mesh: None,
            },
        ))
        .id();
    inst.owned.push(ent);
    if let Some(tr) = &p.transformer {
        inst.transformers.push(ActiveTransformer {
            entity: ent,
            tr: tr.clone(),
            age: 0.0,
            last_cycle: 0,
            base_pos: Vec3::ZERO,
            base_rot: Quat::IDENTITY,
            base_scale: Vec3::ONE,
            initialized: false,
        });
    }
    if !p.name.is_empty() {
        inst.nodes.insert(p.name.to_ascii_lowercase(), ent);
    }
    let shape_upper = p.projection_shape.to_ascii_uppercase();
    if shape_upper == "DUAL_PLANAR" || shape_upper == "CYLINDER" {
        let vert_pos = base_pos + Vec3::Y * (base_scale.y * 0.35);
        let vert_rot = body_rot * rot_deg_yxz(p.rotation);
        let vert_ent = commands
            .spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(vert_pos)
                    .with_rotation(vert_rot)
                    .with_scale(base_scale),
                Visibility::Visible,
                NotShadowCaster,
                FxNode,
                FxTimedMesh {
                    age: 0.0,
                    delay: 0.0,
                    duration: p.duration,
                    base_pos: vert_pos,
                    base_scale,
                    velocity: Vec3::ZERO,
                    delta_rot_3d: Vec3::ZERO,
                    delta_rot_local: true,
                    buoyancy: 0.0,
                    drag: 0.0,
                    animated_position: p.animated_position.clone(),
                    animated_scale: p.animated_scale.clone(),
                    animated_rotation: p.animated_rotation.clone(),
                    animated_full_rotation_deg: p.animated_full_rotation_deg.clone(),
                    base_rot: vert_rot,
                    fade_in: p.fade_in.clone(),
                    fade_out: p.fade_out.clone(),
                    color: Some(p.color.clone()),
                    tint: [p.color_intensity, p.color_intensity, p.color_intensity, 1.0],
                    u_scroll: p.u_scroll,
                    v_scroll: p.v_scroll,
                    u_tile: p.u_tile,
                    v_tile: p.v_tile,
                    is_opaque: false,
                    additive: p.additive,
                    material: None,
                    decal_material: None,
                    batched_mesh: None,
                },
            ))
            .id();
        inst.owned.push(vert_ent);
    }
    if let Some(l1) = &p.layer1
        && !l1.texture.as_deref().is_some_and(|t| {
            let lower = t.to_ascii_lowercase();
            lower.ends_with("solidwhite_wrap.dds") || lower.ends_with("/white.dds")
        })
        && let Some(tex1) = cache.texture_projector(
            l1.texture.as_deref(),
            None,
            l1.u_scroll != 0.0 || l1.v_scroll != 0.0 || l1.u_tile != 1.0 || l1.v_tile != 1.0,
            install,
            images,
        )
    {
        let lc0 = l1.color.sample(0.0);
        let lci = l1.color_intensity;
        let (l1_use_hue, l1_h0, l1_h1, l1_h2) = match l1.hue_ramp.as_ref() {
            Some(ramp) => {
                let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
                (1u32, h0, h1, h2)
            }
            None => (
                0u32,
                Vec4::new(0.0, 0.0, 0.0, 0.0),
                Vec4::new(0.5, 0.5, 0.5, 0.5),
                Vec4::new(1.0, 1.0, 1.0, 1.0),
            ),
        };
        let static_l1 = l1.animated_position.is_none()
            && l1.animated_scale.is_none()
            && l1.animated_rotation.is_none()
            && l1.animated_full_rotation_deg.is_none();
        if static_l1
            && let Some(mut primary_mat) = decal_materials.get_mut(&mat)
        {
            primary_mat.extension.has_layer1 = 1;
            primary_mat.extension.layer1_blend_mode = if l1.additive { 0 } else { 1 };
            primary_mat.extension.layer1_use_hue_ramp = l1_use_hue;
            primary_mat.extension.layer1_intensity = lci;
            primary_mat.extension.layer1_uv_scale_offset =
                Vec4::new(l1.u_tile, l1.v_tile, 0.0, 0.0);
            primary_mat.extension.layer1_color = Vec4::from_array(lc0);
            primary_mat.extension.layer1_hue0 = l1_h0;
            primary_mat.extension.layer1_hue1 = l1_h1;
            primary_mat.extension.layer1_hue2 = l1_h2;
            primary_mat.extension.layer1_texture = Some(tex1);
            return;
        }
        let mat1 = decal_materials.add(ProjectorDecalMaterial {
            base: StandardMaterial {
                base_color: Color::srgba(lc0[0] * lci, lc0[1] * lci, lc0[2] * lci, lc0[3]),
                base_color_texture: Some(tex1),
                emissive: LinearRgba::BLACK,
                unlit: true,
                alpha_mode: if l1.additive {
                    AlphaMode::Add
                } else {
                    AlphaMode::Blend
                },
                cull_mode: None,
                ..default()
            },
            extension: ProjectorDecalExt {
                fresnel_edge: 1.0,
                fresnel_facing: 1.0,
                is_additive: u32::from(l1.additive),
                intensity: 1.0,
                project_two_sided: 1,
                box_falloff: if p.projection_shape.eq_ignore_ascii_case("CYLINDER") {
                    3
                } else {
                    2
                },
                use_hue_ramp: l1_use_hue,
                has_layer1: 0,
                hue0: l1_h0,
                hue1: l1_h1,
                hue2: l1_h2,
                world_to_proj,
                layer1_blend_mode: 0,
                layer1_use_hue_ramp: 0,
                layer1_intensity: 1.0,
                layer1_uv_scale_offset: Vec4::new(1.0, 1.0, 0.0, 0.0),
                layer1_color: Vec4::ONE,
                layer1_hue0: Vec4::ONE,
                layer1_hue1: Vec4::ONE,
                layer1_hue2: Vec4::ONE,
                layer1_texture: None,
            },
        });
        let ent1 = commands
            .spawn((
                Mesh3d(ground_mesh),
                MeshMaterial3d(mat1.clone()),
                Transform::from_translation(base_pos + Vec3::Y * 0.006)
                    .with_rotation(base_rot)
                    .with_scale(base_scale),
                Visibility::Visible,
                NotShadowCaster,
                FxNode,
                FxTimedMesh {
                    age: 0.0,
                    delay: 0.0,
                    duration: p.duration,
                    base_pos: base_pos + Vec3::Y * 0.006,
                    base_scale,
                    velocity: Vec3::ZERO,
                    delta_rot_3d: Vec3::ZERO,
                    delta_rot_local: true,
                    buoyancy: 0.0,
                    drag: 0.0,
                    animated_position: l1
                        .animated_position
                        .clone()
                        .or_else(|| p.animated_position.clone()),
                    animated_scale: l1.animated_scale.clone().or_else(|| p.animated_scale.clone()),
                    animated_rotation: l1
                        .animated_rotation
                        .clone()
                        .or_else(|| p.animated_rotation.clone()),
                    animated_full_rotation_deg: l1
                        .animated_full_rotation_deg
                        .clone()
                        .or_else(|| p.animated_full_rotation_deg.clone()),
                    base_rot,
                    fade_in: p.fade_in.clone(),
                    fade_out: p.fade_out.clone(),
                    color: Some(l1.color.clone()),
                    tint: [lci, lci, lci, 1.0],
                    u_scroll: l1.u_scroll,
                    v_scroll: l1.v_scroll,
                    u_tile: l1.u_tile,
                    v_tile: l1.v_tile,
                    is_opaque: false,
                    additive: l1.additive,
                    material: None,
                    decal_material: Some(mat1),
                    batched_mesh: None,
                },
            ))
            .id();
        inst.owned.push(ent1);
    }
}

fn spawn_light_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    l: &ResolvedLight,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let pos = if let Some(parent_name) = l.attach_to_node.as_deref()
        && let Some((pp, _)) = resolve_node_world(inst, parent_name, places)
    {
        pp
    } else if let Some(anchor) = inst.anchor_override {
        anchor + Vec3::Y * 0.5
    } else {
        let Some((pos, _, _, _)) = find_attach(
            l.attach_target,
            &l.attach_bone,
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        pos
    };
    let light_eval = crate::fx_eval::eval_light_params(
        l.intensity,
        l.range,
        l.falloff_map.is_some() || l.illum_map.is_some() || l.ramp_map.is_some(),
        l.inner_angle,
        l.outer_angle,
    );
    let lumens = light_eval.lumens;
    let range = light_eval.range_m;
    let color = Color::srgb(l.color[0], l.color[1], l.color[2]);
    let light_comp = FxPointLight {
        age: 0.0,
        delay: 0.0,
        duration: l.duration.max(0.05),
        base_intensity: lumens,
        fade_in: l.fade_in.clone(),
        fade_out: l.fade_out.clone(),
    };
    let char_only = (l.do_characters || l.do_caster || l.do_target)
        && !l.do_granny
        && !l.do_heightmaps
        && !l.do_water
        && !l.do_speed_tree;
    let light_radius = if l.do_specular && l.do_bump {
        0.06
    } else if l.do_specular {
        0.08
    } else {
        0.45
    };
    let ent = if l.is_spot {
        let outer = light_eval.outer_angle_rad;
        let inner = light_eval.inner_angle_rad;
        let spot_rot = find_attach(
            AttachTarget::Target,
            "vfx_aim01",
            inst.caster,
            inst.target,
            bodies,
            places,
        )
        .map(|(to, _, _, _)| (to - pos).normalize_or_zero())
        .filter(|dir| dir.length_squared() > 1e-4)
        .map(|dir| Transform::from_translation(pos).looking_to(dir, Vec3::Y).rotation)
        .unwrap_or_else(|| {
            Transform::from_translation(pos)
                .looking_to(Vec3::NEG_Y, Vec3::Z)
                .rotation
        });
        let mut ec = commands.spawn((
            SpotLight {
                color,
                intensity: lumens * 2.0,
                range,
                radius: light_radius,
                inner_angle: inner,
                outer_angle: outer,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(pos).with_rotation(spot_rot),
            FxNode,
            light_comp,
        ));
        if char_only {
            ec.insert(bevy::camera::visibility::RenderLayers::layer(2));
        }
        ec.id()
    } else {
        let mut ec = commands.spawn((
            PointLight {
                color,
                intensity: lumens,
                range,
                radius: light_radius,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(pos),
            FxNode,
            light_comp,
        ));
        if char_only {
            ec.insert(bevy::camera::visibility::RenderLayers::layer(2));
        }
        ec.id()
    };
    inst.owned.push(ent);
    if !l.name.is_empty() {
        inst.nodes.insert(l.name.to_ascii_lowercase(), ent);
        inst.events.push(FxEvent::Started(l.name.clone()));
    }
}

type LightningStripData = (
    Vec<[f32; 3]>,
    Vec<[f32; 3]>,
    Vec<[f32; 2]>,
    Vec<[f32; 4]>,
    Vec<u32>,
);

#[allow(clippy::too_many_arguments)]
fn build_lightning_strip_data(
    from: Vec3,
    to: Vec3,
    cam_pos: Option<Vec3>,
    width: f32,
    width_shape: Option<&Curve<f32>>,
    tile_dist: f32,
    envelope_min_radius: f32,
    envelope_max_radius: f32,
    envelope_length: f32,
    envelope_shape: Option<&Curve<f32>>,
    cpoint_tension: f32,
    envelope_width_amt: f32,
    envelope_height_amt: f32,
    envelope_depth_amt: f32,
    tessellation_dist: f32,
    cpoint_spacing: f32,
    rise_offset: f32,
    travel_offset: f32,
    sim_influence: Option<&Curve<f32>>,
    rotate_angle: f32,
    random_width_percent: f32,
    length_color: Option<&Curve<[f32; 4]>>,
    color_ramp_start: f32,
    color_range: f32,
    uv_v_offset: f32,
    tint: [f32; 4],
    seed: u32,
) -> LightningStripData {
    let span = to - from;
    let len = span.length().max(0.05);
    let step_len = cpoint_spacing.min(tessellation_dist.max(0.2)).max(0.18);
    let segs: usize = ((len / step_len).round() as usize).clamp(8, 48);
    let dir = span / len;
    let base_side = if dir.y.abs() < 0.9 {
        dir.cross(Vec3::Y).normalize_or_zero()
    } else {
        dir.cross(Vec3::X).normalize_or_zero()
    };
    let base_up = base_side.cross(dir).normalize_or_zero();
    let (sr, cr) = rotate_angle.sin_cos();
    let side = base_side * cr + base_up * sr;
    let up = -base_side * sr + base_up * cr;
    let base_jitter = if envelope_max_radius > 0.01 {
        (envelope_max_radius * 0.45).clamp(0.04, 0.75)
    } else {
        (len * 0.05).clamp(0.04, 0.35)
    };
    let min_jitter = (envelope_min_radius * 0.45).clamp(0.0, base_jitter);
    let rand_w = 1.0 + (fx_hash_f32(seed, 31) * 2.0 - 1.0) * random_width_percent;
    let base_half_w = (width * rand_w).clamp(0.02, 0.28);
    let v_tiles = if tile_dist > 0.01 {
        (len / tile_dist.max(0.5)).clamp(1.0, 12.0)
    } else {
        (len / 2.0).clamp(1.0, 12.0)
    };

    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let u = i as f32 / segs as f32;
        let mut p = from.lerp(to, u);
        if i > 0 && i < segs {
            let u_env = if envelope_length > 0.01 {
                (u * len / envelope_length).clamp(0.0, 1.0)
            } else {
                u
            };
            let env_mult = envelope_shape
                .map(|c| c.sample(u_env).clamp(0.0, 2.0))
                .unwrap_or_else(|| (u * std::f32::consts::PI).sin());
            let sim_mult = sim_influence
                .map(|c| c.sample(u).clamp(0.0, 2.0))
                .unwrap_or(1.0);
            let jitter_amp = (min_jitter + (base_jitter - min_jitter) * env_mult).clamp(0.0, 0.85);
            let h1 = ((seed.wrapping_mul(2654435761) ^ (i as u32 * 374761393)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let h2 = ((seed.wrapping_mul(2246822519) ^ (i as u32 * 668265263)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let h3 = ((seed.wrapping_mul(3266489917) ^ (i as u32 * 2246822519)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
            p += side * (h1 * jitter_amp * envelope_width_amt)
                + up * (h2 * jitter_amp * envelope_height_amt + rise_offset * env_mult * sim_mult)
                + dir * ((h3 * jitter_amp * 0.35 * envelope_depth_amt) + travel_offset * env_mult * sim_mult);
        }
        pts.push(p);
    }
    if cpoint_tension > 0.05 && pts.len() >= 4 {
        let smooth = (cpoint_tension / (1.0 + cpoint_tension)).clamp(0.0, 0.65);
        let orig = pts.clone();
        for i in 1..(pts.len() - 1) {
            let avg = (orig[i - 1] + orig[i + 1]) * 0.5;
            pts[i] = orig[i].lerp(avg, smooth * 0.5);
        }
    }

    let mut positions = Vec::with_capacity((segs + 1) * 2);
    let mut normals = Vec::with_capacity((segs + 1) * 2);
    let mut uvs = Vec::with_capacity((segs + 1) * 2);
    let mut colors = Vec::with_capacity((segs + 1) * 2);
    let mut indices = Vec::with_capacity(segs * 6);

    // Camera-facing billboarded lightning ribbon so arcs stay crisp with no X-plane seam.
    for (i, &p) in pts.iter().enumerate() {
        let u = i as f32 / segs as f32;
        let tangent = if i == 0 {
            (pts[1] - pts[0]).normalize_or_zero()
        } else if i == segs {
            (pts[segs] - pts[segs - 1]).normalize_or_zero()
        } else {
            (pts[i + 1] - pts[i - 1]).normalize_or_zero()
        };
        let to_cam = cam_pos
            .map(|c| (c - p).normalize_or_zero())
            .unwrap_or(Vec3::Y);
        let axis = tangent.cross(to_cam).normalize_or_zero();
        let axis = if axis.length_squared() > 1e-4 {
            axis
        } else {
            side
        };
        let shape_mult = width_shape
            .map(|c| c.sample(u).clamp(0.1, 2.5))
            .unwrap_or(1.0);
        let half_w = (base_half_w * shape_mult).clamp(0.015, 0.32);
        let vc = length_color
            .map(|c| c.sample((color_ramp_start + u * color_range).clamp(0.0, 1.0)))
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        let col = [
            vc[0] * tint[0],
            vc[1] * tint[1],
            vc[2] * tint[2],
            vc[3] * tint[3],
        ];
        positions.push((p - axis * half_w).to_array());
        positions.push((p + axis * half_w).to_array());
        normals.push(to_cam.to_array());
        normals.push(to_cam.to_array());
        uvs.push([0.0, u * v_tiles + uv_v_offset]);
        uvs.push([1.0, u * v_tiles + uv_v_offset]);
        colors.push(col);
        colors.push(col);
    }
    for i in 0..segs as u32 {
        let a = i * 2;
        let b = a + 1;
        let c = a + 2;
        let d = a + 3;
        indices.extend_from_slice(&[a, b, c, b, d, c]);
    }

    (positions, normals, uvs, colors, indices)
}

#[allow(clippy::too_many_arguments)]
fn spawn_lightning_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    zap: &ResolvedLightning,
    install: Option<&SharedInstall>,
    cache: &mut FxTextureCache,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let Some((from, from_entity)) = zap
        .source_node
        .as_deref()
        .and_then(|n| {
            let ent = inst.nodes.get(&n.to_ascii_lowercase()).copied();
            resolve_node_world(inst, n, places).map(|(p, _)| (p, ent))
        })
        .or_else(|| {
            find_attach(
                zap.source_target,
                &zap.source_bone,
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(p, e, _, _)| (p, e))
        })
    else {
        return;
    };
    let same_actor_target = inst.target.is_none() || inst.target == Some(inst.caster);
    let Some((to, to_entity)) = zap
        .dest_node
        .as_deref()
        .and_then(|n| {
            let ent = inst.nodes.get(&n.to_ascii_lowercase()).copied();
            resolve_node_world(inst, n, places).map(|(p, _)| (p, ent))
        })
        .or_else(|| {
            // If an explicit dest_node was named (e.g. a projectile dummy) and
            // is not alive, never fall back to the caster's own feet.
            if zap.dest_node.is_some()
                && (zap.dest_target == AttachTarget::Caster || same_actor_target)
            {
                return None;
            }
            // Avoid tethering a caster-muzzle lightning arc straight down to
            // the caster's own root/feet when self-targeted with no dest bone.
            if zap.source_target == AttachTarget::Caster
                && (zap.dest_target == AttachTarget::Caster || same_actor_target)
                && zap.dest_bone.is_empty()
            {
                return None;
            }
            find_attach(
                zap.dest_target,
                &zap.dest_bone,
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(p, e, _, _)| (p, e))
        })
    else {
        return;
    };
    if (to - from).length() < 0.05 {
        return;
    }
    let tex = cache.texture_opt(
        zap.texture.as_deref(),
        zap.hue_ramp.as_ref(),
        install,
        images,
    );
    let is_smoke = zap
        .texture
        .as_deref()
        .is_some_and(|t| t.to_ascii_lowercase().contains("/smoke/"));
    let base_c = if zap.hue_ramp.is_some() {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        zap.color.sample(0.5)
    };
    let dyn_c = zap
        .dynamic_color
        .as_ref()
        .map(|dc| dc.sample(0.5))
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
    let c = [
        base_c[0] * dyn_c[0],
        base_c[1] * dyn_c[1],
        base_c[2] * dyn_c[2],
        base_c[3] * dyn_c[3],
    ];
    let mat = if is_smoke {
        materials.add(StandardMaterial {
            base_color: Color::srgba(c[0], c[1], c[2], (c[3] * 0.25).clamp(0.05, 0.35)),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        })
    } else if zap.use_alpha_blend {
        materials.add(StandardMaterial {
            base_color: Color::srgba(c[0], c[1], c[2], c[3]),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        })
    } else {
        let hdr = zap.bloom_boost;
        let fade = c[3].clamp(0.0, 1.0);
        materials.add(StandardMaterial {
            base_color: Color::srgba(
                c[0] * hdr * fade,
                c[1] * hdr * fade,
                c[2] * hdr * fade,
                1.0,
            ),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            ..default()
        })
    };
    let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let width = (zap.width * 0.6).clamp(0.03, 0.22);
    if !zap.name.is_empty()
        && let Some(prev_ent) = inst.nodes.remove(&zap.name.to_ascii_lowercase())
    {
        commands.entity(prev_ent).try_despawn();
    }
    let beam_duration = if let Some((chan_dur, chan_int)) = inst.channel {
        if zap.when_to_start == FxTrigger::OnFxTick {
            (chan_int + 0.08).clamp(0.2, 1.5)
        } else if inst.on_hit {
            (chan_int + 0.1).max(zap.duration)
        } else if inst.spec.master_timeout <= 0.0 {
            chan_dur
        } else {
            zap.duration.max(0.25)
        }
    } else {
        zap.duration.max(0.25)
    };
    let beam_length_color = if zap.hue_ramp.is_none() && zap.color.keys.len() > 1 {
        Some(zap.color.clone())
    } else {
        None
    };
    let linked_light = zap
        .light_name
        .as_deref()
        .and_then(|ln| inst.nodes.get(&ln.to_ascii_lowercase()).copied());
    if let Some(light_ent) = linked_light
        && zap.additional_light_range > 0.1
    {
        let extra = zap.additional_light_range;
        commands.queue(move |world: &mut World| {
            if let Ok(mut e) = world.get_entity_mut(light_ent)
                && let Some(mut pl) = e.get_mut::<PointLight>()
            {
                pl.range = (pl.range + extra).clamp(1.5, 24.0);
            }
        });
    }
    let beam_additive = !is_smoke && !zap.use_alpha_blend;
    let uv_offset = if zap.random_initial_uv {
        fx_hash_f32(seed, 37)
    } else {
        0.0
    };
    let _ = meshes;
    let beam_ent = commands
        .spawn((
            Transform::IDENTITY,
            NotShadowCaster,
            FxNode,
            FxBeam {
                caster_id: inst.owner_caster,
                ability: inst.ability,
                is_channel: inst.channel.is_some(),
                age: 0.0,
                duration: beam_duration,
                jolt_timer: 0.0,
                seed,
                width,
                width_shape: zap.width_shape.clone(),
                tile_dist: zap.tile_dist,
                envelope_min_radius: zap.envelope_min_radius,
                envelope_max_radius: zap.envelope_max_radius,
                envelope_length: zap.envelope_length,
                envelope_shape: zap.envelope_shape.clone(),
                cpoint_tension: zap.cpoint_tension,
                tessellation_dist: zap.tessellation_dist,
                cpoint_spacing: zap.cpoint_spacing,
                cpoint_recreate_time: zap.cpoint_recreate_time,
                cpoint_rise_per_sec: zap.cpoint_rise_per_sec,
                cpoint_rotate_deg_per_sec: zap.cpoint_rotate_deg_per_sec,
                cpoint_travel_dist_per_sec: zap.cpoint_travel_dist_per_sec,
                cpoint_simulation_influence: zap.cpoint_simulation_influence.clone(),
                random_width_percent: zap.random_width_percent,
                eval_random_width_per_frame: zap.eval_random_width_per_frame,
                eval_uv_scroll_per_frame: zap.eval_uv_scroll_per_frame,
                eval_cpoint_rotate_per_frame: zap.eval_cpoint_rotate_per_frame,
                start_delay: 0.0,
                uv_offset,
                animate_texture: zap.animate_texture,
                texture_anim_timer: zap.texture_anim_timer,
                tex_anim_accum: 0.0,
                envelope_width_amt: zap.envelope_width_amt,
                envelope_height_amt: zap.envelope_height_amt,
                envelope_depth_amt: zap.envelope_depth_amt,
                color: beam_length_color.clone(),
                color_ramp_start: zap.color_ramp_start,
                color_range: zap.color_range,
                dynamic_color: zap.dynamic_color.clone(),
                reset_dynamic_color_on_regen: zap.reset_dynamic_color_on_regen,
                dyn_color_age: 0.0,
                hdr_boost: zap.bloom_boost,
                additive: beam_additive,
                linked_light,
                uv_scroll_rate: zap.uv_scroll_rate,
                material: mat.clone(),
                from_entity,
                to_entity,
                from_pos: from,
                to_pos: to,
            },
        ))
        .id();
    inst.owned.push(beam_ent);
    if inst.spec.chained_multi_target
        && let Some(primary_target) = inst.target
    {
        let mut visited: Vec<EntityId> = vec![inst.caster, primary_target];
        let mut prev_pos = to;
        let mut prev_ent = to_entity;
        for hop in 0..3 {
            let next = bodies
                .iter()
                .filter(|(_, b, _, _)| !visited.contains(&b.0))
                .filter_map(|(_, b, _, xf)| {
                    let chest = xf.translation() + Vec3::Y * 1.1;
                    let d = chest.distance(prev_pos);
                    (d > 0.2 && d <= 10.0).then_some((d, b.0))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, next_id)) = next else {
                break;
            };
            visited.push(next_id);
            let Some((next_pos, next_ent, _, _)) = find_attach(
                AttachTarget::Target,
                &zap.dest_bone,
                inst.caster,
                Some(next_id),
                bodies,
                places,
            ) else {
                break;
            };
            let hop_seed = seed.wrapping_add((hop as u32 + 1) * 7919);
            let hop_ent = commands
                .spawn((
                    Transform::IDENTITY,
                    NotShadowCaster,
                    FxBeam {
                        caster_id: inst.owner_caster,
                        ability: inst.ability,
                        is_channel: inst.channel.is_some(),
                        age: 0.0,
                        duration: beam_duration,
                        jolt_timer: 0.0,
                        seed: hop_seed,
                        width,
                        width_shape: zap.width_shape.clone(),
                        tile_dist: zap.tile_dist,
                        envelope_min_radius: zap.envelope_min_radius,
                        envelope_max_radius: zap.envelope_max_radius,
                        envelope_length: zap.envelope_length,
                        envelope_shape: zap.envelope_shape.clone(),
                        cpoint_tension: zap.cpoint_tension,
                        tessellation_dist: zap.tessellation_dist,
                        cpoint_spacing: zap.cpoint_spacing,
                        cpoint_recreate_time: zap.cpoint_recreate_time,
                        cpoint_rise_per_sec: zap.cpoint_rise_per_sec,
                        cpoint_rotate_deg_per_sec: zap.cpoint_rotate_deg_per_sec,
                        cpoint_travel_dist_per_sec: zap.cpoint_travel_dist_per_sec,
                        cpoint_simulation_influence: zap.cpoint_simulation_influence.clone(),
                        random_width_percent: zap.random_width_percent,
                        eval_random_width_per_frame: zap.eval_random_width_per_frame,
                        eval_uv_scroll_per_frame: zap.eval_uv_scroll_per_frame,
                        eval_cpoint_rotate_per_frame: zap.eval_cpoint_rotate_per_frame,
                        start_delay: if inst
                            .spec
                            .master_clone_start_method
                            .eq_ignore_ascii_case("AFTERDELAY")
                            && inst.spec.master_clone_start_delay > 0.0
                        {
                            (hop as f32 + 1.0) * inst.spec.master_clone_start_delay
                        } else {
                            0.0
                        },
                        uv_offset,
                        animate_texture: zap.animate_texture,
                        texture_anim_timer: zap.texture_anim_timer,
                        tex_anim_accum: 0.0,
                        envelope_width_amt: zap.envelope_width_amt,
                        envelope_height_amt: zap.envelope_height_amt,
                        envelope_depth_amt: zap.envelope_depth_amt,
                        color: beam_length_color.clone(),
                        color_ramp_start: zap.color_ramp_start,
                        color_range: zap.color_range,
                        dynamic_color: zap.dynamic_color.clone(),
                        reset_dynamic_color_on_regen: zap.reset_dynamic_color_on_regen,
                        dyn_color_age: 0.0,
                        hdr_boost: zap.bloom_boost,
                        additive: beam_additive,
                        linked_light: None,
                        uv_scroll_rate: zap.uv_scroll_rate,
                        material: mat.clone(),
                        from_entity: prev_ent,
                        to_entity: next_ent,
                        from_pos: prev_pos,
                        to_pos: next_pos,
                    },
                ))
                .id();
            inst.owned.push(hop_ent);
            prev_pos = next_pos;
            prev_ent = next_ent;
        }
    }
    if !zap.name.is_empty() {
        inst.nodes.insert(zap.name.to_ascii_lowercase(), beam_ent);
        inst.events.push(FxEvent::Started(zap.name.clone()));
    }
}

/// Advances active Fresnel character-decal shells (`UVSPACE` / character projectors).
pub fn step_decal_shells(
    mut commands: Commands,
    time: Res<Time>,
    mut decal_materials: ResMut<Assets<ProjectorDecalMaterial>>,
    mut decal_shells: Query<(Entity, &mut FxDecalShell)>,
    decal_overlays: Query<(Entity, &FxDecalOverlay)>,
) {
    let dt = time.delta_secs();
    for (ov_ent, ov) in &decal_overlays {
        if decal_shells.get(ov.0).is_err() {
            commands.entity(ov_ent).try_despawn();
        }
    }
    for (entity, mut shell) in &mut decal_shells {
        shell.age += dt;
        if shell.age >= shell.duration {
            for ov in shell.overlays.drain(..) {
                commands.entity(ov).try_despawn();
            }
            commands.entity(entity).try_despawn();
            continue;
        }
        let t = (shell.age / shell.duration.max(0.05)).clamp(0.0, 1.0);
        let mut fade = (1.0 - t).powf(0.7);
        if let Some(fi) = &shell.fade_in {
            fade *= fi.sample_at(shell.age, shell.duration).clamp(0.0, 2.0);
        }
        if let Some(fo) = &shell.fade_out {
            fade *= fo.sample_at(shell.age, shell.duration).clamp(0.0, 2.0);
        }
        if let Some(mut mat) = decal_materials.get_mut(&shell.material) {
            mat.extension.intensity = (shell.base_intensity * fade).clamp(0.0, 4.0);
            if shell.u_scroll != 0.0
                || shell.v_scroll != 0.0
                || shell.u_tile != 1.0
                || shell.v_tile != 1.0
            {
                mat.base.uv_transform = bevy::math::Affine2::from_scale_angle_translation(
                    Vec2::new(shell.u_tile, shell.v_tile),
                    0.0,
                    Vec2::new(shell.u_scroll * shell.age, shell.v_scroll * shell.age),
                );
            }
        }
    }
}

/// Advances active billboards, timed meshes, point lights, beams, and trails.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn step_fx(
    mut commands: Commands,
    time: Res<Time>,
    cameras: Query<(&GlobalTransform, Option<&Camera>), With<Camera3d>>,
    places: Query<&GlobalTransform, (Without<FxBillboard>, Without<FxTimedMesh>, Without<FxTrail>)>,
    driven: Query<&crate::driven::Driven>,
    (mut particle_batches, mut trail_batches, mut lightning_batches, mut model_batches, accum_trails, mut meshes): (
        ResMut<FxParticleBatches>,
        ResMut<crate::fx_batches::FxTrailBatches>,
        ResMut<crate::fx_batches::FxLightningBatches>,
        ResMut<crate::fx_batches::FxModelBatches>,
        Res<crate::fx_batches::FxAccumTrailState>,
        ResMut<Assets<Mesh>>,
    ),
    (mut materials, mut soft_materials, mut decal_materials): (
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<SoftParticleMaterial>>,
        ResMut<Assets<ProjectorDecalMaterial>>,
    ),
    mut billboards: Query<(Entity, &mut FxBillboard, &mut Transform, &mut Visibility)>,
    mut timed_meshes: Query<
        (Entity, &mut FxTimedMesh, &mut Transform, &mut Visibility),
        Without<FxBillboard>,
    >,
    mut lights: Query<(Entity, &mut FxPointLight, Option<&mut PointLight>, Option<&mut SpotLight>)>,
    mut beams: Query<(Entity, &mut FxBeam)>,
    mut cont_emitters: Query<(Entity, &mut FxContinuousEmitter)>,
    mut sub_spawners: Query<(Entity, &mut FxSubSpawner)>,
    mut trails: Query<(Entity, &mut FxTrail, Option<&Mesh3d>)>,
) {
    let dt = time.delta_secs();
    let (cam_pos, cam_view_proj) = cameras
        .iter()
        .next()
        .map(|(xf, cam)| {
            let vp = cam.map(|c| c.clip_from_view() * xf.affine().inverse());
            (Some(xf.translation()), vp)
        })
        .unwrap_or((None, None));
    trail_batches.begin_frame();
    lightning_batches.begin_frame();
    model_batches.begin_frame();

    for (entity, mut b, mut tf, mut vis) in &mut billboards {
        b.age += dt;
        if b.age < b.delay {
            continue;
        }
        *vis = Visibility::Visible;
        let t = (b.age - b.delay) / b.lifespan.max(0.01);
        if t >= 1.0 {
            if let Some(db) = b.death_burst.take() {
                let c = db.color;
                let mat = materials.add(StandardMaterial {
                    base_color: Color::srgba(c[0], c[1], c[2], c[3]),
                    base_color_texture: Some(db.texture),
                    emissive: LinearRgba::BLACK,
                    unlit: true,
                    alpha_mode: if db.additive {
                        AlphaMode::Add
                    } else {
                        AlphaMode::Blend
                    },
                    cull_mode: None,
                    ..default()
                });
                let w = (db.scale[0] * 10.0).clamp(0.04, 2.0);
                let h = (db.scale[1] * 10.0).clamp(0.04, 2.0);
                commands.spawn((
                    Mesh3d(db.quad),
                    MeshMaterial3d(mat.clone()),
                    Transform::from_translation(tf.translation).with_scale(Vec3::new(w, h, 1.0)),
                    Visibility::Visible,
                    NotShadowCaster,
                    FxBillboard {
                        age: 0.0,
                        delay: 0.0,
                        lifespan: db.lifespan,
                        velocity: Vec3::ZERO,
                        buoyancy_vel: 0.0,
                        buoyancy_curve: Curve::constant(1.0),
                        drag_curve: Curve::constant(0.0),
                        trajectory_curve: None,
                        attractor_pos: Vec3::ZERO,
                        attractor_strength: 0.0,
                        collide_with_attractor: false,
                        chase_target: None,
                        death_burst: None,
                        follow: None,
                        follow_offset: Vec3::ZERO,
                        follow_disp: Vec3::ZERO,
                        base_rot: Quat::IDENTITY,
                        lie_flat: false,
                        lock_rotation: false,
                        link_to_camera: false,
                        resize_each_update: true,
                        scale_each_update: true,
                        distance_scale_adj: 0.0,
                        scale_clamp_distance: 0.0,
                        alpha_test_ref: None,
                        alpha_threshold_range: 0.1,
                        alpha_ref_uses_emitter_lifespan: false,
                        emitter_age: 0.0,
                        emitter_duration: 1.0,
                        wind_multiplier: 0.0,
                        orientation: OrientationAxis::Xyz,
                        align_to_trajectory: false,
                        rot_2d: 0.0,
                        delta_rot_2d: 0.0,
                        u_pivot: 0.0,
                        v_pivot: 0.0,
                        pivot_applied: Vec3::ZERO,
                        size: Curve {
                            keys: vec![
                                fmt_swtor::fxspec::Keyframe {
                                    t: 0.0,
                                    value: 0.5,
                                    interp: fmt_swtor::fxspec::Interp::Linear,
                                },
                                fmt_swtor::fxspec::Keyframe {
                                    t: 1.0,
                                    value: 1.2,
                                    interp: fmt_swtor::fxspec::Interp::Linear,
                                },
                            ],
                            loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
                            cycle_duration: None,
                        },
                        x_scale: Curve::constant(db.scale[0]),
                        y_scale: Curve::constant(db.scale[1]),
                        init_size: 0.5,
                        init_x_scale: db.scale[0],
                        init_y_scale: db.scale[1],
                        emitter_scale: [1.0, 1.0],
                        color: Curve {
                            keys: vec![
                                fmt_swtor::fxspec::Keyframe {
                                    t: 0.0,
                                    value: c,
                                    interp: fmt_swtor::fxspec::Interp::Linear,
                                },
                                fmt_swtor::fxspec::Keyframe {
                                    t: 1.0,
                                    value: [c[0], c[1], c[2], 0.0],
                                    interp: fmt_swtor::fxspec::Interp::Linear,
                                },
                            ],
                            loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
                            cycle_duration: None,
                        },
                        animated_tint: None,
                        grid: [1, 1],
                        texture_number: 0,
                        tint: [1.0, 1.0, 1.0],
                        bloom_boost: 1.0,
                        motion: None,
                        start_frame: 0.0,
                        frame_move_dir: 1,
                        anim_speed: 0.0,
                        additive: db.additive,
                        src_one: false,
                        min_camera_dist: 0.0,
                        max_camera_dist: 0.0,
                        alpha_falloff: 0.0,
                        far_alpha_falloff: 0.0,
                        collision_response: CollisionResponse::None,
                        ground_y: tf.translation.y - 1.0,
                        material: BillboardMat::Standard(mat),
                    },
                ));
            }
            commands.entity(entity).try_despawn();
            continue;
        }
        b.emitter_age += dt;
        let elapsed = b.age - b.delay;
        if let Some(chase) = b.chase_target
            && let Ok(cxf) = places.get(chase)
        {
            let to_chase = (cxf.translation() - tf.translation).normalize_or_zero();
            let spd = b.velocity.length().max(6.0);
            b.velocity = b.velocity.lerp(to_chase * spd, (dt * 8.0).clamp(0.0, 1.0));
        }
        let traj_vel = b
            .trajectory_curve
            .as_ref()
            .map(|tc| Vec3::from_array(tc.sample_at(elapsed, b.lifespan)) * 10.0)
            .unwrap_or(Vec3::ZERO)
            + b.motion
                .as_ref()
                .map(|m| Vec3::from_array(m.sample_at(elapsed, b.lifespan)) * 10.0)
                .unwrap_or(Vec3::ZERO);
        let wind_vel = if b.wind_multiplier.abs() > 1e-3 {
            Vec3::new(0.45, 0.0, 0.25) * b.wind_multiplier
        } else {
            Vec3::ZERO
        };
        let mut vel_tmp = b.velocity;
        let mut buoy_tmp = b.buoyancy_vel;
        let step_res = crate::fx_eval::step_particle_motion(
            tf.translation - b.pivot_applied,
            &mut vel_tmp,
            &mut buoy_tmp,
            elapsed,
            b.lifespan,
            dt,
            &b.drag_curve,
            &b.buoyancy_curve,
            traj_vel,
            wind_vel,
            b.attractor_pos,
            b.attractor_strength,
            b.collide_with_attractor,
        );
        b.velocity = vel_tmp;
        b.buoyancy_vel = buoy_tmp;
        if step_res.arrived_at_attractor {
            b.age = b.delay + b.lifespan;
        }
        if b.link_to_camera
            && let Some(cam) = cam_pos
        {
            tf.translation = cam + b.follow_offset;
            b.pivot_applied = Vec3::ZERO;
        } else if let Some(target) = b.follow
            && let Ok(xf) = places.get(target)
        {
            b.follow_disp += step_res.delta_pos;
            tf.translation = xf.translation() + b.follow_offset + b.follow_disp;
            b.pivot_applied = Vec3::ZERO;
        } else {
            tf.translation -= b.pivot_applied;
            tf.translation += step_res.delta_pos;
            if b.collision_response != CollisionResponse::None && tf.translation.y < b.ground_y {
                match b.collision_response {
                    CollisionResponse::Bounce => {
                        tf.translation.y = b.ground_y;
                        b.velocity.y = b.velocity.y.abs() * 0.45;
                        b.velocity.x *= 0.8;
                        b.velocity.z *= 0.8;
                    }
                    CollisionResponse::Stop => {
                        tf.translation.y = b.ground_y;
                        b.velocity = Vec3::ZERO;
                    }
                    CollisionResponse::Die => {
                        tf.translation.y = b.ground_y;
                        b.age = b.delay + b.lifespan;
                    }
                    CollisionResponse::None => {}
                }
            }
        }
        tf.rotation = crate::fx_eval::eval_billboard_rotation(
            tf.translation,
            b.velocity + traj_vel,
            b.base_rot,
            b.rot_2d + b.delta_rot_2d * elapsed,
            b.lock_rotation,
            b.lie_flat,
            b.orientation,
            b.align_to_trajectory,
            cam_pos,
            cam_view_proj,
        );
        if b.resize_each_update || b.scale_each_update {
            let sc = crate::fx_eval::eval_billboard_scale(
                elapsed,
                b.lifespan,
                b.resize_each_update,
                b.scale_each_update,
                b.init_size,
                b.init_x_scale,
                b.init_y_scale,
                &b.size,
                &b.x_scale,
                &b.y_scale,
                b.emitter_scale,
                b.distance_scale_adj,
                b.scale_clamp_distance,
                cam_pos.map(|c| (c - tf.translation).length()),
            );
            tf.scale = Vec3::new(sc.x, sc.y, 1.0);
        }
        let w = tf.scale.x;
        let h = tf.scale.y;
        if b.u_pivot.abs() > 1e-4 || b.v_pivot.abs() > 1e-4 {
            let shift = tf.rotation * Vec3::new(-b.u_pivot * 0.5 * w, -b.v_pivot * 0.5 * h, 0.0);
            tf.translation += shift;
            b.pivot_applied = shift;
        } else {
            b.pivot_applied = Vec3::ZERO;
        }
        let base_c = b.color.sample_at(elapsed, b.lifespan);
        let at_c = b
            .animated_tint
            .as_ref()
            .map(|ac| ac.sample_at(elapsed, b.lifespan))
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        let mut c = [
            base_c[0] * at_c[0],
            base_c[1] * at_c[1],
            base_c[2] * at_c[2],
            base_c[3] * at_c[3],
        ];
        let mut erode_thresh = 0.0f32;
        if let Some(atr) = &b.alpha_test_ref {
            let (t_age, t_dur) = if b.alpha_ref_uses_emitter_lifespan {
                (b.emitter_age, b.emitter_duration)
            } else {
                (elapsed, b.lifespan)
            };
            let threshold = atr.sample_at(t_age, t_dur).clamp(0.0, 1.0);
            erode_thresh = threshold;
            let range = b.alpha_threshold_range.max(0.01);
            c[3] = ((c[3] - threshold) / range).clamp(0.0, 1.0);
        }
        let update_bb_mat = |mat: &mut StandardMaterial| {
            let mut soft_fade = 1.0f32;
            if let Some(cam) = cam_pos {
                let cam_dist = (cam - tf.translation).length();
                if b.min_camera_dist > 0.01 && cam_dist < b.min_camera_dist {
                    soft_fade = 0.0;
                } else if b.alpha_falloff > 0.01 {
                    let near_start = b.min_camera_dist;
                    let near_span = b.alpha_falloff.min(2.5);
                    if cam_dist < near_start + near_span {
                        soft_fade *= ((cam_dist - near_start) / near_span).clamp(0.0, 1.0);
                    }
                }
                if b.max_camera_dist > 1.0 {
                    if cam_dist >= b.max_camera_dist {
                        soft_fade = 0.0;
                    } else if b.far_alpha_falloff > 0.01 {
                        let fade_start = (b.max_camera_dist - b.far_alpha_falloff).max(0.0);
                        if cam_dist > fade_start {
                            soft_fade *= ((b.max_camera_dist - cam_dist) / b.far_alpha_falloff)
                                .clamp(0.0, 1.0);
                        }
                    }
                }
            }
            let r = c[0] * b.tint[0] * b.bloom_boost;
            let g = c[1] * b.tint[1] * b.bloom_boost;
            let bl = c[2] * b.tint[2] * b.bloom_boost;
            if b.additive {
                let life_fade = if b.src_one {
                    (c[3] * (1.0 - t * 0.65) * soft_fade).clamp(0.0, 1.0)
                } else {
                    (c[3] * (1.0 - t * 0.5) * soft_fade).clamp(0.0, 1.0)
                };
                mat.base_color = Color::srgba(r * life_fade, g * life_fade, bl * life_fade, 1.0);
            } else {
                mat.base_color = Color::srgba(r, g, bl, (c[3] * soft_fade).clamp(0.0, 1.0));
            }
            mat.uv_transform = flipbook_uv(
                b.grid,
                b.texture_number,
                b.start_frame,
                b.frame_move_dir,
                b.anim_speed,
                elapsed,
                t,
            );
        };
        match &b.material {
            BillboardMat::Standard(h) => {
                if let Some(mut mat) = materials.get_mut(h) {
                    update_bb_mat(&mut mat);
                }
            }
            BillboardMat::Soft(h) => {
                if let Some(mut mat) = soft_materials.get_mut(h) {
                    update_bb_mat(&mut mat.base);
                    if mat.extension.tex2_atlassed != 0 {
                        mat.extension.mask_uv_offset = mat.base.uv_transform.translation;
                    }
                    if mat.extension.has_mask == 2 {
                        mat.extension.erode_threshold = erode_thresh;
                    }
                }
            }
        }
    }

    for (entity, mut tm, mut tf, mut vis) in &mut timed_meshes {
        tm.age += dt;
        if tm.age < tm.delay {
            continue;
        }
        *vis = Visibility::Visible;
        let elapsed = tm.age - tm.delay;
        let t = elapsed / tm.duration.max(0.01);
        if t >= 1.0 {
            commands.entity(entity).try_despawn();
            continue;
        }
        if tm.velocity.length_squared() > 1e-6 || tm.buoyancy.abs() > 1e-4 {
            let buoy = tm.buoyancy;
            let drag = tm.drag;
            tm.velocity.y += buoy * dt;
            if drag > 0.0 {
                tm.velocity *= (1.0 - drag * dt).max(0.0);
            }
            tf.translation += tm.velocity * dt;
        }
        if tm.delta_rot_3d.length_squared() > 1e-6 {
            let dr = tm.delta_rot_3d * dt;
            let dq = Quat::from_euler(EulerRot::YXZ, dr.y, dr.x, dr.z);
            if tm.delta_rot_local {
                tf.rotation *= dq;
            } else {
                tf.rotation = dq * tf.rotation;
            }
        }
        if let Some(anim_p) = &tm.animated_position {
            let pv = anim_p.sample_at(elapsed, tm.duration);
            tf.translation = tm.base_pos + tm.base_rot * Vec3::from_array(pv);
        }
        if let Some(anim_s) = &tm.animated_scale {
            let sv = anim_s.sample_at(elapsed, tm.duration);
            tf.scale = tm.base_scale * Vec3::new(sv[0], sv[1], sv[2]);
        }
        if let Some(anim_fr) = &tm.animated_full_rotation_deg {
            let deg = anim_fr.sample_at(elapsed, tm.duration);
            tf.rotation = tm.base_rot * rot_deg_yxz(deg);
        } else if let Some(anim_r) = &tm.animated_rotation {
            let angle = anim_r.sample_at(elapsed, tm.duration);
            tf.rotation = tm.base_rot * Quat::from_rotation_z(angle);
        }
        let update_tm_mat = |mat: &mut StandardMaterial| {
            if !tm.is_opaque {
                let mut c = tm
                    .color
                    .as_ref()
                    .map(|curve| curve.sample_at(elapsed, tm.duration))
                    .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                c[0] *= tm.tint[0];
                c[1] *= tm.tint[1];
                c[2] *= tm.tint[2];
                c[3] *= tm.tint[3];
                if let Some(fade_in_curve) = &tm.fade_in {
                    c[3] *= fade_in_curve.sample_at(elapsed, tm.duration).clamp(0.0, 1.0);
                }
                if let Some(fade_curve) = &tm.fade_out {
                    c[3] *= fade_curve.sample_at(elapsed, tm.duration).clamp(0.0, 1.0);
                } else if tm.fade_in.is_none() {
                    c[3] *= 1.0 - t * 0.5;
                }
                if tm.additive {
                    let fade = c[3].clamp(0.0, 1.0);
                    mat.base_color = Color::srgba(c[0] * fade, c[1] * fade, c[2] * fade, 1.0);
                } else {
                    mat.base_color = Color::srgba(c[0], c[1], c[2], c[3]);
                }
            }
            if tm.u_scroll != 0.0 || tm.v_scroll != 0.0 || tm.u_tile != 1.0 || tm.v_tile != 1.0 {
                mat.uv_transform = bevy::math::Affine2::from_scale_angle_translation(
                    Vec2::new(tm.u_tile, tm.v_tile),
                    0.0,
                    Vec2::new(tm.u_scroll * elapsed, tm.v_scroll * elapsed),
                );
            }
        };
        if let Some(ref handle) = tm.material
            && let Some(mut mat) = materials.get_mut(handle)
        {
            update_tm_mat(&mut mat);
        }
        if let Some(ref handle) = tm.decal_material
            && let Some(mut mat) = decal_materials.get_mut(handle)
        {
            update_tm_mat(&mut mat.base);
        }
        if let (Some(bmesh), Some(bmat)) = (&tm.batched_mesh, &tm.material) {
            model_batches.submit(crate::fx_batches::ModelBatchEntry {
                mesh: bmesh.clone(),
                material: bmat.clone(),
                transform: *tf,
            });
        }
    }

    for (entity, mut l, point, spot) in &mut lights {
        l.age += dt;
        if l.age < l.delay {
            continue;
        }
        let elapsed = l.age - l.delay;
        let t = elapsed / l.duration.max(0.01);
        if t >= 1.0 {
            commands.entity(entity).try_despawn();
            continue;
        }
        let mut mult = 1.0f32;
        if let Some(fi) = &l.fade_in {
            mult *= fi.sample_at(elapsed, l.duration).clamp(0.0, 2.0);
        }
        if let Some(fo) = &l.fade_out {
            mult *= fo.sample_at(elapsed, l.duration).clamp(0.0, 2.0);
        }
        if l.fade_in.is_none() && l.fade_out.is_none() {
            mult = 1.0 - t;
        }
        if let Some(mut p) = point {
            p.intensity = l.base_intensity * mult;
        }
        if let Some(mut s) = spot {
            s.intensity = l.base_intensity * 2.0 * mult;
        }
    }

    for (entity, mut beam) in &mut beams {
        beam.age += dt;
        if beam.age < beam.start_delay {
            continue;
        }
        beam.dyn_color_age += dt;
        if beam.age >= beam.start_delay + beam.duration {
            commands.entity(entity).try_despawn();
            continue;
        }
        if beam.animate_texture {
            beam.tex_anim_accum += dt;
            if beam.tex_anim_accum >= beam.texture_anim_timer {
                beam.tex_anim_accum -= beam.texture_anim_timer;
                beam.uv_offset = (beam.uv_offset + 0.25).fract();
            }
        }
        let scroll = if beam.eval_uv_scroll_per_frame {
            beam.uv_scroll_rate * (beam.age - beam.start_delay)
        } else {
            0.0
        };
        let uv_v_offset = beam.uv_offset + scroll;
        let beam_tint = if let Some(dc) = &beam.dynamic_color {
            let c = dc.sample_at(beam.dyn_color_age, beam.duration);
            if beam.additive {
                let fade = c[3].clamp(0.0, 1.0);
                [
                    c[0] * beam.hdr_boost * fade,
                    c[1] * beam.hdr_boost * fade,
                    c[2] * beam.hdr_boost * fade,
                    1.0,
                ]
            } else {
                c
            }
        } else if let Some(mat) = materials.get(&beam.material) {
            let lin = mat.base_color.to_linear();
            [lin.red, lin.green, lin.blue, lin.alpha]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        beam.jolt_timer += dt;
        let rebuild_interval = if beam.eval_random_width_per_frame && beam.random_width_percent > 0.0 {
            beam.cpoint_recreate_time.min(0.033)
        } else {
            beam.cpoint_recreate_time
        };
        if beam.jolt_timer >= rebuild_interval {
            beam.jolt_timer = 0.0;
            beam.seed = beam.seed.wrapping_add(1);
            if beam.reset_dynamic_color_on_regen {
                beam.dyn_color_age = 0.0;
            }
            let from = beam
                .from_entity
                .and_then(|e| places.get(e).ok().map(GlobalTransform::translation))
                .unwrap_or(beam.from_pos);
            let to = beam
                .to_entity
                .and_then(|e| places.get(e).ok().map(GlobalTransform::translation))
                .unwrap_or(beam.to_pos);
            beam.from_pos = from;
            beam.to_pos = to;
            if let Some(light_ent) = beam.linked_light {
                let mid = (from + to) * 0.5;
                commands.queue(move |world: &mut World| {
                    if let Ok(mut e) = world.get_entity_mut(light_ent)
                        && let Some(mut tf) = e.get_mut::<Transform>()
                    {
                        tf.translation = mid;
                    }
                });
            }
        }
        let beam_tex = materials
            .get(&beam.material)
            .and_then(|m| m.base_color_texture.clone());
        let (b_pos, b_norm, b_uv, b_col, b_idx) = build_lightning_strip_data(
            beam.from_pos,
            beam.to_pos,
            cam_pos,
            beam.width,
            beam.width_shape.as_ref(),
            beam.tile_dist,
            beam.envelope_min_radius,
            beam.envelope_max_radius,
            beam.envelope_length,
            beam.envelope_shape.as_ref(),
            beam.cpoint_tension,
            beam.envelope_width_amt,
            beam.envelope_height_amt,
            beam.envelope_depth_amt,
            beam.tessellation_dist,
            beam.cpoint_spacing,
            (beam.cpoint_rise_per_sec * beam.age).clamp(-1.5, 1.5),
            (beam.cpoint_travel_dist_per_sec * beam.age).clamp(-1.5, 1.5),
            beam.cpoint_simulation_influence.as_ref(),
            if beam.eval_cpoint_rotate_per_frame {
                (beam.cpoint_rotate_deg_per_sec * beam.age).to_radians()
            } else {
                0.0
            },
            beam.random_width_percent,
            beam.color.as_ref(),
            beam.color_ramp_start,
            beam.color_range,
            uv_v_offset,
            beam_tint,
            beam.seed,
        );
        lightning_batches.submit(
            beam_tex.as_ref(),
            beam.additive,
            &b_pos,
            &b_norm,
            &b_uv,
            &b_col,
            &b_idx,
            &mut commands,
            &mut meshes,
            &mut materials,
        );
    }

    for (entity, mut ce) in &mut cont_emitters {
        ce.age += dt;
        if ce.age >= ce.duration {
            commands.entity(entity).try_despawn();
            continue;
        }
        let (origin, live_rot) = if let Some(f) = ce.follow
            && let Ok(xf) = places.get(f)
        {
            let (_, r, p) = xf.to_scale_rotation_translation();
            (p, r)
        } else if let Some(c_ent) = ce.caster_entity
            && let Ok(xf) = places.get(c_ent)
        {
            let (_, r, _) = xf.to_scale_rotation_translation();
            (ce.base_pos, r)
        } else {
            (ce.base_pos, ce.body_rot)
        };
        let prev_origin = ce.last_origin.unwrap_or(origin);
        ce.last_origin = Some(origin);
        let moved = origin.distance(prev_origin);
        let emitter_vel = if ce.emitter.children_inherit_momentum && dt > 1e-4 {
            ((origin - prev_origin) / dt).clamp_length_max(25.0)
        } else {
            Vec3::ZERO
        };
        let eff_interval = if (ce.emitter.distance_rate_adj - 1.0).abs() > 1e-3
            && let Some(cam) = cam_pos
        {
            let factor = (1.0 + (cam.distance(origin) * 0.04) * (ce.emitter.distance_rate_adj - 1.0))
                .clamp(0.25, 4.0);
            (ce.interval * factor).max(0.02)
        } else {
            ce.interval
        };
        let infill = if ce.emitter.min_particles_per_meter > 0.01 && moved > 0.02 {
            (moved * ce.emitter.min_particles_per_meter).floor().min(6.0) as u32
        } else {
            0
        };
        ce.accum += dt;
        if ce.accum < eff_interval && infill == 0 {
            continue;
        }
        if ce.accum >= eff_interval {
            ce.accum -= eff_interval;
        }
        if ce.emitter.max_active_emissions > 0
            && ce.emitted_total >= ce.emitter.max_active_emissions
        {
            commands.entity(entity).try_despawn();
            continue;
        }
        let burst_seed = ce.seq.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut burst = ((ce
            .emitter
            .count_range
            .sample(fx_hash_f32(burst_seed, 0))
            .round() as u32)
            .max(1)
            + infill)
            .clamp(1, 12);
        if ce.emitter.max_active_emissions > 0 {
            let rem = ce.emitter.max_active_emissions.saturating_sub(ce.emitted_total);
            burst = burst.min(rem);
        }
        let start_seq = ce.seq;
        ce.seq = ce.seq.wrapping_add(burst);
        ce.emitted_total = ce.emitted_total.saturating_add(burst);
        let e = &ce.emitter;
        let ce_depth_bias = ((if e.soft_particle_depth > 0.0 { 0.02 } else { 0.0 })
            + ((e.depth_bias - 1.0).max(0.0) * 0.005)
            + (e.draw_order.clamp(-10, 10) as f32) * 0.0002)
            .clamp(0.0, 0.05);
        let ce_cull = if e.back_face {
            None
        } else {
            Some(bevy::render::render_resource::Face::Back)
        };
        let ce_ground_y = ce.ground_y;
        let s0 = e.size.sample(0.0).max(0.01);
        let w0 = (e.x_scale.sample(0.0).max(0.01) * s0 * 10.0 * e.scale[0]).clamp(0.02, 16.0);
        let h0 = (e.y_scale.sample(0.0).max(0.01) * s0 * 10.0 * e.scale[1]).clamp(0.02, 16.0);
        let base_rot = live_rot * rot_deg_yxz(e.rotation);
        let c0 = e.color.sample(0.0);
        let alpha_mode = if e.additive {
            AlphaMode::Add
        } else {
            AlphaMode::Blend
        };
        let uv_transform = flipbook_uv(
            e.grid,
            e.texture_number,
            e.start_frame,
            e.frame_move_dir,
            e.anim_speed,
            0.0,
            0.0,
        );
        for k in 0..burst {
            let idx = start_seq.wrapping_add(k);
            let p_seed = idx.wrapping_mul(2654435761);
            let p_rot = e.initial_rot_2d_range.sample(fx_hash_f32(p_seed, 1));
            let p_drot = e.delta_rot_2d_range.sample(fx_hash_f32(p_seed, 2));
            let p_life = e.lifespan_range.sample(fx_hash_f32(p_seed, 3)).clamp(0.05, 3.5);
            let p_speed = e.initial_speed_range.sample(fx_hash_f32(p_seed, 4));
            let p_traj = Vec3::new(
                e.trajectory_range[0].sample(fx_hash_f32(p_seed, 5)),
                e.trajectory_range[1].sample(fx_hash_f32(p_seed, 6)),
                e.trajectory_range[2].sample(fx_hash_f32(p_seed, 7)),
            );
            let (spread, shape_vel) = shape_offset_and_vel(
                e.shape,
                e.emitter_radius,
                e.shell_thickness,
                e.spray_angle,
                p_speed,
                idx % 12,
                12,
            );
            let world_pos = origin + ce.offset_vec + live_rot * spread;
            let mut tf = Transform::from_translation(world_pos).with_scale(Vec3::new(w0, h0, 1.0));
            if e.lie_flat {
                tf.rotation = base_rot
                    * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
                    * Quat::from_rotation_z(p_rot);
            } else if matches!(
                e.orientation,
                OrientationAxis::None | OrientationAxis::X | OrientationAxis::Z
            ) {
                tf.rotation = base_rot * Quat::from_rotation_z(p_rot);
            } else if let Some(cam) = cam_pos {
                let look = (cam - world_pos).normalize_or_zero();
                if look.length_squared() > 0.0 {
                    tf.look_to(-look, Vec3::Y);
                    tf.rotate_local_z(p_rot);
                }
            }
            let particle_start_frame = if e.random_start_frame {
                (idx.wrapping_mul(7).wrapping_add(3) % (e.grid[0].max(1) * e.grid[1].max(1))) as f32
            } else {
                e.start_frame
            };
            if let Some(style) = &ce.batched_style {
                let batch_hue = e.hue_ramp.as_ref().map(curve_to_three_hue_stops);
                let batch_lit = if e.use_lighting && !e.additive {
                    e.light_multiplier.clamp(0.25, 4.0)
                } else {
                    0.0
                };
                particle_batches.push(
                    &ce.texture,
                    e.additive,
                    !e.back_face,
                    e.fog_enabled,
                    ce_depth_bias,
                    batch_hue,
                    batch_lit,
                    BatchedParticle {
                        style: Arc::clone(style),
                        pos: tf.translation,
                        rot: tf.rotation,
                        scale: Vec2::new(w0, h0),
                        age: 0.0,
                        lifespan: p_life,
                        emitter_age: ce.age,
                        emitter_duration: ce.duration.max(0.1),
                        velocity: live_rot * (p_traj + shape_vel) + emitter_vel,
                        buoyancy_vel: 0.0,
                        init_size: e.size.sample(0.0).max(0.01),
                        init_x_scale: e.x_scale.sample(0.0).max(0.01),
                        init_y_scale: e.y_scale.sample(0.0).max(0.01),
                        attractor_pos: origin
                            + ce.offset_vec
                            + live_rot * Vec3::from_array(e.attractor_position),
                        chase_target: ce.chase_target,
                        follow: if ce.link_children { ce.follow } else { None },
                        follow_offset: ce.offset_vec + live_rot * spread,
                        follow_disp: Vec3::ZERO,
                        base_rot,
                        rot_2d: p_rot,
                        delta_rot_2d: p_drot,
                        pivot_applied: Vec3::ZERO,
                        start_frame: particle_start_frame,
                        ground_y: ce_ground_y,
                    },
                    &mut commands,
                    &mut meshes,
                    &mut soft_materials,
                );
                continue;
            }
            let init_fade = if e.additive { c0[3].clamp(0.0, 1.0) } else { 1.0 };
            let base_mat = StandardMaterial {
                base_color: Color::srgba(
                    c0[0] * ce.tint[0] * e.bloom_boost * init_fade,
                    c0[1] * ce.tint[1] * e.bloom_boost * init_fade,
                    c0[2] * ce.tint[2] * e.bloom_boost * init_fade,
                    if e.additive { 1.0 } else { c0[3] },
                ),
                base_color_texture: Some(ce.texture.clone()),
                emissive: LinearRgba::BLACK,
                uv_transform,
                unlit: e.additive || !e.use_lighting,
                fog_enabled: e.fog_enabled,
                alpha_mode,
                depth_bias: ce_depth_bias,
                cull_mode: ce_cull,
                ..default()
            };
            let needs_soft_ext = e.soft_particle_depth > 0.0
                || e.blur_factor > 0.01
                || e.normal_curvature > 0.01
                || e.reflect
                || ce.gpu_mask_tex.is_some();
            let bb_mat = if needs_soft_ext {
                let mask_scale = Vec2::new(
                    1.0 / e.grid[0].max(1) as f32,
                    1.0 / e.grid[1].max(1) as f32,
                );
                BillboardMat::Soft(soft_materials.add(SoftParticleMaterial {
                    base: base_mat,
                    extension: {
                        let (use_hue, hue0, hue1, hue2) = match e.hue_ramp.as_ref() {
                            Some(ramp) => {
                                let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
                                (1u32, h0, h1, h2)
                            }
                            None => (
                                0u32,
                                Vec4::new(0.0, 0.0, 0.0, 0.0),
                                Vec4::new(0.5, 0.5, 0.5, 0.5),
                                Vec4::new(1.0, 1.0, 1.0, 1.0),
                            ),
                        };
                        let mask_mode = if ce.gpu_mask_tex.is_some() {
                            if e.alpha_test_ref.is_some() { 2u32 } else { 1u32 }
                        } else {
                            0u32
                        };
                        let init_erode = e
                            .alpha_test_ref
                            .as_ref()
                            .map_or(0.0, |c| c.sample(0.0).clamp(0.0, 1.0));
                        let lit_intensity = if e.use_lighting && !e.additive {
                            e.light_multiplier.clamp(0.25, 4.0)
                        } else {
                            0.0
                        };
                        SoftParticleExt {
                            max_depth: e.soft_particle_depth,
                            is_additive: u32::from(e.additive),
                            sharpness: e.soft_particle_sharpness,
                            blur_factor: e.blur_factor,
                            normal_curvature: e.normal_curvature,
                            reflect_strength: if e.reflect { 1.0 } else { 0.0 },
                            has_mask: mask_mode,
                            tex2_atlassed: u32::from(e.texture2_atlassed)
                        | (u32::from(e.texture2_anim_blend) << 1),
                            mask_uv_scale: mask_scale,
                            mask_uv_offset: uv_transform.translation,
                            hue0,
                            hue1,
                            hue2,
                            use_hue_ramp: use_hue,
                            bloom_gain: 1.0,
                            erode_threshold: init_erode,
                            lit_intensity,
                            mask_texture: ce.gpu_mask_tex.clone(),
                        }
                    },
                }))
            } else {
                BillboardMat::Standard(materials.add(base_mat))
            };
            let mut ent = commands.spawn((
                Mesh3d(ce.quad.clone()),
                tf,
                Visibility::Visible,
                NotShadowCaster,
                FxBillboard {
                    age: 0.0,
                    delay: 0.0,
                    lifespan: p_life,
                    velocity: live_rot * (p_traj + shape_vel) + emitter_vel,
                    buoyancy_vel: 0.0,
                    buoyancy_curve: e.buoyancy_curve.clone(),
                    drag_curve: e.drag_curve.clone(),
                    trajectory_curve: e.trajectory_curve.clone(),
                    attractor_pos: origin + ce.offset_vec + live_rot * Vec3::from_array(e.attractor_position),
                    attractor_strength: e.attractor_strength,
                    collide_with_attractor: e.collide_with_attractor,
                    chase_target: ce.chase_target,
                    death_burst: ce.death_tex.as_ref().map(|dt| DeathBurst {
                        texture: dt.clone(),
                        quad: ce.quad.clone(),
                        additive: e.death_burst_additive,
                        lifespan: e.death_burst_lifespan,
                        scale: e.death_burst_scale,
                        color: e.death_burst_color,
                    }),
                    follow: if ce.link_children { ce.follow } else { None },
                    follow_offset: ce.offset_vec + live_rot * spread,
                    follow_disp: Vec3::ZERO,
                    base_rot,
                    lie_flat: e.lie_flat,
                    lock_rotation: e.lock_rotation,
                    link_to_camera: e.link_to_camera,
                    resize_each_update: e.resize_each_update,
                    scale_each_update: e.scale_each_update,
                    distance_scale_adj: e.distance_scale_adj,
                    scale_clamp_distance: e.scale_clamp_distance,
                    alpha_test_ref: e.alpha_test_ref.clone(),
                    alpha_threshold_range: e.alpha_threshold_range,
                    alpha_ref_uses_emitter_lifespan: e.alpha_ref_uses_emitter_lifespan,
                    emitter_age: ce.age,
                    emitter_duration: ce.duration.max(0.1),
                    wind_multiplier: e.wind_multiplier,
                    orientation: e.orientation,
                    align_to_trajectory: e.align_to_trajectory,
                    rot_2d: p_rot,
                    delta_rot_2d: p_drot,
                    u_pivot: e.u_pivot_offset,
                    v_pivot: e.v_pivot_offset,
                    pivot_applied: Vec3::ZERO,
                    size: e.size.clone(),
                    x_scale: e.x_scale.clone(),
                    y_scale: e.y_scale.clone(),
                    init_size: e.size.sample(0.0).max(0.01),
                    init_x_scale: e.x_scale.sample(0.0).max(0.01),
                    init_y_scale: e.y_scale.sample(0.0).max(0.01),
                    emitter_scale: [e.scale[0], e.scale[1]],
                    color: e.color.clone(),
                    animated_tint: e.animated_tint.clone(),
                    tint: ce.tint,
                    bloom_boost: e.bloom_boost,
                    motion: e.motion.clone(),
                    grid: e.grid,
                    texture_number: e.texture_number,
                    start_frame: particle_start_frame,
                    frame_move_dir: e.frame_move_dir,
                    anim_speed: e.anim_speed,
                    additive: e.additive,
                    src_one: e.src_one,
                    min_camera_dist: e.min_camera_dist,
                    max_camera_dist: e.max_camera_dist,
                    alpha_falloff: e.alpha_falloff,
                    far_alpha_falloff: e.far_alpha_falloff,
                    collision_response: e.collision_response,
                    ground_y: ce_ground_y,
                    material: match &bb_mat {
                        BillboardMat::Standard(h) => BillboardMat::Standard(h.clone()),
                        BillboardMat::Soft(h) => BillboardMat::Soft(h.clone()),
                    },
                },
            ));
            match bb_mat {
                BillboardMat::Standard(h) => {
                    ent.insert(MeshMaterial3d(h));
                }
                BillboardMat::Soft(h) => {
                    ent.insert(MeshMaterial3d(h));
                }
            }
        }
    }

    for (entity, mut sp) in &mut sub_spawners {
        sp.age += dt;
        if sp.age >= sp.duration {
            commands.entity(entity).try_despawn();
            continue;
        }
        sp.accum += dt;
        if sp.accum < sp.interval {
            continue;
        }
        sp.accum -= sp.interval;
        sp.seq = sp.seq.wrapping_add(1);
        let spot = random_in_radius(sp.center, sp.radius, sp.seq);
        spawn_sub_fx_instance(
            &mut commands,
            sp.sub_fx.clone(),
            sp.caster_id,
            sp.target,
            sp.ability,
            spot,
        );
    }

    for (entity, mut trail, mesh3d_opt) in &mut trails {
        trail.age += dt;
        let age = trail.age;
        let swinging = age < trail.min_duration
            || (age < trail.max_duration
                && driven
                    .get(trail.caster)
                    .is_ok_and(|d| d.driver.swinging()));
        trail.add_accum += dt;
        let sample_due = trail.add_rate <= 1e-4 || trail.add_accum >= trail.add_rate;
        if swinging
            && sample_due
            && let Ok(xf) = places.get(trail.follow)
        {
            if trail.add_rate > 1e-4 {
                trail.add_accum = 0.0;
            }
            let (base, tip) = if trail.is_blade {
                let c = xf.translation();
                let half = (trail.width * 0.5).clamp(0.25, 0.75);
                let up = *xf.up() * half;
                (c - up, c + up)
            } else {
                let b = xf.translation();
                let half = (trail.width * 0.5).clamp(0.02, 2.5);
                (b - *xf.up() * half, b + *xf.up() * half)
            };
            trail.samples.push((base, tip, age));
            if trail.secondary_width > 0.0 {
                let c = xf.translation();
                let half_sec = (trail.secondary_width * 0.5).clamp(0.02, 2.5);
                let right = *xf.right() * half_sec;
                trail.secondary_samples.push((c - right, c + right, age));
            }
        }
        let cutoff = age - trail.decay;
        trail.samples.retain(|(_, _, t)| *t >= cutoff);
        trail.secondary_samples.retain(|(_, _, t)| *t >= cutoff);
        if !swinging && trail.samples.len() < 2 {
            commands.entity(entity).try_despawn();
            continue;
        }
        let n = trail.samples.len();
        if n >= 2 {
            let _ = mesh3d_opt;
            let has_sec = trail.secondary_samples.len() == n;
            let total_verts = if has_sec { n * 4 } else { n * 2 };
            let total_idx = if has_sec { (n - 1) * 12 } else { (n - 1) * 6 };
            let mut positions: Vec<[f32; 3]> = Vec::with_capacity(total_verts);
            let mut normals: Vec<[f32; 3]> = Vec::with_capacity(total_verts);
            let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(total_verts);
            let mut colors: Vec<[f32; 4]> = Vec::with_capacity(total_verts);
            let mut indices: Vec<u32> = Vec::with_capacity(total_idx);
            let decay_mult = if accum_trails.enabled {
                (1.0 / (1.0 - accum_trails.decay_rate).max(0.1)).clamp(1.0, 6.0)
            } else {
                1.0
            };
            let decay = (trail.decay * decay_mult).max(0.05);
            let lerp_trail_col = |sample_t: f32| -> [f32; 4] {
                crate::fx_eval::eval_trail_sample_color(
                    trail.head_color,
                    trail.tail_color,
                    age,
                    sample_t,
                    decay,
                )
            };
            for (i, &(base, tip, sample_t)) in trail.samples.iter().enumerate() {
                let u = i as f32 / (n - 1) as f32;
                let vc = lerp_trail_col(sample_t);
                positions.push(base.to_array());
                positions.push(tip.to_array());
                normals.push([0.0, 1.0, 0.0]);
                normals.push([0.0, 1.0, 0.0]);
                uvs.push([u, 1.0]);
                uvs.push([u, 0.0]);
                colors.push(vc);
                colors.push(vc);
            }
            for i in 0..(n - 1) as u32 {
                let a = i * 2;
                let b = a + 1;
                let c = a + 2;
                let d = a + 3;
                indices.extend_from_slice(&[a, b, c, b, d, c]);
            }
            if has_sec {
                let base_v = (n * 2) as u32;
                for (i, &(sbase, stip, sample_t)) in trail.secondary_samples.iter().enumerate() {
                    let u = i as f32 / (n - 1) as f32;
                    let vc = lerp_trail_col(sample_t);
                    positions.push(sbase.to_array());
                    positions.push(stip.to_array());
                    normals.push([1.0, 0.0, 0.0]);
                    normals.push([1.0, 0.0, 0.0]);
                    uvs.push([u, 1.0]);
                    uvs.push([u, 0.0]);
                    colors.push(vc);
                    colors.push(vc);
                }
                for i in 0..(n - 1) as u32 {
                    let a = base_v + i * 2;
                    let b = a + 1;
                    let c = a + 2;
                    let d = a + 3;
                    indices.extend_from_slice(&[a, b, c, b, d, c]);
                }
            }
            trail_batches.submit(
                trail.texture.as_ref(),
                true,
                &positions,
                &normals,
                &uvs,
                &colors,
                &indices,
                &mut commands,
                &mut meshes,
                &mut materials,
            );
        }
    }

    // Step and rebuild all pooled billboard particle batches in-place.
    step_particle_batches(
        &mut particle_batches,
        dt,
        cam_pos,
        cam_view_proj,
        &places,
        &mut commands,
        &mut meshes,
    );
    trail_batches.flush(&mut commands, &mut meshes);
    lightning_batches.flush(&mut commands, &mut meshes);
    model_batches.flush(&mut commands);
}

#[allow(clippy::type_complexity)]
fn step_particle_batches(
    batches: &mut FxParticleBatches,
    dt: f32,
    cam_pos: Option<Vec3>,
    cam_view_proj: Option<Mat4>,
    places: &Query<&GlobalTransform, (Without<FxBillboard>, Without<FxTimedMesh>, Without<FxTrail>)>,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
) {
    for batch in batches.batches.values_mut() {
        let mut idx = 0;
        while idx < batch.particles.len() {
            let p = &mut batch.particles[idx];
            p.age += dt;
            let t = p.age / p.lifespan.max(0.01);
            if t >= 1.0 {
                batch.particles.swap_remove(idx);
                continue;
            }
            p.emitter_age += dt;
            let elapsed = p.age;
            let s = &p.style;
            if let Some(chase) = p.chase_target
                && let Ok(cxf) = places.get(chase)
            {
                let to_chase = (cxf.translation() - p.pos).normalize_or_zero();
                let spd = p.velocity.length().max(6.0);
                p.velocity = p.velocity.lerp(to_chase * spd, (dt * 8.0).clamp(0.0, 1.0));
            }
            let traj_vel = s
                .trajectory_curve
                .as_ref()
                .map(|tc| Vec3::from_array(tc.sample_at(elapsed, p.lifespan)) * 10.0)
                .unwrap_or(Vec3::ZERO)
                + s.motion
                    .as_ref()
                    .map(|m| Vec3::from_array(m.sample_at(elapsed, p.lifespan)) * 10.0)
                    .unwrap_or(Vec3::ZERO);
            let wind_vel = if s.wind_multiplier.abs() > 1e-3 {
                Vec3::new(0.45, 0.0, 0.25) * s.wind_multiplier
            } else {
                Vec3::ZERO
            };
            let mut vel_tmp = p.velocity;
            let mut buoy_tmp = p.buoyancy_vel;
            let step_res = crate::fx_eval::step_particle_motion(
                p.pos - p.pivot_applied,
                &mut vel_tmp,
                &mut buoy_tmp,
                elapsed,
                p.lifespan,
                dt,
                &s.drag_curve,
                &s.buoyancy_curve,
                traj_vel,
                wind_vel,
                p.attractor_pos,
                s.attractor_strength,
                s.collide_with_attractor,
            );
            p.velocity = vel_tmp;
            p.buoyancy_vel = buoy_tmp;
            if step_res.arrived_at_attractor {
                batch.particles.swap_remove(idx);
                continue;
            }
            if s.link_to_camera
                && let Some(cam) = cam_pos
            {
                p.pos = cam + p.follow_offset;
                p.pivot_applied = Vec3::ZERO;
            } else if let Some(target) = p.follow
                && let Ok(xf) = places.get(target)
            {
                p.follow_disp += step_res.delta_pos;
                p.pos = xf.translation() + p.follow_offset + p.follow_disp;
                p.pivot_applied = Vec3::ZERO;
            } else {
                p.pos -= p.pivot_applied;
                p.pos += step_res.delta_pos;
                if s.collision_response != CollisionResponse::None && p.pos.y < p.ground_y {
                    match s.collision_response {
                        CollisionResponse::Bounce => {
                            p.pos.y = p.ground_y;
                            p.velocity.y = p.velocity.y.abs() * 0.45;
                            p.velocity.x *= 0.8;
                            p.velocity.z *= 0.8;
                        }
                        CollisionResponse::Stop => {
                            p.pos.y = p.ground_y;
                            p.velocity = Vec3::ZERO;
                        }
                        CollisionResponse::Die => {
                            batch.particles.swap_remove(idx);
                            continue;
                        }
                        CollisionResponse::None => {}
                    }
                }
            }
            p.rot = crate::fx_eval::eval_billboard_rotation(
                p.pos,
                p.velocity + traj_vel,
                p.base_rot,
                p.rot_2d + p.delta_rot_2d * elapsed,
                s.lock_rotation,
                s.lie_flat,
                s.orientation,
                s.align_to_trajectory,
                cam_pos,
                cam_view_proj,
            );
            if s.resize_each_update || s.scale_each_update {
                p.scale = crate::fx_eval::eval_billboard_scale(
                    elapsed,
                    p.lifespan,
                    s.resize_each_update,
                    s.scale_each_update,
                    p.init_size,
                    p.init_x_scale,
                    p.init_y_scale,
                    &s.size,
                    &s.x_scale,
                    &s.y_scale,
                    s.emitter_scale,
                    s.distance_scale_adj,
                    s.scale_clamp_distance,
                    cam_pos.map(|c| (c - p.pos).length()),
                );
            }
            if s.u_pivot.abs() > 1e-4 || s.v_pivot.abs() > 1e-4 {
                let shift = p.rot * Vec3::new(-s.u_pivot * 0.5 * p.scale.x, -s.v_pivot * 0.5 * p.scale.y, 0.0);
                p.pos += shift;
                p.pivot_applied = shift;
            } else {
                p.pivot_applied = Vec3::ZERO;
            }
            idx += 1;
        }

        if batch.particles.is_empty() {
            if batch.was_visible {
                batch.was_visible = false;
                // Hide without clearing vertex buffers to 0 bytes so Bevy's MeshAllocator
                // never frees and reallocates an active slab entry mid-frame.
                commands.entity(batch.entity).try_insert(Visibility::Hidden);
            }
            continue;
        }

        if !batch.was_visible {
            batch.was_visible = true;
            commands.entity(batch.entity).try_insert(Visibility::Visible);
        }

        // Back-to-front depth sort for alpha-blended sorted batches.
        if let Some(cam) = cam_pos
            && batch.particles.len() > 1
            && !batch.particles[0].style.additive
            && batch.particles[0].style.sort
        {
            batch.particles.sort_unstable_by(|a, b| {
                let da = (cam - a.pos).length_squared();
                let db = (cam - b.pos).length_squared();
                db.total_cmp(&da)
            });
        }

        let n = batch.particles.len();
        let vert_count = n * 4;
        let idx_count = n * 6;
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
        let mut normals: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
        let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(vert_count);
        let mut colors: Vec<[f32; 4]> = Vec::with_capacity(vert_count);
        let mut indices: Vec<u32> = Vec::with_capacity(idx_count);

        for (pi, p) in batch.particles.iter().enumerate() {
            let s = &p.style;
            let elapsed = p.age;
            let t = elapsed / p.lifespan.max(0.01);
            let base_c = s.color.sample_at(elapsed, p.lifespan);
            let at_c = s
                .animated_tint
                .as_ref()
                .map(|ac| ac.sample_at(elapsed, p.lifespan))
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let ci = s.color_influence.clamp(0.0, 1.0);
            let mut c = [
                (1.0 - ci) + base_c[0] * at_c[0] * ci,
                (1.0 - ci) + base_c[1] * at_c[1] * ci,
                (1.0 - ci) + base_c[2] * at_c[2] * ci,
                (base_c[3] * at_c[3]).clamp(s.min_emit_alpha, s.max_emit_alpha),
            ];
            if let Some(atr) = &s.alpha_test_ref {
                let (t_age, t_dur) = if s.alpha_ref_uses_emitter_lifespan {
                    (p.emitter_age, p.emitter_duration)
                } else {
                    (elapsed, p.lifespan)
                };
                let threshold = atr.sample_at(t_age, t_dur).clamp(0.0, 1.0);
                let range = s.alpha_threshold_range.max(0.01);
                c[3] = ((c[3] - threshold) / range).clamp(0.0, 1.0);
            }
            let mut soft_fade = 1.0f32;
            if let Some(cam) = cam_pos {
                let cam_dist = (cam - p.pos).length();
                if s.min_camera_dist > 0.01 && cam_dist < s.min_camera_dist {
                    soft_fade = 0.0;
                } else if s.alpha_falloff > 0.01 {
                    let near_start = s.min_camera_dist;
                    let near_span = s.alpha_falloff;
                    if cam_dist < near_start + near_span {
                        soft_fade *= ((cam_dist - near_start) / near_span).clamp(0.0, 1.0);
                    }
                }
                if s.max_camera_dist > 1.0 {
                    if cam_dist >= s.max_camera_dist {
                        soft_fade = 0.0;
                    } else if s.far_alpha_falloff > 0.01 {
                        let fade_start = (s.max_camera_dist - s.far_alpha_falloff).max(0.0);
                        if cam_dist > fade_start {
                            soft_fade *= ((s.max_camera_dist - cam_dist) / s.far_alpha_falloff)
                                .clamp(0.0, 1.0);
                        }
                    }
                }
            }
            let r = c[0] * s.tint[0] * s.bloom_boost;
            let g = c[1] * s.tint[1] * s.bloom_boost;
            let bl = c[2] * s.tint[2] * s.bloom_boost;
            let srgba = if s.additive {
                let life_fade = if s.src_one {
                    (c[3] * (1.0 - t * 0.65) * soft_fade).clamp(0.0, 1.0)
                } else {
                    (c[3] * (1.0 - t * 0.5) * soft_fade).clamp(0.0, 1.0)
                };
                Color::srgba(r * life_fade, g * life_fade, bl * life_fade, 1.0)
            } else {
                Color::srgba(r, g, bl, (c[3] * soft_fade).clamp(0.0, 1.0))
            };
            let lin = srgba.to_linear().to_f32_array();

            let uv_xf = flipbook_uv(
                s.grid,
                s.texture_number,
                p.start_frame,
                s.frame_move_dir,
                s.anim_speed,
                elapsed,
                t,
            );
            let uv0 = uv_xf.transform_point2(Vec2::new(0.0, 1.0)).to_array();
            let uv1 = uv_xf.transform_point2(Vec2::new(1.0, 1.0)).to_array();
            let uv2 = uv_xf.transform_point2(Vec2::new(1.0, 0.0)).to_array();
            let uv3 = uv_xf.transform_point2(Vec2::new(0.0, 0.0)).to_array();

            let right = p.rot * Vec3::X * (p.scale.x * 0.5);
            let up = p.rot * Vec3::Y * (p.scale.y * 0.5);
            let norm = (p.rot * Vec3::Z).to_array();

            let p0 = (p.pos - right - up).to_array();
            let p1 = (p.pos + right - up).to_array();
            let p2 = (p.pos + right + up).to_array();
            let p3 = (p.pos - right + up).to_array();

            positions.extend_from_slice(&[p0, p1, p2, p3]);
            normals.extend_from_slice(&[norm, norm, norm, norm]);
            uvs.extend_from_slice(&[uv0, uv1, uv2, uv3]);
            colors.extend_from_slice(&[lin, lin, lin, lin]);

            let base_v = (pi * 4) as u32;
            indices.extend_from_slice(&[
                base_v,
                base_v + 1,
                base_v + 2,
                base_v,
                base_v + 2,
                base_v + 3,
            ]);
        }

        if vert_count != batch.last_vert_count {
            let mut new_mesh = Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::MAIN_WORLD
                    | bevy::asset::RenderAssetUsages::RENDER_WORLD,
            );
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            new_mesh.insert_indices(bevy::mesh::Indices::U32(indices));
            batch.mesh = meshes.add(new_mesh);
            batch.last_vert_count = vert_count;
            commands
                .entity(batch.entity)
                .try_insert(Mesh3d(batch.mesh.clone()));
        } else if let Some(mut mesh) = meshes.get_mut(&batch.mesh) {
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            mesh.insert_indices(bevy::mesh::Indices::U32(indices));
        }
    }
}
