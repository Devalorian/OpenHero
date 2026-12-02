//! A recolourable material's palette, applied to its diffuse: skin, hair,
//! eyes and cloth get the hues their `.mat` or their dye asks for instead of
//! the flat colours the texture was painted in.
//!
//! Which texels are recoloured, and by which palette, is read from the
//! game's own pixel shader. `shaders.bin` holds `SkinB` as Direct3D 9
//! bytecode, and its palette block does this for each texel:
//!
//! - it samples the mask map at the diffuse's own uv;
//! - the mask's red and green are added for how much of the texel the
//!   recolour covers, so a texel with a black mask keeps its colour;
//! - red against green picks which palette's numbers apply, red at or above
//!   green choosing the first;
//! - it samples the palette map at the same uv with a level of detail of one,
//!   which is the blur a mip below the walk gives.
//!
//! The colour a covered texel takes is built as the community's HeroEngine
//! shader graphs for Blender build it (`OpenHero_Reference/blender shaders`,
//! the `HuePixel` and `ManipulateHSL` groups). The palette map is not a
//! picture. Each of its channels holds one number:
//!
//! - red is ambient occlusion, the baked shading in creases;
//! - green is the hue, stored as `green × 0.392 − 0.098`;
//! - blue is the saturation, stored as `blue × 0.588`;
//! - alpha is the lightness, stored as `alpha × 0.706`.
//!
//! The palette then moves those numbers. The hue is turned by the palette's
//! hue and wrapped round. The saturation is raised to the power of the
//! palette's saturation and multiplied by one minus it. The lightness is
//! raised to the power of the contrast, multiplied by the contrast, and lifted
//! by the brightness. The occlusion, itself lifted by the brightness,
//! multiplies the lightness. The result is turned from hue, saturation and
//! lightness into a colour and blended over the diffuse by the mask's amount.
//!
//! The saturation formula was checked against the install: the
//! representative colour each garment dye file stores is matched far better
//! by this formula than by the other ways of applying a saturation tried
//! (`docs/REFERENCES.md`).
//!
//! Every material in the install carries the same numbers, hue 0,
//! saturation 0.5, brightness 0 and contrast 1, because a character's own
//! skin, hair and dye colours replace them at run time. A material with all
//! four numbers zero reads as that same set, because zeros would paint it
//! black.

use fmt_swtor::dds::Decoded;
use fmt_swtor::mat::SurfacePalette;

/// How the palette map's green channel stores the hue: the hue is
/// `green × HUE_SCALE + HUE_OFFSET`, before the palette turns it.
const HUE_SCALE: f32 = 0.706 - 0.3137;
const HUE_OFFSET: f32 = 0.3137 - 0.4118;
/// The palette map's blue channel times this is the saturation.
const SATURATION_SCALE: f32 = 0.5882;
/// The palette map's alpha times this is the lightness.
const LIGHTNESS_SCALE: f32 = 0.7059;

/// The two palettes a material shifts its colours by, and the maps that say
/// where and from which hue.
pub struct Recolour<'a> {
    pub palettes: [SurfacePalette; 2],
    /// The map each recoloured texel takes its colour from, if the install
    /// has it. Without one there is no colour to move to, and the diffuse is
    /// left alone.
    pub palette_map: Option<&'a Decoded>,
    /// Where the recolour applies: red and green for the amount and the
    /// palette, blue for the metallic mask.
    pub mask: &'a Decoded,
}

/// `diffuse` with its paletted pixels recoloured. Pixels the mask leaves at
/// zero keep their colour, and so does everything when there is no palette
/// map to take a colour from.
pub fn recolour(diffuse: &Decoded, recolour: &Recolour) -> Decoded {
    let mut out = diffuse.clone();
    let (width, height) = (diffuse.width, diffuse.height);
    let texels = (width as usize) * (height as usize);
    if width == 0 || height == 0 || diffuse.rgba.len() < texels * 4 {
        return out;
    }
    for y in 0..height {
        let across = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let along = (x as f32 + 0.5) / width as f32;
            let at = ((y * width + x) * 4) as usize;
            let mask = sample(recolour.mask, along, across);
            let pixel = [diffuse.rgba[at], diffuse.rgba[at + 1], diffuse.rgba[at + 2]];
            out.rgba[at..at + 3].copy_from_slice(&shifted(pixel, mask, along, across, recolour));
        }
    }
    out
}

/// One texel with the shader's palette block applied: the colour the palette
/// map's numbers give under the chosen palette, blended into the diffuse by
/// the amount the mask's red and green add up to. A texel whose mask is
/// black, and every texel when no palette map is in hand, comes back as it
/// went in.
fn shifted(pixel: [u8; 3], mask: [u8; 4], along: f32, across: f32, recolour: &Recolour) -> [u8; 3] {
    let Some((amount, palette)) = weights(mask) else {
        return pixel;
    };
    let Some(map) = recolour.palette_map else {
        return pixel;
    };
    let target = hue_pixel(averaged(map, along, across), &recolour.palettes[palette]);
    [
        blended(pixel[0], target[0], amount),
        blended(pixel[1], target[1], amount),
        blended(pixel[2], target[2], amount),
    ]
}

/// How much of a texel the recolour covers, and which palette's numbers
/// apply: the mask's red and green added and clamped, with red at or above
/// green choosing the first palette. `None` for a black mask, which the
/// shader skips whole.
fn weights(mask: [u8; 4]) -> Option<(f32, usize)> {
    let red = f32::from(mask[0]) / 255.0;
    let green = f32::from(mask[1]) / 255.0;
    let amount = (red + green).clamp(0.0, 1.0);
    if amount <= 0.0 {
        return None;
    }
    Some((amount, if red >= green { 0 } else { 1 }))
}

/// One channel moved `amount` of the way from `pixel` to `target`, both in
/// 0..1, as the rounded eight-bit result.
fn blended(pixel: u8, target: f32, amount: f32) -> u8 {
    let from = f32::from(pixel) / 255.0;
    let mixed = from + (target - from) * amount;
    (mixed.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A palette map's texel at `along`/`across`, all four channels in 0..1,
/// averaged over the 2×2 texels the coordinate falls in: the blur the
/// shader's level of detail of one gives, since only the top level is
/// decoded. A map one texel wide or high averages over what it has, and a
/// map with no texels is all zero.
fn averaged(image: &Decoded, along: f32, across: f32) -> [f32; 4] {
    let (width, height) = (image.width, image.height);
    if width == 0 || height == 0 {
        return [0.0; 4];
    }
    let x = ((along * width as f32) as u32).min(width.saturating_sub(1));
    let y = ((across * height as f32) as u32).min(height.saturating_sub(1));
    let mut sum = [0.0f32; 4];
    let mut texels = 0.0f32;
    for dy in 0..2 {
        for dx in 0..2 {
            let at = (((y + dy).min(height - 1) * width) + (x + dx).min(width - 1)) * 4;
            let at = at as usize;
            if at + 3 >= image.rgba.len() {
                continue;
            }
            for (channel, sum) in sum.iter_mut().enumerate() {
                *sum += f32::from(image.rgba[at + channel]);
            }
            texels += 1.0;
        }
    }
    if texels == 0.0 {
        return [0.0; 4];
    }
    sum.map(|channel| channel / texels / 255.0)
}

/// The colour one palette map texel gives under `palette`, in the 0..1
/// space the diffuse's bytes are in. `texel` is the map's red, green, blue
/// and alpha in 0..1. This is the `HuePixel` group of the HeroEngine shader
/// graphs: the map's hue, saturation and lightness, moved by the palette,
/// with the lightness darkened by the map's occlusion.
pub fn hue_pixel(texel: [f32; 4], palette: &SurfacePalette) -> [f32; 3] {
    let (hue, saturation, brightness, contrast) = neutral(palette);
    let [occlusion, green, blue, alpha] = texel;
    let h = (green * HUE_SCALE + HUE_OFFSET + hue).rem_euclid(1.0);
    let s = ((blue * SATURATION_SCALE).powf(saturation) * (1.0 - saturation)).clamp(0.0, 1.0);
    let l = brightness + (1.0 - brightness) * contrast * (alpha * LIGHTNESS_SCALE).powf(contrast);
    let occlusion = (occlusion * ((brightness + 1.0) - brightness * occlusion)).clamp(0.0, 1.0);
    hsl_to_rgb(h, s, (l * occlusion).clamp(0.0, 1.0))
}

/// A palette's four numbers with the ones a material without numbers reads
/// as: hue zero, saturation one half, brightness zero and contrast one, which
/// is the set every shipped material carries.
fn neutral(palette: &SurfacePalette) -> (f32, f32, f32, f32) {
    let absent = palette.hue == 0.0
        && palette.saturation == 0.0
        && palette.brightness == 0.0
        && palette.contrast == 0.0;
    if absent {
        (0.0, 0.5, 0.0, 1.0)
    } else {
        (
            palette.hue,
            palette.saturation,
            palette.brightness,
            palette.contrast,
        )
    }
}

/// The mean palette map texel under each palette: the texels whose mask
/// picks the first palette, then those that pick the second, each channel in
/// 0..1. `None` for a palette no texel uses. The map and the mask are read at
/// the same normalised coordinates, so they need not be the same size.
pub fn mean_texels(map: &Decoded, mask: &Decoded) -> [Option<[f32; 4]>; 2] {
    let mut sums = [[0.0f64; 4]; 2];
    let mut counts = [0usize; 2];
    let (width, height) = (map.width, map.height);
    let texels = (width as usize) * (height as usize);
    if width == 0 || height == 0 || map.rgba.len() < texels * 4 {
        return [None, None];
    }
    for y in 0..height {
        let across = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let along = (x as f32 + 0.5) / width as f32;
            let Some((_, palette)) = weights(sample(mask, along, across)) else {
                continue;
            };
            let at = ((y * width + x) * 4) as usize;
            for (channel, sum) in sums[palette].iter_mut().enumerate() {
                *sum += f64::from(map.rgba[at + channel]) / 255.0;
            }
            counts[palette] += 1;
        }
    }
    [0, 1].map(|palette| {
        (counts[palette] > 0)
            .then(|| sums[palette].map(|sum| (sum / counts[palette] as f64) as f32))
    })
}

/// The palette numbers that paint a palette map texel `base` (its four
/// channels in 0..1) in `target`: the hue, saturation, brightness and
/// contrast a palette holds. This is how a dye that names only a colour
/// becomes the numbers the shader reads. The garment dyes in the install
/// carry their own numbers, and those are used instead whenever they are
/// read. The contrast is kept at one, and the brightness lifts the map's
/// lightness to the target's.
pub fn numbers_for(base: [f32; 4], target: [u8; 3]) -> (f32, f32, f32, f32) {
    let (target_h, target_s, target_l) = rgb_to_hsl(target.map(|c| f32::from(c) / 255.0));
    let [occlusion, green, blue, alpha] = base;
    let base_h = green * HUE_SCALE + HUE_OFFSET;
    // The shorter way round, so a red taken to a magenta-red goes backwards
    // rather than three quarters of the way forwards.
    let mut hue = (target_h - base_h).rem_euclid(1.0);
    if hue > 0.5 {
        hue -= 1.0;
    }
    // `s^k × (1 − k)` falls from 1 at k = 0 to 0 at k = 1, so the k that
    // gives the target's saturation is found by halving the interval.
    let base_s = (blue * SATURATION_SCALE).clamp(1e-4, 1.0);
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..32 {
        let middle = (low + high) / 2.0;
        if base_s.powf(middle) * (1.0 - middle) > target_s {
            low = middle;
        } else {
            high = middle;
        }
    }
    let saturation = (low + high) / 2.0;
    let base_l = alpha * LIGHTNESS_SCALE;
    let lifted = (target_l / occlusion.max(0.05)).clamp(0.0, 1.0);
    let brightness = if base_l < 0.999 {
        ((lifted - base_l) / (1.0 - base_l)).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (hue, saturation, brightness, 1.0)
}

fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    if saturation <= 0.0 {
        return [lightness; 3];
    }
    let q = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let p = 2.0 * lightness - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [
        channel(hue + 1.0 / 3.0),
        channel(hue),
        channel(hue - 1.0 / 3.0),
    ]
}

fn rgb_to_hsl(rgb: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let chroma = max - min;
    if chroma <= f32::EPSILON {
        return (0.0, 0.0, lightness);
    }
    let saturation = chroma / (1.0 - (2.0 * lightness - 1.0).abs()).max(f32::EPSILON);
    let hue = if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    } / 6.0;
    (hue, saturation.clamp(0.0, 1.0), lightness)
}

/// What a recolouring does to a diffuse, measured instead of drawn: how many
/// texels each palette covers, what its mask stores, and the hue it gives the
/// covered texels. This is what `tor palette` prints, so the model the shader
/// gives can be checked against real art before anything is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    /// How many texels were measured.
    pub texels: usize,
    /// Texels each palette recolours: those whose mask covers it and whose
    /// red against green picks that palette.
    pub covered: [usize; 2],
    /// Each mask channel over the whole mask: smallest, mean and largest.
    pub mask: [Channel; 4],
    /// The mean hue of the covered texels before and after, in degrees.
    pub before_degrees: f32,
    pub after_degrees: f32,
    /// A few covered texels spread over the image, with their mask and their
    /// colour before and after.
    pub examples: Vec<Example>,
}

/// A mask channel's range over an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    pub min: u8,
    pub mean: u8,
    pub max: u8,
}

/// One texel a palette covers: where it is, what the mask holds there, and
/// its colour before and after the shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Example {
    pub at: (u32, u32),
    pub mask: [u8; 4],
    pub before: [u8; 3],
    pub after: [u8; 3],
}

/// `diffuse` measured through `recolour`, sampling the mask exactly as
/// [`recolour`] does and shifting through the same [`shifted`] texel, so the
/// measurement is the shift that is drawn. Hue is circular, so it is averaged
/// on the circle: two texels either side of red average to red, not to cyan.
/// `examples` caps how many texels are reported, spread over the covered
/// ones.
pub fn measure(diffuse: &Decoded, recolour: &Recolour, examples: usize) -> Measured {
    let mut measured = Measured {
        texels: 0,
        covered: [0; 2],
        mask: mask_channels(recolour.mask),
        before_degrees: 0.0,
        after_degrees: 0.0,
        examples: Vec::new(),
    };
    let (width, height) = (diffuse.width, diffuse.height);
    let texels = (width as usize) * (height as usize);
    measured.texels = texels;
    if width == 0 || height == 0 || diffuse.rgba.len() < texels * 4 {
        return measured;
    }
    // Sums of sin and cos of the hue, before then after.
    let mut sums = [0.0f64; 4];
    let mut covered = 0usize;
    for y in 0..height {
        let across = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let along = (x as f32 + 0.5) / width as f32;
            let at = ((y * width + x) * 4) as usize;
            let mask = sample(recolour.mask, along, across);
            let Some((_, palette)) = weights(mask) else {
                continue;
            };
            measured.covered[palette] += 1;
            covered += 1;
            let before = [diffuse.rgba[at], diffuse.rgba[at + 1], diffuse.rgba[at + 2]];
            let after = shifted(before, mask, along, across, recolour);
            let angles = [turn_of(before), turn_of(after)];
            for (pair, angle) in sums.chunks_mut(2).zip(angles) {
                let (sin, cos) = (angle * std::f32::consts::TAU).sin_cos();
                pair[0] += f64::from(sin);
                pair[1] += f64::from(cos);
            }
        }
    }
    if covered > 0 {
        measured.before_degrees = mean_degrees(sums[0], sums[1]);
        measured.after_degrees = mean_degrees(sums[2], sums[3]);
    }
    if examples == 0 || covered == 0 {
        return measured;
    }
    // Which covered texel each example is, evenly spaced through them.
    let mut wanted: Vec<usize> = (0..examples)
        .map(|k| ((k + 1) * covered) / (examples + 1))
        .collect();
    wanted.dedup();
    let mut seen = 0usize;
    'spread: for y in 0..height {
        let across = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let along = (x as f32 + 0.5) / width as f32;
            let mask = sample(recolour.mask, along, across);
            if weights(mask).is_none() {
                continue;
            }
            let at = ((y * width + x) * 4) as usize;
            let before = [diffuse.rgba[at], diffuse.rgba[at + 1], diffuse.rgba[at + 2]];
            if wanted.get(measured.examples.len()) == Some(&seen) {
                measured.examples.push(Example {
                    at: (x, y),
                    mask,
                    before,
                    after: shifted(before, mask, along, across, recolour),
                });
                if measured.examples.len() == wanted.len() {
                    break 'spread;
                }
            }
            seen += 1;
        }
    }
    measured
}

/// One mask channel's range over an image.
fn mask_channels(mask: &Decoded) -> [Channel; 4] {
    let texels = (mask.width as usize) * (mask.height as usize);
    let mut channels = [Channel {
        min: 255,
        mean: 0,
        max: 0,
    }; 4];
    if texels == 0 || mask.rgba.len() < texels * 4 {
        return [Channel {
            min: 0,
            mean: 0,
            max: 0,
        }; 4];
    }
    let mut sums = [0u64; 4];
    for texel in mask.rgba.as_chunks::<4>().0.iter().take(texels) {
        for (channel, value) in texel.iter().enumerate() {
            channels[channel].min = channels[channel].min.min(*value);
            channels[channel].max = channels[channel].max.max(*value);
            sums[channel] += u64::from(*value);
        }
    }
    for (channel, sum) in channels.iter_mut().zip(sums) {
        channel.mean = (sum as f64 / texels as f64).round() as u8;
    }
    channels
}

/// The hue of an 8-bit colour, in turns.
fn turn_of(rgb: [u8; 3]) -> f32 {
    to_hsv([
        f32::from(rgb[0]) / 255.0,
        f32::from(rgb[1]) / 255.0,
        f32::from(rgb[2]) / 255.0,
    ])
    .0
}

/// The mean of hues summed as sin and cos, in degrees, 0 to 360.
fn mean_degrees(sin: f64, cos: f64) -> f32 {
    if sin == 0.0 && cos == 0.0 {
        return 0.0;
    }
    (sin.atan2(cos).to_degrees().rem_euclid(360.0)) as f32
}

/// The hue of an 8-bit colour, in degrees, 0 to 360.
pub fn hue_degrees(rgb: [u8; 3]) -> f32 {
    turn_of(rgb) * 360.0
}

/// The colour a palette map holds `along` its width (0 to 1), at its middle
/// row. `tor palette` prints these so the map's contents can be checked by
/// eye; the recolour itself samples the map at the diffuse's own uv, as the
/// shader does.
pub fn along_palette_map(map: &Decoded, along: f32) -> [u8; 4] {
    sample(map, along, 0.5)
}

/// A texel of `image` at normalised coordinates, nearest neighbour, so a
/// mask smaller than the diffuse still covers it evenly.
fn sample(image: &Decoded, along: f32, across: f32) -> [u8; 4] {
    let mut out = [0u8; 4];
    if image.width == 0 || image.height == 0 {
        return out;
    }
    let x = ((along * image.width as f32) as u32).min(image.width - 1);
    let y = ((across * image.height as f32) as u32).min(image.height - 1);
    let at = ((y * image.width + x) * 4) as usize;
    if at + 3 < image.rgba.len() {
        out.copy_from_slice(&image.rgba[at..at + 4]);
    }
    out
}

fn to_hsv(rgb: [f32; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let value = max;
    let chroma = max - min;
    if chroma <= f32::EPSILON {
        return (0.0, 0.0, value);
    }
    let saturation = chroma / max;
    let hue = if max == r {
        ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        (b - r) / chroma + 2.0
    } else {
        (r - g) / chroma + 4.0
    } / 6.0;
    (hue, saturation, value)
}

/// A reason to look at a recolouring by hand: one of the model's guesses
/// showing through the numbers, named rather than smoothed over. `tor
/// palette --area` lists the materials that have any, so a whole area can be
/// judged at once instead of a file at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doubt {
    /// The mask covers no texel, so no palette ever applies.
    NothingCovered,
    /// The mask covers every texel, so the palettes are never blended out:
    /// either the material really recolours everything, or the channels read
    /// are the wrong ones.
    EverythingCovered,
    /// The palettes shift nothing and there is no palette map, so a
    /// recolourable material changes none of its colours.
    NoShift,
}

impl Doubt {
    /// The doubt in a few words, for a report line.
    pub fn text(self) -> &'static str {
        match self {
            Doubt::NothingCovered => "mask covers nothing",
            Doubt::EverythingCovered => "mask covers every texel",
            Doubt::NoShift => "palettes shift nothing",
        }
    }
}

/// What looks wrong about a recolouring, if anything: a mask that applies
/// nowhere or everywhere, or palettes that change nothing. `palette_map` says
/// whether one is in hand, which is what makes zero numbers a shift rather
/// than a coincidence.
pub fn doubts(
    measured: &Measured,
    palettes: &[SurfacePalette; 2],
    palette_map: bool,
) -> Vec<Doubt> {
    let mut doubts = Vec::new();
    let covered = measured.covered[0] + measured.covered[1];
    if measured.texels > 0 && covered == 0 {
        doubts.push(Doubt::NothingCovered);
    }
    if measured.texels > 0 && covered >= measured.texels {
        doubts.push(Doubt::EverythingCovered);
    }
    let shifts_nothing = palettes.iter().all(|palette| {
        palette.hue == 0.0
            && palette.saturation == 0.0
            && palette.brightness == 0.0
            && palette.contrast == 0.0
    });
    if shifts_nothing && !palette_map {
        doubts.push(Doubt::NoShift);
    }
    doubts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The palette every shipped material carries.
    fn neutral_numbers() -> SurfacePalette {
        SurfacePalette {
            hue: 0.0,
            saturation: 0.5,
            brightness: 0.0,
            contrast: 1.0,
            specular: [1.0; 3],
            metallic_specular: [1.0; 3],
        }
    }

    fn hue(hue: f32) -> SurfacePalette {
        SurfacePalette {
            hue,
            ..neutral_numbers()
        }
    }

    /// The all-zero palette a material with no numbers reads as.
    fn absent() -> SurfacePalette {
        SurfacePalette {
            hue: 0.0,
            saturation: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            specular: [1.0; 3],
            metallic_specular: [1.0; 3],
        }
    }

    fn blank(width: u32, height: u32) -> Decoded {
        Decoded {
            width,
            height,
            rgba: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    fn pixel(r: u8, g: u8, b: u8) -> Decoded {
        Decoded {
            width: 1,
            height: 1,
            rgba: vec![r, g, b, 255],
        }
    }

    fn mask(r: u8, g: u8) -> Decoded {
        Decoded {
            width: 1,
            height: 1,
            rgba: vec![r, g, 0, 255],
        }
    }

    /// `diffuse` recoloured with `map` as its palette map.
    fn recolour_one(
        diffuse: &Decoded,
        palettes: [SurfacePalette; 2],
        map: &Decoded,
        mask_map: &Decoded,
    ) -> [u8; 4] {
        let out = recolour(
            diffuse,
            &Recolour {
                palettes,
                palette_map: Some(map),
                mask: mask_map,
            },
        );
        out.rgba[..4].try_into().unwrap()
    }

    #[test]
    fn a_texel_the_mask_leaves_black_keeps_its_colour() {
        let red = pixel(200, 30, 40);
        let white = pixel(255, 255, 255);
        assert_eq!(
            recolour_one(&red, [hue(0.5), absent()], &white, &mask(0, 0)),
            [200, 30, 40, 255]
        );
    }

    #[test]
    fn a_material_with_no_palette_map_leaves_the_texture_alone() {
        let red = pixel(200, 30, 40);
        let out = recolour(
            &red,
            &Recolour {
                palettes: [hue(0.5), absent()],
                palette_map: None,
                mask: &mask(255, 0),
            },
        );
        assert_eq!(out.rgba[..4], [200, 30, 40, 255]);
    }

    /// A palette map texel: occlusion, stored hue, stored saturation and
    /// stored lightness.
    fn texel(occlusion: u8, hue: u8, saturation: u8, lightness: u8) -> Decoded {
        Decoded {
            width: 1,
            height: 1,
            rgba: vec![occlusion, hue, saturation, lightness],
        }
    }

    /// The green that stores a hue of zero: `0.098 / 0.392` of full.
    const RED_HUE: u8 = 64;

    #[test]
    fn the_palette_map_holds_numbers_not_a_colour() {
        // No stored saturation gives a grey. Full stored lightness is 0.706
        // of white, whatever the diffuse held.
        let out = recolour_one(
            &pixel(0, 200, 0),
            [neutral_numbers(), absent()],
            &texel(255, RED_HUE, 0, 255),
            &mask(255, 0),
        );
        assert_eq!(out[0], out[1], "{out:?}");
        assert_eq!(out[1], out[2], "{out:?}");
        assert!((176..=184).contains(&out[0]), "{out:?}");
    }

    #[test]
    fn the_occlusion_darkens_the_lightness() {
        let lit = recolour_one(
            &pixel(0, 0, 0),
            [neutral_numbers(), absent()],
            &texel(255, RED_HUE, 0, 255),
            &mask(255, 0),
        );
        let shaded = recolour_one(
            &pixel(0, 0, 0),
            [neutral_numbers(), absent()],
            &texel(128, RED_HUE, 0, 255),
            &mask(255, 0),
        );
        assert!(
            (i32::from(lit[0]) / 2 - i32::from(shaded[0])).abs() <= 2,
            "{lit:?} {shaded:?}"
        );
    }

    #[test]
    fn a_palette_hue_moves_the_maps_colour() {
        let map = texel(255, RED_HUE, 255, 180);
        let red = recolour_one(
            &pixel(0, 0, 0),
            [neutral_numbers(), absent()],
            &map,
            &mask(255, 0),
        );
        assert!(red[0] > red[1] && red[0] > red[2], "{red:?}");
        let cyan = recolour_one(&pixel(0, 0, 0), [hue(0.5), absent()], &map, &mask(255, 0));
        assert!(cyan[1] > cyan[0] && cyan[2] > cyan[0], "{cyan:?}");
    }

    #[test]
    fn a_dyes_colour_becomes_the_numbers_a_palette_holds() {
        // The numbers found for a colour paint the same texel back in that
        // colour.
        let base = [1.0, 0.5, 0.6, 0.7];
        for target in [[200, 40, 40], [40, 160, 60], [30, 30, 120], [128, 128, 128]] {
            let (hue, saturation, brightness, contrast) = numbers_for(base, target);
            let palette = SurfacePalette {
                hue,
                saturation,
                brightness,
                contrast,
                ..neutral_numbers()
            };
            let got = hue_pixel(base, &palette).map(|c| (c * 255.0).round() as i32);
            for (got, want) in got.iter().zip(target) {
                assert!((got - i32::from(want)).abs() <= 6, "{target:?} -> {got:?}");
            }
        }
    }

    #[test]
    fn mean_texels_are_taken_under_each_palette() {
        let mut map = blank(2, 1);
        map.rgba
            .copy_from_slice(&[255, 10, 20, 30, 0, 100, 110, 120]);
        let mut mask_map = blank(2, 1);
        mask_map
            .rgba
            .copy_from_slice(&[255, 0, 0, 255, 0, 255, 0, 255]);
        let [first, second] = mean_texels(&map, &mask_map);
        assert_eq!(first.unwrap()[0], 1.0);
        assert!((second.unwrap()[1] - 100.0 / 255.0).abs() < 1e-6);
        let [none, _] = mean_texels(&map, &blank(2, 1));
        assert!(none.is_none());
    }

    #[test]
    fn the_mask_adds_its_red_and_green_for_how_much_is_recoloured() {
        let white = pixel(255, 255, 255);
        // A map texel with no lightness paints black.
        let black = texel(255, RED_HUE, 0, 0);
        // Half of the way from white to black.
        let half = recolour_one(&white, [neutral_numbers(), absent()], &black, &mask(128, 0));
        assert!((120..=136).contains(&half[1]), "{half:?}");
        // Red and green together are the same weight, and each is clamped
        // with the other before the sum is taken.
        let both = recolour_one(
            &white,
            [neutral_numbers(), neutral_numbers()],
            &black,
            &mask(64, 64),
        );
        assert!(both[1] > 60 && both[1] < 136, "{both:?}");
    }

    #[test]
    fn red_over_green_chooses_the_first_palette_and_green_over_red_the_second() {
        // A half turn on the first palette and none on the second: a red
        // map texel comes out cyan only where the first palette is chosen.
        let white = pixel(255, 255, 255);
        let red = texel(255, RED_HUE, 255, 180);
        let first = recolour_one(&white, [hue(0.5), absent()], &red, &mask(255, 0));
        assert!(
            first[1] > first[0],
            "the first palette turned it: {first:?}"
        );
        let second = recolour_one(&white, [hue(0.5), absent()], &red, &mask(0, 255));
        assert!(
            second[0] > second[1],
            "the second palette left it red: {second:?}"
        );
        // A tie goes to the first palette, as the shader's comparison does.
        let tie = recolour_one(&white, [hue(0.5), absent()], &red, &mask(128, 128));
        assert!(tie[1] > tie[0], "a tie picks the first palette: {tie:?}");
    }

    #[test]
    fn the_palette_map_is_sampled_at_the_texels_own_uv() {
        // A map whose left half is unshaded and right half fully occluded,
        // over a black texture of the same width: the first texel comes out
        // light and the last dark.
        let map = Decoded {
            width: 4,
            height: 1,
            rgba: vec![
                255, RED_HUE, 0, 255, 255, RED_HUE, 0, 255, 0, RED_HUE, 0, 255, 0, RED_HUE, 0, 255,
            ],
        };
        let black = Decoded {
            width: 4,
            height: 1,
            rgba: [0, 0, 0, 255].repeat(4),
        };
        let mask_map = Decoded {
            width: 4,
            height: 1,
            rgba: [255, 0, 0, 255].repeat(4),
        };
        let out = recolour(
            &black,
            &Recolour {
                palettes: [neutral_numbers(), absent()],
                palette_map: Some(&map),
                mask: &mask_map,
            },
        );
        // The map is averaged with its neighbours, so the ends lean to their
        // own half without quite reaching it.
        assert!(out.rgba[0] > out.rgba[12], "{:?}", &out.rgba[..16]);
        assert!(out.rgba[0] > 100, "{:?}", &out.rgba[..16]);
    }

    #[test]
    fn saturation_and_contrast_bend_the_colour() {
        // A saturation of one multiplies the saturation by zero, which
        // leaves a grey.
        let grey = SurfacePalette {
            saturation: 1.0,
            ..neutral_numbers()
        };
        let out = recolour_one(
            &pixel(200, 60, 60),
            [grey, absent()],
            &texel(255, RED_HUE, 255, 180),
            &mask(255, 0),
        );
        assert!(
            out[0] == out[1] && out[1] == out[2],
            "no saturation: {out:?}"
        );

        // A contrast of zero multiplies the lightness by zero, which leaves
        // black when there is no brightness to lift it.
        let flat = SurfacePalette {
            contrast: 0.0,
            ..neutral_numbers()
        };
        let out = recolour_one(
            &pixel(255, 200, 10),
            [flat, absent()],
            &texel(255, RED_HUE, 255, 180),
            &mask(255, 0),
        );
        assert_eq!(out, [0, 0, 0, 255]);
    }

    #[test]
    fn a_material_with_no_palette_numbers_still_takes_the_maps_colour() {
        // All four numbers zero read as the neutral set, so the map's own
        // colour comes through rather than black.
        let map = texel(255, RED_HUE, 200, 180);
        let absent_out = recolour_one(
            &pixel(255, 255, 255),
            [absent(), absent()],
            &map,
            &mask(255, 0),
        );
        let neutral_out = recolour_one(
            &pixel(255, 255, 255),
            [neutral_numbers(), absent()],
            &map,
            &mask(255, 0),
        );
        assert_eq!(absent_out, neutral_out);
        assert_ne!(absent_out, [0, 0, 0, 255]);
    }

    #[test]
    fn measuring_names_how_much_each_palette_covers_and_the_hue_it_gives() {
        // Four texels: the left two covered by the first palette, the right
        // two by the second, all of them a dull blue-grey.
        let mut diffuse = blank(2, 2);
        for texel in diffuse.rgba.as_chunks_mut::<4>().0.iter_mut() {
            texel[..3].copy_from_slice(&[120, 120, 200]);
            texel[3] = 255;
        }
        let mut mask_map = blank(2, 2);
        mask_map.rgba.copy_from_slice(&[
            255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255,
        ]);
        let map = pixel(255, 0, 0);
        let recolour = Recolour {
            palettes: [neutral_numbers(), neutral_numbers()],
            palette_map: Some(&map),
            mask: &mask_map,
        };
        let measured = measure(&diffuse, &recolour, 2);
        assert_eq!(measured.covered, [2, 2]);
        assert_eq!(measured.mask[0].max, 255);
        assert_eq!(measured.mask[1].max, 255);
        assert_eq!(measured.mask[0].mean, 128);
        assert!(
            (measured.before_degrees - measured.after_degrees).abs() > 20.0,
            "{} -> {}",
            measured.before_degrees,
            measured.after_degrees
        );
        assert_eq!(measured.examples.len(), 2);
        let one = measured.examples[0];
        assert_ne!(one.before, one.after);
        assert_eq!(one.mask[0], 255);
        // The examples are the shifted texels themselves, mask and all.
        for example in &measured.examples {
            let at = ((example.at.1 * 2 + example.at.0) * 4) as usize;
            assert_eq!(&diffuse.rgba[at..at + 3], &example.before);
        }
    }

    #[test]
    fn measuring_a_texel_no_palette_covers_finds_no_shift() {
        let mut diffuse = blank(1, 1);
        diffuse.rgba.copy_from_slice(&[200, 100, 50, 255]);
        let recolour = Recolour {
            palettes: [absent(), absent()],
            palette_map: None,
            mask: &mask(0, 0),
        };
        let measured = measure(&diffuse, &recolour, 0);
        assert_eq!(measured.covered, [0, 0]);
        assert_eq!(measured.before_degrees, measured.after_degrees);
        assert!(measured.examples.is_empty());
    }

    #[test]
    fn a_palette_map_is_read_across_its_width() {
        let mut map = blank(4, 1);
        map.rgba.copy_from_slice(&[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ]);
        assert_eq!(along_palette_map(&map, 0.0)[..3], [255, 0, 0]);
        assert_eq!(along_palette_map(&map, 0.99)[..3], [255, 255, 255]);
    }

    #[test]
    fn doubts_name_a_mask_that_applies_nowhere_or_everywhere() {
        let mut diffuse = blank(2, 1);
        diffuse
            .rgba
            .copy_from_slice(&[200, 120, 90, 255, 200, 120, 90, 255]);
        let mut empty = blank(2, 1);
        empty.rgba.copy_from_slice(&[0, 0, 0, 255, 0, 0, 0, 255]);
        let mut full = blank(2, 1);
        full.rgba.copy_from_slice(&[255, 0, 0, 255, 255, 0, 0, 255]);
        let map = pixel(255, 0, 0);
        let palettes = [hue(0.5), absent()];
        let measured = measure(
            &diffuse,
            &Recolour {
                palettes,
                palette_map: Some(&map),
                mask: &empty,
            },
            0,
        );
        let found = doubts(&measured, &palettes, true);
        assert!(found.contains(&Doubt::NothingCovered), "{found:?}");

        let measured = measure(
            &diffuse,
            &Recolour {
                palettes,
                palette_map: Some(&map),
                mask: &full,
            },
            0,
        );
        assert_eq!(
            doubts(&measured, &palettes, true),
            vec![Doubt::EverythingCovered]
        );
    }

    #[test]
    fn doubts_name_palettes_that_change_nothing_without_a_map() {
        let mut diffuse = blank(1, 1);
        diffuse.rgba.copy_from_slice(&[200, 120, 90, 255]);
        let recolour = Recolour {
            palettes: [absent(), absent()],
            palette_map: None,
            mask: &mask(255, 0),
        };
        let measured = measure(&diffuse, &recolour, 0);
        let found = doubts(&measured, &recolour.palettes, false);
        assert!(found.contains(&Doubt::NoShift), "{found:?}");
        // With a palette map the same zeros still take the map's colour.
        assert!(!doubts(&measured, &recolour.palettes, true).contains(&Doubt::NoShift));
    }
}
