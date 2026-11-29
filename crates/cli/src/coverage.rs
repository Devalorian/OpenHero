//! `tor materials <area id>`: an area's models, materials and textures,
//! counted and checked against the install without drawing anything. It
//! reads each model and each material, and only the header of each
//! texture, so a whole ship's coverage takes seconds and no GPU. With a
//! texel budget it projects what a run inside that budget would hold, and
//! with `--json` it prints the same numbers for a script or a patch diff.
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
use swtor_world::appearance::{HEAD_MAX_SIDE, creature_heads, head_index, listed};
use swtor_world::catalog::PrototypeCatalog;
use swtor_world::materials::recolour_candidates;
use swtor_world::spawners::{Spawner, spawners_in_room};
use tor_vfs::Install;

use crate::json;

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
    /// The size read from each texture's header, by path, for projecting a
    /// run's budget without reading them again.
    pub sizes: BTreeMap<String, (u32, u32)>,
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
                    self.sizes.insert(path.clone(), (width, height));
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
        Ok(material) => {
            let mut textures = decoded_textures(&material);
            // A recolourable material's two palette maps are decoded too,
            // so its diffuse can be shifted to its own hues. They sit
            // beside the diffuse, which is where the `.mat`'s bare name
            // leaves them.
            if let (Some(settings), Some(diffuse)) =
                (material.surface_maps().recolour, material.diffuse())
            {
                let diffuse_path = mat::full_path(diffuse);
                for name in [&settings.palette_map, &settings.mask_map] {
                    let found = recolour_candidates(&diffuse_path, name)
                        .into_iter()
                        .find(|path| install.read_prefix(path, 4).is_some());
                    if let Some(path) = found {
                        textures.insert(path);
                    }
                }
            }
            Read::Textures {
                diffuse: material.diffuse().is_some(),
                textures,
            }
        }
        Err(e) => Read::Unreadable(e.to_string()),
    }
}

/// The maps the viewer decodes for a material, and only those: the diffuse
/// as its colour, the gloss as roughness, and the rotation map, which is
/// both the normal map of every material that names one and the opacity of
/// a tested or blended one. A recolourable material's palette maps are
/// added by [`read_material`], which can look for them. A material names
/// other maps (wrinkles and the like) that the viewer never reads, so
/// counting them would overstate what a run loads.
fn decoded_textures(material: &mat::Material) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(diffuse) = material.diffuse() {
        out.insert(mat::full_path(diffuse));
    }
    if let Some(gloss) = material.texture("GlossMap") {
        out.insert(mat::full_path(gloss));
    }
    if let Some(rotation) = material
        .texture("RotationMap1")
        .or_else(|| material.texture("RotationMap"))
    {
        out.insert(mat::full_path(rotation));
    }
    out
}

/// The models a sweep reads, by install path: a prop placed in several of an
/// area's rooms, or shared between areas (a door, a crate, a ship), is read
/// once instead of once per area. Only the material names it carries are
/// kept, not its geometry, so a sweep's cache stays small however many areas
/// it covers. `tor materials` reads one area and builds its own; `tor palette
/// --areas` shares one across the sweep. What could not be used is remembered
/// too, so a missing or broken model is not looked for again in the next area.
#[derive(Default)]
pub struct Models {
    read: BTreeMap<String, Result<Vec<String>, String>>,
}

impl Models {
    /// `file`'s material names, read the first time an area places it and
    /// reused after. `read` is only called for a path this sweep has not seen
    /// yet; it returns the file's bytes, why they could not be read, or `None`
    /// when the install does not hold the file.
    fn materials(
        &mut self,
        file: &str,
        read: impl FnOnce() -> Option<Result<Vec<u8>, String>>,
    ) -> &Result<Vec<String>, String> {
        if !self.read.contains_key(file) {
            let parsed = match read() {
                Some(Ok(bytes)) => gr2::materials(&bytes).map_err(|e| e.to_string()),
                Some(Err(e)) => Err(e.to_string()),
                None => Err("not in the install".to_string()),
            };
            self.read.insert(file.to_string(), parsed);
        }
        &self.read[file]
    }
}

/// What an area's material and texture coverage came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Every material the area places, by install path: its models' own and
    /// the ones its creatures' heads use, readable or not. `tor palette
    /// --area` probes these.
    pub material_paths: BTreeSet<String>,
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

impl Coverage {
    /// The texels a run with `budget` would hold, walking the props then the
    /// heads in path order. A run decodes in draw order, so which maps lose
    /// detail here is an estimate; the total is the cost either way.
    pub fn under_budget(&self, budget: usize) -> Budget {
        let mut out = Budget {
            budget,
            ..Budget::default()
        };
        for cost in [&self.props, &self.heads] {
            for (width, height) in cost.sizes.values() {
                let (capped_width, capped_height) = dds::capped_size(*width, *height, cost.cap);
                let (width, height) =
                    dds::fit_size(capped_width, capped_height, out.texels as usize, budget);
                if (width, height) != (capped_width, capped_height) {
                    out.shrunk += 1;
                }
                if (width, height) == (1, 1) {
                    out.one_texel += 1;
                }
                out.texels += u64::from(width) * u64::from(height);
            }
        }
        out
    }

    /// One line for a projected budget.
    pub fn budget_line(&self, budget: &Budget) -> String {
        format!(
            "at a budget of {}: {} Mtexels would be decoded, {} textures shrunk, {} down to a single texel (props then heads in path order; the viewer decodes in draw order, so which ones shrink is an estimate)",
            mtexels(budget.budget as u64),
            mtexels(budget.texels),
            budget.shrunk,
            budget.one_texel
        )
    }

    /// The same numbers as [`Coverage::lines`], for a script or a diff
    /// between two game builds.
    pub fn json(&self) -> String {
        let (props, heads, total) = self.totals();
        format!(
            "{{\"area\":{},\"rooms\":{},\"models\":{},\"materials\":{{\"named\":{},\"found\":{},\"missing\":{},\"unreadable\":{},\"without_diffuse\":{}}},\"props\":{},\"heads\":{},\"spawners\":{{\"placed\":{},\"resolved\":{},\"materials\":{}}},\"totals\":{{\"props\":{props},\"heads\":{heads},\"total\":{total}}}}}",
            json::str(&self.area),
            self.rooms,
            self.models,
            self.materials_named,
            self.materials_found,
            json::list(&self.missing_materials),
            json::list(&self.unreadable_materials),
            json::list(&self.materials_without_diffuse),
            self.props.json(),
            self.heads.json(),
            self.spawners_placed,
            self.spawners_resolved,
            self.head_materials
        )
    }
}

impl Cost {
    /// This group's numbers as JSON.
    pub fn json(&self) -> String {
        format!(
            "{{\"cap\":{},\"textures\":{},\"present\":{},\"missing\":{},\"unreadable\":{},\"largest\":[{},{}],\"over_cap\":{},\"texels\":{},\"capped_texels\":{}}}",
            self.cap,
            self.textures,
            self.present(),
            json::list(&self.missing),
            json::list(&self.unreadable),
            self.largest.0,
            self.largest.1,
            self.over_cap,
            self.texels,
            self.capped_texels
        )
    }
}

/// Every model an area places and the materials those models name, plus
/// every creature it spawns and the head that spawner resolves to: the
/// textures of both, priced at the caps the viewer decodes them at.
pub fn collect(install: &Install, id: &str, models: &mut Models) -> Result<Coverage, String> {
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
    let mut model_files: BTreeSet<String> = BTreeSet::new();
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
            // Already read for this area: the sweep's cache has it.
            if !model_files.insert(file.to_ascii_lowercase()) {
                continue;
            }
            let read = || {
                install.read(&file).map(|bytes| {
                    bytes
                        .map(|bytes| bytes.into_owned())
                        .map_err(|e| e.to_string())
                })
            };
            match models.materials(&file, read) {
                Ok(names) => {
                    out.models += 1;
                    material_names.extend(names.iter().cloned());
                }
                Err(e) => {
                    out.unreadable_models.insert(format!("{file}: {e}"));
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
    out.material_paths = materials.keys().cloned().collect();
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
    let index = match head_index(install) {
        Ok(index) => Some(index),
        Err(e) => {
            out.heads_unresolved.insert(format!("head index: {e}"));
            None
        }
    };
    let catalog = PrototypeCatalog::new(install);
    let heads = creature_heads(install, &catalog, index.as_ref(), spawners);
    out.spawners_placed = heads.placed;
    out.heads_unresolved
        .extend(heads.unresolved.iter().cloned());
    let mut head_textures: BTreeSet<String> = BTreeSet::new();
    let mut head_materials: BTreeSet<String> = BTreeSet::new();
    for (name, head) in &heads.resolved {
        let Some(path) = head.material.clone() else {
            out.heads_unresolved
                .insert(format!("{name}: the head names no material"));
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
                    .insert(format!("{name}: {path} is not in the install"));
            }
            Read::Unreadable(e) => {
                out.heads_unresolved.insert(format!("{name}: {path}: {e}"));
            }
        }
    }
    out.head_materials = head_materials.len();
    out.heads.price(install, &head_textures, HEAD_MAX_SIDE);
}

/// The report, printed; exits non-zero when the area has no `area.dat`.
/// `budget` is in texels; `json` prints the same numbers for a script.
pub fn show(install: &Install, id: &str, json: bool, budget: Option<usize>) {
    let mut models = Models::default();
    match collect(install, id, &mut models) {
        Ok(coverage) => {
            if json {
                println!("{}", coverage.json());
                return;
            }
            for line in coverage.lines() {
                println!("{line}");
            }
            if let Some(budget) = budget {
                println!("{}", coverage.budget_line(&coverage.under_budget(budget)));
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
    if set.is_empty() {
        return None;
    }
    Some(format!("  {label}: {}", listed(set)))
}

/// What a run with a texel budget would hold: the viewer shrinks past the
/// budget rather than dropping a map, so this is a projection of the cost,
/// not of which texture loses detail.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Budget {
    pub budget: usize,
    /// The texels the run would hold at the end.
    pub texels: u64,
    /// Textures decoded smaller than their cap because of the budget.
    pub shrunk: usize,
    /// Textures that would come down to a single texel.
    pub one_texel: usize,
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
        // Opaque: the rotation map is still the normal map, so it is read;
        // the maps the viewer has no use for are not.
        let opaque = decoded_textures(&material("None"));
        assert_eq!(opaque.len(), 3, "{opaque:?}");
        assert!(
            opaque.iter().any(|path| path.contains("_r.dds")),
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
    fn a_budget_projects_what_a_run_would_hold() {
        let mut cov = coverage();
        cov.props.sizes = BTreeMap::from([
            ("props/a.dds".to_string(), (512u32, 512u32)),
            ("props/b.dds".to_string(), (512, 512)),
        ]);
        cov.heads.sizes = BTreeMap::from([("heads/c.dds".to_string(), (1024, 1024))]);
        let roomy = cov.under_budget(4_000_000);
        assert_eq!(roomy.shrunk, 0, "{roomy:?}");
        assert_eq!(roomy.texels, 2 * 512 * 512 + 1024 * 1024);

        // A million texels cannot hold the head at its cap, so it halves.
        let tight = cov.under_budget(1_000_000);
        assert_eq!(tight.shrunk, 1, "{tight:?}");
        assert!(tight.texels <= 1_000_000, "{tight:?}");

        // No room at all leaves a texel each rather than nothing.
        let none = cov.under_budget(0);
        assert_eq!(none.texels, 3, "{none:?}");
        assert_eq!(none.one_texel, 3, "{none:?}");
        assert!(
            cov.budget_line(&none)
                .contains("3 textures shrunk, 3 down to a single texel"),
            "{}",
            cov.budget_line(&none)
        );
    }

    /// A `.gr2` whose one material name is readable and whose mesh table
    /// points past the end of the file: enough for [`gr2::materials`], which
    /// is all the cache reads, but not for a whole model. Laid out the way the
    /// library's own `.gr2` tests lay it out.
    fn material_names_file(material: &str) -> Vec<u8> {
        let mut f = vec![0u8; 0x70];
        f[0..4].copy_from_slice(b"GAWB");
        f[4..8].copy_from_slice(&4u32.to_le_bytes());
        f[8..12].copy_from_slice(&3u32.to_le_bytes());
        f[0x18..0x1a].copy_from_slice(&1u16.to_le_bytes()); // one mesh
        f[0x1a..0x1c].copy_from_slice(&1u16.to_le_bytes()); // one material
        f[0x54..0x58].copy_from_slice(&0x4000_0000u32.to_le_bytes()); // past the end
        let table = f.len() as u32;
        f[0x58..0x5c].copy_from_slice(&table.to_le_bytes());
        f.extend((table + 4).to_le_bytes());
        f.extend(material.as_bytes());
        f.push(0);
        f
    }

    #[test]
    fn a_model_s_material_names_are_kept_and_read_once() {
        let file = "resources/world/models/gate.gr2";
        let bytes = material_names_file(r"\art\gate");
        let mut models = Models::default();
        let mut reads = 0;
        // Two areas placing the same prop: the first reads the file, the
        // second gets the names it already has.
        for _ in 0..2 {
            let names = models.materials(file, || {
                reads += 1;
                Some(Ok(bytes.clone()))
            });
            assert_eq!(names, &Ok(vec![r"\art\gate".to_string()]));
        }
        assert_eq!(reads, 1);
        assert_eq!(models.read.len(), 1);
    }

    #[test]
    fn a_model_that_does_not_parse_is_not_read_again() {
        let mut models = Models::default();
        let mut reads = 0;
        let file = "resources/world/models/gate.gr2";
        // Bytes this reader does not know: the error is remembered with the
        // read, so every area after the first gets the same answer without
        // touching the install again.
        for _ in 0..2 {
            let outcome = models.materials(file, || {
                reads += 1;
                Some(Ok(b"not a model".to_vec()))
            });
            assert!(outcome.is_err(), "{outcome:?}");
        }
        assert_eq!(reads, 1);
        assert_eq!(models.read.len(), 1);
    }

    #[test]
    fn a_model_the_install_lacks_is_not_looked_for_in_every_area() {
        let mut models = Models::default();
        let mut asks = 0;
        for _ in 0..2 {
            let outcome = models.materials("resources/world/models/gone.gr2", || {
                asks += 1;
                None
            });
            assert_eq!(outcome, &Err("not in the install".to_string()));
        }
        assert_eq!(asks, 1);
    }

    #[test]
    fn a_long_list_says_how_many_it_leaves_out() {
        let many: BTreeSet<String> = (0..8).map(|i| format!("textures/{i}.dds")).collect();
        let line = names("missing", &many).unwrap();
        assert!(line.contains("(3 more)"), "{line}");
        assert!(!line.contains("textures/5.dds"), "{line}");
    }
}
