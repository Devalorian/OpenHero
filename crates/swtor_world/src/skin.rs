//! A model's skin without a renderer: the body skeleton's joints a head's
//! vertices hang from, each joint's rest place, and the maths a renderer does.
//!
//! A SWTOR head carries no skeleton of its own. Its mesh names the bones it is
//! skinned to — `Chest2`, `Neck`, `Neck1`, `Head` and 29 `fc_*` bones on
//! `head_human_bmn_caucasian_a03` — and every one of them is a bone of the
//! body type's skeleton (`/resources/art/dynamic/spec/bmanew_skeleton.gr2`,
//! 140 bones), so a head hangs off the same skeleton its body does and FaceFX
//! has the bones it aims at. [verify] the same on a body type whose skeleton
//! is another file, and on a creature body, which the ship does not carry.
//!
//! The numbers are the files' own: positions and joints come out in metres, y
//! up (a file unit is 0.1 m), and each joint's inverse rest place is worked
//! out here rather than read from the file. At rest that skins to exactly the
//! vertices the file stores, which is the invariant a test holds.
//!
//! A model's vertices are stored half a turn about y from the skeleton. The
//! skeleton's left wrist is at x −0.40 m, and the vertices weighted to it
//! average x +0.40 m. The game's own inverse bind matrices hold that half
//! turn ([`gr2::HALF_TURN_Y`]), so this module puts it in too: a vertex is
//! turned into the skeleton's frame, carried by its joints, and turned back.
//! Without the turn, the rest pose still draws exactly, but any other pose
//! swings each vertex around the joint on the body's other side.

use std::collections::HashMap;

use fmt_swtor::gr2::{self, Mat4};
use fmt_swtor::math::{Quat, V3};

use crate::spawners::GR2_TO_METRES;

/// The identity place: what a joint whose rest matrix cannot be inverted gets.
const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// One model's vertices weighted to a skeleton's joints, ready to be drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    /// The model's vertices in metres, y up.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u16>,
    /// Up to four joints a vertex is weighted to, by index into `joints`.
    pub bones: Vec<[u16; 4]>,
    /// Their weights, summing to one for a vertex weighted at all.
    pub weights: Vec<[f32; 4]>,
    /// Every bone of the skeleton, in its own order, so a joint has one index
    /// whichever mesh names it.
    pub joints: Vec<String>,
    /// Each joint's rest place's inverse, in metres, y up.
    pub inverse_bind: Vec<Mat4>,
    /// Bones the meshes name that the skeleton does not have. Those weights
    /// are dropped, and the vertex's other bones share the whole of it.
    pub missing: Vec<String>,
}

impl Skin {
    /// The model's vertices.
    pub fn vertices(&self) -> usize {
        self.positions.len()
    }

    /// The joints any vertex is weighted to, by index: the rest are carried
    /// for the record, so that a joint's index never depends on the mesh.
    pub fn used(&self) -> Vec<usize> {
        let mut used: Vec<usize> = self
            .weights
            .iter()
            .zip(&self.bones)
            .flat_map(|(weights, bones)| {
                bones
                    .iter()
                    .zip(weights)
                    .filter(|(_, w)| **w > 0.0)
                    .map(|(b, _)| *b as usize)
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        used
    }
}

/// How many vertices name no bone at all: a head's should all be weighted.
pub fn unweighted(skin: &Skin) -> usize {
    skin.weights
        .iter()
        .filter(|weights| weights.iter().all(|w| *w == 0.0))
        .count()
}

/// `model`'s meshes skinned to `skeleton`: each vertex weighted to the
/// skeleton's bone of the name its own mesh gives it.
///
/// A vertex whose bone the skeleton lacks loses that weight and keeps the
/// rest; the bone's name is listed in [`Skin::missing`] rather than the vertex
/// being skinned to a different joint.
pub fn skin_of(model: &gr2::Model, skeleton: &gr2::Model) -> Skin {
    let place: HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    let mut skin = Skin {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
        bones: Vec::new(),
        weights: Vec::new(),
        joints: skeleton.skeleton.iter().map(|b| b.name.clone()).collect(),
        inverse_bind: inverse_bind_rest(skeleton),
        missing: Vec::new(),
    };
    for mesh in &model.meshes {
        let base = skin.positions.len() as u16;
        for v in &mesh.vertices {
            skin.positions.push(v.position.map(|x| x * GR2_TO_METRES));
            skin.normals.push(v.normal);
            skin.uvs.push(v.uv[0]);
            let mut bones = [0u16; 4];
            let mut weights = [0f32; 4];
            for (slot, (bone, weight)) in v.bones.iter().zip(v.weights).enumerate() {
                if weight <= 0.0 {
                    continue;
                }
                let Some(name) = mesh.bones.get(*bone as usize) else {
                    continue;
                };
                match place.get(name.as_str()) {
                    Some(&at) => {
                        bones[slot] = at as u16;
                        weights[slot] = weight;
                    }
                    None => {
                        if !skin.missing.contains(name) {
                            skin.missing.push(name.clone());
                        }
                    }
                }
            }
            let total: f32 = weights.iter().sum();
            if total > 0.0 {
                for w in &mut weights {
                    *w /= total;
                }
            }
            skin.bones.push(bones);
            skin.weights.push(weights);
        }
        skin.indices.extend(mesh.indices.iter().map(|i| i + base));
    }
    skin
}

/// Each bone's rest place under the skeleton's root, in metres, y up.
pub fn rest_world(skeleton: &gr2::Model) -> Vec<Mat4> {
    skeleton
        .world_transforms()
        .into_iter()
        .map(in_metres)
        .collect()
}

/// Each bone's rest place at `key`'s pose, in metres, y up: what a renderer
/// multiplies by [`Skin::inverse_bind`] to move a vertex.
pub fn pose_world(skeleton: &gr2::Model, key: &dyn Fn(&str) -> Option<(Quat, V3)>) -> Vec<Mat4> {
    skeleton.posed(key).into_iter().map(in_metres).collect()
}

/// Each bone's inverse bind matrix, in metres: the half turn that brings a
/// stored vertex into the skeleton's frame, then the inverse of the bone's
/// rest place. It is the matrix the file stores, worked out from the bones.
/// With [`rest_world`] it skins a model to exactly the vertices the file
/// stores.
pub fn inverse_bind_rest(skeleton: &gr2::Model) -> Vec<Mat4> {
    rest_world(skeleton)
        .iter()
        .map(|w| gr2::mul(&gr2::HALF_TURN_Y, &gr2::inverse(w).unwrap_or(IDENTITY)))
        .collect()
}

/// The matrix that carries a stored vertex with one joint, for row vectors:
/// the joint's inverse bind matrix, then its posed place, then the half turn
/// back into the model's own frame. At rest it is the identity.
pub fn joint_matrix(inverse_bind: &Mat4, world: &Mat4) -> Mat4 {
    gr2::mul(&gr2::mul(inverse_bind, world), &gr2::HALF_TURN_Y)
}

/// Where `skin`'s vertices go with `world` (one place a joint, in metres, from
/// [`rest_world`] or [`pose_world`]): the weighted places, the way a renderer
/// skins them. A vertex weighted to no joint stays where the file put it.
pub fn skinned(skin: &Skin, world: &[Mat4]) -> Vec<[f32; 3]> {
    let palette_len = world.len().min(skin.inverse_bind.len());
    let palette: Vec<Mat4> = (0..palette_len)
        .map(|j| joint_matrix(&skin.inverse_bind[j], &world[j]))
        .collect();
    let mut out = Vec::with_capacity(skin.positions.len());
    for (i, place) in skin.positions.iter().enumerate() {
        let point = [place[0], place[1], place[2], 1.0];
        let mut sum = [0f32; 3];
        let mut total = 0f32;
        for (slot, weight) in skin.weights[i].iter().enumerate() {
            if *weight <= 0.0 {
                continue;
            }
            let joint = skin.bones[i][slot] as usize;
            let Some(jm) = palette.get(joint) else {
                continue;
            };
            let moved = moved_by(jm, point);
            for k in 0..3 {
                sum[k] += weight * moved[k];
            }
            total += weight;
        }
        out.push(if total > 0.0 {
            sum.map(|x| x / total)
        } else {
            *place
        });
    }
    out
}

/// A file place in metres.
fn in_metres(mut m: Mat4) -> Mat4 {
    for x in m[3].iter_mut().take(3) {
        *x *= GR2_TO_METRES;
    }
    m
}

/// `v` through `m`, for row vectors.
fn moved_by(m: &Mat4, v: [f32; 4]) -> [f32; 3] {
    [0, 1, 2].map(|j| (0..4).map(|k| v[k] * m[k][j]).sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gr2::{Bone, Mesh, Model, Vertex};

    /// A skeleton of two bones: `root` at the origin and `child` one file
    /// unit up, its own place one unit above the root.
    fn skeleton() -> Model {
        let at = |y: f32| {
            let mut m = IDENTITY;
            m[3][1] = y;
            m
        };
        Model {
            kind: gr2::Kind::Skeleton,
            bounds: gr2::Bounds::default(),
            meshes: Vec::new(),
            materials: Vec::new(),
            skeleton: vec![
                Bone {
                    name: "root".into(),
                    parent: None,
                    local: at(0.0),
                    inverse_bind: at(0.0),
                },
                Bone {
                    name: "child".into(),
                    parent: Some(0),
                    local: at(1.0),
                    inverse_bind: at(-1.0),
                },
            ],
            attachments: Vec::new(),
        }
    }

    /// One quad at the origin, its four vertices weighted wholly to `bone`.
    fn model(bones: &[&str], bone: u8) -> Model {
        let vertex = |x: f32| Vertex {
            position: [x, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [[x, 0.0], [0.0; 2], [0.0; 2]],
            bones: [bone, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
            ..Vertex::default()
        };
        Model {
            kind: gr2::Kind::Model,
            bounds: gr2::Bounds::default(),
            meshes: vec![Mesh {
                name: "head".into(),
                vertex_size: 44,
                vertices: vec![vertex(0.0), vertex(1.0)],
                indices: vec![0, 1],
                pieces: Vec::new(),
                bones: bones.iter().map(|b| (*b).to_string()).collect(),
            }],
            materials: Vec::new(),
            skeleton: Vec::new(),
            attachments: Vec::new(),
        }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn a_rest_pose_draws_the_model_exactly_as_stored() {
        let skeleton = skeleton();
        let model = model(&["child"], 0);
        let skin = skin_of(&model, &skeleton);
        assert_eq!(skin.joints, ["root", "child"]);
        assert_eq!(skin.vertices(), 2);
        assert_eq!(skin.used(), [1], "every vertex hangs from `child`");
        assert_eq!(unweighted(&skin), 0);
        assert!(skin.missing.is_empty());
        // The file's unit is 0.1 m, so a vertex at x 1 is drawn at 10 m.
        assert_eq!(skin.positions[1], [10.0, 0.0, 0.0]);
        let drawn = skinned(&skin, &rest_world(&skeleton));
        for (drawn, stored) in drawn.iter().zip(&skin.positions) {
            assert!(close(*drawn, *stored), "{drawn:?} is not {stored:?}");
        }
    }

    #[test]
    fn a_pose_moves_the_vertices_its_bone_carries() {
        let skeleton = skeleton();
        let skin = skin_of(&model(&["child"], 0), &skeleton);
        let raised = pose_world(&skeleton, &|name| {
            (name == "child").then(|| (Quat::IDENTITY, V3::new(0.0, 2.0, 0.0)))
        });
        let drawn = skinned(&skin, &raised);
        // The child rests one unit up and is posed two units up: one unit of
        // the file's, a metre of ours, along y.
        for (drawn, stored) in drawn.iter().zip(&skin.positions) {
            assert!(close(*drawn, [stored[0], stored[1] + 10.0, stored[2]]));
        }
    }

    /// A skeleton whose `child` sits one file unit along +x, and a model
    /// stored the way the game stores one: half a turn about y from the
    /// skeleton, so a vertex at the child is stored at x −1.
    fn sideways() -> (Model, Model) {
        let mut skeleton = skeleton();
        skeleton.skeleton[1].local = {
            let mut m = IDENTITY;
            m[3][0] = 1.0;
            m
        };
        let mut model = model(&["child"], 0);
        model.meshes[0].vertices[0].position = [-1.0, 0.0, 0.0];
        model.meshes[0].vertices[1].position = [-2.0, 0.0, 0.0];
        (skeleton, model)
    }

    #[test]
    fn a_turned_joint_turns_its_vertices_about_itself() {
        let (skeleton, model) = sideways();
        let skin = skin_of(&model, &skeleton);
        let rest = skinned(&skin, &rest_world(&skeleton));
        for (drawn, stored) in rest.iter().zip(&skin.positions) {
            assert!(close(*drawn, *stored), "{drawn:?} is not {stored:?}");
        }
        // A quarter turn about z at the child: in the skeleton's frame the
        // vertex one unit beyond it swings from +x to +y, and the vertex on
        // the joint stays put. Stored half a turn about y, that is x −1, y +1.
        let turned = pose_world(&skeleton, &|name| {
            (name == "child")
                .then(|| (Quat::from_axis_degrees(V3::Z, 90.0), V3::new(1.0, 0.0, 0.0)))
        });
        let drawn = skinned(&skin, &turned);
        assert!(close(drawn[0], [-10.0, 0.0, 0.0]), "{:?}", drawn[0]);
        assert!(close(drawn[1], [-10.0, 10.0, 0.0]), "{:?}", drawn[1]);
    }

    #[test]
    fn the_worked_out_inverse_bind_is_the_one_the_file_stores() {
        // The game stores inverse(rest · half turn); in file units that is
        // what this module works out in metres.
        let (skeleton, _) = sideways();
        let worked = inverse_bind_rest(&skeleton);
        let stored = gr2::inverse(&gr2::mul(
            &skeleton.world_transforms()[1],
            &gr2::HALF_TURN_Y,
        ))
        .unwrap();
        for (row, (w, s)) in worked[1].iter().zip(stored).enumerate() {
            for k in 0..3 {
                let s = if row == 3 { s[k] * GR2_TO_METRES } else { s[k] };
                assert!((w[k] - s).abs() < 1e-5, "row {row}: {w:?} vs {s:?}");
            }
        }
    }

    #[test]
    fn a_bone_the_skeleton_lacks_is_named_and_its_weight_dropped() {
        let skin = skin_of(&model(&["gone"], 0), &skeleton());
        assert_eq!(skin.missing, ["gone"]);
        assert_eq!(skin.used(), Vec::<usize>::new());
        assert_eq!(unweighted(&skin), 2);
        // Nothing is skinned to a joint it does not have: the vertex stays.
        let drawn = skinned(&skin, &rest_world(&skeleton()));
        assert!(close(drawn[0], skin.positions[0]));
    }

    #[test]
    fn two_bones_share_a_vertex_by_their_own_weights() {
        let skeleton = skeleton();
        let mut model = model(&["root", "child"], 0);
        model.meshes[0].vertices[0].bones = [0, 1, 0, 0];
        model.meshes[0].vertices[0].weights = [0.25, 0.75, 0.0, 0.0];
        let skin = skin_of(&model, &skeleton);
        assert_eq!(skin.weights[0], [0.25, 0.75, 0.0, 0.0]);
        assert_eq!(skin.used(), [0, 1]);
        let drawn = skinned(&skin, &rest_world(&skeleton));
        assert!(close(drawn[0], skin.positions[0]));
    }
}
