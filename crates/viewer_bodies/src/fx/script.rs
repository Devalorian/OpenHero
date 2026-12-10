//! Live appearance scripts: each use or hit of an ability with scripts
//! starts one run of each script, and the run starts its effects as its
//! steps run.
//!
//! A run starts when its cue arrives: a script the ability names itself
//! starts on the use, and a script an effect names starts on the hit. The
//! run then hears the caster's and the target's animation notes, the
//! projectile events of its ability, and the end of its appearance (see
//! [`super::appearance`]). The step rules are in
//! `swtor_world::appearance_script`.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use play::{AbilityId, EntityId};
use swtor_world::appearance_script::{Context, EffResult, Output, Run, ScriptPlan, Start};
use viewer::state::Game;

use super::*;
use crate::projectile_oracle::{ProjectileOracle, ProjectileTriggerKind};

/// How long a note stays available to a run that starts just after it, in
/// seconds. A body's animation and the effect cue come from the same fight
/// event but reach the body and the effects in separate systems.
const NOTE_REPLAY: f32 = 0.3;
/// A run older than this is dropped even if its appearance never ended.
/// OpenHero's own bound.
const RUN_LIMIT: f32 = 150.0;

/// One live run of a script.
pub(super) struct LiveRun {
    plan: Arc<ScriptPlan>,
    run: Run,
    caster: EntityId,
    target: Option<EntityId>,
    ability: AbilityId,
    ground_pos: Option<Vec3>,
    /// The appearance the run's effects end with.
    appearance: u64,
    /// The effects started under each handle, for `StopFX`.
    handles: HashMap<String, Vec<Entity>>,
    born: f32,
    /// Set until the run has heard the notes from just before it started.
    fresh: bool,
    /// The hits of its use the run has heard.
    hits: u32,
    /// When it heard the last one.
    last_hit: f32,
}

/// Every live script run.
#[derive(Resource, Default)]
pub struct FxScripts {
    runs: Vec<LiveRun>,
    /// Recent notes: the body, the ability animation it was playing, the
    /// note and the time.
    recent: Vec<(EntityId, Option<AbilityId>, u32, f32)>,
    seed: u32,
}

/// The effects a step asked for, waiting to be spawned or stopped.
struct Effects<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    shake: &'a mut FxCameraShake,
    game: Option<&'a Game>,
}

fn log_on() -> bool {
    std::env::var("OPENHERO_FX_LOG").is_ok()
}

impl FxScripts {
    fn random(&mut self) -> f32 {
        // A small xorshift; the scripts' random chances need no more.
        let mut x = self.seed.wrapping_add(0x9e37_79b9);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    fn context(&mut self, game: Option<&Game>, i: usize) -> Context {
        let r = &self.runs[i];
        let (caster, target, ability, born, name) =
            (r.caster, r.target, r.ability, r.born, r.plan.name.clone());
        let same = self.runs.iter().enumerate().any(|(j, o)| {
            j != i
                && o.caster == caster
                && o.ability == ability
                && (o.born - born).abs() < 0.05
                && o.plan.name == name
                && o.run.executed(1)
        });
        let mut ctx = Context {
            target_exists: target.is_some(),
            target_is_caster: target == Some(caster),
            caster_weapons: self.runs[i].plan.caster_weapons.clone(),
            random: self.random(),
            same_appearance_played: same,
            ..Default::default()
        };
        if let Some(g) = game {
            ctx.caster_in_combat = g.world.in_combat(caster);
            if let Some(u) = g.world.unit(caster) {
                ctx.caster_stealthed = u.stealthed;
                ctx.caster_in_cover = u.in_cover;
            }
            if let Some(t) = target.and_then(|t| g.world.unit(t)) {
                ctx.death_blow = !t.alive();
            } else {
                ctx.target_exists = false;
            }
        }
        ctx
    }

    /// Starts the runs a cue begins, or feeds a hit to the runs of its use.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cue(
        &mut self,
        commands: &mut Commands,
        now: f32,
        cue: &FxCue,
        plans: &[Arc<ScriptPlan>],
        appearances: &mut FxAppearances,
        shake: &mut FxCameraShake,
        game: Option<&Game>,
        instances: &mut Query<(Entity, &mut FxInstance)>,
    ) {
        let debuff = game
            .and_then(|g| g.world.ability(cue.ability))
            .and_then(|d| d.debuff)
            .map(|(id, _)| id);
        if cue.on_hit {
            let result = EffResult(cue.result.unwrap_or(1));
            // The hit's result goes to the runs of the same use. A later hit
            // of a run that already has one, as each tick of a channel,
            // replays the run.
            for r in &mut self.runs {
                if r.caster == cue.caster
                    && r.ability == cue.ability
                    && r.plan.start == Start::Use
                    && !r.run.ended()
                {
                    r.run.add_result(result);
                    // Hits in the same frame are the targets of one area
                    // attack, not later ticks.
                    if r.hits > 0 && now - r.last_hit > 0.05 {
                        r.run.replay(&r.plan.script);
                    }
                    r.hits += 1;
                    r.last_hit = now;
                }
            }
        }
        let start = if cue.on_hit { Start::Hit } else { Start::Use };
        for plan in plans.iter().filter(|p| p.start == start) {
            let appearance = appearances.begin_script(now, cue, plan.effects_hold(), debuff);
            appearances.fresh.push(appearance);
            let mut run = Run::new(&plan.script);
            if let Some(r) = cue.result {
                run.add_result(EffResult(r));
            }
            if log_on() {
                let h = plan.effects_hold();
                println!(
                    "script {} ({}): animation {}, projectile {}, buff {}",
                    plan.name,
                    if cue.on_hit { "hit" } else { "use" },
                    h.animation,
                    h.projectile,
                    h.buff
                );
            }
            self.runs.push(LiveRun {
                plan: plan.clone(),
                run,
                caster: cue.caster,
                target: cue.target,
                ability: cue.ability,
                ground_pos: cue.ground_pos,
                appearance,
                handles: HashMap::new(),
                born: now,
                fresh: true,
                hits: u32::from(cue.on_hit),
                last_hit: now,
            });
            let i = self.runs.len() - 1;
            let ctx = self.context(game, i);
            let r = &mut self.runs[i];
            let out = r.run.start(&r.plan.script, &ctx);
            let mut fx = Effects { commands, shake, game };
            apply(&mut fx, r, out, instances, "start");
        }
    }
}

trait Hold {
    fn effects_hold(&self) -> swtor_world::fx::AppearanceHold;
}

impl Hold for ScriptPlan {
    /// What holds the script's appearance. Every resolved effect of a plan
    /// carries the same hold.
    fn effects_hold(&self) -> swtor_world::fx::AppearanceHold {
        self.effects
            .iter()
            .flatten()
            .map(|e| e.appearance_hold)
            .next()
            .unwrap_or(swtor_world::fx::AppearanceHold {
                known: true,
                animation: self
                    .script
                    .actions
                    .iter()
                    .any(|a| a.who == fmt_swtor::gom::epp::Who::Caster && !a.overlay),
                projectile: false,
                buff: false,
            })
    }
}

/// Does what a run's steps asked for.
fn apply(
    fx: &mut Effects,
    r: &mut LiveRun,
    out: Vec<Output>,
    instances: &mut Query<(Entity, &mut FxInstance)>,
    why: &str,
) {
    if out.is_empty() {
        return;
    }
    let cue = FxCue {
        caster: r.caster,
        target: r.target,
        ability: r.ability,
        on_hit: r.plan.start == Start::Hit,
        ground_pos: r.ground_pos,
        result: None,
    };
    // Effects from the end of a run outlive its appearance (inferred).
    let appearance = (!r.run.ended()).then_some(r.appearance);
    let script = &r.plan.script;
    for o in out {
        match o {
            Output::Effect(i) => {
                let cmd = &script.effects[i];
                if log_on() {
                    println!("script {} {why}: step {} effect {}", r.plan.name, cmd.step, cmd.fx);
                }
                let Some(Some(spec)) = r.plan.effects.get(i) else {
                    continue;
                };
                // A looping effect started after its appearance ended would
                // never be stopped, so the end of a run starts none (inferred).
                if appearance.is_none() && spec.is_looping {
                    continue;
                }
                let ent = spawn_cue_effect(
                    fx.commands,
                    spec.clone(),
                    &cue,
                    appearance,
                    fx.shake,
                    fx.game,
                    (None, None, None, None),
                );
                if let Some(h) = cmd.handle.as_deref().filter(|h| !h.is_empty()) {
                    r.handles.entry(h.to_ascii_lowercase()).or_default().push(ent);
                }
            }
            Output::Stop(handle) => {
                if log_on() {
                    println!("script {} {why}: stop {handle}", r.plan.name);
                }
                for ent in r.handles.remove(&handle.to_ascii_lowercase()).unwrap_or_default() {
                    match instances.get_mut(ent) {
                        Ok((_, mut inst)) => {
                            remove_instance_quiet(fx.commands, ent, &mut inst);
                        }
                        Err(_) => {
                            fx.commands.entity(ent).try_despawn();
                        }
                    }
                }
            }
            Output::Shake(i) => {
                let sh = &script.camera_shakes[i];
                if sh.magnitude <= 0.0001 || sh.duration <= 0.01 {
                    continue;
                }
                let actor = match sh.actor {
                    Some(fmt_swtor::gom::epp::ActorRole::Caster) => 3u8,
                    Some(fmt_swtor::gom::epp::ActorRole::Target) => 4,
                    _ => 2,
                };
                let player = fx.game.and_then(|g| g.world.units.first().map(|u| u.id));
                let allowed = match actor {
                    3 => player.is_none_or(|p| p == r.caster),
                    4 => player.is_none_or(|p| r.target == Some(p)),
                    _ => true,
                };
                if allowed {
                    let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    fx.shake
                        .active
                        .push(ActiveShake::new(sh.magnitude, sh.duration, 0.0, actor, seed));
                }
            }
            Output::Voice(i) | Output::Weapon(i) => {
                let list = if matches!(o, Output::Voice(_)) {
                    &r.plan.voices
                } else {
                    &r.plan.weapons
                };
                if let Some(Some(spec)) = list.get(i) {
                    spawn_cue_effect(
                        fx.commands,
                        spec.clone(),
                        &cue,
                        None,
                        fx.shake,
                        fx.game,
                        (None, None, None, None),
                    );
                }
            }
            Output::Action(i) => {
                // The body plays the ability's animations through its own
                // driver; the runner only reports them here.
                if log_on() {
                    let a = &script.actions[i];
                    println!(
                        "script {} {why}: step {} action {:?} {}",
                        r.plan.name, a.step, a.who, a.action
                    );
                }
            }
        }
    }
}

/// Removes an effect at once. Its sounds stop through their own path.
fn remove_instance_quiet(commands: &mut Commands, ent: Entity, inst: &mut FxInstance) {
    for child in inst.owned.drain(..) {
        commands.entity(child).try_despawn();
    }
    inst.appearance = None;
    commands.entity(ent).try_despawn();
}

/// Feeds the notes, projectile events and appearance ends of this frame to
/// the live runs.
#[allow(clippy::too_many_arguments)]
pub fn step_scripts(
    mut commands: Commands,
    time: Res<Time>,
    mut scripts: ResMut<FxScripts>,
    mut appearances: ResMut<FxAppearances>,
    mut shake: ResMut<FxCameraShake>,
    game: Option<Res<Game>>,
    mut oracle: ResMut<ProjectileOracle>,
    mut instances: Query<(Entity, &mut FxInstance)>,
) {
    let now = time.elapsed_secs();
    let game = game.as_deref();
    let scripts = &mut *scripts;
    // Notes, stamped with the ability animation each body was playing.
    for (who, note) in take_body_notes() {
        scripts
            .recent
            .push((who, super::appearance::caster_action(who), note, now));
    }
    scripts.recent.retain(|r| now - r.3 <= NOTE_REPLAY);
    let projectile_events = oracle.drain_script_events();
    let ended: HashMap<u64, bool> = appearances.just_ended.drain(..).collect();
    if scripts.runs.is_empty() {
        return;
    }
    let recent = scripts.recent.clone();
    for i in 0..scripts.runs.len() {
        let fresh = std::mem::take(&mut scripts.runs[i].fresh);
        let notes: Vec<(EntityId, Option<AbilityId>, u32)> = recent
            .iter()
            .filter(|n| fresh || n.3 >= now)
            .map(|n| (n.0, n.1, n.2))
            .collect();
        for (who, playing, note) in notes {
            let (caster, target, ability) = {
                let r = &scripts.runs[i];
                (r.caster, r.target, r.ability)
            };
            // A caster note counts only from the run's own ability animation.
            let as_caster = who == caster && playing == Some(ability);
            let as_target = Some(who) == target && who != caster;
            if !as_caster && !as_target {
                continue;
            }
            let ctx = scripts.context(game, i);
            let r = &mut scripts.runs[i];
            let out = if as_caster {
                r.run.caster_note(&r.plan.script, &ctx, note)
            } else {
                r.run.target_note(&r.plan.script, &ctx, note)
            };
            let mut fx = Effects { commands: &mut commands, shake: &mut shake, game };
            apply(&mut fx, r, out, &mut instances, &format!("note {note}"));
        }
        for ev in &projectile_events {
            let (caster, ability) = (scripts.runs[i].caster, scripts.runs[i].ability);
            if ev.caster != caster || ev.ability != ability {
                continue;
            }
            let ctx = scripts.context(game, i);
            let r = &mut scripts.runs[i];
            let s = &r.plan.script;
            let out = match ev.kind {
                ProjectileTriggerKind::Collide => r.run.projectile_collide(s, &ctx, &ev.projectile_name),
                ProjectileTriggerKind::Near => r.run.projectile_near(s, &ctx, &ev.projectile_name),
                ProjectileTriggerKind::Timeout => r.run.projectile_timeout(s, &ctx, &ev.projectile_name),
            };
            let mut fx = Effects { commands: &mut commands, shake: &mut shake, game };
            apply(&mut fx, r, out, &mut instances, "projectile");
        }
        let appearance = scripts.runs[i].appearance;
        let too_old = now - scripts.runs[i].born > RUN_LIMIT;
        if ended.contains_key(&appearance) || too_old {
            let ctx = scripts.context(game, i);
            let r = &mut scripts.runs[i];
            let out = r.run.end(&r.plan.script, &ctx);
            let mut fx = Effects { commands: &mut commands, shake: &mut shake, game };
            apply(&mut fx, r, out, &mut instances, "end");
        }
    }
    scripts.runs.retain(|r| !r.run.ended());
}
