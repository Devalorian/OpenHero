//! A recolourable material's palette, applied to its diffuse: skin, hair,
//! eyes and cloth get the hues their `.mat` asks for instead of the flat
//! colours the texture was painted in.
//!
//! The model, and what is checked against real files: a material names a
//! palette map, a mask map and two palettes. The mask says which pixels
//! each palette covers and how strongly, and the palette shifts those
//! pixels — its `hsbc` are *offsets* on hue (in turns), saturation,
//! brightness and contrast, because a material with no palette numbers
//! reads as zeros and must leave the texture alone. The palette map gives
//! the hue each palette starts from, sampled along its length by the mask.
//!
//! [verify] all of that, which comes from KJK's field names rather than
//! from a decoded shader: the mask's red weights palette 1 and its blue
//! palette 2, the palette map runs left to right, and the numbers are
//! offsets (`palette1` and its neighbours default to zero). With the
//! defaults it is a no-op, so a material whose numbers are missing keeps
//! its own colours rather than turning grey.

use fmt_swtor::dds::Decoded;
use fmt_swtor::mat::SurfacePalette;

/// The two palettes a material shifts its colours by, and the maps that say
/// where and from which hue.
pub struct Recolour<'a> {
    pub palettes: [SurfacePalette; 2],
    /// The strip of colours each palette starts from, if the install has it.
    pub palette_map: Option<&'a Decoded>,
    /// Where each palette applies: red for the first, blue for the second.
    pub mask: &'a Decoded,
}

/// `diffuse` with its paletted pixels shifted. Pixels the mask leaves at
/// zero keep their colour, and so does everything when the palettes are all
/// zero.
pub fn recolour(diffuse: &Decoded, recolour: &Recolour) -> Decoded {
    let mut out = diffuse.clone();
    let (width, height) = (diffuse.width, diffuse.height);
    if width == 0 || height == 0 {
        return out;
    }
    for y in 0..height {
        let across = (y as f32 + 0.5) / height as f32;
        for x in 0..width {
            let along = (x as f32 + 0.5) / width as f32;
            let at = ((y * width + x) * 4) as usize;
            let mask = sample(recolour.mask, along, across);
            let pixel = [diffuse.rgba[at], diffuse.rgba[at + 1], diffuse.rgba[at + 2]];
            out.rgba[at..at + 3].copy_from_slice(&shifted(pixel, mask, recolour));
        }
    }
    out
}

/// One texel with every palette applied: each shifts the colour towards its
/// own and blends in by its mask weight. A texel the mask leaves at zero,
/// and any texel when the palettes shift nothing and there is no palette
/// map, comes back exactly as it went in.
fn shifted(pixel: [u8; 3], mask: [u8; 4], recolour: &Recolour) -> [u8; 3] {
    let weights = [f32::from(mask[0]) / 255.0, f32::from(mask[2]) / 255.0];
    if weights.iter().all(|weight| *weight == 0.0) {
        return pixel;
    }
    let mut rgb = [
        f32::from(pixel[0]) / 255.0,
        f32::from(pixel[1]) / 255.0,
        f32::from(pixel[2]) / 255.0,
    ];
    for (i, weight) in weights.iter().enumerate() {
        if *weight == 0.0 {
            continue;
        }
        let base = recolour.palette_map.map(|map| {
            let index = f32::from([mask[0], mask[2]][i]) / 255.0;
            hue_of(sample(map, index, 0.5))
        });
        let mut target = shift(rgb, &recolour.palettes[i], base);
        for channel in target.iter_mut() {
            *channel = channel.clamp(0.0, 1.0);
        }
        for (channel, amount) in rgb.iter_mut().zip(target) {
            *channel += (amount - *channel) * weight;
        }
    }
    [
        (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// What a recolouring does to a diffuse, measured instead of drawn: how much
/// of it each palette covers, what its mask stores, and the hue it gives the
/// covered texels. This is what `tor palette` prints, so the guess the model
/// rests on can be checked against real art before anything is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Measured {
    /// How many texels were measured.
    pub texels: usize,
    /// Texels each palette touches: those whose mask weight for it is above
    /// zero.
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
            for (i, channel) in [0usize, 2].into_iter().enumerate() {
                if mask[channel] > 0 {
                    measured.covered[i] += 1;
                }
            }
            if mask[0] == 0 && mask[2] == 0 {
                continue;
            }
            covered += 1;
            let before = [diffuse.rgba[at], diffuse.rgba[at + 1], diffuse.rgba[at + 2]];
            let after = shifted(before, mask, recolour);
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
            if mask[0] == 0 && mask[2] == 0 {
                continue;
            }
            let at = ((y * width + x) * 4) as usize;
            let before = [diffuse.rgba[at], diffuse.rgba[at + 1], diffuse.rgba[at + 2]];
            if wanted.get(measured.examples.len()) == Some(&seen) {
                measured.examples.push(Example {
                    at: (x, y),
                    mask,
                    before,
                    after: shifted(before, mask, recolour),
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

/// The colour a palette map holds `along` its length (0 to 1), sampled as the
/// mask samples it: nearest neighbour, at its middle row. `tor palette`
/// prints these so the map's axis can be checked against real art.
pub fn along_palette_map(map: &Decoded, along: f32) -> [u8; 4] {
    sample(map, along, 0.5)
}

/// One palette's shift: its hue, saturation, brightness and contrast
/// offsets, starting from `base_hue` when the palette map gives one.
fn shift(rgb: [f32; 3], palette: &SurfacePalette, base_hue: Option<f32>) -> [f32; 3] {
    // A palette that shifts nothing, with no palette map to take a hue
    // from, comes back exactly as it was: that is what a material with no
    // palette numbers must do. With a palette map the texture takes the
    // palette's own hue, which is the point of recolouring.
    if base_hue.is_none()
        && palette.hue == 0.0
        && palette.saturation == 0.0
        && palette.brightness == 0.0
        && palette.contrast == 0.0
    {
        return rgb;
    }
    let (hue, saturation, value) = to_hsv(rgb);
    let hue = palette.hue + base_hue.unwrap_or(hue);
    let saturation = (saturation + palette.saturation).clamp(0.0, 1.0);
    let value = (value + palette.brightness).clamp(0.0, 1.0);
    // Contrast bends the value around the middle; its offset of zero keeps
    // it, and -1 flattens it to grey.
    let value = ((value - 0.5) * (1.0 + palette.contrast) + 0.5).clamp(0.0, 1.0);
    to_rgb(hue.rem_euclid(1.0), saturation, value)
}

/// A texel of `image` at normalised coordinates, nearest neighbour, so a
/// mask smaller than the diffuse still covers it evenly.
fn sample(image: &Decoded, along: f32, across: f32) -> [u8; 4] {
    let x = ((along * image.width as f32) as u32).min(image.width.saturating_sub(1));
    let y = ((across * image.height as f32) as u32).min(image.height.saturating_sub(1));
    let at = ((y * image.width + x) * 4) as usize;
    [
        image.rgba[at],
        image.rgba[at + 1],
        image.rgba[at + 2],
        image.rgba[at + 3],
    ]
}

fn hue_of(rgb: [u8; 4]) -> f32 {
    to_hsv([
        f32::from(rgb[0]) / 255.0,
        f32::from(rgb[1]) / 255.0,
        f32::from(rgb[2]) / 255.0,
    ])
    .0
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

fn to_rgb(hue: f32, saturation: f32, value: f32) -> [f32; 3] {
    let chroma = value * saturation;
    let h = hue * 6.0;
    let x = chroma * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    [r + m, g + m, b + m]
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
    /// The mask's green varies, and the model reads only red and blue: either
    /// a third palette is being ignored or the channels are the wrong ones.
    /// Green that is constant is just a channel nothing wrote, and says
    /// nothing.
    SpareChannels,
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
            Doubt::SpareChannels => "mask's green varies and is not read",
            Doubt::NoShift => "palettes shift nothing",
        }
    }
}

/// What looks wrong about a recolouring, if anything: a mask that applies
/// nowhere or everywhere, mask channels the model does not read, or palettes
/// that change nothing. `palette_map` says whether one is in hand, which is
/// what makes zero numbers a shift rather than a coincidence.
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
    if measured.mask[1].min != measured.mask[1].max {
        doubts.push(Doubt::SpareChannels);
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

    fn zero() -> SurfacePalette {
        SurfacePalette {
            hue: 0.0,
            saturation: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            specular: [1.0; 3],
            metallic_specular: [1.0; 3],
        }
    }

    fn hue(hue: f32) -> SurfacePalette {
        SurfacePalette { hue, ..zero() }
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

    fn mask(r: u8, b: u8) -> Decoded {
        Decoded {
            width: 1,
            height: 1,
            rgba: vec![r, 0, b, 255],
        }
    }

    fn recolour_one(diffuse: &Decoded, palettes: [SurfacePalette; 2], mask: &Decoded) -> [u8; 4] {
        let out = recolour(
            diffuse,
            &Recolour {
                palettes,
                palette_map: None,
                mask,
            },
        );
        out.rgba[..4].try_into().unwrap()
    }

    #[test]
    fn a_material_with_no_palette_numbers_leaves_the_texture_alone() {
        let red = pixel(200, 30, 40);
        assert_eq!(
            recolour_one(&red, [zero(), zero()], &mask(255, 255)).as_slice(),
            &[200, 30, 40, 255]
        );
    }

    #[test]
    fn a_pixel_the_mask_leaves_alone_keeps_its_colour() {
        let red = pixel(200, 30, 40);
        assert_eq!(
            recolour_one(&red, [hue(0.5), zero()], &mask(0, 0)),
            [200, 30, 40, 255]
        );
    }

    #[test]
    fn a_half_turn_of_hue_takes_red_to_cyan() {
        let red = pixel(255, 0, 0);
        let out = recolour_one(&red, [hue(0.5), zero()], &mask(255, 0));
        assert!(out[0] < 10, "{out:?}");
        assert!(out[1] > 245 && out[2] > 245, "red turned half way: {out:?}");
    }

    #[test]
    fn the_mask_weights_each_palette_and_blend() {
        let red = pixel(255, 0, 0);
        // Half covered by a half turn: halfway to cyan.
        let half = recolour_one(&red, [hue(0.5), zero()], &mask(128, 0));
        assert!((120..=140).contains(&half[0]), "{half:?}");
        assert!((110..=140).contains(&half[1]), "{half:?}");

        // The mask's blue is the second palette: green turns half way to red.
        let green = pixel(0, 255, 0);
        let out = recolour_one(&green, [zero(), hue(0.5)], &mask(0, 255));
        assert!(out[1] < 10, "{out:?}");
        assert!(out[0] > 245 && out[2] > 245, "{out:?}");
    }

    #[test]
    fn saturation_and_contrast_offsets_bend_the_colour() {
        let red = pixel(200, 60, 60);
        let grey = SurfacePalette {
            saturation: -1.0,
            ..zero()
        };
        let out = recolour_one(&red, [grey, zero()], &mask(255, 0));
        assert!(
            out[0] == out[1] && out[1] == out[2],
            "no saturation: {out:?}"
        );

        // Contrast -1 flattens value to the middle, so a bright pixel comes
        // down to about half without losing its hue.
        let flat = SurfacePalette {
            contrast: -1.0,
            ..zero()
        };
        let out = recolour_one(&pixel(255, 200, 10), [flat, zero()], &mask(255, 0));
        assert!((120..=135).contains(&out[0]), "half value: {out:?}");
        assert!(out[1] < 200, "half value: {out:?}");
    }

    #[test]
    fn the_palette_map_gives_the_hue_a_palette_starts_from() {
        // A strip whose right end is blue, the mask pointing there.
        let map = Decoded {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        let out = recolour(
            &pixel(255, 0, 0),
            &Recolour {
                palettes: [zero(), zero()],
                palette_map: Some(&map),
                mask: &mask(255, 0),
            },
        );
        // Start from the map's blue and shift nothing: the texture takes the
        // palette's hue.
        assert_eq!(out.rgba[..4], [0, 0, 255, 255]);
    }

    #[test]
    fn measuring_names_how_much_each_palette_covers_and_the_hue_it_gives() {
        // Four texels: the left two covered by palette 1, the right two by
        // palette 2, all of them a dull blue-grey.
        let mut diffuse = blank(2, 2);
        for texel in diffuse.rgba.as_chunks_mut::<4>().0.iter_mut() {
            texel[..3].copy_from_slice(&[120, 120, 200]);
            texel[3] = 255;
        }
        let mut mask_map = blank(2, 2);
        mask_map.rgba.copy_from_slice(&[
            255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 255,
        ]);
        let recolour = Recolour {
            palettes: [hue(0.5), hue(0.0)],
            palette_map: None,
            mask: &mask_map,
        };
        let measured = measure(&diffuse, &recolour, 2);
        assert_eq!(measured.covered, [2, 2]);
        assert_eq!(measured.mask[0].max, 255);
        assert_eq!(measured.mask[2].max, 255);
        assert_eq!(measured.mask[0].mean, 128);
        // Half the texels take a half turn, so the mean is somewhere between.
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
    fn measuring_a_palette_that_shifts_nothing_finds_one_hue() {
        let mut diffuse = blank(1, 1);
        diffuse.rgba.copy_from_slice(&[200, 100, 50, 255]);
        let mut mask_map = blank(1, 1);
        mask_map.rgba.copy_from_slice(&[255, 0, 0, 255]);
        let recolour = Recolour {
            palettes: [zero(), zero()],
            palette_map: None,
            mask: &mask_map,
        };
        let measured = measure(&diffuse, &recolour, 0);
        assert_eq!(measured.covered, [1, 0]);
        assert_eq!(measured.before_degrees, measured.after_degrees);
        assert!(measured.examples.is_empty());
    }

    #[test]
    fn a_palette_map_is_read_along_its_length() {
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
        let palettes = [hue(0.5), zero()];
        let measured = measure(
            &diffuse,
            &Recolour {
                palettes,
                palette_map: None,
                mask: &empty,
            },
            0,
        );
        let found = doubts(&measured, &palettes, false);
        assert!(found.contains(&Doubt::NothingCovered), "{found:?}");

        let measured = measure(
            &diffuse,
            &Recolour {
                palettes,
                palette_map: None,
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
    fn doubts_name_a_mask_in_channels_the_model_does_not_read() {
        let mut diffuse = blank(2, 1);
        diffuse
            .rgba
            .copy_from_slice(&[200, 120, 90, 255, 200, 120, 90, 255]);
        let mut mask_map = blank(2, 1);
        mask_map
            .rgba
            .copy_from_slice(&[255, 0, 0, 255, 255, 200, 0, 255]);
        let recolour = Recolour {
            palettes: [hue(0.5), zero()],
            palette_map: None,
            mask: &mask_map,
        };
        let measured = measure(&diffuse, &recolour, 0);
        assert!(doubts(&measured, &recolour.palettes, true).contains(&Doubt::SpareChannels));
    }

    #[test]
    fn doubts_name_palettes_that_change_nothing_without_a_map() {
        let mut diffuse = blank(1, 1);
        diffuse.rgba.copy_from_slice(&[200, 120, 90, 255]);
        let mut mask_map = blank(1, 1);
        mask_map.rgba.copy_from_slice(&[255, 0, 0, 255]);
        let recolour = Recolour {
            palettes: [zero(), zero()],
            palette_map: None,
            mask: &mask_map,
        };
        let measured = measure(&diffuse, &recolour, 0);
        let found = doubts(&measured, &recolour.palettes, false);
        assert!(found.contains(&Doubt::NoShift), "{found:?}");
        // With a palette map the same zeros still take the map's hue.
        assert!(!doubts(&measured, &recolour.palettes, true).contains(&Doubt::NoShift));
    }
}
