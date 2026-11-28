//! `tor palette <mat name|path>`: one recolourable material's palette, its
//! mask and the hue it gives its diffuse, printed headlessly so the model this
//! project uses can be checked against real art before anything is drawn.
//!
//! The model is a guess read off KJK's field names, so the probe prints each
//! part of it rather than a verdict: the numbers as offsets, red and blue for
//! the two palettes, the palette map read left to right, and the mean hue of
//! the texels a palette touches before and after. Nothing here needs a window
//! or a GPU.

use fmt_swtor::{dds, mat};
use swtor_world::materials::recolour_candidates;
use swtor_world::palette::{self, Recolour};
use tor_vfs::Install;

pub fn show(install: &Install, name: &str) {
    let Some(path) = mat::install_path(name) else {
        println!("{name}: not a material name or path");
        return;
    };
    let bytes = match install.read(&path) {
        None => {
            println!("{path}: not in the install");
            return;
        }
        Some(Err(e)) => {
            println!("{path}: unreadable: {e}");
            return;
        }
        Some(Ok(bytes)) => bytes,
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        println!("{path}: not a text material");
        return;
    };
    let material = match mat::Material::read(text) {
        Ok(material) => material,
        Err(e) => {
            println!("{path}: {e}");
            return;
        }
    };
    let shader = if material.derived.is_empty() {
        "(none named)"
    } else {
        &material.derived
    };
    println!("{path}");
    println!("  shader: {shader}");
    let Some(settings) = material.surface_maps().recolour else {
        println!("  not recolourable: it names no palette map, mask map or palette numbers");
        return;
    };
    println!(
        "  recolourable{}",
        if settings.skin {
            ", with the skin saturation rule"
        } else {
            ""
        }
    );
    for (i, palette) in settings.palettes.iter().enumerate() {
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
    let Some(diffuse_name) = material.diffuse() else {
        println!("  no diffuse map, so there is nothing to shift");
        return;
    };
    let diffuse_path = mat::full_path(diffuse_name);
    println!("  diffuse: {diffuse_path}");
    let palette_path = found(install, &diffuse_path, &settings.palette_map, "palette map");
    let mask_path = found(install, &diffuse_path, &settings.mask_map, "mask map");
    let diffuse = decode(install, &diffuse_path);
    let mask = mask_path.as_deref().and_then(|path| decode(install, path));
    let map = palette_path
        .as_deref()
        .and_then(|path| decode(install, path));
    if let Some(map) = &map {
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
    let (Some(diffuse), Some(mask)) = (diffuse, mask) else {
        println!("  cannot measure the shift: the diffuse or the mask is not readable");
        return;
    };
    let recolour = Recolour {
        palettes: settings.palettes,
        palette_map: map.as_ref(),
        mask: &mask,
    };
    let measured = palette::measure(&diffuse, &recolour, 5);
    let texels = (diffuse.width as usize) * (diffuse.height as usize);
    println!(
        "  diffuse {}x{}, mask {}x{}",
        diffuse.width, diffuse.height, mask.width, mask.height
    );
    let [r, g, b, a] = measured.mask;
    println!(
        "  mask channels, min/mean/max: r {}/{}/{}, g {}/{}/{}, b {}/{}/{}, a {}/{}/{}",
        r.min, r.mean, r.max, g.min, g.mean, g.max, b.min, b.mean, b.max, a.min, a.mean, a.max
    );
    for (i, covered) in measured.covered.iter().enumerate() {
        println!(
            "  palette {} covers {covered} texels ({:.1}%)",
            i + 1,
            *covered as f64 * 100.0 / texels.max(1) as f64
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
    if measured.covered.iter().all(|covered| *covered == 0) {
        println!(
            "  the mask covers nothing here: its channels are not red and blue, or this material's palettes go unused"
        );
    }
    println!(
        "  [verify] the palette's numbers as offsets, the mask's red and blue, and the palette map's left-to-right order are read from KJK's field names, not from a decoded shader."
    );
}

/// The first candidate of `name` that is in the install, printed with the
/// candidates that were looked for when there is none.
fn found(install: &Install, diffuse: &str, name: &str, what: &str) -> Option<String> {
    let candidates = recolour_candidates(diffuse, name);
    for candidate in &candidates {
        if install.read_prefix(candidate, 4).is_some() {
            println!("  {what}: {candidate}");
            return Some(candidate.clone());
        }
    }
    println!(
        "  {what}: not in the install (looked for {})",
        candidates.join(", ")
    );
    None
}

fn decode(install: &Install, path: &str) -> Option<dds::Decoded> {
    let bytes = match install.read(path) {
        Some(Ok(bytes)) => bytes,
        Some(Err(e)) => {
            println!("  {path}: unreadable: {e}");
            return None;
        }
        None => return None,
    };
    match dds::read(&bytes) {
        Ok(decoded) => Some(decoded),
        Err(e) => {
            println!("  {path}: not decodable: {e:?}");
            None
        }
    }
}
