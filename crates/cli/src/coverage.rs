//! `tor materials <area id>`: an area's models, materials and textures,
//! counted and checked against the install without drawing anything. It
//! reads each model and each material, and only the header of each
//! texture, so a whole ship's coverage takes seconds and no GPU.
//!
//! The cap it reports is the viewer's (`fmt_swtor::dds::MAX_SIDE`), so the
//! cost printed here is the cost the viewer pays.

use std::collections::BTreeSet;

use fmt_swtor::{area, dds, gr2, mat};
use tor_vfs::Install;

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
    /// Textures the materials reference, and the ones that are not there.
    pub textures: usize,
    pub missing_textures: BTreeSet<String>,
    pub unreadable_textures: BTreeSet<String>,
    /// The largest texture seen, and how many are over the viewer's cap.
    pub largest: (u32, u32),
    pub over_cap: usize,
    /// Texels as stored, and as the viewer would decode them.
    pub texels: u64,
    pub capped_texels: u64,
}

impl Coverage {
    /// Textures that are in the install and readable.
    fn textures_present(&self) -> usize {
        self.textures
            .saturating_sub(self.missing_textures.len() + self.unreadable_textures.len())
    }

    /// The report, a line at a time, so the command prints it and a test can
    /// check it without an install.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![
            format!(
                "{}: {} rooms, {} models read, {} materials named, {} textures referenced",
                self.area, self.rooms, self.models, self.materials_named, self.textures
            ),
            format!(
                "materials: {} in the install, {} missing, {} unreadable",
                self.materials_found,
                self.missing_materials.len(),
                self.unreadable_materials.len()
            ),
            format!(
                "textures: {} in the install, {} missing, {} unreadable",
                self.textures_present(),
                self.missing_textures.len(),
                self.unreadable_textures.len()
            ),
            format!(
                "cost at the {} px cap: {} Mtexels becomes {} Mtexels; {} of {} over the cap; largest {}x{}",
                dds::MAX_SIDE,
                mtexels(self.texels),
                mtexels(self.capped_texels),
                self.over_cap,
                self.textures_present(),
                self.largest.0,
                self.largest.1
            ),
        ];
        for (label, set) in [
            ("rooms not read", &self.rooms_not_read),
            ("models not read", &self.unreadable_models),
            ("materials not in the install", &self.missing_materials),
            ("materials not read", &self.unreadable_materials),
            ("materials with no diffuse", &self.materials_without_diffuse),
            ("textures not in the install", &self.missing_textures),
            ("textures not read", &self.unreadable_textures),
        ] {
            if let Some(line) = names(label, set) {
                out.push(line);
            }
        }
        out
    }
}

/// Every model an area places, the materials those models name, and the
/// textures those materials reference, checked against the install.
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
        ..Coverage::default()
    };
    let mut material_names: BTreeSet<String> = BTreeSet::new();
    let mut models: BTreeSet<String> = BTreeSet::new();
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
    let mut textures: BTreeSet<String> = BTreeSet::new();
    for name in &material_names {
        let Some(path) = mat::install_path(name) else {
            out.unreadable_materials
                .insert(format!("{name}: not a path"));
            continue;
        };
        match install.read(&path) {
            Some(Ok(bytes)) => match std::str::from_utf8(&bytes) {
                Ok(text) => match mat::Material::read(text) {
                    Ok(material) => {
                        out.materials_found += 1;
                        if material.diffuse().is_none() {
                            out.materials_without_diffuse.insert(path.clone());
                        }
                        textures.extend(
                            material
                                .textures()
                                .into_iter()
                                .map(|(_, texture)| mat::full_path(texture)),
                        );
                    }
                    Err(e) => {
                        out.unreadable_materials.insert(format!("{path}: {e}"));
                    }
                },
                Err(_) => {
                    out.unreadable_materials.insert(format!("{path}: not text"));
                }
            },
            Some(Err(e)) => {
                out.unreadable_materials.insert(format!("{path}: {e}"));
            }
            None => {
                out.missing_materials.insert(path);
            }
        }
    }
    out.textures = textures.len();
    for path in &textures {
        // A texture's header is all a size needs, so nothing is decoded and
        // only the first bytes of a compressed entry are inflated.
        let header = match install.read_prefix(path, 148) {
            Some(Ok(header)) => header,
            Some(Err(e)) => {
                out.unreadable_textures.insert(format!("{path}: {e}"));
                continue;
            }
            None => {
                out.missing_textures.insert(path.clone());
                continue;
            }
        };
        match dds::size(&header) {
            Ok((width, height)) => {
                out.largest = (out.largest.0.max(width), out.largest.1.max(height));
                out.texels += u64::from(width) * u64::from(height);
                let (capped_width, capped_height) = dds::capped_size(width, height, dds::MAX_SIDE);
                out.capped_texels += u64::from(capped_width) * u64::from(capped_height);
                if width.max(height) > dds::MAX_SIDE {
                    out.over_cap += 1;
                }
            }
            Err(e) => {
                out.unreadable_textures.insert(format!("{path}: {e}"));
            }
        }
    }
    Ok(out)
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

    fn coverage() -> Coverage {
        Coverage {
            area: "Ship".into(),
            rooms: 12,
            models: 40,
            materials_named: 10,
            materials_found: 8,
            missing_materials: BTreeSet::from(["resources/a.mat".to_string()]),
            textures: 20,
            missing_textures: BTreeSet::from([
                "resources/x.dds".to_string(),
                "resources/y.dds".to_string(),
            ]),
            largest: (4096, 2048),
            over_cap: 18,
            texels: 20 * 4096 * 2048,
            capped_texels: 20 * 512 * 256,
            ..Coverage::default()
        }
    }

    #[test]
    fn the_report_counts_what_is_there_and_what_is_not() {
        let lines = coverage().lines();
        assert!(lines[0].contains("12 rooms"), "{lines:?}");
        assert!(
            lines[1].starts_with("materials: 8 in the install, 1 missing, 0 unreadable"),
            "{lines:?}"
        );
        assert!(
            lines[2].starts_with("textures: 18 in the install, 2 missing"),
            "{lines:?}"
        );
        assert!(lines[3].contains("512 px cap"), "{lines:?}");
        assert!(lines[3].contains("largest 4096x2048"), "{lines:?}");
        assert!(
            lines
                .iter()
                .any(|line| line == "  materials not in the install: resources/a.mat"),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("textures not in the install: resources/x.dds")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_clean_area_prints_only_the_counts() {
        let clean = Coverage {
            materials_found: 10,
            missing_materials: BTreeSet::new(),
            missing_textures: BTreeSet::new(),
            ..coverage()
        };
        let lines = clean.lines();
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[2].starts_with("textures: 20 in the install, 0 missing"));
    }

    #[test]
    fn a_long_list_says_how_many_it_leaves_out() {
        let many: BTreeSet<String> = (0..8).map(|i| format!("textures/{i}.dds")).collect();
        let line = names("missing", &many).unwrap();
        assert!(line.contains("(3 more)"), "{line}");
        assert!(!line.contains("textures/5.dds"), "{line}");
    }
}
