//! What a `.mat` costs to draw, without a window: the maps the viewer
//! decodes, read from the install at a prop's or a head's cap, under one
//! run's texel budget, and once per file however many props share it.
//!
//! This is the half of the viewer's material library that needs no
//! renderer: a `.mat` becomes a [`Resolved`] material — its diffuse with
//! the opacity the game stores in the rotation map, a gloss as roughness,
//! the rotation map as a normal map, and how the surface is drawn. The
//! viewer turns each into Bevy handles; `tor materials` prices the same
//! maps from the same rules, so a report and a run agree.
//!
//! Nothing is stored, and nothing is guessed: a file the install lacks, or
//! one that cannot be read, is reported rather than stood in for.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use fmt_swtor::dds::{self, Decoded};
use fmt_swtor::mat::{self, Material, SurfacePalette, SurfaceRecolour};

use crate::palette::{self, Recolour};
use crate::sampler::{self, SamplerSpec};

/// One resolved second-layer environment blend (`.emt`) for an area, in the
/// order `area.dat`'s `envmaterial_index` selects it.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvironmentBlend {
    pub name: String,
    pub crevice_map: bool,
    pub diffuse_dds: Option<String>,
    pub normal_dds: Option<String>,
    pub params1: [f32; 4],
    pub params2: [f32; 4],
}

/// Loads an area's ordered list of environment material blends (`.emt`) from
/// `area.dat` and `/resources/art/shaders/environmentmaterials/<name>.emt`,
/// along with the `envmaterial_index` values present in `area.dat`.
pub fn area_environment_blends(
    install: &tor_vfs::Install,
    area_id: &str,
) -> (Vec<EnvironmentBlend>, Vec<usize>) {
    let path = format!("{}/area.dat", crate::areas::area_folder(area_id));
    let Some(Ok(dat)) = install.read(&path) else {
        return (Vec::new(), Vec::new());
    };
    let names = fmt_swtor::envmat::names(&dat, |n| {
        install.read(&fmt_swtor::envmat::path(n)).is_some()
    });
    let indices = fmt_swtor::envmat::indices(&dat);
    let blends = names
        .into_iter()
        .filter_map(|name| {
            let bytes = install.read(&fmt_swtor::envmat::path(&name))?.ok()?;
            let env = fmt_swtor::envmat::Environment::read(&bytes).ok()?;
            Some(EnvironmentBlend {
                name,
                crevice_map: env.crevice_map,
                diffuse_dds: env.blend_diffuse_dds(),
                normal_dds: env.blend_normal_dds(),
                params1: env.params1_f32().unwrap_or([0.0; 4]),
                params2: env.params2_f32().unwrap_or([0.0; 4]),
            })
        })
        .collect();
    (blends, indices)
}

/// A garment's dye: the primary and the secondary colour a record names with
/// its two hue ids, as the sRGB colours the game shows for them, and the
/// numbers the game paints them with when the install has the dye's files.
/// Only the garment dyes have such files. A hair or eye colour has its
/// colour alone, and its numbers are worked out from that colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dye(pub [u8; 3], pub [u8; 3], pub Option<[SurfacePalette; 2]>);

impl Dye {
    /// A dye known only by its two colours.
    pub fn colours(primary: [u8; 3], secondary: [u8; 3]) -> Self {
        Dye(primary, secondary, None)
    }
}

/// One sRGB byte as linear light, 0 to 1. The game's shaders work in linear
/// light, and so must every blend that is meant to match them: a multiply
/// done on sRGB bytes leaves mid-tones far too light, which is what made a
/// face's eyebrows and eye shading nearly vanish.
fn to_linear(byte: u8) -> f32 {
    // A table: this runs for every texel of every painted skin, face and
    // hair map, and `powf` there cost hundreds of milliseconds a head.
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|b| to_linear_exact(b as u8)))[usize::from(byte)]
}

fn to_linear_exact(byte: u8) -> f32 {
    let v = byte as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light, 0 to 1, back to an sRGB byte.
/// Steps in [`to_srgb`]'s table over linear 0..1: fine enough that the
/// darkest bytes, where the curve is steepest, are still exact.
const SRGB_STEPS: usize = 16384;

fn to_srgb(linear: f32) -> u8 {
    static TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..=SRGB_STEPS)
            .map(|i| to_srgb_exact(i as f32 / SRGB_STEPS as f32))
            .collect()
    });
    let v = if linear.is_nan() {
        0.0
    } else {
        linear.clamp(0.0, 1.0)
    };
    table[(v * SRGB_STEPS as f32 + 0.5) as usize]
}

fn to_srgb_exact(linear: f32) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let srgb = if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

/// Recolours an `Eye` diffuse texture using its palette mask and `(iris, sclera)` dye.
///
/// SWTOR eye palette maps (`_h.dds`) put the unmasked pupil at `(0.5, 0.5)` with
/// full saturation, which breaks generic palette-offset tinting and desaturates
/// the iris to grey. The raw eye diffuse (`_d.dds`) also paints the sclera dark
/// reddish-brown, which turns bloodshot orange-red in linear PBR. This helper
/// tints the masked iris in linear light to preserve its radial fibre shading
/// and lifts the unmasked sclera to `dye.1` while keeping the black pupil dark.
fn recolour_eye(diffuse: &Decoded, mask: &Decoded, dye: Dye) -> Decoded {
    let mut out = diffuse.clone();
    let (width, height) = (diffuse.width, diffuse.height);
    let texels = (width as usize) * (height as usize);
    if width == 0
        || height == 0
        || diffuse.rgba.len() < texels * 4
        || mask.width == 0
        || mask.height == 0
    {
        return out;
    }
    let Dye(iris_rgb, sclera_rgb, _) = dye;
    let iris_lin = [
        to_linear(iris_rgb[0]),
        to_linear(iris_rgb[1]),
        to_linear(iris_rgb[2]),
    ];
    let iris_max = iris_lin[0].max(iris_lin[1]).max(iris_lin[2]);
    let iris_scale = 1.0 / iris_max.max(0.30);
    let iris_tint = [
        iris_lin[0] * iris_scale,
        iris_lin[1] * iris_scale,
        iris_lin[2] * iris_scale,
    ];
    for y in 0..height {
        let my =
            ((y as u64 * mask.height as u64) / height as u64).min(mask.height as u64 - 1) as usize;
        for x in 0..width {
            let mx =
                ((x as u64 * mask.width as u64) / width as u64).min(mask.width as u64 - 1) as usize;
            let at = ((y * width + x) * 4) as usize;
            let mat = (my * mask.width as usize + mx) * 4;
            let amount = if mat < mask.rgba.len() {
                f32::from(mask.rgba[mat]) / 255.0
            } else {
                0.0
            };
            let r = diffuse.rgba[at];
            let g = diffuse.rgba[at + 1];
            let b = diffuse.rgba[at + 2];

            // Sclera and pupil: lift dark reddish-brown sclera to clean white
            // while keeping the black pupil dark.
            let v = (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0;
            let lifted = if v > 0.02 {
                (v / 0.36).min(1.0).powf(0.85)
            } else {
                v
            };
            let sr = f32::from(sclera_rgb[0]) * lifted;
            let sg = f32::from(sclera_rgb[1]) * lifted;
            let sb = f32::from(sclera_rgb[2]) * lifted;

            // Iris: preserve radial fibre luminance in linear light, tinted by
            // the character's eye colour.
            let lum = 0.2126 * to_linear(r) + 0.7152 * to_linear(g) + 0.0722 * to_linear(b);
            let iris_lum = lum * 1.6;
            let ir = f32::from(to_srgb(iris_lum * iris_tint[0]));
            let ig = f32::from(to_srgb(iris_lum * iris_tint[1]));
            let ib = f32::from(to_srgb(iris_lum * iris_tint[2]));

            out.rgba[at] = (sr * (1.0 - amount) + ir * amount)
                .round()
                .clamp(0.0, 255.0) as u8;
            out.rgba[at + 1] = (sg * (1.0 - amount) + ig * amount)
                .round()
                .clamp(0.0, 255.0) as u8;
            out.rgba[at + 2] = (sb * (1.0 - amount) + ib * amount)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// A skin material's palette map and mask, with the palettes its `.mat`
/// carries: what the game paints a character's skin colour through.
#[derive(Debug, Clone)]
pub struct SkinPalette {
    pub map: Arc<Decoded>,
    pub mask: Arc<Decoded>,
    pub palettes: [SurfacePalette; 2],
}

impl SkinPalette {
    /// `diffuse` with its skin painted `colour` the way the game paints a
    /// garment dye or skin: the palette map's own hue, saturation, lightness
    /// and occlusion, moved by palette numbers worked out so the map's
    /// average comes out `colour`, laid over the diffuse where the mask says.
    /// What the mask leaves out (teeth, gums, the inside of the mouth)
    /// keeps the colours it was painted in. The game's skin colours keep
    /// only a representative colour in the install, not their numbers, and
    /// that colour is what the numbers are worked out from.
    pub fn painted(&self, diffuse: &Decoded, colour: [u8; 3]) -> Decoded {
        let palettes = Library::dyed_palettes(
            &self.palettes,
            &self.map,
            &self.mask,
            Dye::colours(colour, colour),
        );
        palette::recolour(
            diffuse,
            &Recolour {
                palettes,
                palette_map: Some(&self.map),
                mask: &self.mask,
            },
        )
    }
}

impl Resolved {
    /// Its colour map in a character's skin colour: through its palette when
    /// it has one, else tinted ([`tinted_skin`]).
    pub fn skin_painted(&self, diffuse: &Decoded, colour: [u8; 3]) -> Decoded {
        match &self.skin_palette {
            Some(skin) => skin.painted(diffuse, colour),
            None => tinted_skin(diffuse, colour),
        }
    }
}

/// A colour map painted in `colour`: the skin a record's colour slot names,
/// over the neutral map the art ships. Each texel keeps its own lightness
/// against the map's average (shading, creases, lips stay where they were)
/// and its own small step of colour away from that average, but the colour
/// it steps from is the skin's. The game's palettes turn a map's hue to the
/// chosen one rather than scaling each channel, and scaling did not: a teal
/// Twi'lek's blue channel was multiplied fourfold, so the lighter lekku part
/// of the map went pale blue-white while the face stayed green. All of it is
/// in linear light, so the map's contrast survives the way it does in the
/// game. [verify] how much of the map the game counts as skin.
pub fn tinted_skin(map: &Decoded, colour: [u8; 3]) -> Decoded {
    // Rec. 709 luminance weights, for linear light.
    const WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let texels = (map.width as usize) * (map.height as usize);
    let mut rgba = map.rgba.clone();
    if texels > 0 && rgba.len() >= texels * 4 {
        let luminance = |c: [f32; 3]| c[0] * WEIGHTS[0] + c[1] * WEIGHTS[1] + c[2] * WEIGHTS[2];
        // The tone the file was painted in: its average colour, and that
        // colour with its lightness taken out.
        let mut sum = [0.0f64; 3];
        for pixel in rgba.as_chunks::<4>().0.iter().take(texels) {
            for axis in 0..3 {
                sum[axis] += f64::from(to_linear(pixel[axis]));
            }
        }
        let mean = sum.map(|s| (s / texels as f64) as f32);
        let mean_light = luminance(mean).max(0.0001);
        let mean_hue = mean.map(|c| c / mean_light);
        let target = colour.map(to_linear);
        let target_light = luminance(target).max(0.0001);
        let target_hue = target.map(|c| c / target_light);
        let lighten = target_light / mean_light;
        for pixel in rgba.as_chunks_mut::<4>().0.iter_mut().take(texels) {
            let here = [
                to_linear(pixel[0]),
                to_linear(pixel[1]),
                to_linear(pixel[2]),
            ];
            let light = luminance(here);
            let mut out = [0.0f32; 3];
            if light > 0.0 {
                for axis in 0..3 {
                    let step = here[axis] / light - mean_hue[axis];
                    out[axis] = ((target_hue[axis] + step) * light * lighten).max(0.0);
                }
            }
            // Past full on one channel, the whole colour is dimmed rather
            // than that channel cut, which would turn its hue.
            let top = out[0].max(out[1]).max(out[2]);
            if top > 1.0 {
                out = out.map(|c| c / top);
            }
            for axis in 0..3 {
                pixel[axis] = to_srgb(out[axis]);
            }
        }
    }
    Decoded {
        width: map.width,
        height: map.height,
        rgba,
    }
}

/// A skin map with a face's paint layers laid over it, the way the game's
/// skin shader does. Both layers are painted in the head's own texture
/// layout, so a texel of the face reads the layers at the same place.
///
/// - The complexion map multiplies the skin. It is white where it changes
///   nothing, and holds the eyebrows, the blush on the cheeks and nose, the
///   shading round the lids and the lips' colour.
/// - The scar map (the `age` slot) shades the skin with its blue channel,
///   which is white where there is no scar and darker in the scar's grooves.
///   Its other channels are a normal map; see [`scarred_normal`].
/// - The facepaint map is makeup. Its colour replaces the skin by its alpha,
///   which is 0 where there is no makeup.
///
/// The blends are in linear light, the way the game's shader works. Doing
/// them on sRGB bytes left the eyebrows and the makeup almost invisible.
///
/// [verify] The order (complexion, then scar, then makeup) and the blends
/// are read from how the maps are painted, not yet from the game's own
/// shader. The scar's blue channel as shading is read from 3 scar maps:
/// red is 0 everywhere, green and alpha average 0.5 like a packed normal
/// map, and blue averages 0.99 and darkens only inside the scar.
pub fn painted_face(
    skin: &Decoded,
    complexion: Option<&Decoded>,
    scar: Option<&Decoded>,
    facepaint: Option<&Decoded>,
) -> Decoded {
    let (width, height) = (skin.width, skin.height);
    let texels = (width as usize) * (height as usize);
    let mut rgba = skin.rgba.clone();
    if texels == 0 || rgba.len() < texels * 4 {
        return skin.clone();
    }
    // Rows are independent: split them over the cores (a 1024 x 1024 face
    // took 80 ms on one).
    let row_bytes = width as usize * 4;
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 16);
    let rows_each = (height as usize).div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        for (part, block) in rgba.chunks_mut(rows_each * row_bytes).enumerate() {
            scope.spawn(move || {
                let first = part * rows_each;
                for (r, row) in block.chunks_mut(row_bytes).enumerate() {
                    paint_row(
                        row,
                        (first + r) as u32,
                        width,
                        height,
                        complexion,
                        scar,
                        facepaint,
                    );
                }
            });
        }
    });
    Decoded {
        width,
        height,
        rgba,
    }
}

/// One row of [`painted_face`].
fn paint_row(
    row: &mut [u8],
    y: u32,
    width: u32,
    height: u32,
    complexion: Option<&Decoded>,
    scar: Option<&Decoded>,
    facepaint: Option<&Decoded>,
) {
    let rgba = row;
    {
        let v = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let at = (x * 4) as usize;
            let mut colour = [
                to_linear(rgba[at]),
                to_linear(rgba[at + 1]),
                to_linear(rgba[at + 2]),
            ];
            if let Some(map) = complexion {
                let c = bilinear(map, u, v);
                for axis in 0..3 {
                    colour[axis] *= c[axis];
                }
            }
            if let Some(map) = scar {
                let shade = bilinear(map, u, v)[2];
                for value in &mut colour {
                    *value *= shade;
                }
            }
            if let Some(map) = facepaint {
                let f = bilinear(map, u, v);
                for axis in 0..3 {
                    colour[axis] += (f[axis] - colour[axis]) * f[3];
                }
            }
            for axis in 0..3 {
                rgba[at + axis] = to_srgb(colour[axis]);
            }
        }
    }
}

/// A head's normal map with a scar's bumps added. `normal` is an unpacked
/// tangent-space map (x, y and z in red, green and blue, as
/// [`fmt_swtor::dds::unpacked_normal`] makes them). `scar` is the packed
/// `age` map, read the same way as the game's other packed normal maps: x
/// in alpha and y in green, with y flipped. The two are added with a
/// "whiteout" blend: their x and y are summed, their z multiplied, and the
/// result normalised. A flat scar texel leaves the head's normal as it was.
/// The scar is sampled at the same place in the head's texture layout, so
/// the two maps need not be the same size.
///
/// [verify] The scar's channel layout is taken from the head's own packed
/// normal maps, not yet from the game's shader.
pub fn scarred_normal(normal: &Decoded, scar: &Decoded) -> Decoded {
    let (width, height) = (normal.width, normal.height);
    let texels = (width as usize) * (height as usize);
    let mut rgba = normal.rgba.clone();
    if texels == 0 || rgba.len() < texels * 4 {
        return normal.clone();
    }
    // Rows are independent: split them over the cores, as `painted_face`
    // does (a 1024 x 1024 head took ~80 ms on one).
    let row_bytes = width as usize * 4;
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 16);
    let rows_each = (height as usize).div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        for (part, block) in rgba.chunks_mut(rows_each * row_bytes).enumerate() {
            scope.spawn(move || {
                let first = part * rows_each;
                for (r, row) in block.chunks_mut(row_bytes).enumerate() {
                    scar_row(row, (first + r) as u32, width, height, scar);
                }
            });
        }
    });
    Decoded {
        width,
        height,
        rgba,
    }
}

/// One row of [`scarred_normal`].
fn scar_row(row: &mut [u8], y: u32, width: u32, height: u32, scar: &Decoded) {
    let unit = |byte: f32| byte / 127.5 - 1.0;
    let v = (y as f32 + 0.5) / height as f32;
    for x in 0..width {
        let u = (x as f32 + 0.5) / width as f32;
        let at = (x * 4) as usize;
        let s = bilinear_raw(scar, u, v);
        let sx = unit(s[3]);
        let sy = -unit(s[1]);
        let sz = (1.0 - sx * sx - sy * sy).max(0.0).sqrt();
        let bx = unit(f32::from(row[at]));
        let by = unit(f32::from(row[at + 1]));
        let bz = unit(f32::from(row[at + 2]));
        let (nx, ny, nz) = (bx + sx, by + sy, bz * sz);
        let length = (nx * nx + ny * ny + nz * nz).sqrt();
        if length <= f32::EPSILON {
            continue;
        }
        for (axis, value) in [nx, ny, nz].into_iter().enumerate() {
            row[at + axis] = ((value / length * 0.5 + 0.5) * 255.0).round() as u8;
        }
    }
}

fn maps_of<'a>(made: impl Iterator<Item = &'a Option<Arc<Resolved>>>) -> Vec<(Arc<Decoded>, bool)> {
    let mut out = vec![];
    for resolved in made.flatten() {
        for (map, linear) in [
            (&resolved.diffuse, false),
            (&resolved.roughness, true),
            (&resolved.normal, true),
            (&resolved.emissive, false),
            (&resolved.direction, true),
        ] {
            if let Some(map) = map {
                out.push((map.clone(), linear));
            }
        }
    }
    out
}

/// A map's four channels at `u`/`v` (0 to 1) as raw byte values, blended
/// from the four nearest texels. This is for maps that hold numbers, such as
/// a normal map, which must not be turned into linear light. A map with no
/// texels reads as a flat packed normal.
fn bilinear_raw(map: &Decoded, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (map.width as usize, map.height as usize);
    if w == 0 || h == 0 || map.rgba.len() < w * h * 4 {
        return [0.0, 127.5, 255.0, 127.5];
    }
    let fx = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let texel = |x: usize, y: usize, c: usize| f32::from(map.rgba[(y * w + x) * 4 + c]);
    let mut out = [0.0; 4];
    for (c, value) in out.iter_mut().enumerate() {
        let top = texel(x0, y0, c) * (1.0 - tx) + texel(x1, y0, c) * tx;
        let bottom = texel(x0, y1, c) * (1.0 - tx) + texel(x1, y1, c) * tx;
        *value = top * (1.0 - ty) + bottom * ty;
    }
    out
}

/// A map's colour (in linear light) and alpha at `u`/`v` (0 to 1), blended
/// from the four nearest texels. A map with no texels reads as white with no
/// alpha, which changes nothing.
fn bilinear(map: &Decoded, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (map.width as usize, map.height as usize);
    if w == 0 || h == 0 || map.rgba.len() < w * h * 4 {
        return [1.0, 1.0, 1.0, 0.0];
    }
    let fx = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    // Alpha is not a colour, so it is blended as it is; the channels are
    // turned into linear light first.
    let texel = |x: usize, y: usize, c: usize| {
        let byte = map.rgba[(y * w + x) * 4 + c];
        if c == 3 {
            byte as f32 / 255.0
        } else {
            to_linear(byte)
        }
    };
    let mut out = [0.0; 4];
    for (c, slot) in out.iter_mut().enumerate() {
        let top = texel(x0, y0, c) * (1.0 - tx) + texel(x1, y0, c) * tx;
        let bottom = texel(x0, y1, c) * (1.0 - tx) + texel(x1, y1, c) * tx;
        *slot = top * (1.0 - ty) + bottom * ty;
    }
    out
}

/// Linear body scale applied to the deepened hair tint. `haircolor/index.xml`
/// stores bright UI picker swatches (`RepresentativeColor`), whereas the game's
/// `HairC` shader darkens hair through a low-lightness `_h` palette map and
/// baked ambient occlusion.
const HAIR_BODY: f32 = 0.40;

/// Contrast exponent applied to the linear swatch colour before scaling. A flat
/// linear multiplier keeps a bright swatch's washed-out channel ratios (turning
/// auburn red into muddy orange), while raising linear channels to this power
/// restores the deeper saturation and dark roots seen in game.
const HAIR_TONE_GAMMA: f32 = 1.8;

/// A hair colour map painted over by the character's hair colour. The art's
/// own map is a dark brown shading pattern (a texel near 30 of 255), and the
/// game's hair shader takes its albedo from the chosen colour, keeping the
/// map only for the strands' light and dark. Each texel's brightness against
/// the map's average scales the colour, within a range that keeps the
/// highlights from clipping and the roots from going black.
pub fn tinted_hair(map: &Decoded, colour: [u8; 3]) -> Decoded {
    let texels = (map.width as usize) * (map.height as usize);
    let mut rgba = map.rgba.clone();
    if texels > 0 && rgba.len() >= texels * 4 {
        // Rec. 709 weights, in linear light, as the shader works.
        let luma = |p: &[u8]| {
            0.2126 * to_linear(p[0]) + 0.7152 * to_linear(p[1]) + 0.0722 * to_linear(p[2])
        };
        // A hair map is usually cut out by its rotation map instead of its
        // own alpha, so its alpha is zero everywhere. Counting only opaque
        // texels then finds none and every strand would come out one flat
        // colour, so a map with no opaque texel averages all of them.
        let mut sum = 0.0f64;
        let mut count = 0u64;
        for pixel in rgba.as_chunks::<4>().0.iter().take(texels) {
            if pixel[3] > 8 {
                sum += luma(pixel) as f64;
                count += 1;
            }
        }
        if count == 0 {
            for pixel in rgba.as_chunks::<4>().0.iter().take(texels) {
                sum += luma(pixel) as f64;
                count += 1;
            }
        }
        let mean = ((sum / count.max(1) as f64) as f32).max(0.0001);
        let tint = colour.map(|c| to_linear(c).powf(HAIR_TONE_GAMMA));
        for pixel in rgba.as_chunks_mut::<4>().0.iter_mut().take(texels) {
            let gain = (luma(pixel) / mean).clamp(0.22, 1.65) * HAIR_BODY;
            for axis in 0..3 {
                pixel[axis] = to_srgb(tint[axis] * gain);
            }
        }
    }
    Decoded {
        width: map.width,
        height: map.height,
        rgba,
    }
}

/// The largest side a prop's texture is decoded at. The game's art goes up
/// to 4096; 512 is still sharp on a plate a few metres across and is 64
/// times cheaper to decode, upload and keep.
pub const PROP_MAX_SIDE: u32 = dds::MAX_SIDE;

/// The largest side a head's texture is decoded at. A conversation camera
/// fills the screen with one head, so its map is worth eight times a
/// prop's. Shared with the `tor` command.
pub const HEAD_MAX_SIDE: u32 = crate::appearance::HEAD_MAX_SIDE;

/// The most texels one run decodes: 256 Mtexels, 1 GB at four bytes each.
/// Large hubs like Carrick Station decode more than 64 Mtexels of prop maps;
/// past this cap the rest are decoded smaller rather than left out, so a
/// prop still shows its own colours, just coarser.
pub const TEXEL_BUDGET: usize = 256 * 1024 * 1024;

/// Where a material's files come from: the player's install in a run, or a
/// test's own map of paths to bytes.
pub trait Files {
    fn read(&self, path: &str) -> Option<Result<Vec<u8>, String>>;

    /// Whether the file is there, without its contents: the library asks
    /// this of a recolouring's candidate paths before decoding any.
    fn exists(&self, path: &str) -> bool {
        self.read(path).is_some()
    }
}

impl Files for tor_vfs::Install {
    fn read(&self, path: &str) -> Option<Result<Vec<u8>, String>> {
        tor_vfs::Install::read(self, path)
            .map(|bytes| bytes.map(|b| b.to_vec()).map_err(|e| e.to_string()))
    }

    fn exists(&self, path: &str) -> bool {
        tor_vfs::Install::read_prefix(self, path, 4).is_some()
    }
}

/// Which of a material's maps to read: all of them, or only the diffuse and
/// its opacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maps {
    All,
    /// The diffuse and, when the material cuts or blends, its opacity. The
    /// normal, gloss and palette maps are left unread, which is what a small
    /// picture wants.
    Diffuse,
}

/// How a material draws its surface's opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Alpha {
    Opaque,
    /// Cut out below this opacity (the game's default is 0.5).
    Mask(f32),
    Blend,
    /// Additive glow (cockpit glass, holograms, animated displays).
    Add,
    /// Multiplies into what is behind it: baked ambient-occlusion decals.
    Multiply,
}

/// How a material draws, read from its `.mat` without decoding a texture:
/// what the viewer needs before it decides whether a prop hides what stands
/// behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub alpha: Alpha,
    pub two_sided: bool,
    /// An `EmissiveOnly` material: holograms, signs, glass.
    pub glows: bool,
}

impl Surface {
    /// Whether a prop drawn this way hides what stands behind it. A
    /// hologram or a pane of glass does not, and a tested or blended
    /// material may have holes, so neither counts: occlusion only ever
    /// hides a prop behind something the frame cannot see through.
    pub fn solid(&self) -> bool {
        self.alpha == Alpha::Opaque && !self.glows
    }
}

/// A material the library resolved: the pixels the viewer would upload, and
/// the look they are drawn with.
/// Character shader family read from a `.mat` file's `<Derived>` element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShaderKind {
    Hair,
    Skin,
    Eye,
    Vegetation,
    Glass,
    Ice,
    Skydome,
    #[default]
    Other,
}

/// Shader parameters read from `SkinB` and `HairC` `.mat` files.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterParams {
    /// `SkinB` `FleshBrightness` scalar (defaults to 0.1).
    pub flesh_brightness: f32,
    /// `SkinB` `FlushTone` RGB tint (defaults to warm flesh `[0.85, 0.35, 0.25]`).
    pub flush_tone: [f32; 3],
    /// `HairC` `RimWidth` scalar (defaults to 1.5).
    pub rim_width: f32,
    /// `HairC` `RimStrength` scalar (defaults to 0.5).
    pub rim_strength: f32,
}

impl Default for CharacterParams {
    fn default() -> Self {
        Self {
            flesh_brightness: 0.1,
            flush_tone: [0.85, 0.35, 0.25],
            rim_width: 1.5,
            rim_strength: 0.5,
        }
    }
}

#[derive(Debug)]
pub struct Resolved {
    /// The `.mat`'s install path.
    pub path: String,
    /// The cap its maps were decoded at.
    pub cap: u32,
    /// Character shader family from `<Derived>` (`HairC`, `SkinB`, `Eye`, or other).
    pub shader: ShaderKind,
    /// Whether the character's skin colour paints it: a skin material does
    /// where its palette mask covers. An NPC's own head
    /// (`head_nautolan_[bt]_non_a01_v02`) has the blank default mask: the
    /// game draws its colour map as painted.
    pub takes_skin: bool,
    /// A `SkinB` material's palette map and mask, which the character's
    /// skin colour paints through ([`Resolved::skin_painted`]).
    pub skin_palette: Option<SkinPalette>,
    /// `SkinB` and `HairC` parameters from the `.mat` file.
    pub character: CharacterParams,
    /// Its colour map, with the game's opacity already taken from the
    /// rotation map when the material is tested or blended.
    pub diffuse: Option<Arc<Decoded>>,
    /// GPU-compressed (`BC1`/`BC3`) diffuse mip chain when no CPU compositing
    /// (palette dye, skin tint, hair tint, or rotation opacity merge) is needed.
    pub diffuse_gpu: Option<Arc<dds::GpuTexture>>,
    /// Its gloss, as the inverse a renderer reads as roughness (green) and
    /// reflection-driven metallic strength (blue).
    pub roughness: Option<Arc<Decoded>>,
    /// Its packed rotation map, unpacked to tangent-space RGB.
    pub normal: Option<Arc<Decoded>>,
    /// Self-illuminating colour map (from `EmissiveMap` or `DiffuseMap` masked
    /// by `RotationMap1.b` when `UsesEmissive` is set).
    pub emissive: Option<Arc<Decoded>>,
    /// GPU-compressed (`BC1`/`BC3`) standalone `EmissiveMap` mip chain.
    pub emissive_gpu: Option<Arc<dds::GpuTexture>>,
    /// Hair strand direction lookup map (`DirectionMap` on `HairC` materials).
    pub direction: Option<Arc<Decoded>>,
    /// `SkinB` age normal map (`AgeMap`, DXT5nm packed `AG -> xy`).
    pub age_map: Option<Arc<Decoded>>,
    /// `SkinB` animated expression wrinkle normal map (`AnimatedWrinkleMap`).
    pub wrinkle_map: Option<Arc<Decoded>>,
    /// `SkinB` 4-channel animated wrinkle mask (`AnimatedWrinkleMask`).
    pub wrinkle_mask: Option<Arc<Decoded>>,
    /// `SkinB` `animatedWrinkleIntensity` scalar.
    pub wrinkle_intensity: f32,
    /// `SkinB` `animatedWrinkleMult1` positive expression channel weights.
    pub wrinkle_mult1: [f32; 4],
    /// `SkinB` `animatedWrinkleMult2` negative expression channel weights.
    pub wrinkle_mult2: [f32; 4],
    /// Whether `roughness` carries metallic reflectivity in its blue channel.
    pub metallic: bool,
    /// `ReflectionBlurIntensity` scalar from `.mat` (0 = sharp, higher = softer).
    pub reflection_blur: f32,
    /// `ReflectionSpecInfluence` scalar from `.mat` (1.0 default).
    pub reflection_spec: f32,
    /// An `AnimatedUV` effect's other layers, when it has them.
    pub layers: Option<Layers>,
    /// Colour tint applied to `base_color` (from `animTexTint0` on `AnimatedUV`
    /// displays, white otherwise).
    pub tint: [f32; 4],
    /// UV scroll speed in cycles per second for `AnimatedUV` materials.
    pub uv_scroll: Option<[f32; 2]>,
    /// UV rotation speed (radians/sec) and pivot for `AnimatedUV` materials.
    pub uv_rotation: Option<(f32, [f32; 2])>,
    /// Authored UV tiling scale (`UvScaling` / `UVScaling`), when non-unit.
    pub uv_scale: Option<[f32; 2]>,
    /// HDR brightness multiplier for unlit glowing displays and holograms.
    pub hdr_gain: f32,
    pub alpha: Alpha,
    pub two_sided: bool,
    /// An `EmissiveOnly`, `Skydome`, or `AnimatedUV` material: drawn unlit.
    pub unlit: bool,
    /// A `Skydome` material: exempt from room distance fog so space starfields
    /// and distant skies stay crisp.
    pub skydome: bool,
    /// Its palette was applied to its diffuse (a head's skin, hair or eyes,
    /// a garment's dye). A recolourable material whose palette maps are not
    /// in the install keeps the diffuse's own colours and says so in the
    /// report.
    pub recolour: bool,
    /// How its colour map is sampled, from the `.tex` beside it. `None` when
    /// the install has no `.tex` there, and the map then repeats and filters
    /// linearly on both axes the way every texture did before.
    pub sampler: Option<SamplerSpec>,
}

/// An `AnimatedUV` effect's layers beyond its diffuse, decoded
/// ([`mat::Material::anim_layers`]). A texture the install lacks is `None`.
#[derive(Debug)]
pub struct Layers {
    pub layer1: Option<Arc<Decoded>>,
    pub layer2: Option<Arc<Decoded>>,
    pub fresnel: Option<Arc<Decoded>>,
    pub params: mat::AnimLayers,
}

/// One run's resolved materials and decoded textures, by file and cap, so a
/// texture a hundred props share is decoded once.
#[derive(Debug)]
pub struct Library {
    materials: HashMap<String, Option<Arc<Resolved>>>,
    textures: HashMap<String, Option<Arc<Decoded>>>,
    gpu_textures: HashMap<String, Option<Arc<dds::GpuTexture>>>,
    /// When true, static world/prop diffuse and standalone emissive maps bypass
    /// CPU decoding and return raw BC1/BC3 mip chains in `diffuse_gpu` /
    /// `emissive_gpu`. Defaults to `false` so software tools (such as `looktool`)
    /// continue receiving CPU-decoded RGBA pixels.
    prefer_gpu_textures: bool,
    /// The sampler state each texture's `.tex` names, by its `.dds` path. A
    /// texture with no `.tex` beside it, or one that cannot be read, is
    /// remembered as none, so a run looks for a missing file once.
    samplers: HashMap<String, Option<SamplerSpec>>,
    /// Materials read this run.
    pub materials_read: usize,
    /// Textures decoded this run.
    pub textures_read: usize,
    /// The texels they hold.
    pub texels: usize,
    /// Textures decoded smaller than their cap because the budget was
    /// running out.
    pub shrunk: usize,
    /// The texels one run may decode.
    pub budget: usize,
    /// Diffuses recoloured from their material's palette.
    pub recoloured: usize,
    /// SkinB materials left with the skin their texture was painted with:
    /// the game fills a head's palette numbers from the character's own
    /// skin colour, which this reader does not have.
    pub skin_kept: usize,
    /// Recolourings that could not be applied because one of their maps is
    /// not in the install, by map path.
    pub palette_missing: BTreeSet<String>,
    /// Files the install does not have, by path.
    pub missing: BTreeSet<String>,
    /// Files it has that could not be read, with the reason.
    pub failed: BTreeSet<String>,
}

impl Default for Library {
    fn default() -> Self {
        Library {
            materials: HashMap::new(),
            textures: HashMap::new(),
            gpu_textures: HashMap::new(),
            prefer_gpu_textures: false,
            samplers: HashMap::new(),
            materials_read: 0,
            textures_read: 0,
            texels: 0,
            shrunk: 0,
            budget: TEXEL_BUDGET,
            recoloured: 0,
            skin_kept: 0,
            palette_missing: BTreeSet::new(),
            missing: BTreeSet::new(),
            failed: BTreeSet::new(),
        }
    }
}

/// One recolour request: what to paint, the material's own palette settings,
/// its path, the size cap, the dye and whether this is an eye.
struct RecolourRequest<'a> {
    diffuse: &'a Arc<Decoded>,
    settings: &'a SurfaceRecolour,
    diffuse_path: &'a str,
    max_side: u32,
    dye: Option<Dye>,
    is_eye: bool,
}

impl Library {
    /// Enables or disables zero-decode GPU-compressed (`BC1`/`BC3`) texture
    /// loading for static world/prop diffuses and standalone emissive maps.
    pub fn set_prefer_gpu_textures(&mut self, prefer: bool) {
        self.prefer_gpu_textures = prefer;
    }

    /// A library that may decode `budget` texels: a run keeps the default,
    /// a report can project a smaller run.
    pub fn with_budget(budget: usize) -> Self {
        Library {
            budget,
            ..Library::default()
        }
    }

    /// The sampler state `dds_path`'s own `.tex` names. `None` when the
    /// install has no `.tex` beside the texture, or it cannot be read, and the
    /// texture then samples the way the viewer's default does.
    pub fn sampler(&mut self, files: &dyn Files, dds_path: &str) -> Option<SamplerSpec> {
        if let Some(cached) = self.samplers.get(dds_path) {
            return *cached;
        }
        let made = sampler::sampler_path(dds_path).and_then(|path| {
            let bytes = files.read(&path)?.ok()?;
            let texture = fmt_swtor::tex::read(&bytes).ok()?;
            Some(sampler::sampler_of(&texture))
        });
        self.samplers.insert(dds_path.to_string(), made);
        made
    }

    /// The material a model names, at a prop's cap. `None` when the name
    /// does not resolve, is not in the install, or cannot be read; the
    /// library keeps the reason for [`Library::report`].
    pub fn named(&mut self, files: &dyn Files, name: &str) -> Option<Arc<Resolved>> {
        let path = mat::install_path(name)?;
        self.capped(files, &path, PROP_MAX_SIDE)
    }

    /// The material at an install path, at a head's cap, which is how an
    /// appearance's `index.xml` names a head's material.
    pub fn at(&mut self, files: &dyn Files, path: &str) -> Option<Arc<Resolved>> {
        self.capped(files, path, HEAD_MAX_SIDE)
    }

    /// The material at `path`, with its maps capped at `max_side`.
    pub fn capped(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: u32,
    ) -> Option<Arc<Resolved>> {
        self.capped_maps(files, path, max_side, Maps::All)
    }

    /// The same, saying which of a material's maps the caller will use.
    /// A small picture needs only the diffuse: a head's 2048-texel palette
    /// map and its rotation map cost far more than 64 texels can show.
    pub fn capped_maps(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: u32,
        maps: Maps,
    ) -> Option<Arc<Resolved>> {
        self.capped_maps_dyed(files, path, max_side, maps, None)
    }

    /// The same, with the two colours of the dye a record wears (its primary
    /// and secondary hue). A recolourable material is then painted in the
    /// dye's colours rather than in the ones its art ships with, which is
    /// what the game does when a garment carries a colour scheme.
    pub fn capped_maps_dyed(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: u32,
        maps: Maps,
        dye: Option<Dye>,
    ) -> Option<Arc<Resolved>> {
        let key = format!(
            "{:?}:{max_side}:{}:{:?}",
            maps,
            path.to_ascii_lowercase(),
            dye
        );
        if let Some(cached) = self.materials.get(&key) {
            return cached.clone();
        }
        let made = self.read(files, path, max_side, maps, dye);
        self.materials.insert(key, made.clone());
        made
    }

    /// The material at an install path, at a head's cap, with a dye over it.
    pub fn at_dyed(
        &mut self,
        files: &dyn Files,
        path: &str,
        dye: Option<Dye>,
    ) -> Option<Arc<Resolved>> {
        self.capped_maps_dyed(files, path, HEAD_MAX_SIDE, Maps::All, dye)
    }

    fn read(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: u32,
        maps: Maps,
        dye: Option<Dye>,
    ) -> Option<Arc<Resolved>> {
        let bytes = match files.read(path) {
            None => {
                self.missing.insert(path.to_string());
                return None;
            }
            Some(Err(error)) => {
                self.failed.insert(format!("{path}: {error}"));
                return None;
            }
            Some(Ok(bytes)) => bytes,
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            self.failed.insert(format!("{path}: the file is not text"));
            return None;
        };
        let material = match Material::read(text) {
            Ok(material) => material,
            Err(error) => {
                self.failed.insert(format!("{path}: {error}"));
                return None;
            }
        };
        self.materials_read += 1;
        let look = material.look();
        // The rotation map is the opacity of a tested or blended material
        // and the normal map of every material that names one, so it is
        // decoded either way.
        let rotation = material
            .texture("RotationMap1")
            .or_else(|| material.texture("RotationMap"));
        let all = maps == Maps::All;
        let normal = all
            .then(|| {
                rotation.and_then(|packed| self.normal(files, &mat::full_path(packed), max_side))
            })
            .flatten();
        // Determine shader and recolour needs up front so static world/prop
        // diffuses that do not need CPU pixel compositing can upload directly
        // as GPU-compressed BC1/BC3 mip chains with zero CPU decompression.
        let recolour = all
            .then(|| material.surface_maps().recolour)
            .flatten();
        // A skin's palette is painted when the character's colour is known,
        // not here.
        let skin_recolour = recolour.clone().filter(|settings| settings.skin);
        let recolour = recolour.filter(|settings| !settings.skin);
        let shader = if material.is(&["HairC"]) {
            ShaderKind::Hair
        } else if material.is(&["SkinB"]) {
            ShaderKind::Skin
        } else if material.is(&["Eye"]) {
            ShaderKind::Eye
        } else if material.is(&["Vegetation", "VegetationHighQuality", "Grass"]) {
            ShaderKind::Vegetation
        } else if material.is(&["Glass"]) {
            ShaderKind::Glass
        } else if material.is(&["Ice"]) {
            ShaderKind::Ice
        } else if material.is(&["Skydome"]) {
            ShaderKind::Skydome
        } else {
            ShaderKind::Other
        };
        let opacity_path = (look.cut.is_some() || look.blended)
            .then(|| rotation.map(mat::full_path))
            .flatten();
        let needs_emissive_mask = all
            && material.emissive_map().is_none()
            && material.uses_emissive()
            && rotation.is_some();
        let needs_cpu_diffuse = max_side >= HEAD_MAX_SIDE
            || recolour.is_some()
            || opacity_path.is_some()
            || needs_emissive_mask
            || matches!(
                shader,
                ShaderKind::Skin | ShaderKind::Hair | ShaderKind::Eye
            );
        let diffuse_gpu = if self.prefer_gpu_textures && !needs_cpu_diffuse {
            material
                .diffuse()
                .and_then(|d| self.raw_gpu(files, &mat::full_path(d), None))
        } else {
            None
        };
        let mut diffuse = if diffuse_gpu.is_none() {
            material
                .diffuse()
                .and_then(|d| self.diffuse(files, d, opacity_path.as_deref(), max_side))
        } else {
            None
        };
        // The sampler comes from the `.tex` beside the diffuse, and the maps
        // beside it share its sampler in the install.
        let sampler = material
            .diffuse()
            .and_then(|diffuse| self.sampler(files, &mat::full_path(diffuse)));
        let uses_reflection = material.uses_reflection();
        let reflection_intensity = material.reflection_intensity();
        let reflection_blur = material.reflection_blur_intensity();
        let reflection_contrast = material.reflection_contrast();
        let reflection_spec = material.reflection_spec_influence();
        let effective_reflection = reflection_intensity * reflection_contrast.clamp(0.25, 2.5);
        let roughness = all
            .then(|| {
                material.texture("GlossMap").and_then(|gloss| {
                    self.roughness(
                        files,
                        &mat::full_path(gloss),
                        max_side,
                        uses_reflection,
                        effective_reflection,
                    )
                })
            })
            .flatten();
        let mut recoloured = false;
        // Read the palette against the diffuse before it is replaced, so a
        // material whose maps are missing keeps the texture's own colours.
        let palette = match (&diffuse, recolour.as_ref(), material.diffuse()) {
            (Some(diffuse), Some(settings), Some(name)) => {
                let diffuse = Arc::clone(diffuse);
                let diffuse_path = mat::full_path(name);
                self.recoloured(
                    files,
                    &RecolourRequest {
                        diffuse: &diffuse,
                        settings,
                        diffuse_path: &diffuse_path,
                        max_side,
                        dye,
                        is_eye: shader == ShaderKind::Eye,
                    },
                )
            }
            _ => None,
        };
        if palette.is_some() {
            diffuse = palette;
            recoloured = true;
        }
        let mut emissive_gpu = None;
        let emissive = if all {
            if let Some(map) = material.emissive_map() {
                let full = mat::full_path(map);
                if self.prefer_gpu_textures {
                    emissive_gpu = self.raw_gpu(files, &full, None);
                }
                if emissive_gpu.is_none() {
                    self.raw(files, &full, max_side)
                } else {
                    None
                }
            } else if material.uses_emissive() {
                match (&diffuse, rotation, material.diffuse()) {
                    (Some(diffuse), Some(packed), Some(diff_name)) => self.emissive_masked(
                        files,
                        diffuse,
                        &mat::full_path(diff_name),
                        &mat::full_path(packed),
                        max_side,
                    ),
                    _ => None,
                }
            } else {
                None
            }
        } else {
            None
        };
        let anim = material.anim_uv();
        let tint = anim.map_or([1.0; 4], |a| a.tint);
        let uv_scroll = anim
            .map(|a| a.scroll)
            .filter(|s| s[0].abs() > 1e-5 || s[1].abs() > 1e-5);
        let uv_rotation = anim
            .filter(|a| a.rotation_speed.abs() > 1e-5)
            .map(|a| (a.rotation_speed, a.rotation_pivot));
        let uv_scale = material.uv_scale();
        let is_skydome = material.is(&["Skydome"]);
        let hdr_gain = if let Some(a) = anim {
            (a.bloom_gain * 1.6).clamp(1.0, 3.0)
        } else if look.glows && !is_skydome {
            1.4
        } else {
            1.0
        };
        let alpha_mode = if material.additive() {
            Alpha::Add
        } else if material.multiply() {
            Alpha::Multiply
        } else {
            alpha(&look)
        };
        let flush = material
            .vector::<3>("FlushTone", 0.0)
            .unwrap_or([0.85, 0.35, 0.25]);
        let character = CharacterParams {
            flesh_brightness: material.float("FleshBrightness").unwrap_or(0.1),
            flush_tone: flush,
            rim_width: material.float("RimWidth").unwrap_or(1.5),
            rim_strength: material.float("RimStrength").unwrap_or(0.5),
        };
        let direction = if shader == ShaderKind::Hair {
            material
                .texture("DirectionMap")
                .and_then(|name| self.raw(files, &mat::full_path(name), max_side))
        } else {
            None
        };
        // An effect that draws more than its diffuse (a light's fog, a god
        // ray) blends its layers in its own shader, which scrolls each.
        let layers = material.anim_layers().map(|params| Layers {
            layer1: self.raw(files, &params.layer1, max_side),
            layer2: params
                .layer2
                .as_deref()
                .and_then(|p| self.raw(files, p, max_side)),
            fresnel: params
                .fresnel
                .as_deref()
                .and_then(|p| self.raw(files, p, max_side)),
            params,
        });
        let (uv_scroll, uv_rotation) = if layers.is_some() {
            (None, None)
        } else {
            (uv_scroll, uv_rotation)
        };
        let age_map = if shader == ShaderKind::Skin {
            material
                .texture("AgeMap")
                .and_then(|name| self.raw(files, &mat::full_path(name), max_side))
        } else {
            None
        };
        let wrinkles = if shader == ShaderKind::Skin {
            material.wrinkles()
        } else {
            None
        };
        let wrinkle_map = wrinkles
            .as_ref()
            .and_then(|w| self.raw(files, &mat::full_path(&w.map), max_side));
        let wrinkle_mask = wrinkles
            .as_ref()
            .and_then(|w| w.mask.as_deref())
            .and_then(|name| self.raw(files, &mat::full_path(name), max_side));
        let (wrinkle_intensity, wrinkle_mult1, wrinkle_mult2) =
            wrinkles.as_ref().map_or((0.0, [0.0; 4], [0.0; 4]), |w| {
                (w.intensity, w.mult1, w.mult2)
            });
        let takes_skin = material.texture("PaletteMaskMap").is_none_or(|mask| {
            let mask = mask.to_ascii_lowercase().replace('\\', "/");
            !(mask.contains("defaultassets/") && mask.contains("black"))
        });
        let skin_palette = match (skin_recolour, material.diffuse()) {
            (Some(settings), Some(name)) => {
                let skin = self.skin_palette(files, &settings, &mat::full_path(name), max_side);
                if skin.is_none() {
                    self.skin_kept += 1;
                }
                skin
            }
            _ => None,
        };
        Some(Arc::new(Resolved {
            layers,
            takes_skin,
            skin_palette,
            path: path.to_string(),
            cap: max_side,
            shader,
            character,
            diffuse,
            diffuse_gpu,
            roughness,
            normal,
            emissive,
            emissive_gpu,
            direction,
            age_map,
            wrinkle_map,
            wrinkle_mask,
            wrinkle_intensity,
            wrinkle_mult1,
            wrinkle_mult2,
            metallic: uses_reflection,
            reflection_blur,
            reflection_spec,
            tint,
            uv_scroll,
            uv_rotation,
            uv_scale,
            hdr_gain,
            alpha: alpha_mode,
            two_sided: look.two_sided,
            // A multiply decal's texture is the darkening itself: lighting
            // it would darken the floor twice.
            unlit: look.glows || alpha_mode == Alpha::Multiply,
            skydome: is_skydome,
            recolour: recoloured,
            sampler,
        }))
    }

    /// The diffuse's pixels, with the rotation map's red channel as its
    /// opacity when the material is tested or blended.
    fn diffuse(
        &mut self,
        files: &dyn Files,
        diffuse: &str,
        opacity: Option<&str>,
        max_side: u32,
    ) -> Option<Arc<Decoded>> {
        let path = mat::full_path(diffuse);
        let key = format!(
            "diffuse:{max_side}:{path}:{}",
            opacity.map(mat::full_path).unwrap_or_default()
        );
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self.raw(files, &path, max_side).and_then(|diffuse| {
            match opacity {
                // A rotation map whose red channel is empty carries no
                // opacity (`tyt_speedtree_main_pine02_leaf_n` is all zero
                // there): its "255 - red" would make the whole card solid,
                // and the diffuse's own alpha holds the cut-out instead.
                Some(opacity) => {
                    let opacity = self.raw(files, &mat::full_path(opacity), max_side)?;
                    if carries_opacity(&opacity) {
                        dds::with_opacity(&diffuse, &opacity).map(Arc::new)
                    } else {
                        Some(Arc::clone(&diffuse))
                    }
                }
                None => Some(Arc::clone(&diffuse)),
            }
        });
        self.textures.insert(key, made.clone());
        made
    }

    /// A gloss map as the metallic-roughness texture a renderer reads.
    fn roughness(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: u32,
        uses_reflection: bool,
        reflection_intensity: f32,
    ) -> Option<Arc<Decoded>> {
        let refl_key = if uses_reflection {
            (reflection_intensity.clamp(0.0, 10.0) * 100.0).round() as u32
        } else {
            0
        };
        let key = format!("gloss:{max_side}:{uses_reflection}:{refl_key}:{path}");
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self.raw(files, path, max_side).map(|gloss| {
            Arc::new(dds::metallic_roughness_from_gloss(
                &gloss,
                uses_reflection,
                reflection_intensity,
            ))
        });
        self.textures.insert(key, made.clone());
        made
    }

    /// Builds an emissive texture from `diffuse` masked by the blue channel of
    /// the packed rotation map at `rotation_path`.
    fn emissive_masked(
        &mut self,
        files: &dyn Files,
        diffuse: &Arc<Decoded>,
        diffuse_path: &str,
        rotation_path: &str,
        max_side: u32,
    ) -> Option<Arc<Decoded>> {
        let key = format!("emissive:{max_side}:{diffuse_path}:{rotation_path}");
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self
            .raw(files, rotation_path, max_side)
            .and_then(|packed| dds::emissive_from_mask(diffuse, &packed))
            .map(Arc::new);
        self.textures.insert(key, made.clone());
        made
    }

    /// A packed rotation map as the tangent-space normal map a renderer
    /// samples.
    fn normal(&mut self, files: &dyn Files, path: &str, max_side: u32) -> Option<Arc<Decoded>> {
        let key = format!("normal:{max_side}:{path}");
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self
            .raw(files, path, max_side)
            .map(|packed| Arc::new(dds::unpacked_normal(&packed)));
        self.textures.insert(key, made.clone());
        made
    }

    /// The diffuse with its material's palette applied, or `None` when one
    /// of the palette's maps is not in the install: a recolouring that
    /// cannot be done is named, never approximated from a missing map.
    fn recoloured(&mut self, files: &dyn Files, request: &RecolourRequest) -> Option<Arc<Decoded>> {
        let RecolourRequest {
            diffuse,
            settings,
            diffuse_path,
            max_side,
            dye,
            is_eye,
        } = *request;
        let key = format!("recolour:{max_side}:{is_eye}:{:?}:{diffuse_path}", dye);
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let mut found = [None, None];
        for (slot, name) in found
            .iter_mut()
            .zip([&settings.palette_map, &settings.mask_map])
        {
            let candidates = recolour_candidates(diffuse_path, name);
            match candidates.iter().find(|path| files.exists(path)) {
                Some(path) => *slot = Some(path.clone()),
                None => {
                    for path in candidates {
                        self.palette_missing.insert(path);
                    }
                }
            }
        }
        let [palette_map, mask] = found;
        let (Some(palette_map), Some(mask)) = (palette_map, mask) else {
            self.textures.insert(key, None);
            return None;
        };
        let palette_map = self.raw(files, &palette_map, max_side);
        let mask = self.raw(files, &mask, max_side);
        let made = match (palette_map, mask) {
            (palette_map, Some(mask)) => {
                let recoloured = if is_eye {
                    if let Some(dye) = dye {
                        recolour_eye(diffuse, &mask, dye)
                    } else {
                        palette::recolour(
                            diffuse,
                            &Recolour {
                                palettes: settings.palettes,
                                palette_map: palette_map.as_deref(),
                                mask: &mask,
                            },
                        )
                    }
                } else {
                    let palettes = match (dye, palette_map.as_deref()) {
                        (Some(dye), Some(map)) => {
                            Self::dyed_palettes(&settings.palettes, map, &mask, dye)
                        }
                        _ => settings.palettes,
                    };
                    palette::recolour(
                        diffuse,
                        &Recolour {
                            palettes,
                            palette_map: palette_map.as_deref(),
                            mask: &mask,
                        },
                    )
                };
                self.recoloured += 1;
                Some(Arc::new(recoloured))
            }
            (_, None) => None,
        };
        self.textures.insert(key, made.clone());
        made
    }

    /// A skin material's palette map and mask, found beside its diffuse as a
    /// garment's are. `None` when the install lacks either.
    fn skin_palette(
        &mut self,
        files: &dyn Files,
        settings: &SurfaceRecolour,
        diffuse_path: &str,
        max_side: u32,
    ) -> Option<SkinPalette> {
        let mut found = [None, None];
        for (slot, name) in found
            .iter_mut()
            .zip([&settings.palette_map, &settings.mask_map])
        {
            let path = recolour_candidates(diffuse_path, name)
                .into_iter()
                .find(|path| files.exists(path))?;
            *slot = self.raw(files, &path, max_side);
        }
        let [Some(map), Some(mask)] = found else {
            return None;
        };
        // A mask that leaves everything out paints nothing.
        palette::mean_texels(&map, &mask)[0].as_ref()?;
        Some(SkinPalette {
            map,
            mask,
            palettes: settings.palettes,
        })
    }

    /// A material's palettes with a dye's in place of the numbers its art
    /// holds. A garment dye from the install brings the game's own numbers,
    /// which are used as they are. A dye known only by its colours has its
    /// numbers worked out from the palette map: the mean map texel under each
    /// palette is the colour the art was painted in, and the numbers are the
    /// step from that texel to the dye's colour.
    fn dyed_palettes(
        settings: &[SurfacePalette; 2],
        map: &Decoded,
        mask: &Decoded,
        dye: Dye,
    ) -> [SurfacePalette; 2] {
        if let Some(palettes) = dye.2 {
            return palettes;
        }
        let means = palette::mean_texels(map, mask);
        let fallback = means[0].or(means[1]).unwrap_or([1.0, 0.5, 0.5, 0.7]);
        let mut out = *settings;
        for ((palette, target), mean) in out.iter_mut().zip([dye.0, dye.1]).zip(means) {
            let (hue, saturation, brightness, contrast) =
                palette::numbers_for(mean.unwrap_or(fallback), target);
            palette.hue = hue;
            palette.saturation = saturation;
            palette.brightness = brightness;
            palette.contrast = contrast;
        }
        out
    }

    /// A `.dds` file's pixels, read from the install, capped, and shrunk if
    /// the run's budget cannot hold them. One file is decoded once: the
    /// opacity, the normal and the roughness are all made from these
    /// pixels, so a tested material does not pay for its rotation map
    /// twice.
    /// A texture's pixels by its install path, capped at `max_side`, decoded
    /// once per run. This is how a face's paint layers are read.
    pub fn texture(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: u32,
    ) -> Option<Arc<Decoded>> {
        self.raw(files, path, max_side)
    }

    fn raw_gpu(
        &mut self,
        files: &dyn Files,
        path: &str,
        max_side: Option<u32>,
    ) -> Option<Arc<dds::GpuTexture>> {
        let key = match max_side {
            Some(cap) => format!("gpu:{cap}:{path}"),
            None => format!("gpu:full:{path}"),
        };
        if let Some(cached) = self.gpu_textures.get(&key) {
            return cached.clone();
        }
        let bytes = files.read(path)?.ok()?;
        let made = dds::read_gpu(&bytes, max_side).ok().map(|tex| {
            self.textures_read += 1;
            Arc::new(tex)
        });
        self.gpu_textures.insert(key, made.clone());
        made
    }

    fn raw(&mut self, files: &dyn Files, path: &str, max_side: u32) -> Option<Arc<Decoded>> {
        let key = format!("raw:{max_side}:{path}");
        if let Some(cached) = self.textures.get(&key) {
            return cached.clone();
        }
        let made = self.decode(files, path, max_side).map(Arc::new);
        self.textures.insert(key, made.clone());
        made
    }

    fn decode(&mut self, files: &dyn Files, path: &str, max_side: u32) -> Option<Decoded> {
        let bytes = match files.read(path) {
            None => {
                self.missing.insert(path.to_string());
                return None;
            }
            Some(Err(error)) => {
                self.failed.insert(format!("{path}: {error}"));
                return None;
            }
            Some(Ok(bytes)) => bytes,
        };
        match dds::read_capped(&bytes, max_side) {
            Ok(decoded) => {
                let decoded = self.fit(decoded);
                self.textures_read += 1;
                Some(decoded)
            }
            Err(error) => {
                self.failed.insert(format!("{path}: {error}"));
                None
            }
        }
    }

    /// The texture, shrunk further while the run's budget cannot hold it: a
    /// coarser map beats a grey prop, so the floor is a single texel rather
    /// than a skip.
    fn fit(&mut self, decoded: Decoded) -> Decoded {
        let full = texels(&decoded);
        let decoded = dds::shrink_to_fit(&decoded, self.texels, self.budget);
        let fitted = texels(&decoded);
        if fitted < full {
            self.shrunk += 1;
        }
        self.texels += fitted;
        decoded
    }

    /// Takes every material, texture and sampler `other` resolved, under the
    /// keys it used, so work a run did on worker threads is not read or
    /// decoded again on the main one. The counts and the problems come with
    /// it, so [`report`](Self::report) still says what the whole run did.
    /// Every map of every material this library resolved, each with whether
    /// it holds numbers rather than colour (normal, roughness and direction
    /// maps): what a worker can turn into images ahead of time.
    pub fn maps(&self) -> Vec<(Arc<Decoded>, bool)> {
        maps_of(self.materials.values())
    }

    /// The maps of the materials `other` resolved that this library does not
    /// hold yet: the ones [`Library::absorb`] keeps from `other`.
    pub fn new_maps(&self, other: &Library) -> Vec<(Arc<Decoded>, bool)> {
        maps_of(
            other
                .materials
                .iter()
                .filter(|(key, _)| !self.materials.contains_key(*key))
                .map(|(_, made)| made),
        )
    }

    pub fn absorb(&mut self, other: &mut Library) {
        for (key, made) in other.materials.drain() {
            self.materials.entry(key).or_insert(made);
        }
        for (key, made) in other.textures.drain() {
            self.textures.entry(key).or_insert(made);
        }
        for (key, made) in other.gpu_textures.drain() {
            self.gpu_textures.entry(key).or_insert(made);
        }
        for (key, made) in other.samplers.drain() {
            self.samplers.entry(key).or_insert(made);
        }
        self.materials_read += other.materials_read;
        self.textures_read += other.textures_read;
        self.texels += other.texels;
        self.shrunk += other.shrunk;
        self.recoloured += other.recoloured;
        self.skin_kept += other.skin_kept;
        self.palette_missing.append(&mut other.palette_missing);
        self.missing.append(&mut other.missing);
        self.failed.append(&mut other.failed);
    }

    /// What the library did, for the run's log: how many materials and
    /// textures it read, what that cost, and what it could not read, so a
    /// wrong path or a changed format is named rather than silently missing.
    pub fn report(&self) -> String {
        let mut out = format!(
            "materials: {} read, {} textures decoded ({:.1} Mtexels; props at {PROP_MAX_SIDE} px, heads at {HEAD_MAX_SIDE} px)",
            self.materials_read,
            self.textures_read,
            self.texels as f64 / 1_000_000.0
        );
        if self.shrunk > 0 {
            out.push_str(&format!(
                "; {} shrunk further to fit the texel budget",
                self.shrunk
            ));
        }
        if self.recoloured > 0 {
            out.push_str(&format!(
                "; {} recoloured from their palette",
                self.recoloured
            ));
        }
        if self.skin_kept > 0 {
            let plural = if self.skin_kept == 1 { "" } else { "s" };
            out.push_str(&format!(
                "; {} skin material{plural} without a palette map and mask, tinted instead",
                self.skin_kept
            ));
        }
        if !self.palette_missing.is_empty() {
            out.push_str(&format!(
                "; {} palette maps not in the install, so those colours are the texture's own{}",
                self.palette_missing.len(),
                listed(&self.palette_missing)
            ));
        }
        if !self.missing.is_empty() {
            out.push_str(&format!(
                "; {} not in the install{}",
                self.missing.len(),
                listed(&self.missing)
            ));
        }
        if !self.failed.is_empty() {
            out.push_str(&format!(
                "; {} unreadable{}",
                self.failed.len(),
                listed(&self.failed)
            ));
        }
        out
    }
}

/// Whether a packed rotation map holds an opacity in its red channel: any
/// texel's red above the noise floor. An all-zero red is no opacity at all.
fn carries_opacity(rotation: &Decoded) -> bool {
    rotation.rgba.as_chunks::<4>().0.iter().any(|p| p[0] > 8)
}

/// The opacity a `look` draws with.
fn alpha(look: &mat::MaterialLook) -> Alpha {
    match (look.blended, look.cut) {
        (true, _) => Alpha::Blend,
        (false, Some(cut)) => Alpha::Mask(cut),
        (false, None) => Alpha::Opaque,
    }
}

/// `name`'s surface as its `.mat` says, without decoding a texture. `None`
/// when the name resolves to no install path, the file is not in the install
/// or it cannot be read; nothing is guessed.
pub fn surface(files: &dyn Files, name: &str) -> Option<Surface> {
    surface_at(files, &mat::install_path(name)?)
}

/// The same, at an install path.
pub fn surface_at(files: &dyn Files, path: &str) -> Option<Surface> {
    let bytes = files.read(path)?.ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let material = Material::read(text).ok()?;
    let look = material.look();
    Some(Surface {
        alpha: if material.additive() {
            Alpha::Add
        } else if material.multiply() {
            Alpha::Multiply
        } else {
            alpha(&look)
        },
        two_sided: look.two_sided,
        glows: look.glows,
    })
}

/// A decoded texture's texel count.
fn texels(decoded: &Decoded) -> usize {
    decoded.width as usize * decoded.height as usize
}

/// The first few of `items`, after a colon, and how many more there are.
fn listed(items: &BTreeSet<String>) -> String {
    const SHOWN: usize = 5;
    let shown: Vec<&str> = items.iter().take(SHOWN).map(String::as_str).collect();
    let mut out = format!(": {}", shown.join(", "));
    if items.len() > SHOWN {
        out.push_str(&format!(" and {} more", items.len() - SHOWN));
    }
    out
}

/// Where a recolouring's map can be, nearest first. The `.mat` usually
/// names the whole path, and that path is where the file is: a head's
/// mask sits in `art\dynamic\player_character\head\texture\___psd` while
/// its diffuse sits in `…\___psd\modernization`, and every material that
/// shares a plain `art\defaultassets\black` names it that way. A map named
/// with only its file still falls back to the diffuse's folder and then to
/// `resources`.
///
/// Checked on a real install 11-30: the human head's mask and the
/// defaultassets black both exist, and only the folder was wrong before.
pub fn recolour_candidates(diffuse_path: &str, name: &str) -> Vec<String> {
    let path = name
        .to_ascii_lowercase()
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string();
    let path = path.strip_prefix("resources/").unwrap_or(&path).to_string();
    let path = path.strip_suffix(".dds").unwrap_or(&path).to_string();
    let mut parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let Some(last) = parts.pop() else {
        return vec![];
    };
    let stem = last.to_string();
    let mut out = vec![];
    if !parts.is_empty() {
        out.push(format!("resources/{}/{stem}.dds", parts.join("/")));
    }
    let folder = diffuse_path
        .rsplit_once('/')
        .map(|(folder, _)| folder)
        .unwrap_or("resources");
    out.push(format!("{folder}/{stem}.dds"));
    out.push(format!("resources/{stem}.dds"));
    out.dedup();
    out
}

/// Maximum side length produced by [`upscale_2x_deposterize`], keeping 512 px
/// armor maps at 1024 px and 1024 px maps at 2048 px without blowing VRAM on
/// 4K mod textures.
pub const UPSCALE_MAX_SIDE: u32 = 2048;

/// Deposterizes and upscales an RGBA texture 2x on the CPU using an adaptive
/// hybrid 2x xBRZ + bilinear filter: strong diagonal and curved edges follow
/// xBRZ's 5x5 edge-directed interpolation to eliminate stair-stepping, while
/// subtle fabric and skin grain blends smoothly with bilinear filtering.
/// Textures already at or above [`UPSCALE_MAX_SIDE`] are returned unchanged.
pub fn upscale_2x_deposterize(map: &Decoded) -> Decoded {
    let (w, h) = (map.width, map.height);
    if w == 0 || h == 0 || w >= UPSCALE_MAX_SIDE || h >= UPSCALE_MAX_SIDE {
        return map.clone();
    }
    let texels = (w as usize) * (h as usize);
    if map.rgba.len() < texels * 4 {
        return map.clone();
    }
    let src = &map.rgba;
    let at = |buf: &[u8], x: i32, y: i32| -> [u8; 4] {
        let cx = x.clamp(0, w as i32 - 1) as usize;
        let cy = y.clamp(0, h as i32 - 1) as usize;
        let idx = (cy * (w as usize) + cx) * 4;
        [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
    };

    // Pass 1: deposterize 1-texel banding steps.
    let mut depost = vec![0u8; texels * 4];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let c = at(src, x, y);
            let l = at(src, x - 1, y);
            let r = at(src, x + 1, y);
            let u = at(src, x, y - 1);
            let d = at(src, x, y + 1);
            let mut out = c;
            for ch in 0..4 {
                let cv = c[ch] as i32;
                let h_same = (l[ch] as i32 - r[ch] as i32).abs() <= 2;
                let v_same = (u[ch] as i32 - d[ch] as i32).abs() <= 2;
                let mut acc = cv;
                let mut n = 1;
                if h_same && (cv - l[ch] as i32).abs() <= 24 {
                    acc += (l[ch] as i32 + r[ch] as i32) / 2;
                    n += 1;
                }
                if v_same && (cv - u[ch] as i32).abs() <= 24 {
                    acc += (u[ch] as i32 + d[ch] as i32) / 2;
                    n += 1;
                }
                out[ch] = (acc / n).clamp(0, 255) as u8;
            }
            let dst = ((y as usize) * (w as usize) + (x as usize)) * 4;
            depost[dst..dst + 4].copy_from_slice(&out);
        }
    }

    // Perceptual YCbCr-weighted colour distance (matching xBRZ's metric).
    let yuv_dist = |a: [u8; 4], b: [u8; 4]| -> f32 {
        let dr = a[0] as f32 - b[0] as f32;
        let dg = a[1] as f32 - b[1] as f32;
        let db = a[2] as f32 - b[2] as f32;
        let da = (a[3] as f32 - b[3] as f32) * 0.5;
        let dy = 0.299 * dr + 0.587 * dg + 0.114 * db;
        let dcb = -0.168736 * dr - 0.331264 * dg + 0.5 * db;
        let dcr = 0.5 * dr - 0.418688 * dg - 0.081312 * db;
        (dy * dy + 0.5 * dcb * dcb + 0.5 * dcr * dcr + da * da).sqrt()
    };

    let mix_px = |a: [u8; 4], b: [u8; 4], t: f32| -> [u8; 4] {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        [
            (a[0] as f32 * inv + b[0] as f32 * t).round() as u8,
            (a[1] as f32 * inv + b[1] as f32 * t).round() as u8,
            (a[2] as f32 * inv + b[2] as f32 * t).round() as u8,
            (a[3] as f32 * inv + b[3] as f32 * t).round() as u8,
        ]
    };

    // Evaluates one corner of center texel `e` using xBR's 5x5 directional
    // edge gradient, returning (blended_pixel, edge_confidence).
    let xbr_corner = |e: [u8; 4],
                      b: [u8; 4],
                      c: [u8; 4],
                      d: [u8; 4],
                      f: [u8; 4],
                      g: [u8; 4],
                      h: [u8; 4],
                      i: [u8; 4],
                      f4: [u8; 4],
                      h5: [u8; 4],
                      i4: [u8; 4],
                      i5: [u8; 4]|
     -> ([u8; 4], f32) {
        let e_grad = yuv_dist(e, c)
            + yuv_dist(e, g)
            + yuv_dist(i, h5)
            + yuv_dist(i, f4)
            + 4.0 * yuv_dist(h, f);
        let i_grad = yuv_dist(h, d)
            + yuv_dist(h, i5)
            + yuv_dist(f, i4)
            + yuv_dist(f, b)
            + 4.0 * yuv_dist(e, i);
        let diff = i_grad - e_grad;
        if diff <= 4.0 {
            return (e, 0.0);
        }
        // Pick the closer of the two orthogonal neighbors (`f` or `h`) to blend
        // into `e` along the detected diagonal edge.
        let px = if yuv_dist(e, f) <= yuv_dist(e, h) {
            f
        } else {
            h
        };
        let fg = yuv_dist(f, g);
        let hc = yuv_dist(h, c);
        let steep = if 2.0 * fg <= hc || 2.0 * hc <= fg {
            0.85
        } else {
            0.65
        };
        let conf = (diff / 22.0).clamp(0.0, 1.0);
        (mix_px(e, px, steep * conf), conf)
    };

    // Pass 2: Hybrid 2x xBRZ + bilinear upscale.
    let out_w = w * 2;
    let out_h = h * 2;
    let mut rgba = vec![0u8; (out_w as usize) * (out_h as usize) * 4];

    for y in 0..h as i32 {
        for x in 0..w as i32 {
            // 5x5 neighborhood around E = (x, y).
            let a1 = at(&depost, x - 1, y - 2);
            let b1 = at(&depost, x, y - 2);
            let c1 = at(&depost, x + 1, y - 2);
            let a0 = at(&depost, x - 2, y - 1);
            let a = at(&depost, x - 1, y - 1);
            let b = at(&depost, x, y - 1);
            let c = at(&depost, x + 1, y - 1);
            let c4 = at(&depost, x + 2, y - 1);
            let d0 = at(&depost, x - 2, y);
            let d = at(&depost, x - 1, y);
            let e = at(&depost, x, y);
            let f = at(&depost, x + 1, y);
            let f4 = at(&depost, x + 2, y);
            let g0 = at(&depost, x - 2, y + 1);
            let g = at(&depost, x - 1, y + 1);
            let h = at(&depost, x, y + 1);
            let i = at(&depost, x + 1, y + 1);
            let i4 = at(&depost, x + 2, y + 1);
            let g5 = at(&depost, x - 1, y + 2);
            let h5 = at(&depost, x, y + 2);
            let i5 = at(&depost, x + 1, y + 2);

            // Four corners of E: top-left, top-right, bottom-left, bottom-right.
            let (e0_xbr, c0) = xbr_corner(e, h, g, f, d, c, b, a, a0, b1, a1, d0);
            let (e1_xbr, c1_conf) = xbr_corner(e, d, a, h, b, i, f, c, c1, f4, b1, c4);
            let (e2_xbr, c2) = xbr_corner(e, f, i, b, h, a, d, g, g5, d0, g0, h5);
            let (e3_xbr, c3) = xbr_corner(e, b, c, d, f, g, h, i, f4, h5, i4, i5);

            // Crisp 2x bicubic-like fallback (tight 0.125 neighbor blend keeps detail
            // sharp without bilinear muddiness), blended with xBRZ on edges.
            let crisp = |p00: [u8; 4], p10: [u8; 4], p01: [u8; 4], p11: [u8; 4]| -> [u8; 4] {
                mix_px(mix_px(p00, p10, 0.14), mix_px(p01, p11, 0.14), 0.14)
            };
            let e0_bil = crisp(e, d, b, a);
            let e1_bil = crisp(e, f, b, c);
            let e2_bil = crisp(e, d, h, g);
            let e3_bil = crisp(e, f, h, i);

            let corners = [
                (0usize, 0usize, e0_xbr, e0_bil, c0),
                (1, 0, e1_xbr, e1_bil, c1_conf),
                (0, 1, e2_xbr, e2_bil, c2),
                (1, 1, e3_xbr, e3_bil, c3),
            ];
            for (sx, sy, xbr_px, crisp_px, conf) in corners {
                // Use xBRZ on edges (up to 95%) and crisp sub-texels in flat areas.
                let hybrid = mix_px(crisp_px, xbr_px, 0.95 * conf);
                let ox = (x as usize) * 2 + sx;
                let oy = (y as usize) * 2 + sy;
                let dst = (oy * (out_w as usize) + ox) * 4;
                rgba[dst..dst + 4].copy_from_slice(&hybrid);
            }
        }
    }

    Decoded {
        width: out_w,
        height: out_h,
        rgba,
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn an_empty_rotation_red_keeps_the_diffuse_alpha() {
        let map = |rgba: Vec<u8>| super::Decoded {
            width: 2,
            height: 1,
            rgba,
        };
        assert!(!super::carries_opacity(&map(vec![
            0, 120, 0, 110, 0, 90, 0, 100
        ])));
        assert!(super::carries_opacity(&map(vec![
            0, 120, 0, 110, 200, 90, 0, 100
        ])));
    }

    #[test]
    fn srgb_tables_match_the_curve() {
        use super::{to_linear, to_linear_exact, to_srgb, to_srgb_exact};
        for b in 0..=255u8 {
            assert_eq!(to_linear(b), to_linear_exact(b));
            assert_eq!(to_srgb(to_linear(b)), b, "byte {b} round trip");
        }
        for i in 0..2000 {
            let v = i as f32 / 1999.0;
            let (a, e) = (to_srgb(v), to_srgb_exact(v));
            assert!(a.abs_diff(e) <= 1, "{v}: {a} vs {e}");
        }
    }

    #[test]
    fn a_face_takes_its_complexion_and_then_its_makeup() {
        let one = |rgba: [u8; 4]| Decoded {
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
        };
        let skin = one([200, 160, 140, 255]);
        // A complexion texel at half grey halves the skin's linear light, not
        // its sRGB byte. sRGB would leave it at (100, 80, 70), far too light,
        // and that is what made a face's brows and eye shading disappear.
        let brow = one([128, 128, 128, 255]);
        let out = painted_face(&skin, Some(&brow), None, None);
        assert_eq!(&out.rgba[..3], &[99, 78, 67]);
        // Makeup at alpha 0 changes nothing, and at full alpha replaces it.
        let none = one([10, 20, 30, 0]);
        assert_eq!(painted_face(&skin, None, None, Some(&none)).rgba, skin.rgba);
        let full = one([10, 20, 30, 255]);
        assert_eq!(
            &painted_face(&skin, None, None, Some(&full)).rgba[..3],
            &[10, 20, 30]
        );
        // A scar's blue channel shades the skin the way a complexion does,
        // and a scar texel with white blue changes nothing.
        let groove = one([0, 128, 128, 128]);
        assert_eq!(
            &painted_face(&skin, None, Some(&groove), None).rgba[..3],
            &[99, 78, 67]
        );
        let clear = one([0, 128, 255, 128]);
        assert_eq!(
            painted_face(&skin, None, Some(&clear), None).rgba,
            skin.rgba
        );
    }

    #[test]
    fn a_scar_bends_the_heads_normals_and_a_flat_scar_does_not() {
        let one = |rgba: [u8; 4]| Decoded {
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
        };
        // An unpacked normal map that leans right, and a packed scar that is
        // flat (x and y at the middle, 128).
        let base = one([166, 128, 249, 255]);
        let flat = one([0, 128, 255, 128]);
        let same = scarred_normal(&base, &flat);
        for axis in 0..3 {
            assert!(
                (i32::from(same.rgba[axis]) - i32::from(base.rgba[axis])).abs() <= 1,
                "{:?} against {:?}",
                same.rgba,
                base.rgba
            );
        }
        // A scar that leans left (packed x in alpha) cancels the lean.
        let left = one([0, 128, 255, 89]);
        let out = scarred_normal(&base, &left);
        assert!((i32::from(out.rgba[0]) - 128).abs() <= 3, "{:?}", out.rgba);
        assert!(out.rgba[2] > 250, "{:?}", out.rgba);
    }

    #[test]
    fn hair_keeps_its_strands_when_its_map_has_no_alpha() {
        // A hair map is cut out by its rotation map, so its own alpha is zero.
        // The strands must still differ, and the map's mean must land on the
        // colour at the body value.
        let pixels = Decoded {
            width: 2,
            height: 1,
            rgba: vec![8, 8, 8, 0, 40, 40, 40, 0],
        };
        let out = tinted_hair(&pixels, [230, 123, 54]);
        let (dark, light) = (out.rgba[0], out.rgba[4]);
        assert!(light > dark * 2, "strands {dark} and {light} are too alike");
        // Every texel is the hair colour times its own share of the mean.
        assert!(out.rgba[1] < out.rgba[0] && out.rgba[2] < out.rgba[1]);
    }

    #[test]
    fn hair_tint_deepens_bright_picker_swatches() {
        let uniform = Decoded {
            width: 1,
            height: 1,
            rgba: vec![38, 28, 18, 255],
        };
        // Kira's auburn swatch ([229, 124, 54]) deepens into auburn rather than
        // staying bright orange, and black hair's grey swatch ([75, 70, 63])
        // deepens into near-black.
        let auburn = tinted_hair(&uniform, [229, 124, 54]);
        assert!(
            (120..=145).contains(&auburn.rgba[0]) && auburn.rgba[1] <= 45,
            "auburn {:?}",
            &auburn.rgba[..3]
        );
        let black = tinted_hair(&uniform, [75, 70, 63]);
        assert!(
            black.rgba[0] <= 20 && black.rgba[1] <= 20 && black.rgba[2] <= 20,
            "black {:?}",
            &black.rgba[..3]
        );
    }

    use super::*;

    /// An install made of the files a test writes.
    struct Map(HashMap<String, Vec<u8>>);

    impl Map {
        fn new() -> Self {
            Map(HashMap::new())
        }

        fn file(mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Self {
            self.0.insert(path.to_string(), bytes.into());
            self
        }
    }

    impl Files for Map {
        fn read(&self, path: &str) -> Option<Result<Vec<u8>, String>> {
            self.0.get(path).map(|bytes| Ok(bytes.clone()))
        }
    }

    /// An uncompressed 32-bit `.dds` of one colour.
    fn dds(width: u32, height: u32, colour: [u8; 4]) -> Vec<u8> {
        let mut out = vec![0u8; 128];
        out[0..4].copy_from_slice(b"DDS ");
        out[4..8].copy_from_slice(&124u32.to_le_bytes());
        out[12..16].copy_from_slice(&height.to_le_bytes());
        out[16..20].copy_from_slice(&width.to_le_bytes());
        out[76..80].copy_from_slice(&32u32.to_le_bytes());
        out[88..92].copy_from_slice(&32u32.to_le_bytes());
        for (i, mask) in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]
            .iter()
            .enumerate()
        {
            out[92 + i * 4..96 + i * 4].copy_from_slice(&mask.to_le_bytes());
        }
        // Stored BGRA, its channels taken from the header's masks.
        let bgra = [colour[2], colour[1], colour[0], colour[3]];
        for _ in 0..width * height {
            out.extend_from_slice(&bgra);
        }
        out
    }

    /// A `.mat` naming the texture inputs it is given.
    fn mat(alpha: &str, textures: &[(&str, &str)]) -> String {
        let mut text = format!("<Material><Derived>Uber</Derived><AlphaMode>{alpha}</AlphaMode>");
        for (semantic, path) in textures {
            text.push_str(&format!(
                "<input><semantic>{semantic}</semantic><type>texture</type><value>{path}</value></input>"
            ));
        }
        text.push_str("</Material>");
        text
    }

    #[test]
    fn a_library_takes_what_another_resolved() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file("resources/art/x_d.dds", dds(4, 4, [10, 20, 30, 255]));
        // A worker thread reads the material, and the library that draws it
        // takes the work: the same material is neither read nor decoded
        // again when the look asks for it.
        let mut worker = Library::default();
        assert!(
            worker
                .capped_maps_dyed(
                    &files,
                    "resources/art/a.mat",
                    HEAD_MAX_SIDE,
                    Maps::All,
                    None,
                )
                .is_some()
        );
        let mut library = Library::default();
        library.absorb(&mut worker);
        assert!(
            library
                .capped_maps_dyed(
                    &files,
                    "resources/art/a.mat",
                    HEAD_MAX_SIDE,
                    Maps::All,
                    None,
                )
                .is_some()
        );
        assert_eq!(
            library.textures_read, 1,
            "the texture was not decoded again"
        );
        assert_eq!(library.materials_read, 1, "the material was not read again");
    }

    #[test]
    fn a_texture_two_materials_share_is_decoded_once() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file(
                "resources/art/b.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file("resources/art/x_d.dds", dds(4, 4, [10, 20, 30, 255]));
        let mut library = Library::default();
        assert!(library.named(&files, r"\art\a").is_some());
        assert!(library.named(&files, r"\art\b").is_some());
        assert_eq!(library.materials_read, 2);
        assert_eq!(library.textures_read, 1, "one file, decoded once");
        assert_eq!(library.texels, 4 * 4);
    }

    #[test]
    fn props_and_heads_are_priced_at_their_own_caps() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file(
                "resources/head.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file("resources/art/x_d.dds", dds(4, 4, [10, 20, 30, 255]));
        let mut library = Library::default();
        let prop = library.named(&files, r"\art\a").unwrap();
        let head = library.at(&files, "resources/head.mat").unwrap();
        assert_eq!((prop.cap, head.cap), (PROP_MAX_SIDE, HEAD_MAX_SIDE));
        // A 4×4 file is under both caps, so the sizes are the same; the
        // two caps still decode it separately, as the library documents.
        assert_eq!(library.textures_read, 2);
        assert_eq!(library.texels, 2 * 4 * 4);
    }

    #[test]
    fn a_cap_shrinks_a_big_map_and_a_spent_budget_shrinks_it_further() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat("None", &[("DiffuseMap", r"\art\big_d")]),
            )
            .file("resources/art/big_d.dds", dds(8, 8, [10, 20, 30, 255]));
        let mut library = Library::with_budget(4);
        let material = library.named(&files, r"\art\a").unwrap();
        let diffuse = material.diffuse.as_ref().unwrap();
        assert_eq!((diffuse.width, diffuse.height), (2, 2));
        assert_eq!(library.shrunk, 1, "the budget cut it coarser");

        // A fresh run with room to spare leaves the 8×8 map as it is.
        let mut roomy = Library::default();
        let material = roomy.named(&files, r"\art\a").unwrap();
        assert_eq!(material.diffuse.as_ref().unwrap().width, 8);
        assert_eq!(roomy.shrunk, 0);
    }

    #[test]
    fn a_normal_map_is_the_rotation_map_unpacked() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat(
                    "None",
                    &[("DiffuseMap", r"\art\x_d"), ("RotationMap1", r"\art\x_n")],
                ),
            )
            .file("resources/art/x_d.dds", dds(4, 4, [200, 100, 50, 255]))
            .file("resources/art/x_n.dds", dds(4, 4, [0, 128, 90, 128]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        let normal = material
            .normal
            .as_ref()
            .expect("the rotation map is the normal map");
        // The packed blue is the glow, so it does not come through.
        assert_eq!(normal.rgba[2], 255, "a flat normal points out");
        assert_eq!(normal.rgba[3], 255);
        assert_eq!(library.textures_read, 2);
        assert!(matches!(material.alpha, Alpha::Opaque));
        // Opaque: the rotation map is not used as opacity, so the diffuse
        // keeps its own alpha.
        assert_eq!(material.diffuse.as_ref().unwrap().rgba[3], 255);
    }

    #[test]
    fn a_tested_material_takes_its_opacity_from_the_rotation_map() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat(
                    "Test",
                    &[("DiffuseMap", r"\art\x_d"), ("RotationMap1", r"\art\x_n")],
                ),
            )
            .file("resources/art/x_d.dds", dds(2, 2, [200, 100, 50, 255]))
            .file("resources/art/x_n.dds", dds(2, 2, [255, 128, 0, 128]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        assert_eq!(material.alpha, Alpha::Mask(0.5));
        assert_eq!(
            material.diffuse.as_ref().unwrap().rgba[3],
            0,
            "red 255 is fully see-through"
        );
        // Tested: the rotation map is decoded once for the normal map, and
        // the same pixels give the opacity.
        assert_eq!(library.textures_read, 2);
    }

    #[test]
    fn a_missing_texture_is_named_and_the_material_still_resolves() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat("None", &[("DiffuseMap", r"\art\gone_d")]),
            )
            .file(
                "resources/art/b.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file("resources/art/x_d.dds", dds(2, 2, [1, 2, 3, 255]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        assert!(material.diffuse.is_none());
        assert_eq!(library.missing.len(), 1);
        assert!(library.report().contains("not in the install"));

        // A material file that is not there is reported too, and resolves
        // to nothing rather than to a guess.
        assert!(library.named(&files, r"\art\nothing").is_none());
        assert_eq!(library.missing.len(), 2);
    }

    #[test]
    fn unreadable_files_are_reported_with_the_reason() {
        let files = Map::new()
            .file("resources/art/a.mat", b"<Material>".to_vec())
            .file("resources/art/b.mat", b"\xff\xfe".to_vec())
            .file(
                "resources/art/c.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file("resources/art/x_d.dds", b"not a dds".to_vec());
        let mut library = Library::default();
        assert!(library.named(&files, r"\art\a").is_none());
        assert!(library.named(&files, r"\art\b").is_none());
        assert!(library.named(&files, r"\art\c").is_some());
        assert_eq!(library.failed.len(), 3, "{:?}", library.failed);
        let report = library.report();
        assert!(report.contains("3 unreadable"), "{report}");
    }

    #[test]
    fn a_palette_recolours_the_diffuse_where_its_mask_says() {
        let garment = mat(
            "None",
            &[
                ("DiffuseMap", r"\art\x_d"),
                ("PaletteMap", r"\art\x_pal"),
                ("PaletteMaskMap", r"\art\x_pm"),
            ],
        )
        .replace("Uber", "Garment")
        .replace("</Material>", "<input><semantic>palette1</semantic><type>vector4</type><value>0.5, 0.5, 0, 1</value></input></Material>");
        let files = Map::new()
            .file("resources/art/a.mat", garment)
            .file("resources/art/x_d.dds", dds(2, 2, [255, 0, 0, 255]))
            .file("resources/art/x_pal.dds", dds(1, 1, [255, 0, 0, 255]))
            .file("resources/art/x_pm.dds", dds(1, 1, [255, 0, 0, 255]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        assert!(material.recolour, "the palette was applied");
        let diffuse = material.diffuse.as_ref().unwrap();
        // The map holds numbers, not a colour: a red texel is full occlusion,
        // no hue, no saturation and half lightness. A palette with no
        // saturation leaves no hue to turn, so the texel comes out neutral
        // grey, and the two palette maps are decoded too.
        assert_eq!(&diffuse.rgba[..4], &[180, 180, 180, 255]);
        assert_eq!(library.textures_read, 3);
        assert!(library.report().contains("1 recoloured from their palette"));
    }

    #[test]
    fn skin_keeps_the_colour_it_was_painted_with() {
        // A `SkinB` head's palette numbers come from the character's own
        // skin colour, so the file's neutral numbers are not painted when it
        // is read; the skin is painted once the colour is known.
        let head = mat(
            "None",
            &[
                ("DiffuseMap", r"\art\x_d"),
                ("PaletteMap", r"\art\x_pal"),
                ("PaletteMaskMap", r"\art\x_pm"),
            ],
        )
        .replace("Uber", "SkinB");
        let files = Map::new()
            .file("resources/art/a.mat", head)
            .file("resources/art/x_d.dds", dds(2, 2, [255, 0, 0, 255]))
            .file("resources/art/x_pal.dds", dds(1, 1, [255, 140, 120, 170]))
            .file("resources/art/x_pm.dds", dds(1, 1, [255, 0, 0, 255]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        assert!(!material.recolour, "the palette was not applied");
        let diffuse = material.diffuse.as_ref().unwrap();
        assert_eq!(&diffuse.rgba[..4], &[255, 0, 0, 255]);
        // Its palette map and mask are kept for when the colour is known.
        assert!(material.skin_palette.is_some());
        assert_eq!(library.skin_kept, 0);
        let painted = material.skin_painted(diffuse, [63, 106, 109]);
        assert!(
            painted.rgba[0] < painted.rgba[1],
            "{:?}",
            &painted.rgba[..4]
        );
    }

    #[test]
    fn a_map_is_looked_for_in_the_folder_it_names() {
        // A `.mat` value that already is an install path is used as it
        // stands.
        assert_eq!(
            recolour_candidates(
                "resources/art/dynamic/player_character/head/texture/___psd/modernization/head_d.dds",
                "resources/art/defaultassets/black.dds"
            )[0],
            "resources/art/defaultassets/black.dds"
        );
        let head = recolour_candidates(
            "resources/art/dynamic/player_character/head/texture/___psd/modernization/head_d.dds",
            r"\art\dynamic\player_character\head\texture\___psd\head_human_non_a01c01_u_m",
        );
        assert_eq!(
            head[0],
            "resources/art/dynamic/player_character/head/texture/___psd/head_human_non_a01c01_u_m.dds"
        );
        assert_eq!(
            recolour_candidates("resources/art/x_d.dds", r"art\defaultassets\black")[0],
            "resources/art/defaultassets/black.dds"
        );
        // A name with no folder still tries beside the diffuse, then
        // `resources`.
        let bare = recolour_candidates("resources/art/x_d.dds", "black");
        assert_eq!(bare, ["resources/art/black.dds", "resources/black.dds"]);
    }

    #[test]
    fn a_palette_with_a_missing_map_is_named_and_left_alone() {
        let garment = mat(
            "None",
            &[
                ("DiffuseMap", r"\art\x_d"),
                ("PaletteMap", r"\art\x_pal"),
                ("PaletteMaskMap", r"\art\x_pm"),
            ],
        )
        .replace("Uber", "Garment")
        .replace("</Material>", "<input><semantic>palette1</semantic><type>vector4</type><value>0.5, 0.5, 0, 1</value></input></Material>");
        let files = Map::new()
            .file("resources/art/a.mat", garment)
            .file("resources/art/x_d.dds", dds(2, 2, [255, 0, 0, 255]))
            .file("resources/art/x_pal.dds", dds(1, 1, [255, 0, 0, 255]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        assert!(!material.recolour);
        assert_eq!(
            material.diffuse.as_ref().unwrap().rgba[0],
            255,
            "the texture's own red"
        );
        assert!(
            library.report().contains("palette maps not in the install"),
            "{}",
            library.report()
        );
    }

    #[test]
    fn a_surface_says_whether_it_hides_what_is_behind_it() {
        let files = Map::new()
            .file(
                "resources/art/solid.mat",
                mat("None", &[("DiffuseMap", r"\art\x_d")]),
            )
            .file("resources/art/glass.mat", mat("Blend", &[]))
            .file(
                "resources/art/hologram.mat",
                mat("None", &[]).replace("Uber", "EmissiveOnly"),
            )
            .file("resources/art/cut.mat", mat("Test", &[]));
        let solid = surface(&files, r"\art\solid").expect("opaque");
        assert_eq!(solid.alpha, Alpha::Opaque);
        assert!(solid.solid());
        assert!(!surface(&files, r"\art\glass").expect("blended").solid());
        assert!(
            !surface(&files, r"\art\hologram")
                .expect("a hologram")
                .solid()
        );
        assert!(!surface(&files, r"\art\cut").expect("tested").solid());
        assert!(surface(&files, r"\art\missing").is_none());
    }

    #[test]
    fn a_skin_tint_paints_a_maps_average_the_chosen_colour() {
        // A head's map painted in one neutral tone with a dark detail on it:
        // the tint moves the tone and keeps the detail's contrast.
        let map = Decoded {
            width: 2,
            height: 1,
            rgba: vec![200, 160, 140, 255, 100, 80, 70, 255],
        };
        let tinted = tinted_skin(&map, [136, 115, 108]);
        let light = |at: usize| {
            let p = &tinted.rgba[at..at + 3];
            0.2126 * to_linear(p[0]) + 0.7152 * to_linear(p[1]) + 0.0722 * to_linear(p[2])
        };
        assert!(
            light(4) < light(0) * 0.3,
            "the dark texel stays well below the light one"
        );
        assert_eq!(tinted.rgba[3], 255);
        assert_eq!((tinted.width, tinted.height), (2, 1));
        // A map in one tone becomes the chosen colour itself.
        let flat = Decoded {
            width: 1,
            height: 1,
            rgba: vec![190, 160, 90, 255],
        };
        let painted = tinted_skin(&flat, [63, 106, 109]);
        for (got, want) in painted.rgba[..3].iter().zip([63u8, 106, 109]) {
            assert!(got.abs_diff(want) <= 1, "{:?}", &painted.rgba[..3]);
        }
    }

    #[test]
    fn a_lighter_part_of_a_skin_map_keeps_the_skins_hue() {
        // A Twi'lek's map: the face in a warm tone, the lekku lighter and a
        // little paler. Painted teal, the lekku must come out a lighter teal,
        // not the blue-white that scaling each channel gave.
        let map = Decoded {
            width: 2,
            height: 1,
            rgba: vec![190, 150, 70, 255, 230, 215, 150, 255],
        };
        let tinted = tinted_skin(&map, [63, 106, 109]);
        let [r, g, b] = [tinted.rgba[4], tinted.rgba[5], tinted.rgba[6]];
        assert!(r < g && r < b, "lekku stay teal: {r} {g} {b}");
        assert!(b <= g + 25, "lekku do not swing blue: {r} {g} {b}");
        let face = &tinted.rgba[..3];
        assert!(face[0] < face[1], "the face is teal too: {face:?}");
    }

    #[test]
    fn a_gloss_map_becomes_roughness() {
        let files = Map::new()
            .file(
                "resources/art/a.mat",
                mat(
                    "None",
                    &[("DiffuseMap", r"\art\x_d"), ("GlossMap", r"\art\x_s")],
                ),
            )
            .file("resources/art/x_d.dds", dds(2, 2, [1, 2, 3, 255]))
            .file("resources/art/x_s.dds", dds(2, 2, [0, 0, 0, 255]));
        let mut library = Library::default();
        let material = library.named(&files, r"\art\a").unwrap();
        let rough = material.roughness.as_ref().expect("gloss is roughness");
        assert_eq!(rough.rgba[1], 255, "no gloss is fully rough");
        assert_eq!(library.textures_read, 2);
    }

    #[test]
    fn character_shader_kind_and_params_are_read_from_mat() {
        let hair_mat = r#"<Material><Derived>HairC</Derived><AlphaMode>None</AlphaMode>
            <input><semantic>RimWidth</semantic><type>float</type><value>2.0</value></input>
            <input><semantic>RimStrength</semantic><type>float</type><value>0.8</value></input>
        </Material>"#;
        let skin_mat = r#"<Material><Derived>SkinB</Derived><AlphaMode>None</AlphaMode>
            <input><semantic>FleshBrightness</semantic><type>float</type><value>0.14</value></input>
            <input><semantic>FlushTone</semantic><type>vector3</type><value>0.9,0.3,0.2</value></input>
        </Material>"#;
        let eye_mat = r#"<Material><Derived>Eye</Derived><AlphaMode>None</AlphaMode></Material>"#;
        let files = Map::new()
            .file("resources/art/hair.mat", hair_mat)
            .file("resources/art/skin.mat", skin_mat)
            .file("resources/art/eye.mat", eye_mat);
        let mut library = Library::default();
        let hair = library.named(&files, r"\art\hair").unwrap();
        assert_eq!(hair.shader, ShaderKind::Hair);
        assert!((hair.character.rim_width - 2.0).abs() < 1e-4);
        assert!((hair.character.rim_strength - 0.8).abs() < 1e-4);

        let skin = library.named(&files, r"\art\skin").unwrap();
        assert_eq!(skin.shader, ShaderKind::Skin);
        assert!((skin.character.flesh_brightness - 0.14).abs() < 1e-4);
        assert!((skin.character.flush_tone[0] - 0.9).abs() < 1e-4);

        let eye = library.named(&files, r"\art\eye").unwrap();
        assert_eq!(eye.shader, ShaderKind::Eye);
    }

    #[test]
    fn upscale_2x_doubles_dimensions_and_respects_cap() {
        let small = Decoded {
            width: 4,
            height: 4,
            rgba: vec![120; 4 * 4 * 4],
        };
        let up = upscale_2x_deposterize(&small);
        assert_eq!((up.width, up.height), (8, 8));
        assert!(up.rgba.iter().all(|&b| b == 120));

        let large = Decoded {
            width: UPSCALE_MAX_SIDE,
            height: 4,
            rgba: vec![90; (UPSCALE_MAX_SIDE as usize) * 4 * 4],
        };
        let same = upscale_2x_deposterize(&large);
        assert_eq!((same.width, same.height), (UPSCALE_MAX_SIDE, 4));
    }
}
