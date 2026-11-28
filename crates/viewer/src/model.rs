//! Game models into Bevy meshes, read from the player's own install when
//! the viewer runs. Nothing from the game is stored or shipped.

use bevy::asset::RenderAssetUsages;
use bevy::math::{EulerRot, Quat, Vec3};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use fmt_swtor::gr2;

/// `.gr2` units to metres. A rifle measures about 0.09 units long, which
/// makes a unit 10 m. [verify] against a character's height.
pub const GR2_TO_METRES: f32 = 10.0;

/// Whether a mesh's triangles wind the way its own normals say they face
/// (counter-clockwise, as Bevy draws front faces). Decided by majority, so
/// a few odd triangles don't flip a whole model.
pub fn winds_counter_clockwise(m: &gr2::Mesh) -> bool {
    let mut votes = 0i64;
    for t in m.indices.as_chunks::<3>().0 {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize].position);
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let face = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let n = m.vertices[t[0] as usize].normal;
        let dot = face[0] * n[0] + face[1] * n[1] + face[2] * n[2];
        votes += dot.signum() as i64;
    }
    votes >= 0
}

/// The meshes an area is walked on: every mesh with triangles, as read, in
/// the model's own space. Drawing leaves the rest out, but collision only
/// needs the triangles, so it keeps them ([`crate::collision`]).
pub fn collidable(model: &gr2::Model) -> Vec<&gr2::Mesh> {
    model
        .meshes
        .iter()
        .filter(|m| !m.indices.is_empty() && !m.vertices.is_empty())
        .collect()
}

/// One Bevy mesh per `.gr2` mesh, in metres, wound for Bevy. Meshes with
/// no triangles are left out; [`collidable`] keeps them for walking.
pub fn meshes(model: &gr2::Model) -> Vec<(String, Mesh)> {
    collidable(model)
        .into_iter()
        .map(|m| {
            let positions: Vec<[f32; 3]> = m
                .vertices
                .iter()
                .map(|v| v.position.map(|x| x * GR2_TO_METRES))
                .collect();
            let normals: Vec<[f32; 3]> = m.vertices.iter().map(|v| v.normal).collect();
            let uvs: Vec<[f32; 2]> = m.vertices.iter().map(|v| v.uv[0]).collect();
            let mut indices = m.indices.clone();
            if !winds_counter_clockwise(m) {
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
                mesh.compute_flat_normals();
            }
            (m.name.clone(), mesh)
        })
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

/// One model placed in an area: its path, where, how big, and the model.
pub struct Placed {
    pub path: String,
    /// In metres, Bevy space (the game's 10 m units times 10; both are
    /// y-up, so no axes change).
    pub position: [f32; 3],
    pub scale: [f32; 3],
    /// The instance's rotation property as stored: degrees, read as
    /// (pitch about x, yaw about y, roll about z); see [`placement_rotation`].
    pub rotation: [f32; 3],
    pub model: std::rc::Rc<gr2::Model>,
}

/// An area's placed models, read from the install: every room's instances
/// whose asset is a `.gr2` the install holds. Models are read once each.
pub fn area_models(
    install: &tor_vfs::Install,
    area_id: &str,
) -> Result<(fmt_swtor::area::Area, Vec<Placed>, Vec<String>), String> {
    use fmt_swtor::area::{read_area, read_room};
    let base = format!("/resources/world/areas/{area_id}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .ok_or("area.dat is not in the install")?
        .map_err(|e| e.to_string())?;
    let area = read_area(&bytes).map_err(|e| e.to_string())?;
    let mut cache: std::collections::HashMap<u64, Option<std::rc::Rc<gr2::Model>>> =
        Default::default();
    let (mut placed, mut problems) = (vec![], vec![]);
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{base}/{room}.dat")) else {
            continue;
        };
        let instances = match read_room(&bytes) {
            Ok(i) => i,
            Err(e) => {
                problems.push(format!("{room}: {e}"));
                continue;
            }
        };
        for inst in instances {
            let Some(path) = area.asset(inst.asset) else {
                continue;
            };
            if !path.ends_with(".gr2") {
                continue;
            }
            let model = cache
                .entry(inst.asset)
                .or_insert_with(|| {
                    let file = format!("/resources{}", path.replace('\\', "/"));
                    let bytes = install.read(&file)?.ok()?;
                    gr2::read(&bytes).ok().map(std::rc::Rc::new)
                })
                .clone();
            let Some(model) = model else {
                problems.push(format!("not in the install: {path}"));
                continue;
            };
            let p = inst.position().unwrap_or([0.0; 3]);
            placed.push(Placed {
                path: path.to_string(),
                position: p.map(|x| x * GR2_TO_METRES),
                scale: inst.scale().unwrap_or([1.0; 3]),
                rotation: inst.rotation().unwrap_or([0.0; 3]),
                model,
            });
        }
    }
    problems.sort();
    problems.dedup();
    Ok((area, placed, problems))
}

/// The two kinds of spawner the area data places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnerKind {
    Creature,
    Placeable,
}

/// An encounter spawner's slot: the encounter record and the key its map
/// uses to name the actual spawner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncounterSlot {
    pub fqn: String,
    pub slot: String,
}

/// A spawner the area data places. `position` is in metres (the models'
/// unit) and `rotation` is its placement turn: its own rotation composed
/// with its parents', in the same convention as [`placement_rotation`].
/// `fqn` is the record the room names, or the encounter record when
/// `encounter` is set.
pub struct Spawner {
    pub name: String,
    pub path: String,
    pub fqn: String,
    pub kind: SpawnerKind,
    pub encounter: Option<EncounterSlot>,
    pub position: [f32; 3],
    pub rotation: Quat,
}

/// Every creature and placeable spawner in an area's rooms, with its
/// authored transform. A spawner path can name a record directly or a slot
/// inside an encounter; both are kept so the caller can follow the data link.
pub fn area_spawners(install: &tor_vfs::Install, area_id: &str) -> Result<Vec<Spawner>, String> {
    use fmt_swtor::area::{read_area, read_room};
    let base = format!("/resources/world/areas/{area_id}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .ok_or("area.dat is not in the install")?
        .map_err(|e| e.to_string())?;
    let area = read_area(&bytes).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{base}/{room}.dat")) else {
            continue;
        };
        let instances = match read_room(&bytes) {
            Ok(i) => i,
            Err(_) => continue,
        };
        let objects: std::collections::HashMap<u64, &fmt_swtor::area::Instance> =
            instances.iter().map(|i| (i.id, i)).collect();
        for inst in &instances {
            let Some(path) = area.asset(inst.asset) else {
                continue;
            };
            let Some(kind) = spawner_kind(path) else {
                continue;
            };
            if kind == SpawnerKind::Placeable && inst.parent().is_some_and(|p| p != 0) {
                continue;
            }
            let Some((at, turn)) = world_transform(&objects, inst.id) else {
                continue;
            };
            let parent_path = inst
                .parent()
                .and_then(|id| objects.get(&id))
                .and_then(|parent| area.asset(parent.asset));
            let (name, fqn, encounter) = spawner_identity(path, parent_path);
            out.push(Spawner {
                name,
                path: path.to_string(),
                fqn,
                kind,
                encounter,
                position: (at * GR2_TO_METRES).to_array(),
                rotation: turn,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.path.cmp(&b.path)));
    Ok(out)
}

fn spawner_kind(path: &str) -> Option<SpawnerKind> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".spn_c") {
        Some(SpawnerKind::Creature)
    } else if lower.ends_with(".spn_p") {
        Some(SpawnerKind::Placeable)
    } else {
        None
    }
}

/// The record a spawner path names, plus the encounter slot when the path
/// carries `slot:encounter` or `encounter:slot`.
fn spawner_identity(
    path: &str,
    parent_path: Option<&str>,
) -> (String, String, Option<EncounterSlot>) {
    let full = asset_fqn(path);
    let (name, fqn) = match full.rsplit_once('.') {
        Some((_, leaf)) => (leaf.to_string(), full.clone()),
        None => (full.clone(), full.clone()),
    };
    let Some((left, right)) = full.split_once(':') else {
        return (name, fqn, None);
    };
    let parent = parent_path.map(parent_fqn);
    let left_is_encounter = looks_like_encounter(left)
        || parent
            .as_deref()
            .is_some_and(|parent| parent_matches(parent, left));
    let right_is_encounter = looks_like_encounter(right)
        || parent
            .as_deref()
            .is_some_and(|parent| parent_matches(parent, right));
    let (encounter, slot) = if right_is_encounter && !left_is_encounter {
        (right, last_segment(left))
    } else if left_is_encounter && !right_is_encounter {
        (left, right.to_string())
    } else {
        (right, last_segment(left))
    };
    let slot = slot.trim().to_ascii_uppercase();
    if encounter.is_empty() || slot.is_empty() {
        return (name, fqn, None);
    }
    (
        last_segment(encounter),
        encounter.to_string(),
        Some(EncounterSlot {
            fqn: encounter.to_string(),
            slot,
        }),
    )
}

fn asset_fqn(path: &str) -> String {
    let path = path.trim_start_matches(['\\', '/']);
    let lower = path.to_ascii_lowercase();
    let at = if lower.ends_with(".spn_c") || lower.ends_with(".spn_p") {
        path.len() - 6
    } else {
        path.len()
    };
    path[..at].replace(['\\', '/'], ".").to_ascii_lowercase()
}

fn parent_fqn(path: &str) -> String {
    let fqn = path
        .trim_start_matches(['\\', '/'])
        .replace(['\\', '/'], ".");
    let lower = fqn.to_ascii_lowercase();
    let at = lower.strip_suffix(".enc").map_or(fqn.len(), str::len);
    fqn[..at].to_ascii_lowercase()
}

fn looks_like_encounter(fqn: &str) -> bool {
    fqn.starts_with("enc.") || fqn.contains(".enc.") || fqn.ends_with(".enc")
}

fn parent_matches(parent: &str, candidate: &str) -> bool {
    parent == candidate || parent.ends_with(&format!(".{candidate}"))
}

fn last_segment(fqn: &str) -> String {
    fqn.rsplit(['.', ':']).next().unwrap_or(fqn).to_string()
}

fn world_transform(
    objects: &std::collections::HashMap<u64, &fmt_swtor::area::Instance>,
    id: u64,
) -> Option<(Vec3, Quat)> {
    let start = *objects.get(&id)?;
    let mut at = Vec3::from(start.position().unwrap_or([0.0; 3]));
    let mut turn = placement_rotation(start.rotation().unwrap_or([0.0; 3]));
    let mut seen = std::collections::HashSet::from([id]);
    let mut next = start.parent();
    while let Some(parent_id) = next {
        if parent_id == 0 || !seen.insert(parent_id) {
            break;
        }
        let parent = *objects.get(&parent_id)?;
        let parent_turn = placement_rotation(parent.rotation().unwrap_or([0.0; 3]));
        let scale = Vec3::from(parent.scale().unwrap_or([1.0; 3]));
        at = Vec3::from(parent.position().unwrap_or([0.0; 3])) + parent_turn * (at * scale);
        turn = parent_turn * turn;
        next = parent.parent();
    }
    Some((at, turn))
}

/// For each skeleton bone, the clip bone of the same name, if any.
pub fn match_bones(skeleton: &gr2::Model, clip: &fmt_swtor::jba::Jba) -> Vec<Option<usize>> {
    skeleton
        .skeleton
        .iter()
        .map(|b| {
            clip.bones
                .iter()
                .position(|c| c.name.as_deref() == Some(b.name.as_str()))
        })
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
    let pose = clip.skeleton_pose_at(seconds);
    let index: std::collections::HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .zip(clip_bone)
        .filter_map(|(b, c)| Some((b.name.as_str(), (*c)?)))
        .collect();
    skeleton
        .posed(&|name: &str| index.get(name).map(|&i| pose[i]))
        .iter()
        .map(|m| Vec3::new(m[3][0], m[3][1], m[3][2]) * 10.0)
        .collect()
}

/// An instance's rotation property as a turn. The three numbers are
/// degrees. On the Jedi Knight's ship, upright furniture turns only by the
/// second (0, ±90, 180), so it is yaw about the vertical (y); the first is
/// read as pitch about x and the third as roll about z, applied yaw, then
/// pitch, then roll. [verify] the direction of positive yaw, and the order
/// when more than one is non-zero (none on that ship).
pub fn placement_rotation(r: [f32; 3]) -> Quat {
    let [pitch, yaw, roll] = r.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gr2::{Mesh as GMesh, Vertex};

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
    fn winding_follows_the_normals() {
        // Facing +z: counter-clockwise seen from +z.
        assert!(winds_counter_clockwise(&quad(vec![0, 1, 2, 0, 2, 3])));
        assert!(!winds_counter_clockwise(&quad(vec![0, 2, 1, 0, 3, 2])));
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
    fn collision_keeps_geometry_without_normals() {
        // A collision proxy stores positions only: no normals, no UVs.
        let mut proxy = quad(vec![0, 1, 2]);
        proxy.vertex_size = 12;
        let model = gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![proxy, quad(vec![])],
            materials: vec![],
            skeleton: vec![],
            attachments: vec![],
        };
        assert_eq!(collidable(&model).len(), 1, "the mesh with no triangles");
        assert_eq!(meshes(&model).len(), 1);
    }

    #[test]
    fn spawner_paths_keep_direct_and_encounter_identity() {
        let (name, fqn, encounter) =
            spawner_identity("\\world\\areas\\ship\\c2n2_ship.spn_c", None);
        assert_eq!(
            (name.as_str(), fqn.as_str()),
            ("c2n2_ship", "world.areas.ship.c2n2_ship")
        );
        assert!(encounter.is_none());
        assert_eq!(
            spawner_kind("\\world\\areas\\ship\\vendor.spn_p"),
            Some(SpawnerKind::Placeable)
        );

        let (name, fqn, encounter) =
            spawner_identity("\\world\\areas\\ship\\SLOT:enc.foo.spn_c", None);
        assert_eq!((name.as_str(), fqn.as_str()), ("foo", "enc.foo"));
        assert_eq!(encounter.unwrap().slot, "SLOT");

        let (_, fqn, encounter) =
            spawner_identity("\\world\\areas\\ship\\enc.foo:SLOT.spn_c", None);
        assert_eq!(fqn, "world.areas.ship.enc.foo");
        assert_eq!(encounter.unwrap().slot, "SLOT");
    }

    #[test]
    fn spawner_rotation_is_composed_with_its_parents() {
        use fmt_swtor::area::{Instance, PARENT, POSITION, Prop, ROTATION};
        let parent = Instance {
            id: 1,
            asset: 10,
            props: vec![
                (POSITION, Prop::Vec3([10.0, 0.0, 0.0])),
                (ROTATION, Prop::Vec3([0.0, 90.0, 0.0])),
            ],
        };
        let child = Instance {
            id: 2,
            asset: 11,
            props: vec![
                (POSITION, Prop::Vec3([0.0, 0.0, 2.0])),
                (PARENT, Prop::Long(1)),
            ],
        };
        let objects: std::collections::HashMap<u64, &Instance> =
            [(1, &parent), (2, &child)].into_iter().collect();
        let (at, turn) = super::world_transform(&objects, 2).unwrap();
        // A quarter yaw on the parent takes the child's +z offset to +x.
        assert!((at - Vec3::new(12.0, 0.0, 0.0)).length() < 1e-5, "{at}");
        let forward = turn * Vec3::Z;
        assert!((forward - Vec3::X).length() < 1e-5, "{forward}");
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
