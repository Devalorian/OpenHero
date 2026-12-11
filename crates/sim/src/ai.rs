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
use swtor_prep::combat::Ms;

/// SWTOR leash distance from spawn in centimetres (4.0 world units = 40 m).
pub const SWTOR_LEASH_CM: i32 = 4_000;
/// First-response delay on a fresh pull so the NPC turns and draws before casting.
pub const SWTOR_PULL_DELAY_MS: Ms = 750;

#[derive(Debug, Clone, PartialEq)]
pub struct Brain {
    pub home: [i32; 3],
    /// Notices foes within this many centimetres.
    pub aggro: i32,
    /// Gives up beyond this many centimetres from home.
    pub leash: i32,
    /// In priority order: the first that can be used, is.
    pub abilities: Vec<AbilityId>,
    /// Each ability's chance to be used when it is ready, in percent, in the
    /// same order (the package's `ablAbilityDataAIChanceToUse`). An ability
    /// past the end of this list, or at 100 or more, is always used.
    pub chances: Vec<u32>,
    /// Each ability's health threshold, in the same order (the package's
    /// `ablAbilityDataAIHealthThreshold`). 0, or past the end of this list,
    /// means the ability has none. Otherwise the ability waits until the
    /// unit's health is at or below this percentage.
    pub thresholds: Vec<u32>,
    /// Closes to within this many centimetres before attacking.
    pub reach: i32,
    /// Delay in milliseconds after acquiring a fresh target before casting.
    pub pull_delay_ms: Ms,
    /// Encounter group id: pulling one member engages every living member with the same id.
    pub aggro_group: Option<u32>,
    /// Timestamp when this NPC may first act after a fresh pull.
    pub ready_at: Ms,
    /// Deterministic threat table: `(entity, threat_points)`.
    pub threat: Vec<(EntityId, i64)>,
    /// A taunt's hold: this unit attacks `.0` until `.1`, whatever the
    /// threat table says (SWTOR's taunts force their target for their
    /// effect's duration, 6 s).
    pub forced: Option<(EntityId, Ms)>,
}

impl Brain {
    pub fn new(home: [i32; 3], abilities: Vec<AbilityId>, reach: i32) -> Self {
        Brain {
            home,
            aggro: 1_200,
            leash: 3_000,
            abilities,
            chances: vec![],
            thresholds: vec![],
            reach,
            pull_delay_ms: 0,
            aggro_group: None,
            ready_at: 0,
            threat: vec![],
            forced: None,
        }
    }

    /// A brain configured with SWTOR's leash distance (40 m), pull response
    /// delay (750 ms), and optional encounter aggro group.
    pub fn swtor(
        home: [i32; 3],
        abilities: Vec<AbilityId>,
        reach: i32,
        aggro: i32,
        aggro_group: Option<u32>,
    ) -> Self {
        Brain {
            home,
            aggro,
            leash: SWTOR_LEASH_CM,
            abilities,
            chances: vec![],
            thresholds: vec![],
            reach,
            pull_delay_ms: SWTOR_PULL_DELAY_MS,
            aggro_group,
            ready_at: 0,
            threat: vec![],
            forced: None,
        }
    }

    /// Adds threat for `source` (deterministic linear scan, no HashMap).
    pub fn add_threat(&mut self, source: EntityId, amount: i64) {
        if amount <= 0 {
            return;
        }
        if let Some(entry) = self.threat.iter_mut().find(|(id, _)| *id == source) {
            entry.1 = entry.1.saturating_add(amount);
        } else {
            self.threat.push((source, amount));
        }
    }

    /// Raises `source` to 110% of the highest threat on the table (minimum
    /// 100) and makes this unit attack it until `until`.
    pub fn taunt(&mut self, source: EntityId, until: Ms) {
        self.forced = Some((source, until));
        let top = self.threat.iter().map(|(_, t)| *t).max().unwrap_or(0);
        let target_threat = (top * 110 / 100).max(100);
        if let Some(entry) = self.threat.iter_mut().find(|(id, _)| *id == source) {
            entry.1 = entry.1.max(target_threat);
        } else {
            self.threat.push((source, target_threat));
        }
    }

    /// Returns the highest-threat living, leashed target if it beats `current`
    /// by SWTOR's `110%` aggro switch threshold.
    pub fn highest_threat_target(
        &self,
        current: Option<EntityId>,
        valid: impl Fn(EntityId) -> bool,
    ) -> Option<EntityId> {
        let cur_threat = current
            .and_then(|c| self.threat.iter().find(|(id, _)| *id == c).map(|(_, t)| *t))
            .unwrap_or(0);
        let mut best: Option<(i64, EntityId)> = None;
        for &(id, t) in &self.threat {
            if !valid(id) {
                continue;
            }
            if best.is_none_or(|(bt, bid)| t > bt || (t == bt && id < bid)) {
                best = Some((t, id));
            }
        }
        let (top_t, top_id) = best?;
        if let Some(cur) = current
            && valid(cur)
            && top_id != cur
            && top_t * 100 < cur_threat * 110
        {
            return Some(cur);
        }
        Some(top_id)
    }
}

/// Every enemy's turn, in the order the world lists them.
pub fn act(w: &mut World) {
    let count = w.units.len();
    for idx in 0..count {
        if w.units[idx].brain.is_some() {
            turn(w, idx);
        }
    }
}

fn turn(w: &mut World, idx: usize) {
    let now = w.now;
    let (
        id,
        position,
        hp,
        max_hp,
        current_target,
        hostile,
        speed,
        activating,
        home,
        leash,
        aggro,
        pull_delay_ms,
        aggro_group,
        mut ready_at,
        reach,
        ability_count,
    ) = {
        let me = &w.units[idx];
        if !me.alive() || me.staggered(now) {
            return;
        }
        let Some(b) = me.brain.as_ref() else {
            return;
        };
        (
            me.id,
            me.position,
            me.hp,
            me.max_hp,
            me.target,
            me.hostile,
            w.speed_of(me.id),
            me.caster.activating.is_some(),
            b.home,
            b.leash,
            b.aggro,
            b.pull_delay_ms,
            b.aggro_group,
            b.ready_at,
            b.reach,
            b.abilities.len(),
        )
    };
    let leash_sq = (leash as i64).pow(2);
    let aggro_sq = (aggro as i64).pow(2);
    let stealth_aggro_sq = ((aggro / 2) as i64).pow(2);
    let leashed = |p: [i32; 3]| dist2(p, home) <= leash_sq;
    let is_valid_foe = |tid: EntityId| {
        w.unit(tid)
            .is_some_and(|u| u.alive() && u.hostile != hostile && leashed(u.position))
    };
    // A taunt holds the unit on its taunter while it lasts.
    let forced = w.units[idx]
        .brain
        .as_ref()
        .and_then(|b| b.forced)
        .filter(|&(by, until)| now < until && is_valid_foe(by))
        .map(|(by, _)| by);
    let keep = forced.or_else(|| {
        w.units[idx]
            .brain
            .as_ref()
            .and_then(|b| b.highest_threat_target(current_target, is_valid_foe))
            .or_else(|| current_target.filter(|t| is_valid_foe(*t)))
    });
    // A switch from one living foe to another is the threat table's (or a
    // taunt's) doing: it is reported with both foes' threat.
    if let (Some(from), Some(to)) = (current_target, keep)
        && from != to
        && is_valid_foe(from)
        && let Some(b) = w.units[idx].brain.as_ref()
    {
        let of = |who: EntityId| {
            b.threat
                .iter()
                .find(|(id, _)| *id == who)
                .map_or(0, |(_, t)| *t)
        };
        let event = crate::Event::ThreatSwitch {
            who: id,
            from,
            to,
            from_threat: of(from),
            to_threat: of(to),
            taunted: forced == Some(to),
        };
        w.events.push(event);
    }
    let target = keep.or_else(|| {
        if aggro <= 0 {
            return None;
        }
        w.units
            .iter()
            .filter(|u| u.alive() && u.hostile != hostile && leashed(u.position))
            .map(|u| (dist2(u.position, position), u.stealthed, u.id))
            .filter(|&(d, stealthed, _)| {
                let lim = if stealthed {
                    stealth_aggro_sq
                } else {
                    aggro_sq
                };
                d <= lim
            })
            .min_by_key(|&(d, _, id)| (d, id))
            .map(|(_, _, id)| id)
    });
    let Some(t) = target else {
        // Nothing to fight: clear threat, go home, and heal on disengage/arrival.
        // A target still alive that it lets go of is past its leash.
        let gave_up = current_target.is_some_and(|t| w.unit(t).is_some_and(|u| u.alive()));
        let u = &mut w.units[idx];
        u.target = None;
        let hp = u.hp;
        if let Some(b) = &mut u.brain {
            b.ready_at = 0;
            b.threat.clear();
        }
        if gave_up {
            w.events.push(crate::Event::Leashed {
                who: id,
                hp,
                max_hp,
            });
        }
        if dist2(position, home) > 100 * 100 {
            step_toward(w, id, position, home, speed);
        } else {
            if hp < max_hp {
                w.events.push(crate::Event::ReturnedHome {
                    who: id,
                    hp,
                    max_hp,
                });
            }
            w.units[idx].hp = max_hp;
        }
        return;
    };
    let fresh_pull = current_target != Some(t);
    if fresh_pull {
        ready_at = now + pull_delay_ms;
        {
            let u = &mut w.units[idx];
            u.target = Some(t);
            if let Some(b) = &mut u.brain {
                b.ready_at = ready_at;
            }
        }
        if let Some(group) = aggro_group {
            for peer in &mut w.units {
                if peer.id == id || !peer.alive() || peer.target.is_some() {
                    continue;
                }
                if let Some(pb) = &mut peer.brain
                    && pb.aggro_group == Some(group)
                {
                    peer.target = Some(t);
                    pb.ready_at = now + pb.pull_delay_ms;
                }
            }
        }
    }
    if now < ready_at || activating {
        return;
    }
    for i in 0..ability_count {
        let (a, threshold, chance) = {
            let b = w.units[idx].brain.as_ref().unwrap();
            (
                b.abilities[i],
                b.thresholds.get(i).copied().unwrap_or(0),
                b.chances.get(i).copied().unwrap_or(100),
            )
        };
        if !threshold_allows(threshold, hp, max_hp) {
            continue;
        }
        if w.check(id, a, Some(t)).is_ok() {
            // A chance-gated special is rolled each time it could be used;
            // when the roll fails, the next ability in line gets its turn.
            if chance < 100 && !w.rng.chance(chance as i32 * 10) {
                continue;
            }
            let _ = w.use_ability(id, a, Aim::Target(t));
            return;
        }
    }
    let goal = w.unit(t).unwrap().position;
    let approach = (reach * 85 / 100).max(50);
    if dist2(position, goal) > (approach as i64).pow(2) {
        step_toward(w, id, position, goal, speed);
    }
}

/// Whether an ability's health threshold lets an enemy use it now: a
/// threshold of 0 means no limit, and otherwise the health must be at or
/// below the percentage. The direction is an inference from the abilities
/// that carry a threshold, not an observed rule.
pub fn threshold_allows(threshold: u32, hp: i64, max_hp: i64) -> bool {
    threshold == 0 || max_hp <= 0 || hp * 100 <= max_hp * i64::from(threshold)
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

#[cfg(test)]
mod tests {
    use super::threshold_allows;

    #[test]
    fn a_health_threshold_waits_until_the_health_is_low_enough() {
        assert!(threshold_allows(0, 100, 100));
        assert!(threshold_allows(50, 50, 100));
        assert!(threshold_allows(50, 49, 100));
        assert!(!threshold_allows(50, 51, 100));
    }

    #[test]
    fn a_new_top_threat_takes_over_only_past_110_percent() {
        use super::Brain;
        use play::EntityId;
        let (tank, dps) = (EntityId(1), EntityId(2));
        let mut b = Brain::new([0, 0, 0], vec![], 200);
        b.add_threat(tank, 1_000);
        b.add_threat(dps, 1_090);
        assert_eq!(
            b.highest_threat_target(Some(tank), |_| true),
            Some(tank),
            "109%: the current target keeps it"
        );
        b.add_threat(dps, 10);
        assert_eq!(
            b.highest_threat_target(Some(tank), |_| true),
            Some(dps),
            "110%: the switch"
        );
        assert_eq!(
            b.highest_threat_target(Some(tank), |id| id != dps),
            Some(tank),
            "a top that cannot be chased (dead or past the leash) is passed over"
        );
        b.taunt(tank, 6_000);
        assert_eq!(b.highest_threat_target(Some(dps), |_| true), Some(tank));
        assert_eq!(b.forced, Some((tank, 6_000)), "the taunt holds for its 6 s");
    }
}
