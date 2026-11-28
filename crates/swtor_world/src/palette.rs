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
            let weights = [f32::from(mask[0]) / 255.0, f32::from(mask[2]) / 255.0];
            if weights.iter().all(|weight| *weight == 0.0) {
                continue;
            }
            let mut rgb = [
                f32::from(diffuse.rgba[at]) / 255.0,
                f32::from(diffuse.rgba[at + 1]) / 255.0,
                f32::from(diffuse.rgba[at + 2]) / 255.0,
            ];
            for (i, weight) in weights.iter().enumerate() {
                if *weight == 0.0 {
                    continue;
                }
                let base = recolour.palette_map.map(|map| {
                    let index = f32::from([mask[0], mask[2]][i]) / 255.0;
                    hue_of(sample(map, index, 0.5))
                });
                let shifted = shift(rgb, &recolour.palettes[i], base);
                for (channel, amount) in rgb.iter_mut().zip(shifted) {
                    *channel += (amount - *channel) * weight;
                }
            }
            for (channel, value) in rgb.iter().enumerate() {
                out.rgba[at + channel] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    out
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
}
