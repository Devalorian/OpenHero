//! `tor palette`: a recolourable material's palette, its mask and the hue it
//! gives its diffuse, printed headlessly so the model this project uses can be
//! checked against real art before anything is drawn.
//!
//! Two ways in: one material by name or path, or `--area` for every
//! recolourable material an area places, one line each, with the ones whose
//! numbers look wrong named at the end. Both print each part of the model
//! rather than a verdict — the numbers as offsets, red and blue for the two
//! palettes, the palette map read left to right — because each is a guess read
//! off KJK's field names. Nothing here needs a window or a GPU.

use fmt_swtor::dds;
use fmt_swtor::mat::{self, SurfacePalette};
use swtor_world::materials::recolour_candidates;
use swtor_world::palette::{self, Recolour};
use tor_vfs::Install;

use crate::coverage;

/// One material: `tor palette <mat name|path>`.
pub fn show(install: &Install, name: &str) {
    let Some(path) = mat::install_path(name) else {
        println!(
            "{name}: not a material name or path (an area's materials: tor palette --area <area id>)"
        );
        return;
    };
    match probe(install, &path) {
        Probe::Missing => println!("{path}: not in the install"),
        Probe::Broken(why) => println!("{path}: {why}"),
        Probe::Plain(shader) => {
            println!("{path}");
            println!("  shader: {shader}");
            println!("  not recolourable: it names no palette map, mask map or palette numbers");
        }
        Probe::Recoloured(one) => one.dump(),
    }
}

/// Every recolourable material an area places: `tor palette --area <id>`. Each
/// gets a line; `all` gives each the full dump. The ones whose numbers or mask
/// raise a doubt are repeated at the end, so a whole area can be judged at
/// once.
pub fn area(install: &Install, id: &str, all: bool) {
    let coverage = match coverage::collect(install, id) {
        Ok(coverage) => coverage,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    };
    let mut recolourable = Vec::new();
    let mut plain = 0;
    let mut not_read = Vec::new();
    for path in &coverage.material_paths {
        match probe(install, path) {
            Probe::Recoloured(one) => recolourable.push(*one),
            Probe::Plain(_) => plain += 1,
            Probe::Missing => not_read.push(format!("{path}: not in the install")),
            Probe::Broken(why) => not_read.push(format!("{path}: {why}")),
        }
    }
    println!(
        "{id}: {} materials placed, {} recolourable, {plain} not",
        coverage.material_paths.len(),
        recolourable.len()
    );
    for one in &recolourable {
        if all {
            one.dump();
            println!();
        } else {
            println!("{}", one.line());
        }
    }
    let doubtful: Vec<(&One, Vec<String>)> = recolourable
        .iter()
        .map(|one| (one, one.doubts()))
        .filter(|(_, doubts)| !doubts.is_empty())
        .collect();
    if doubtful.is_empty() {
        println!(
            "none of the {} recolourable materials raise a doubt: each mask covers some texels and reads red and blue, and each palette either shifts or takes a palette map",
            recolourable.len()
        );
    } else {
        println!();
        println!("{} to look at:", doubtful.len());
        for (one, doubts) in &doubtful {
            println!("  {}  {}", one.path, doubts.join("; "));
        }
    }
    if !not_read.is_empty() {
        println!();
        println!("{} not read:", not_read.len());
        for line in &not_read {
            println!("  {line}");
        }
    }
    println!();
    println!(
        "[verify] the palette's numbers as offsets, the mask's red and blue, and the palette map's left-to-right order are read from KJK's field names, not from a decoded shader."
    );
}

/// What reading a material found.
enum Probe {
    Missing,
    Broken(String),
    /// Read, but with nothing to recolour; the shader it uses.
    Plain(String),
    Recoloured(Box<One>),
}

/// A recolourable material, read: the numbers, the maps it names, the ones the
/// install has decoded, and what they do to the diffuse.
struct One {
    path: String,
    shader: String,
    skin: bool,
    palettes: [SurfacePalette; 2],
    diffuse_path: String,
    /// The candidate found for each map, if any, and every candidate looked
    /// for when there is none.
    palette_path: Option<String>,
    palette_candidates: Vec<String>,
    mask_path: Option<String>,
    mask_candidates: Vec<String>,
    palette_map: Option<dds::Decoded>,
    mask: Option<dds::Decoded>,
    diffuse: Option<dds::Decoded>,
    measured: Option<palette::Measured>,
}

impl One {
    /// The full dump: everything the model reads and what it does.
    fn dump(&self) {
        println!("{}", self.path);
        println!("  shader: {}", self.shader);
        println!(
            "  recolourable{}",
            if self.skin {
                ", with the skin saturation rule"
            } else {
                ""
            }
        );
        for (i, palette) in self.palettes.iter().enumerate() {
            println!(
                "  palette {}: hue {:+.4} turns, saturation {:+.4}, brightness {:+.4}, contrast {:+.4}",
                i + 1,
                palette.hue,
                palette.saturation,
                palette.brightness,
                palette.contrast
            );
            println!(
                "             specular {:?}, metallic specular {:?}",
                palette.specular, palette.metallic_specular
            );
        }
        println!("  diffuse: {}", self.diffuse_path);
        self.map_line(
            "palette map",
            &self.palette_path,
            &self.palette_candidates,
            self.palette_map.as_ref(),
        );
        self.map_line(
            "mask map",
            &self.mask_path,
            &self.mask_candidates,
            self.mask.as_ref(),
        );
        if let Some(map) = &self.palette_map {
            let colours: Vec<String> = (0..=4)
                .map(|step| {
                    let along = step as f32 / 4.0;
                    let [r, g, b, _] = palette::along_palette_map(map, along);
                    format!(
                        "{along:.2}: rgb({r},{g},{b}) hue {:.0}°",
                        palette::hue_degrees([r, g, b])
                    )
                })
                .collect();
            println!(
                "  palette map {}x{}, left to right: {}",
                map.width,
                map.height,
                colours.join(", ")
            );
        }
        let (Some(mask), Some(measured)) = (&self.mask, &self.measured) else {
            println!("  cannot measure the shift: the diffuse or the mask is not readable");
            self.doubts_line();
            return;
        };
        let texels = measured.texels.max(1) as f64;
        match &self.diffuse {
            Some(diffuse) => println!(
                "  diffuse {}x{}, mask {}x{}",
                diffuse.width, diffuse.height, mask.width, mask.height
            ),
            None => println!("  mask {}x{}", mask.width, mask.height),
        }
        let [r, g, b, a] = measured.mask;
        println!(
            "  mask channels, min/mean/max: r {}/{}/{}, g {}/{}/{}, b {}/{}/{}, a {}/{}/{}",
            r.min, r.mean, r.max, g.min, g.mean, g.max, b.min, b.mean, b.max, a.min, a.mean, a.max
        );
        for (i, covered) in measured.covered.iter().enumerate() {
            println!(
                "  palette {} covers {covered} texels ({:.1}%)",
                i + 1,
                *covered as f64 * 100.0 / texels
            );
        }
        println!(
            "  mean hue of the covered texels: {:.0}° -> {:.0}°",
            measured.before_degrees, measured.after_degrees
        );
        for example in &measured.examples {
            let (x, y) = example.at;
            println!(
                "    ({x},{y}) mask {:?} rgb {:?} -> {:?}",
                example.mask, example.before, example.after
            );
        }
        self.doubts_line();
        println!(
            "  [verify] the palette's numbers as offsets, the mask's red and blue, and the palette map's left-to-right order are read from KJK's field names, not from a decoded shader."
        );
    }

    /// One line for the area sweep: what the mask covers and the hue it gives,
    /// with any doubt after it.
    fn line(&self) -> String {
        let mut line = format!("{}  {}", self.path, self.shader);
        match (&self.mask, &self.measured) {
            (Some(mask), Some(measured)) => {
                let texels = measured.texels.max(1) as f64;
                line.push_str(&format!(
                    "  mask {}x{}  covers {:.0}%/{:.0}%  hue {:.0}° -> {:.0}°",
                    mask.width,
                    mask.height,
                    measured.covered[0] as f64 * 100.0 / texels,
                    measured.covered[1] as f64 * 100.0 / texels,
                    measured.before_degrees,
                    measured.after_degrees
                ));
            }
            _ => line.push_str("  not measured"),
        }
        let doubts = self.doubts();
        if !doubts.is_empty() {
            line.push_str(&format!("  [{}]", doubts.join("; ")));
        }
        line
    }

    /// Every reason to look at this material by hand, named.
    fn doubts(&self) -> Vec<String> {
        let mut doubts = Vec::new();
        if self.palette_path.is_none() {
            doubts.push("palette map not in the install".to_string());
        }
        if self.mask_path.is_none() {
            doubts.push("mask map not in the install".to_string());
        }
        match (&self.mask, &self.measured) {
            (Some(_), Some(measured)) => {
                let found = palette::doubts(
                    measured,
                    &self.palettes,
                    // A material that names a palette map but whose file is
                    // missing has already been named above; it is not also
                    // shifting nothing by accident.
                    self.palette_path.is_some(),
                );
                doubts.extend(found.into_iter().map(|doubt| doubt.text().to_string()));
            }
            (None, _) if self.mask_path.is_some() => {
                doubts.push("mask not decodable, so nothing was measured".to_string());
            }
            _ => {}
        }
        doubts
    }

    fn doubts_line(&self) {
        let doubts = self.doubts();
        if doubts.is_empty() {
            println!("  no doubt: the mask applies, reads red and blue, and the palettes shift");
        } else {
            println!("  to look at: {}", doubts.join("; "));
        }
    }

    fn map_line(
        &self,
        what: &str,
        path: &Option<String>,
        candidates: &[String],
        decoded: Option<&dds::Decoded>,
    ) {
        match (path, decoded) {
            (Some(path), Some(map)) => println!("  {what}: {path} ({}x{})", map.width, map.height),
            (Some(path), None) => println!("  {what}: {path} (not decodable)"),
            (None, _) => println!(
                "  {what}: not in the install (looked for {})",
                candidates.join(", ")
            ),
        }
    }
}

fn probe(install: &Install, path: &str) -> Probe {
    let bytes = match install.read(path) {
        None => return Probe::Missing,
        Some(Err(e)) => return Probe::Broken(format!("unreadable: {e}")),
        Some(Ok(bytes)) => bytes,
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Probe::Broken("not a text material".into());
    };
    let material = match mat::Material::read(text) {
        Ok(material) => material,
        Err(e) => return Probe::Broken(e.to_string()),
    };
    let shader = if material.derived.is_empty() {
        "(none named)".to_string()
    } else {
        material.derived.clone()
    };
    let Some(settings) = material.surface_maps().recolour else {
        return Probe::Plain(shader);
    };
    let Some(diffuse_name) = material.diffuse() else {
        return Probe::Broken("no diffuse map, so there is nothing to shift".into());
    };
    let diffuse_path = mat::full_path(diffuse_name);
    let (palette_path, palette_candidates) = found(install, &diffuse_path, &settings.palette_map);
    let (mask_path, mask_candidates) = found(install, &diffuse_path, &settings.mask_map);
    let mask = mask_path.as_deref().and_then(|path| decode(install, path));
    let palette_map = palette_path
        .as_deref()
        .and_then(|path| decode(install, path));
    let diffuse = decode(install, &diffuse_path);
    let measured = match (&diffuse, &mask) {
        (Some(diffuse), Some(mask)) => Some(palette::measure(
            diffuse,
            &Recolour {
                palettes: settings.palettes,
                palette_map: palette_map.as_ref(),
                mask,
            },
            5,
        )),
        _ => None,
    };
    Probe::Recoloured(Box::new(One {
        path: path.to_string(),
        shader,
        skin: settings.skin,
        palettes: settings.palettes,
        diffuse_path,
        palette_path,
        palette_candidates,
        mask_path,
        mask_candidates,
        palette_map,
        mask,
        diffuse,
        measured,
    }))
}

/// The first candidate of `name` that is in the install, with every candidate
/// looked for so a missing one can be named.
fn found(install: &Install, diffuse: &str, name: &str) -> (Option<String>, Vec<String>) {
    let candidates = recolour_candidates(diffuse, name);
    for candidate in &candidates {
        if install.read_prefix(candidate, 4).is_some() {
            return (Some(candidate.clone()), candidates);
        }
    }
    (None, candidates)
}

fn decode(install: &Install, path: &str) -> Option<dds::Decoded> {
    let bytes = install.read(path)?;
    let bytes = bytes.ok()?;
    dds::read(&bytes).ok()
}
