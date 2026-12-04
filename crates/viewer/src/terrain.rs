//! Bevy mesh builder for placed SWTOR terrain heightmap tiles (`.hms`).

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use fmt_swtor::math::V3;
use swtor_world::terrain::TerrainMesh;

use crate::area_to_bevy;

/// Converts a decoded [`TerrainMesh`] from area space into a Bevy `Mesh`
/// ready for spawning with a `Mesh3d` component.
pub fn terrain_bevy_mesh(tile: &TerrainMesh) -> Mesh {
    let positions: Vec<[f32; 3]> = tile
        .positions
        .iter()
        .map(|&p| area_to_bevy(V3::from_array(p)).to_array())
        .collect();
    let normals: Vec<[f32; 3]> = tile
        .normals
        .iter()
        .map(|&n| area_to_bevy(V3::from_array(n)).normalize_or_zero().to_array())
        .collect();
    let tangents: Vec<[f32; 4]> = tile
        .tangents
        .iter()
        .map(|&[x, y, z, w]| {
            let v = area_to_bevy(V3::new(x, y, z)).normalize_or_zero();
            [v.x, v.y, v.z, w]
        })
        .collect();
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, tile.uvs.clone());
    mesh.insert_indices(Indices::U32(tile.indices.clone()));
    mesh
}
