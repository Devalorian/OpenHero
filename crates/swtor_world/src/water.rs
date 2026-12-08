//! An area's water bodies (`\engine\basewater.wtr` instances, read by
//! `fmt_swtor::wtr`), placed in the area's metres.

use fmt_swtor::area::{self, Prop};
use fmt_swtor::math::{Quat, V3};
use fmt_swtor::wtr;

use crate::spawners::{GR2_TO_METRES, placement_turn};

/// One placed water body.
#[derive(Debug, Clone)]
pub struct WaterBody {
    pub room: String,
    pub instance: u64,
    /// Metres.
    pub position: [f32; 3],
    pub turn: Quat,
    pub scale: [f32; 3],
    pub surface: wtr::Surface,
    /// Linear RGBA as stored: [`wtr::COLOUR_SHALLOW`], [`wtr::COLOUR_DEEP`].
    pub shallow: [f32; 4],
    pub deep: [f32; 4],
    /// The normal map's path in the archives (`/resources/...dds`), if any.
    pub normal_map: Option<String>,
}

fn string(inst: &area::Instance, id: u32) -> Option<&str> {
    inst.props.iter().find_map(|(p, v)| match v {
        Prop::Str(s) if *p == id => Some(s.as_str()),
        _ => None,
    })
}

fn vec4(inst: &area::Instance, id: u32) -> Option<[f32; 4]> {
    inst.props.iter().find_map(|(p, v)| match v {
        Prop::Vec4(x) if *p == id => Some(*x),
        _ => None,
    })
}

/// `\art\water\x.dds` or `/art/...` as a path in the archives.
fn archive_path(reference: &str) -> String {
    let p = reference.replace('\\', "/");
    let p = p.trim_start_matches('/');
    if p.starts_with("resources/") {
        format!("/{p}")
    } else {
        format!("/resources/{p}")
    }
}

impl WaterBody {
    /// Reads one water instance.
    pub fn from_instance(room: &str, inst: &area::Instance) -> Result<Self, String> {
        let text = string(inst, wtr::SURFACE).ok_or("no surface")?;
        let raw = wtr::hex_gzip(text).map_err(|e| format!("surface: {e}"))?;
        let surface = wtr::read_surface(&raw).map_err(|e| format!("surface: {e}"))?;
        Ok(WaterBody {
            room: room.to_string(),
            instance: inst.id,
            position: inst
                .position()
                .unwrap_or([0.0; 3])
                .map(|x| x * GR2_TO_METRES),
            turn: placement_turn(inst.rotation().unwrap_or([0.0; 3])),
            scale: inst.scale().unwrap_or([1.0; 3]),
            surface,
            shallow: vec4(inst, wtr::COLOUR_SHALLOW).unwrap_or([0.2, 0.15, 0.05, 1.0]),
            deep: vec4(inst, wtr::COLOUR_DEEP).unwrap_or([0.2, 0.4, 0.5, 1.0]),
            normal_map: string(inst, wtr::NORMAL_MAP)
                .filter(|s| !s.is_empty())
                .map(archive_path),
        })
    }

    /// A surface point in the area's metres.
    pub fn place(&self, p: [f32; 3]) -> V3 {
        let local = V3::new(
            p[0] * self.scale[0],
            p[1] * self.scale[1],
            p[2] * self.scale[2],
        ) * GR2_TO_METRES;
        V3::from_array(self.position) + self.turn.rotate(local)
    }

    /// Every surface point in the area's metres.
    pub fn world_points(&self) -> Vec<V3> {
        self.surface.points.iter().map(|&p| self.place(p)).collect()
    }

    /// Triangles wound counter-clockwise seen from above (+y), whatever
    /// order the file gives.
    pub fn upward_indices(&self) -> Vec<u32> {
        let pts = self.world_points();
        let mut out = Vec::with_capacity(self.surface.indices.len());
        for t in self.surface.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(usize::from);
            let n = (pts[b] - pts[a]).cross(pts[c] - pts[a]);
            if n.y >= 0.0 {
                out.extend([a, b, c].map(|i| i as u32));
            } else {
                out.extend([a, c, b].map(|i| i as u32));
            }
        }
        out
    }
}

/// The asset ids an area uses for water.
fn water_assets(area: &area::Area) -> Vec<u64> {
    area.assets
        .iter()
        .filter(|(_, p)| p.to_ascii_lowercase().ends_with(".wtr"))
        .map(|(id, _)| *id)
        .collect()
}

/// Every water body in an already-parsed area, with the instances that did
/// not read.
pub fn area_water(parsed: &crate::areas::ParsedArea) -> (Vec<WaterBody>, Vec<String>) {
    let assets = water_assets(&parsed.area);
    let (mut bodies, mut problems) = (Vec::new(), Vec::new());
    if assets.is_empty() {
        return (bodies, problems);
    }
    for (room, instances) in &parsed.rooms {
        let Some(Ok(instances)) = instances else {
            continue;
        };
        for inst in instances.iter().filter(|i| assets.contains(&i.asset)) {
            match WaterBody::from_instance(room, inst) {
                Ok(b) => bodies.push(b),
                Err(e) => problems.push(format!("{room}: water {:x}: {e}", inst.id)),
            }
        }
    }
    (bodies, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(indices: Vec<u16>) -> WaterBody {
        WaterBody {
            room: "r".into(),
            instance: 1,
            position: [10.0, -5.0, 0.0],
            turn: Quat::IDENTITY,
            scale: [1.0; 3],
            surface: wtr::Surface {
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                indices,
            },
            shallow: [0.0; 4],
            deep: [0.0; 4],
            normal_map: None,
        }
    }

    #[test]
    fn points_are_game_units_from_the_instance() {
        let b = body(vec![0, 1, 2]);
        assert_eq!(b.world_points()[1], V3::new(20.0, -5.0, 0.0));
    }

    #[test]
    fn triangles_face_up_either_way_round() {
        // (0,0,0) (1,0,0) (0,0,1): cross of +x and +z is -y, so flip.
        assert_eq!(body(vec![0, 1, 2]).upward_indices(), vec![0, 2, 1]);
        assert_eq!(body(vec![0, 2, 1]).upward_indices(), vec![0, 2, 1]);
    }

    #[test]
    fn archive_paths() {
        assert_eq!(
            archive_path(r"\art\water\water_bump_map_n.dds"),
            "/resources/art/water/water_bump_map_n.dds"
        );
        assert_eq!(
            archive_path("/art/defaultassets/blacknoalpha.dds"),
            "/resources/art/defaultassets/blacknoalpha.dds"
        );
    }
}
