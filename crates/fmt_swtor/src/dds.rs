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

/// GPU-native block-compressed texture format read directly from a `.dds` file
/// without CPU decompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuFormat {
    /// DXT1 / BC1 (8 bytes per 4x4 block).
    Bc1,
    /// DXT5 / BC3 (16 bytes per 4x4 block).
    Bc3,
    /// ATI2 / BC5 (16 bytes per 4x4 block).
    Bc5,
}

impl GpuFormat {
    #[inline]
    pub fn block_bytes(self) -> usize {
        match self {
            GpuFormat::Bc1 => 8,
            GpuFormat::Bc3 | GpuFormat::Bc5 => 16,
        }
    }

    #[inline]
    pub fn level_bytes(self, width: u32, height: u32) -> usize {
        width.div_ceil(4).max(1) as usize
            * height.div_ceil(4).max(1) as usize
            * self.block_bytes()
    }
}

/// A GPU-compressed `.dds` mip chain ready for direct upload to `wgpu` with
/// zero CPU decompression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuTexture {
    pub width: u32,
    pub height: u32,
    pub mip_count: u32,
    pub format: GpuFormat,
    /// Contiguous raw compressed mip bytes from mip 0 through `mip_count - 1`.
    pub data: Vec<u8>,
}

/// Reads a block-compressed `.dds` file (`BC1`/`DXT1`, `BC3`/`DXT5`, or
/// `BC5`/`ATI2`) as a raw GPU mip chain without CPU decompression.
///
/// When `max_side` is `Some(cap)`, leading mip levels larger than `cap` are
/// skipped in O(1) as long as the resulting base level remains a valid 4x4
/// block multiple. Returns `Err` for uncompressed or unsupported formats so
/// callers can fall back to [`read_capped`].
pub fn read_gpu(bytes: &[u8], max_side: Option<u32>) -> Result<GpuTexture, String> {
    let (mut width, mut height) = size(bytes)?;
    let layout = Layout::read(bytes)?;
    let format = match layout.format {
        Format::FourCC(f) if f == *b"DXT1" => GpuFormat::Bc1,
        Format::FourCC(f) if f == *b"DXT5" => GpuFormat::Bc3,
        Format::FourCC(f) if f == *b"ATI2" || f == *b"BC5U" => GpuFormat::Bc5,
        Format::Dxgi(71 | 72) => GpuFormat::Bc1,
        Format::Dxgi(77 | 78) => GpuFormat::Bc3,
        Format::Dxgi(83 | 84) => GpuFormat::Bc5,
        _ => return Err("DDS is not BC1/BC3/BC5".into()),
    };
    if width < 4 || height < 4 || !width.is_multiple_of(4) || !height.is_multiple_of(4) {
        return Err(format!(
            "compressed DDS {width}x{height} is not a 4x4 block multiple"
        ));
    }
    let declared_mips = u32_at(bytes, 28).unwrap_or(1).max(1);
    let mut at = layout.data_at;
    let mut skip = 0u32;
    if let Some(cap) = max_side {
        while skip + 1 < declared_mips && (width > cap || height > cap) {
            let next_w = (width / 2).max(1);
            let next_h = (height / 2).max(1);
            if next_w < 4 || next_h < 4 || !next_w.is_multiple_of(4) || !next_h.is_multiple_of(4) {
                break;
            }
            let lvl = format.level_bytes(width, height);
            if at.saturating_add(lvl) > bytes.len() {
                break;
            }
            at += lvl;
            width = next_w;
            height = next_h;
            skip += 1;
        }
    }
    let remaining_mips = declared_mips - skip;
    let mut total = 0usize;
    let mut actual_mips = 0u32;
    let (mut mw, mut mh) = (width, height);
    for _ in 0..remaining_mips {
        let lvl = format.level_bytes(mw, mh);
        if at.saturating_add(total).saturating_add(lvl) > bytes.len() {
            break;
        }
        total += lvl;
        actual_mips += 1;
        if mw == 1 && mh == 1 {
            break;
        }
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }
    if actual_mips == 0 {
        return Err("DDS pixel data is truncated".into());
    }
    Ok(GpuTexture {
        width,
        height,
        mip_count: actual_mips,
        format,
        data: bytes[at..at + total].to_vec(),
    })
}

/// The largest side a texture is decoded at, in texels. The game's art goes
/// up to 4096; a 512 texel map is still sharp on a prop a few metres across
/// and is 64 times cheaper to decode, upload and keep.
pub const MAX_SIDE: u32 = 512;

/// A `.dds` file's size in texels, from its header: no pixels are decoded,
/// so a coverage report can look at a whole area's textures without paying
/// for them.
pub fn size(bytes: &[u8]) -> Result<(u32, u32), String> {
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
    Ok((width, height))
}

/// A `.dds` file's format in words, from its header's FourCC or DXGI
/// number, for a report that names a texture the reader cannot decode
/// instead of leaving a grey prop unexplained.
pub fn format(bytes: &[u8]) -> Result<String, String> {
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
    let fourcc: [u8; 4] = bytes[84..88].try_into().unwrap();
    let bits = u32_at(88).unwrap_or(0);
    if fourcc == *b"DX10" {
        let dxgi = u32_at(128).ok_or("DX10 header is short")?;
        let kind = match dxgi {
            71 | 72 => "BC1/DXT1",
            77 | 78 => "BC3/DXT5",
            87 | 88 | 91 | 93 => "uncompressed",
            _ => "not read",
        };
        return Ok(format!("DXGI {dxgi} ({kind})"));
    }
    if fourcc == [0, 0, 0, 0] {
        return Ok(format!("uncompressed {bits}-bit"));
    }
    Ok(String::from_utf8_lossy(&fourcc).to_string())
}

/// The size [`capped`] would give a `width` by `height` texture.
pub fn capped_size(width: u32, height: u32, max: u32) -> (u32, u32) {
    let (mut width, mut height) = (width.max(1), height.max(1));
    let max = max.max(1);
    while width > max || height > max {
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    (width, height)
}

/// `decoded` halved until neither side is over `max`, each pixel the mean
/// of the ones it covers. The readers take a texture's first mip only, so a
/// cap here bounds what a whole area costs without loading mips nobody
/// would see; a texture already within `max` comes back as it is.
pub fn capped(decoded: &Decoded, max: u32) -> Decoded {
    let (width, height) = capped_size(decoded.width, decoded.height, max);
    let mut out = decoded.clone();
    while (out.width, out.height) != (width, height) {
        out = halve(&out);
    }
    out
}

/// `decoded` shrunk until it fits in `budget` texels alongside `used`:
/// halved as often as it takes, and never below one texel, so a run whose
/// budget is spent shows a coarser texture rather than no texture. A
/// texture that already fits, or a lone texel, comes back unchanged.
pub fn shrink_to_fit(decoded: &Decoded, used: usize, budget: usize) -> Decoded {
    let (width, height) = fit_size(decoded.width, decoded.height, used, budget);
    capped(decoded, width.max(height))
}

/// The size [`shrink_to_fit`] would give a `width` by `height` texture in
/// `budget` texels alongside `used`: the same halving rule, on sizes alone,
/// so a report can project a run's budget from header sizes without
/// decoding anything.
pub fn fit_size(width: u32, height: u32, used: usize, budget: usize) -> (u32, u32) {
    let (mut width, mut height) = (width.max(1), height.max(1));
    while used.saturating_add(width as usize * height as usize) > budget
        && (width > 1 || height > 1)
    {
        let side = (width.max(height) / 2).max(1);
        (width, height) = capped_size(width, height, side);
    }
    (width, height)
}

/// Half the size, each pixel the mean of its 2×2 block; a lone edge row or
/// column is averaged from the pixels that exist.
fn halve(src: &Decoded) -> Decoded {
    let width = (src.width / 2).max(1);
    let height = (src.height / 2).max(1);
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = (x * 2 + dx).min(src.width - 1);
                    let sy = (y * 2 + dy).min(src.height - 1);
                    let at = ((sy * src.width + sx) * 4) as usize;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(src.rgba[at + channel]);
                    }
                    count += 1;
                }
            }
            rgba.extend(sum.map(|total| (total / count) as u8));
        }
    }
    Decoded {
        width,
        height,
        rgba,
    }
}

/// The pixels of a `.dds` file, its first face and first mip.
pub fn read(bytes: &[u8]) -> Result<Decoded, String> {
    read_face(bytes, 0)
}

/// Reads the first face of a `.dds` file at a mip level whose width and height
/// fit within `max_side`, avoiding decoding and downscaling higher-resolution
/// mips when the file already carries a mip chain.
pub fn read_capped(bytes: &[u8], max_side: u32) -> Result<Decoded, String> {
    let (width, height) = size(bytes)?;
    let max_side = max_side.max(1);
    if width <= max_side && height <= max_side {
        return read_face(bytes, 0);
    }
    let layout = Layout::read(bytes)?;
    let mips = u32_at(bytes, 28).unwrap_or(1).max(1);
    let mut offset = layout.data_at;
    for level in 0..mips {
        let mw = (width >> level).max(1);
        let mh = (height >> level).max(1);
        let lbytes = layout.level_bytes(mw, mh);
        let Some(slice) = bytes.get(offset..offset + lbytes) else {
            break;
        };
        if mw <= max_side && mh <= max_side {
            return Ok(Decoded {
                width: mw,
                height: mh,
                rgba: layout.decode(slice, mw, mh)?,
            });
        }
        offset += lbytes;
    }
    let decoded = read_face(bytes, 0)?;
    Ok(capped(&decoded, max_side))
}

/// The cubemap flag in a header's `caps2` word.
const CUBEMAP: u32 = 0x200;

/// How many faces a `.dds` file holds: six for a cubemap, one otherwise.
pub fn faces(bytes: &[u8]) -> Result<u32, String> {
    Ok(
        if u32_at(bytes, 112).ok_or("DDS header is short")? & CUBEMAP != 0 {
            6
        } else {
            1
        },
    )
}

/// A decoded 3D volume texture (such as SWTOR's 32×32×32 colour grading cubes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedVolume {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    /// `width * height * depth * 4` bytes of RGBA8 voxels, laid out with X
    /// fastest, then Y, then Z (`((z * height + y) * width + x) * 4`).
    pub rgba: Vec<u8>,
}

/// Reads the first mip of a 3D volume `.dds` file (`DDSCAPS2_VOLUME`).
///
/// Checked against real SWTOR `/art/colorcubes/` files (`spc_ps_jedi_int_blue`
/// and `spc_ps_jedi_int_cockpit`): uncompressed 32×32×32 32-bit BGRA volumes
/// (131,200 bytes) with X = Red, Y = Green, Z = Blue.
pub fn read_volume(bytes: &[u8]) -> Result<DecodedVolume, String> {
    let (width, height) = size(bytes)?;
    let depth = u32_at(bytes, 24).unwrap_or(0);
    let caps2 = u32_at(bytes, 112).unwrap_or(0);
    // DDSCAPS2_VOLUME = 0x200000.
    if depth == 0 || (caps2 & 0x20_0000) == 0 {
        return Err("DDS is not a 3D volume texture".into());
    }
    let layout = Layout::read(bytes)?;
    let slice_bytes = layout.level_bytes(width, height);
    let total_bytes = slice_bytes
        .checked_mul(depth as usize)
        .ok_or("DDS volume size overflow")?;
    let data = bytes
        .get(layout.data_at..layout.data_at + total_bytes)
        .ok_or("DDS volume pixel data is truncated")?;
    let mut rgba = Vec::with_capacity(width as usize * height as usize * depth as usize * 4);
    for z in 0..depth as usize {
        let slice = &data[z * slice_bytes..(z + 1) * slice_bytes];
        rgba.extend_from_slice(&layout.decode(slice, width, height)?);
    }
    Ok(DecodedVolume {
        width,
        height,
        depth,
        rgba,
    })
}

/// The pixels of one face of a `.dds` file, its first mip.
///
/// A cubemap stores its six faces one after another, and each face keeps its
/// whole mip chain before the next begins, so a later face is only where the
/// header says it is. An environment map in the game's art is 256 texels a
/// side with nine mips and six faces.
pub fn read_face(bytes: &[u8], face: u32) -> Result<Decoded, String> {
    let (width, height) = size(bytes)?;
    let layout = Layout::read(bytes)?;
    let faces = faces(bytes)?;
    if face >= faces {
        return Err(format!("a DDS of {faces} face(s) has no face {face}"));
    }
    let mips = u32_at(bytes, 28).unwrap_or(1).max(1);
    let stride: usize = (0..mips)
        .map(|level| layout.level_bytes((width >> level).max(1), (height >> level).max(1)))
        .sum();
    let at = layout.data_at + face as usize * stride;
    let data = bytes.get(at..).ok_or("DDS has no pixel data")?;
    Ok(Decoded {
        width,
        height,
        rgba: layout.decode(data, width, height)?,
    })
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

/// Where a `.dds` file's pixels are and how they are stored, from its
/// header.
struct Layout {
    format: Format,
    bits: u32,
    masks: [u32; 4],
    data_at: usize,
}

impl Layout {
    fn read(bytes: &[u8]) -> Result<Layout, String> {
        let fourcc: [u8; 4] = bytes
            .get(84..88)
            .and_then(|b| b.try_into().ok())
            .unwrap_or(*b"    ");
        let (format, data_at) = if fourcc == *b"DX10" {
            let format = u32_at(bytes, 128).ok_or("DX10 header is short")?;
            (Format::Dxgi(format), 148)
        } else {
            (Format::FourCC(fourcc), 128)
        };
        Ok(Layout {
            format,
            bits: u32_at(bytes, 88).unwrap_or(0),
            masks: [
                u32_at(bytes, 92).unwrap_or(0),
                u32_at(bytes, 96).unwrap_or(0),
                u32_at(bytes, 100).unwrap_or(0),
                u32_at(bytes, 104).unwrap_or(0),
            ],
            data_at,
        })
    }

    /// How many bytes one mip level of this size takes. A compressed level
    /// is a whole block across, so a level under four texels still takes one.
    fn level_bytes(&self, width: u32, height: u32) -> usize {
        let block = match self.format {
            Format::FourCC(f) if f == *b"DXT1" => Some(8),
            Format::FourCC(f) if f == *b"DXT5" => Some(16),
            Format::Dxgi(71 | 72) => Some(8),
            Format::Dxgi(77 | 78) => Some(16),
            _ => None,
        };
        match block {
            Some(bytes) => {
                width.div_ceil(4).max(1) as usize * height.div_ceil(4).max(1) as usize * bytes
            }
            None => width as usize * height as usize * (self.bits as usize / 8).max(1),
        }
    }

    fn decode(&self, data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
        match self.format {
            Format::FourCC(f) if f == *b"DXT1" => compressed(Kind::Dxt1, data, width, height),
            Format::FourCC(f) if f == *b"DXT5" => compressed(Kind::Dxt5, data, width, height),
            Format::FourCC(f) if f == [0, 0, 0, 0] && self.bits == 32 => {
                uncompressed(data, width, height, self.masks)
            }
            Format::Dxgi(71 | 72) => compressed(Kind::Dxt1, data, width, height),
            Format::Dxgi(77 | 78) => compressed(Kind::Dxt5, data, width, height),
            Format::Dxgi(87 | 88 | 91 | 93) => uncompressed(data, width, height, self.masks),
            Format::Dxgi(other) => Err(format!("DDS format DXGI {other} is not read")),
            Format::FourCC(f) => Err(format!(
                "DDS format {} is not read",
                String::from_utf8_lossy(&f)
            )),
        }
    }
}

/// A gloss map as the metallic-roughness texture a renderer samples:
/// roughness is the green channel and metallic the blue, so a SWTOR gloss
/// (`GlossMap`, where white is polished) becomes `255 - gloss` in green
/// with no metal in blue. The red channel keeps the gloss.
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

/// Converts a SWTOR `GlossMap` (`_s.dds`) into a glTF/Bevy metallic-roughness
/// texture using the channel layout read from the game's `Uber` pixel shader:
/// RGB holds specular reflectivity and alpha holds glossiness (`specPower =
/// a * 64 + 1`). When the map carries a constant alpha of 255 (such as an
/// opaque DXT1 gloss map), red is used as the glossiness fallback.
///
/// Green stores perceptual roughness and blue stores metallic reflectivity
/// when `uses_reflection` is true.
pub fn metallic_roughness_from_gloss(
    gloss: &Decoded,
    uses_reflection: bool,
    reflection_intensity: f32,
) -> Decoded {
    let pixels = gloss.rgba.as_chunks::<4>().0;
    let has_alpha_gloss = pixels.iter().any(|p| p[3] < 255);
    let refl_scale = reflection_intensity.clamp(0.25, 1.5);
    let mut rgba = Vec::with_capacity(gloss.rgba.len());
    for pixel in pixels {
        let spec_luma = (0.299 * f32::from(pixel[0])
            + 0.587 * f32::from(pixel[1])
            + 0.114 * f32::from(pixel[2]))
            / 255.0;
        let gloss_val = if has_alpha_gloss {
            f32::from(pixel[3]) / 255.0
        } else {
            spec_luma
        };
        // Map SWTOR gloss (0..1) into Bevy's perceptual roughness range so
        // zero gloss is fully rough (1.0) and polished metal catches crisp
        // highlights without turning matte trims into wet mirrors.
        let roughness = (1.0 - gloss_val * 0.85).clamp(0.15, 1.0);
        let metallic = if uses_reflection {
            // Only the shinier specular regions of reflective materials act as
            // brushed/polished metal; dark seams stay dielectric.
            ((spec_luma - 0.08).max(0.0) * 1.45 * refl_scale).clamp(0.0, 0.88)
        } else {
            0.0
        };
        rgba.extend_from_slice(&[
            pixel[0],
            (roughness * 255.0).round() as u8,
            (metallic * 255.0).round() as u8,
            255,
        ]);
    }
    Decoded {
        width: gloss.width,
        height: gloss.height,
        rgba,
    }
}

/// Builds an sRGB emissive colour map by masking `diffuse` with the blue
/// channel of `rotation` (`RotationMap1.b`), which SWTOR's `Uber` shader uses
/// as the self-illumination mask when `UsesEmissive` is true. Returns `None`
/// when no texel in `rotation` has a non-zero blue mask.
pub fn emissive_from_mask(diffuse: &Decoded, rotation: &Decoded) -> Option<Decoded> {
    if diffuse.width == 0 || diffuse.height == 0 || rotation.width == 0 || rotation.height == 0 {
        return None;
    }
    let rot_pixels = rotation.rgba.as_chunks::<4>().0;
    if !rot_pixels.iter().any(|p| p[2] > 0) {
        return None;
    }
    let diff_pixels = diffuse.rgba.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(diffuse.rgba.len());
    let mut any_lit = false;
    let same_size = diffuse.width == rotation.width && diffuse.height == rotation.height;
    for y in 0..diffuse.height {
        let ry = if same_size {
            y
        } else {
            (u64::from(y) * u64::from(rotation.height) / u64::from(diffuse.height)) as u32
        };
        for x in 0..diffuse.width {
            let rx = if same_size {
                x
            } else {
                (u64::from(x) * u64::from(rotation.width) / u64::from(diffuse.width)) as u32
            };
            let dp = diff_pixels[(y * diffuse.width + x) as usize];
            let mask = rot_pixels[(ry * rotation.width + rx) as usize][2];
            if mask == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 255]);
            } else {
                let m = f32::from(mask) / 255.0;
                let r = (f32::from(dp[0]) * m).round() as u8;
                let g = (f32::from(dp[1]) * m).round() as u8;
                let b = (f32::from(dp[2]) * m).round() as u8;
                if r > 0 || g > 0 || b > 0 {
                    any_lit = true;
                }
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
    }
    any_lit.then_some(Decoded {
        width: diffuse.width,
        height: diffuse.height,
        rgba,
    })
}

/// A packed SWTOR normal map (the `RotationMap`) as the tangent-space RGB
/// normal map a renderer samples. The game packs x in alpha and y in green,
/// with blue for the glow and red for opacity, so x and y are unpacked,
/// y is flipped from the game's green-down convention, and z is rebuilt
/// from `x² + y² + z² = 1`. The result is linear data, not colour.
/// [verify] the channel assignment, which comes from the `.mat` reader's
/// notes on KJK's packed layout.
pub fn unpacked_normal(packed: &Decoded) -> Decoded {
    let mut rgba = Vec::with_capacity(packed.rgba.len());
    for pixel in packed.rgba.as_chunks::<4>().0 {
        let x = f32::from(pixel[3]) / 127.5 - 1.0;
        let y = -(f32::from(pixel[1]) / 127.5 - 1.0);
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        rgba.extend_from_slice(&[
            ((x * 0.5 + 0.5) * 255.0).round() as u8,
            ((y * 0.5 + 0.5) * 255.0).round() as u8,
            ((z * 0.5 + 0.5) * 255.0).round() as u8,
            255,
        ]);
    }
    Decoded {
        width: packed.width,
        height: packed.height,
        rgba,
    }
}

/// `diffuse` with its alpha taken from `opacity`'s red channel, which is how
/// a tested or blended SWTOR material reads it: red 0 is opaque and red 255
/// fully see-through. The other channels are the diffuse's own.
///
/// The direction was checked against four real materials on 11-30, and the
/// inverted reading is the one that fits them. A helmet's rotation map has a
/// red maximum of 0.43, and its colour map's own alpha peaks at 0.90; read
/// the red as opacity and the helmet is cut away whole, which a worn helmet
/// is not. A cape's rotation red is zero everywhere for the same reason. A
/// bracer's and a hair's red do vary across the cut, so they keep a masked
/// edge either way. What the game's shader compares with `AlphaRef` is
/// therefore not this channel.
///
/// The community HeroEngine Blender shader graphs (`HeroEngine_Shaders.blend`,
/// `NormalAndAlphaFromSwizzledTexture` + `SetAlphaMode`) agree with this
/// direction: they pass the red channel into a `MixShader` factor where `0`
/// selects the opaque surface and `1` selects `BsdfTransparent`, so opacity is
/// `1 - red` (`255 - alpha[0]`).
///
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

#[derive(Clone, Copy)]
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

    /// A cubemap stores one face's whole mip chain before the next face
    /// begins, so the second face only lands right when that chain is
    /// skipped.
    #[test]
    fn a_cubemaps_faces_are_read_one_after_another() {
        let mut file = header(4, 4, b"DXT1", 0, [0; 4]);
        file[28..32].copy_from_slice(&2u32.to_le_bytes()); // two mips
        file[112..116].copy_from_slice(&0xfe00u32.to_le_bytes()); // six faces
        let store = |file: &mut Vec<u8>, colour: u16| {
            for _ in 0..2 {
                file.extend_from_slice(&colour.to_le_bytes());
                file.extend_from_slice(&colour.to_le_bytes());
                file.extend_from_slice(&0u32.to_le_bytes());
            }
        };
        store(&mut file, 0xf800); // face 0: red
        store(&mut file, 0x001f); // face 1: blue
        assert_eq!(faces(&file).unwrap(), 6);
        assert_eq!(&read_face(&file, 0).unwrap().rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&read_face(&file, 1).unwrap().rgba[0..4], &[0, 0, 255, 255]);
        assert_eq!(read(&file).unwrap().rgba, read_face(&file, 0).unwrap().rgba);
        assert!(read_face(&file, 6).is_err(), "there is no seventh face");
    }

    #[test]
    fn a_plain_dds_has_one_face() {
        let file = header(
            1,
            1,
            &[0; 4],
            32,
            [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000],
        );
        assert_eq!(faces(&file).unwrap(), 1);
        assert!(read_face(&file, 1).is_err());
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

    #[test]
    fn a_size_is_read_without_decoding() {
        let mut file = header(64, 32, b"DXT1", 0, [0; 4]);
        file.extend_from_slice(&[0; 8]);
        assert_eq!(size(&file).unwrap(), (64, 32));
        assert!(size(b"nope").is_err());
        assert!(size(&header(0, 32, b"DXT1", 0, [0; 4])).is_err());
    }

    #[test]
    fn a_cap_halves_until_each_side_fits() {
        assert_eq!(capped_size(4096, 2048, 512), (512, 256));
        assert_eq!(capped_size(300, 200, 512), (300, 200));
        assert_eq!(capped_size(1024, 1, 512), (512, 1));
        assert_eq!(capped_size(0, 0, 512), (1, 1));

        // 4×4 of one value halves to 2×2 of the same value.
        let flat = Decoded {
            width: 4,
            height: 4,
            rgba: [40, 80, 120, 255].repeat(16),
        };
        let out = capped(&flat, 2);
        assert_eq!((out.width, out.height), (2, 2));
        assert_eq!(out.rgba, [40, 80, 120, 255].repeat(4));

        // A mean: two dark and two bright pixels become their average.
        let mixed = Decoded {
            width: 2,
            height: 2,
            rgba: vec![0, 0, 0, 255, 100, 0, 0, 255, 0, 0, 0, 255, 200, 0, 0, 255],
        };
        let out = capped(&mixed, 1);
        assert_eq!((out.width, out.height), (1, 1));
        assert_eq!(out.rgba[0], 75);

        // Within the cap is untouched.
        assert_eq!(capped(&mixed, 2), mixed);
        // A head keeps more detail than a prop.
        assert_eq!(capped_size(4096, 4096, 1024), (1024, 1024));
        assert_eq!(capped_size(4096, 4096, MAX_SIDE), (512, 512));
    }

    #[test]
    fn a_spent_budget_shrinks_a_texture_rather_than_dropping_it() {
        let texture = Decoded {
            width: 4,
            height: 4,
            rgba: [10, 20, 30, 255].repeat(16),
        };
        // Room for four texels: one halving is enough.
        let fitted = shrink_to_fit(&texture, 0, 4);
        assert_eq!((fitted.width, fitted.height), (2, 2));
        assert_eq!(fitted.rgba.len(), 16);

        // Room for two: halve again.
        let fitted = shrink_to_fit(&texture, 0, 2);
        assert_eq!((fitted.width, fitted.height), (1, 1));

        // No room at all leaves one texel, never nothing.
        let fitted = shrink_to_fit(&texture, 64, 64);
        assert_eq!((fitted.width, fitted.height), (1, 1));
        assert_eq!(fitted.rgba.len(), 4);

        // A budget with room for it changes nothing.
        assert_eq!(shrink_to_fit(&texture, 0, 64), texture);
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

    #[test]
    fn a_format_is_named_without_decoding() {
        let dxt1 = header(4, 4, b"DXT1", 0, [0; 4]);
        assert_eq!(format(&dxt1).unwrap(), "DXT1");
        let ati2 = header(4, 4, b"ATI2", 0, [0; 4]);
        assert_eq!(format(&ati2).unwrap(), "ATI2");
        let plain = header(1, 1, &[0; 4], 32, [0; 4]);
        assert_eq!(format(&plain).unwrap(), "uncompressed 32-bit");
        assert!(format(b"nope").is_err());

        let mut dx10 = header(4, 4, b"DX10", 0, [0; 4]);
        dx10.extend_from_slice(&71u32.to_le_bytes());
        dx10.extend_from_slice(&[0; 20]);
        assert_eq!(format(&dx10).unwrap(), "DXGI 71 (BC1/DXT1)");
    }

    #[test]
    fn a_budget_on_sizes_matches_the_real_shrink() {
        let texture = Decoded {
            width: 8,
            height: 4,
            rgba: [10, 20, 30, 255].repeat(32),
        };
        for budget in [0usize, 1, 2, 4, 8, 16, 31, 32, 64] {
            let fitted = shrink_to_fit(&texture, 0, budget);
            assert_eq!(
                fit_size(texture.width, texture.height, 0, budget),
                (fitted.width, fitted.height),
                "budget {budget}"
            );
        }
        // A texture already inside the budget keeps its size, and no room
        // at all still leaves one texel.
        assert_eq!(fit_size(8, 4, 0, 32), (8, 4));
        assert_eq!(fit_size(8, 4, 32, 32), (1, 1));
    }

    #[test]
    fn a_packed_normal_map_becomes_tangent_space_rgb() {
        // x in alpha, y in green (down), blue the glow, red the opacity.
        let flat = unpacked_normal(&pixel([0, 128, 200, 128]));
        assert!(
            (i32::from(flat.rgba[0]) - 128).abs() <= 1
                && (i32::from(flat.rgba[1]) - 128).abs() <= 1,
            "no turn: {flat:?}"
        );
        assert_eq!(flat.rgba[2], 255, "a flat normal points straight out");

        // Alpha full is x = 1, so z falls to zero and green stays flat.
        let sideways = unpacked_normal(&pixel([0, 128, 0, 255]));
        assert_eq!(sideways.rgba[0], 255);
        assert_eq!(sideways.rgba[2], 128);

        // Green 0 is the game's down, flipped to up for the renderer.
        let up = unpacked_normal(&pixel([0, 0, 0, 128]));
        assert_eq!(up.rgba[1], 255);
    }

    #[test]
    fn metallic_roughness_uses_alpha_gloss_and_reflection_metal() {
        let map = Decoded {
            width: 2,
            height: 1,
            // Pixel 0: bright specular + high alpha gloss; pixel 1: dark matte.
            rgba: vec![200, 200, 200, 240, 10, 10, 10, 10],
        };
        let reflective = metallic_roughness_from_gloss(&map, true, 1.0);
        // Glossy pixel has lower roughness (G) and higher metallic (B) than matte pixel.
        assert!(reflective.rgba[1] < reflective.rgba[5], "{reflective:?}");
        assert!(reflective.rgba[2] > 150, "{reflective:?}");
        assert_eq!(reflective.rgba[6], 0);

        let dielectric = metallic_roughness_from_gloss(&map, false, 1.0);
        assert_eq!(dielectric.rgba[2], 0);
        assert_eq!(dielectric.rgba[6], 0);
    }

    #[test]
    fn emissive_mask_reads_rotation_blue_channel() {
        let diffuse = Decoded {
            width: 2,
            height: 1,
            rgba: vec![100, 200, 255, 255, 100, 200, 255, 255],
        };
        let dark = Decoded {
            width: 2,
            height: 1,
            rgba: vec![0, 128, 0, 128, 0, 128, 0, 128],
        };
        assert!(emissive_from_mask(&diffuse, &dark).is_none());

        let masked = Decoded {
            width: 2,
            height: 1,
            rgba: vec![0, 128, 255, 128, 0, 128, 0, 128],
        };
        let out = emissive_from_mask(&diffuse, &masked).unwrap();
        assert_eq!(&out.rgba[0..4], &[100, 200, 255, 255]);
        assert_eq!(&out.rgba[4..8], &[0, 0, 0, 255]);
    }

    #[test]
    fn volume_dds_reads_cubic_3d_lut_voxels() {
        let mut bytes = vec![0u8; 128];
        bytes[0..4].copy_from_slice(b"DDS ");
        bytes[4..8].copy_from_slice(&124u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&2u32.to_le_bytes()); // height
        bytes[16..20].copy_from_slice(&2u32.to_le_bytes()); // width
        bytes[24..28].copy_from_slice(&2u32.to_le_bytes()); // depth
        bytes[76..80].copy_from_slice(&32u32.to_le_bytes());
        bytes[88..92].copy_from_slice(&32u32.to_le_bytes());
        for (i, mask) in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]
            .iter()
            .enumerate()
        {
            bytes[92 + i * 4..96 + i * 4].copy_from_slice(&mask.to_le_bytes());
        }
        bytes[112..116].copy_from_slice(&0x20_0000u32.to_le_bytes()); // DDSCAPS2_VOLUME
        // 8 voxels stored BGRA: (x, y, z) -> R=x*255, G=y*255, B=z*255.
        for z in 0..2u8 {
            for y in 0..2u8 {
                for x in 0..2u8 {
                    bytes.extend_from_slice(&[z * 255, y * 255, x * 255, 255]);
                }
            }
        }
        let vol = read_volume(&bytes).unwrap();
        assert_eq!((vol.width, vol.height, vol.depth), (2, 2, 2));
        assert_eq!(&vol.rgba[0..4], &[0, 0, 0, 255]);
        assert_eq!(&vol.rgba[4..8], &[255, 0, 0, 255]); // (1,0,0) -> Red
        assert_eq!(&vol.rgba[16..20], &[0, 0, 255, 255]); // (0,0,1) -> Blue
        assert_eq!(&vol.rgba[28..32], &[255, 255, 255, 255]); // (1,1,1) -> White
    }

    #[test]
    fn read_gpu_slices_bc1_mip_chain_without_decoding() {
        let mut bytes = vec![0u8; 128];
        bytes[0..4].copy_from_slice(b"DDS ");
        bytes[4..8].copy_from_slice(&124u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&16u32.to_le_bytes()); // height
        bytes[16..20].copy_from_slice(&16u32.to_le_bytes()); // width
        bytes[28..32].copy_from_slice(&3u32.to_le_bytes()); // 3 mips: 16x16, 8x8, 4x4
        bytes[84..88].copy_from_slice(b"DXT1");
        // Mip 0: 4x4 blocks = 16 * 8 = 128 bytes
        bytes.extend(vec![0x11u8; 128]);
        // Mip 1: 2x2 blocks = 4 * 8 = 32 bytes
        bytes.extend(vec![0x22u8; 32]);
        // Mip 2: 1x1 block = 8 bytes
        bytes.extend(vec![0x33u8; 8]);

        let full = read_gpu(&bytes, None).unwrap();
        assert_eq!((full.width, full.height, full.mip_count), (16, 16, 3));
        assert_eq!(full.format, GpuFormat::Bc1);
        assert_eq!(full.data.len(), 128 + 32 + 8);
        assert_eq!(full.data[0], 0x11);

        let capped = read_gpu(&bytes, Some(8)).unwrap();
        assert_eq!((capped.width, capped.height, capped.mip_count), (8, 8, 2));
        assert_eq!(capped.data.len(), 32 + 8);
        assert_eq!(capped.data[0], 0x22);
    }
}
