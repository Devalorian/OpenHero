//! An area's terrain tiles, read from the install: every room instance whose
//! asset is `\engine\heightmap.hms`, its blob decoded by
//! [`fmt_swtor::hms`], and the placement its room gives it. No window, so
//! the `tor terrain` check and a future viewer walk the same tiles.

use fmt_swtor::area::{self, Area};
use fmt_swtor::hms::{self, Tile};
use fmt_swtor::math::{Quat, V3};

use crate::spawners::{GR2_TO_METRES, placement_turn};

/// One terrain tile where its room places it.
pub struct PlacedTile {
    pub room: String,
    pub instance: u64,
    pub asset: String,
    /// In metres, the area's own space (y up, no axis change).
    pub position: [f32; 3],
    /// The instance's rotation as a turn, by [`placement_turn`].
    pub turn: Quat,
    pub scale: [f32; 3],
    pub tile: Tile,
}

/// Renderer-ready geometry for one placed terrain heightmap tile.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainMesh {
    pub room: String,
    pub instance: u64,
    /// Vertex positions in area metres (y up).
    pub positions: Vec<[f32; 3]>,
    /// Unit vertex normals in area space.
    pub normals: Vec<[f32; 3]>,
    /// Unit vertex tangents (`[x, y, z, 1.0]`) in area space.
    pub tangents: Vec<[f32; 4]>,
    /// Normalized tile-space texture coordinates in `[0, 1]`.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle index buffer (3 indices per triangle).
    pub indices: Vec<u32>,
    /// Texture layer count reported by the `.hms` tile header.
    pub layers: u32,
}

impl PlacedTile {
    /// Builds renderer-ready positions, normals, tangents, UVs, and triangle
    /// indices for this placed terrain tile.
    pub fn to_mesh(&self) -> TerrainMesh {
        let at = V3::from_array(self.position);
        let scale = V3::from_array(self.scale);
        let max_i = self
            .tile
            .samples
            .iter()
            .map(|s| s.i)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let max_j = self
            .tile
            .samples
            .iter()
            .map(|s| s.j)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let mut positions = Vec::with_capacity(self.tile.samples.len());
        let mut normals = Vec::with_capacity(self.tile.samples.len());
        let mut tangents = Vec::with_capacity(self.tile.samples.len());
        let mut uvs = Vec::with_capacity(self.tile.samples.len());
        for sample in &self.tile.samples {
            let [x, y, z] = sample.local();
            let local = V3::new(x, y, z) * GR2_TO_METRES;
            let scaled = V3::new(local.x * scale.x, local.y * scale.y, local.z * scale.z);
            positions.push((at + self.turn.rotate(scaled)).to_array());

            let n = self.turn.rotate(V3::from_array(sample.normal));
            let n_len = n.length();
            let n_unit = if n_len > 1e-6 {
                n * (1.0 / n_len)
            } else {
                V3::new(0.0, 1.0, 0.0)
            };
            normals.push(n_unit.to_array());

            let t = self.turn.rotate(V3::from_array(sample.tangent));
            let t_len = t.length();
            let t_unit = if t_len > 1e-6 {
                t * (1.0 / t_len)
            } else {
                V3::new(1.0, 0.0, 0.0)
            };
            tangents.push([t_unit.x, t_unit.y, t_unit.z, 1.0]);
            uvs.push([sample.i as f32 / max_i, sample.j as f32 / max_j]);
        }
        let mut indices = Vec::with_capacity(self.tile.triangles.len() * 3);
        for tri in &self.tile.triangles {
            indices.extend(tri.iter().map(|&i| u32::from(i)));
        }
        TerrainMesh {
            room: self.room.clone(),
            instance: self.instance,
            positions,
            normals,
            tangents,
            uvs,
            indices,
            layers: self.tile.layers as u32,
        }
    }

    /// Every sample in the area's metres: the grid's own 0.2-unit steps and
    /// height, scaled, turned and moved as the room places the tile.
    pub fn world_points(&self) -> Vec<V3> {
        let at = V3::from_array(self.position);
        let scale = V3::from_array(self.scale);
        self.tile
            .samples
            .iter()
            .map(|sample| {
                let [x, y, z] = sample.local();
                let local = V3::new(x, y, z) * GR2_TO_METRES;
                let scaled = V3::new(local.x * scale.x, local.y * scale.y, local.z * scale.z);
                at + self.turn.rotate(scaled)
            })
            .collect()
    }

    /// The box the placed samples fill, in metres.
    pub fn bounds(&self) -> Option<(V3, V3)> {
        let mut points = self.world_points().into_iter();
        let first = points.next()?;
        Some(points.fold((first, first), |(low, high), p| {
            (
                V3::new(low.x.min(p.x), low.y.min(p.y), low.z.min(p.z)),
                V3::new(high.x.max(p.x), high.y.max(p.y), high.z.max(p.z)),
            )
        }))
    }
}

/// An area's terrain tiles, read from the install. Rooms that do not parse
/// and tiles that do not decode are named in the problems rather than
/// silently skipped.
pub fn area_tiles(
    install: &tor_vfs::Install,
    area_id: &str,
) -> Result<(Area, Vec<PlacedTile>, Vec<String>), String> {
    let base = format!("/resources/world/areas/{area_id}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .ok_or("area.dat is not in the install")?
        .map_err(|e| e.to_string())?;
    let area = area::read_area(&bytes).map_err(|e| e.to_string())?;
    let (mut tiles, mut problems) = (Vec::new(), Vec::new());
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{base}/{room}.dat")) else {
            continue;
        };
        let instances = match area::read_room(&bytes) {
            Ok(instances) => instances,
            Err(e) => {
                problems.push(format!("{room}: {e}"));
                continue;
            }
        };
        for inst in instances {
            let Some(path) = area.asset(inst.asset) else {
                continue;
            };
            if !path.to_ascii_lowercase().ends_with(".hms") {
                continue;
            }
            let Some(blob) = inst.blob(hms::HEIGHT_BLOB) else {
                problems.push(format!("{room}: instance {} has no height blob", inst.id));
                continue;
            };
            let tile = match hms::read(blob) {
                Ok(tile) => tile,
                Err(e) => {
                    problems.push(format!("{room}: instance {}: {e}", inst.id));
                    continue;
                }
            };
            tiles.push(PlacedTile {
                room: room.clone(),
                instance: inst.id,
                asset: path.to_string(),
                position: inst
                    .position()
                    .unwrap_or([0.0; 3])
                    .map(|x| x * GR2_TO_METRES),
                turn: placement_turn(inst.rotation().unwrap_or([0.0; 3])),
                scale: inst.scale().unwrap_or([1.0; 3]),
                tile,
            });
        }
    }
    problems.sort();
    problems.dedup();
    Ok((area, tiles, problems))
}

/// Reads an area's terrain tiles and builds renderer-ready meshes for each one.
pub fn area_terrain_meshes(
    install: &tor_vfs::Install,
    area_id: &str,
) -> Result<(Area, Vec<TerrainMesh>, Vec<String>), String> {
    let (area, tiles, problems) = area_tiles(install, area_id)?;
    let meshes = tiles.iter().map(PlacedTile::to_mesh).collect();
    Ok((area, meshes, problems))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::hms::Sample;

    fn tile() -> Tile {
        Tile {
            samples: vec![
                Sample {
                    i: 0,
                    j: 0,
                    height: 1.0,
                    tangent: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
                Sample {
                    i: 1,
                    j: 0,
                    height: 2.0,
                    tangent: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
                Sample {
                    i: 0,
                    j: 1,
                    height: 3.0,
                    tangent: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                },
            ],
            triangles: vec![[0, 1, 2]],
            layers: 1,
            lowest: 0.0,
            unknown: 0,
        }
    }

    fn placed(position: [f32; 3], scale: [f32; 3], turn: Quat) -> PlacedTile {
        PlacedTile {
            room: "room".into(),
            instance: 1,
            asset: r"\engine\heightmap.hms".into(),
            position,
            turn,
            scale,
            tile: tile(),
        }
    }

    #[test]
    fn a_sample_is_placed_in_metres() {
        let p = placed([10.0, 0.0, -4.0], [1.0; 3], Quat::IDENTITY);
        let points = p.world_points();
        // (i, j) 1,0 at height 2 units: 2 m across, 20 m up, 0 along z.
        assert_eq!(points[1], V3::new(12.0, 20.0, -4.0));
        assert_eq!(
            p.bounds(),
            Some((V3::new(10.0, 10.0, -4.0), V3::new(12.0, 30.0, -2.0)))
        );
    }

    #[test]
    fn scale_applies_before_the_move() {
        let p = placed([0.0; 3], [2.0; 3], Quat::IDENTITY);
        assert_eq!(p.world_points()[1], V3::new(4.0, 40.0, 0.0));
    }

    #[test]
    fn a_turn_rotates_the_grid() {
        let p = placed([0.0; 3], [1.0; 3], Quat::from_axis_degrees(V3::Y, 90.0));
        let at = p.world_points()[1];
        assert!((at - V3::new(0.0, 20.0, -2.0)).length() < 1e-5, "{at:?}");
    }

    #[test]
    fn builds_a_renderer_ready_terrain_mesh() {
        let p = placed([10.0, 0.0, -4.0], [1.0; 3], Quat::IDENTITY);
        let mesh = p.to_mesh();
        assert_eq!(mesh.positions.len(), 3);
        assert_eq!(mesh.normals.len(), 3);
        assert_eq!(mesh.tangents.len(), 3);
        assert_eq!(mesh.uvs, vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(mesh.layers, 1);
        assert_eq!(mesh.positions[1], [12.0, 20.0, -4.0]);
    }
}
