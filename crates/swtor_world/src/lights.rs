//! What an area's files carry that could light it, read from the install
//! without a window: the per-room settings text `area.dat` holds (section
//! 3, whose layout is not worked out), every property its rooms use beyond
//! position, scale, rotation and parent, the texture coordinates its models
//! carry (a baked lightmap rides on a second set), and the inputs its
//! materials name that the reader does not use yet. `tor lights <area id>`
//! prints it.
//!
//! Nothing here guesses a light: the point is to see whether the install
//! says where a room's light comes from — an ambient colour and a sun in
//! the settings text, a light placed as an instance, a lightmap beside a
//! model's diffuse — before the viewer picks one, so a run's lighting can
//! be checked against the files it came from.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use fmt_swtor::area::{self, Area, Prop};
use fmt_swtor::gr2;
use fmt_swtor::mat::{self, Material};

use crate::materials::Files;

/// The property ids the engine reads, in the order a report lists them.
/// Every other id a room uses is listed too: a light placed in a room would
/// be one of them.
const KNOWN: [(u32, &str); 4] = [
    (area::POSITION, "position"),
    (area::SCALE, "scale"),
    (area::ROTATION, "rotation"),
    (area::PARENT, "parent"),
];

/// One property id an area's rooms use, with how it is stored and where it
/// appears. An id the engine does not read keeps an example value, so a
/// light, a door flag or a trigger can be recognised by what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub id: u32,
    /// The name of one of the four the engine reads, or `None`.
    pub known: Option<&'static str>,
    /// How its first value is stored.
    pub kind: &'static str,
    pub instances: usize,
    pub rooms: usize,
    /// The first value seen, as text.
    pub example: String,
}

/// Whether an area's models carry a second texture coordinate set — the
/// channel a baked lightmap would ride on — and how many do.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UvSets {
    pub models: usize,
    /// Models whose second set differs from the first on some vertex.
    pub with_second: usize,
}

/// One area's holdings, ready to print.
#[derive(Debug, Clone, PartialEq)]
pub struct Inventory {
    pub area: Area,
    /// Instances read, across every room.
    pub instances: usize,
    /// Every property id used, known and unknown.
    pub properties: Vec<Property>,
    pub uvs: UvSets,
    /// Material inputs the reader does not use, by name, with how many
    /// materials name each.
    pub unread: BTreeMap<String, usize>,
    /// The strings pulled out of the settings section.
    pub settings: Vec<String>,
    /// Assets that are not models, in the area's order.
    pub other_assets: Vec<String>,
    /// Files that could not be read or parsed, named.
    pub problems: Vec<String>,
}

/// `value` as a report writes it.
fn value_text(value: &Prop) -> String {
    match value {
        Prop::Bool(flag) => flag.to_string(),
        Prop::Int(number) => number.to_string(),
        Prop::Group(count) => format!("a group of {count}"),
        Prop::Word(bytes) => format!("{bytes:02x?}"),
        Prop::Long(number) => number.to_string(),
        Prop::Vec3(v) => format!("({:.3}, {:.3}, {:.3})", v[0], v[1], v[2]),
        Prop::Vec4(v) => format!("({:.3}, {:.3}, {:.3}, {:.3})", v[0], v[1], v[2], v[3]),
        Prop::Str(text) => {
            let cut: String = text.chars().take(40).collect();
            format!("\"{cut}\"")
        }
    }
}

/// Every property id `rooms` use, known ones first in `KNOWN`'s order and
/// the rest by how many instances use them.
pub fn properties(rooms: &[&[area::Instance]]) -> Vec<Property> {
    #[derive(Default)]
    struct Acc {
        kind: &'static str,
        instances: usize,
        rooms: usize,
        example: String,
    }
    let mut found: BTreeMap<u32, Acc> = BTreeMap::new();
    for instances in rooms {
        let mut here: BTreeSet<u32> = BTreeSet::new();
        for instance in *instances {
            for (id, value) in &instance.props {
                here.insert(*id);
                let acc = found.entry(*id).or_default();
                acc.instances += 1;
                if acc.kind.is_empty() {
                    acc.kind = value.kind();
                }
                if acc.example.is_empty() {
                    acc.example = value_text(value);
                }
            }
        }
        for id in here {
            found.entry(id).or_default().rooms += 1;
        }
    }
    let order = |property: &Property| match property.known {
        Some(name) => KNOWN
            .iter()
            .position(|(_, known)| *known == name)
            .unwrap_or(0),
        None => KNOWN.len(),
    };
    let mut out: Vec<Property> = found
        .into_iter()
        .map(|(id, acc)| Property {
            id,
            known: KNOWN
                .iter()
                .find(|(known, _)| *known == id)
                .map(|(_, name)| *name),
            kind: acc.kind,
            instances: acc.instances,
            rooms: acc.rooms,
            example: acc.example,
        })
        .collect();
    out.sort_by(|a, b| {
        order(a)
            .cmp(&order(b))
            .then(b.instances.cmp(&a.instances))
            .then(a.id.cmp(&b.id))
    });
    out
}

/// What `models` carry in their vertices' second texture coordinate set.
pub fn uv_sets(models: &[&gr2::Model]) -> UvSets {
    let mut out = UvSets {
        models: models.len(),
        ..Default::default()
    };
    for model in models {
        let second = model.meshes.iter().any(|mesh| {
            mesh.vertices
                .iter()
                .any(|vertex| vertex.uv[1] != vertex.uv[0])
        });
        out.with_second += usize::from(second);
    }
    out
}

/// The inputs `materials` name that the reader does not use, with how many
/// materials name each.
pub fn unread_inputs(materials: &[&Material]) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for material in materials {
        let mut named: BTreeSet<&str> = BTreeSet::new();
        for input in &material.inputs {
            if !mat::reads_input(&input.semantic) && named.insert(&input.semantic) {
                *out.entry(input.semantic.clone()).or_default() += 1;
            }
        }
    }
    out
}

/// Each of `names` as a material, read once, with the files that could not
/// be used (missing from the install, unreadable, or not a `.mat`).
pub fn read_materials(files: &dyn Files, names: &BTreeSet<String>) -> (Vec<Material>, Vec<String>) {
    let mut materials = Vec::new();
    let mut problems = Vec::new();
    for name in names {
        let Some(path) = mat::install_path(name) else {
            continue;
        };
        match files.read(&path) {
            Some(Ok(bytes)) => match std::str::from_utf8(&bytes) {
                Ok(text) => match Material::read(text) {
                    Ok(material) => materials.push(material),
                    Err(error) => problems.push(format!("{path}: {error}")),
                },
                Err(_) => problems.push(format!("{path}: the file is not text")),
            },
            Some(Err(error)) => problems.push(format!("{path}: {error}")),
            None => problems.push(format!("not in the install: {path}")),
        }
    }
    (materials, problems)
}

/// Read an area and everything in it this report needs, once each room,
/// model and material.
pub fn inventory(files: &dyn Files, area_id: &str) -> Result<Inventory, String> {
    let base = format!("/resources/world/areas/{area_id}");
    let bytes = match files.read(&format!("{base}/area.dat")) {
        None => return Err(format!("{base}/area.dat is not in the install")),
        Some(Err(error)) => return Err(format!("{base}/area.dat: {error}")),
        Some(Ok(bytes)) => bytes,
    };
    let area = area::read_area(&bytes).map_err(|error| format!("area.dat: {error}"))?;
    let settings = area::section(&bytes, 3)
        .map(area::texts)
        .unwrap_or_default();
    let other_assets: Vec<String> = area
        .assets
        .iter()
        .map(|(_, path)| path)
        .filter(|path| !path.ends_with(".gr2"))
        .cloned()
        .collect();

    let mut problems: BTreeSet<String> = BTreeSet::new();
    let mut rooms: Vec<Vec<area::Instance>> = Vec::new();
    let mut instances = 0;
    // Each asset's model once, however many rooms place it.
    let mut models: BTreeMap<u64, Option<Rc<gr2::Model>>> = BTreeMap::new();
    for room in &area.rooms {
        let Some(Ok(room_bytes)) = files.read(&format!("{base}/{room}.dat")) else {
            problems.insert(format!("{room}: not in the install"));
            continue;
        };
        let read = match area::read_room(&room_bytes) {
            Ok(read) => read,
            Err(error) => {
                problems.insert(format!("{room}: {error}"));
                continue;
            }
        };
        instances += read.len();
        for instance in &read {
            let Some(path) = area.asset(instance.asset) else {
                continue;
            };
            if !path.ends_with(".gr2") {
                continue;
            }
            models.entry(instance.asset).or_insert_with(|| {
                let file = format!("/resources{}", path.replace('\\', "/"));
                match files.read(&file) {
                    Some(Ok(bytes)) => gr2::read(&bytes).ok().map(Rc::new),
                    Some(Err(error)) => {
                        problems.insert(format!("{path}: {error}"));
                        None
                    }
                    None => {
                        problems.insert(format!("not in the install: {path}"));
                        None
                    }
                }
            });
        }
        rooms.push(read);
    }

    // Each material once, by the name its models give it.
    let names: BTreeSet<String> = models
        .values()
        .flatten()
        .flat_map(|model| model.materials.iter().cloned())
        .collect();
    let (materials, unreadable) = read_materials(files, &names);
    problems.extend(unreadable);

    let placed: Vec<&gr2::Model> = models.values().flatten().map(|m| &**m).collect();
    let borrowed: Vec<&Material> = materials.iter().collect();
    Ok(Inventory {
        uvs: uv_sets(&placed),
        unread: unread_inputs(&borrowed),
        properties: properties(&rooms.iter().map(Vec::as_slice).collect::<Vec<_>>()),
        area,
        instances,
        settings,
        other_assets,
        problems: problems.into_iter().collect(),
    })
}

/// `inventory` as lines for a terminal.
pub fn report(inventory: &Inventory) -> Vec<String> {
    let mut out = Vec::new();
    let area = &inventory.area;
    out.push(format!(
        "{} ({}): {} rooms, {} placed instances, {} assets",
        area.name,
        area.id,
        area.rooms.len(),
        inventory.instances,
        area.assets.len()
    ));

    out.push(format!(
        "  settings, section 3 (layout not known): {} strings",
        inventory.settings.len()
    ));
    for text in &inventory.settings {
        out.push(format!("    {text}"));
    }

    let known = inventory
        .properties
        .iter()
        .filter(|p| p.known.is_some())
        .count();
    out.push(format!(
        "  properties: {} ids, {} of them read",
        inventory.properties.len(),
        known
    ));
    for property in &inventory.properties {
        match property.known {
            Some(name) => out.push(format!(
                "    {name}: {} instances in {} rooms ({})",
                property.instances, property.rooms, property.kind
            )),
            None => out.push(format!(
                "    id 0x{:08x} ({}): {} instances in {} rooms; e.g. {}",
                property.id, property.kind, property.instances, property.rooms, property.example
            )),
        }
    }

    out.push(format!(
        "  texture coordinates: {} models, {} carrying a second set",
        inventory.uvs.models, inventory.uvs.with_second
    ));

    if inventory.unread.is_empty() {
        out.push("  material inputs: every input a material names is read".to_string());
    } else {
        let names: Vec<String> = inventory
            .unread
            .iter()
            .map(|(name, count)| format!("{name} in {count}"))
            .collect();
        out.push(format!(
            "  material inputs not read yet: {}",
            names.join(", ")
        ));
    }

    if !inventory.other_assets.is_empty() {
        out.push("  assets that are not models:".to_string());
        for path in &inventory.other_assets {
            out.push(format!("    {path}"));
        }
    }
    if !inventory.problems.is_empty() {
        out.push("  problems:".to_string());
        for problem in &inventory.problems {
            out.push(format!("    {problem}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::area::Instance;

    fn instance(props: Vec<(u32, Prop)>) -> Instance {
        Instance {
            id: 1,
            asset: 1,
            props,
        }
    }

    /// A model of one quad whose vertices carry a second texture coordinate
    /// set, naming `material`.
    fn model(material: &str) -> gr2::Model {
        use fmt_swtor::gr2::{Mesh, Piece, Vertex};
        let vertex = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [[0.0, 0.0], [0.5, 0.5], [0.0, 0.0]],
            ..Default::default()
        };
        gr2::Model {
            kind: gr2::Kind::Model,
            bounds: Default::default(),
            meshes: vec![Mesh {
                name: "room".into(),
                vertex_size: 28,
                vertices: vec![vertex(0.0, 0.0), vertex(1.0, 0.0), vertex(1.0, 1.0)],
                indices: vec![0, 1, 2],
                pieces: vec![Piece {
                    first_face: 0,
                    faces: 1,
                    material: Some(0),
                    bounds: Default::default(),
                }],
                bones: vec![],
            }],
            materials: vec![material.to_string()],
            skeleton: vec![],
            attachments: vec![],
        }
    }

    #[test]
    fn properties_name_the_known_ids_and_example_the_rest() {
        let rooms = [
            instance(vec![
                (area::POSITION, Prop::Vec3([1.0, 2.0, 3.0])),
                (0xdead_beef, Prop::Vec4([0.5, 0.25, 0.0, 1.0])),
            ]),
            instance(vec![(0xdead_beef, Prop::Vec4([0.5, 0.25, 0.0, 1.0]))]),
        ];
        let found = properties(&[rooms.as_slice()]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].known, Some("position"), "known ids come first");
        assert_eq!(found[0].instances, 1);
        assert_eq!(found[1].known, None);
        assert_eq!(found[1].id, 0xdead_beef);
        assert_eq!(found[1].instances, 2, "both instances use it");
        assert_eq!(found[1].rooms, 1, "both are in the one room");
        assert_eq!(found[1].kind, "vec4");
        assert_eq!(found[1].example, "(0.500, 0.250, 0.000, 1.000)");
    }

    #[test]
    fn a_second_coordinate_set_is_counted() {
        let quad = model(r"\art\room");
        assert_eq!(
            uv_sets(&[&quad]),
            UvSets {
                models: 1,
                with_second: 1,
            }
        );
        let mut plain = model(r"\art\room");
        for mesh in &mut plain.meshes {
            for vertex in &mut mesh.vertices {
                vertex.uv = [[0.0, 0.0]; 3];
            }
        }
        assert_eq!(uv_sets(&[&plain]).with_second, 0);
    }

    #[test]
    fn unread_inputs_are_counted_once_per_material() {
        let lightmap = Material::read(
            "<Material><Derived>Uber</Derived>\
             <input><semantic>DiffuseMap</semantic><type>texture</type><value>\\art\\a_d</value></input>\
             <input><semantic>LightmapMap</semantic><type>texture</type><value>\\art\\a_lm</value></input>\
             <input><semantic>LightmapMap</semantic><type>texture</type><value>\\art\\b_lm</value></input>\
             </Material>",
        )
        .unwrap();
        let plain = Material::read(
            "<Material><input><semantic>DiffuseMap</semantic><type>texture</type><value>\\art\\c_d</value></input></Material>",
        )
        .unwrap();
        let unread = unread_inputs(&[&lightmap, &plain]);
        assert_eq!(unread.get("LightmapMap"), Some(&1));
        assert_eq!(unread.len(), 1);
        assert!(!mat::reads_input("LightmapMap"));
        assert!(mat::reads_input("DiffuseMap"));
        assert!(mat::reads_input("palette1Specular"));
    }

    /// An area file of one room and the assets given, with `settings` in
    /// section 3.
    fn area_bytes(assets: &[&str], settings: &[u8]) -> Vec<u8> {
        fn string(out: &mut Vec<u8>, s: &str) {
            out.extend((s.len() as u32 + 1).to_le_bytes());
            out.extend(s.as_bytes());
            out.push(0);
        }
        let mut f = vec![];
        string(&mut f, area::AREA_SIGNATURE);
        let offsets_at = f.len();
        f.extend([0u8; 36]);
        let mut offsets = [0u32; 9];
        offsets[0] = f.len() as u32;
        f.extend(1u32.to_le_bytes());
        string(&mut f, "room_a");
        offsets[1] = f.len() as u32;
        f.extend((assets.len() as u32).to_le_bytes());
        for (index, path) in assets.iter().enumerate() {
            f.extend((index as u64 + 1).to_le_bytes());
            string(&mut f, path);
        }
        offsets[2] = f.len() as u32;
        f.extend(0u32.to_le_bytes());
        offsets[3] = f.len() as u32;
        f.extend(settings);
        for offset in offsets.iter_mut().take(8).skip(4) {
            *offset = f.len() as u32;
        }
        offsets[8] = f.len() as u32;
        f.extend(5u64.to_le_bytes());
        string(&mut f, "test_area");
        for (index, offset) in offsets.iter().enumerate() {
            f[offsets_at + index * 4..offsets_at + index * 4 + 4]
                .copy_from_slice(&offset.to_le_bytes());
        }
        f
    }

    /// A room file placing the given assets with the properties given.
    fn room_bytes(placed: &[(u64, Vec<(u32, Prop)>)]) -> Vec<u8> {
        fn string(out: &mut Vec<u8>, s: &str) {
            out.extend((s.len() as u32 + 1).to_le_bytes());
            out.extend(s.as_bytes());
            out.push(0);
        }
        let mut f = vec![];
        string(&mut f, area::ROOM_SIGNATURE);
        let at = f.len();
        f.extend([0u8; 8]);
        let list = f.len() as u32;
        f.extend((placed.len() as u32).to_le_bytes());
        for (asset, props) in placed {
            f.extend(area::INSTANCE_MARKER.to_le_bytes());
            f.push(0);
            f.extend(9u64.to_le_bytes());
            f.extend(asset.to_le_bytes());
            f.push(0);
            f.extend((props.len() as i32).to_le_bytes());
            let mut body = vec![0u8];
            for (id, value) in props {
                body.push(match value {
                    Prop::Bool(_) => 0,
                    Prop::Int(_) => 1,
                    Prop::Group(_) => 3,
                    Prop::Word(_) => 4,
                    Prop::Long(_) => 5,
                    Prop::Vec3(_) => 6,
                    Prop::Vec4(_) => 7,
                    Prop::Str(_) => 8,
                });
                body.extend(id.to_le_bytes());
                match value {
                    Prop::Bool(flag) => body.push(u8::from(*flag)),
                    Prop::Int(number) => body.extend(number.to_le_bytes()),
                    Prop::Group(count) => body.extend(count.to_le_bytes()),
                    Prop::Word(bytes) => body.extend(bytes),
                    Prop::Long(number) => body.extend(number.to_le_bytes()),
                    Prop::Vec3(v) => {
                        for x in v {
                            body.extend(x.to_le_bytes());
                        }
                    }
                    Prop::Vec4(v) => {
                        for x in v {
                            body.extend(x.to_le_bytes());
                        }
                    }
                    Prop::Str(text) => {
                        let units: Vec<u8> =
                            text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
                        body.extend((units.len() as u32).to_le_bytes());
                        body.extend(units);
                    }
                }
            }
            f.extend((body.len() as u32).to_le_bytes());
            f.extend(&body);
        }
        let next = f.len() as u32;
        f[at..at + 4].copy_from_slice(&list.to_le_bytes());
        f[at + 4..at + 8].copy_from_slice(&next.to_le_bytes());
        f
    }

    struct Map(BTreeMap<String, Vec<u8>>);

    impl Files for Map {
        fn read(&self, path: &str) -> Option<Result<Vec<u8>, String>> {
            self.0.get(path).map(|bytes| Ok(bytes.clone()))
        }
    }

    #[test]
    fn an_inventory_reads_an_area_and_names_what_it_cannot_use() {
        let files = Map(BTreeMap::from([
            (
                "/resources/world/areas/a1/area.dat".to_string(),
                area_bytes(
                    &[r"\art\room_a.gr2", r"\art\light_a.dds"],
                    b"ambient=0.25\0sun=none",
                ),
            ),
            (
                "/resources/world/areas/a1/room_a.dat".to_string(),
                room_bytes(&[(
                    1,
                    vec![
                        (area::POSITION, Prop::Vec3([1.0, 2.0, 3.0])),
                        (0x1234_5678, Prop::Int(3)),
                    ],
                )]),
            ),
        ]));
        let inventory = inventory(&files, "a1").expect("an inventory");
        assert_eq!(inventory.instances, 1);
        assert_eq!(inventory.other_assets, [r"\art\light_a.dds"]);
        assert_eq!(inventory.settings, ["ambient=0.25", "sun=none"]);
        assert_eq!(inventory.uvs.models, 0);
        // The model this map does not hold is named, not skipped.
        assert!(
            inventory
                .problems
                .iter()
                .any(|p| p.contains(r"not in the install: \art\room_a.gr2")),
            "{:?}",
            inventory.problems
        );
        let unknown = inventory
            .properties
            .iter()
            .find(|p| p.id == 0x1234_5678)
            .expect("the room's own property");
        assert_eq!(unknown.example, "3");
        let lines = report(&inventory).join("\n");
        assert!(lines.contains("ambient=0.25"), "{lines}");
        assert!(lines.contains("sun=none"), "{lines}");
        assert!(lines.contains("id 0x12345678 (int)"), "{lines}");
        assert!(lines.contains("problems:"), "{lines}");
    }

    #[test]
    fn materials_are_read_once_and_their_unread_inputs_named() {
        let files = Map(BTreeMap::from([(
            "resources/art/room_a.mat".to_string(),
            b"<Material><input><semantic>DiffuseMap</semantic><type>texture</type><value>\\art\\room_a_d</value></input>\
              <input><semantic>LightmapMap</semantic><type>texture</type><value>\\art\\room_a_lm</value></input></Material>"
                .to_vec(),
        )]));
        let names = BTreeSet::from([r"\art\room_a".to_string(), r"\art\gone".to_string()]);
        let (materials, problems) = read_materials(&files, &names);
        assert_eq!(materials.len(), 1);
        assert_eq!(
            unread_inputs(&materials.iter().collect::<Vec<_>>()).get("LightmapMap"),
            Some(&1)
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains(r"not in the install: resources/art/gone.mat")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_missing_area_says_so_rather_than_guessing() {
        let files = Map(BTreeMap::new());
        assert_eq!(
            inventory(&files, "nope").unwrap_err(),
            "/resources/world/areas/nope/area.dat is not in the install"
        );
    }
}
