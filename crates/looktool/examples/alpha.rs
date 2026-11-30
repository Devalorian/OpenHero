//! Compares the two places a tested material's opacity can come from: the
//! alpha channel of its colour map, and the red channel of its rotation map.
//! `cargo run --release -p looktool --example alpha -- <mat name|path> [more]`.
//!
//! The tool overrides the colour map's alpha with the rotation map's red,
//! inverted (red 255 reads as fully see-through). This prints both maps'
//! channels over the whole texture and how much of each stays above the cut
//! under that reading, so the two can be judged against real art instead of
//! from the shader alone. Run it on a helmet and a cape as well as a bracer:
//! the first two say which direction is right, because a rotation map that is
//! zero everywhere must leave a piece visible.

use fmt_swtor::dds;
use fmt_swtor::mat::{self, Material};
use tor_vfs::Install;

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR").expect("set OPENHERO_GAME_DIR");
    let install = Install::open(std::path::Path::new(&root)).expect("the install opens");
    let names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        eprintln!("usage: alpha <mat name|path> [more]");
        return;
    }
    for name in names {
        let Some(path) = mat::install_path(&name) else {
            println!("{name}: not a material name or path");
            continue;
        };
        let Some(Ok(bytes)) = install.read(&path) else {
            println!("{path}: not in the install");
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            println!("{path}: not a text material");
            continue;
        };
        let material = match Material::read(text) {
            Ok(material) => material,
            Err(e) => {
                println!("{path}: {e}");
                continue;
            }
        };
        let look = material.look();
        let cut = look.cut.unwrap_or(0.0);
        println!(
            "{path}\n  shader {:?}, alpha {:?}, cut {cut}, blended {}, two-sided {}",
            material.derived, material.alpha_mode, look.blended, look.two_sided
        );
        let Some(diffuse_name) = material.diffuse() else {
            println!("  no colour map");
            continue;
        };
        let diffuse = decode(&install, &mat::full_path(diffuse_name));
        let rotation = material
            .texture("RotationMap1")
            .or_else(|| material.texture("RotationMap"))
            .and_then(|name| decode(&install, &mat::full_path(name)));
        match &diffuse {
            Some(diffuse) => {
                println!(
                    "  diffuse {}x{}, per channel:",
                    diffuse.width, diffuse.height
                );
                channels(diffuse, cut);
            }
            None => println!("  the colour map cannot be decoded"),
        }
        match &rotation {
            Some(rotation) => {
                println!(
                    "  rotation {}x{}, per channel:",
                    rotation.width, rotation.height
                );
                channels(rotation, cut);
            }
            None => println!("  no rotation map"),
        }
    }
}

/// Every channel of a texture on one line each, red green blue alpha, with
/// the share of each that is above `cut`.
fn channels(texture: &dds::Decoded, cut: f32) {
    for (at, name) in ["r", "g", "b", "a"].iter().enumerate() {
        let channel = channel(texture, at, cut);
        println!(
            "    {name}: min/mean/max {:.2}/{:.2}/{:.2}, above the cut {:.1}%",
            channel.min, channel.mean, channel.max, channel.above
        );
    }
}

/// One channel over a decoded texture: its smallest, mean and largest value
/// as fractions of one, and how much of it is above `cut`.
struct Channel {
    min: f32,
    mean: f32,
    max: f32,
    above: f32,
}

fn channel(texture: &dds::Decoded, channel: usize, cut: f32) -> Channel {
    let mut min = 1.0f32;
    let mut max = 0.0f32;
    let mut sum = 0.0f64;
    let mut texels = 0u64;
    let mut above = 0u64;
    for texel in texture.rgba.as_chunks::<4>().0 {
        let value = f32::from(texel[channel]) / 255.0;
        min = min.min(value);
        max = max.max(value);
        sum += f64::from(value);
        texels += 1;
        if value > cut {
            above += 1;
        }
    }
    if texels == 0 {
        return Channel {
            min: 0.0,
            mean: 0.0,
            max: 0.0,
            above: 0.0,
        };
    }
    Channel {
        min,
        mean: (sum / texels as f64) as f32,
        max,
        above: above as f32 * 100.0 / texels as f32,
    }
}

fn decode(install: &Install, path: &str) -> Option<dds::Decoded> {
    let bytes = install.read(path)?.ok()?;
    dds::read(&bytes).ok()
}
