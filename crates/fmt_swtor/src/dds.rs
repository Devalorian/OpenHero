//! DDS textures: the formats SWTOR's character art uses, decoded to RGBA
//! pixels. The viewer turns these into images; nothing from the game is
//! stored.
//!
//! It reads DXT1 and DXT5 (with or without a DX10 header) and uncompressed
//! 32-bit colour, first mip only, which is what a head's textures need.

/// A decoded texture: its size and its pixels, row by row from the top,
/// four bytes each (red, green, blue, alpha).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The pixels of a `.dds` file.
pub fn read(bytes: &[u8]) -> Result<Decoded, String> {
    if bytes.get(..4) != Some(b"DDS ") {
        return Err("not a DDS file".into());
    }
    if bytes.len() < 128 {
        return Err("DDS header is short".into());
    }
    let u32_at = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let height = u32_at(12).ok_or("DDS has no height")?;
    let width = u32_at(16).ok_or("DDS has no width")?;
    if width == 0 || height == 0 {
        return Err("DDS is empty".into());
    }
    let fourcc: [u8; 4] = bytes
        .get(84..88)
        .and_then(|b| b.try_into().ok())
        .unwrap_or(*b"    ");
    let bits = u32_at(88).unwrap_or(0);
    let masks = [
        u32_at(92).unwrap_or(0),
        u32_at(96).unwrap_or(0),
        u32_at(100).unwrap_or(0),
        u32_at(104).unwrap_or(0),
    ];
    let (format, data_at) = if fourcc == *b"DX10" {
        let format = u32_at(128).ok_or("DX10 header is short")?;
        (Format::Dxgi(format), 148)
    } else {
        (Format::FourCC(fourcc), 128)
    };
    let data = bytes.get(data_at..).ok_or("DDS has no pixel data")?;
    let rgba = match format {
        Format::FourCC(f) if f == *b"DXT1" => compressed(Kind::Dxt1, data, width, height)?,
        Format::FourCC(f) if f == *b"DXT5" => compressed(Kind::Dxt5, data, width, height)?,
        Format::FourCC(f) if f == [0, 0, 0, 0] && bits == 32 => {
            uncompressed(data, width, height, masks)?
        }
        Format::Dxgi(71 | 72) => compressed(Kind::Dxt1, data, width, height)?,
        Format::Dxgi(77 | 78) => compressed(Kind::Dxt5, data, width, height)?,
        Format::Dxgi(87 | 88 | 91 | 93) => uncompressed(data, width, height, masks)?,
        Format::Dxgi(other) => return Err(format!("DDS format DXGI {other} is not read")),
        Format::FourCC(f) => {
            return Err(format!(
                "DDS format {} is not read",
                String::from_utf8_lossy(&f)
            ));
        }
    };
    Ok(Decoded {
        width,
        height,
        rgba,
    })
}

/// A gloss map as the metallic-roughness texture a renderer samples:
/// roughness is the green channel and metallic the blue, so a SWTOR gloss
/// (`GlossMap`, where white is polished) becomes `255 - gloss` in green
/// with no metal in blue. The red channel keeps the gloss. [verify] that a
/// real gloss map is single-channel grey.
pub fn roughness_from_gloss(gloss: &Decoded) -> Decoded {
    let mut rgba = Vec::with_capacity(gloss.rgba.len());
    for pixel in gloss.rgba.as_chunks::<4>().0 {
        let shine = pixel[0];
        rgba.extend_from_slice(&[shine, 255 - shine, 0, 255]);
    }
    Decoded {
        width: gloss.width,
        height: gloss.height,
        rgba,
    }
}

/// `diffuse` with its alpha taken from `opacity`'s red channel, which is
/// how a tested or blended SWTOR material reads it: red 0 is opaque and
/// red 255 fully see-through. The other channels are the diffuse's own.
/// `None` when the two are not the same size, rather than guessing a fit.
pub fn with_opacity(diffuse: &Decoded, opacity: &Decoded) -> Option<Decoded> {
    if (diffuse.width, diffuse.height) != (opacity.width, opacity.height) {
        return None;
    }
    let mut rgba = diffuse.rgba.clone();
    for (pixel, alpha) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(opacity.rgba.as_chunks::<4>().0)
    {
        pixel[3] = 255 - alpha[0];
    }
    Some(Decoded {
        width: diffuse.width,
        height: diffuse.height,
        rgba,
    })
}

enum Format {
    FourCC([u8; 4]),
    Dxgi(u32),
}

#[derive(Clone, Copy)]
enum Kind {
    Dxt1,
    Dxt5,
}

/// Blocks are four by four; a texture's last blocks are padded out.
fn compressed(kind: Kind, data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w * h * 4];
    let (block, step) = match kind {
        Kind::Dxt1 => (8, 8),
        Kind::Dxt5 => (16, 16),
    };
    let blocks = w.div_ceil(4) * h.div_ceil(4);
    if data.len() < blocks * block {
        return Err(format!(
            "DDS holds {} bytes of blocks, needs {}",
            data.len(),
            blocks * block
        ));
    }
    let mut at = 0;
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let alphas = match kind {
                Kind::Dxt1 => [255u8; 16],
                Kind::Dxt5 => alpha_block(&data[at..at + 8]),
            };
            let colour_at = match kind {
                Kind::Dxt1 => at,
                Kind::Dxt5 => at + 8,
            };
            let mut colours = [0u8; 64];
            colour_block(&data[colour_at..colour_at + 8], &mut colours);
            for y in 0..4 {
                for x in 0..4 {
                    let (px, py) = (bx * 4 + x, by * 4 + y);
                    if px >= w || py >= h {
                        continue;
                    }
                    let i = y * 4 + x;
                    let o = (py * w + px) * 4;
                    out[o..o + 4].copy_from_slice(&[
                        colours[i * 4],
                        colours[i * 4 + 1],
                        colours[i * 4 + 2],
                        alphas[i],
                    ]);
                }
            }
            at += step;
        }
    }
    Ok(out)
}

fn colour_block(block: &[u8], out: &mut [u8; 64]) {
    let c0 = u16::from_le_bytes([block[0], block[1]]);
    let c1 = u16::from_le_bytes([block[2], block[3]]);
    let mut table = [[0u8; 4]; 4];
    table[0] = expand565(c0);
    table[1] = expand565(c1);
    let [a, b] = [table[0], table[1]];
    let third = |x: u8, y: u8| ((2 * x as u16 + y as u16) / 3) as u8;
    let half = |x: u8, y: u8| ((x as u16 + y as u16) / 2) as u8;
    if c0 > c1 {
        table[2] = [third(a[0], b[0]), third(a[1], b[1]), third(a[2], b[2]), 255];
        table[3] = [third(b[0], a[0]), third(b[1], a[1]), third(b[2], a[2]), 255];
    } else {
        table[2] = [half(a[0], b[0]), half(a[1], b[1]), half(a[2], b[2]), 255];
        table[3] = [0, 0, 0, 0];
    }
    let bits = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
    for i in 0..16 {
        let index = ((bits >> (i * 2)) & 3) as usize;
        out[i * 4..i * 4 + 4].copy_from_slice(&table[index]);
    }
}

fn alpha_block(block: &[u8]) -> [u8; 16] {
    let a0 = block[0];
    let a1 = block[1];
    let mut table = [0u8; 8];
    table[0] = a0;
    table[1] = a1;
    if a0 > a1 {
        for i in 0..6 {
            table[2 + i] = (((6 - i) as u16 * a0 as u16 + (1 + i) as u16 * a1 as u16) / 7) as u8;
        }
    } else {
        for i in 0..4 {
            table[2 + i] = (((4 - i) as u16 * a0 as u16 + (1 + i) as u16 * a1 as u16) / 5) as u8;
        }
        table[6] = 0;
        table[7] = 255;
    }
    let mut bits = 0u64;
    for (i, byte) in block[2..8].iter().enumerate() {
        bits |= (*byte as u64) << (i * 8);
    }
    let mut out = [0u8; 16];
    for (i, alpha) in out.iter_mut().enumerate() {
        *alpha = table[((bits >> (i * 3)) & 7) as usize];
    }
    out
}

fn expand565(c: u16) -> [u8; 4] {
    let r = ((c >> 11) & 0x1f) as u32;
    let g = ((c >> 5) & 0x3f) as u32;
    let b = (c & 0x1f) as u32;
    [
        ((r * 255 + 15) / 31) as u8,
        ((g * 255 + 31) / 63) as u8,
        ((b * 255 + 15) / 31) as u8,
        255,
    ]
}

/// Uncompressed 32-bit colour, its channels taken from the header's masks.
fn uncompressed(data: &[u8], width: u32, height: u32, masks: [u32; 4]) -> Result<Vec<u8>, String> {
    let count = width as usize * height as usize;
    if data.len() < count * 4 {
        return Err("DDS holds less colour than its size says".into());
    }
    let mut out = Vec::with_capacity(count * 4);
    let (pixels, _) = data.as_chunks::<4>();
    for pixel in pixels.iter().take(count) {
        let value = u32::from_le_bytes(*pixel);
        let mut rgba = [255u8; 4];
        for (c, mask) in masks.iter().enumerate() {
            if *mask == 0 {
                continue;
            }
            let shift = mask.trailing_zeros();
            let max = mask >> shift;
            let channel = (value & mask) >> shift;
            rgba[c] = ((channel * 255) / max) as u8;
        }
        out.extend_from_slice(&rgba);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(width: u32, height: u32, fourcc: &[u8; 4], bits: u32, masks: [u32; 4]) -> Vec<u8> {
        let mut h = vec![0u8; 128];
        h[0..4].copy_from_slice(b"DDS ");
        h[4..8].copy_from_slice(&124u32.to_le_bytes());
        h[12..16].copy_from_slice(&height.to_le_bytes());
        h[16..20].copy_from_slice(&width.to_le_bytes());
        h[76..80].copy_from_slice(&32u32.to_le_bytes());
        h[84..88].copy_from_slice(fourcc);
        h[88..92].copy_from_slice(&bits.to_le_bytes());
        for (i, mask) in masks.iter().enumerate() {
            h[92 + i * 4..96 + i * 4].copy_from_slice(&mask.to_le_bytes());
        }
        h
    }

    #[test]
    fn dxt1_blocks_become_colour() {
        let mut file = header(4, 4, b"DXT1", 0, [0; 4]);
        // Red and blue ends; every pixel index 0 (red).
        file.extend_from_slice(&0xf800u16.to_le_bytes());
        file.extend_from_slice(&0x001fu16.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        let out = read(&file).unwrap();
        assert_eq!((out.width, out.height), (4, 4));
        assert_eq!(&out.rgba[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn dxt5_carries_alpha() {
        let mut file = header(4, 4, b"DXT5", 0, [0; 4]);
        file.extend_from_slice(&[255, 0]); // alpha ends: white, black
        file.extend_from_slice(&[0u8; 6]); // every index 0: white
        file.extend_from_slice(&0xf800u16.to_le_bytes());
        file.extend_from_slice(&0xf800u16.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        let out = read(&file).unwrap();
        assert_eq!(&out.rgba[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn dxt5_alpha_reads_its_index_bits() {
        // a0 = 255, a1 = 0: with a0 > a1, index 2 is (6*255 + 1*0)/7 = 218.
        let mut file = header(4, 4, b"DXT5", 0, [0; 4]);
        file.extend_from_slice(&[255, 0]);
        let mut bits = 0u64;
        for i in 0..16 {
            bits |= 2u64 << (i * 3);
        }
        file.extend_from_slice(&bits.to_le_bytes()[..6]);
        file.extend_from_slice(&0xf800u16.to_le_bytes());
        file.extend_from_slice(&0xf800u16.to_le_bytes());
        file.extend_from_slice(&0u32.to_le_bytes());
        let out = read(&file).unwrap();
        assert_eq!(out.rgba[3], 218);
    }

    #[test]
    fn an_uncompressed_bgra_pixel_maps_through_its_masks() {
        let masks = [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000];
        let mut file = header(1, 1, &[0; 4], 32, masks);
        file.extend_from_slice(&[10, 20, 30, 255]); // B, G, R, A
        assert_eq!(read(&file).unwrap().rgba, vec![30, 20, 10, 255]);
    }

    #[test]
    fn a_format_it_cannot_read_says_so() {
        let file = header(4, 4, b"ATI2", 0, [0; 4]);
        let error = read(&file).unwrap_err();
        assert!(error.contains("ATI2"), "{error}");
    }

    #[test]
    fn short_data_is_an_error_not_a_panic() {
        let mut file = header(64, 64, b"DXT1", 0, [0; 4]);
        file.extend_from_slice(&[0; 8]);
        assert!(read(&file).is_err());
        assert!(read(b"nope").is_err());
    }

    fn pixel(rgba: [u8; 4]) -> Decoded {
        Decoded {
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
        }
    }

    #[test]
    fn a_gloss_map_becomes_roughness() {
        let matte = roughness_from_gloss(&pixel([0, 0, 0, 255]));
        assert_eq!(matte.rgba, vec![0, 255, 0, 255], "no gloss is rough");
        let polished = roughness_from_gloss(&pixel([255, 0, 0, 255]));
        assert_eq!(polished.rgba, vec![255, 0, 0, 255], "full gloss is smooth");
    }

    #[test]
    fn opacity_comes_from_the_rotation_maps_red() {
        let diffuse = Decoded {
            width: 2,
            height: 1,
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
        };
        let opacity = Decoded {
            width: 2,
            height: 1,
            rgba: vec![0, 9, 9, 255, 255, 9, 9, 255],
        };
        let out = with_opacity(&diffuse, &opacity).unwrap();
        assert_eq!(&out.rgba[..4], &[10, 20, 30, 255], "red 0 stays opaque");
        assert_eq!(&out.rgba[4..], &[40, 50, 60, 0], "red 255 sees through");

        let half = pixel([0, 0, 0, 255]);
        assert!(
            with_opacity(&diffuse, &half).is_none(),
            "a size mismatch is refused, not fitted"
        );
    }
}
