//! Game models into Bevy meshes, read from the player's own install when
//! the viewer runs. Nothing from the game is stored or shipped.

use bevy::asset::RenderAssetUsages;
use bevy::math::{Quat, Vec3};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use fmt_swtor::gr2;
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
    }
    mesh.insert_indices(Indices::U16(indices));
    if m.vertex_size < 24 {
        // Bevy computes flat normals only on unshared vertices.
        mesh.duplicate_vertices();
        mesh.compute_flat_normals();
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
}

/// Every face of every mesh, split by the material its piece uses, in
/// metres and wound for Bevy. A model whose parts use different materials
/// is drawn as one mesh per material, which is how the game draws it.
/// Meshes with no triangles, and the invisible collision shells, are left
/// out (see `swtor_world::models::drawn`, which `placed_parts` asks too).
pub fn submeshes(model: &gr2::Model) -> Vec<ModelMesh> {
    let mut out = Vec::new();
    for m in &model.meshes {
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
}
