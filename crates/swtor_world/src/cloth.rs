//! Cloth bones, bound and simulated: the particles a `.clo` file defines,
//! tied to the skeleton bones they hang from, and stepped with a spring to
//! where the pose puts them, gravity and the strands' own lengths.
//!
//! Nothing in the game ships the solver, only the particles and their rest
//! places, so this is an approximation. It is the smallest one that keeps a
//! hair or a skirt on the body when the body moves and lets it lag behind:
//! each particle is pulled to the place its parent bone would carry it to,
//! falls under the cloth's own gravity, and its links hold its neighbours at
//! their rest distance.
//!
//! The units are metres and the axes are the viewer's (y up). The file's
//! places are turned into the mesh's own space when they are read (`clo`),
//! and the parent bone's rest place maps them onto the body.

use std::collections::HashMap;

use fmt_swtor::clo;
use fmt_swtor::gr2::{self, Mat4};
use fmt_swtor::math::V3;

use crate::skin::rest_world;
use crate::spawners::GR2_TO_METRES;

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Into the skeleton's bones.
    pub parent: usize,
    /// The inverse of the parent's rest place, in metres.
    pub parent_inverse: Mat4,
    /// Where the particle sits in its parent bone's rest frame, in metres.
    pub local: [f32; 3],
    /// Where it sits on the model at rest, in metres.
    pub rest: [f32; 3],
    /// How firmly the particle is held to the place its parent bone gives
    /// it, from 0 (free) to 1 (as firm as the cloth's root).
    pub hold: f32,
    /// Where the particle's bend is measured from: the particle above it in
    /// its strand, or its parent bone's origin.
    pub anchor: Anchor,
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
    /// The radius each particle meets. A particle that sits inside the
    /// capsule at rest, such as a skirt bone inside the hips or a hair root
    /// on the scalp, gets a smaller one so the rest pose stays as it is.
    pub per_particle: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cloth {
    pub bones: Vec<Bone>,
    pub links: Vec<Link>,
    pub capsules: Vec<Capsule>,
    /// How hard the cloth is pulled down, in m/s².
    pub gravity: f32,
    /// The file's drag number, kept as it is.
    pub drag: f32,
    /// True when the cloth is anchored to the head or neck (hair, lekku,
    /// tendrils) rather than the torso or hips.
    pub is_hair: bool,
}

/// A point under a row-vector matrix, in metres.
fn point(m: &Mat4, p: [f32; 3]) -> V3 {
    V3::new(
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    )
}

fn origin(m: &Mat4) -> V3 {
    V3::new(m[3][0], m[3][1], m[3][2])
}

/// The identity matrix: a body standing at the world's origin.
pub const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// The body parts cloth collides with: the bone each capsule starts at, the
/// bone it ends at, and its radius in metres. The names are the humanoid
/// skeleton's (`b*new_skeleton.gr2`); a capsule whose bones a skeleton lacks
/// is left out.
const BODY: &[(&str, &str, f32)] = &[
    ("Pelvis", "LowerBack", 0.14),
    ("LowerBack", "Chest1", 0.13),
    ("Chest1", "Neck", 0.12),
    ("Neck", "Head", 0.05),
    ("Head", "Head", 0.09),
    ("LeftHip", "LeftKnee", 0.075),
    ("LeftKnee", "LeftAnkle", 0.055),
    ("RightHip", "RightKnee", 0.075),
    ("RightKnee", "RightAnkle", 0.055),
    ("LeftShoulder", "LeftElbow", 0.05),
    ("RightShoulder", "RightElbow", 0.05),
];

/// The closest point to `p` on the segment from `a` to `b`.
fn closest_on_segment(p: V3, a: V3, b: V3) -> V3 {
    let ab = b - a;
    let length = ab.dot(ab);
    if length < 1e-10 {
        return a;
    }
    let t = ((p - a).dot(ab) / length).clamp(0.0, 1.0);
    a + ab * t
}

/// `file`'s particles bound to `skeleton`: each one's place in the rest frame
/// of the bone it names, and links from the file's strands and from
/// particles that sit near each other at rest.
pub fn bind(file: &clo::Cloth, skeleton: &gr2::Model) -> Result<Cloth, String> {
    let place: HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .enumerate()
        .map(|(i, bone)| (bone.name.as_str(), i))
        .collect();
    let rest = rest_world(skeleton);
    let mut bones = Vec::with_capacity(file.bones.len());
    for bone in &file.bones {
        let Some(&parent) = place.get(bone.parent.as_str()) else {
            return Err(format!(
                "{}: the skeleton has no bone {} for it to hang from",
                bone.name, bone.parent
            ));
        };
        let at = bone.rest.map(|x| x * GR2_TO_METRES);
        let inverse = gr2::inverse(&rest[parent])
            .ok_or_else(|| format!("{}: its parent's rest place cannot be inverted", bone.name))?;
        bones.push(Bone {
            name: bone.name.clone(),
            parent,
            parent_inverse: inverse,
            local: point(&inverse, at).to_array(),
            rest: at,
            hold: 1.0,
            anchor: Anchor::Bone,
        });
    }

    let mut links: Vec<Link> = Vec::new();
    let joined = |links: &[Link], i: usize, j: usize| {
        links
            .iter()
            .any(|l| (l.a == i && l.b == j) || (l.a == j && l.b == i))
    };
    for strand in &file.strands {
        let (a, b) = (strand.root, strand.tip);
        if a == b || a >= bones.len() || b >= bones.len() || joined(&links, a, b) {
            continue;
        }
        let rest = strand.rest_length * GR2_TO_METRES;
        // The file's stretch is the longest the strand may get; a value
        // below the rest length is not a limit.
        let stretch = strand.stretch * GR2_TO_METRES;
        links.push(Link {
            a,
            b,
            rest,
            max: if stretch > rest { stretch } else { rest * 1.1 },
            stiffness: 1.0,
        });
        bones[b].anchor = Anchor::Particle(a);
    }
    // Strands only tie a root to its tip; a skirt carries none at all. The
    // particles that sit nearest each other at rest are its own neighbours,
    // and holding them at their rest distance keeps the sheet's shape.
    let near_of = |i: usize| -> Vec<(f32, usize)> {
        let mut near: Vec<(f32, usize)> = (0..bones.len())
            .filter(|&j| j != i)
            .map(|j| {
                let d = V3::from_array(bones[j].rest) - V3::from_array(bones[i].rest);
                (d.length(), j)
            })
            .filter(|(d, _)| *d <= 0.30)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(3);
        near
    };
    let neighbours: Vec<Vec<(f32, usize)>> = (0..bones.len()).map(near_of).collect();
    for (i, near) in neighbours.iter().enumerate() {
        for &(d, j) in near {
            if !joined(&links, i, j) {
                links.push(Link {
                    a: i,
                    b: j,
                    rest: d,
                    max: d * 1.1,
                    stiffness: 1.0,
                });
            }
        }
    }
    // Bending: a soft link from each particle to its neighbours' neighbours,
    // so a sheet resists folding over on itself without becoming rigid.
    let direct = links.len();
    for i in 0..bones.len() {
        for &(_, j) in &neighbours[i] {
            for &(_, k) in &neighbours[j] {
                if k == i || joined(&links[..direct], i, k) || joined(&links[direct..], i, k) {
                    continue;
                }
                let d = (V3::from_array(bones[k].rest) - V3::from_array(bones[i].rest)).length();
                links.push(Link {
                    a: i,
                    b: k,
                    rest: d,
                    max: d * 1.2,
                    stiffness: 0.25,
                });
            }
        }
    }

    // A particle's hold falls off with its distance from the bone it hangs
    // from: the root of a tail or the top of a cape stays on the body, its
    // end swings. The file's own stiffness numbers are not understood yet.
    let reach: Vec<f32> = bones
        .iter()
        .map(|b| (V3::from_array(b.rest) - origin(&rest[b.parent])).length())
        .collect();
    let near = reach.iter().cloned().fold(f32::INFINITY, f32::min);
    let far = reach.iter().cloned().fold(0.0, f32::max);
    if far - near > 0.02 {
        for (bone, r) in bones.iter_mut().zip(&reach) {
            let t = (r - near) / (far - near);
            bone.hold = 1.0 - 0.85 * t.clamp(0.0, 1.0);
        }
    }

    let mut capsules = Vec::new();
    for &(a, b, radius) in BODY {
        let (Some(&a), Some(&b)) = (place.get(a), place.get(b)) else {
            continue;
        };
        let (pa, pb) = (origin(&rest[a]), origin(&rest[b]));
        let per_particle = bones
            .iter()
            .map(|bone| {
                let p = V3::from_array(bone.rest);
                let d = (p - closest_on_segment(p, pa, pb)).length();
                if d < radius {
                    (d * 0.9).max(0.0)
                } else {
                    radius
                }
            })
            .collect();
        capsules.push(Capsule {
            a,
            b,
            radius,
            per_particle,
        });
    }

    let head_or_neck = bones
        .iter()
        .filter(|b| {
            let name = skeleton.skeleton[b.parent].name.as_str();
            name.eq_ignore_ascii_case("Head") || name.eq_ignore_ascii_case("Neck")
        })
        .count();
    let is_hair = !bones.is_empty() && head_or_neck * 2 >= bones.len();

    Ok(Cloth {
        bones,
        links,
        capsules,
        gravity: V3::from_array(file.gravity).length(),
        drag: file.drag,
        is_hair,
    })
}

/// The row-vector matrix that turns direction `from` onto direction `to` by
/// the shortest arc. Both must be of length 1.
fn swing(from: V3, to: V3) -> Mat4 {
    let axis = from.cross(to);
    let cos = from.dot(to).clamp(-1.0, 1.0);
    let sin = axis.length();
    if sin < 1e-6 {
        return IDENTITY;
    }
    let k = axis * (1.0 / sin);
    let c1 = 1.0 - cos;
    let (x, y, z) = (k.x, k.y, k.z);
    // Rodrigues' formula as a column-vector matrix, written transposed.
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
///
/// The particles live in world space, so a body that walks, runs or turns
/// leaves its cloth behind for a moment, the way the animation alone does
/// not. `world` in [`Sim::step`] is the body's model-to-world place.
#[derive(Debug, Clone, PartialEq)]
pub struct Sim {
    pub cloth: Cloth,
    /// Each particle's place now, in world metres.
    pub pos: Vec<V3>,
    prev: Vec<V3>,
    /// The body's model-to-world place at the last step, and its inverse.
    world: Mat4,
    to_model: Mat4,
    started: bool,
    /// Each particle's target at the last step, in world metres.
    last: Vec<V3>,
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
}

impl Sim {
    pub fn new(cloth: Cloth) -> Sim {
        let pos: Vec<V3> = cloth.bones.iter().map(|b| V3::from_array(b.rest)).collect();
        let (spring, damping, max_lag) = if cloth.is_hair {
            // Hair is sculpted in its resting drape, so it holds its shape
            // more firmly, settles smoothly, and caps lag tightly so fast
            // head turns or cutscene cuts never stretch it across the face.
            (260.0, 26.0, 0.25)
        } else {
            // A cape's or a skirt's most of a metre from its parent comes back
            // to its place in about half a second, with one small overshoot:
            // a natural turn of about 14 rad/s and a little under critical
            // damping. The game's own numbers are not in the install.
            (200.0, 20.0, 1.0)
        };
        Sim {
            prev: pos.clone(),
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
        }
    }

    /// The joint matrix for each cloth bone under `posed`, in the model's
    /// own frame: the particle's place, with its parent bone's turn and then
    /// the swing that carries the particle's rest direction from its anchor
    /// onto where the particle now hangs. A renderer multiplies it by the
    /// inverse of the particle's rest place. At rest this is the rest place
    /// and no turn.
    pub fn joint_places(&self, posed: &[Mat4]) -> Vec<Mat4> {
        let model: Vec<V3> = self
            .pos
            .iter()
            .map(|p| point(&self.to_model, p.to_array()))
            .collect();
        self.cloth
            .bones
            .iter()
            .enumerate()
            .map(|(i, bone)| {
                let carried = gr2::mul(&posed[bone.parent], &bone.parent_inverse);
                let (rest_from, now_from) = match bone.anchor {
                    Anchor::Particle(a) => (V3::from_array(self.cloth.bones[a].rest), model[a]),
                    Anchor::Bone => {
                        let parent_rest = gr2::inverse(&bone.parent_inverse).unwrap_or(IDENTITY);
                        (origin(&parent_rest), origin(&posed[bone.parent]))
                    }
                };
                let rest_dir = V3::from_array(bone.rest) - rest_from;
                // The rest direction as the parent's turn alone carries it.
                let c = &carried;
                let carried_dir = V3::new(
                    c[0][0] * rest_dir.x + c[1][0] * rest_dir.y + c[2][0] * rest_dir.z,
                    c[0][1] * rest_dir.x + c[1][1] * rest_dir.y + c[2][1] * rest_dir.z,
                    c[0][2] * rest_dir.x + c[1][2] * rest_dir.y + c[2][2] * rest_dir.z,
                );
                let now_dir = model[i] - now_from;
                let mut joint = match (carried_dir.normalized(), now_dir.normalized()) {
                    (Some(from), Some(to)) => gr2::mul(&carried, &swing(from, to)),
                    _ => carried,
                };
                let at = model[i];
                joint[3] = [at.x, at.y, at.z, 1.0];
                joint
            })
            .collect()
    }

    /// Where every particle's parent puts it under this pose, in the model's
    /// own frame.
    pub fn targets(&self, posed: &[Mat4]) -> Vec<V3> {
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
        let to_model = gr2::inverse(world).unwrap_or(IDENTITY);
        let targets: Vec<V3> = self
            .targets(posed)
            .iter()
            .map(|t| point(world, t.to_array()))
            .collect();
        self.pos = targets.clone();
        self.prev = targets.clone();
        self.last = targets;
        self.world = *world;
        self.to_model = to_model;
        self.started = true;
    }

    /// Advances `seconds` of simulation under `posed`, a skeleton's bone
    /// places in metres (see [`crate::skin::pose_world`]), with the body
    /// placed in the world by `world` (row-vector, model to world).
    pub fn step(&mut self, posed: &[Mat4], world: &Mat4, seconds: f32) {
        if self.pos.is_empty() || !(seconds > 0.0) {
            return;
        }
        let to_model = gr2::inverse(world).unwrap_or(IDENTITY);
        let model_targets = self.targets(posed);
        let targets: Vec<V3> = model_targets
            .iter()
            .map(|t| point(world, t.to_array()))
            .collect();
        if !self.started {
            self.pos = targets.clone();
            self.prev = targets.clone();
            self.started = true;
        }
        // Capsule ends in the world, at the start and end of this frame.
        let ends: Vec<(V3, V3)> = self
            .cloth
            .capsules
            .iter()
            .map(|c| {
                (
                    point(world, origin(&posed[c.a]).to_array()),
                    point(world, origin(&posed[c.b]).to_array()),
                )
            })
            .collect();

        // A slow frame is split into steps no longer than `max_step`, up to
        // a tenth of a second in all; anything beyond is dropped.
        let total = seconds.min(0.1);
        let count = (total / self.max_step).ceil().max(1.0) as usize;
        let dt = total / count as f32;
        let effective_damping = self.damping + self.cloth.drag.max(0.0);
        let keep = (-effective_damping * dt).exp();
        let fall = V3::new(0.0, -self.cloth.gravity, 0.0);
        let old_targets = if self.last.len() == targets.len() {
            self.last.clone()
        } else {
            targets.clone()
        };
        for n in 1..=count {
            let s = n as f32 / count as f32;
            for i in 0..self.pos.len() {
                // The target slides from last frame's place to this one's,
                // so a fast body drags its cloth evenly through the frame.
                let target = old_targets[i].lerp(targets[i], s);
                let p = self.pos[i];
                // Damping acts on the particle's motion relative to its
                // target, so a running body's cloth is not held back as if
                // it moved through syrup.
                let target_move = (targets[i] - old_targets[i]) * (1.0 / count as f32);
                let own = p - self.prev[i];
                let velocity = target_move + (own - target_move) * keep;
                self.prev[i] = p;
                let hold = self.cloth.bones[i].hold;
                let gravity_pull = if self.cloth.is_hair {
                    fall * ((1.0 - hold) * 0.35).max(0.08)
                } else {
                    fall
                };
                let pull = (target - p) * (self.spring * hold) + gravity_pull;
                let mut next = p + velocity + pull * (dt * dt);
                let lag = next - target;
                if lag.length() > self.max_lag {
                    next = target;
                    self.prev[i] = target;
                }
                self.pos[i] = next;
            }
            for _ in 0..self.passes {
                for link in &self.cloth.links {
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
                    // A firmly held particle moves less than a loose one.
                    let (wa, wb) = (
                        1.0 - self.cloth.bones[link.a].hold * 0.8,
                        1.0 - self.cloth.bones[link.b].hold * 0.8,
                    );
                    let sum = wa + wb;
                    let fix = delta * ((length - goal) / length * share / sum);
                    self.pos[link.a] = self.pos[link.a] + fix * wa;
                    self.pos[link.b] = self.pos[link.b] - fix * wb;
                }
                for (c, &(a, b)) in self.cloth.capsules.iter().zip(&ends) {
                    for (i, p) in self.pos.iter_mut().enumerate() {
                        let r = c.per_particle[i];
                        let on = closest_on_segment(*p, a, b);
                        let out = *p - on;
                        let d = out.length();
                        if d < r && d > 1e-6 {
                            *p = on + out * (r / d);
                        }
                    }
                }
            }
        }
        self.world = *world;
        self.to_model = to_model;
        self.last = targets;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gr2::{Bone as Gr2Bone, Bounds, Kind, Model};

    fn bone(name: &str, parent: Option<u32>, y: f32) -> Gr2Bone {
        Gr2Bone {
            name: name.to_string(),
            parent,
            // Row-vector matrix: the translation is the last row.
            local: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, y, 0.0, 1.0],
            ],
            inverse_bind: Default::default(),
        }
    }

    /// A root and a head at 1.6 m.
    fn skeleton() -> Model {
        Model {
            kind: Kind::Skeleton,
            bounds: Bounds::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![bone("Root", None, 0.0), bone("Head", Some(0), 0.16)],
            attachments: vec![],
        }
    }

    fn cloth() -> (clo::Cloth, Model) {
        let file = clo::Cloth {
            gravity: [0.0, -0.3, 0.0],
            drag: 0.0,
            bones: vec![clo::Bone {
                name: "newtonparticle_root".into(),
                parent: "Head".into(),
                // (.gr2 units) a particle 5 cm to the side and 10 cm above the head.
                rest: [0.005, 0.17, 0.0],
                direction: [0.0, -1.0, 0.0],
                twist: 0.0,
                link: -1,
            }],
            strands: vec![],
        };
        (file, skeleton())
    }

    fn turn_about_y(m: &Mat4, degrees: f32, pivot: V3) -> Mat4 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut turn = [
            [cos, 0.0, sin, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [-sin, 0.0, cos, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let p = pivot.to_array();
        let mut shift = [0f32; 3];
        for (j, slot) in shift.iter_mut().enumerate() {
            *slot = p[j] - (0..3).map(|i| p[i] * turn[i][j]).sum::<f32>();
        }
        turn[3][..3].copy_from_slice(&shift);
        gr2::mul(m, &turn)
    }

    #[test]
    fn a_particle_stays_where_its_parent_rests() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        assert_eq!(bound.bones.len(), 1);
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bound);
        for _ in 0..120 {
            sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        }
        // Gravity pulls it 1 cm below its rest place (0.3 / 30).
        let drop = V3::from_array(sim.cloth.bones[0].rest) - sim.pos[0];
        assert!(drop.y > 0.0 && drop.y < 0.03, "{drop:?}");
        assert!(drop.x.abs() < 1e-3 && drop.z.abs() < 1e-3, "{drop:?}");
    }

    #[test]
    fn a_joint_takes_its_particles_place_and_its_parents_turn() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bound);
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        let places = sim.joint_places(&rest);
        let at = V3::new(places[0][3][0], places[0][3][1], places[0][3][2]);
        assert!((at - sim.pos[0]).length() < 1e-5, "{at:?}");
        // A rest pose gives no turn: the joint's own axes are the world's.
        assert!((places[0][0][0] - 1.0).abs() < 1e-5, "{:?}", places[0][0]);
        assert!((places[0][2][2] - 1.0).abs() < 1e-5, "{:?}", places[0][2]);

        // A turned head turns the joint with it: +x becomes +z.
        let head = &rest[1];
        let pivot = V3::new(head[3][0], head[3][1], head[3][2]);
        let mut posed = rest.clone();
        posed[1] = turn_about_y(head, 90.0, pivot);
        // The joint turns toward where its particle hangs, so let it arrive.
        for _ in 0..240 {
            sim.step(&posed, &IDENTITY, 1.0 / 120.0);
        }
        let places = sim.joint_places(&posed);
        assert!((places[0][0][2] - 1.0).abs() < 0.05, "{:?}", places[0][0]);
        assert!(places[0][0][0].abs() < 0.05, "{:?}", places[0][0]);
    }

    #[test]
    fn a_turned_parent_carries_its_particle_and_the_particle_lags() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        let rest = rest_world(&skeleton);
        let head = &rest[1];
        let pivot = V3::new(head[3][0], head[3][1], head[3][2]);
        let mut posed = rest.clone();
        posed[1] = turn_about_y(head, 90.0, pivot);
        let mut sim = Sim::new(bound);
        // The first step places the cloth on the resting body.
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        // One step: the particle has not arrived yet.
        let start = sim.pos[0];
        sim.step(&posed, &IDENTITY, 1.0 / 120.0);
        let early = sim.pos[0] - start;
        for _ in 0..240 {
            sim.step(&posed, &IDENTITY, 1.0 / 120.0);
        }
        // The matrix above turns +x into +z at 90 degrees.
        let target = V3::from_array([pivot.x, 1.7, pivot.z + 0.05]);
        assert!((sim.pos[0] - target).length() < 0.02, "{:?}", sim.pos[0]);
        assert!(early.length() > 0.0 && early.length() < 0.02, "{early:?}");
    }

    #[test]
    fn a_body_that_moves_leaves_its_cloth_behind_for_a_moment() {
        let (file, skeleton) = cloth();
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bind(&file, &skeleton).unwrap());
        for _ in 0..60 {
            sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        }
        let before = sim.pos[0];
        // The body walks 5 cm along +x in one frame.
        let mut moved = IDENTITY;
        moved[3][0] = 0.05;
        sim.step(&rest, &moved, 1.0 / 60.0);
        let went = sim.pos[0].x - before.x;
        assert!(went > 0.0 && went < 0.05, "{went}");
        // In its own model frame the particle trails behind.
        let joint = sim.joint_places(&rest)[0];
        assert!(joint[3][0] < sim.cloth.bones[0].rest[0], "{:?}", joint[3]);
        for _ in 0..240 {
            sim.step(&rest, &moved, 1.0 / 120.0);
        }
        assert!(
            (sim.pos[0].x - (before.x + 0.05)).abs() < 0.01,
            "{:?}",
            sim.pos[0]
        );
    }

    #[test]
    fn a_particle_cannot_enter_the_head() {
        let (mut file, skeleton) = cloth();
        // 12 cm out from the head, outside its 9 cm capsule.
        file.bones[0].rest = [0.012, 0.16, 0.0];
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bind(&file, &skeleton).unwrap());
        sim.cloth.gravity = 0.0;
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        // Shove the particle into the head and let one step resolve it.
        sim.pos[0] = V3::new(0.02, 1.6, 0.0);
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        let head = V3::new(0.0, 1.6, 0.0);
        assert!((sim.pos[0] - head).length() >= 0.089, "{:?}", sim.pos[0]);
    }

    #[test]
    fn a_slow_frame_moves_as_far_as_several_fast_ones() {
        let (file, skeleton) = cloth();
        let rest = rest_world(&skeleton);
        let head = &rest[1];
        let pivot = V3::new(head[3][0], head[3][1], head[3][2]);
        // The head turns 90 degrees over 0.2 s, seen at 120 fps or at 20.
        let run = |frames: usize| {
            let dt = 0.2 / frames as f32;
            let mut sim = Sim::new(bind(&file, &skeleton).unwrap());
            sim.step(&rest, &IDENTITY, dt);
            for n in 1..=frames {
                let mut posed = rest.clone();
                posed[1] = turn_about_y(head, 90.0 * n as f32 / frames as f32, pivot);
                sim.step(&posed, &IDENTITY, dt);
            }
            sim.pos[0]
        };
        let fast = run(24);
        let slow = run(4);
        assert!((fast - slow).length() < 0.01, "{fast:?} {slow:?}");
    }

    #[test]
    fn head_anchored_cloth_is_detected_as_hair_with_tight_lag() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        assert!(
            bound.is_hair,
            "Head-anchored cloth should be detected as hair"
        );
        let sim = Sim::new(bound);
        assert!(sim.spring > 200.0);
        assert!(sim.max_lag <= 0.25);
    }

    #[test]
    fn hair_sags_less_at_rest_than_a_cape() {
        let (file, skeleton) = cloth();
        let rest = rest_world(&skeleton);
        let mut hair_sim = Sim::new(bind(&file, &skeleton).unwrap());
        let mut cape_cloth = bind(&file, &skeleton).unwrap();
        cape_cloth.is_hair = false;
        let mut cape_sim = Sim::new(cape_cloth);
        for _ in 0..60 {
            hair_sim.step(&rest, &IDENTITY, 1.0 / 60.0);
            cape_sim.step(&rest, &IDENTITY, 1.0 / 60.0);
        }
        let rest_y = hair_sim.cloth.bones[0].rest[1];
        let hair_sag = rest_y - hair_sim.pos[0].y;
        let cape_sag = rest_y - cape_sim.pos[0].y;
        assert!(
            hair_sag < cape_sag * 0.5,
            "hair sag {hair_sag} should be much smaller than cape sag {cape_sag}"
        );
    }
}
