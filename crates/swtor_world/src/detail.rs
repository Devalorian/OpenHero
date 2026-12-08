//! Terrain detail: the grass, flowers and ferns an area paints onto its
//! terrain tiles, scattered into blades the viewer draws.
//!
//! An area lists its detail kinds in `area.dat` (`fmt_swtor::area::
//! detail_assets` for each id's billboard material or model, and
//! `fmt_swtor::area::detail_channels` for its placement numbers). Each
//! terrain tile paints a density per grid point per kind
//! (`fmt_swtor::hms::Field::detail`). The placement rule follows what
//! SWTOR IO Tools reads from Jedipedia's reference viewer: in each 0.2-unit
//! grid cell, `1 + trunc(density / 1.5)` candidate spots for a billboard,
//! each kept with probability paint / 255; a blade is `1.8 * scale` units
//! tall, `scale = base - (1 - paint) * strength * base + variation *
//! noise`, with `base = (raw + 32) / 2400`. Like IO Tools, this does not
//! copy the game's own random sequence: the same field of grass, not the
//! same blades. Only billboard kinds (ids below 32) are scattered here.

use fmt_swtor::area;
use fmt_swtor::math::V3;

use crate::spawners::GR2_TO_METRES;
use crate::terrain::PlacedTile;

/// One billboard detail kind of an area.
#[derive(Debug, Clone)]
pub struct BillboardKind {
    pub id: u8,
    pub name: String,
    /// Its material's `DiffuseMap`, as a path in the archives.
    pub diffuse: Option<String>,
    /// Sprite-sheet cells across and down (layout value 0, 1, 2:
    /// whole sheet, two by two, two across).
    pub cells: (u32, u32),
    /// Candidate spots per grid cell.
    pub candidates: u32,
    /// Base blade scale (`(raw + 32) / 2400`), variation and how much thin
    /// paint shrinks a blade.
    pub base_scale: f32,
    pub scale_variation: f32,
    pub scale_strength: f32,
    /// Noise frequency over the ground (per game unit).
    pub noise_frequency: f32,
    /// Brightness and its variation, 0..1.
    pub brightness: f32,
    pub brightness_variation: f32,
}

/// The height of a blade card, in game units, at scale 1.
pub const CARD_HEIGHT: f32 = 1.8;

/// The billboard kinds an area's tiles may paint, from its `area.dat`.
pub fn area_billboards(install: &tor_vfs::Install, area_bytes: &[u8]) -> Vec<BillboardKind> {
    let Ok(assets) = area::detail_assets(area_bytes) else {
        return vec![];
    };
    let channels = area::detail_channels(area_bytes).unwrap_or_default();
    assets
        .into_iter()
        .filter(|(id, name)| *id < 32 && !name.is_empty())
        .filter_map(|(id, name)| {
            let v = channels.iter().find(|c| c.id == id)?.values;
            let diffuse = install
                .read(&format!("/resources/art/shaders/materials/{name}.mat"))
                .and_then(Result::ok)
                .and_then(|bytes| fmt_swtor::mat::decode_text(&bytes).ok())
                .and_then(|text| fmt_swtor::mat::Material::read(&text).ok())
                .and_then(|m| m.texture("DiffuseMap").map(crate::terrain::texture_path));
            Some(BillboardKind {
                id: u8::try_from(id).ok()?,
                name,
                diffuse,
                cells: match v[0] {
                    1 => (2, 2),
                    2 => (2, 1),
                    _ => (1, 1),
                },
                candidates: 1 + (v[1] as f32 / 1.5) as u32,
                base_scale: (v[10] as f32 + 32.0) / 2400.0,
                scale_variation: v[11] as f32 / 100.0,
                scale_strength: v[12] as f32 / 100.0,
                noise_frequency: v[2] as f32 / 25.0,
                brightness: (v[7] as f32 / 100.0).clamp(0.0, 1.0),
                brightness_variation: (v[8] as f32 / 100.0).clamp(0.0, 1.0),
            })
        })
        .collect()
}

/// One blade: where its foot stands (metres), the terrain surface normal at
/// its foot, how tall it is (metres), its sprite cell, whether it is mirrored,
/// its turn about the vertical (radians) and its brightness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blade {
    pub foot: V3,
    pub normal: V3,
    pub height: f32,
    pub cell: u32,
    pub flip: bool,
    pub yaw: f32,
    pub shade: f32,
}

/// A small, fast, seedable generator (SplitMix64).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Smooth value noise in [-1, 1] over the plane, three octaves.
fn noise(x: f32, z: f32) -> f32 {
    fn lattice(i: i32, j: i32) -> f32 {
        let mut h = (i as u32).wrapping_mul(0x8da6_b343) ^ (j as u32).wrapping_mul(0xd816_3841);
        h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        (h & 0xffff) as f32 / 32767.5 - 1.0
    }
    fn octave(x: f32, z: f32) -> f32 {
        let (i, j) = (x.floor() as i32, z.floor() as i32);
        let (fx, fz) = (x - i as f32, z - j as f32);
        let s = |t: f32| t * t * (3.0 - 2.0 * t);
        let (sx, sz) = (s(fx), s(fz));
        let a = lattice(i, j) + (lattice(i + 1, j) - lattice(i, j)) * sx;
        let b = lattice(i, j + 1) + (lattice(i + 1, j + 1) - lattice(i, j + 1)) * sx;
        a + (b - a) * sz
    }
    (octave(x, z) * 4.0 + octave(x * 2.0, z * 2.0) * 2.0 + octave(x * 4.0, z * 4.0)) / 7.0
}

/// The drawn terrain's local height (game units) inside cell `(x, y)` at
/// `(fx, fy)`, split along the same diagonal as `terrain::PlacedTile`'s mesh
/// and the collision tiles.
fn cell_height(f: &fmt_swtor::hms::Field, x: usize, y: usize, fx: f32, fy: f32) -> f32 {
    let (h00, h10, h01, h11) = (
        f.height(x, y),
        f.height(x + 1, y),
        f.height(x, y + 1),
        f.height(x + 1, y + 1),
    );
    if fx + fy <= 1.0 {
        h00 + fx * (h10 - h00) + fy * (h01 - h00)
    } else {
        h11 + (1.0 - fx) * (h01 - h11) + (1.0 - fy) * (h10 - h11)
    }
}

/// Interpolated world-space terrain normal inside cell `(x, y)` at `(fx, fy)`.
fn cell_normal(
    tile: &PlacedTile,
    f: &fmt_swtor::hms::Field,
    x: usize,
    y: usize,
    fx: f32,
    fy: f32,
) -> V3 {
    let n00 = tile.field_normal(f, x, y);
    let n10 = tile.field_normal(f, x + 1, y);
    let n01 = tile.field_normal(f, x, y + 1);
    let n11 = tile.field_normal(f, x + 1, y + 1);
    let a = n00 + (n10 - n00) * fx;
    let b = n01 + (n11 - n01) * fx;
    (a + (b - a) * fy)
        .normalized()
        .unwrap_or(V3::new(0.0, 1.0, 0.0))
}

/// Paint at `(x + fx, y + fy)`, bilinear over the grid points, out of 1.
fn paint_at(paint: &[u8], width: usize, x: usize, y: usize, fx: f32, fy: f32) -> f32 {
    let p = |x: usize, y: usize| f32::from(paint[y * width + x]) / 255.0;
    let a = p(x, y) + (p(x + 1, y) - p(x, y)) * fx;
    let b = p(x, y + 1) + (p(x + 1, y + 1) - p(x, y + 1)) * fx;
    a + (b - a) * fy
}

/// The blades kind `kind` puts on one placed tile, in the cells
/// `cells_x` by `cells_y` (grid cell ranges), with `density` scaling the
/// candidates (1 is the game's own count). The same tile, kind and cells
/// always give the same blades.
pub fn scatter(
    tile: &PlacedTile,
    kind: &BillboardKind,
    cells_x: std::ops::Range<usize>,
    cells_y: std::ops::Range<usize>,
    density: f32,
) -> Vec<Blade> {
    let Some(f) = &tile.tile.field else {
        return vec![];
    };
    let Some((_, paint)) = f.detail.iter().find(|(id, _)| *id == kind.id) else {
        return vec![];
    };
    if f.width < 2 || f.depth < 2 || paint.len() < f.width * f.depth {
        return vec![];
    }
    let candidates = ((kind.candidates as f32) * density).round().max(0.0) as u32;
    let frames = kind.cells.0 * kind.cells.1;
    let mut out = Vec::new();
    for y in cells_y.start..cells_y.end.min(f.depth - 1) {
        for x in cells_x.start..cells_x.end.min(f.width - 1) {
            let corners = [
                paint[y * f.width + x],
                paint[y * f.width + x + 1],
                paint[(y + 1) * f.width + x],
                paint[(y + 1) * f.width + x + 1],
            ];
            if corners.iter().all(|&p| p == 0) {
                continue;
            }
            if !(f.is_solid(x + 1, y) && f.is_solid(x, y + 1)) {
                continue;
            }
            let seed = tile.instance ^ (u64::from(kind.id) << 56) ^ ((y as u64) << 16) ^ x as u64;
            let mut rng = Rng::new(seed);
            for _ in 0..candidates {
                let (fx, fy) = (rng.unit(), rng.unit());
                let keep = rng.unit();
                let (cell, flip, yaw, shade_r) =
                    (rng.next(), rng.unit() < 0.5, rng.unit(), rng.unit());
                let p = paint_at(paint, f.width, x, y, fx, fy);
                if keep >= p {
                    continue;
                }
                let solid = if fx + fy <= 1.0 {
                    f.is_solid(x, y)
                } else {
                    f.is_solid(x + 1, y + 1)
                };
                if !solid {
                    continue;
                }
                let h = cell_height(f, x, y, fx, fy);
                let foot = tile.place_point(x as f32 + fx, h, y as f32 + fy);
                let normal = cell_normal(tile, f, x, y, fx, fy);
                let n = noise(
                    foot.x / GR2_TO_METRES * kind.noise_frequency,
                    foot.z / GR2_TO_METRES * kind.noise_frequency,
                );
                let base = kind.base_scale;
                // Billboard noise weighs 1/15 (mesh scatter 1.5).
                let scale = (base - (1.0 - p) * kind.scale_strength * base
                    + kind.scale_variation * n / 15.0)
                    .max(0.0001);
                out.push(Blade {
                    foot,
                    normal,
                    height: CARD_HEIGHT * scale * GR2_TO_METRES * tile.scale[1],
                    cell: (cell % u64::from(frames.max(1))) as u32,
                    flip,
                    yaw: yaw * std::f32::consts::TAU,
                    shade: (kind.brightness + kind.brightness_variation * (shade_r * 2.0 - 1.0))
                        .clamp(0.2, 1.0),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_bounded_and_smooth() {
        for k in 0..200 {
            let (x, z) = (k as f32 * 0.37, k as f32 * 0.11);
            let n = noise(x, z);
            assert!((-1.0..=1.0).contains(&n));
            assert!((noise(x + 0.001, z) - n).abs() < 0.05);
        }
    }

    #[test]
    fn rng_is_repeatable() {
        let (mut a, mut b) = (Rng::new(7), Rng::new(7));
        for _ in 0..10 {
            assert_eq!(a.next(), b.next());
        }
        assert!((0.0..1.0).contains(&Rng::new(3).unit()));
    }
}
