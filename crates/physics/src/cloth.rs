//! Particle and bone-chain cloth simulation for hair, lekku, skirts, and capes.
//!
//! Each cloth piece is a set of particles bound to parent skeleton bones, linked
//! by distance constraints and collided against body capsules. The solver runs
//! in world space so character movement and turns naturally lag through the
//! cloth.

pub use glam::Vec3;

/// A 4x4 row-vector transform matrix.
pub type Mat4 = [[f32; 4]; 4];

/// The identity matrix: a body standing at the world's origin.
pub const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Index into the skeleton's bones.
    pub parent: usize,
    /// Inverse of the parent's rest place, in metres.
    pub parent_inverse: Mat4,
    /// Where the particle sits in its parent bone's rest frame, in metres.
    pub local: [f32; 3],
    /// Where it sits on the model at rest, in metres.
    pub rest: [f32; 3],
    /// How firmly the particle is held to the place its parent bone gives it,
    /// from 0 (free) to 1 (strongest spring).
    pub hold: f32,
    /// When true, the particle is locked to its parent bone's target with
    /// zero inverse mass.
    pub pinned: bool,
    /// Where the particle's bend is measured from: the particle above it in
    /// its strand, or its parent bone's origin.
    pub anchor: Anchor,
    /// Maximum bend angle in radians from the carried rest direction around
    /// [`Anchor::Particle`]. Values >= `PI` leave the cone unconstrained.
    pub max_angle: f32,
}

/// The point a cloth joint turns about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Anchor {
    Particle(usize),
    Bone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    /// The distance the two particles keep, in metres.
    pub rest: f32,
    /// The longest the link may get, in metres.
    pub max: f32,
    /// How much of the error one pass removes, from 0 to 1.
    pub stiffness: f32,
}

/// A body part cloth cannot pass through: a capsule from one skeleton bone's
/// origin to another's.
#[derive(Debug, Clone, PartialEq)]
pub struct Capsule {
    pub a: usize,
    pub b: usize,
    pub radius: f32,
    /// The radius each particle meets. A particle that sits inside the capsule
    /// at rest gets a smaller radius so the rest pose stays intact, unless the
    /// capsule pushes at its full radius (`full`).
    pub per_particle: Vec<f32>,
    /// True when every particle meets the whole radius even where it rests
    /// inside it. A knee's armour is wider than the cloth over it, so the
    /// cloth has to be lifted off it rather than left where it was authored.
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cloth {
    pub bones: Vec<Bone>,
    pub links: Vec<Link>,
    pub capsules: Vec<Capsule>,
    /// How hard the cloth is pulled down, in m/s².
    pub gravity: f32,
    /// The file's drag number.
    pub drag: f32,
    /// True when the cloth is anchored to the head or neck (hair, lekku,
    /// tendrils) rather than the torso or hips.
    pub is_hair: bool,
}

/// A point under a row-vector matrix, in metres.
pub fn point(m: &Mat4, p: [f32; 3]) -> Vec3 {
    Vec3::new(
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    )
}

/// The translation component of a row-vector matrix.
pub fn origin(m: &Mat4) -> Vec3 {
    Vec3::new(m[3][0], m[3][1], m[3][2])
}

/// Multiply two row-vector 4x4 matrices (`a` then `b`).
pub fn mul_mat4(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

/// Invert a rigid 4x4 row-vector matrix.
pub fn inverse_mat4(m: &Mat4) -> Option<Mat4> {
    let mat = glam::Mat4::from_cols_array_2d(m);
    if mat.determinant().abs() < 1e-12 {
        return None;
    }
    Some(mat.inverse().to_cols_array_2d())
}

/// The closest point to `p` on the segment from `a` to `b`.
pub fn closest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let length = ab.dot(ab);
    if length < 1e-10 {
        return a;
    }
    let t = ((p - a).dot(ab) / length).clamp(0.0, 1.0);
    a + ab * t
}

/// The closest points `(c1, c2)` on segments `(p1, q1)` and `(p2, q2)`.
fn closest_segments(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3) {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t) = if a <= 1e-10 && e <= 1e-10 {
        (0.0, 0.0)
    } else if a <= 1e-10 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-10 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom != 0.0 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (p1 + d1 * s, p2 + d2 * t)
}

/// Rotate a direction vector by the linear 3x3 part of a row-vector `Mat4`.
fn rot_vec(m: &Mat4, v: Vec3) -> Vec3 {
    Vec3::new(
        m[0][0] * v.x + m[1][0] * v.y + m[2][0] * v.z,
        m[0][1] * v.x + m[1][1] * v.y + m[2][1] * v.z,
        m[0][2] * v.x + m[1][2] * v.y + m[2][2] * v.z,
    )
}

/// The row-vector matrix that turns direction `from` onto direction `to` by
/// the shortest arc. Both must be of length 1.
fn swing(from: Vec3, to: Vec3) -> Mat4 {
    let axis = from.cross(to);
    let cos = from.dot(to).clamp(-1.0, 1.0);
    let sin = axis.length();
    if sin < 1e-6 {
        return IDENTITY;
    }
    let k = axis * (1.0 / sin);
    let c1 = 1.0 - cos;
    let (x, y, z) = (k.x, k.y, k.z);
    let r = [
        [cos + x * x * c1, x * y * c1 - z * sin, x * z * c1 + y * sin],
        [y * x * c1 + z * sin, cos + y * y * c1, y * z * c1 - x * sin],
        [z * x * c1 - y * sin, z * y * c1 + x * sin, cos + z * z * c1],
    ];
    let mut m = IDENTITY;
    for (i, row) in m.iter_mut().take(3).enumerate() {
        for (j, slot) in row.iter_mut().take(3).enumerate() {
            *slot = r[j][i];
        }
    }
    m
}

/// One cloth being stepped: where each particle is, and where it was.
#[derive(Debug, Clone, PartialEq)]
pub struct Sim {
    pub cloth: Cloth,
    /// Each particle's place now, in world metres.
    pub pos: Vec<Vec3>,
    vel: Vec<Vec3>,
    /// The body's model-to-world place at the last step, and its inverse.
    world: Mat4,
    to_model: Mat4,
    started: bool,
    /// Each particle's target at the last step, in world metres.
    last: Vec<Vec3>,
    /// How hard a particle with a full hold is pulled to its parent's place,
    /// per s².
    pub spring: f32,
    /// How quickly a particle's own motion dies away, per second.
    pub damping: f32,
    /// Constraint passes each step.
    pub passes: usize,
    /// The longest single step, in seconds; a longer frame is split.
    pub max_step: f32,
    /// How far a particle may trail its target before it is pulled straight
    /// back, in metres. Stops a teleport from flinging the cloth.
    pub max_lag: f32,
    /// Precomputed per-bone values: parent rest origin (for `Anchor::Bone`),
    /// inverse-mass weight, and `(cos, sin)` of `max_angle`.
    parent_rest_origin: Vec<Vec3>,
    inv_weight: Vec<f32>,
    angle_cos_sin: Vec<(f32, f32)>,
    /// Precomputed max reach radius per body capsule.
    capsule_reaches: Vec<f32>,
    /// Reusable per-frame scratch buffers (zero heap allocations in `step`).
    scratch_targets: Vec<Vec3>,
    scratch_old_targets: Vec<Vec3>,
    scratch_predicted: Vec<Vec3>,
    scratch_base_vel: Vec<Vec3>,
    scratch_ends: Vec<(Vec3, Vec3)>,
    scratch_carried: Vec<Option<Vec3>>,
}

impl Sim {
    pub fn new(cloth: Cloth) -> Sim {
        let pos: Vec<Vec3> = cloth
            .bones
            .iter()
            .map(|b| Vec3::from_array(b.rest))
            .collect();
        // Hair is short and light: a tip that trails a hand's width off its
        // target reads as hair floating away from the head, so it may lag
        // only a few centimetres. A cape or a robe may swing further, but a
        // metre of lag let it pass through the body during a fast turn.
        let (spring, damping, max_lag) = if cloth.is_hair {
            (260.0, 26.0, 0.06)
        } else {
            (200.0, 20.0, 0.3)
        };
        let n = pos.len();
        let parent_rest_origin: Vec<Vec3> = cloth
            .bones
            .iter()
            .map(|b| {
                let parent_rest = inverse_mat4(&b.parent_inverse).unwrap_or(IDENTITY);
                origin(&parent_rest)
            })
            .collect();
        let inv_weight: Vec<f32> = cloth
            .bones
            .iter()
            .map(|b| {
                if b.pinned {
                    0.0
                } else {
                    (1.0 - b.hold * 0.8).max(0.05)
                }
            })
            .collect();
        let angle_cos_sin: Vec<(f32, f32)> = cloth
            .bones
            .iter()
            .map(|b| (b.max_angle.cos(), b.max_angle.sin()))
            .collect();
        let capsule_reaches: Vec<f32> = cloth
            .capsules
            .iter()
            .map(|c| c.per_particle.iter().copied().fold(0.0, f32::max))
            .collect();
        let cap_len = cloth.capsules.len();
        Sim {
            vel: vec![Vec3::ZERO; n],
            pos,
            cloth,
            world: IDENTITY,
            to_model: IDENTITY,
            started: false,
            last: Vec::new(),
            spring,
            damping,
            passes: 4,
            max_step: 1.0 / 120.0,
            max_lag,
            parent_rest_origin,
            inv_weight,
            angle_cos_sin,
            capsule_reaches,
            scratch_targets: Vec::with_capacity(n),
            scratch_old_targets: Vec::with_capacity(n),
            scratch_predicted: vec![Vec3::ZERO; n],
            scratch_base_vel: vec![Vec3::ZERO; n],
            scratch_ends: Vec::with_capacity(cap_len),
            scratch_carried: Vec::with_capacity(n),
        }
    }

    /// The joint matrix for each cloth bone under `posed`, in the model's
    /// own frame.
    pub fn joint_places(&self, posed: &[Mat4]) -> Vec<Mat4> {
        let model: Vec<Vec3> = self
            .pos
            .iter()
            .map(|p| point(&self.to_model, p.to_array()))
            .collect();
        self.cloth
            .bones
            .iter()
            .enumerate()
            .map(|(i, bone)| {
                let carried = mul_mat4(&posed[bone.parent], &bone.parent_inverse);
                let (rest_from, now_from) = match bone.anchor {
                    Anchor::Particle(a) => (Vec3::from_array(self.cloth.bones[a].rest), model[a]),
                    Anchor::Bone => (self.parent_rest_origin[i], origin(&posed[bone.parent])),
                };
                let rest_dir = Vec3::from_array(bone.rest) - rest_from;
                let c = &carried;
                let carried_dir = Vec3::new(
                    c[0][0] * rest_dir.x + c[1][0] * rest_dir.y + c[2][0] * rest_dir.z,
                    c[0][1] * rest_dir.x + c[1][1] * rest_dir.y + c[2][1] * rest_dir.z,
                    c[0][2] * rest_dir.x + c[1][2] * rest_dir.y + c[2][2] * rest_dir.z,
                );
                let now_dir = model[i] - now_from;
                let long_arm = matches!(bone.anchor, Anchor::Particle(_))
                    || rest_dir.length_squared() >= 0.05 * 0.05;
                let mut joint = if long_arm {
                    match (
                        carried_dir
                            .try_normalize()
                            .filter(|v| v.length_squared() > 0.0),
                        now_dir.try_normalize().filter(|v| v.length_squared() > 0.0),
                    ) {
                        (Some(from), Some(to)) => mul_mat4(&carried, &swing(from, to)),
                        _ => carried,
                    }
                } else {
                    carried
                };
                let at = model[i];
                joint[3] = [at.x, at.y, at.z, 1.0];
                joint
            })
            .collect()
    }

    /// Where every particle's parent puts it under this pose, in the model's
    /// own frame.
    pub fn targets(&self, posed: &[Mat4]) -> Vec<Vec3> {
        self.cloth
            .bones
            .iter()
            .map(|b| point(&posed[b.parent], b.local))
            .collect()
    }

    /// Locks every cloth particle rigidly to its parent bone's current pose
    /// with no physics, gravity, or collision push.
    pub fn snap_to_pose(&mut self, posed: &[Mat4], world: &Mat4) {
        if self.pos.is_empty() {
            return;
        }
        let to_model = inverse_mat4(world).unwrap_or(IDENTITY);
        let targets: Vec<Vec3> = self
            .targets(posed)
            .iter()
            .map(|t| point(world, t.to_array()))
            .collect();
        self.pos = targets.clone();
        self.vel.fill(Vec3::ZERO);
        self.last = targets;
        self.world = *world;
        self.to_model = to_model;
        self.started = true;
    }

    /// Advances `seconds` of simulation under `posed`, a skeleton's bone
    /// places in metres, with the body placed in the world by `world`.
    pub fn step(&mut self, posed: &[Mat4], world: &Mat4, seconds: f32) {
        // A time that is not positive, or is not a number, steps nothing.
        if self.pos.is_empty() || seconds.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return;
        }
        let to_model = inverse_mat4(world).unwrap_or(IDENTITY);
        self.scratch_targets.clear();
        for b in &self.cloth.bones {
            let model_t = point(&posed[b.parent], b.local);
            self.scratch_targets.push(point(world, model_t.to_array()));
        }
        if !self.started {
            self.pos.clear();
            self.pos.extend_from_slice(&self.scratch_targets);
            self.vel.fill(Vec3::ZERO);
            self.started = true;
        }
        self.scratch_ends.clear();
        for c in &self.cloth.capsules {
            self.scratch_ends.push((
                point(world, origin(&posed[c.a]).to_array()),
                point(world, origin(&posed[c.b]).to_array()),
            ));
        }

        self.scratch_carried.clear();
        for bone in &self.cloth.bones {
            let dir = match bone.anchor {
                Anchor::Particle(a) if !bone.pinned && bone.max_angle < std::f32::consts::PI => {
                    let rest_dir =
                        Vec3::from_array(bone.rest) - Vec3::from_array(self.cloth.bones[a].rest);
                    let carried = mul_mat4(&posed[bone.parent], &bone.parent_inverse);
                    let in_model = rot_vec(&carried, rest_dir);
                    let in_world = rot_vec(world, in_model);
                    in_world.try_normalize()
                }
                _ => None,
            };
            self.scratch_carried.push(dir);
        }

        let total = seconds.min(0.1);
        // A step may run 2% past `max_step`, so a 60 Hz frame that lasts a
        // hair over 1/60 s takes two steps instead of three.
        let count = (total / (self.max_step * 1.02)).ceil().max(1.0) as usize;
        let dt = total / count as f32;
        let effective_damping = self.damping + self.cloth.drag.max(0.0);
        let keep = (-effective_damping * dt).exp();
        let fall = Vec3::new(0.0, -self.cloth.gravity, 0.0);
        self.scratch_old_targets.clear();
        if self.last.len() == self.scratch_targets.len() {
            self.scratch_old_targets.extend_from_slice(&self.last);
        } else {
            self.scratch_old_targets
                .extend_from_slice(&self.scratch_targets);
        }
        self.scratch_predicted.resize(self.pos.len(), Vec3::ZERO);
        self.scratch_base_vel.resize(self.pos.len(), Vec3::ZERO);
        for n in 1..=count {
            let s = n as f32 / count as f32;
            for i in 0..self.pos.len() {
                let target = self.scratch_old_targets[i].lerp(self.scratch_targets[i], s);
                let target_vel =
                    (self.scratch_targets[i] - self.scratch_old_targets[i]) * (1.0 / total);
                let bone = &self.cloth.bones[i];
                if bone.pinned {
                    self.pos[i] = target;
                    self.scratch_predicted[i] = target;
                    self.scratch_base_vel[i] = target_vel;
                    self.vel[i] = target_vel;
                    continue;
                }
                let p = self.pos[i];
                let rel = self.vel[i] - target_vel;
                let damped = target_vel + rel * keep;
                let hold = bone.hold;
                let gravity_pull = if self.cloth.is_hair {
                    fall * ((1.0 - hold) * 0.35).max(0.08)
                } else {
                    fall
                };
                let accel = (target - p) * (self.spring * hold) + gravity_pull;
                let v_pred = damped + accel * dt;
                let mut next = p + v_pred * dt;
                let lag = next - target;
                let lag_len = lag.length();
                if lag_len > self.max_lag * 3.0 {
                    next = target;
                    self.scratch_base_vel[i] = target_vel;
                } else if lag_len > self.max_lag {
                    next = target + lag * (self.max_lag / lag_len);
                    self.scratch_base_vel[i] = v_pred;
                } else {
                    self.scratch_base_vel[i] = v_pred;
                }
                self.scratch_predicted[i] = next;
                self.pos[i] = next;
            }
            for _ in 0..self.passes {
                for link in &self.cloth.links {
                    let wa = self.inv_weight[link.a];
                    let wb = self.inv_weight[link.b];
                    let sum = wa + wb;
                    if sum < 1e-6 {
                        continue;
                    }
                    let delta = self.pos[link.b] - self.pos[link.a];
                    let length = delta.length();
                    if length < 1e-5 {
                        continue;
                    }
                    let goal = if length > link.max {
                        link.max
                    } else {
                        link.rest
                    };
                    let share = if length > link.max {
                        1.0
                    } else {
                        link.stiffness
                    };
                    let fix = delta * ((length - goal) / length * share / sum);
                    self.pos[link.a] += fix * wa;
                    self.pos[link.b] -= fix * wb;
                }
                for (i, bone) in self.cloth.bones.iter().enumerate() {
                    let (Anchor::Particle(a), Some(dir0)) =
                        (bone.anchor, self.scratch_carried[i])
                    else {
                        continue;
                    };
                    let delta = self.pos[i] - self.pos[a];
                    let len = delta.length();
                    if len < 1e-5 {
                        continue;
                    }
                    let dir = delta / len;
                    let cos_a = dir.dot(dir0).clamp(-1.0, 1.0);
                    let (cos_limit, sin_limit) = self.angle_cos_sin[i];
                    if cos_a < cos_limit {
                        let perp = (dir - dir0 * cos_a).try_normalize().unwrap_or_else(|| {
                            let up = if dir0.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                            dir0.cross(up).normalize()
                        });
                        let clamped = dir0 * cos_limit + perp * sin_limit;
                        self.pos[i] = self.pos[a] + clamped * len;
                    }
                }
                // The cloth's box, rebuilt after any capsule moves a particle.
                let mut bounds: Option<(Vec3, Vec3)> = None;
                for ((c, &(ca, cb)), &reach) in self
                    .cloth
                    .capsules
                    .iter()
                    .zip(&self.scratch_ends)
                    .zip(&self.capsule_reaches)
                {
                    // A capsule whose box, grown by the widest radius it
                    // meets, misses the cloth's box cannot touch a particle
                    // or a link (a link lies inside the particles' box), so
                    // its tests are skipped: hair never reaches the knees.
                    let (lo, hi) = *bounds.get_or_insert_with(|| {
                        self.pos.iter().fold(
                            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
                        )
                    });
                    let grow = Vec3::splat(reach);
                    if lo.cmpgt(ca.max(cb) + grow).any() || hi.cmplt(ca.min(cb) - grow).any() {
                        continue;
                    }
                    bounds = None;
                    for (i, p) in self.pos.iter_mut().enumerate() {
                        if self.cloth.bones[i].pinned {
                            continue;
                        }
                        let r = c.per_particle[i];
                        let on = closest_on_segment(*p, ca, cb);
                        let out = *p - on;
                        let d = out.length();
                        if d < r && d > 1e-6 {
                            *p = on + out * (r / d);
                        }
                    }
                    for link in &self.cloth.links {
                        if link.stiffness < 0.5 {
                            continue;
                        }
                        let wa = self.inv_weight[link.a];
                        let wb = self.inv_weight[link.b];
                        if wa + wb < 1e-6 {
                            continue;
                        }
                        let r = c.per_particle[link.a].min(c.per_particle[link.b]);
                        if r <= 1e-4 {
                            continue;
                        }
                        let (pa, pb) = (self.pos[link.a], self.pos[link.b]);
                        // A link whose box misses the capsule's box grown by
                        // `r` is farther than `r` from it.
                        let grow = Vec3::splat(r);
                        if pa.min(pb).cmpgt(ca.max(cb) + grow).any()
                            || pa.max(pb).cmplt(ca.min(cb) - grow).any()
                        {
                            continue;
                        }
                        let (on_link, on_cap) = closest_segments(pa, pb, ca, cb);
                        let out = on_link - on_cap;
                        let d = out.length();
                        if d < r && d > 1e-6 {
                            let push = out * ((r - d) / d);
                            let seg_len = (pb - pa).length();
                            let t = if seg_len > 1e-5 {
                                ((on_link - pa).length() / seg_len).clamp(0.0, 1.0)
                            } else {
                                0.5
                            };
                            let w0 = (1.0 - t) * wa;
                            let w1 = t * wb;
                            let wsum = w0 + w1;
                            if wsum > 1e-6 {
                                self.pos[link.a] += push * (w0 / wsum);
                                self.pos[link.b] += push * (w1 / wsum);
                            }
                        }
                    }
                }
            }
            for i in 0..self.pos.len() {
                if !self.cloth.bones[i].pinned {
                    let corr = self.pos[i] - self.scratch_predicted[i];
                    self.vel[i] = self.scratch_base_vel[i] + (corr / dt) * 0.25;
                }
            }
        }
        self.world = *world;
        self.to_model = to_model;
        self.last.clear();
        self.last.extend_from_slice(&self.scratch_targets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_bone_hair(max_angle: f32) -> Cloth {
        Cloth {
            bones: vec![
                Bone {
                    name: "root".into(),
                    parent: 0,
                    parent_inverse: IDENTITY,
                    local: [0.0, 1.0, 0.0],
                    rest: [0.0, 1.0, 0.0],
                    hold: 1.0,
                    pinned: true,
                    anchor: Anchor::Bone,
                    max_angle,
                },
                Bone {
                    name: "tip".into(),
                    parent: 0,
                    parent_inverse: IDENTITY,
                    local: [0.0, 0.8, 0.0],
                    rest: [0.0, 0.8, 0.0],
                    hold: 0.1,
                    pinned: false,
                    anchor: Anchor::Particle(0),
                    max_angle,
                },
            ],
            links: vec![Link {
                a: 0,
                b: 1,
                rest: 0.2,
                max: 0.22,
                stiffness: 1.0,
            }],
            capsules: vec![],
            gravity: 9.8,
            drag: 0.0,
            is_hair: true,
        }
    }

    #[test]
    fn pinned_root_stays_locked_and_tip_respects_cone_limit() {
        let max_angle = 0.5_f32;
        let mut sim = Sim::new(two_bone_hair(max_angle));
        let posed = vec![IDENTITY];
        sim.step(&posed, &IDENTITY, 1.0 / 60.0);
        // Shove the tip sideways (90 degrees from straight down).
        sim.pos[1] = Vec3::new(0.2, 1.0, 0.0);
        sim.vel[1] = Vec3::ZERO;
        sim.step(&posed, &IDENTITY, 1.0 / 60.0);

        assert!((sim.pos[0] - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6);
        let dir = (sim.pos[1] - sim.pos[0]).normalize();
        let angle = dir.dot(Vec3::NEG_Y).clamp(-1.0, 1.0).acos();
        assert!(
            angle <= max_angle + 0.02,
            "tip angle {angle:.3} exceeded cone {max_angle:.3}"
        );
    }

    #[test]
    fn a_quick_move_does_not_let_a_hair_tip_trail_far_from_its_target() {
        let mut sim = Sim::new(two_bone_hair(0.75));
        sim.step(&[IDENTITY], &IDENTITY, 1.0 / 120.0);
        // The body jumps half a metre in one frame, as a cutscene turn can.
        let mut jolted = IDENTITY;
        jolted[3][1] = 0.5;
        sim.step(&[jolted], &IDENTITY, 1.0 / 60.0);
        let target = sim.targets(&[jolted])[1];
        let lag = (sim.pos[1] - target).length();
        assert!(lag <= 0.06 + 1e-4, "the tip trailed {lag:.3} m");
    }

    #[test]
    fn segment_vs_capsule_pushes_link_out() {
        let cloth = Cloth {
            bones: vec![
                Bone {
                    name: "a".into(),
                    parent: 0,
                    parent_inverse: IDENTITY,
                    local: [-0.2, 0.0, 0.0],
                    rest: [-0.2, 0.0, 0.0],
                    hold: 0.0,
                    pinned: false,
                    anchor: Anchor::Bone,
                    max_angle: std::f32::consts::PI,
                },
                Bone {
                    name: "b".into(),
                    parent: 0,
                    parent_inverse: IDENTITY,
                    local: [0.2, 0.0, 0.0],
                    rest: [0.2, 0.0, 0.0],
                    hold: 0.0,
                    pinned: false,
                    anchor: Anchor::Bone,
                    max_angle: std::f32::consts::PI,
                },
            ],
            links: vec![Link {
                a: 0,
                b: 1,
                rest: 0.4,
                max: 0.44,
                stiffness: 1.0,
            }],
            capsules: vec![Capsule {
                a: 0,
                b: 0,
                radius: 0.1,
                per_particle: vec![0.1, 0.1],
                full: false,
            }],
            gravity: 0.0,
            drag: 0.0,
            is_hair: false,
        };
        let mut sim = Sim::new(cloth);
        let posed = vec![IDENTITY];
        sim.step(&posed, &IDENTITY, 1.0 / 60.0);
        // Move both endpoints outside the 0.1 m sphere at origin, but with
        // their connecting segment passing close to the origin at z = 0.02.
        sim.pos[0] = Vec3::new(-0.2, 0.0, 0.02);
        sim.vel[0] = Vec3::ZERO;
        sim.pos[1] = Vec3::new(0.2, 0.0, 0.02);
        sim.vel[1] = Vec3::ZERO;
        sim.step(&posed, &IDENTITY, 1.0 / 60.0);
        let (on_link, _) = closest_segments(sim.pos[0], sim.pos[1], Vec3::ZERO, Vec3::ZERO);
        assert!(
            on_link.length() >= 0.095,
            "link still inside capsule: {on_link:?}"
        );
    }
}
