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
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    /// The distance the two particles keep, in metres.
    pub rest: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cloth {
    pub bones: Vec<Bone>,
    pub links: Vec<Link>,
    /// How hard the cloth is pulled down, in m/s².
    pub gravity: f32,
    /// The file's drag number, kept as it is.
    pub drag: f32,
}

/// A point under a row-vector matrix, in metres.
fn point(m: &Mat4, p: [f32; 3]) -> V3 {
    V3::new(
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    )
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
        });
    }

    let mut links: Vec<Link> = Vec::new();
    for strand in &file.strands {
        if strand.root == strand.tip || strand.root >= bones.len() || strand.tip >= bones.len() {
            continue;
        }
        links.push(Link {
            a: strand.root,
            b: strand.tip,
            rest: strand.rest_length * GR2_TO_METRES,
        });
    }
    // Strands only tie a root to its tip; a skirt carries none at all. The
    // particles that sit nearest each other at rest are its own neighbours,
    // and holding them at their rest distance keeps the sheet's shape.
    for i in 0..bones.len() {
        let mut near: Vec<(f32, usize)> = (0..bones.len())
            .filter(|&j| j != i)
            .map(|j| {
                let d = V3::from_array(bones[j].rest) - V3::from_array(bones[i].rest);
                (d.length(), j)
            })
            .filter(|(d, _)| *d <= 0.30)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (d, j) in near.into_iter().take(3) {
            let joined = links
                .iter()
                .any(|l| (l.a == i && l.b == j) || (l.a == j && l.b == i));
            if !joined && j > i {
                links.push(Link {
                    a: i,
                    b: j,
                    rest: d,
                });
            }
        }
    }

    Ok(Cloth {
        bones,
        links,
        gravity: V3::from_array(file.gravity).length(),
        drag: file.drag,
    })
}

/// One cloth being stepped: where each particle is, and where it was.
#[derive(Debug, Clone, PartialEq)]
pub struct Sim {
    pub cloth: Cloth,
    /// Each particle's place now, in metres.
    pub pos: Vec<V3>,
    prev: Vec<V3>,
    /// How hard a particle is pulled to its parent's place, per s².
    pub spring: f32,
    /// How quickly a particle's own motion dies away, per second.
    pub damping: f32,
    /// Constraint passes each step.
    pub passes: usize,
}

impl Sim {
    pub fn new(cloth: Cloth) -> Sim {
        let pos: Vec<V3> = cloth.bones.iter().map(|b| V3::from_array(b.rest)).collect();
        Sim {
            prev: pos.clone(),
            pos,
            cloth,
            // A cape's or a hair's most of a metre from its parent comes back
            // to its place in about half a second, with one small overshoot:
            // a natural turn of about 14 rad/s and a little under critical
            // damping. The game's own numbers are not in the install.
            spring: 200.0,
            damping: 20.0,
            passes: 4,
        }
    }

    /// The joint matrix for a hair or skirt bone under `posed`, in the
    /// model's own frame: the particle's place with the turn its parent bone
    /// gives, which a renderer multiplies by the inverse of the particle's
    /// rest place. At rest this is the rest place and no turn.
    pub fn joint_places(&self, posed: &[Mat4]) -> Vec<Mat4> {
        self.cloth
            .bones
            .iter()
            .zip(&self.pos)
            .map(|(bone, at)| {
                let mut joint = gr2::mul(&posed[bone.parent], &bone.parent_inverse);
                joint[3] = [at.x, at.y, at.z, 1.0];
                joint
            })
            .collect()
    }

    /// Where every particle's parent puts it, under this pose.
    pub fn targets(&self, posed: &[Mat4]) -> Vec<V3> {
        self.cloth
            .bones
            .iter()
            .map(|b| point(&posed[b.parent], b.local))
            .collect()
    }

    /// Advances `seconds` of simulation under `posed`, a skeleton's bone
    /// places in metres (see [`crate::skin::pose_world`]).
    pub fn step(&mut self, posed: &[Mat4], seconds: f32) {
        let dt = seconds.clamp(0.0, 1.0 / 30.0);
        if dt <= 0.0 || self.pos.is_empty() {
            return;
        }
        let targets = self.targets(posed);
        // Damping is per second, so a slow frame loses as much motion as the
        // several fast ones it stands in for.
        let keep = (-self.damping * dt).exp();
        let fall = V3::new(0.0, -self.cloth.gravity, 0.0);
        for i in 0..self.pos.len() {
            let p = self.pos[i];
            let velocity = (p - self.prev[i]) * keep;
            self.prev[i] = p;
            let pull = (targets[i] - p) * self.spring + fall;
            self.pos[i] = p + velocity + pull * (dt * dt);
        }
        for _ in 0..self.passes {
            for link in self.cloth.links.clone() {
                let delta = self.pos[link.b] - self.pos[link.a];
                let length = delta.length();
                if length < 1e-5 {
                    continue;
                }
                let fix = delta * ((length - link.rest) / length * 0.5);
                self.pos[link.a] = self.pos[link.a] + fix;
                self.pos[link.b] = self.pos[link.b] - fix;
            }
        }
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
            sim.step(&rest, 1.0 / 120.0);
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
        sim.step(&rest, 1.0 / 120.0);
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
        let places = sim.joint_places(&posed);
        assert!((places[0][0][2] - 1.0).abs() < 1e-3, "{:?}", places[0][0]);
        assert!(places[0][0][0].abs() < 1e-3, "{:?}", places[0][0]);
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
        // One step: the particle has not arrived yet.
        let start = sim.pos[0];
        sim.step(&posed, 1.0 / 120.0);
        let early = sim.pos[0] - start;
        for _ in 0..240 {
            sim.step(&posed, 1.0 / 120.0);
        }
        // The matrix above turns +x into +z at 90 degrees.
        let target = V3::from_array([pivot.x, 1.7, pivot.z + 0.05]);
        assert!((sim.pos[0] - target).length() < 0.02, "{:?}", sim.pos[0]);
        assert!(early.length() > 0.0 && early.length() < 0.02, "{early:?}");
    }
}
