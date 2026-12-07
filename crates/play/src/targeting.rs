//! Choosing targets: tab order for classic play and gamepads, the reticle's
//! soft target for the action camera.

use crate::EntityId;

#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub id: EntityId,
    pub position: [f32; 3],
    pub hostile: bool,
    pub visible: bool,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// The action camera's target: the visible hostile nearest the reticle,
/// within `cone` radians of the look direction and `range` metres. Ties go
/// to the nearer body. `forward` must be a unit vector.
pub fn soft_target(
    eye: [f32; 3],
    forward: [f32; 3],
    cands: &[Candidate],
    cone: f32,
    range: f32,
) -> Option<EntityId> {
    let mut best: Option<(f32, f32, EntityId)> = None;
    for c in cands.iter().filter(|c| c.hostile && c.visible) {
        let d = sub(c.position, eye);
        let dist = len(d);
        if dist == 0.0 || dist > range {
            continue;
        }
        let angle = (dot(d, forward) / dist).clamp(-1.0, 1.0).acos();
        if angle > cone {
            continue;
        }
        let better = match best {
            None => true,
            Some((a, r, _)) => angle < a - 1e-4 || ((angle - a).abs() <= 1e-4 && dist < r),
        };
        if better {
            best = Some((angle, dist, c.id));
        }
    }
    best.map(|b| b.2)
}

/// The action camera's target over time, as Dragon Age: Inquisition and
/// ESO do it: the reticle picks, but the pick is sticky, so sweeping the
/// camera past a second enemy doesn't steal the target; a lock holds it
/// until it dies, leaves range or is unlocked.
#[derive(Debug, Clone, Copy)]
pub struct Soft {
    pub current: Option<EntityId>,
    pub locked: bool,
    /// Radians a new enemy must be closer to the reticle's centre than the
    /// current one before it takes over.
    pub switch_margin: f32,
    pub cone: f32,
    /// In the same units as the candidates' positions (the sim's are centimetres).
    pub range: f32,
}

impl Default for Soft {
    fn default() -> Self {
        Soft {
            current: None,
            locked: false,
            switch_margin: 0.12,
            cone: 0.35,
            range: 30.0,
        }
    }
}

fn angle_to(eye: [f32; 3], forward: [f32; 3], p: [f32; 3]) -> Option<(f32, f32)> {
    let d = sub(p, eye);
    let dist = len(d);
    (dist > 0.0).then(|| ((dot(d, forward) / dist).clamp(-1.0, 1.0).acos(), dist))
}

impl Soft {
    /// Call each frame. Returns the target to show and use.
    pub fn update(
        &mut self,
        eye: [f32; 3],
        forward: [f32; 3],
        cands: &[Candidate],
    ) -> Option<EntityId> {
        let cur = self
            .current
            .and_then(|id| cands.iter().find(|c| c.id == id && c.hostile && c.visible));
        let cur_angle = cur
            .and_then(|c| angle_to(eye, forward, c.position))
            .filter(|(_, d)| *d <= self.range);
        if self.locked {
            if cur_angle.is_none() {
                self.locked = false;
                self.current = None;
            }
            return self.current;
        }
        let best = soft_target(eye, forward, cands, self.cone, self.range);
        self.current = match (cur_angle, best) {
            (Some((a, _)), Some(b)) if a <= self.cone => {
                let b_angle = cands
                    .iter()
                    .find(|c| c.id == b)
                    .and_then(|c| angle_to(eye, forward, c.position))
                    .map_or(f32::MAX, |x| x.0);
                if b_angle + self.switch_margin < a {
                    Some(b)
                } else {
                    self.current
                }
            }
            // The current one left the cone: keep it a moment longer only
            // if nothing else is there (a target doesn't vanish mid-swing).
            (Some(_), None) => self.current,
            (_, b) => b,
        };
        self.current
    }

    /// Lock the current target, or unlock if locked.
    pub fn toggle_lock(&mut self) {
        self.locked = !self.locked && self.current.is_some();
    }
}

/// The yaw that faces `to` from `from` (Z up, yaw 0 along +Y, as the camera).
/// In the action camera, using an ability on a target turns the character
/// to it first, so abilities never miss for facing.
pub fn face_yaw(from: [f32; 3], to: [f32; 3]) -> f32 {
    (to[0] - from[0])
        .atan2(to[1] - from[1])
        .rem_euclid(std::f32::consts::TAU)
}

/// Tab targeting: visible hostiles in range, nearest first, cycling from
/// the current target. `step` is +1 (next) or -1 (previous).
pub fn cycle(
    me: [f32; 3],
    cands: &[Candidate],
    current: Option<EntityId>,
    range: f32,
    step: i32,
) -> Option<EntityId> {
    let mut list: Vec<_> = cands
        .iter()
        .filter(|c| c.hostile && c.visible)
        .map(|c| (len(sub(c.position, me)), c.id))
        .filter(|(d, _)| *d <= range)
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    if list.is_empty() {
        return None;
    }
    let n = list.len() as i32;
    let at = current.and_then(|c| list.iter().position(|(_, id)| *id == c));
    let i = match at {
        Some(i) => (i as i32 + step).rem_euclid(n),
        None => {
            if step >= 0 {
                0
            } else {
                n - 1
            }
        }
    };
    Some(list[i as usize].1)
}

/// Default forward cone half-angle for SWTOR tab-targeting (`60°` = `pi / 3`).
pub const TAB_CONE_HALF_RAD: f32 = std::f32::consts::FRAC_PI_3;

/// SWTOR cone-weighted tab targeting: prioritizes visible hostiles inside
/// `cone_rad` of `forward` (sorted by distance) before cycling remaining
/// hostiles within `range` outside the cone.
pub fn cycle_cone(
    me: [f32; 3],
    forward: [f32; 3],
    cands: &[Candidate],
    current: Option<EntityId>,
    range: f32,
    cone_rad: f32,
    step: i32,
) -> Option<EntityId> {
    let mut in_cone: Vec<(f32, EntityId)> = Vec::new();
    let mut outside: Vec<(f32, EntityId)> = Vec::new();
    for c in cands.iter().filter(|c| c.hostile && c.visible) {
        let d = sub(c.position, me);
        let dist = len(d);
        if dist > range {
            continue;
        }
        let angle = if dist > 0.0 {
            (dot(d, forward) / dist).clamp(-1.0, 1.0).acos()
        } else {
            0.0
        };
        if angle <= cone_rad {
            in_cone.push((dist, c.id));
        } else {
            outside.push((dist, c.id));
        }
    }
    in_cone.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    outside.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let list: Vec<EntityId> = in_cone
        .into_iter()
        .chain(outside)
        .map(|(_, id)| id)
        .collect();
    if list.is_empty() {
        return None;
    }
    let n = list.len() as i32;
    let at = current.and_then(|c| list.iter().position(|id| *id == c));
    let i = match at {
        Some(i) => (i as i32 + step).rem_euclid(n),
        None => {
            if step >= 0 {
                0
            } else {
                n - 1
            }
        }
    };
    Some(list[i as usize])
}

/// Auto-target closest enemy: returns the nearest visible hostile within
/// `range`, preferring targets in front of `forward`.
pub fn nearest_hostile(
    me: [f32; 3],
    forward: [f32; 3],
    cands: &[Candidate],
    range: f32,
) -> Option<EntityId> {
    cycle_cone(me, forward, cands, None, range, TAB_CONE_HALF_RAD, 1)
}

/// Cycles visible friendly units within `range`, nearest first.
pub fn cycle_friendly(
    me: [f32; 3],
    cands: &[Candidate],
    current: Option<EntityId>,
    range: f32,
    step: i32,
) -> Option<EntityId> {
    let mut list: Vec<_> = cands
        .iter()
        .filter(|c| !c.hostile && c.visible)
        .map(|c| (len(sub(c.position, me)), c.id))
        .filter(|(d, _)| *d <= range)
        .collect();
    list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    if list.is_empty() {
        return None;
    }
    let n = list.len() as i32;
    let at = current.and_then(|c| list.iter().position(|(_, id)| *id == c));
    let i = match at {
        Some(i) => (i as i32 + step).rem_euclid(n),
        None => {
            if step >= 0 {
                0
            } else {
                n - 1
            }
        }
    };
    Some(list[i as usize].1)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(id: u32, p: [f32; 3]) -> Candidate {
        Candidate {
            id: EntityId(id),
            position: p,
            hostile: true,
            visible: true,
        }
    }

    #[test]
    fn reticle_prefers_centre_then_nearness() {
        let cs = [
            c(1, [3.0, 10.0, 0.0]),
            c(2, [0.2, 20.0, 0.0]),
            c(3, [0.0, -5.0, 0.0]),
        ];
        assert_eq!(
            soft_target([0.0; 3], [0.0, 1.0, 0.0], &cs, 0.5, 30.0),
            Some(EntityId(2))
        );
        assert_eq!(
            soft_target([0.0; 3], [0.0, 1.0, 0.0], &cs, 0.5, 15.0),
            Some(EntityId(1))
        );
        assert_eq!(soft_target([0.0; 3], [1.0, 0.0, 0.0], &cs, 0.3, 30.0), None);
    }

    #[test]
    fn soft_target_is_sticky_and_locks() {
        let mut t = Soft::default();
        let fwd = [0.0, 1.0, 0.0];
        let mut cs = vec![c(1, [1.0, 10.0, 0.0]), c(2, [3.0, 10.0, 0.0])];
        assert_eq!(t.update([0.0; 3], fwd, &cs), Some(EntityId(1)));
        // Enemy 2 drifts slightly more central than 1: not enough to switch.
        cs[1].position = [0.7, 10.0, 0.0];
        assert_eq!(t.update([0.0; 3], fwd, &cs), Some(EntityId(1)));
        // Clearly more central now: it takes over.
        cs[1].position = [0.0, 10.0, 0.0];
        cs[0].position = [3.0, 10.0, 0.0];
        assert_eq!(t.update([0.0; 3], fwd, &cs), Some(EntityId(2)));
        // Locked: looking away keeps it.
        t.toggle_lock();
        assert_eq!(t.update([0.0; 3], [1.0, 0.0, 0.0], &cs), Some(EntityId(2)));
        // It dies (gone from the list): the lock ends.
        cs.remove(1);
        assert_eq!(t.update([0.0; 3], fwd, &cs), None);
        assert!(!t.locked);
    }

    #[test]
    fn facing() {
        assert!((face_yaw([0.0; 3], [1.0, 0.0, 0.0]) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(face_yaw([0.0; 3], [0.0, 5.0, 0.0]).abs() < 1e-6);
    }

    #[test]
    fn tab_cycles_nearest_first() {
        let cs = [
            c(1, [5.0, 0.0, 0.0]),
            c(2, [2.0, 0.0, 0.0]),
            c(3, [9.0, 0.0, 0.0]),
        ];
        let t = cycle([0.0; 3], &cs, None, 30.0, 1);
        assert_eq!(t, Some(EntityId(2)));
        let t = cycle([0.0; 3], &cs, t, 30.0, 1);
        assert_eq!(t, Some(EntityId(1)));
        assert_eq!(
            cycle([0.0; 3], &cs, Some(EntityId(2)), 30.0, -1),
            Some(EntityId(3))
        );
    }
}
