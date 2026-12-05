//! Mip chains built on the CPU for decoded textures. The decoder keeps a
//! file's top level only, and a texture drawn smaller than itself without
//! mips samples a scatter of texels: distant ground crawls, and cut-out
//! leaves and grass sparkle.
//!
//! A cut-out texture (leaves, grass, fences) loses coverage as it is
//! averaged down: thin blades blend toward clear and fall under the alpha
//! cut, so trees thin out with distance. Such a texture's lower levels have
//! their alpha scaled so the share of texels at or above the cut stays the
//! top level's (the usual coverage-preserving mip fix).

/// The alpha cut a cut-out's coverage is kept at, out of 1.
const CUT: f32 = 0.5;

/// Levels for a `width` x `height` image, down to 1 x 1.
pub fn level_count(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

/// Whether an RGBA8 image looks like a cut-out: at least 5% of its texels
/// below the cut and 5% at or above it.
pub fn is_cutout(rgba: &[u8]) -> bool {
    let n = rgba.len() / 4;
    if n == 0 {
        return false;
    }
    let solid = rgba.iter().skip(3).step_by(4).filter(|&&a| f32::from(a) >= CUT * 255.0).count();
    let share = solid as f32 / n as f32;
    (0.05..=0.95).contains(&share)
}

fn coverage(rgba: &[u8], scale: f32) -> f32 {
    let n = (rgba.len() / 4).max(1);
    let hits = rgba
        .iter()
        .skip(3)
        .step_by(4)
        .filter(|&&a| (f32::from(a) * scale).min(255.0) >= CUT * 255.0)
        .count();
    hits as f32 / n as f32
}

/// The full mip chain of an RGBA8 image (box filter), every level one
/// after another from the top, and the level count. `keep_coverage` scales
/// each lower level's alpha so its coverage at the cut matches the top's.
pub fn chain(width: u32, height: u32, rgba: &[u8], keep_coverage: bool) -> (Vec<u8>, u32) {
    let levels = level_count(width, height);
    let (mut w, mut h) = (width.max(1) as usize, height.max(1) as usize);
    let target = if keep_coverage { coverage(rgba, 1.0) } else { 0.0 };
    let mut out = Vec::with_capacity(rgba.len() * 4 / 3 + 64);
    out.extend_from_slice(rgba);
    let mut level = rgba.to_vec();
    for _ in 1..levels {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let (x0, y0) = ((2 * x).min(w - 1), (2 * y).min(h - 1));
                let (x1, y1) = ((2 * x + 1).min(w - 1), (2 * y + 1).min(h - 1));
                for c in 0..4 {
                    let px = |xx: usize, yy: usize| u32::from(level[(yy * w + xx) * 4 + c]);
                    let sum = px(x0, y0) + px(x1, y0) + px(x0, y1) + px(x1, y1);
                    next[(y * nw + x) * 4 + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        if keep_coverage && target > 0.0 {
            // Find the alpha scale that gives the top level's coverage.
            let (mut lo, mut hi) = (0.5f32, 8.0f32);
            for _ in 0..10 {
                let mid = (lo + hi) * 0.5;
                if coverage(&next, mid) < target {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let scale = hi;
            for a in next.iter_mut().skip(3).step_by(4) {
                *a = (f32::from(*a) * scale).round().min(255.0) as u8;
            }
        }
        out.extend_from_slice(&next);
        level = next;
        w = nw;
        h = nh;
    }
    (out, levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_ends_at_one_texel() {
        let rgba = vec![200u8; 8 * 4 * 4];
        let (data, levels) = chain(8, 4, &rgba, false);
        assert_eq!(levels, 4);
        // 8x4 + 4x2 + 2x1 + 1x1 texels.
        assert_eq!(data.len(), (32 + 8 + 2 + 1) * 4);
        assert!(data.iter().all(|&v| v == 200));
    }

    #[test]
    fn a_cutout_keeps_its_coverage() {
        // One-texel opaque stripes every eight texels. Averaged plainly, two
        // levels down they are a quarter opaque and fall wholly under the
        // cut: the blades vanish. Kept, they still cover some of the level.
        let (w, h) = (16u32, 16u32);
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                rgba[((y * w + x) * 4 + 3) as usize] = if x % 8 == 0 { 255 } else { 0 };
            }
        }
        assert!(is_cutout(&rgba));
        let level2 = |data: &[u8]| {
            let at = ((16 * 16 + 8 * 8) * 4) as usize;
            data[at..at + 4 * 4 * 4].to_vec()
        };
        let (plain, _) = chain(w, h, &rgba, false);
        assert_eq!(coverage(&level2(&plain), 1.0), 0.0);
        let (kept, _) = chain(w, h, &rgba, true);
        assert!(coverage(&level2(&kept), 1.0) > 0.0);
    }
}
