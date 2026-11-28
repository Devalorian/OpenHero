//! `tor materials <area id>`: an area's models, materials and textures,
//! counted and checked against the install without drawing anything. It
//! reads each model and each material, and only the header of each
//! texture, so a whole ship's coverage takes seconds and no GPU.
//!
//! Two groups are priced at the caps the viewer decodes at: the props the
//! area's models draw, at [`fmt_swtor::dds::MAX_SIDE`], and the heads of
//! the NPCs its creature spawners place, at
//! [`swtor_world::appearance::HEAD_MAX_SIDE`]. Both groups are what the
//! viewer loads, so the cost printed here is the cost it pays.
//!
//! Heads are reached through the same chain the viewer uses
//! (`swtor_world`), and the ones that do not resolve are named rather than
//! guessed at.

use std::collections::{BTreeMap, BTreeSet};

use fmt_swtor::{area, dds, gr2, mat};
use swtor_world::appearance::{HEAD_MAX_SIDE, appearance_for_spawner, head_from, head_index};
use swtor_world::catalog::PrototypeCatalog;
use swtor_world::spawners::{Spawner, SpawnerKind, spawners_in_room};
use tor_vfs::Install;

/// What one group of textures costs at a cap: the texels as stored, the
/// texels the viewer would decode, and what is not there to decode.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// The cap these were priced at.
    pub cap: u32,
    /// Textures the group references, and how many of those are in the
    /// install and readable.
    pub textures: usize,
    pub missing: BTreeSet<String>,
    pub unreadable: BTreeSet<String>,
    /// The largest texture seen, and how many are over the cap.
    pub largest: (u32, u32),
    pub over_cap: usize,
    /// Texels as stored, and as the viewer would decode them.
    pub texels: u64,
    pub capped_texels: u64,
}

impl Cost {
    /// Textures that are in the install and readable.
    pub fn present(&self) -> usize {
        self.textures
            .saturating_sub(self.missing.len() + self.unreadable.len())
    }

    /// Price `paths` at `cap`: only each texture's header is read, so
    /// nothing is decoded and only the first bytes of a compressed entry
    /// are inflated.
    fn price(&mut self, install: &Install, paths: &BTreeSet<String>, cap: u32) {
        self.cap = cap;
        self.textures = paths.len();
        for path in paths {
            let header = match install.read_prefix(path, 148) {
                Some(Ok(header)) => header,
                Some(Err(e)) => {
                    self.unreadable.insert(format!("{path}: {e}"));
                    continue;
                }
                None => {
                    self.missing.insert(path.clone());
                    continue;
                }
            };
            match dds::size(&header) {
                Ok((width, height)) => {
                    self.largest = (self.largest.0.max(width), self.largest.1.max(height));
                    self.texels += u64::from(width) * u64::from(height);
                    let (capped_width, capped_height) = dds::capped_size(width, height, cap);
                    self.capped_texels += u64::from(capped_width) * u64::from(capped_height);
                    if width.max(height) > cap {
                        self.over_cap += 1;
                    }
                }
                Err(e) => {
                    self.unreadable.insert(format!("{path}: {e}"));
                }
            }
        }
    }

    /// `label`'s counts and cost, as one line.
    fn line(&self, label: &str) -> String {
        format!(
            "{label} at {} px: {} textures in the install, {} missing, {} unreadable; {} Mtexels becomes {} Mtexels; {} of {} over the cap; largest {}x{}",
            self.cap,
            self.present(),
            self.missing.len(),
            self.unreadable.len(),
            mtexels(self.texels),
            mtexels(self.capped_texels),
            self.over_cap,
            self.present(),
            self.largest.0,
            self.largest.1
        )
    }

    /// The files this group could not use, labelled.
    fn listings(&self, what: &str, out: &mut Vec<String>) {
        for (label, set) in [
            (format!("{what} not in the install"), &self.missing),
            (format!("{what} not read"), &self.unreadable),
        ] {
            if let Some(line) = names(&label, set) {
                out.push(line);
            }
        }
    }
}

/// A material as the report needs it: its textures, whether it names a
/// diffuse, or why it could not be read.
enum Read {
    Textures {
        textures: BTreeSet<String>,
        diffuse: bool,
    },
    Missing,
    Unreadable(String),
}

/// A `.mat` read: its textures' install paths, and whether it has a diffuse.
fn read_material(install: &Install, path: &str) -> Read {
    let Some(bytes) = install.read(path) else {
        return Read::Missing;
    };
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(e) => return Read::Unreadable(e.to_string()),
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Read::Unreadable("the file is not text".into());
    };
    match mat::Material::read(text) {
        Ok(material) => Read::Textures {
            diffuse: material.diffuse().is_some(),
            textures: decoded_textures(&material),
        },
        Err(e) => Read::Unreadable(e.to_string()),
    }
}

/// The maps the viewer decodes for a material, and only those: the diffuse
/// as its colour, the gloss as roughness, and the rotation map's red as
/// opacity when the material is tested or blended. A material names other
/// maps (normals and the like) that the viewer never reads, so counting
/// them would overstate what a run loads.
fn decoded_textures(material: &mat::Material) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(diffuse) = material.diffuse() {
        out.insert(mat::full_path(diffuse));
    }
    if let Some(gloss) = material.texture("GlossMap") {
        out.insert(mat::full_path(gloss));
    }
    let look = material.look();
    let opacity = (look.cut.is_some() || look.blended)
        .then(|| {
            material
                .texture("RotationMap1")
                .or_else(|| material.texture("RotationMap"))
        })
        .flatten();
    if let Some(rotation) = opacity {
        out.insert(mat::full_path(rotation));
    }
    out
}

/// What an area's material and texture coverage came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub area: String,
    pub rooms: usize,
    /// Rooms whose instances could not be read, with the reason.
    pub rooms_not_read: BTreeSet<String>,
    /// Models read, and the ones that could not be.
    pub models: usize,
    pub unreadable_models: BTreeSet<String>,
    /// Materials the models name, and how many of those are in the install.
    pub materials_named: usize,
    pub materials_found: usize,
    pub missing_materials: BTreeSet<String>,
    pub unreadable_materials: BTreeSet<String>,
    /// Materials that are there but name no diffuse map.
    pub materials_without_diffuse: BTreeSet<String>,
    /// The textures the models' materials name, at a prop's cap.
    pub props: Cost,
    /// Creature spawners placed, and the distinct ones that resolved to a
    /// head; the ones that did not are named with the reason.
    pub spawners_placed: usize,
    pub spawners_resolved: usize,
    pub heads_unresolved: BTreeSet<String>,
    /// Head materials read, and the textures they name, at a head's cap.
    pub head_materials: usize,
    pub heads: Cost,
}

impl Coverage {
    /// The two groups' texels at their caps, and their sum.
    pub fn totals(&self) -> (u64, u64, u64) {
        let props = self.props.capped_texels;
        let heads = self.heads.capped_texels;
        (props, heads, props + heads)
    }

    /// The report, a line at a time, so the command prints it and a test can
    /// check it without an install.
    pub fn lines(&self) -> Vec<String> {
        let (props, heads, total) = self.totals();
        let mut out = vec![
            format!(
                "{}: {} rooms, {} models read, {} materials named, {} prop textures referenced",
                self.area, self.rooms, self.models, self.materials_named, self.props.textures
            ),
            format!(
                "materials: {} in the install, {} missing, {} unreadable",
                self.materials_found,
                self.missing_materials.len(),
                self.unreadable_materials.len()
            ),
            self.props.line("props"),
            format!(
                "heads: {} spawners placed, {} resolved to a head, {} head materials, {} textures",
                self.spawners_placed,
                self.spawners_resolved,
                self.head_materials,
                self.heads.textures
            ),
            self.heads.line("heads"),
            format!(
                "cost at the caps: {} Mtexels (props {} at {} px, heads {} at {} px)",
                mtexels(total),
                mtexels(props),
                self.props.cap,
                mtexels(heads),
                self.heads.cap
            ),
        ];
        self.props.listings("prop textures", &mut out);
        self.heads.listings("head textures", &mut out);
        for (label, set) in [
            ("rooms not read", &self.rooms_not_read),
            ("models not read", &self.unreadable_models),
            ("materials not in the install", &self.missing_materials),
            ("materials not read", &self.unreadable_materials),
            ("materials with no diffuse", &self.materials_without_diffuse),
            ("spawners with no head", &self.heads_unresolved),
        ] {
            if let Some(line) = names(label, set) {
                out.push(line);
            }
        }
        out
    }
}

/// Every model an area places and the materials those models name, plus
/// every creature it spawns and the head that spawner resolves to: the
/// textures of both, priced at the caps the viewer decodes them at.
pub fn collect(install: &Install, id: &str) -> Result<Coverage, String> {
    let base = format!("/resources/world/areas/{id}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .ok_or_else(|| format!("{base}/area.dat is not in the install"))?
        .map_err(|e| e.to_string())?;
    let area = area::read_area(&bytes).map_err(|e| e.to_string())?;
    let mut out = Coverage {
        area: area.name.clone(),
        rooms: area.rooms.len(),
        // Named even when an area places nothing: the report says what cap
        // each group would be priced at.
        props: Cost {
            cap: dds::MAX_SIDE,
            ..Cost::default()
        },
        heads: Cost {
            cap: HEAD_MAX_SIDE,
            ..Cost::default()
        },
        ..Coverage::default()
    };
    let mut material_names: BTreeSet<String> = BTreeSet::new();
    let mut models: BTreeSet<String> = BTreeSet::new();
    // The rooms are read once: the spawners come out of the instances this
    // walk already has, not a second pass over the same files.
    let mut spawners: Vec<Spawner> = Vec::new();
    for room in &area.rooms {
        let instances = match install.read(&format!("{base}/{room}.dat")) {
            Some(Ok(bytes)) => match area::read_room(&bytes) {
                Ok(instances) => instances,
                Err(e) => {
                    out.rooms_not_read.insert(format!("{room}: {e}"));
                    continue;
                }
            },
            Some(Err(e)) => {
                out.rooms_not_read.insert(format!("{room}: {e}"));
                continue;
            }
            None => {
                out.rooms_not_read.insert(format!("{room}: no .dat"));
                continue;
            }
        };
        spawners.extend(spawners_in_room(&area, &instances));
        for instance in instances {
            let Some(path) = area.asset(instance.asset) else {
                continue;
            };
            if !path.to_ascii_lowercase().ends_with(".gr2") {
                continue;
            }
            let file = format!("/resources{}", path.replace('\\', "/"));
            if !models.insert(file.to_ascii_lowercase()) {
                continue;
            }
            match install.read(&file) {
                Some(Ok(bytes)) => match gr2::read(&bytes) {
                    Ok(model) => {
                        out.models += 1;
                        material_names.extend(model.materials.iter().cloned());
                    }
                    Err(e) => {
                        out.unreadable_models.insert(format!("{file}: {e}"));
                    }
                },
                Some(Err(e)) => {
                    out.unreadable_models.insert(format!("{file}: {e}"));
                }
                None => {
                    out.unreadable_models
                        .insert(format!("{file}: not in the install"));
                }
            }
        }
    }
    out.materials_named = material_names.len();
    // By install path: a material read twice would count its textures
    // twice, and a head may name a material a prop already named.
    let mut materials: BTreeMap<String, Read> = BTreeMap::new();
    let mut prop_textures: BTreeSet<String> = BTreeSet::new();
    for name in &material_names {
        let Some(path) = mat::install_path(name) else {
            out.unreadable_materials
                .insert(format!("{name}: not a path"));
            continue;
        };
        if !materials.contains_key(&path) {
            materials.insert(path.clone(), read_material(install, &path));
        }
        match &materials[&path] {
            Read::Textures { textures, diffuse } => {
                out.materials_found += 1;
                if !diffuse {
                    out.materials_without_diffuse.insert(path.clone());
                }
                prop_textures.extend(textures.iter().cloned());
            }
            Read::Missing => {
                out.missing_materials.insert(path.clone());
            }
            Read::Unreadable(e) => {
                out.unreadable_materials.insert(format!("{path}: {e}"));
            }
        }
    }
    out.props.price(install, &prop_textures, dds::MAX_SIDE);
    collect_heads(install, &spawners, &mut materials, &mut out);
    Ok(out)
}

/// The heads the area's creature spawners resolve to, and what their
/// materials cost at [`HEAD_MAX_SIDE`]. A spawner that does not resolve is
/// named with the reason; nothing is stood in for silently.
fn collect_heads(
    install: &Install,
    spawners: &[Spawner],
    materials: &mut BTreeMap<String, Read>,
    out: &mut Coverage,
) {
    let creatures: Vec<_> = spawners
        .iter()
        .filter(|spawner| spawner.kind == SpawnerKind::Creature)
        .collect();
    out.spawners_placed = creatures.len();
    let index = match head_index(install) {
        Ok(index) => Some(index),
        Err(e) => {
            out.heads_unresolved.insert(format!("head index: {e}"));
            None
        }
    };
    let catalog = PrototypeCatalog::new(install);
    let mut tried: BTreeSet<String> = BTreeSet::new();
    let mut head_textures: BTreeSet<String> = BTreeSet::new();
    let mut head_materials: BTreeSet<String> = BTreeSet::new();
    for spawner in creatures {
        if !tried.insert(spawner.name.clone()) {
            continue;
        }
        let appearance = match appearance_for_spawner(install, &catalog, spawner) {
            Ok(appearance) => appearance,
            Err(e) => {
                out.heads_unresolved
                    .insert(format!("{}: {e}", spawner.name));
                continue;
            }
        };
        let Some(index) = &index else {
            continue;
        };
        let head = match head_from(&appearance, index) {
            Ok(head) => head,
            Err(e) => {
                out.heads_unresolved
                    .insert(format!("{}: {e}", spawner.name));
                continue;
            }
        };
        let Some(path) = head.material else {
            out.heads_unresolved
                .insert(format!("{}: the head names no material", spawner.name));
            continue;
        };
        if !materials.contains_key(&path) {
            materials.insert(path.clone(), read_material(install, &path));
        }
        match &materials[&path] {
            Read::Textures { textures, .. } => {
                out.spawners_resolved += 1;
                head_materials.insert(path.clone());
                head_textures.extend(textures.iter().cloned());
            }
            Read::Missing => {
                out.heads_unresolved
                    .insert(format!("{}: {path} is not in the install", spawner.name));
            }
            Read::Unreadable(e) => {
                out.heads_unresolved
                    .insert(format!("{}: {path}: {e}", spawner.name));
            }
        }
    }
    out.head_materials = head_materials.len();
    out.heads.price(install, &head_textures, HEAD_MAX_SIDE);
}

/// The report, printed; exits non-zero when the area has no `area.dat`.
pub fn show(install: &Install, id: &str) {
    match collect(install, id) {
        Ok(coverage) => {
            for line in coverage.lines() {
                println!("{line}");
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}

/// Millionths of a pixel count, in millions with one decimal.
fn mtexels(texels: u64) -> String {
    format!("{:.1}", texels as f64 / 1_000_000.0)
}

/// `label` with the first few of `set`, and how many are left out.
fn names(label: &str, set: &BTreeSet<String>) -> Option<String> {
    const SHOWN: usize = 5;
    if set.is_empty() {
        return None;
    }
    let shown: Vec<&str> = set.iter().take(SHOWN).map(String::as_str).collect();
    let more = set.len() - shown.len();
    Some(if more == 0 {
        format!("  {label}: {}", shown.join(", "))
    } else {
        format!("  {label}: {} ({more} more)", shown.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(cap: u32, textures: usize, texels: u64, capped: u64) -> Cost {
        Cost {
            cap,
            textures,
            texels,
            capped_texels: capped,
            largest: (4096, 2048),
            over_cap: textures,
            ..Cost::default()
        }
    }

    fn coverage() -> Coverage {
        Coverage {
            area: "Ship".into(),
            rooms: 12,
            models: 40,
            materials_named: 10,
            materials_found: 8,
            missing_materials: BTreeSet::from(["resources/a.mat".to_string()]),
            props: Cost {
                missing: BTreeSet::from([
                    "resources/x.dds".to_string(),
                    "resources/y.dds".to_string(),
                ]),
                ..cost(dds::MAX_SIDE, 20, 20 * 4096 * 2048, 20 * 512 * 256)
            },
            spawners_placed: 5,
            spawners_resolved: 4,
            head_materials: 3,
            heads_unresolved: BTreeSet::from(["npc.one: no appearance".to_string()]),
            heads: cost(HEAD_MAX_SIDE, 6, 6 * 2048 * 2048, 6 * 1024 * 1024),
            ..Coverage::default()
        }
    }

    #[test]
    fn the_report_prices_props_and_heads_at_their_own_caps() {
        let lines = coverage().lines();
        assert!(lines[0].contains("12 rooms"), "{lines:?}");
        assert!(
            lines[1].starts_with("materials: 8 in the install, 1 missing, 0 unreadable"),
            "{lines:?}"
        );
        assert!(
            lines[2].starts_with("props at 512 px: 18 textures in the install, 2 missing"),
            "{lines:?}"
        );
        assert!(lines[2].contains("largest 4096x2048"), "{lines:?}");
        assert!(
            lines[3]
                .starts_with("heads: 5 spawners placed, 4 resolved to a head, 3 head materials"),
            "{lines:?}"
        );
        assert!(
            lines[4].starts_with("heads at 1024 px: 6 textures in the install"),
            "{lines:?}"
        );
        // Props: 18 present at 512x256 each; heads: 6 at 1024x1024.
        let (props, heads, total) = coverage().totals();
        assert_eq!(props, 20 * 512 * 256, "{props}");
        assert_eq!(heads, 6 * 1024 * 1024, "{heads}");
        assert!(
            lines[5].contains(&format!("{} Mtexels", mtexels(total))),
            "{lines:?}"
        );
        assert!(lines[5].contains("heads 6.3 at 1024 px"), "{lines:?}");
        assert!(
            lines
                .iter()
                .any(|line| line == "  materials not in the install: resources/a.mat"),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("prop textures not in the install: resources/x.dds")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("spawners with no head: npc.one")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_clean_area_prints_only_the_counts() {
        let clean = Coverage {
            materials_found: 10,
            missing_materials: BTreeSet::new(),
            heads_unresolved: BTreeSet::new(),
            props: cost(dds::MAX_SIDE, 20, 20 * 512, 20 * 512),
            heads: cost(HEAD_MAX_SIDE, 4, 4 * 1024, 4 * 1024),
            ..coverage()
        };
        let lines = clean.lines();
        assert_eq!(lines.len(), 6, "{lines:?}");
        assert!(lines[2].starts_with("props at 512 px: 20 textures in the install, 0 missing"));
    }

    #[test]
    fn only_the_maps_the_viewer_decodes_are_counted() {
        let material = |alpha: &str| {
            mat::Material::read(&format!(
                r#"<Material><Derived>Uber</Derived><AlphaMode>{alpha}</AlphaMode>
                <input><semantic>DiffuseMap</semantic><type>texture</type><value>\art\body_d</value></input>
                <input><semantic>GlossMap</semantic><type>texture</type><value>\art\body_s</value></input>
                <input><semantic>RotationMap1</semantic><type>texture</type><value>\art\body_r</value></input>
                <input><semantic>BumpMap</semantic><type>texture</type><value>\art\body_n</value></input>
                <input><semantic>AnimatedWrinkleMap</semantic><type>texture</type><value>\art\body_w</value></input>
                </Material>"#
            ))
            .unwrap()
        };
        // Tested: the rotation map is the opacity, so it is decoded too.
        let tested = decoded_textures(&material("Test"));
        assert_eq!(tested.len(), 3, "{tested:?}");
        assert!(tested.contains("resources/art/body_d.dds"), "{tested:?}");
        assert!(tested.contains("resources/art/body_s.dds"), "{tested:?}");
        assert!(tested.contains("resources/art/body_r.dds"), "{tested:?}");
        // Opaque: the rotation map is never read, and neither are the maps
        // the viewer has no use for.
        let opaque = decoded_textures(&material("None"));
        assert_eq!(opaque.len(), 2, "{opaque:?}");
        assert!(
            opaque.iter().all(|path| !path.contains("_r.dds")),
            "{opaque:?}"
        );
        assert!(
            opaque.iter().all(|path| !path.contains("_n.dds")),
            "{opaque:?}"
        );
        assert!(
            opaque.iter().all(|path| !path.contains("_w.dds")),
            "{opaque:?}"
        );
    }

    #[test]
    fn a_long_list_says_how_many_it_leaves_out() {
        let many: BTreeSet<String> = (0..8).map(|i| format!("textures/{i}.dds")).collect();
        let line = names("missing", &many).unwrap();
        assert!(line.contains("(3 more)"), "{line}");
        assert!(!line.contains("textures/5.dds"), "{line}");
    }
}
