//! Buffs and debuffs from the game's own effect records: what an ability
//! leaves on its target or its user for a time. Each is an [`AuraDef`]
//! (built from the effect record by `swtor_world::abilities`): its stat
//! modifiers, a stun, root or slow, a damage or heal over time, an absorb.
//! The world keeps the ones running ([`Aura`]), ticks them, and folds their
//! stats into every hit and heal.
//!
//! Stacking follows the record: applying an aura again refreshes its time
//! and adds a stack up to its stack limit; stacks are per caster, as SWTOR
//! keeps two players' copies of one debuff apart.

use crate::resolve::{Attack, DamageType};
use crate::{Event, World};
use play::{AbilityId, EntityId};
use swtor_prep::combat::{Centi, Ms};

/// A stat an aura changes, as the effect records' `ModifyStat` names them
/// (`STAT_cbt_*`). Every value is per mille (100 = 10%).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    /// `cbt_damage_done_modifier_percentage`: damage the unit deals.
    DamageDone,
    /// `cbt_damage_received_modifier_percentage`: damage the unit takes.
    DamageTaken,
    /// `cbt_healing_done_modifier_percentage`.
    HealingDone,
    /// `cbt_healing_received_modifier_percentage` (Trauma: -200).
    HealingTaken,
    /// `cbt_melee_defense`, `cbt_ranged_defense`, `cbt_force_defense`,
    /// `cbt_tech_defense`: avoiding (or resisting) that kind of attack.
    Defence(Attack),
    /// `cbt_damage_reduction_<type>`: damage of that type taken.
    Reduction(DamageType),
    /// `cbt_<kind>_critical_chance`, for that kind of attack.
    Critical(Attack),
    /// `cbt_<kind>_accuracy`.
    Accuracy(Attack),
    /// `cbt_health_max`, as a share of the unit's maximum health.
    MaxHealth,
    /// `cbt_threat_generated_modifier_percentage`.
    Threat,
    /// `rtg_armor` as a share (Sundered: armour down).
    Armour,
}

/// What an aura does each tick: damage (or healing) per tick, from the
/// tables at the caster's level as a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuraTick {
    pub every: Ms,
    pub amount: Centi,
    pub heal: bool,
    pub attack: Attack,
    pub damage_type: DamageType,
    pub can_crit: bool,
}

/// A shield on its wearer (`effAction_AbsorbDamage`): it takes `cut` per
/// mille of each hit (of Force and tech attacks only, when `force_tech`),
/// up to `amount` in all (0: no limit while it lasts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Absorb {
    pub amount: Centi,
    pub cut: i32,
    pub force_tech: bool,
}

/// One buff or debuff, as its effect record sets it up.
#[derive(Debug, Clone, PartialEq)]
pub struct AuraDef {
    /// The effect record's own id (its name hashed as an ability's is), for
    /// its name and icon on the HUD and in the combat log.
    pub id: AbilityId,
    /// Shown in the buff tray (true) or the debuff tray.
    pub positive: bool,
    /// Kept off the HUD (`SetHidden`): it still works.
    pub hidden: bool,
    pub duration: Ms,
    pub max_stacks: u32,
    /// Per stack, per mille.
    pub stats: Vec<(Stat, i32)>,
    /// The wearer cannot act or move while it lasts.
    pub stun: bool,
    /// The wearer cannot move while it lasts, but can act.
    pub root: bool,
    /// The wearer moves at this percentage of its speed.
    pub slow: Option<u32>,
    pub tick: Option<AuraTick>,
    /// Restored at once on applying, per mille of the wearer's maximum
    /// health after the aura's own `MaxHealth` (Enure).
    pub heal_on_apply: i32,
    pub absorb: Option<Absorb>,
    /// Ends when its wearer takes damage (`OnDamageTaken` removes it): the
    /// crowd control that damage breaks.
    pub breaks_on_damage: bool,
    /// Resolve keeps it off a target that is immune (`ImmuneByResolve`).
    pub resolve: bool,
    /// Throws the wearer this far from its source, in cm, when applied
    /// (`effAction_BallisticImpulse`: Force Push).
    pub knockback: i32,
}

impl AuraDef {
    /// An aura that does nothing yet, shown as a buff, for `duration`.
    pub fn new(id: AbilityId, duration: Ms) -> AuraDef {
        AuraDef {
            id,
            positive: true,
            hidden: false,
            duration,
            max_stacks: 1,
            stats: vec![],
            stun: false,
            root: false,
            slow: None,
            tick: None,
            heal_on_apply: 0,
            absorb: None,
            breaks_on_damage: false,
            resolve: false,
            knockback: 0,
        }
    }
}

/// An aura an ability leaves when it lands: on its user or on its target.
#[derive(Debug, Clone, PartialEq)]
pub struct AuraUse {
    pub aura: AuraDef,
    pub on_self: bool,
}

/// An aura running on a unit.
#[derive(Debug, Clone, PartialEq)]
pub struct Aura {
    pub def: AuraDef,
    pub source: EntityId,
    pub target: EntityId,
    pub stacks: u32,
    pub started: Ms,
    pub ends: Ms,
    pub next_tick: Ms,
    /// What its absorb can still take.
    pub absorb_left: Centi,
    /// Maximum health it added, taken away again when it ends.
    pub health_added: Centi,
}

/// Resolve, as SWTOR's server runs it (no client data; community
/// description, the constants are estimates): each stun fills a bar by its
/// length, a full bar makes the unit immune to stuns and roots for a while,
/// and the bar drains.
pub mod resolve_bar {
    use swtor_prep::combat::Ms;
    /// A full bar.
    pub const FULL: i32 = 1_000;
    /// Points a stun adds per second it holds.
    pub const PER_STUN_SECOND: i32 = 200;
    /// Points a root or a knockdown adds per second.
    pub const PER_ROOT_SECOND: i32 = 100;
    /// How long a full bar keeps the unit immune.
    pub const IMMUNE_MS: Ms = 8_000;
    /// Points the bar loses each second while not full.
    pub const DRAIN_PER_SECOND: i32 = 100;
}

impl World {
    /// The sum of a stat over every aura on `who`, per mille.
    pub fn aura_stat(&self, who: EntityId, stat: Stat) -> i32 {
        self.auras
            .iter()
            .filter(|a| a.target == who && a.ends > self.now)
            .flat_map(|a| {
                a.def
                    .stats
                    .iter()
                    .filter(move |(s, _)| *s == stat)
                    .map(move |(_, v)| *v * a.stacks as i32)
            })
            .sum()
    }

    /// Whether an aura holds `who` in place.
    pub fn rooted(&self, who: EntityId) -> bool {
        self.auras
            .iter()
            .any(|a| a.target == who && a.def.root && a.ends > self.now)
    }

    /// The strongest slow an aura puts on `who`, in percent of its speed.
    pub fn aura_slow(&self, who: EntityId) -> Option<u32> {
        self.auras
            .iter()
            .filter(|a| a.target == who && a.ends > self.now)
            .filter_map(|a| a.def.slow)
            .min()
    }

    /// The auras running on `who`.
    pub fn auras_on(&self, who: EntityId) -> impl Iterator<Item = &Aura> {
        self.auras
            .iter()
            .filter(move |a| a.target == who && a.ends > self.now)
    }

    /// Whether resolve keeps crowd control off `who` now.
    pub fn resolve_immune(&self, who: EntityId) -> bool {
        self.unit(who)
            .is_some_and(|u| self.now < u.resolve_immune_until)
    }

    /// Puts `def` on `on`, from `by`: refreshed and stacked when `by`'s copy
    /// is already there.
    pub fn apply_aura(&mut self, by: EntityId, on: EntityId, def: &AuraDef) {
        let now = self.now;
        let Some(u) = self.unit(on) else { return };
        if !u.alive() {
            return;
        }
        let cc = def.stun || def.root;
        if cc && self.resolve_immune(on) {
            return;
        }
        // A boss shrugs off a stun, as `World::stun` has it.
        if def.stun && !u.staggerable {
            return;
        }
        let ends = now + def.duration.max(crate::TICK);
        let existing = self
            .auras
            .iter_mut()
            .position(|a| a.def.id == def.id && a.target == on && a.source == by);
        let stacks = match existing {
            Some(i) => {
                let a = &mut self.auras[i];
                a.stacks = (a.stacks + 1).min(def.max_stacks.max(1));
                a.ends = ends;
                if let Some(ab) = def.absorb {
                    a.absorb_left = ab.amount;
                }
                a.stacks
            }
            None => {
                let mut health_added = 0;
                let share = def
                    .stats
                    .iter()
                    .filter(|(s, _)| *s == Stat::MaxHealth)
                    .map(|(_, v)| *v)
                    .sum::<i32>();
                if let Some(u) = self.unit_mut(on) {
                    if share != 0 {
                        health_added = u.max_hp * i64::from(share) / 1_000;
                        u.max_hp += health_added;
                        if health_added > 0 {
                            u.hp += health_added;
                        }
                        u.hp = u.hp.clamp(1, u.max_hp);
                    }
                }
                self.auras.push(Aura {
                    def: def.clone(),
                    source: by,
                    target: on,
                    stacks: 1,
                    started: now,
                    ends,
                    next_tick: now + def.tick.map_or(Ms::MAX / 2, |t| t.every.max(crate::TICK)),
                    absorb_left: def.absorb.map_or(0, |a| a.amount),
                    health_added,
                });
                1
            }
        };
        self.events.push(Event::AuraApplied {
            who: on,
            by,
            aura: def.id,
            stacks,
            until: ends,
        });
        if def.heal_on_apply > 0
            && let Some(u) = self.unit_mut(on)
        {
            let before = u.hp;
            u.hp = (u.hp + u.max_hp * i64::from(def.heal_on_apply) / 1_000).min(u.max_hp);
            let amount = u.hp - before;
            self.events.push(Event::Healed {
                by,
                on,
                ability: def.id,
                amount,
                critical: false,
            });
        }
        if def.knockback > 0 && by != on {
            self.knock_back(by, on, def.knockback);
        }
        if def.stun {
            self.stun(by, on, def.id, def.duration);
        }
        if cc {
            self.fill_resolve(on, def.duration, def.stun);
        }
    }

    /// A stun or root fills `who`'s resolve bar; a full one makes it immune.
    /// Only players carry resolve against NPCs' crowd control here.
    pub(crate) fn fill_resolve(&mut self, who: EntityId, ms: Ms, stun: bool) {
        let now = self.now;
        let Some(u) = self.unit_mut(who) else { return };
        if u.brain.is_some() || now < u.resolve_immune_until {
            return;
        }
        let per = if stun {
            resolve_bar::PER_STUN_SECOND
        } else {
            resolve_bar::PER_ROOT_SECOND
        };
        u.resolve = (u.resolve + per * ms as i32 / 1_000).min(resolve_bar::FULL);
        if u.resolve >= resolve_bar::FULL {
            // Immunity starts once the crowd control now on it ends.
            let held = u.stunned_until.max(now);
            u.resolve_immune_until = held + resolve_bar::IMMUNE_MS;
            self.events.push(Event::ResolveFull {
                who,
                until: held + resolve_bar::IMMUNE_MS,
            });
        }
    }

    /// Takes off every aura of `id` on `who` (a break on damage, a cleanse).
    pub fn remove_aura(&mut self, who: EntityId, id: AbilityId) {
        let now = self.now;
        for a in &mut self.auras {
            if a.target == who && a.def.id == id && a.ends > now {
                a.ends = now;
            }
        }
        self.expire_auras(now);
    }

    /// Damage and healing over time, then the auras that ran out.
    pub(crate) fn tick_auras(&mut self, now: Ms) {
        // Resolve drains while not full, and empties when immunity ends.
        for u in &mut self.units {
            if u.resolve > 0 {
                if now >= u.resolve_immune_until && u.resolve >= resolve_bar::FULL {
                    if u.resolve_immune_until > 0 {
                        u.resolve = 0;
                    }
                } else if now >= u.resolve_immune_until && now >= u.stunned_until {
                    // It drains only once the unit is free again.
                    let loss = resolve_bar::DRAIN_PER_SECOND * crate::TICK as i32 / 1_000;
                    u.resolve = (u.resolve - loss.max(1)).max(0);
                }
            }
        }
        let mut due = vec![];
        for (i, a) in self.auras.iter_mut().enumerate() {
            if let Some(t) = a.def.tick
                && now >= a.next_tick
                && now <= a.ends
            {
                due.push(i);
                a.next_tick += t.every.max(crate::TICK);
            }
        }
        for i in due {
            let a = self.auras[i].clone();
            let Some(t) = a.def.tick else { continue };
            if !self.unit(a.target).is_some_and(|u| u.alive()) {
                continue;
            }
            self.over_time(a.source, a.target, a.def.id, t, a.stacks);
        }
        self.expire_auras(now);
    }

    fn over_time(&mut self, by: EntityId, on: EntityId, id: AbilityId, t: AuraTick, stacks: u32) {
        let amount = t.amount * i64::from(stacks.max(1));
        let inst = crate::PeriodicInstance {
            ability: id,
            source: by,
            target: on,
            tick_amount: amount,
            interval_ms: t.every,
            next_tick: self.now,
            ends: self.now + 1,
            is_heal: t.heal,
            attack: t.attack,
            damage_type: t.damage_type,
            can_crit: t.can_crit,
        };
        // `tick_periodics`, which runs next this step, applies it with every
        // multiplier, as it does the ability-borne ones.
        self.periodics.push(inst);
    }

    fn expire_auras(&mut self, now: Ms) {
        if !self.auras.iter().any(|a| a.ends <= now) {
            return;
        }
        let mut ended = vec![];
        self.auras.retain(|a| {
            if a.ends <= now {
                ended.push(a.clone());
                false
            } else {
                true
            }
        });
        for a in ended {
            if a.health_added != 0
                && let Some(u) = self.unit_mut(a.target)
            {
                u.max_hp = (u.max_hp - a.health_added).max(1);
                if u.hp > 0 {
                    u.hp = u.hp.min(u.max_hp);
                }
            }
            if a.def.stun
                && let Some(u) = self.unit_mut(a.target)
                && u.stunned_until > now
            {
                u.stunned_until = now;
            }
            self.events.push(Event::AuraRemoved {
                who: a.target,
                aura: a.def.id,
            });
        }
    }

    /// Damage `by` deals to `on` after both sides' auras: damage done and
    /// taken, and the target's reduction for the damage type.
    pub(crate) fn aura_scaled_damage(
        &self,
        by: EntityId,
        on: EntityId,
        amount: Centi,
        damage_type: DamageType,
    ) -> Centi {
        let done = i64::from(1_000 + self.aura_stat(by, Stat::DamageDone)).max(0);
        let taken = i64::from(1_000 + self.aura_stat(on, Stat::DamageTaken)).max(0);
        let cut = i64::from(
            self.aura_stat(on, Stat::Reduction(damage_type))
                .clamp(0, 1_000),
        );
        amount * done / 1_000 * taken / 1_000 * (1_000 - cut) / 1_000
    }

    /// Healing `by` gives `on` after both sides' auras.
    pub(crate) fn aura_scaled_heal(&self, by: EntityId, on: EntityId, amount: Centi) -> Centi {
        let done = i64::from(1_000 + self.aura_stat(by, Stat::HealingDone)).max(0);
        let taken = i64::from(1_000 + self.aura_stat(on, Stat::HealingTaken)).max(0);
        amount * done / 1_000 * taken / 1_000
    }

    /// What `on`'s absorbs take from a hit of `amount`, used up as they
    /// go: the rest gets through.
    pub(crate) fn soak(&mut self, on: EntityId, amount: Centi, attack: Attack) -> (Centi, Centi) {
        let now = self.now;
        let mut left = amount;
        let mut spent = vec![];
        for a in &mut self.auras {
            if left <= 0 || a.target != on || a.ends <= now {
                continue;
            }
            let Some(ab) = a.def.absorb else { continue };
            if ab.force_tech && attack.is_weapon() {
                continue;
            }
            let mut take = left * i64::from(ab.cut.clamp(0, 1_000)) / 1_000;
            if ab.amount > 0 {
                take = take.min(a.absorb_left);
                a.absorb_left -= take;
                if a.absorb_left <= 0 {
                    spent.push(a.def.id);
                    a.ends = now;
                }
            }
            left -= take;
        }
        if !spent.is_empty() {
            self.expire_auras(now);
        }
        (left, amount - left)
    }

    /// The crowd control that damage breaks, broken: called when `on` takes
    /// damage.
    pub(crate) fn break_on_damage(&mut self, on: EntityId) {
        let now = self.now;
        let mut any = false;
        for a in &mut self.auras {
            if a.target == on && a.def.breaks_on_damage && a.ends > now {
                a.ends = now;
                any = true;
            }
        }
        if any {
            self.expire_auras(now);
        }
    }
}

impl World {
    /// `who`'s stats for one roll of an `attack`, with its auras' defence
    /// (or resist), critical chance, accuracy and armour folded in: as the
    /// attacker its critical chance and accuracy count, as the target its
    /// defence and armour.
    pub fn effective_stats(&self, who: EntityId, attack: Attack) -> crate::resolve::Stats {
        let Some(u) = self.unit(who) else {
            return crate::resolve::Stats::PLAYER;
        };
        let mut s = u.stats;
        if !self.auras.iter().any(|a| a.target == who) {
            return s;
        }
        let defence = self.aura_stat(who, Stat::Defence(attack));
        if attack.is_weapon() {
            s.defence += defence;
        } else {
            s.resist += defence;
        }
        s.crit += self.aura_stat(who, Stat::Critical(attack));
        s.accuracy += self.aura_stat(who, Stat::Accuracy(attack));
        let armour = self.aura_stat(who, Stat::Armour);
        if armour != 0 {
            s.armour = (s.armour * (1_000 + armour) / 1_000).clamp(0, 1_000);
        }
        s
    }

    /// `who`'s speed now: nothing while rooted, its slowest slow otherwise.
    pub fn speed_of(&self, who: EntityId) -> i32 {
        let Some(u) = self.unit(who) else { return 0 };
        if self.rooted(who) {
            return 0;
        }
        let base = u.speed_at(self.now);
        match self.aura_slow(who) {
            Some(p) => base.min(u.speed * p as i32 / 100),
            None => base,
        }
    }
}

impl World {
    /// The auras an ability leaves on its target, once its strike landed.
    pub(crate) fn apply_target_auras(
        &mut self,
        by: EntityId,
        t: EntityId,
        def: &crate::AbilityDef,
    ) {
        for u in def.auras.iter().filter(|u| !u.on_self) {
            self.apply_aura(by, t, &u.aura);
        }
    }
}

/// How long a knockback's flight takes ([estimate]).
pub const KNOCKBACK_MS: Ms = 600;

impl World {
    /// Throws `on` straight away from `by`, `cm` further off, along the
    /// ground: a boss or a unit in cover stays put.
    pub fn knock_back(&mut self, by: EntityId, on: EntityId, cm: i32) {
        let now = self.now;
        let (Some(from), Some(to)) = (
            self.unit(by).map(|u| u.position),
            self.unit(on)
                .map(|u| (u.position, u.staggerable, u.in_cover)),
        ) else {
            return;
        };
        let (at, staggerable, in_cover) = to;
        if !staggerable || in_cover {
            return;
        }
        let (dx, dy) = ((at[0] - from[0]) as i64, (at[1] - from[1]) as i64);
        let len = crate::isqrt(dx * dx + dy * dy).max(1);
        let end = [
            at[0] + (dx * i64::from(cm) / len) as i32,
            at[1] + (dy * i64::from(cm) / len) as i32,
            at[2],
        ];
        if let Some(u) = self.unit_mut(on) {
            u.leaping = Some(crate::Leap {
                from: at,
                to: end,
                start: now,
                end: now + KNOCKBACK_MS,
            });
        }
    }
}
