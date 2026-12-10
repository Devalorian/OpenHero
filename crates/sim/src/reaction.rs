//! What auras do when something happens to their wearers: the sub-effects
//! of an effect record that wait for a trigger (`effTrigger_*`), such as a
//! proc on a critical hit, a charge gained each time an ability is used, a
//! clean-up when the aura ends. Each is an [`aura::Reaction`]: when it runs,
//! what it checks, whom its deeds go to and what they are.
//!
//! The world calls [`World::react`] at each moment a trigger names (a hit
//! landing, a heal, an ability used, an aura ending, combat starting or
//! ending, a kill), with what happened as a [`Ctx`]. Reactions may set off
//! further ones (a proc's buff ending, a strike from a proc); the chain stops
//! [`MAX_DEPTH`] deep, as a safeguard against records that call each other.

use crate::aura::{Aura, Check, Deed, On, Reaction, Whom};
use crate::{Event, PeriodicInstance, World};
use play::{AbilityId, EntityId};

/// How deep reactions may set one another off in one moment.
pub const MAX_DEPTH: u8 = 4;

/// What set a reaction off: the other side (whom the wearer hit, who hit
/// it), the ability, and whether it was a critical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Ctx {
    pub other: Option<EntityId>,
    pub ability: Option<AbilityId>,
    pub critical: bool,
}

impl World {
    /// Runs the reactions of every aura on `who` that wait for `on`.
    pub fn react(&mut self, who: EntityId, on: On, ctx: Ctx) {
        if self.react_depth >= MAX_DEPTH {
            return;
        }
        let now = self.now;
        let ready: Vec<Aura> = self
            .auras
            .iter()
            .filter(|a| {
                a.target == who && a.ends > now && a.def.reactions.iter().any(|r| r.on == on)
            })
            .cloned()
            .collect();
        for a in ready {
            self.react_aura(&a, on, ctx);
        }
    }

    /// Runs one aura's reactions that wait for `on`: an aura that is still
    /// on, or one coming off (its clean-up).
    pub fn react_aura(&mut self, a: &Aura, on: On, ctx: Ctx) {
        if self.react_depth >= MAX_DEPTH {
            return;
        }
        self.react_depth += 1;
        let now = self.now;
        for (i, r) in a
            .def
            .reactions
            .iter()
            .enumerate()
            .filter(|(_, r)| r.on == on)
        {
            let i = i as u8;
            let resting = self
                .proc_rests
                .iter()
                .any(|&(w, id, j, until)| w == a.target && id == a.def.id && j == i && until > now);
            if resting || !self.passes(a, r, ctx) {
                continue;
            }
            if r.every > 0 {
                self.proc_rests.retain(|&(_, _, _, until)| until > now);
                self.proc_rests.push((a.target, a.def.id, i, now + r.every));
            }
            self.perform(a, r, ctx);
        }
        self.react_depth -= 1;
    }

    fn whom(&self, a: &Aura, w: Whom, ctx: Ctx) -> Option<EntityId> {
        match w {
            Whom::Wearer => Some(a.target),
            Whom::Source => Some(a.source),
            Whom::Other => ctx.other,
        }
    }

    fn passes(&mut self, a: &Aura, r: &Reaction, ctx: Ctx) -> bool {
        for c in &r.checks {
            let ok = match c {
                Check::Critical => ctx.critical,
                Check::Chance(per_mille) => self.rng.chance(*per_mille as i32),
                Check::Has { who, aura, negated } => {
                    let has = self.whom(a, *who, ctx).is_some_and(|w| {
                        self.auras_on(w)
                            .any(|x| x.def.id == *aura || x.def.from == *aura)
                    });
                    has != *negated
                }
                Check::Ability(list) => ctx.ability.is_some_and(|x| list.contains(&x)),
                Check::AbilityTag(tags) => ctx
                    .ability
                    .and_then(|x| self.ability(x))
                    .is_some_and(|d| d.tags.iter().any(|t| tags.contains(t))),
                Check::HasTag { who, tags, negated } => {
                    let has = self.whom(a, *who, ctx).is_some_and(|w| {
                        self.auras_on(w)
                            .any(|x| x.def.tags.iter().any(|t| tags.contains(t)))
                    });
                    has != *negated
                }
                Check::Charges(n) => self.charges_of(a) >= *n,
                Check::HealthUnder { who, per_mille } => self
                    .whom(a, *who, ctx)
                    .and_then(|w| self.unit(w))
                    .is_some_and(|u| u.hp * 1_000 < u.max_hp * i64::from(*per_mille)),
                Check::Enemy(enemy) => {
                    let (Some(me), Some(other)) =
                        (self.unit(a.target), ctx.other.and_then(|o| self.unit(o)))
                    else {
                        return false;
                    };
                    me.opposes(other) == *enemy
                }
            };
            if !ok {
                return false;
            }
        }
        true
    }

    /// The charges the running copy of `a` holds now.
    fn charges_of(&self, a: &Aura) -> u32 {
        self.auras
            .iter()
            .find(|x| x.def.id == a.def.id && x.target == a.target && x.source == a.source)
            .map_or(a.charges, |x| x.charges)
    }

    fn perform(&mut self, a: &Aura, r: &Reaction, ctx: Ctx) {
        let Some(to) = self.whom(a, r.to, ctx) else {
            return;
        };
        for d in &r.deeds {
            match d {
                // Whoever put the aura on does what it does: the player
                // whose passive procs, the caster whose debuff goes off.
                Deed::Apply(def) => self.apply_aura(a.source, to, def),
                Deed::RemoveSelf => {
                    let now = self.now;
                    for x in &mut self.auras {
                        if x.def.id == a.def.id
                            && x.target == a.target
                            && x.source == a.source
                            && x.ends > now
                        {
                            x.ends = now;
                            x.cut = true;
                        }
                    }
                    self.expire_now();
                }
                Deed::Remove(id) => self.remove_aura(to, *id),
                Deed::RemoveTagged(tags) => {
                    let ids: Vec<AbilityId> = self
                        .auras_on(to)
                        .filter(|x| x.def.tags.iter().any(|t| tags.contains(t)))
                        .map(|x| x.def.id)
                        .collect();
                    for id in ids {
                        self.remove_aura(to, id);
                    }
                }
                Deed::Charges { tags, n } if tags.is_empty() => self.add_charges(a, *n),
                Deed::Charges { tags, n } => {
                    let tagged: Vec<Aura> = self
                        .auras_on(to)
                        .filter(|x| x.def.tags.iter().any(|t| tags.contains(t)))
                        .cloned()
                        .collect();
                    for x in tagged {
                        self.add_charges(&x, *n);
                    }
                }
                Deed::Cooldown(ability, by) => self.move_cooldown(to, *ability, *by),
                Deed::Heal(per_mille) => {
                    let Some(u) = self.unit_mut(to) else { continue };
                    if !u.alive() {
                        continue;
                    }
                    let before = u.hp;
                    u.hp = (u.hp + u.max_hp * i64::from(*per_mille) / 1_000).min(u.max_hp);
                    let amount = u.hp - before;
                    self.events.push(Event::Healed {
                        by: a.source,
                        on: to,
                        ability: a.def.id,
                        amount,
                        critical: false,
                    });
                }
                Deed::Resource(amount) => {
                    if let Some(u) = self.unit_mut(to) {
                        if *amount >= 0 {
                            u.resource.gain(*amount);
                        } else {
                            u.resource.spend(-*amount);
                        }
                    }
                }
                Deed::Damage(t) => {
                    // A strike its owner's aura makes goes at the other
                    // side of what happened, never at the owner.
                    let to = if to == a.source {
                        match ctx.other {
                            Some(o) if o != a.source => o,
                            _ => continue,
                        }
                    } else {
                        to
                    };
                    let inst = PeriodicInstance {
                        ability: a.def.id,
                        source: a.source,
                        target: to,
                        tick_amount: t.amount,
                        interval_ms: t.every,
                        next_tick: self.now,
                        ends: self.now + 1,
                        is_heal: false,
                        attack: t.attack,
                        damage_type: t.damage_type,
                        can_crit: t.can_crit,
                    };
                    self.periodic_hit(inst);
                }
            }
        }
    }

    /// Adds `n` charges (or spends them) to the running copy of `a`, up to
    /// its limit; at none left it comes off, unless it keeps at zero.
    fn add_charges(&mut self, a: &Aura, n: i32) {
        let now = self.now;
        let Some(i) = self.auras.iter().position(|x| {
            x.def.id == a.def.id && x.target == a.target && x.source == a.source && x.ends > now
        }) else {
            return;
        };
        let x = &mut self.auras[i];
        let max = x
            .def
            .charges
            .map_or(u32::MAX, |(_, m)| if m == 0 { u32::MAX } else { m });
        let before = x.charges;
        x.charges = (i64::from(x.charges) + i64::from(n)).clamp(0, i64::from(max)) as u32;
        let after = x.charges;
        let gone = after == 0 && !x.def.persist_at_zero && before > 0;
        if gone {
            x.ends = now;
            x.cut = true;
        }
        let copy = x.clone();
        if after != before {
            self.events.push(Event::AuraApplied {
                who: copy.target,
                by: copy.source,
                aura: copy.def.id,
                stacks: copy.stacks,
                until: copy.ends,
            });
            let on = if after > before {
                On::ChargesUp
            } else {
                On::ChargesDown
            };
            self.react_aura(&copy, on, Ctx::default());
        }
        if gone {
            self.expire_now();
        }
    }

    /// Moves `who`'s cooldown on `ability` on by `by` ms (negative brings it
    /// nearer), or finishes it (`None`).
    pub fn move_cooldown(&mut self, who: EntityId, ability: AbilityId, by: Option<i64>) {
        let Some(idx) = self.abilities.iter().position(|d| d.id == ability) else {
            return;
        };
        let now = self.now;
        let Some(u) = self.unit_mut(who) else { return };
        for (a, ready) in &mut u.caster.cooldowns {
            if *a as usize == idx && *ready > now {
                *ready = match by {
                    None => now,
                    Some(ms) => (*ready as i64 + ms).max(now as i64) as u64,
                };
            }
        }
    }

    /// A hit `by` landed on `on`: their auras' reactions to it.
    pub(crate) fn after_hit(
        &mut self,
        by: EntityId,
        on: EntityId,
        ability: AbilityId,
        amount: i64,
        critical: bool,
    ) {
        if amount <= 0 || by == on {
            return;
        }
        let ctx = |other| Ctx {
            other: Some(other),
            ability: Some(ability),
            critical,
        };
        self.react(by, On::DamageDealt, ctx(on));
        self.react(on, On::DamageTaken, ctx(by));
        if !self.unit(on).is_some_and(|u| u.alive()) {
            self.react(by, On::Kill, ctx(on));
        }
    }

    /// An ability's own deeds as it lands (`AbilityDef::deeds`): `by` used
    /// it on `on`.
    pub(crate) fn run_deeds(
        &mut self,
        by: EntityId,
        on: EntityId,
        ability: AbilityId,
        deeds: &[(Whom, Deed)],
    ) {
        let now = self.now;
        let a = Aura {
            def: crate::aura::AuraDef::new(ability, 0),
            source: by,
            target: on,
            stacks: 1,
            started: now,
            ends: now,
            next_tick: now,
            absorb_left: 0,
            health_added: 0,
            charges: 0,
            cut: true,
        };
        let ctx = Ctx {
            other: Some(on),
            ability: Some(ability),
            critical: false,
        };
        for (whom, deed) in deeds {
            let r = Reaction {
                on: On::Removed,
                every: 0,
                checks: vec![],
                to: *whom,
                deeds: vec![deed.clone()],
            };
            self.perform(&a, &r, ctx);
        }
    }

    /// `on` avoided `by`'s attack: its auras' reactions to that.
    pub(crate) fn after_avoided(&mut self, by: EntityId, on: EntityId, ability: AbilityId) {
        self.react(
            on,
            On::Avoided,
            Ctx {
                other: Some(by),
                ability: Some(ability),
                critical: false,
            },
        );
    }

    /// A heal `by` gave `on`: their auras' reactions to it.
    pub(crate) fn after_heal(
        &mut self,
        by: EntityId,
        on: EntityId,
        ability: AbilityId,
        amount: i64,
        critical: bool,
    ) {
        if amount <= 0 {
            return;
        }
        let ctx = |other| Ctx {
            other: Some(other),
            ability: Some(ability),
            critical,
        };
        self.react(by, On::HealingDealt, ctx(on));
        self.react(on, On::HealingTaken, ctx(by));
    }
}
