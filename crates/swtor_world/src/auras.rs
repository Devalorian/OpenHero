//! What an ability leaves behind: its buffs and debuffs (`sim::aura`), from
//! its effect records (`fmt_swtor::gom::effect`).
//!
//! An ability's effect records call one another (`effAction_CallEffect`):
//! the ones nothing calls run when it lands, and they call the rest on the
//! caster or the target. A record that lasts (a duration) is an aura; one
//! that does not runs at once and may call further records.
//!
//! Each record and sub-effect is gated by conditions. The ones that depend
//! on the moment (alive, enemy, in range, resolve, the hit landing) are
//! left to the sim, which applies an aura only when the strike lands and
//! checks resolve itself. The ones that depend on the character's build
//! (a skill-tree ability, a discipline, a charge count, a random proc) read
//! false here: a character with only its trained abilities, as the player
//! is. `Else` reads as the opposite of the sub-effect before it.

use std::collections::{BTreeMap, BTreeSet};

use fmt_swtor::gom::effect::{self, Call, EffectRecord, SubEffect};
use fmt_swtor::gom::known;
use sim::aura::{Absorb, AuraDef, AuraTick, AuraUse, Stat};
use sim::resolve::{Attack, DamageType};

use crate::abilities::Ability;
use crate::combat::{Caster, Keys, Kind, Tables};

/// Whether a condition holds for a character with only its trained
/// abilities, or is the sim's to judge when the aura lands (`true`).
pub fn holds(c: &effect::Condition, known: &BTreeSet<u64>) -> bool {
    use effect::*;
    if c.kind == COND_HAS_ABILITY {
        return c.ability.is_some_and(|id| known.contains(&id)) != c.negated;
    }
    match c.kind {
        COND_IF_CALLED_BY_EFFECT
        | COND_IS_ALIVE
        | COND_IS_ENEMY
        | COND_IS_FRIEND
        | COND_IN_RANGE
        | COND_IS_IN_COMBAT
        | COND_IS_NOT_IN_COMBAT
        | COND_IS_PLAYER
        | COND_IS_NOT_PLAYER
        | COND_IF_SPELL_HIT
        | COND_IF_PRIMARY_TARGET
        | COND_IS_NOT_IN_COVER
        | COND_NOT_HAS_EFFECT
        | COND_IS_NOT_DUAL_WIELDING => true,
        // ImmuneByResolve: the sim checks resolve when the aura lands.
        79 => true,
        _ => false,
    }
}

/// Which of a record's sub-effects run, in order: each one's conditions all
/// hold, `Else` taking the opposite of the sub-effect before it.
pub fn runs(subs: &[SubEffect], known: &BTreeSet<u64>) -> Vec<bool> {
    let mut out = Vec::with_capacity(subs.len());
    let mut previous = true;
    for s in subs {
        let ok = s.checks.iter().all(|c| {
            if c.kind == effect::COND_ELSE {
                !previous
            } else {
                holds(c, known)
            }
        });
        out.push(ok);
        previous = ok;
    }
    out
}

/// Whether a record runs at all: its first sub-effect, when it holds no
/// actions, is the record's own gate.
pub fn gate(r: &EffectRecord, known: &BTreeSet<u64>) -> bool {
    match r.subs.first() {
        Some(s) if s.actions.is_empty() => s.checks.iter().all(|c| holds(c, known)),
        _ => true,
    }
}

/// Run when the effect is applied (no trigger, or on apply or refresh), or
/// when its projectile arrives, which in the sim is when it lands.
fn immediate(triggers: &[i64]) -> bool {
    triggers.iter().all(|t| {
        matches!(
            *t,
            effect::TRIGGER_ON_APPLY | effect::TRIGGER_ON_REFRESH | 3 | 19
        )
    })
}

/// What an ability's records leave, and do at once, when it lands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Index into `Ability::effect_records`, and whether it goes on the user.
    pub auras: Vec<(usize, bool)>,
    /// The target's cast is interrupted, locked for this long.
    pub interrupt_ms: Option<u64>,
    /// Some record stuns, roots or slows: the auras carry it.
    pub controls: bool,
}

/// Follows the calls from the records nothing calls.
pub fn plan(a: &Ability) -> Plan {
    let mut out = Plan::default();
    let records = &a.effect_records;
    let by_number: BTreeMap<i64, usize> = records
        .iter()
        .enumerate()
        .map(|(i, (n, _, _))| (*n, i))
        .collect();
    let mut called = BTreeSet::new();
    for (_, _, r) in records {
        for (s, action) in r.actions() {
            if let Some(c) = Call::of(s, action) {
                called.insert(c.effect);
            }
            if matches!(
                action.kind,
                known::ACTION_STUN | effect::ACTION_IMMOBILIZE | known::ACTION_MOVEMENT_SPEED
            ) {
                out.controls = true;
            }
        }
    }
    let walk = Walk {
        records,
        by_number: &by_number,
        known: &a.known_abilities,
        self_only: a.numbers.max_range_metres.unwrap_or(0.0) <= 0.0
            || matches!(a.numbers.target_rule, Some(0) | Some(11)),
        friendly: a.numbers.target_rule == Some(3),
    };
    let mut seen = BTreeSet::new();
    for (i, (n, _, _)) in records.iter().enumerate() {
        if *n >= 1 && !called.contains(n) {
            walk.visit(i, None, 0, &mut seen, &mut out);
        }
    }
    out
}

struct Walk<'a> {
    records: &'a [(i64, String, EffectRecord)],
    by_number: &'a BTreeMap<i64, usize>,
    known: &'a BTreeSet<u64>,
    /// The ability goes on its user (no reach, or a self target rule).
    self_only: bool,
    /// It goes on a friend (a heal's target rule).
    friendly: bool,
}

impl Walk<'_> {
    /// Who a lasting record goes on: the caster when a call says so; a
    /// debuff on the target; a buff on the user of an attack or of a
    /// self-only ability, on the friend a friendly ability targets.
    fn on_self(&self, r: &EffectRecord, to_caster: Option<bool>) -> bool {
        if to_caster == Some(true) {
            return true;
        }
        match r.buff_type {
            Some(effect::BUFF_NEGATIVE) => false,
            Some(effect::BUFF_POSITIVE) => !self.friendly,
            _ => self.self_only,
        }
    }

    fn visit(
        &self,
        i: usize,
        to_caster: Option<bool>,
        depth: u32,
        seen: &mut BTreeSet<usize>,
        out: &mut Plan,
    ) {
        let r = &self.records[i].2;
        if depth > 4 || !gate(r, self.known) {
            return;
        }
        if r.lasts() {
            if seen.insert(i) {
                out.auras.push((i, self.on_self(r, to_caster)));
            }
            return;
        }
        for (s, ok) in r.subs.iter().zip(runs(&r.subs, self.known)) {
            if !ok || !immediate(&s.triggers) {
                continue;
            }
            for action in &s.actions {
                if let Some(c) = Call::of(s, action)
                    && let Some(&j) = self.by_number.get(&c.effect)
                {
                    self.visit(j, Some(c.to_caster), depth + 1, seen, out);
                }
                if action.kind == known::ACTION_ABILITY_INTERRUPT {
                    out.interrupt_ms = Some(crate::arsenal::INTERRUPT_LOCK_MS);
                }
            }
        }
    }
}

/// How far one unit of a knockback's momentum (`effParam_Momentum`) throws,
/// in cm: Force Push (3) throws about 12 m ([estimate]: the distance is
/// the server's physics).
pub const KNOCKBACK_CM_PER_MOMENTUM: f32 = 400.0;

/// The sim's stat for a `STAT_*` id, if it plays one.
pub fn stat_of(id: i64) -> Option<Stat> {
    Some(match id {
        8 => Stat::MaxHealth,
        21 => Stat::Reduction(DamageType::Elemental),
        22 => Stat::Reduction(DamageType::Internal),
        23 => Stat::Reduction(DamageType::Kinetic),
        24 => Stat::Reduction(DamageType::Energy),
        44 => Stat::HealingTaken,
        46 => Stat::DamageTaken,
        48 => Stat::Armour,
        79 => Stat::DamageDone,
        81 => Stat::Threat,
        83 => Stat::HealingDone,
        114 => Stat::Accuracy(Attack::Melee),
        115 => Stat::Defence(Attack::Melee),
        116 => Stat::Critical(Attack::Melee),
        120 => Stat::Accuracy(Attack::Ranged),
        121 => Stat::Defence(Attack::Ranged),
        122 => Stat::Critical(Attack::Ranged),
        133 => Stat::Critical(Attack::Force),
        135 => Stat::Critical(Attack::Tech),
        232 => Stat::Accuracy(Attack::Force),
        233 => Stat::Accuracy(Attack::Tech),
        234 => Stat::Defence(Attack::Force),
        235 => Stat::Defence(Attack::Tech),
        _ => return None,
    })
}

fn per_mille(v: f32) -> i32 {
    (v * 1000.0).round() as i32
}

/// The attack an over-time action is resolved as, by its spell type.
fn attack_of(action: &known::Action) -> Attack {
    match action.int(known::PARAM_SPELL_TYPE) {
        Some(3) => Attack::Force,
        Some(2) => Attack::Tech,
        _ if action.kind == known::ACTION_DAMAGE => Attack::Tech,
        _ => Attack::Melee,
    }
}

/// The sim's aura for a record, with its over-time amounts and absorbs
/// worked at the caster's level from the install's tables.
pub fn aura_def(
    a: &Ability,
    name: &str,
    r: &EffectRecord,
    on_self: bool,
    tables: &Tables,
    keys: &Keys,
    caster: Caster,
) -> AuraDef {
    let mut def = AuraDef::new(
        play::rotation::ability(name),
        r.duration_ms.unwrap_or(0).max(0) as u64,
    );
    def.positive = match r.buff_type {
        Some(effect::BUFF_POSITIVE) => true,
        Some(effect::BUFF_NEGATIVE) => false,
        _ => on_self,
    };
    def.hidden = r.hidden;
    def.max_stacks = r.max_stacks.unwrap_or(1).clamp(1, 99) as u32;
    def.resolve = r
        .subs
        .first()
        .is_some_and(|s| s.actions.is_empty() && s.conditions.contains(&79));
    let key = keys.key(caster.attacker);
    let level = crate::combat::read_level(a, caster.level);
    let share = match caster.attacker {
        crate::combat::Attacker::Player => crate::combat::PLAYER_WEAPON_SHARE,
        crate::combat::Attacker::Rank(_) => crate::combat::NPC_WEAPON_SHARE,
    };
    let standard_healing = tables.at(Kind::Healing, key, level).unwrap_or(0) as f32;
    for (s, ok) in r.subs.iter().zip(runs(&r.subs, &a.known_abilities)) {
        if !ok {
            continue;
        }
        let on_tick = s.triggers.contains(&effect::TRIGGER_ON_TICK);
        let pre_damage = s.triggers.contains(&12);
        let on_damage = s.triggers.contains(&effect::TRIGGER_ON_DAMAGE_TAKEN);
        for action in &s.actions {
            let amount = action
                .float(known::PARAM_AMOUNT)
                .filter(|v| *v != 0.0)
                .or(action.float(known::PARAM_MULTIPLIER))
                .unwrap_or(0.0);
            match action.kind {
                known::ACTION_STAT_MODIFIER if immediate(&s.triggers) => {
                    if let (Some(stat), Some(id)) = (
                        action.int(known::PARAM_STAT_ID).and_then(stat_of),
                        action.int(known::PARAM_STAT_ID),
                    ) && amount != 0.0
                    {
                        let _ = id;
                        def.stats.push((stat, per_mille(amount)));
                    }
                }
                known::ACTION_MOVEMENT_SPEED if immediate(&s.triggers) => {
                    if let Some(p) = action.float(known::PARAM_MULTIPLIER)
                        && p > 0.0
                        && p < 100.0
                    {
                        def.slow = Some(p.round() as u32);
                    }
                }
                known::ACTION_STUN if immediate(&s.triggers) => def.stun = true,
                effect::ACTION_BALLISTIC_IMPULSE if immediate(&s.triggers) => {
                    let momentum = action.float(effect::P_MOMENTUM).unwrap_or(0.0);
                    def.knockback = (momentum * KNOCKBACK_CM_PER_MOMENTUM).round() as i32;
                }
                effect::ACTION_IMMOBILIZE if immediate(&s.triggers) => def.root = true,
                known::ACTION_HEAL if immediate(&s.triggers) => {
                    if let Some(p) = action.float(known::PARAM_MULTIPLIER)
                        && p > 0.0
                    {
                        def.heal_on_apply = per_mille(p);
                    }
                }
                // A hidden record that ticks damage is the delivery of a
                // multi-hit strike the ability's own damage already counts.
                known::ACTION_DAMAGE | known::ACTION_WEAPON_DAMAGE if on_tick && !r.hidden => {
                    let worked = crate::combat::worked_action(
                        a,
                        action.damage,
                        tables,
                        Kind::Damage,
                        key,
                        level,
                        caster.bonus_damage,
                        share,
                        caster.weapon,
                    );
                    if let Ok(w) = worked {
                        let attack = attack_of(action);
                        def.tick = Some(AuraTick {
                            every: r.tick_ms.unwrap_or(1_000).max(100) as u64,
                            amount: (w.min + w.max) / 2,
                            heal: false,
                            attack,
                            // Over-time damage is internal or elemental in
                            // SWTOR; the record's damage type is not named
                            // yet ([verify]).
                            damage_type: if attack.is_weapon() {
                                DamageType::Kinetic
                            } else {
                                DamageType::Internal
                            },
                            can_crit: true,
                        });
                    }
                }
                known::ACTION_HEAL if on_tick => {
                    let d = action.damage;
                    let share = (d.standard_health_min + d.standard_health_max) / 2.0;
                    let amount = (share * standard_healing * 100.0).round() as i64;
                    if amount > 0 {
                        def.tick = Some(AuraTick {
                            every: r.tick_ms.unwrap_or(1_000).max(100) as u64,
                            amount,
                            heal: true,
                            attack: Attack::Force,
                            damage_type: DamageType::Internal,
                            can_crit: true,
                        });
                    }
                }
                known::ACTION_ABSORB_DAMAGE if pre_damage || immediate(&s.triggers) => {
                    let percent = action.float(known::PARAM_MULTIPLIER).unwrap_or(0.0);
                    let d = action.damage;
                    let share = (d.standard_health_min + d.standard_health_max) / 2.0;
                    let fixed = action.float(known::PARAM_AMOUNT).unwrap_or(0.0);
                    // A bubble holds a share of standard health ([estimate]:
                    // the healing table at the caster's level, as a heal).
                    let pool = (share * standard_healing + fixed).max(0.0);
                    def.absorb = Some(Absorb {
                        amount: (pool * 100.0).round() as i64,
                        cut: if percent > 0.0 {
                            per_mille(percent)
                        } else {
                            1_000
                        },
                        // A damage-type parameter limits it to Force and tech
                        // attacks, as Saber Ward's 25% ([verify]).
                        force_tech: action.int(13).is_some() && percent > 0.0,
                    });
                }
                effect::ACTION_REMOVE_EFFECT if on_damage => def.breaks_on_damage = true,
                _ => {}
            }
        }
    }
    def
}

/// Every aura an ability leaves, ready for `sim::AbilityDef::auras`.
pub fn uses(a: &Ability, tables: &Tables, keys: &Keys, caster: Caster) -> Vec<AuraUse> {
    plan(a)
        .auras
        .into_iter()
        .map(|(i, on_self)| {
            let (_, name, r) = &a.effect_records[i];
            AuraUse {
                aura: aura_def(a, name, r, on_self, tables, keys, caster),
                on_self,
            }
        })
        .collect()
}

/// Where an aura's on-screen text and icon are: its record's own name,
/// description and icon, or (a record with none, such as Saber Ward's) the
/// ability's.
#[derive(Debug, Clone, PartialEq)]
pub struct AuraText {
    pub id: play::AbilityId,
    pub name: Option<(String, u64)>,
    pub description: Option<(String, u64)>,
    pub icon: Option<String>,
    /// The record's own name as written, for when no string resolves.
    pub fallback: String,
}

/// The text of each aura an ability leaves.
pub fn texts(a: &Ability) -> Vec<AuraText> {
    plan(a)
        .auras
        .into_iter()
        .map(|(i, _)| {
            let (_, name, r) = &a.effect_records[i];
            let own = r.name_id.map(|id| ("str.abl".to_string(), id as u64));
            AuraText {
                id: play::rotation::ability(name),
                name: own.clone().or_else(|| a.name_ref.clone()),
                description: r
                    .description_id
                    .map(|id| ("str.abl".to_string(), id as u64)),
                icon: r.icon.clone().or_else(|| a.numbers.animation.clone()),
                fallback: r
                    .name
                    .clone()
                    .unwrap_or_else(|| crate::arsenal::display_name(&a.name)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::effect::Condition;
    use fmt_swtor::gom::fields::Fields;
    use fmt_swtor::gom::known::Action;

    fn action(kind: i64, ints: Vec<(i64, i64)>, floats: Vec<(i64, f32)>) -> Action {
        Action {
            kind,
            ints,
            floats,
            ..Action::default()
        }
    }

    fn call(n: i64, to: i64) -> Action {
        action(
            known::ACTION_CALL_EFFECT,
            vec![(effect::P_EFFECT_NUMBER, n), (effect::P_TO_ACTOR, to)],
            vec![],
        )
    }

    fn sub(checks: Vec<Condition>, actions: Vec<Action>) -> SubEffect {
        SubEffect {
            conditions: checks.iter().map(|c| c.kind).collect(),
            checks,
            actions,
            ..SubEffect::default()
        }
    }

    fn has(id: u64) -> Condition {
        Condition {
            kind: effect::COND_HAS_ABILITY,
            ability: Some(id),
            negated: false,
        }
    }

    fn lasting(buff: i64, gate: Vec<Condition>, actions: Vec<Action>) -> EffectRecord {
        EffectRecord {
            duration_ms: Some(6_000),
            buff_type: Some(buff),
            subs: vec![sub(gate, vec![]), sub(vec![], actions)],
            ..EffectRecord::default()
        }
    }

    /// A strike whose main record (1) calls a debuff (2) on its target, a
    /// talent-gated buff (3) on its user, and, unless the target has an
    /// effect, a root (4); `Else` then a slow (5).
    fn strike(known: &[u64]) -> Ability {
        let mut a = Ability::from_record(
            "abl.test.strike",
            &Fields {
                header_ids: vec![],
                class: 0,
                fields: vec![],
            },
        );
        a.numbers.max_range_metres = Some(0.4);
        a.numbers.target_rule = Some(2);
        let main = EffectRecord {
            subs: vec![
                sub(vec![], vec![]),
                sub(
                    vec![],
                    vec![call(2, effect::ACTOR_TARGET), call(3, effect::ACTOR_CASTER)],
                ),
                sub(
                    vec![Condition {
                        kind: effect::COND_HAS_EFFECT,
                        ..Condition::default()
                    }],
                    vec![call(4, effect::ACTOR_TARGET)],
                ),
                sub(
                    vec![Condition {
                        kind: effect::COND_ELSE,
                        ..Condition::default()
                    }],
                    vec![call(5, effect::ACTOR_TARGET)],
                ),
            ],
            ..EffectRecord::default()
        };
        let trauma = lasting(
            effect::BUFF_NEGATIVE,
            vec![],
            vec![action(
                known::ACTION_STAT_MODIFIER,
                vec![(known::PARAM_STAT_ID, 44)],
                vec![(known::PARAM_AMOUNT, -0.2)],
            )],
        );
        let talent = lasting(
            effect::BUFF_POSITIVE,
            vec![has(77)],
            vec![action(
                known::ACTION_STAT_MODIFIER,
                vec![(known::PARAM_STAT_ID, 79)],
                vec![(known::PARAM_AMOUNT, 0.05)],
            )],
        );
        let root = lasting(
            effect::BUFF_NEGATIVE,
            vec![],
            vec![action(effect::ACTION_IMMOBILIZE, vec![], vec![])],
        );
        let slow = lasting(
            effect::BUFF_NEGATIVE,
            vec![],
            vec![action(
                known::ACTION_MOVEMENT_SPEED,
                vec![],
                vec![(known::PARAM_MULTIPLIER, 50.0)],
            )],
        );
        a.effect_records = vec![
            (1, "abl.test.strike/1/1".into(), main),
            (2, "abl.test.strike/1/2".into(), trauma),
            (3, "abl.test.strike/1/3".into(), talent),
            (4, "abl.test.strike/1/4".into(), root),
            (5, "abl.test.strike/1/5".into(), slow),
        ];
        a.known_abilities = std::sync::Arc::new(known.iter().copied().collect());
        a
    }

    fn caster() -> Caster {
        Caster {
            attacker: crate::combat::Attacker::Player,
            level: 1,
            bonus_damage: 0.0,
            weapon: None,
        }
    }

    #[test]
    fn calls_are_followed_and_build_passives_gate_them() {
        let p = plan(&strike(&[]));
        // The debuff on the target, and the Else branch's slow: no talent,
        // and the target has no effect.
        assert_eq!(p.auras, vec![(1, false), (4, false)]);
        assert!(p.controls);
        let p = plan(&strike(&[77]));
        assert_eq!(p.auras, vec![(1, false), (2, true), (4, false)]);
    }

    #[test]
    fn records_become_the_sims_auras() {
        let a = strike(&[77]);
        let uses = uses(&a, &Tables::default(), &Keys::default(), caster());
        let trauma = &uses[0].aura;
        assert!(!trauma.positive && !uses[0].on_self);
        assert_eq!(trauma.duration, 6_000);
        assert_eq!(trauma.stats, vec![(Stat::HealingTaken, -200)]);
        assert_eq!(trauma.id, play::rotation::ability("abl.test.strike/1/2"));
        assert!(uses[1].aura.positive && uses[1].on_self);
        assert_eq!(uses[1].aura.stats, vec![(Stat::DamageDone, 50)]);
        assert_eq!(uses[2].aura.slow, Some(50));
        let texts = texts(&a);
        assert_eq!(texts.len(), 3);
        assert_eq!(texts[0].id, trauma.id);
    }
}
