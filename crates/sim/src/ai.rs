//! How enemies decide, each tick, deterministically: the same world gives
//! the same choices on every peer. Enemies act through the same rules as
//! players (`World::use_ability`, `World::move_by`), so a staggered enemy
//! can't act, an interrupted one is locked out, and so on.
//!
//! A brain is deliberately small: pick the nearest foe in aggro range, close
//! to striking distance, use the first ability in its list that is ready.
//! Wander too far from home and it gives up, walks back and heals.

use crate::{World, dist2, isqrt};
use play::{AbilityId, Aim, EntityId};

#[derive(Debug, Clone, PartialEq)]
pub struct Brain {
    pub home: [i32; 3],
    /// Notices foes within this many centimetres.
    pub aggro: i32,
    /// Gives up beyond this many centimetres from home.
    pub leash: i32,
    /// In priority order: the first that can be used, is.
    pub abilities: Vec<AbilityId>,
    /// Closes to within this many centimetres before attacking.
    pub reach: i32,
}

impl Brain {
    pub fn new(home: [i32; 3], abilities: Vec<AbilityId>, reach: i32) -> Self {
        Brain {
            home,
            aggro: 1_200,
            leash: 3_000,
            abilities,
            reach,
        }
    }
}

/// Every enemy's turn, in the order the world lists them.
pub fn act(w: &mut World) {
    let ids: Vec<EntityId> = w
        .units
        .iter()
        .filter(|u| u.brain.is_some())
        .map(|u| u.id)
        .collect();
    for id in ids {
        turn(w, id);
    }
}

fn turn(w: &mut World, id: EntityId) {
    let now = w.now;
    let Some(me) = w.unit(id).cloned() else {
        return;
    };
    let brain = me.brain.clone().unwrap();
    if !me.alive() || me.staggered(now) {
        return;
    }
    let leashed = |p: [i32; 3]| dist2(p, brain.home) <= (brain.leash as i64).pow(2);
    let keep = me.target.filter(|t| {
        w.unit(*t)
            .is_some_and(|u| u.alive() && me.opposes(u) && leashed(u.position))
    });
    let target = keep.or_else(|| {
        w.units
            .iter()
            .filter(|u| u.alive() && me.opposes(u) && leashed(u.position))
            .map(|u| (dist2(u.position, me.position), u.id))
            .filter(|(d, _)| *d <= (brain.aggro as i64).pow(2))
            .min()
            .map(|(_, id)| id)
    });
    let Some(t) = target else {
        // Nothing to fight: go home, and heal on arrival.
        if let Some(u) = w.units.iter_mut().find(|u| u.id == id) {
            u.target = None;
        }
        if dist2(me.position, brain.home) > 100 * 100 {
            step_toward(w, id, me.position, brain.home, me.speed);
        } else if let Some(u) = w.units.iter_mut().find(|u| u.id == id) {
            u.hp = u.max_hp;
        }
        return;
    };
    if let Some(u) = w.units.iter_mut().find(|u| u.id == id) {
        u.target = Some(t);
    }
    if me.caster.activating.is_some() {
        return;
    }
    for a in &brain.abilities {
        if w.check(id, *a, Some(t)).is_ok() {
            let _ = w.use_ability(id, *a, Aim::Target(t));
            return;
        }
    }
    let goal = w.unit(t).unwrap().position;
    if dist2(me.position, goal) > (brain.reach as i64).pow(2) {
        step_toward(w, id, me.position, goal, me.speed);
    }
}

fn step_toward(w: &mut World, id: EntityId, from: [i32; 3], to: [i32; 3], speed: i32) {
    let (dx, dy) = ((to[0] - from[0]) as i64, (to[1] - from[1]) as i64);
    let len = isqrt(dx * dx + dy * dy);
    if len == 0 {
        return;
    }
    let step = (speed as i64).min(len);
    w.move_by(id, (dx * step / len) as i32, (dy * step / len) as i32);
}
