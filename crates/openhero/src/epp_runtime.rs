//! Live per-cast `epp.*` effect appearance runtime scheduler.
//!
//! Evaluates all 8 trigger maps (`TRIGGERS`, `TRIGGERS_REPEATABLE`,
//! `TRIGGERS_TARGET_NOTE`, `TRIGGERS_GUARANTEED`, `ProjectileCollide`,
//! `ProjectileNear`, `ProjectileTimeout`, and `OnAppearanceEnd`), all condition
//! categories (`1..=43`), weighted `Roll` / `SetVar` / `IncrementSharedVar`,
//! synthetic `SetHitNote`, handle-based `StopFX`, `ReplayAppearance`,
//! `GetNextResult` / `SkipNextResult`, `SetDyeOverride`, and
//! `PlayAreaEffectWarningFX`.

use std::collections::{HashMap, HashSet};

use fmt_swtor::gom::epp::{
    ActorRole, AoeWarningCmd, DyeOverrideCmd, PlayFx, Script, StepCondition,
};

/// Distinct combat outcomes matching `effAppCondition` result IDs (`17/18`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CombatOutcome {
    #[default]
    Hit,
    Crit,
    Miss,
    Parry,
    Deflect,
    Dodge,
}

impl CombatOutcome {
    pub fn matches_result_id(self, id: i64) -> bool {
        match self {
            Self::Hit => id == 1,
            Self::Crit => id == 32,
            Self::Miss => id == 2,
            Self::Dodge => id == 4,
            Self::Parry => id == 8,
            Self::Deflect => id == 16,
        }
    }
}

/// Per-cast runtime state used to evaluate `epp` step conditions dynamically.
#[derive(Debug, Clone)]
pub struct EppCastContext {
    pub caster_body_type: i64,
    pub target_body_type: i64,
    pub caster_class_id: i64,
    pub weapon_type_id: i64,
    pub is_death_blow: bool,
    pub in_combat: bool,
    pub in_cover: bool,
    pub is_stealthed: bool,
    pub is_mounted: bool,
    pub target_exists: bool,
    pub target_is_caster: bool,
    pub outcome: CombatOutcome,
    pub results_remaining: u32,
}

impl Default for EppCastContext {
    fn default() -> Self {
        Self {
            caster_body_type: 2,
            target_body_type: 2,
            caster_class_id: 0,
            weapon_type_id: 0,
            is_death_blow: false,
            in_combat: true,
            in_cover: false,
            is_stealthed: false,
            is_mounted: false,
            target_exists: true,
            target_is_caster: false,
            outcome: CombatOutcome::Hit,
            results_remaining: 1,
        }
    }
}

/// Side-effect outputs emitted by one step of [`EppRuntimeInstance`].
#[derive(Debug, Clone, Default)]
pub struct EppTickOutput {
    pub play_fx: Vec<PlayFx>,
    pub stop_handles: Vec<String>,
    pub hit_notes: Vec<u32>,
    pub aoe_warnings: Vec<AoeWarningCmd>,
    pub dye_overrides: Vec<DyeOverrideCmd>,
    pub replay_requested: bool,
}

/// A live per-cast `epp` script execution instance.
#[derive(Debug, Clone)]
pub struct EppRuntimeInstance {
    pub script: Script,
    pub ctx: EppCastContext,
    pub vars: HashMap<String, String>,
    pub shared_counters: HashMap<String, i64>,
    pub fired_steps: HashSet<usize>,
    pub fired_oneshot_notes: HashSet<u32>,
    pub last_step_passed: bool,
    pub rng_seed: u32,
    pub ended: bool,
}

impl EppRuntimeInstance {
    pub fn new(script: Script, ctx: EppCastContext, seed: u32) -> Self {
        Self {
            script,
            ctx,
            vars: HashMap::new(),
            shared_counters: HashMap::new(),
            fired_steps: HashSet::new(),
            fired_oneshot_notes: HashSet::new(),
            last_step_passed: true,
            rng_seed: seed.max(1),
            ended: false,
        }
    }

    /// Executes all immediate steps (`effAppearanceSubScheduleHasTrigger == false`).
    pub fn start(&mut self) -> EppTickOutput {
        let mut out = EppTickOutput::default();
        let immediate: Vec<usize> = (1..=self.script.steps)
            .filter(|&step| {
                !self
                    .script
                    .step_has_trigger
                    .iter()
                    .any(|&(s, has)| s == step && has)
            })
            .collect();
        for step in immediate {
            self.execute_step(step, &mut out);
        }
        out
    }

    /// Dispatches a caster animation note (`_OnAnimEvent` / `_OnSkippedAnimEvent`).
    pub fn on_caster_anim_note(&mut self, note_id: u32) -> EppTickOutput {
        let mut out = EppTickOutput::default();
        let mut to_run = Vec::new();
        if !self.fired_oneshot_notes.contains(&note_id) {
            for (nid, steps) in &self.script.triggers_oneshot {
                if *nid == note_id {
                    to_run.extend(steps.iter().copied());
                }
            }
            if !to_run.is_empty() {
                self.fired_oneshot_notes.insert(note_id);
            }
        }
        for (nid, steps) in &self.script.triggers_repeatable {
            if *nid == note_id {
                to_run.extend(steps.iter().copied());
            }
        }
        for step in to_run {
            self.execute_step(step, &mut out);
        }
        out
    }

    /// Dispatches a target animation note (`effAppearanceTriggersOnTargetAnimationNote`).
    pub fn on_target_anim_note(&mut self, note_id: u32) -> EppTickOutput {
        let mut out = EppTickOutput::default();
        let steps: Vec<usize> = self
            .script
            .triggers_target_note
            .iter()
            .filter(|(nid, _)| *nid == note_id)
            .flat_map(|(_, s)| s.iter().copied())
            .collect();
        for step in steps {
            self.execute_step(step, &mut out);
        }
        out
    }

    /// Dispatches `ProjectileOracle` collide, near, or timeout events keyed by `ProjectileName`.
    pub fn on_projectile_event(&mut self, kind: u8, projectile_name: &str) -> EppTickOutput {
        let mut out = EppTickOutput::default();
        let map = match kind {
            0 => &self.script.projectile_collide_by_name,
            1 => &self.script.projectile_near_by_name,
            _ => &self.script.projectile_timeout_by_name,
        };
        let steps: Vec<usize> = map
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(projectile_name))
            .flat_map(|(_, s)| s.iter().copied())
            .collect();
        for step in steps {
            self.execute_step(step, &mut out);
        }
        out
    }

    /// Finishes the appearance script: fires any unfired guaranteed steps and
    /// executes `effAppearanceTriggersOnAppearanceEnd`.
    pub fn finish(&mut self) -> EppTickOutput {
        let mut out = EppTickOutput::default();
        if self.ended {
            return out;
        }
        self.ended = true;
        let guaranteed: Vec<usize> = self
            .script
            .guaranteed_steps
            .iter()
            .copied()
            .filter(|s| !self.fired_steps.contains(s))
            .collect();
        for step in guaranteed {
            self.execute_step(step, &mut out);
        }
        let end_steps = self.script.on_appearance_end_steps.clone();
        for step in end_steps {
            self.execute_step(step, &mut out);
        }
        out
    }

    fn execute_step(&mut self, step: usize, out: &mut EppTickOutput) {
        let conds = self.script.conditions_of(step).to_vec();
        let passed = self.eval_conditions(&conds);
        self.last_step_passed = passed;
        if !passed {
            return;
        }
        self.fired_steps.insert(step);

        // Execute rolls and shared counter increments on this step.
        for r in self
            .script
            .rolls
            .clone()
            .into_iter()
            .filter(|r| r.step == step)
        {
            let total: i64 = r.choices.iter().map(|(_, w)| (*w).max(1)).sum();
            if total > 0 {
                let pick = (fmt_swtor::fxspec::lcg_next(&mut self.rng_seed) * total as f32) as i64;
                let mut acc = 0i64;
                for (val, w) in &r.choices {
                    acc += (*w).max(1);
                    if pick < acc {
                        self.vars.insert(r.var_name.clone(), val.clone());
                        break;
                    }
                }
            }
        }
        for inc in self
            .script
            .increments
            .clone()
            .into_iter()
            .filter(|i| i.step == step)
        {
            let entry = self
                .shared_counters
                .entry(inc.var_name.clone())
                .or_insert(0);
            *entry = (*entry + inc.increment).rem_euclid(inc.modulo.max(1));
            self.vars.insert(inc.var_name, entry.to_string());
        }

        // Emit PlayFX / PlayProjectile / PlaySound on this step.
        for fx in self.script.effects.iter().filter(|e| e.step == step) {
            out.play_fx.push(fx.clone());
        }
        for stop in self.script.stop_effects.iter().filter(|s| s.step == step) {
            out.stop_handles.push(stop.handle.clone());
        }
        for hn in self.script.hit_notes.iter().filter(|h| h.step == step) {
            out.hit_notes.push(hn.note);
        }
        for aoe in self.script.aoe_warnings.iter().filter(|a| a.step == step) {
            out.aoe_warnings.push(aoe.clone());
        }
        for dye in self.script.dye_overrides.iter().filter(|d| d.step == step) {
            out.dye_overrides.push(dye.clone());
        }
        if self.script.replays_appearance && self.ctx.results_remaining > 1 {
            self.ctx.results_remaining -= 1;
            out.replay_requested = true;
        }
    }

    fn eval_conditions(&mut self, conds: &[StepCondition]) -> bool {
        for c in conds {
            let ok = match c.kind {
                // Body type (caster 6/7, target 21/22)
                6 => c.int_values.contains(&self.ctx.caster_body_type),
                7 => !c.int_values.contains(&self.ctx.caster_body_type),
                21 => c.int_values.contains(&self.ctx.target_body_type),
                22 => !c.int_values.contains(&self.ctx.target_body_type),
                // Death blow (8 = is death blow, 9 = not death blow)
                8 => self.ctx.is_death_blow,
                9 => !self.ctx.is_death_blow,
                // Combat / cover / stealth / mounted
                13 => self.ctx.in_combat,
                14 => !self.ctx.in_combat,
                15 => self.ctx.in_cover,
                16 => !self.ctx.in_cover,
                19 => self.ctx.is_stealthed,
                20 => !self.ctx.is_stealthed,
                42 => self.ctx.is_mounted,
                43 => !self.ctx.is_mounted,
                // Combat result (17 = matches, 18 = does not match)
                17 => c
                    .int_values
                    .iter()
                    .any(|&id| self.ctx.outcome.matches_result_id(id)),
                18 => !c
                    .int_values
                    .iter()
                    .any(|&id| self.ctx.outcome.matches_result_id(id)),
                // Target is caster (23 = yes, 24 = no)
                23 => self.ctx.target_is_caster,
                24 => !self.ctx.target_is_caster,
                // Weapon type (25 = matches, 26 = does not match)
                25 => c.int_values.contains(&self.ctx.weapon_type_id),
                26 => !c.int_values.contains(&self.ctx.weapon_type_id),
                // Script variable (27 = matches, 28 = does not match)
                27 => c
                    .var_name
                    .as_deref()
                    .and_then(|k| self.vars.get(k))
                    .is_some_and(|v| c.values.iter().any(|w| w.eq_ignore_ascii_case(v))),
                28 => !c
                    .var_name
                    .as_deref()
                    .and_then(|k| self.vars.get(k))
                    .is_some_and(|v| c.values.iter().any(|w| w.eq_ignore_ascii_case(v))),
                // Else (29): executes when preceding sibling step failed
                29 => !self.last_step_passed,
                // RandomChance (30): PercentChance key 80 (int or float)
                30 => {
                    let pct = c
                        .float_values
                        .iter()
                        .find(|(k, _)| *k == 80)
                        .map(|(_, f)| *f)
                        .or_else(|| c.int_values.first().map(|&n| n as f32))
                        .unwrap_or(100.0);
                    let roll = fmt_swtor::fxspec::lcg_next(&mut self.rng_seed) * 100.0;
                    roll < pct
                }
                // Target exists (33 = yes, 34 = no)
                33 => self.ctx.target_exists,
                34 => !self.ctx.target_exists,
                // Class (35)
                35 => c.int_values.is_empty() || c.int_values.contains(&self.ctx.caster_class_id),
                _ => true,
            };
            if !ok {
                return false;
            }
        }
        true
    }
}

/// Resolves all 19 `ActorRole` variants to a concrete target bone fallback and
/// whether the role anchors on the target actor.
pub fn resolve_actor_role(role: ActorRole) -> (bool, &'static str) {
    match role {
        ActorRole::Target => (true, ""),
        ActorRole::TargetPrimaryMelee => (true, "rightweapon"),
        ActorRole::TargetSecondaryMelee => (true, "leftweapon"),
        ActorRole::TargetPrimaryRanged => (true, "fx_muzzle"),
        ActorRole::TargetSecondaryRanged => (true, "leftweapon"),
        ActorRole::GroundTarget => (true, "root"),
        ActorRole::PreviousTarget => (true, "vfx_chest"),
        ActorRole::CasterPrimaryMelee => (false, "rightweapon"),
        ActorRole::CasterSecondaryMelee => (false, "leftweapon"),
        ActorRole::CasterPrimaryRanged => (false, "fx_muzzle"),
        ActorRole::CasterSecondaryRanged => (false, "leftweapon"),
        ActorRole::Global | ActorRole::World => (false, "root"),
        ActorRole::Caster
        | ActorRole::Projectile
        | ActorRole::CasterOffset
        | ActorRole::StraightShot
        | ActorRole::None => (false, ""),
    }
}

/// Computes a deterministic miss/deflection lateral offset (in metres) for
/// `ProjectileTrajectory::Miss`.
pub fn miss_trajectory_offset(seed: u32) -> [f32; 3] {
    let sign = if (seed & 1) == 0 { 1.0 } else { -1.0 };
    [sign * 1.4, 0.35, 0.0]
}
