use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy::prelude::*;
use play::{AbilityId, EntityId};
use swtor_world::fx::{
    AttachTarget, FxTimerType, FxTrigger, ResolvedArc, ResolvedFx, ResolvedModelFader,
    ResolvedTransformer, TransformCurve,
};
use viewer::state::{Game, SharedInstall, Walk};

use super::*;
use crate::{Body, SkinnedBody};

pub(super) enum FxEvent {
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
    LostTarget(String),
    AnimationNote(String),
    /// A group's fire-rate tick: the group's name and its tick count.
    Tick(String, u32),
}

#[derive(Clone, Debug)]
pub(super) enum ActionKind {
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
    StartSound(usize),
    /// Posts a started sound's stop event when its own stop trigger fires.
    StopSound(usize),
    StopGroup(String),
    StopNode(String),
}

impl ActionKind {
    /// The start conditions of the node this action starts, if it starts one.
    pub(super) fn gate<'a>(&self, spec: &'a ResolvedFx) -> Option<&'a fmt_swtor::fxspec::StartGate> {
        Some(match *self {
            ActionKind::StartGroup(i) => &spec.groups.get(i)?.gate,
            ActionKind::StartDummy(i) => &spec.dummies.get(i)?.gate,
            ActionKind::StartModel(i) => &spec.models.get(i)?.gate,
            ActionKind::StartProjector(i) => &spec.projectors.get(i)?.gate,
            ActionKind::StartEmitter(i) => &spec.emitters.get(i)?.gate,
            ActionKind::StartSubFxSpawner(i) => &spec.sub_spawners.get(i)?.gate,
            ActionKind::StartLight(i) => &spec.lights.get(i)?.gate,
            ActionKind::StartLightning(i) => &spec.lightning.get(i)?.gate,
            ActionKind::StartAttacher(i) => &spec.attachers.get(i)?.gate,
            ActionKind::StartTransformer(i) => &spec.transformers.get(i)?.gate,
            ActionKind::StartArc(i) => &spec.arcs.get(i)?.gate,
            ActionKind::StartModelFader(i) => &spec.model_faders.get(i)?.gate,
            ActionKind::StartSound(i) => &spec.sounds.get(i)?.gate,
            ActionKind::StopSound(_) | ActionKind::StopGroup(_) | ActionKind::StopNode(_) => {
                return None;
            }
        })
    }

    pub(super) fn priority(&self) -> u8 {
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
            ActionKind::StartSound(_) => 4,
            ActionKind::StopGroup(_) => 11,
            ActionKind::StopNode(_) => 12,
            ActionKind::StopSound(_) => 13,
        }
    }
}

pub(super) struct PendingAction {
    pub(super) fire_at: f32,
    pub(super) kind: ActionKind,
}

pub(super) const FIRED_GRP: u8 = 0;
pub(super) const FIRED_STOP_GRP: u8 = 1;
pub(super) const FIRED_DUM: u8 = 2;
pub(super) const FIRED_MOD: u8 = 3;
pub(super) const FIRED_EMT: u8 = 4;
pub(super) const FIRED_SUB: u8 = 5;
pub(super) const FIRED_PRJ: u8 = 6;
pub(super) const FIRED_LGT: u8 = 7;
pub(super) const FIRED_ZAP: u8 = 8;
pub(super) const FIRED_TR: u8 = 9;
pub(super) const FIRED_ARC: u8 = 10;
pub(super) const FIRED_ATT: u8 = 11;
pub(super) const FIRED_MF: u8 = 12;
pub(super) const FIRED_SND: u8 = 13;

pub(super) fn build_group_names(spec: &ResolvedFx) -> HashSet<String> {
    spec.groups
        .iter()
        .filter(|g| !g.name.is_empty())
        .map(|g| g.name.to_ascii_lowercase())
        .collect()
}

pub(super) struct ActiveMover {
    pub(super) name: String,
    pub(super) entity: Entity,
    pub(super) target_kind: AttachTarget,
    pub(super) target_bone: String,
    pub(super) cached_target: Option<Entity>,
    pub(super) fallback_pos: Vec3,
    pub(super) speed: f32,
    pub(super) tolerance: f32,
    pub(super) move_speed: [f32; 3],
    pub(super) move_modes: [swtor_world::fx::FollowAxisMode; 3],
    pub(super) max_drift_distance: [f32; 3],
    pub(super) drift_min: [f32; 3],
    pub(super) drift_max: [f32; 3],
    pub(super) rot_modes: [swtor_world::fx::FollowAxisMode; 3],
    pub(super) velocity_curves: [Option<TransformCurve>; 3],
    pub(super) velocity_curve_radii: [f32; 3],
    pub(super) rotation_speed: f32,
    pub(super) prev_dest: Option<Vec3>,
}

pub(super) struct ActiveTransformer {
    pub(super) entity: Entity,
    pub(super) tr: ResolvedTransformer,
    pub(super) age: f32,
    pub(super) last_cycle: u32,
    pub(super) base_pos: Vec3,
    pub(super) base_rot: Quat,
    pub(super) base_scale: Vec3,
    pub(super) initialized: bool,
}

pub(super) struct ActiveArc {
    pub(super) entity: Entity,
    pub(super) arc: ResolvedArc,
    pub(super) age: f32,
    pub(super) apex_fired: bool,
    pub(super) start_pos: Vec3,
    pub(super) end_pos: Vec3,
    pub(super) initialized: bool,
}

pub(super) struct ActiveFader {
    pub(super) material: Handle<StandardMaterial>,
    pub(super) fader: ResolvedModelFader,
    pub(super) age: f32,
    pub(super) last_cycle: u32,
}

/// Live runtime execution of a single `_FxSpec` node graph.
#[derive(Component)]
pub struct FxInstance {
    pub(super) spec: Arc<ResolvedFx>,
    /// Original ability caster for channel cancellation matching.
    pub(super) owner_caster: EntityId,
    pub(super) caster: EntityId,
    pub(super) target: Option<EntityId>,
    pub(super) ability: AbilityId,
    pub(super) on_hit: bool,
    pub(super) channel: Option<(f32, f32)>,
    /// The appearance that played this effect, when its script is known.
    /// Its end decides when this effect ends.
    pub(super) appearance: Option<u64>,
    /// A projectile mover of this effect arrived this frame.
    pub(super) saw_arrival: bool,
    pub(super) anchor_override: Option<Vec3>,
    pub(super) ground_pos: Option<Vec3>,
    pub(super) age: f32,
    pub(super) tick_accum: f32,
    pub(super) tick_count: u32,
    pub(super) oneshot_fired: bool,
    /// Indices of the sounds this instance has actually started, so ending
    /// the effect stops those and only those.
    pub(super) sounds_started: HashSet<u16>,
    /// Nodes, in lower case, whose stop event came from a lifetime OpenHero
    /// guesses (audit item G1) rather than from the effect file. A sound does
    /// not stop on these, so a guessed lifetime cannot cut a loop short.
    pub(super) guessed_ends: HashSet<String>,
    pub(super) start_delay: f32,
    pub(super) started: bool,
    pub(super) implicit_applied: bool,
    pub(super) lost_target_fired: bool,
    pub(super) stopping: bool,
    pub(super) max_age: f32,
    pub(super) target_bone_override: Option<String>,
    pub(super) nodes: HashMap<String, Entity>,
    /// Cached world `(pos, rot, prefer_over_places)` for newly spawned or just-arrived nodes.
    pub(super) node_world: HashMap<String, (Vec3, Quat, bool)>,
    pub(super) node_materials: HashMap<String, Handle<StandardMaterial>>,
    pub(super) fired: HashSet<(u8, u16)>,
    pub(super) group_names: HashSet<String>,
    pub(super) events: Vec<FxEvent>,
    pub(super) group_timeouts: Vec<(String, f32)>,
    /// Running group fire-rate timers: name, next fire age, rate, timer type
    /// and tick count. Stopping a group cancels its timer.
    pub(super) group_fire: Vec<(String, f32, f32, FxTimerType, u32)>,
    /// Groups that have stopped. A group stops once.
    pub(super) groups_stopped: HashSet<String>,
    /// The master's own stop trigger has fired.
    pub(super) master_stop_fired: bool,
    /// The master has stopped. Without a pending timeout, the effect is
    /// destroyed 5 seconds later (`master_destroy_at`).
    pub(super) master_stopped: bool,
    pub(super) master_destroy_at: Option<f32>,
    /// The authored master timeout has passed.
    pub(super) master_timed_out: bool,
    pub(super) node_timeouts: Vec<(String, f32)>,
    pub(super) pending: Vec<PendingAction>,
    pub(super) movers: Vec<ActiveMover>,
    pub(super) facing_dummies: Vec<Entity>,
    pub(super) transformers: Vec<ActiveTransformer>,
    pub(super) arcs: Vec<ActiveArc>,
    pub(super) faders: Vec<ActiveFader>,
    pub(super) owned: Vec<Entity>,
    pub(super) debris_picks: HashMap<(String, String), usize>,
}

impl FxInstance {
    /// Queues an `ONANIMATIONNOTE` event onto this live FX instance.
    pub fn push_animation_note(&mut self, note: impl Into<String>) {
        self.events.push(FxEvent::AnimationNote(note.into()));
    }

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
    pub(super) fn effective_bone<'a>(&'a self, target: AttachTarget, bone: &'a str) -> &'a str {
        if bone.is_empty() && target == AttachTarget::Target {
            self.target_bone_override.as_deref().unwrap_or(bone)
        } else {
            bone
        }
    }

    /// Returns `self.ground_pos` only when a node actually targets an external
    /// ground location (not a caster-retargeted FX like a GroundAoE muzzle
    /// flash, and not a named non-ground skeleton bone like `fx_muzzle`).
    pub(super) fn use_ground_pos(&self, target: AttachTarget, bone: &str) -> Option<Vec3> {
        if target != AttachTarget::Target {
            return None;
        }
        if self.target == Some(self.caster) {
            return None;
        }
        let eff = self.effective_bone(target, bone);
        if !eff.is_empty() && !is_ground_bone(eff) && !eff.eq_ignore_ascii_case("bip01") {
            return None;
        }
        self.ground_pos
    }
}

pub(super) fn trigger_matches(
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
        (
            FxTrigger::OnTargetComplete,
            FxEvent::TargetComplete(src) | FxEvent::ProjectileNear(src),
        )
        | (FxTrigger::OnCollide, FxEvent::TargetComplete(src))
        | (FxTrigger::OnLostTarget, FxEvent::LostTarget(src)) => {
            let t = target_name.trim();
            if t.is_empty() {
                (!owner_name.is_empty() && src.eq_ignore_ascii_case(owner_name))
                    || (!master_name.is_empty() && src.eq_ignore_ascii_case(master_name))
            } else {
                src.eq_ignore_ascii_case(t)
            }
        }
        (FxTrigger::OnAnimationNote, FxEvent::AnimationNote(note)) => {
            let t = target_name.trim();
            t.is_empty() || note.eq_ignore_ascii_case(t)
        }
        (FxTrigger::OnAnimationNote, FxEvent::FxStart) => target_name.trim().is_empty(),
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
        (FxTrigger::OnFxTick, FxEvent::Tick(src, n)) => {
            let t = target_name.trim();
            let name_ok = if t.is_empty() {
                (!owner_name.is_empty() && src.eq_ignore_ascii_case(owner_name))
                    || (!master_name.is_empty() && src.eq_ignore_ascii_case(master_name))
            } else {
                src.eq_ignore_ascii_case(t)
            };
            name_ok && (want_tick == 0 || *n == want_tick)
        }
        _ => false,
    }
}

/// Computes random-debris group picks so groups with >= 4 models stacked on the
/// same attach node (e.g. `g_DebrisChunk`) pick one model per cast instead of all.
pub(super) fn build_debris_picks(spec: &ResolvedFx, seed: u32) -> HashMap<(String, String), usize> {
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
#[allow(clippy::too_many_arguments)]
pub fn spawn_fx(
    mut commands: Commands,
    mut cues: ResMut<FxCues>,
    mut stops: ResMut<FxStops>,
    (time, mut appearances, mut scripts): (
        Res<Time>,
        ResMut<super::FxAppearances>,
        ResMut<super::FxScripts>,
    ),
    mut shake: ResMut<FxCameraShake>,
    mut sound_queue: ResMut<FxSoundQueue>,
    game: Option<Res<Game>>,
    mut instances: Query<(Entity, &mut FxInstance)>,
    beams: Query<(Entity, &FxBeam)>,
    cont_emitters: Query<(Entity, &FxContinuousEmitter)>,
    sub_spawners: Query<(Entity, &FxSubSpawner)>,
) {
    let now_secs = time.elapsed_secs();
    if !stops.0.is_empty() {
        for (caster, ability) in stops.0.drain(..) {
            // An effect with an appearance ends with it: a failed activation
            // or a death ends the caster's animation holds at once.
            appearances.cut(caster, ability);
            for (ent, mut inst) in &mut instances {
                if inst.appearance.is_none()
                    && inst.owner_caster == caster
                    && (inst.channel.is_some() || ability.is_none())
                    && ability.is_none_or(|a| a == inst.ability)
                {
                    for i in inst.sounds_started.iter().copied().collect::<Vec<_>>() {
                        if let Some(snd) = inst.spec.sounds.get(i as usize)
                            && !snd.audio_stop_event.is_empty()
                        {
                            sound_queue.0.push(AttenuatedSoundEvent::stop_only(
                                snd.audio_stop_event.clone(),
                                snd.fade_out_length,
                            ));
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
        // An ability with scripts plays through the script runner.
        let plans = ability_scripts(cue.ability);
        if !plans.is_empty() {
            scripts.cue(
                &mut commands,
                now_secs,
                &cue,
                &plans,
                &mut appearances,
                &mut shake,
                game.as_deref(),
                &mut instances,
            );
            continue;
        }
        // The older lists know only plain hits.
        if cue.result.is_some_and(|r| r != 1 && r != 32) {
            continue;
        }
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
        // A hit is the arrival of the use's projectile.
        if cue.on_hit {
            appearances.projectile_arrived(now_secs, cue.caster, cue.ability);
        }
        let debuff = game
            .as_deref()
            .and_then(|g| g.world.ability(cue.ability))
            .and_then(|d| d.debuff)
            .map(|(id, _)| id);
        // One appearance for each script this cue plays.
        let mut cue_appearances: HashMap<String, u64> = HashMap::new();
        for spec in specs {
            let appearance = spec.appearance_hold.known.then(|| {
                *cue_appearances
                    .entry(spec.appearance_script.to_ascii_lowercase())
                    .or_insert_with(|| {
                        if std::env::var("OPENHERO_FX_LOG").is_ok() {
                            let h = spec.appearance_hold;
                            println!(
                                "appearance {} ({}): animation {}, projectile {}, buff {}",
                                spec.appearance_script,
                                if cue.on_hit { "hit" } else { "use" },
                                h.animation,
                                h.projectile,
                                h.buff
                            );
                        }
                        appearances.begin(now_secs, &cue, spec.appearance_hold, debuff)
                    })
            });
            spawn_cue_effect(
                &mut commands,
                spec,
                &cue,
                appearance,
                &mut shake,
                game.as_deref(),
                (channel, cast_dur, buff_dur, cancellable_channel),
            );
        }
    }
}

/// Spawns one effect for a cue, under `appearance` when it has one. The
/// channel, cast and buff durations give the older guessed lifetime of an
/// effect without an appearance.
#[allow(clippy::type_complexity)]
pub(super) fn spawn_cue_effect(
    commands: &mut Commands,
    spec: Arc<ResolvedFx>,
    cue: &FxCue,
    appearance: Option<u64>,
    shake: &mut FxCameraShake,
    game: Option<&Game>,
    (channel, cast_dur, buff_dur, cancellable_channel): (
        Option<(f32, f32)>,
        Option<f32>,
        Option<f32>,
        Option<(f32, f32)>,
    ),
) -> Entity {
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
    let player_id = game.and_then(|g| g.world.units.first().map(|u| u.id));
    for &(mag, dur, actor) in &spec.camera_shakes {
        // Scope shake by `epp` `Actor`: `2 = Global` (always), `3 = Caster`, `4 = Target`.
        let allowed = match actor {
            3 => player_id.is_none_or(|p| p == cue.caster),
            4 => player_id.is_none_or(|p| cue.target == Some(p)),
            _ => true,
        };
        if allowed {
            shake
                .active
                .push(ActiveShake::new(mag, dur, 0.0, actor, seed));
        }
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
    // An authored master timeout ends the effect by the client's
    // rule (see the master timeout check in the step), so the
    // guessed run time does not cut it short. A timeout OpenHero's
    // projectile code made up keeps the guessed path.
    let authored_timeout = spec.master_timeout_authored > 0.0
        && spec.master_timeout == spec.master_timeout_authored;
    let mut max_age = if authored_timeout || appearance.is_some() {
        f32::INFINITY
    } else {
        start_delay + run_time
    };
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
    commands
        .spawn(FxInstance {
        spec,
        owner_caster: cue.caster,
        caster: fx_caster,
        target: fx_target,
        ability: cue.ability,
        on_hit: cue.on_hit,
        channel: cancellable_channel,
        appearance,
        saw_arrival: false,
        anchor_override: None,
        ground_pos: cue.ground_pos,
        age: 0.0,
        tick_accum: 0.0,
        tick_count: 0,
        oneshot_fired: false,
        sounds_started: HashSet::new(),
        guessed_ends: HashSet::new(),
        start_delay,
        started,
        implicit_applied: false,
        lost_target_fired: false,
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
        group_fire: Vec::new(),
        groups_stopped: HashSet::new(),
        master_stop_fired: false,
        master_stopped: false,
        master_destroy_at: None,
        master_timed_out: false,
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

pub(super) fn is_stop_or_timeout(t: FxTrigger) -> bool {
    matches!(t, FxTrigger::OnFxStop | FxTrigger::OnFxTimeout)
}

pub(super) fn has_unfired_stop_or_timeout(spec: &ResolvedFx, fired: &HashSet<(u8, u16)>) -> bool {
    spec.groups.iter().enumerate().any(|(i, g)| {
        is_stop_or_timeout(g.when_to_start) && !fired.contains(&(FIRED_GRP, i as u16))
    }) || spec.dummies.iter().enumerate().any(|(i, d)| {
        is_stop_or_timeout(d.when_to_start) && !fired.contains(&(FIRED_DUM, i as u16))
    }) || spec.models.iter().enumerate().any(|(i, m)| {
        is_stop_or_timeout(m.when_to_start) && !fired.contains(&(FIRED_MOD, i as u16))
    }) || spec.emitters.iter().enumerate().any(|(i, e)| {
        is_stop_or_timeout(e.when_to_start) && !fired.contains(&(FIRED_EMT, i as u16))
    }) || spec.projectors.iter().enumerate().any(|(i, p)| {
        is_stop_or_timeout(p.when_to_start) && !fired.contains(&(FIRED_PRJ, i as u16))
    }) || spec.lights.iter().enumerate().any(|(i, l)| {
        is_stop_or_timeout(l.when_to_start) && !fired.contains(&(FIRED_LGT, i as u16))
    }) || spec.lightning.iter().enumerate().any(|(i, ln)| {
        is_stop_or_timeout(ln.when_to_start) && !fired.contains(&(FIRED_ZAP, i as u16))
    }) || spec.sub_spawners.iter().enumerate().any(|(i, s)| {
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
    (mut soft_materials, mut decal_materials, mut distortion_materials): (
        ResMut<Assets<SoftParticleMaterial>>,
        ResMut<Assets<ProjectorDecalMaterial>>,
        ResMut<Assets<crate::distortion::DistortionMaterial>>,
    ),
    mut sound_queue: ResMut<FxSoundQueue>,
    mut images: ResMut<Assets<Image>>,
    cameras: Query<
        (
            &GlobalTransform,
            Option<&Projection>,
            Has<viewer::MainCamera>,
        ),
        With<Camera3d>,
    >,
    bodies: Query<(Entity, &FxId, Option<&SkinnedBody>, &GlobalTransform)>,
    places: Query<&GlobalTransform>,
    children: Query<&Children>,
    blades: Query<&crate::driven::SaberBlade>,
    mut node_transforms: Query<&mut Transform, With<FxNode>>,
    mut instances: Query<(Entity, &mut FxInstance, Has<FxStopNow>)>,
) {
    let dt = time.delta_secs();
    let (cam_pos, cam_fov) =
        super::view_camera(cameras.iter().map(|(xf, proj, main)| ((xf, proj), main)))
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
    budget.update(active_fx_count, dt, cam_pos.unwrap_or(Vec3::ZERO), cam_fov);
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
            for (_, mut inst, _) in &mut instances {
                if inst.owner_caster == ev.caster && inst.ability == ev.ability {
                    match ev.kind {
                        crate::projectile_oracle::ProjectileTriggerKind::Collide => {
                            inst.events
                                .push(FxEvent::TargetComplete(ev.projectile_name.clone()));
                        }
                        crate::projectile_oracle::ProjectileTriggerKind::Timeout => {
                            inst.events
                                .push(FxEvent::TimedOut(ev.projectile_name.clone()));
                        }
                        crate::projectile_oracle::ProjectileTriggerKind::Near => {
                            inst.events
                                .push(FxEvent::ProjectileNear(ev.projectile_name.clone()));
                        }
                    }
                }
            }
        }
    }
    let quad = cache.quad_mesh(&mut meshes);

    for (inst_entity, mut inst, stop_now) in &mut instances {
        let prev_age = inst.age;
        inst.age += dt;
        // `stop_world_fx`: end it now, as a timeout would, so its stop
        // effects and sounds play and its pieces go with it.
        if stop_now {
            commands.entity(inst_entity).remove::<FxStopNow>();
            if !inst.stopping {
                inst.max_age = inst.max_age.min(inst.age);
            }
        }
        // Fire mid-ability `epp` weapon draw/stow/toggle events at their scheduled delay.
        for &(wkind, delay) in &inst.spec.weapon_events {
            if prev_age <= delay
                && inst.age > delay
                && let Some((caster_ent, _, _, _)) =
                    bodies.iter().find(|(_, b, _, _)| b.0 == inst.caster)
            {
                commands.queue(move |world: &mut World| {
                    use fmt_swtor::gom::epp::{
                        DRAW_WEAPON, POP_WEAPON_IN, POP_WEAPON_OUT, STOW_WEAPON, TURN_WEAPON_OFF,
                        TURN_WEAPON_ON,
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
        // Fire mid-ability combat grunt / bark voice cues into `FxSoundQueue`.
        for (vc_evt, delay, actor_id, always_play) in &inst.spec.voice_cues {
            if prev_age <= *delay && inst.age > *delay {
                let src_id = if *actor_id == 4 {
                    inst.target.unwrap_or(inst.caster)
                } else {
                    inst.caster
                };
                let src_pos = bodies
                    .iter()
                    .find(|(_, b, _, _)| b.0 == src_id)
                    .map(|(_, _, _, xf)| xf.translation());
                sound_queue.0.push(AttenuatedSoundEvent {
                    start_event: vc_evt.clone(),
                    stop_event: String::new(),
                    gain: 0.9,
                    fade_in: 0.0,
                    fade_out: 0.0,
                    is_3d: !*always_play,
                    world_pos: src_pos,
                    source_entity: Some(src_id),
                    min_distance: 8.0,
                    max_distance: 45.0,
                    cutoff_distance: 55.0,
                    volume_outside_cones: 1.0,
                    delay: 0.0,
                    always_play: *always_play,
                });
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
                .and_then(|spd| live_dist.map(|d| d / spd))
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
            Arc::make_mut(&mut inst.spec).apply_implicit_bindings(
                &bindings,
                live_travel,
                live_range_he,
                live_color,
            );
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
        if !inst.lost_target_fired
            && let Some(tid) = inst.target
            && let Some(g) = game.as_deref()
            && !g.world.unit(tid).is_some_and(|u| u.alive())
        {
            inst.lost_target_fired = true;
            let master = inst.spec.master_name.clone();
            inst.events.push(FxEvent::LostTarget(master));
        }
        // The client's master rules. When the authored master timeout passes,
        // the effect raises its timeout event and is destroyed at once. A
        // stopped master without a pending timeout is destroyed 5 seconds
        // after it stopped.
        let mut destroy_now = false;
        if inst.started
            && !inst.master_timed_out
            && inst.spec.master_timeout_authored > 0.0
            && inst.spec.master_timeout == inst.spec.master_timeout_authored
            && inst.age >= inst.start_delay + inst.spec.master_timeout_authored
        {
            inst.master_timed_out = true;
            let master = inst.spec.master_name.clone();
            inst.events.push(FxEvent::TimedOut(master));
            destroy_now = true;
        }
        if inst.master_destroy_at.is_some_and(|at| inst.age >= at) {
            destroy_now = true;
        }
        if destroy_now || inst.age >= inst.max_age {
            if !destroy_now
                && !inst.stopping
                && has_unfired_stop_or_timeout(&inst.spec, &inst.fired)
            {
                inst.stopping = true;
                let master = inst.spec.master_name.clone();
                inst.events.push(FxEvent::TimedOut(master.clone()));
                inst.events.push(FxEvent::Stopped(master));
                inst.max_age = inst.age + 1.5;
            } else {
                for i in inst.sounds_started.iter().copied().collect::<Vec<_>>() {
                    if let Some(snd) = inst.spec.sounds.get(i as usize)
                        && !snd.audio_stop_event.is_empty()
                    {
                        sound_queue.0.push(AttenuatedSoundEvent::stop_only(
                            snd.audio_stop_event.clone(),
                            snd.fade_out_length,
                        ));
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
        let master = inst.spec.master_name.clone();
        let mut legacy_ticks = false;
        match inst.spec.master_timer_type {
            // The client: a `ONESHOT` master stops itself when its fire-rate
            // timer fires. It raises no tick.
            FxTimerType::OneShot if inst.spec.master_fire_rate > 0.0 => {
                if !inst.oneshot_fired
                    && inst.started
                    && (inst.age - inst.start_delay) >= inst.spec.master_fire_rate
                {
                    inst.oneshot_fired = true;
                    let at = inst.age;
                    inst.pending.push(PendingAction {
                        fire_at: at,
                        kind: ActionKind::StopGroup(master.clone()),
                    });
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
                    inst.events.push(FxEvent::Tick(master.clone(), tc));
                }
            }
            _ => legacy_ticks = true,
        }
        // Legacy: OpenHero's guessed ticks for channels and named control
        // scripts, on masters that do not tick by their own timer.
        if legacy_ticks
            && let Some(tick_period) =
                inst.channel.map(|(_, i)| i.clamp(0.25, 1.0)).or(ctrl_rate)
        {
            inst.tick_accum += dt;
            if inst.tick_accum >= tick_period {
                inst.tick_accum -= tick_period;
                inst.tick_count = inst.tick_count.saturating_add(1);
                let tc = inst.tick_count;
                inst.events.push(FxEvent::Tick(master.clone(), tc));
            }
        }

        // Group fire-rate timers. A `ONESHOT` group stops itself when its
        // timer fires; a `TICKER` group raises a tick each time.
        let now_age = inst.age;
        let mut fired_groups = Vec::new();
        for (name, next, rate, kind, count) in inst.group_fire.iter_mut() {
            if now_age >= *next {
                match kind {
                    FxTimerType::Ticker => {
                        *count = count.saturating_add(1);
                        *next += *rate;
                        fired_groups.push((name.clone(), Some(*count)));
                    }
                    _ => fired_groups.push((name.clone(), None)),
                }
            }
        }
        for (name, tick) in fired_groups {
            match tick {
                Some(n) => inst.events.push(FxEvent::Tick(name, n)),
                None => {
                    inst.group_fire.retain(|g| !g.0.eq_ignore_ascii_case(&name));
                    inst.pending.push(PendingAction {
                        fire_at: now_age,
                        kind: ActionKind::StopGroup(name),
                    });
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
        // The client: a group's timeout only raises its timeout event. It
        // does not stop the group.
        for g in timed_out {
            inst.events.push(FxEvent::TimedOut(g));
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
            inst.guessed_ends.insert(n.to_ascii_lowercase());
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
                    m.prev_dest,
                    m.speed,
                    m.tolerance,
                    m.move_modes,
                    m.velocity_curves,
                    m.velocity_curve_radii,
                    m.move_speed,
                    m.max_drift_distance,
                    m.rot_modes,
                    m.rotation_speed,
                    m.drift_min,
                    m.drift_max,
                    dt,
                );
                m.prev_dest = Some(dest);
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
            let is_proj_mover = inst.spec.dynamic_travel_speed.is_some()
                && (name.eq_ignore_ascii_case("epp_proj")
                    || name.eq_ignore_ascii_case("dum_root_attachment"));
            inst.events.push(FxEvent::TargetComplete(name));
            if is_proj_mover {
                inst.max_age = inst.max_age.min(now + 0.15);
            }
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
            let events: Vec<FxEvent> = std::mem::take(&mut inst.events);
            if events.is_empty() && inst.pending.iter().all(|p| p.fire_at > now) {
                break;
            }
            let spec = inst.spec.clone();
            let master_name = spec.master_name.as_str();
            let inst_ref = &mut *inst;
            let group_names = &inst_ref.group_names;
            for ev in &events {
                if matches!(ev, FxEvent::TargetComplete(_) | FxEvent::ProjectileNear(_)) {
                    inst_ref.saw_arrival = true;
                }
                if let Some(t) = spec.master_when_to_stop
                    && !inst_ref.master_stop_fired
                    && !master_name.is_empty()
                    && trigger_matches(
                        t,
                        &spec.master_stop_fx_name,
                        "",
                        ev,
                        master_name,
                        group_names,
                        spec.master_stop_tick,
                    )
                {
                    inst_ref.master_stop_fired = true;
                    inst_ref.pending.push(PendingAction {
                        fire_at: now + spec.master_stop_delay,
                        kind: ActionKind::StopGroup(spec.master_name.clone()),
                    });
                }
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
                            fire_at: now + t.start_delay_total(),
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
                // A sound starts on its own trigger and delay. `_fxStartFxName`
                // names the node whose start or stop it waits on.
                for (i, s) in spec.sounds.iter().enumerate() {
                    let key = (FIRED_SND, i as u16);
                    if !inst_ref.fired.contains(&key)
                        && trigger_matches(
                            s.when_to_start,
                            &s.start_fx_name,
                            &s.owner_name,
                            ev,
                            master_name,
                            group_names,
                            0,
                        )
                    {
                        inst_ref.fired.insert(key);
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + s.start_delay,
                            kind: ActionKind::StartSound(i),
                        });
                    }
                    // A sound ends on its own stop trigger, the same check the
                    // client makes for every node. The stop is not marked as
                    // fired: one that arrives before the sound has started does
                    // nothing, and a later match can still end it.
                    let guessed = match ev {
                        FxEvent::Stopped(n) | FxEvent::TimedOut(n) | FxEvent::Expired(n) => {
                            inst_ref.guessed_ends.contains(&n.to_ascii_lowercase())
                        }
                        _ => false,
                    };
                    if s.when_to_stop != FxTrigger::Never
                        && !guessed
                        && trigger_matches(
                            s.when_to_stop,
                            &s.stop_fx_name,
                            &s.owner_name,
                            ev,
                            master_name,
                            group_names,
                            0,
                        )
                    {
                        inst_ref.pending.push(PendingAction {
                            fire_at: now + s.stop_delay,
                            kind: ActionKind::StopSound(i),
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
                // A node whose `_fxStartIF` conditions fail does not start,
                // and the nodes waiting on its start event never hear it.
                if action
                    .gate(&spec)
                    .is_some_and(|g| !g.passes(&spec.condition_values))
                {
                    continue;
                }
                match action {
                    ActionKind::StartGroup(i) => {
                        let g = &spec.groups[i];
                        if !g.name.is_empty() {
                            inst.events.push(FxEvent::Started(g.name.clone()));
                            if g.time_out > 0.0 {
                                inst.group_timeouts.push((g.name.clone(), now + g.time_out));
                            }
                            // `ONESHOT` and `TICKER` groups arm their
                            // fire-rate timer. A rate of 0 is not armed,
                            // because what the client does then was not read.
                            if g.fire_rate > 0.0
                                && matches!(g.timer_type, FxTimerType::OneShot | FxTimerType::Ticker)
                            {
                                inst.group_fire.retain(|f| !f.0.eq_ignore_ascii_case(&g.name));
                                inst.group_fire.push((
                                    g.name.clone(),
                                    now + g.fire_rate,
                                    g.fire_rate,
                                    g.timer_type,
                                    0,
                                ));
                            }
                        }
                    }
                    ActionKind::StartDummy(i) => {
                        let d = &spec.dummies[i];
                        if d.speed > 0.0 && !d.target_node.is_empty() {
                            let start_pos = find_attach(
                                d.start_loc,
                                inst.effective_bone(d.start_loc, &d.attach_bone),
                                inst.caster,
                                inst.target,
                                &bodies,
                                &places,
                            )
                            .map(|(p, _, _, _)| p)
                            .or_else(|| {
                                bodies
                                    .iter()
                                    .find(|(_, b, _, _)| b.0 == inst.caster)
                                    .map(|(_, _, _, xf)| xf.translation() + Vec3::Y * 1.1)
                            })
                            .unwrap_or(Vec3::ZERO);
                            let target_pos = find_attach(
                                AttachTarget::Target,
                                inst.effective_bone(AttachTarget::Target, &d.target_bone),
                                inst.caster,
                                inst.target,
                                &bodies,
                                &places,
                            )
                            .map(|(p, _, _, _)| p)
                            .or_else(|| {
                                inst.target.and_then(|tid| {
                                    bodies
                                        .iter()
                                        .find(|(_, b, _, _)| b.0 == tid)
                                        .map(|(_, _, _, xf)| xf.translation() + Vec3::Y * 1.1)
                                })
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
                        spawn_dummy_node(&mut commands, &mut inst, d, &bodies, &places);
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
                                &mut distortion_materials,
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
                        let est_radius = e.scale.iter().copied().fold(1.5f32, f32::max).max(1.5);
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
                        // An effect that runs until it is stopped (an NPC's
                        // mission marker, a scene's) keeps an emitter emitting
                        // at its own interval while it lives. The marker's
                        // layers emit one particle every 3.5 to 5 s that lives
                        // about as long, which the continuous path (meant for
                        // intervals under 1.5 s) would never emit again.
                        if inst.max_age.is_infinite()
                            && inst.channel.is_none()
                            && !inst.stopping
                            && e.emit_frequency >= 1.5
                        {
                            inst.pending.push(PendingAction {
                                fire_at: now + e.emit_frequency,
                                kind: ActionKind::StartEmitter(i),
                            });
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
                            spawn_sub_fx_spawner(&mut commands, &mut inst, sp, &bodies, &places);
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
                            spawn_light_node(&mut commands, &mut inst, l, &bodies, &places);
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
                            inst.node_timeouts
                                .push((ln.name.clone(), now + ln.duration));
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
                        if let Some(&entity) = inst.nodes.get(&arc.asset_name.to_ascii_lowercase())
                        {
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
                                find_attach(
                                    tgt,
                                    &att.attach_bone,
                                    inst.caster,
                                    inst.target,
                                    &bodies,
                                    &places,
                                )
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
                    ActionKind::StartSound(i) => {
                        let snd = &spec.sounds[i];
                        let src_id = match snd.attach_target {
                            AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                            AttachTarget::Caster => inst.caster,
                        };
                        let src_xf = bodies
                            .iter()
                            .find(|(_, b, _, _)| b.0 == src_id)
                            .map(|(_, _, _, xf)| *xf);
                        let src_pos = src_xf.map(|xf| xf.translation());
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
                            // Apply `_fxVolumeOutsideCones` when the listener lies behind
                            // the emitter's forward cone.
                            if snd.volume_outside_cones < 0.999
                                && let Some(xf) = src_xf
                            {
                                let to_cam = (cp - sp).normalize_or_zero();
                                let fwd = xf.forward().as_vec3().normalize_or_zero();
                                let cone_t = ((fwd.dot(to_cam) + 0.25) / 0.75).clamp(0.0, 1.0);
                                gain *= snd.volume_outside_cones
                                    + (1.0 - snd.volume_outside_cones) * cone_t;
                            }
                        }
                        if gain > 0.01 {
                            let size_mult =
                                match snd.sound_size.trim().to_ascii_uppercase().as_str() {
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
                                is_3d: snd.is_3d && !snd.listener.eq_ignore_ascii_case("CAMERA"),
                                world_pos: src_pos,
                                source_entity: Some(src_id),
                                min_distance: snd.min_distance,
                                max_distance: snd.max_distance,
                                cutoff_distance: snd.cutoff_distance,
                                volume_outside_cones: snd.volume_outside_cones,
                                // The start delay was already spent in `pending`.
                                delay: 0.0,
                                always_play: false,
                            });
                            inst.sounds_started.insert(i as u16);
                        }
                        if sound_queue.0.len() > 64 {
                            let drain_n = sound_queue.0.len() - 64;
                            sound_queue.0.drain(0..drain_n);
                        }
                    }
                    ActionKind::StopSound(i) => {
                        // Only a sound this instance started is stopped, and
                        // only once. One with no stop event plays to its end.
                        if inst.sounds_started.remove(&(i as u16))
                            && let Some(snd) = spec.sounds.get(i)
                            && !snd.audio_stop_event.is_empty()
                        {
                            sound_queue.0.push(AttenuatedSoundEvent::stop_only(
                                snd.audio_stop_event.clone(),
                                snd.fade_out_length,
                            ));
                        }
                    }
                    ActionKind::StopGroup(name) => {
                        // A group stops once. Stopping cancels its fire-rate
                        // timer, but not its timeout, and does not stop its
                        // children.
                        if !name.is_empty() && inst.groups_stopped.insert(name.to_ascii_lowercase()) {
                            inst.group_fire.retain(|f| !f.0.eq_ignore_ascii_case(&name));
                            if name.eq_ignore_ascii_case(&inst.spec.master_name) && !inst.master_stopped {
                                inst.master_stopped = true;
                                let timeout_pending = inst.spec.master_timeout_authored > 0.0
                                    && inst.spec.master_timeout == inst.spec.master_timeout_authored
                                    && !inst.master_timed_out;
                                if !timeout_pending {
                                    inst.master_destroy_at = Some(now + 5.0);
                                }
                            }
                            inst.events.push(FxEvent::Stopped(name));
                        }
                    }
                    ActionKind::StopNode(name) => {
                        let key = name.to_ascii_lowercase();
                        let hide_on_stop = inst
                            .spec
                            .emitters
                            .iter()
                            .find(|e| e.name.eq_ignore_ascii_case(&name))
                            .map(|e| e.hide_on_stop)
                            .unwrap_or(true);
                        if let Some(ent) = inst.nodes.remove(&key) {
                            if hide_on_stop {
                                commands.entity(ent).try_despawn();
                            } else {
                                // `NORMAL` emitter stop: halt further continuous spawning
                                // while allowing living particles to finish their lifespan.
                                commands.queue(move |world: &mut World| {
                                    if let Ok(mut e) = world.get_entity_mut(ent) {
                                        if let Some(mut ce) = e.get_mut::<FxContinuousEmitter>() {
                                            ce.duration = ce.age;
                                        } else {
                                            e.despawn();
                                        }
                                    }
                                });
                            }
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

/// Starts an effect at a place in the world, on no unit: a cutscene's
/// `Play VFX` on an actor the sim does not hold. Answers its entity, so the
/// scene's `Stop Character VFX` can end it.
///
/// An effect whose master group has no timeout runs until it is stopped
/// ([`stop_world_fx`]): the holocom's loop and a ship's engine wash play
/// for as long as the scene keeps them. One with a timeout keeps it whole.
pub fn spawn_world_fx(commands: &mut Commands, fx: ResolvedFx, at: Vec3) -> Entity {
    let run_time = until_stopped(&fx);
    spawn_fx_instance(
        commands,
        Arc::new(fx),
        EntityId(u32::MAX),
        None,
        AbilityId(0),
        at,
        run_time,
    )
}

/// How long a scene's effect runs: its master timeout, or until stopped.
fn until_stopped(fx: &ResolvedFx) -> f32 {
    if fx.master_timeout > 0.0 {
        fx.master_timeout
    } else {
        f32::INFINITY
    }
}

/// The id an effect finds a body by: every [`Body`]'s sim id
/// ([`mirror_body_ids`]), and one a cutscene gives an actor the sim does not
/// hold, so its effects can sit on its bones and follow it.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FxId(pub EntityId);

/// Keeps each body's [`FxId`] the same as its [`Body`], as a body is dressed
/// or the player's moves to another model.
pub fn mirror_body_ids(
    mut commands: Commands,
    changed: Query<(Entity, &Body), Changed<Body>>,
    mut removed: RemovedComponents<Body>,
) {
    for entity in removed.read() {
        if let Ok(mut e) = commands.get_entity(entity) {
            e.remove::<FxId>();
        }
    }
    for (entity, body) in &changed {
        commands.entity(entity).insert(FxId(body.0));
    }
}

/// Ids for cutscene actors the sim does not hold, counted down from the
/// top so they never meet a sim unit's.
static NEXT_ACTOR_ID: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(u32::MAX - 1);

/// The [`FxId`] effects use for `actor`: its body's sim id when it has one,
/// else a fresh one given to it now.
pub fn actor_fx_id(commands: &mut Commands, actor: Entity, body: Option<&Body>) -> EntityId {
    match body {
        Some(body) => body.0,
        None => {
            let id = EntityId(NEXT_ACTOR_ID.fetch_sub(1, std::sync::atomic::Ordering::Relaxed));
            commands.entity(actor).insert(FxId(id));
            id
        }
    }
}

/// Starts an effect on an actor, as a cutscene's `Play VFX` does: its
/// nodes sit on the actor's bones and move with it. Runs as long as
/// [`spawn_world_fx`] says.
pub fn spawn_actor_fx(commands: &mut Commands, fx: ResolvedFx, actor: EntityId) -> Entity {
    spawn_on_actor(commands, fx, actor, None)
}

/// Starts an effect on an actor aimed at `target` (another [`FxId`]): what
/// the effect places on its target, such as the end of a lightning arc,
/// lands there. A character creator's style preview casts at a point in
/// front of the character this way.
pub fn spawn_actor_fx_at(
    commands: &mut Commands,
    fx: ResolvedFx,
    actor: EntityId,
    target: EntityId,
) -> Entity {
    spawn_on_actor(commands, fx, actor, Some(target))
}

fn spawn_on_actor(
    commands: &mut Commands,
    fx: ResolvedFx,
    actor: EntityId,
    target: Option<EntityId>,
) -> Entity {
    let run_time = until_stopped(&fx);
    let entity = spawn_fx_instance(
        commands,
        Arc::new(fx),
        actor,
        target,
        AbilityId(0),
        Vec3::ZERO,
        run_time,
    );
    commands.entity(entity).queue(|mut e: EntityWorldMut| {
        if let Some(mut inst) = e.get_mut::<FxInstance>() {
            inst.anchor_override = None;
            inst.ground_pos = None;
        }
    });
    entity
}

/// Marks a running effect to end on its next step, as its timeout would:
/// a cutscene's `Stop Character VFX`, or the scene closing.
#[derive(Component)]
pub struct FxStopNow;

/// Ends an effect [`spawn_world_fx`] started (see [`FxStopNow`]). Unlike
/// despawning it, its pieces and looping sounds end with it.
pub fn stop_world_fx(commands: &mut Commands, effect: Entity) {
    commands.entity(effect).try_insert(FxStopNow);
}

pub(super) fn spawn_sub_fx_instance(
    commands: &mut Commands,
    sub_fx: Arc<ResolvedFx>,
    caster: EntityId,
    target: Option<EntityId>,
    ability: AbilityId,
    anchor: Vec3,
) -> Entity {
    let run_time = if sub_fx.master_timeout > 0.0 {
        sub_fx.master_timeout.clamp(0.5, 4.0)
    } else {
        1.5
    };
    spawn_fx_instance(commands, sub_fx, caster, target, ability, anchor, run_time)
}

fn spawn_fx_instance(
    commands: &mut Commands,
    sub_fx: Arc<ResolvedFx>,
    caster: EntityId,
    target: Option<EntityId>,
    ability: AbilityId,
    anchor: Vec3,
    run_time: f32,
) -> Entity {
    let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let debris_picks = build_debris_picks(&sub_fx, seed);
    let mut initial_events = vec![FxEvent::FxStart];
    if !sub_fx.master_name.is_empty() {
        initial_events.push(FxEvent::Started(sub_fx.master_name.clone()));
    }
    let group_names = build_group_names(&sub_fx);
    commands
        .spawn(FxInstance {
            spec: sub_fx,
            owner_caster: caster,
            caster,
            target,
            ability,
            on_hit: false,
            channel: None,
            appearance: None,
            saw_arrival: false,
            anchor_override: Some(anchor),
            ground_pos: Some(anchor),
            age: 0.0,
            tick_accum: 0.0,
            tick_count: 0,
            oneshot_fired: false,
            sounds_started: HashSet::new(),
            guessed_ends: HashSet::new(),
            start_delay: 0.0,
            started: true,
            implicit_applied: true,
            lost_target_fired: false,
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
            group_fire: Vec::new(),
            groups_stopped: HashSet::new(),
            master_stop_fired: false,
            master_stopped: false,
            master_destroy_at: None,
            master_timed_out: false,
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
