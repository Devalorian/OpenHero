//! A defeated player: the fight ends and SWTOR's revive window offers two
//! ways back: the nearest medical center, with health back, or reviving
//! where they fell, with part of it. The window waits for the choice, as
//! SWTOR's does: nothing takes the player back on its own.
//!
//! A unit at zero health is already dead to the world (`Unit::alive`), so it
//! can neither act nor be struck. This module holds the rest of the rule:
//! how long the way back takes, and what it restores.

use crate::World;
use play::EntityId;

/// The seconds SWTOR gives a defeated player before the way back opens.
pub const RETURN_MS: u64 = 5_000;

/// A unit's defeat: who fell, when, where the way back puts them, and how
/// long it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Defeat {
    /// The unit that fell.
    pub who: EntityId,
    /// When it fell, in sim milliseconds.
    pub at: u64,
    /// Where the way back puts it, in sim centimetres.
    pub return_to: [i32; 3],
    /// The countdown's length in milliseconds.
    pub wait: u64,
}

impl Defeat {
    /// A defeat that starts at `at`, with its way back at `return_to`.
    pub fn start(who: EntityId, at: u64, return_to: [i32; 3]) -> Self {
        Defeat {
            who,
            at,
            return_to,
            wait: RETURN_MS,
        }
    }

    /// How long until the way back opens, in milliseconds.
    pub fn remaining(&self, now: u64) -> u64 {
        (self.at + self.wait).saturating_sub(now)
    }

    /// Whether the countdown has run out.
    pub fn ready(&self, now: u64) -> bool {
        self.remaining(now) == 0
    }
}

/// The revive window's two choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// "Return to Medical Center": the way back, with full health.
    MedicalCenter,
    /// "Revive": where the unit fell, with
    /// `tuning::REVIVE_HERE_HEALTH_PER_MILLE` of its health.
    Here,
}

/// One tick of a defeat: takes the player's choice, and waits while there
/// is none. Clears `defeat` when it does, and answers
/// whether the unit came back.
pub fn tick(world: &mut World, defeat: &mut Option<Defeat>, key: bool) -> bool {
    tick_choice(world, defeat, key.then_some(Choice::MedicalCenter))
}

/// As [`tick`], with either choice.
pub fn tick_choice(world: &mut World, defeat: &mut Option<Defeat>, choice: Option<Choice>) -> bool {
    let Some(d) = *defeat else {
        return false;
    };
    let choice = match choice {
        Some(choice) => choice,
        None => return false,
    };
    *defeat = None;
    match choice {
        Choice::MedicalCenter => revive(world, d.who, d.return_to),
        Choice::Here => {
            let Some(at) = world.unit(d.who).map(|u| u.position) else {
                return false;
            };
            if !revive(world, d.who, at) {
                return false;
            }
            if let Some(me) = world.units.iter_mut().find(|u| u.id == d.who) {
                me.hp = (me.max_hp * crate::tuning::REVIVE_HERE_HEALTH_PER_MILLE / 1000).max(1);
            }
            true
        }
    }
}

/// The medical center nearest to `at`, of those the area places; `None`
/// when it places none.
pub fn nearest_medical_center(centers: &[[i32; 3]], at: [i32; 3]) -> Option<[i32; 3]> {
    centers
        .iter()
        .min_by_key(|c| crate::dist2(**c, at))
        .copied()
}

/// Brings `who` back at `at` with full health, and clears what the fight
/// left on them: a stun, a slow, a block, a guard, a leap, a target.
///
/// Every enemy that had them targeted lets go, so the way back is not a
/// second ambush. Answers whether there was a dead unit to bring back.
pub fn revive(world: &mut World, who: EntityId, at: [i32; 3]) -> bool {
    let now = world.now;
    let Some(me) = world.units.iter_mut().find(|u| u.id == who) else {
        return false;
    };
    if me.alive() {
        return false;
    }
    me.hp = me.max_hp;
    me.position = at;
    me.target = None;
    me.blocking = false;
    me.staggered_until = 0;
    me.stagger_immune_until = 0;
    me.stunned_until = 0;
    me.slowed = (100, 0);
    me.guarded = None;
    me.leaping = None;
    me.gcd_until = now;
    for enemy in world.units.iter_mut().filter(|u| u.hostile) {
        if enemy.target == Some(who) {
            enemy.target = None;
        }
        if let Some(brain) = &mut enemy.brain {
            brain.ready_at = 0;
        }
    }
    true
}

#[cfg(test)]
mod choice_tests {
    use super::*;
    use crate::{Unit, World};

    const ME: EntityId = EntityId(1);

    fn fallen() -> (World, Option<Defeat>) {
        let mut w = World::default();
        let mut me = Unit::new(ME, 30_000, [700, 0, 0], false);
        me.hp = 0;
        w.units.push(me);
        let d = Defeat::start(ME, 0, [5, 5, 5]);
        (w, Some(d))
    }

    #[test]
    fn reviving_here_keeps_the_place_and_part_of_the_health() {
        let (mut w, mut d) = fallen();
        assert!(tick_choice(&mut w, &mut d, Some(Choice::Here)));
        let me = w.unit(ME).unwrap();
        assert_eq!(me.position, [700, 0, 0]);
        assert_eq!(
            me.hp,
            30_000 * crate::tuning::REVIVE_HERE_HEALTH_PER_MILLE / 1000
        );
        assert!(d.is_none());
    }

    #[test]
    fn the_window_waits_for_the_players_choice() {
        let (mut w, mut d) = fallen();
        w.now = RETURN_MS * 100;
        assert!(!tick_choice(&mut w, &mut d, None), "no way back on its own");
        assert!(d.is_some());
        assert!(tick_choice(&mut w, &mut d, Some(Choice::MedicalCenter)));
        let me = w.unit(ME).unwrap();
        assert_eq!((me.position, me.hp), ([5, 5, 5], 30_000));
    }

    #[test]
    fn the_nearest_medical_center_wins() {
        let centers = [[0, 0, 0], [1_000, 0, 0], [-5_000, 0, 0]];
        assert_eq!(
            nearest_medical_center(&centers, [800, 0, 0]),
            Some([1_000, 0, 0])
        );
        assert_eq!(nearest_medical_center(&[], [0, 0, 0]), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Unit, World};

    const ME: EntityId = EntityId(1);
    const FOE: EntityId = EntityId(2);

    fn arena() -> World {
        let mut w = World::default();
        w.units.push(Unit::new(ME, 30_000, [0, 550, 0], false));
        w.units.push(Unit::new(FOE, 60_000, [500, 0, 0], true));
        w
    }

    #[test]
    fn a_defeat_counts_down_to_the_way_back() {
        let d = Defeat::start(ME, 1_000, [40, 0, 0]);
        assert_eq!(d.remaining(1_000), RETURN_MS);
        assert_eq!(d.remaining(4_000), 2_000);
        assert!(!d.ready(4_999));
        assert!(d.ready(6_000), "the way back opens when the countdown ends");
    }

    #[test]
    fn nothing_happens_without_a_choice() {
        let mut w = arena();
        w.units.iter_mut().find(|u| u.id == ME).unwrap().hp = 0;
        w.now = 1_000;
        let mut d = Some(Defeat::start(ME, 1_000, [9, 9, 9]));
        w.now = 4_000;
        assert!(!tick(&mut w, &mut d, false));
        assert!(d.is_some(), "the way back is still closed");
        assert_eq!(w.unit(ME).unwrap().hp, 0);
        w.now = 600_000;
        assert!(!tick(&mut w, &mut d, false), "still waiting");
        assert!(tick(&mut w, &mut d, true));
        assert!(d.is_none());
        assert_eq!(w.unit(ME).unwrap().position, [9, 9, 9]);
    }

    #[test]
    fn a_key_takes_the_way_back_at_once() {
        let mut w = arena();
        w.units.iter_mut().find(|u| u.id == ME).unwrap().hp = 0;
        w.now = 1_000;
        let mut d = Some(Defeat::start(ME, 1_000, [7, 7, 7]));
        assert!(tick(&mut w, &mut d, true));
        assert!(d.is_none());
        let me = w.unit(ME).unwrap();
        assert!(me.alive());
        assert_eq!(me.position, [7, 7, 7]);
    }

    #[test]
    fn the_way_back_restores_the_player_and_puts_them_at_the_entrance() {
        let mut w = arena();
        let me = w.units.iter_mut().find(|u| u.id == ME).unwrap();
        me.hp = 0;
        me.stunned_until = 3_000;
        me.slowed = (50, 3_000);
        me.blocking = true;
        assert!(!me.alive());
        assert!(revive(&mut w, ME, [12, 34, 56]));
        let me = w.unit(ME).unwrap();
        assert_eq!(me.hp, me.max_hp, "the player comes back at full health");
        assert_eq!(me.position, [12, 34, 56], "at the way in");
        assert!(me.alive());
        assert!(!me.blocking);
        assert_eq!(me.stunned_until, 0);
        assert_eq!(me.slowed, (100, 0));
    }

    #[test]
    fn the_way_back_lets_the_enemies_go() {
        let mut w = arena();
        w.units.iter_mut().find(|u| u.id == ME).unwrap().hp = 0;
        w.units.iter_mut().find(|u| u.id == FOE).unwrap().target = Some(ME);
        assert!(revive(&mut w, ME, [0, 0, 0]));
        assert_eq!(w.unit(FOE).unwrap().target, None, "the foe lets go");
    }

    #[test]
    fn a_living_player_has_nothing_to_bring_back() {
        let mut w = arena();
        assert!(!revive(&mut w, ME, [1, 2, 3]));
        assert_eq!(w.unit(ME).unwrap().position, [0, 550, 0]);
    }
}
