//! The world, one fixed tick at a time.
//!
//! - **Deterministic.** Times in milliseconds, hit points and resources in
//!   hundredths, positions in centimetres: integers only. Peers that apply
//!   the same intents in the same order hold the same world, which
//!   `World::hash` checks (co-op, replays, tests).
//! - **Intents only.** A key press, a gamepad chord, hold-to-attack and the
//!   one-button rotation all arrive as `play::Intent`s; the sim can't tell
//!   them apart and checks them all the same way (`World::use_ability`).
//! - **Mechanics from `swtor_prep::combat`:** casts, channels, cooldowns
//!   with alacrity, resource pools, timed buffs and debuffs.
//! - **Abilities are data** (`AbilityDef`), to be filled from the GOM's
//!   `abl.*` nodes rather than written in code.

use play::{AbilityId, Aim, EntityId, Intent};
use swtor_prep::combat::{self, Activation, Buffs, CastEvent, Caster, Centi, Ms, Pool};

/// Milliseconds per tick (40 a second).
pub const TICK: Ms = 25;
/// The global cooldown, before alacrity.
pub const GCD: Ms = 1500;

#[derive(Debug, Clone, PartialEq)]
pub struct AbilityDef {
    pub id: AbilityId,
    /// Hundredths of the caster's resource.
    pub cost: Centi,
    /// Resource given back when it lands (builders).
    pub builds: Centi,
    pub cooldown: Ms,
    /// Triggers the global cooldown (most abilities); off-GCD ones don't.
    pub on_gcd: bool,
    /// `None` is instant.
    pub activation: Option<Activation>,
    pub interruptible: bool,
    /// Per hit (per tick for a channel).
    pub damage: Centi,
    /// Centimetres; 0 means self only.
    pub range: i32,
    /// A debuff it leaves on the target: (id, ms).
    pub debuff: Option<(AbilityId, Ms)>,
}

impl AbilityDef {
    pub fn instant(id: AbilityId, damage: Centi, range: i32) -> Self {
        AbilityDef {
            id,
            cost: 0,
            builds: 0,
            cooldown: 0,
            on_gcd: true,
            activation: None,
            interruptible: false,
            damage,
            range,
            debuff: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub id: EntityId,
    pub hp: Centi,
    pub max_hp: Centi,
    pub resource: Pool,
    pub caster: Caster,
    pub position: [i32; 3],
    /// Alacrity as a pace in percent (100 = none).
    pub pace: u32,
    pub gcd_until: Ms,
    pub hostile: bool,
    pub target: Option<EntityId>,
}

impl Unit {
    pub fn new(id: EntityId, max_hp: Centi, position: [i32; 3], hostile: bool) -> Self {
        Unit {
            id,
            hp: max_hp,
            max_hp,
            position,
            hostile,
            target: None,
            pace: 100,
            gcd_until: 0,
            resource: Pool::new(0, 10_000, 0, 0),
            caster: Caster::new(id.0),
        }
    }
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
}

/// Why a use was refused: the HUD shows it, the rotation avoids it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Dead,
    UnknownAbility,
    Gcd,
    Busy,
    Cooling,
    Locked,
    NoTarget,
    OutOfRange,
    Cost,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Used {
        by: EntityId,
        ability: AbilityId,
        at: Ms,
    },
    Refused {
        by: EntityId,
        ability: AbilityId,
        why: Refusal,
    },
    Hit {
        by: EntityId,
        on: EntityId,
        ability: AbilityId,
        amount: Centi,
    },
    CastBroken {
        by: EntityId,
        ability: AbilityId,
    },
    Died {
        who: EntityId,
    },
}

#[derive(Debug, Clone, Default)]
pub struct World {
    pub now: Ms,
    pub units: Vec<Unit>,
    pub abilities: Vec<AbilityDef>,
    pub buffs: Buffs,
    /// What happened in the last `step`.
    pub events: Vec<Event>,
    /// Buffs and debuffs that are no ability of their own (a DoT's effect),
    /// numbered after the abilities for `swtor_prep::combat::Buffs`.
    effects: Vec<AbilityId>,
}

/// `Buffs` numbers effects as u32: abilities by index, other effects from here.
const EFFECT_BASE: u32 = 1 << 31;

fn dist2(a: [i32; 3], b: [i32; 3]) -> i64 {
    (0..3)
        .map(|i| {
            let d = (a[i] - b[i]) as i64;
            d * d
        })
        .sum()
}

/// `swtor_prep::combat` numbers abilities as u32; ours are hashes. The
/// index into `World::abilities` is the bridge.
fn slot(w: &World, id: AbilityId) -> Option<u32> {
    w.abilities
        .iter()
        .position(|a| a.id == id)
        .map(|i| i as u32)
}

impl World {
    pub fn unit(&self, id: EntityId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }
    fn unit_mut(&mut self, id: EntityId) -> Option<&mut Unit> {
        self.units.iter_mut().find(|u| u.id == id)
    }
    pub fn ability(&self, id: AbilityId) -> Option<&AbilityDef> {
        self.abilities.iter().find(|a| a.id == id)
    }

    /// One tick: intents in the order given (the host's order in co-op),
    /// then casts, buffs and resources move on.
    pub fn step(&mut self, intents: &[(EntityId, Intent)]) {
        self.events.clear();
        self.now += TICK;
        for (who, intent) in intents {
            self.apply(*who, intent);
        }
        let now = self.now;
        let mut fired = vec![];
        for u in &mut self.units {
            u.resource.advance(now);
            fired.extend(u.caster.advance(now));
        }
        for e in fired {
            match e {
                CastEvent::Fired {
                    ability,
                    caster,
                    target,
                    ..
                }
                | CastEvent::Ticked {
                    ability,
                    caster,
                    target,
                    ..
                } => {
                    let def = self.abilities[ability as usize].clone();
                    self.land(EntityId(caster), &def, target.map(EntityId));
                }
                CastEvent::Broken {
                    ability, caster, ..
                } => {
                    let id = self.abilities[ability as usize].id;
                    self.events.push(Event::CastBroken {
                        by: EntityId(caster),
                        ability: id,
                    });
                }
            }
        }
        self.buffs.advance(now);
    }

    fn apply(&mut self, who: EntityId, intent: &Intent) {
        match intent {
            Intent::Use { ability, aim } => {
                if let Err(why) = self.use_ability(who, *ability, *aim) {
                    self.events.push(Event::Refused {
                        by: who,
                        ability: *ability,
                        why,
                    });
                }
            }
            Intent::SetTarget(t) => {
                if let Some(u) = self.unit_mut(who) {
                    u.target = *t
                }
            }
            Intent::Move { x, y } | Intent::Dodge { x, y } => {
                // Quantized at the boundary: floats never enter the world.
                let step = if matches!(intent, Intent::Dodge { .. }) {
                    400
                } else {
                    18
                };
                let (dx, dy) = (
                    (x * step as f32).round() as i32,
                    (y * step as f32).round() as i32,
                );
                let now = self.now;
                if let Some(u) = self.unit_mut(who)
                    && (dx, dy) != (0, 0)
                    && u.alive()
                {
                    u.position[0] += dx;
                    u.position[1] += dy;
                    if let Some(CastEvent::Broken { ability, .. }) =
                        u.caster.break_off(now, combat::Break::Moved)
                    {
                        let id = self.abilities[ability as usize].id;
                        self.events.push(Event::CastBroken {
                            by: who,
                            ability: id,
                        });
                    }
                }
            }
            Intent::Jump | Intent::Interact(_) => {}
        }
    }

    /// Why `who` couldn't use `ability` on `target` now, if it couldn't.
    /// The rotation's view and the HUD ask this too, so all three agree.
    pub fn check(
        &self,
        who: EntityId,
        ability: AbilityId,
        target: Option<EntityId>,
    ) -> Result<(), Refusal> {
        let u = self.unit(who).ok_or(Refusal::Dead)?;
        if !u.alive() {
            return Err(Refusal::Dead);
        }
        let def = self.ability(ability).ok_or(Refusal::UnknownAbility)?;
        let idx = slot(self, ability).unwrap();
        if def.on_gcd && self.now < u.gcd_until {
            return Err(Refusal::Gcd);
        }
        if u.caster.activating.is_some() {
            return Err(Refusal::Busy);
        }
        match u.caster.ready_at(idx, self.now) {
            Some(combat::Refused::Cooling { .. }) => return Err(Refusal::Cooling),
            Some(combat::Refused::Locked { .. }) => return Err(Refusal::Locked),
            _ => {}
        }
        if def.range > 0 {
            let t = target
                .and_then(|t| self.unit(t))
                .filter(|t| t.alive())
                .ok_or(Refusal::NoTarget)?;
            if dist2(u.position, t.position) > (def.range as i64).pow(2) {
                return Err(Refusal::OutOfRange);
            }
        }
        if u.resource.current < def.cost {
            return Err(Refusal::Cost);
        }
        Ok(())
    }

    pub fn use_ability(
        &mut self,
        who: EntityId,
        ability: AbilityId,
        aim: Aim,
    ) -> Result<(), Refusal> {
        let target = match aim {
            Aim::Target(t) => Some(t),
            _ => self.unit(who).and_then(|u| u.target),
        };
        self.check(who, ability, target)?;
        let def = self.ability(ability).unwrap().clone();
        let idx = slot(self, ability).unwrap();
        let now = self.now;
        let u = self.unit_mut(who).unwrap();
        u.resource.spend(def.cost);
        if def.on_gcd {
            u.gcd_until = now + combat::paced(GCD, u.pace);
        }
        if def.cooldown > 0 {
            let pace = u.pace;
            u.caster.start_cooldown(idx, now, def.cooldown, pace);
        }
        self.events.push(Event::Used {
            by: who,
            ability,
            at: now,
        });
        match def.activation {
            None => self.land(who, &def, target),
            Some(act) => {
                let u = self.unit_mut(who).unwrap();
                let pace = u.pace;
                u.caster
                    .start(now, idx, target.map(|t| t.0), act, def.interruptible, pace)
                    .map_err(|_| Refusal::Busy)?;
            }
        }
        Ok(())
    }

    fn land(&mut self, by: EntityId, def: &AbilityDef, target: Option<EntityId>) {
        let now = self.now;
        if def.builds > 0
            && let Some(u) = self.unit_mut(by)
        {
            u.resource.gain(def.builds)
        }
        let Some(t) = target else { return };
        let Some(tu) = self.unit_mut(t).filter(|u| u.alive()) else {
            return;
        };
        tu.hp = (tu.hp - def.damage).max(0);
        let died = !tu.alive();
        self.events.push(Event::Hit {
            by,
            on: t,
            ability: def.id,
            amount: def.damage,
        });
        if let Some((d, ms)) = def.debuff {
            let idx = self.effect_slot(d).unwrap_or_else(|| {
                self.effects.push(d);
                EFFECT_BASE + self.effects.len() as u32 - 1
            });
            self.buffs.apply(now, idx, by.0, &[t.0], ms, 1);
        }
        if died {
            self.events.push(Event::Died { who: t });
        }
    }

    /// Whether `who` carries debuff `d` (from `AbilityDef::debuff`).
    pub fn has_debuff(&self, who: EntityId, d: AbilityId) -> bool {
        self.effect_slot(d)
            .is_some_and(|i| self.buffs.on(who.0, i).is_some())
    }

    fn effect_slot(&self, d: AbilityId) -> Option<u32> {
        slot(self, d).or_else(|| {
            self.effects
                .iter()
                .position(|e| *e == d)
                .map(|i| EFFECT_BASE + i as u32)
        })
    }

    /// The world's state as one number. Co-op peers compare it each second;
    /// a difference means they have diverged.
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |v: i64| {
            for b in v.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100_0000_01b3);
            }
        };
        eat(self.now as i64);
        for u in &self.units {
            eat(u.id.0 as i64);
            eat(u.hp);
            eat(u.resource.current);
            eat(u.gcd_until as i64);
            for p in u.position {
                eat(p as i64);
            }
            eat(u.caster.activating.map_or(-1, |a| a.ends as i64));
        }
        for b in &self.buffs.running {
            eat(b.ability as i64);
            eat(b.target as i64);
            eat(b.ends as i64);
        }
        h
    }

    /// What `who` can see, for the one-button rotation.
    pub fn view(&self, who: EntityId) -> View<'_> {
        View { world: self, who }
    }
}

/// The rotation's window on the world: what the player's own UI shows,
/// answered by the same checks the sim makes (`World::check`).
pub struct View<'a> {
    world: &'a World,
    who: EntityId,
}

impl View<'_> {
    fn me(&self) -> Option<&Unit> {
        self.world.unit(self.who)
    }
    fn target(&self) -> Option<&Unit> {
        self.me()?
            .target
            .and_then(|t| self.world.unit(t))
            .filter(|t| t.alive())
    }
}

impl play::rotation::View for View<'_> {
    fn ready(&self, a: AbilityId) -> bool {
        // Busy and the GCD are `busy`'s business; range is `in_range`'s.
        !matches!(
            self.world
                .check(self.who, a, self.me().and_then(|m| m.target)),
            Err(Refusal::Cooling
                | Refusal::Locked
                | Refusal::Cost
                | Refusal::UnknownAbility
                | Refusal::Dead
                | Refusal::NoTarget)
        )
    }
    fn in_range(&self, a: AbilityId) -> bool {
        self.world
            .check(self.who, a, self.me().and_then(|m| m.target))
            != Err(Refusal::OutOfRange)
    }
    fn resource(&self) -> f32 {
        self.me().map_or(0.0, |u| u.resource.current as f32 / 100.0)
    }
    fn self_health(&self) -> f32 {
        self.me()
            .map_or(0.0, |u| u.hp as f32 * 100.0 / u.max_hp as f32)
    }
    fn target_health(&self) -> Option<f32> {
        self.target().map(|t| t.hp as f32 * 100.0 / t.max_hp as f32)
    }
    fn has_buff(&self, b: AbilityId) -> bool {
        self.world.has_debuff(self.who, b)
    }
    fn target_has_debuff(&self, d: AbilityId) -> bool {
        self.target()
            .is_some_and(|t| self.world.has_debuff(t.id, d))
    }
    fn enemies_near_target(&self) -> u32 {
        let Some(t) = self.target() else { return 0 };
        self.world
            .units
            .iter()
            .filter(|u| u.alive() && u.hostile && dist2(u.position, t.position) <= 500 * 500)
            .count() as u32
    }
    fn busy(&self) -> bool {
        self.me()
            .is_none_or(|u| self.world.now < u.gcd_until || u.caster.activating.is_some())
    }
}

#[cfg(test)]
mod tests;
