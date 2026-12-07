//! Paired lightsaber lock choreography state.
//!
//! Coordinates two lightsaber-wielding fighters entering, holding, and exiting
//! SWTOR's paired `cb_saber_lock_{start,loop,end}_{a,b}_right_{1,2}` clips.

use std::collections::HashMap;

use bevy::prelude::*;
use play::EntityId;

/// One active paired lightsaber lock between two fighters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveLock {
    pub a: EntityId,
    pub b: EntityId,
    pub remaining: f32,
    pub variant: u8,
}

/// Resource tracking active paired saberlocks and per-fighter cooldowns.
#[derive(Resource, Debug, Clone)]
pub struct SaberLocks {
    pub active: Vec<ActiveLock>,
    cooldowns: HashMap<EntityId, f32>,
    rng: u32,
}

impl Default for SaberLocks {
    fn default() -> Self {
        Self {
            active: Vec::new(),
            cooldowns: HashMap::new(),
            rng: 0x51a7_c0de,
        }
    }
}

impl SaberLocks {
    /// Returns true while `id` is currently locked in a paired saberlock.
    pub fn is_locked(&self, id: EntityId) -> bool {
        self.active.iter().any(|l| l.a == id || l.b == id)
    }

    /// Returns the partner of `id` if `id` is currently in a saberlock.
    pub fn partner(&self, id: EntityId) -> Option<EntityId> {
        self.active.iter().find_map(|l| {
            if l.a == id {
                Some(l.b)
            } else if l.b == id {
                Some(l.a)
            } else {
                None
            }
        })
    }

    /// Attempts to start a paired saberlock between `a` and `b`. Returns the
    /// chosen variant (`0` or `1`) when accepted.
    pub fn try_start(
        &mut self,
        a: EntityId,
        b: EntityId,
        chance: f32,
        cooldown: f32,
        duration: f32,
    ) -> Option<u8> {
        if a == b || chance <= 0.0 {
            return None;
        }
        if self.is_locked(a) || self.is_locked(b) {
            return None;
        }
        if self.cooldowns.get(&a).copied().unwrap_or(0.0) > 0.0
            || self.cooldowns.get(&b).copied().unwrap_or(0.0) > 0.0
        {
            return None;
        }
        self.rng = self.rng.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let roll = ((self.rng >> 16) & 0x7fff) as f32 / 32768.0;
        if roll >= chance.clamp(0.0, 1.0) {
            return None;
        }
        let variant = ((self.rng >> 8) & 1) as u8;
        let hold = duration.max(0.4);
        self.active.push(ActiveLock {
            a,
            b,
            remaining: hold,
            variant,
        });
        let cd = cooldown.max(0.0) + hold;
        self.cooldowns.insert(a, cd);
        self.cooldowns.insert(b, cd);
        Some(variant)
    }

    /// Advances active saberlocks and per-fighter cooldowns by `dt` seconds.
    /// Returns every `(a, b)` pair whose lock expired this frame.
    pub fn tick(&mut self, dt: f32) -> Vec<(EntityId, EntityId)> {
        self.cooldowns.retain(|_, t| {
            *t -= dt;
            *t > 0.0
        });
        let mut ended = Vec::new();
        self.active.retain_mut(|l| {
            l.remaining -= dt;
            if l.remaining <= 0.0 {
                ended.push((l.a, l.b));
                false
            } else {
                true
            }
        });
        ended
    }

    /// Breaks any active saberlock involving `id`, returning the pair if one
    /// was broken.
    pub fn break_for(&mut self, id: EntityId) -> Option<(EntityId, EntityId)> {
        let pos = self.active.iter().position(|l| l.a == id || l.b == id)?;
        let lock = self.active.swap_remove(pos);
        Some((lock.a, lock.b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saberlock_respects_cooldown_and_breaks_cleanly() {
        let mut locks = SaberLocks::default();
        let a = EntityId(1);
        let b = EntityId(2);
        let v = locks.try_start(a, b, 1.0, 10.0, 1.2);
        assert!(v.is_some());
        assert!(locks.is_locked(a));
        assert_eq!(locks.partner(a), Some(b));
        assert!(locks.try_start(a, b, 1.0, 10.0, 1.2).is_none());
        let broken = locks.break_for(b);
        assert_eq!(broken, Some((a, b)));
        assert!(!locks.is_locked(a));
        // Cooldown prevents immediate re-trigger.
        assert!(locks.try_start(a, b, 1.0, 10.0, 1.2).is_none());
        locks.tick(12.0);
        assert!(locks.try_start(a, b, 1.0, 10.0, 1.2).is_some());
    }
}
