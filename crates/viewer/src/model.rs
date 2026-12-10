//! Game models into Bevy meshes, read from the player's own install when
//! the viewer runs. Nothing from the game is stored or shipped.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::math::{Quat, Vec3};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use bevy::transform::components::Transform;
use fmt_swtor::gr2;
use fmt_swtor::jba::Jba;
use swtor_world::occlusion::Box3;

pub use swtor_world::areas::{Placed, PlacedPart, area_models, placed_parts};
pub use swtor_world::models::part_bounds;
pub use swtor_world::models::{match_bones, winds_counter_clockwise};
pub use swtor_world::spawners::{
    EncounterSlot, GR2_TO_METRES, Spawner, SpawnerKind, area_spawners,
};

/// One Bevy mesh of a `.gr2` mesh's faces, in metres and wound for Bevy.
fn bevy_mesh(m: &gr2::Mesh, indices: Vec<u16>, counter_clockwise: bool) -> Mesh {
    let positions: Vec<[f32; 3]> = m
        .vertices
        .iter()
        .map(|v| v.position.map(|x| x * GR2_TO_METRES))
        .collect();
    let normals: Vec<[f32; 3]> = m.vertices.iter().map(|v| v.normal).collect();
    let uvs: Vec<[f32; 2]> = m.vertices.iter().map(|v| v.uv[0]).collect();
    let mut indices = indices;
    if !counter_clockwise {
        for t in indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    if m.vertex_size >= 24 {
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        // A second set where the model has its own: an effect's moving
        // layer tiles on it (`animated_uv`).
        let second = m
            .vertices
            .iter()
            .any(|v| v.uv[1] != v.uv[0] && v.uv[1] != [0.0, 0.0]);
        if second {
            let uvs: Vec<[f32; 2]> = m.vertices.iter().map(|v| v.uv[1]).collect();
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uvs);
        }
        let third = m
            .vertices
            .iter()
            .any(|v| v.uv[2] != v.uv[0] && v.uv[2] != [0.0, 0.0]);
        if third {
            let uvs: Vec<[f32; 2]> = m.vertices.iter().map(|v| v.uv[2]).collect();
            mesh.insert_attribute(crate::animated_uv::ATTRIBUTE_UV_2, uvs);
        }
    }
    mesh.insert_indices(Indices::U16(indices));
    if m.vertex_size < 24 {
        // Bevy computes flat normals only on unshared vertices.
        mesh.duplicate_vertices();
        mesh.compute_flat_normals();
    } else {
        // Generate MikkTSpace tangents so Bevy's PBR shader samples normal
        // maps on every prop and character mesh.
        let _ = mesh.generate_tangents();
    }
    mesh
}

/// One part of a model ready to draw: its name, the material the model
/// names for it, and its mesh.
pub struct ModelMesh {
    pub name: String,
    /// The material's name as the `.gr2` writes it; `None` where the mesh's
    /// piece names no material.
    pub material: Option<String>,
    /// The part's own box in model space, in metres: what a placement's
    /// occlusion test and its box as an occluder are built from.
    pub bounds: Box3,
    pub mesh: Mesh,
    /// (level, coarsest level) when the model stores levels of detail as
    /// separate meshes (`swtor_world::models::lod_levels`).
    pub lod: Option<(u32, u32)>,
}

/// Every face of every mesh, split by the material its piece uses, in
/// metres and wound for Bevy. A model whose parts use different materials
/// is drawn as one mesh per material, which is how the game draws it.
/// Meshes with no triangles, and the invisible collision shells, are left
/// out (see `swtor_world::models::drawn`, which `placed_parts` asks too).
pub fn submeshes(model: &gr2::Model) -> Vec<ModelMesh> {
    let mut out = Vec::new();
    let lods = swtor_world::models::lod_levels(model);
    for (mi, m) in model.meshes.iter().enumerate() {
        if !swtor_world::models::drawn(m) {
            continue;
        }
        for (i, part) in m.submeshes().into_iter().enumerate() {
            if part.indices.is_empty() {
                continue;
            }
            let counter_clockwise = swtor_world::models::winds(m, &part.indices);
            out.push(ModelMesh {
                name: if i == 0 {
                    m.name.clone()
                } else {
                    format!("{}.{i}", m.name)
                },
                material: part
                    .material
                    .and_then(|at| model.materials.get(at as usize))
                    .cloned(),
                bounds: part_bounds(m, &part.indices),
                mesh: bevy_mesh(m, part.indices, counter_clockwise),
                lod: lods[mi],
            });
        }
    }
    out
}

/// One Bevy mesh per material of a model, named, for callers that draw it
/// with a stand-in material (the model stand, a resolved head).
pub fn meshes(model: &gr2::Model) -> Vec<(String, Mesh)> {
    submeshes(model)
        .into_iter()
        .map(|part| (part.name, part.mesh))
        .collect()
}

/// A checker pattern, `cells` squares a side: drawn on a model, stretched or
/// broken squares show bad texture coordinates at a glance.
pub fn checker(size: u32, cells: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let on = ((x * cells / size) + (y * cells / size)).is_multiple_of(2);
            out.extend(if on {
                [230, 230, 225, 255]
            } else {
                [70, 90, 140, 255]
            });
        }
    }
    out
}

/// Every joint's rest place, in Bevy's space (metres, y up): where a look
/// assembled from parts is drawn until it is skinned.
pub fn rest_joints(skeleton: &gr2::Model) -> Vec<Vec3> {
    swtor_world::models::rest_joints(skeleton)
        .into_iter()
        .map(Vec3::from)
        .collect()
}

/// Every joint's place at `seconds` into the clip, in Bevy's space
/// (metres, y up). The skeleton is y up already, in units of 10 m.
pub fn mannequin_joints(
    skeleton: &gr2::Model,
    clip: &fmt_swtor::jba::Jba,
    clip_bone: &[Option<usize>],
    seconds: f32,
) -> Vec<Vec3> {
    swtor_world::models::mannequin_joints(skeleton, clip, clip_bone, seconds)
        .into_iter()
        .map(Vec3::from)
        .collect()
}

/// One drawn mesh of a model weighted to a skeleton: the mesh Bevy draws and
/// the weights that put each of its vertices where a clip says.
pub struct SkinnedPart {
    /// The mesh's own name, as the file writes it.
    pub name: String,
    /// The model's material group the faces belong to, where the mesh's
    /// piece names one. A head's eyeballs are the `defaultMirror` group, and
    /// drawing them with the skin's material paints them over.
    pub group: Option<u32>,
    pub mesh: Mesh,
    pub skin: Skin,
}

/// A model's vertices weighted to a skeleton's joints, in metres, y up. At
/// rest it skins to exactly the vertices the file stores, which is what
/// [`posed_from_world`] is checked against.
#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    /// Up to four skeleton joints a vertex hangs from, by skeleton index.
    pub bones: Vec<[u16; 4]>,
    /// Those joints' weights, summing to one for a vertex weighted at all.
    pub weights: Vec<[f32; 4]>,
    /// Where the file puts each vertex, in metres.
    pub rest: Vec<[f32; 3]>,
    /// The file's normals, turned with the joints when the skin is posed.
    pub normals: Vec<[f32; 3]>,
    /// Each joint's rest place's inverse, in metres.
    inverse_bind: Vec<gr2::Mat4>,
}

impl Skin {
    /// The vertices this skin poses.
    pub fn vertices(&self) -> usize {
        self.rest.len()
    }
}

/// The identity place, for a joint whose rest place cannot be inverted.
#[cfg(test)]
const IDENTITY: gr2::Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Each joint's rest place under the skeleton's root, in metres, y up.
#[cfg(test)]
fn rest_places(skeleton: &gr2::Model) -> Vec<gr2::Mat4> {
    skeleton
        .world_transforms()
        .into_iter()
        .map(in_metres)
        .collect()
}

/// A file place in metres.
fn in_metres(mut m: gr2::Mat4) -> gr2::Mat4 {
    for x in m[3].iter_mut().take(3) {
        *x *= GR2_TO_METRES;
    }
    m
}

/// Every drawn mesh of `model` whose vertices hang from `skeleton`, weighted
/// to it. A mesh no vertex of which is weighted is left out, so the caller
/// draws it as the file has it.
pub fn skinned(model: &gr2::Model, skeleton: &gr2::Model) -> Vec<SkinnedPart> {
    skinned_with(model, skeleton, &HashMap::new())
}

/// [`skinned`], with cloth bones a `.clo` defines: `extra` maps a bone name
/// to the joint it was given after the skeleton's own bones. A hair or skirt
/// weighs its vertices to `newtonparticle*` bones the skeleton does not have,
/// and `viewer::model::skinned` used to drop those weights.
pub fn skinned_with(
    model: &gr2::Model,
    skeleton: &gr2::Model,
    extra: &HashMap<String, usize>,
) -> Vec<SkinnedPart> {
    let place: HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .enumerate()
        .map(|(i, bone)| (bone.name.as_str(), i))
        .collect();
    // The model is stored half a turn from the skeleton, and the shared
    // inverse bind matrices carry that turn (see `swtor_world::skin`).
    let inverse_bind = swtor_world::skin::inverse_bind_rest(skeleton);
    let mut out = Vec::new();
    for m in &model.meshes {
        if !swtor_world::models::drawn(m) || m.indices.is_empty() {
            continue;
        }
        let mut skin = Skin {
            bones: Vec::with_capacity(m.vertices.len()),
            weights: Vec::with_capacity(m.vertices.len()),
            rest: Vec::with_capacity(m.vertices.len()),
            normals: Vec::with_capacity(m.vertices.len()),
            inverse_bind: inverse_bind.clone(),
        };
        let mut weighted = false;
        let mut weighted_at: Vec<usize> = Vec::new();
        for v in &m.vertices {
            let mut bones = [0u16; 4];
            let mut weights = [0f32; 4];
            for (slot, (bone, weight)) in v.bones.iter().zip(v.weights).enumerate() {
                if weight <= 0.0 {
                    continue;
                }
                let Some(name) = m.bones.get(*bone as usize) else {
                    continue;
                };
                // A bone the skeleton does not have is dropped, and the
                // vertex's other bones share the whole of it.
                let Some(&at) = place
                    .get(name.as_str())
                    .or_else(|| extra.get(name.as_str()))
                else {
                    continue;
                };
                bones[slot] = at as u16;
                weights[slot] = weight;
            }
            let total: f32 = weights.iter().sum();
            if total > 0.0 {
                for w in &mut weights {
                    *w /= total;
                }
                weighted = true;
                weighted_at.push(skin.bones.len());
            }
            skin.bones.push(bones);
            skin.weights.push(weights);
            skin.rest.push(v.position.map(|x| x * GR2_TO_METRES));
            skin.normals.push(v.normal);
        }
        // A vertex the file weights to no bone would hang from the
        // skeleton's root, which holds it still while the rest of the piece
        // moves: a hair mesh can have a third of its strands written that
        // way, and they part from the head as it turns. It takes the joints
        // of the nearest weighted vertex instead.
        if !weighted_at.is_empty() {
            for i in 0..skin.bones.len() {
                if skin.weights[i].iter().sum::<f32>() > 0.0 {
                    continue;
                }
                let at = Vec3::from_array(skin.rest[i]);
                let mut near = weighted_at[0];
                let mut best = f32::INFINITY;
                for &j in &weighted_at {
                    let d = (Vec3::from_array(skin.rest[j]) - at).length_squared();
                    if d < best {
                        best = d;
                        near = j;
                    }
                }
                skin.bones[i] = skin.bones[near];
                skin.weights[i] = skin.weights[near];
            }
        }
        if !weighted {
            continue;
        }
        // The joints and weights go on the mesh too, so the GPU can skin it
        // with Bevy's own skinning. A vertex weighted to nothing hangs from
        // joint 0, the skeleton's root, which no clip moves away from rest.
        let mut joints: Vec<[u16; 4]> = Vec::with_capacity(skin.bones.len());
        let mut weights: Vec<[f32; 4]> = Vec::with_capacity(skin.weights.len());
        for (bones, w) in skin.bones.iter().zip(&skin.weights) {
            if w.iter().sum::<f32>() > 0.0 {
                joints.push(*bones);
                weights.push(*w);
            } else {
                joints.push([0; 4]);
                weights.push([1.0, 0.0, 0.0, 0.0]);
            }
        }
        // A model's groups draw with different materials: a head's second
        // group is its eyeballs. Each run of faces is its own mesh, so the
        // caller can give each the material its index swaps in.
        for sub in m.submeshes() {
            if sub.indices.is_empty() {
                continue;
            }
            let counter_clockwise = swtor_world::models::winds(m, &sub.indices);
            let mut mesh = bevy_mesh(m, sub.indices, counter_clockwise)
                .with_inserted_attribute(
                    Mesh::ATTRIBUTE_JOINT_INDEX,
                    bevy::mesh::VertexAttributeValues::Uint16x4(joints.clone()),
                )
                .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights.clone());
            // Each joint's share of the mesh, so the piece's culling box can
            // follow its joints wherever a clip takes them (a cutscene's
            // actor walked or turned away from where it was placed).
            if let Err(error) = mesh.generate_skinned_mesh_bounds() {
                bevy::log::warn!("{}: no skinned bounds ({error:?})", m.name);
            }
            out.push(SkinnedPart {
                name: m.name.clone(),
                group: sub.material,
                mesh,
                skin: skin.clone(),
            });
        }
    }
    out
}

/// Each joint's place at `seconds` into `clip`, in metres, y up: what
/// [`posed_from_world`] moves a skin's vertices by.
pub fn pose_world(
    skeleton: &gr2::Model,
    clip: &Jba,
    clip_bone: &[Option<usize>],
    seconds: f32,
) -> Vec<gr2::Mat4> {
    let pose = clip.skeleton_pose_at(seconds);
    let index: HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .zip(clip_bone)
        .filter_map(|(bone, clip)| Some((bone.name.as_str(), (*clip)?)))
        .collect();
    skeleton
        .posed(&|name: &str| index.get(name).map(|&i| pose[i]))
        .into_iter()
        .map(in_metres)
        .collect()
}

/// Each joint's inverse bind matrix for Bevy's skinning: the same matrices
/// [`swtor_world::skin::inverse_bind_rest`] works out, half turn included,
/// written for column vectors.
pub fn inverse_bindposes(skeleton: &gr2::Model) -> Vec<bevy::math::Mat4> {
    inverse_bindposes_with(skeleton, &[])
}

/// [`inverse_bindposes`], then one matrix per cloth joint from the `.clo`
/// asset's `root_to_bone` inverse bind transforms (in metres).
pub fn inverse_bindposes_with(
    skeleton: &gr2::Model,
    cloth_inverse_binds: &[gr2::Mat4],
) -> Vec<bevy::math::Mat4> {
    let mut out: Vec<bevy::math::Mat4> = swtor_world::skin::inverse_bind_rest(skeleton)
        .iter()
        .map(bevy::math::Mat4::from_cols_array_2d)
        .collect();
    for inv in cloth_inverse_binds {
        out.push(bevy::math::Mat4::from_cols_array_2d(inv));
    }
    out
}

/// A cloth joint's transform from [`swtor_world::cloth::ClothInstance::joint_matrices_metres`].
/// The matrix already carries the model-space half turn, matching [`joint_transforms`].
pub fn cloth_joint_transform(place: &gr2::Mat4) -> Transform {
    Transform::from_matrix(bevy::math::Mat4::from_cols_array_2d(place))
}

/// Each joint's transform under the body's root for Bevy's skinning, from
/// [`pose_world`]'s places. A joint carries its posed place followed by the
/// half turn back into the model's own frame, so that with
/// [`inverse_bindposes`] a vertex moves exactly as
/// [`swtor_world::skin::joint_matrix`] moves it.
pub fn joint_transforms(world: &[gr2::Mat4]) -> Vec<Transform> {
    world
        .iter()
        .map(|place| {
            let turned = gr2::mul(place, &gr2::HALF_TURN_Y);
            Transform::from_matrix(bevy::math::Mat4::from_cols_array_2d(&turned))
        })
        .collect()
}

/// One bone's local-space rotation and translation in SWTOR's skeleton frame
/// (before `GR2_TO_METRES` scaling and parent multiplication).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalBone {
    pub rotation: Quat,
    pub translation: Vec3,
}

impl LocalBone {
    /// Decomposes a row-vector `gr2::Mat4` local bone matrix into rotation and
    /// translation.
    pub fn from_gr2_matrix(m: &gr2::Mat4) -> Self {
        let mat = bevy::math::Mat4::from_cols_array_2d(m);
        let (_, rotation, translation) = mat.to_scale_rotation_translation();
        let rotation = if rotation.is_finite() && rotation.length_squared() > 1e-6 {
            rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        Self {
            rotation,
            translation,
        }
    }

    /// Rebuilds the row-vector `gr2::Mat4` local bone matrix from rotation and
    /// translation.
    pub fn to_gr2_matrix(self) -> gr2::Mat4 {
        let q = if self.rotation.is_finite() && self.rotation.length_squared() > 1e-6 {
            self.rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        bevy::math::Mat4::from_rotation_translation(q, self.translation).to_cols_array_2d()
    }
}

/// Samples a `.jba` clip into one local-space [`LocalBone`] per joint in
/// `skeleton`. Any bone not keyed by the clip keeps its rest local matrix from
/// `skeleton`.
pub fn sample_local(
    skeleton: &gr2::Model,
    clip: &Jba,
    clip_bone: &[Option<usize>],
    seconds: f32,
) -> Vec<LocalBone> {
    let pose = clip.skeleton_pose_at(seconds);
    skeleton
        .skeleton
        .iter()
        .enumerate()
        .map(|(i, bone)| match clip_bone.get(i).copied().flatten() {
            Some(clip_idx) => {
                let (q, t) = pose[clip_idx];
                LocalBone {
                    rotation: Quat::from_xyzw(q.x, q.y, q.z, q.w),
                    translation: Vec3::new(t.x, t.y, t.z),
                }
            }
            None => LocalBone::from_gr2_matrix(&bone.local),
        })
        .collect()
}

/// Overwrites `fc_*` facial bones in `local` with FaceFX keys in skeleton
/// space, leaving head and neck bones on the body's own blended pose.
pub fn apply_face_local(
    skeleton: &gr2::Model,
    local: &mut [LocalBone],
    face: &[fmt_swtor::facefx::SkeletonKey],
) {
    apply_face_local_weighted(skeleton, local, face, 1.0);
}

/// How fast a line's face fades in over the body's own face, per second:
/// a quarter of a second from none to whole (docs/CUTSCENE-SPEC.md).
pub const FACE_FADE_IN_PER_SECOND: f32 = 4.0;

/// [`apply_face_local`] at `weight`: each `fc_*` bone the face names turns
/// from the clip's turn toward the face's by the shortest arc, and moves
/// from the clip's place toward the face's, so a line's face fades in
/// rather than snapping over the clip.
pub fn apply_face_local_weighted(
    skeleton: &gr2::Model,
    local: &mut [LocalBone],
    face: &[fmt_swtor::facefx::SkeletonKey],
    weight: f32,
) {
    let w = weight.clamp(0.0, 1.0);
    if face.is_empty() || w <= 0.0 {
        return;
    }
    let faced: HashMap<&str, &fmt_swtor::facefx::SkeletonKey> = face
        .iter()
        .filter(|key| key.name.starts_with("fc_"))
        .map(|key| (key.name.as_str(), key))
        .collect();
    for (bone, out) in skeleton.skeleton.iter().zip(local.iter_mut()) {
        if let Some(key) = faced.get(bone.name.as_str()) {
            let turn = Quat::from_xyzw(key.turn.x, key.turn.y, key.turn.z, key.turn.w);
            let place = Vec3::new(key.place.x, key.place.y, key.place.z);
            if w >= 1.0 {
                out.rotation = turn;
                out.translation = place;
            } else {
                // `slerp` takes the shorter way round.
                out.rotation = out.rotation.slerp(turn, w).normalize();
                out.translation = out.translation.lerp(place, w);
            }
        }
    }
}

/// Runs forward kinematics over `local` (one [`LocalBone`] per joint in
/// `skeleton`) and returns clip-frame world matrices in metres.
pub fn world_from_local(skeleton: &gr2::Model, local: &[LocalBone]) -> Vec<gr2::Mat4> {
    let mut out: Vec<gr2::Mat4> = Vec::with_capacity(skeleton.skeleton.len());
    for (i, bone) in skeleton.skeleton.iter().enumerate() {
        let local_mat = local.get(i).map_or(bone.local, |b| b.to_gr2_matrix());
        let world = match bone.parent.and_then(|p| out.get(p as usize)) {
            Some(parent) => gr2::mul(&local_mat, parent),
            None => local_mat,
        };
        out.push(world);
    }
    out.into_iter().map(in_metres).collect()
}

/// [`pose_world`] with a face laid over the clip: each `fc_*` bone the face
/// names takes the face's place and turn instead of the clip's. The face's
/// keys are in the skeleton's own space already
/// ([`fmt_swtor::facefx::skeleton_keys`]). The head and neck keep the clip's
/// motion, because the face's turns for them are whole turns that would
/// undo it.
pub fn pose_world_with_face(
    skeleton: &gr2::Model,
    clip: &Jba,
    clip_bone: &[Option<usize>],
    seconds: f32,
    face: &[fmt_swtor::facefx::SkeletonKey],
) -> Vec<gr2::Mat4> {
    let pose = clip.skeleton_pose_at(seconds);
    let index: HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .zip(clip_bone)
        .filter_map(|(bone, clip)| Some((bone.name.as_str(), (*clip)?)))
        .collect();
    let faced: HashMap<&str, &fmt_swtor::facefx::SkeletonKey> = face
        .iter()
        .filter(|key| key.name.starts_with("fc_"))
        .map(|key| (key.name.as_str(), key))
        .collect();
    skeleton
        .posed(&|name: &str| match faced.get(name) {
            Some(key) => Some((key.turn, key.place)),
            None => index.get(name).map(|&i| pose[i]),
        })
        .into_iter()
        .map(in_metres)
        .collect()
}

/// Where a skin's vertices and normals go with `world`, one place a joint, in
/// metres and y up: the weighted places, the way a renderer skins them.
pub fn posed_from_world(skin: &Skin, world: &[gr2::Mat4]) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let mut positions = Vec::with_capacity(skin.rest.len());
    let mut normals = Vec::with_capacity(skin.rest.len());
    for i in 0..skin.rest.len() {
        let mut blended: gr2::Mat4 = [[0.0; 4]; 4];
        let mut total = 0.0;
        for (slot, weight) in skin.weights[i].iter().enumerate() {
            if *weight <= 0.0 {
                continue;
            }
            let joint = skin.bones[i][slot] as usize;
            let (Some(place), Some(inverse)) = (world.get(joint), skin.inverse_bind.get(joint))
            else {
                continue;
            };
            let moved = swtor_world::skin::joint_matrix(inverse, place);
            for (row, out) in blended.iter_mut().enumerate() {
                for (cell, value) in out.iter_mut().enumerate() {
                    *value += weight * moved[row][cell];
                }
            }
            total += weight;
        }
        let rest = skin.rest[i];
        if total <= 0.0 {
            positions.push(rest);
            normals.push(skin.normals[i]);
            continue;
        }
        // The weights were made to sum to one over the joints that were
        // found; the rest of the skeleton's own place leaves the vertex as
        // the file has it.
        let place = blended.map(|row| row.map(|x| x / total));
        positions.push(moved_by(&place, [rest[0], rest[1], rest[2], 1.0]));
        let n = skin.normals[i];
        let turned = [0, 1, 2].map(|j| (0..3).map(|k| n[k] * place[k][j]).sum::<f32>());
        let length = turned.iter().map(|x| x * x).sum::<f32>().sqrt();
        normals.push(if length > 1e-6 {
            turned.map(|x| x / length)
        } else {
            n
        });
    }
    (positions, normals)
}

/// `v` through `m`, for row vectors.
fn moved_by(m: &gr2::Mat4, v: [f32; 4]) -> [f32; 3] {
    [0, 1, 2].map(|j| (0..4).map(|k| v[k] * m[k][j]).sum())
}

/// An instance's rotation property as a turn. The three numbers are
/// degrees. On the Jedi Knight's ship, upright furniture turns only by the
/// second (0, ±90, 180), so it is yaw about the vertical (y); the first is
/// read as pitch about x and the third as roll about z, applied yaw, then
/// pitch, then roll. [verify] the direction of positive yaw, and the order
/// when more than one is non-zero (none on that ship).
pub fn placement_rotation(r: [f32; 3]) -> Quat {
    bevy_turn(swtor_world::spawners::placement_turn(r))
}

/// A turn from the world crate's math into Bevy's.
pub fn bevy_turn(q: fmt_swtor::math::Quat) -> Quat {
    let [x, y, z, w] = q.to_xyzw();
    Quat::from_xyzw(x, y, z, w)
}

/// Turns a `+Z`-facing character model to face the spawner's `-Z` forward axis.
pub fn npc_spawn_rotation(q: fmt_swtor::math::Quat) -> Quat {
    bevy_turn(q) * Quat::from_rotation_y(std::f32::consts::PI)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gr2::{Mesh as GMesh, Piece, Vertex};

    fn quad(indices: Vec<u16>) -> GMesh {
        let v = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            ..Default::default()
        };
        GMesh {
            name: "quad".into(),
            vertex_size: 24,
            vertices: vec![v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)],
            indices,
            pieces: vec![],
            bones: vec![],
        }
    }

    #[test]
    fn a_face_fading_in_moves_its_bones_part_way() {
        let bone = |name: &str| gr2::Bone {
            name: name.into(),
            parent: None,
            local: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            inverse_bind: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        };
        let skeleton = gr2::Model {
            kind: gr2::Kind::Skeleton,
            bounds: Default::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![bone("Head"), bone("fc_jaw")],
            attachments: vec![],
        };
        let turned = Quat::from_rotation_x(1.0);
        let key = fmt_swtor::facefx::SkeletonKey {
            name: "fc_jaw".into(),
            turn: fmt_swtor::math::Quat {
                x: turned.x,
                y: turned.y,
                z: turned.z,
                w: turned.w,
            },
            place: fmt_swtor::math::V3::new(0.0, 0.2, 0.0),
        };
        let rest = || {
            vec![
                LocalBone {
                    rotation: Quat::IDENTITY,
                    translation: Vec3::ZERO
                };
                2
            ]
        };
        let mut half = rest();
        apply_face_local_weighted(&skeleton, &mut half, std::slice::from_ref(&key), 0.5);
        assert!((half[1].translation.y - 0.1).abs() < 1e-5);
        assert!((half[1].rotation.angle_between(Quat::IDENTITY) - 0.5).abs() < 1e-4);
        assert_eq!(
            half[0].rotation,
            Quat::IDENTITY,
            "the head is not a face bone"
        );
        let mut whole = rest();
        apply_face_local(&skeleton, &mut whole, std::slice::from_ref(&key));
        assert!((whole[1].translation.y - 0.2).abs() < 1e-6);
        let mut none = rest();
        apply_face_local_weighted(&skeleton, &mut none, std::slice::from_ref(&key), 0.0);
        assert_eq!(none[1].translation, Vec3::ZERO);
    }

    #[test]
    fn converts_to_metres_and_flips_when_needed() {
        let model = gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![quad(vec![0, 2, 1, 0, 3, 2]), quad(vec![])],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        };
        let out = meshes(&model);
        assert_eq!(out.len(), 1, "the empty mesh is left out");
        let mesh = &out[0].1;
        let bounds = super::submeshes(&model)[0].bounds;
        assert_eq!(bounds.min, [0.0, 0.0, 0.0]);
        assert_eq!(bounds.max, [10.0, 10.0, 0.0], "the part's box in metres");
        let Some(Indices::U16(i)) = mesh.indices() else {
            panic!()
        };
        assert_eq!(i[..3], [0, 1, 2], "flipped to counter-clockwise");
        let pos = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .unwrap()
            .as_float3()
            .unwrap();
        assert_eq!(pos[2], [10.0, 10.0, 0.0]);
    }

    #[test]
    fn a_part_takes_the_material_its_piece_names() {
        let mut mesh = quad(vec![0, 1, 2, 0, 2, 3]);
        mesh.name = "prop".into();
        mesh.pieces = vec![Piece {
            first_face: 0,
            faces: 2,
            material: Some(1),
            bounds: Default::default(),
        }];
        let model = gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![mesh],
            materials: vec![
                r"\art\shaders\materials\a".into(),
                r"\art\shaders\materials\b".into(),
            ],
            skeleton: vec![],
            attachments: vec![],
        };
        let parts = submeshes(&model);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].name, "prop");
        assert_eq!(
            parts[0].material.as_deref(),
            Some(r"\art\shaders\materials\b")
        );

        // Two materials make two parts, the second numbered; a piece that
        // names an index the model does not have keeps no material.
        let mut split = quad(vec![0, 1, 2, 0, 2, 3]);
        split.pieces = vec![
            Piece {
                first_face: 0,
                faces: 1,
                material: Some(0),
                bounds: Default::default(),
            },
            Piece {
                first_face: 1,
                faces: 1,
                material: Some(9),
                bounds: Default::default(),
            },
        ];
        let model = gr2::Model {
            meshes: vec![split],
            ..model
        };
        let parts = submeshes(&model);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "quad");
        assert_eq!(
            parts[0].material.as_deref(),
            Some(r"\art\shaders\materials\a")
        );
        assert_eq!(parts[1].name, "quad.1");
        assert_eq!(parts[1].material, None, "no material at that index");
    }

    /// A skeleton of one joint at the origin, and a quad weighted wholly to
    /// it.
    fn weighted_quad() -> (gr2::Model, gr2::Model) {
        let mut mesh = quad(vec![0, 1, 2, 0, 2, 3]);
        mesh.bones = vec!["Root".into()];
        for v in &mut mesh.vertices {
            v.bones = [0, 0, 0, 0];
            v.weights = [1.0, 0.0, 0.0, 0.0];
        }
        let model = gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![mesh],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        };
        let skeleton = gr2::Model {
            kind: gr2::Kind::Skeleton,
            bounds: Default::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![gr2::Bone {
                name: "Root".into(),
                parent: None,
                local: IDENTITY,
                inverse_bind: IDENTITY,
            }],
            attachments: vec![],
        };
        (model, skeleton)
    }

    #[test]
    fn a_skin_at_rest_keeps_the_files_vertices_and_goes_where_its_joint_goes() {
        let (model, skeleton) = weighted_quad();
        let parts = super::skinned(&model, &skeleton);
        assert_eq!(parts.len(), 1, "a weighted mesh is one skinned part");
        assert_eq!(parts[0].skin.vertices(), 4);
        let rest = super::rest_places(&skeleton);
        let (positions, normals) = super::posed_from_world(&parts[0].skin, &rest);
        for (got, was) in positions.iter().zip(&parts[0].skin.rest) {
            assert!((got[0] - was[0]).abs() < 1e-5, "{got:?} from {was:?}");
            assert!((got[1] - was[1]).abs() < 1e-5, "{got:?} from {was:?}");
        }
        assert_eq!(normals[0], [0.0, 0.0, 1.0], "the normal is turned too");

        // The joint moves two metres along the skeleton's x, so every vertex
        // goes with it. The model is stored half a turn about y from the
        // skeleton, so in the model's own frame that is two metres along −x.
        let mut moved = rest.clone();
        moved[0][3][0] += 2.0;
        let (positions, _) = super::posed_from_world(&parts[0].skin, &moved);
        for (got, was) in positions.iter().zip(&parts[0].skin.rest) {
            assert!(
                (got[0] - (was[0] - 2.0)).abs() < 1e-5,
                "{got:?} from {was:?}"
            );
        }
    }

    #[test]
    fn the_gpu_skinning_matrices_move_a_vertex_as_the_cpu_skin_does() {
        let (model, skeleton) = weighted_quad();
        let parts = super::skinned(&model, &skeleton);
        let skin = &parts[0].skin;
        // A posed joint: turned a quarter about z and moved, so neither the
        // order of the matrices nor the half turn can hide.
        let mut posed = super::rest_places(&skeleton);
        posed[0] = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.3, 0.5, -0.2, 1.0],
        ];
        let (cpu, _) = super::posed_from_world(skin, &posed);
        let joint = super::joint_transforms(&posed)[0].to_matrix();
        let bind = super::inverse_bindposes(&skeleton)[0];
        for (i, rest) in skin.rest.iter().enumerate() {
            let gpu = (joint * bind).transform_point3(bevy::math::Vec3::from(*rest));
            for k in 0..3 {
                assert!((gpu[k] - cpu[i][k]).abs() < 1e-4, "{gpu:?} vs {:?}", cpu[i]);
            }
        }
    }

    #[test]
    fn a_cloth_bone_binds_after_the_skeleton_and_moves_with_its_particle() {
        let (model, skeleton) = weighted_quad();
        let mut mesh = model.meshes[0].clone();
        mesh.bones = vec!["newtonparticle0".into()];
        let model = gr2::Model {
            meshes: vec![mesh],
            ..model
        };
        let extra = HashMap::from([("newtonparticle0".to_string(), 1usize)]);
        let parts = super::skinned_with(&model, &skeleton, &extra);
        assert_eq!(parts.len(), 1);
        let skin = &parts[0].skin;
        assert_eq!(skin.vertices(), 4);
        for bones in &skin.bones {
            assert_eq!(bones[0], 1, "the particle takes the joint after Root");
        }

        // A skeleton of one joint and a cloth bone that rests a metre up: the
        // bind array is the skeleton's, then the inverse of that place.
        let rest = [0.0, 1.0, 0.0];
        let mut inv_rest = IDENTITY;
        inv_rest[3] = [-rest[0], -rest[1], -rest[2], 1.0];
        let bind = super::inverse_bindposes_with(&skeleton, &[inv_rest]);
        assert_eq!(bind.len(), 2);
        let mut at_rest = IDENTITY;
        at_rest[3] = [rest[0], rest[1], rest[2], 1.0];
        let joint = super::cloth_joint_transform(&at_rest).to_matrix();
        for was in &skin.rest {
            let gpu = (joint * bind[1]).transform_point3(bevy::math::Vec3::from(*was));
            assert!((gpu.x - was[0]).abs() < 1e-5, "{gpu:?} from {was:?}");
            assert!((gpu.y - was[1]).abs() < 1e-5, "{gpu:?} from {was:?}");
        }

        // A quarter turn about z at the particle, then half a metre up: a
        // vertex two metres across from the particle turns to lie above it.
        let mut moved = IDENTITY;
        moved[0] = [0.0, 1.0, 0.0, 0.0];
        moved[1] = [-1.0, 0.0, 0.0, 0.0];
        moved[3] = [rest[0], rest[1] + 0.5, rest[2], 1.0];
        let joint = super::cloth_joint_transform(&moved).to_matrix();
        let two_across = bevy::math::Vec3::new(2.0, 1.0, 0.0);
        let gpu = (joint * bind[1]).transform_point3(two_across);
        let want = bevy::math::Vec3::new(0.0, 3.5, 0.0);
        assert!((gpu - want).length() < 1e-5, "{gpu:?} wanted {want:?}");
    }

    #[test]
    fn a_mesh_splits_by_material_group_so_each_draws_its_own() {
        // A head's eyeballs are its second material group: the caller needs
        // them as their own mesh to give them the eye material.
        let (mut model, skeleton) = weighted_quad();
        model.meshes[0].pieces = vec![
            Piece {
                first_face: 0,
                faces: 1,
                material: Some(0),
                bounds: Default::default(),
            },
            Piece {
                first_face: 1,
                faces: 1,
                material: Some(1),
                bounds: Default::default(),
            },
        ];
        let parts = super::skinned(&model, &skeleton);
        assert_eq!(parts.len(), 2, "one piece a material group");
        assert_eq!(parts[0].group, Some(0));
        assert_eq!(parts[1].group, Some(1));
        assert_eq!(parts[0].skin.vertices(), 4);
        let Some(Indices::U16(first)) = parts[0].mesh.indices() else {
            panic!()
        };
        assert_eq!(first.len(), 3, "each group keeps its own faces");
    }

    #[test]
    fn a_vertex_with_no_weight_takes_the_nearest_weighted_vertexs_joints() {
        // A hair mesh writes some of its strands with no weight at all. Those
        // vertices used to keep joint 0, the skeleton's root, and stayed in
        // place when the head moved.
        let mut mesh = quad(vec![0, 1, 2, 0, 2, 3]);
        mesh.bones = vec!["Head".into()];
        for v in &mut mesh.vertices {
            v.bones = [0, 0, 0, 0];
            v.weights = [1.0, 0.0, 0.0, 0.0];
        }
        for v in &mut mesh.vertices[1..] {
            v.weights = [0.0; 4];
        }
        let model = gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![mesh],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        };
        let bone = |name: &str, parent: Option<u32>| gr2::Bone {
            name: name.into(),
            parent,
            local: IDENTITY,
            inverse_bind: IDENTITY,
        };
        let skeleton = gr2::Model {
            kind: gr2::Kind::Skeleton,
            bounds: Default::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![bone("Root", None), bone("Head", Some(0))],
            attachments: vec![],
        };
        let parts = super::skinned(&model, &skeleton);
        assert_eq!(parts.len(), 1);
        let skin = &parts[0].skin;
        for (i, bones) in skin.bones.iter().enumerate() {
            assert_eq!(bones[0], 1, "vertex {i} should take the head joint");
            assert!((skin.weights[i][0] - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn a_mesh_with_no_weights_is_left_to_the_file() {
        let (mut model, skeleton) = weighted_quad();
        for v in &mut model.meshes[0].vertices {
            v.weights = [0.0; 4];
        }
        assert!(super::skinned(&model, &skeleton).is_empty());
    }

    #[test]
    fn placement_yaw_turns_about_the_vertical() {
        let q = super::placement_rotation([0.0, 90.0, 0.0]);
        let up = q * bevy::math::Vec3::Y;
        assert!((up - bevy::math::Vec3::Y).length() < 1e-5);
        // A quarter yaw takes +z to +x (counter-clockwise seen from above).
        let fwd = q * bevy::math::Vec3::Z;
        assert!((fwd - bevy::math::Vec3::X).length() < 1e-5, "{fwd}");
        let none = super::placement_rotation([0.0, 0.0, 0.0]);
        assert!(none.angle_between(bevy::math::Quat::IDENTITY) < 1e-6);
    }

    #[test]
    fn npc_spawn_rotation_turns_model_forward_to_spawner_forward() {
        let spawner_turn = swtor_world::spawners::placement_turn([0.0, 0.0, 0.0]);
        let npc_rot = super::npc_spawn_rotation(spawner_turn);
        let facing = npc_rot * bevy::math::Vec3::Z;
        assert!(
            (facing - bevy::math::Vec3::NEG_Z).length() < 1e-5,
            "{facing}"
        );
    }
}
