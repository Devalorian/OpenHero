//! Format statistics over an area's terrain tiles, for the research notes:
//! header flags, holes, tile sizes, layer slot counts, placement spacing,
//! and how well heights agree across the shared edge of neighbouring tiles.
//!
//! cargo run --release -p cli --example terrain_stats -- <area id>

use std::collections::BTreeMap;

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: terrain_stats <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (_, tiles, problems) = swtor_world::terrain::area_tiles(&install, &id).expect("tiles");
    let mut flags: BTreeMap<u8, usize> = BTreeMap::new();
    let mut sizes: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut slots: BTreeMap<usize, usize> = BTreeMap::new();
    let mut scales: BTreeMap<String, usize> = BTreeMap::new();
    let mut turns = 0usize;
    let (mut holed, mut no_field) = (0usize, 0usize);
    for t in &tiles {
        *scales.entry(format!("{:?}", t.scale)).or_default() += 1;
        if (t.turn.w.abs() - 1.0).abs() > 1e-4 {
            turns += 1;
        }
        let Some(f) = &t.tile.field else {
            no_field += 1;
            continue;
        };
        *flags.entry(f.flags).or_default() += 1;
        *sizes.entry((f.width, f.depth)).or_default() += 1;
        *slots.entry(f.layers.len()).or_default() += 1;
        if f.holes.is_some() {
            holed += 1;
        }
    }
    println!(
        "{} tiles ({} problems), {no_field} without a field",
        tiles.len(),
        problems.len()
    );
    println!("flags: {flags:?}");
    println!("sizes (width, depth): {sizes:?}");
    println!("layer slots: {slots:?}");
    println!("tiles with holes: {holed}; turned tiles: {turns}; scales: {scales:?}");
    // Height seams: tiles whose origins are 12.6 units (126 m) apart along x
    // or z; compare A's last column/row with B's first, in metres.
    let (mut pairs, mut n, mut sum, mut max) = (0usize, 0usize, 0f64, 0f32);
    let mut within_1cm = 0usize;
    for a in &tiles {
        let Some(fa) = &a.tile.field else { continue };
        for b in &tiles {
            let Some(fb) = &b.tile.field else { continue };
            let d = [
                b.position[0] - a.position[0],
                b.position[1] - a.position[1],
                b.position[2] - a.position[2],
            ];
            let along_x = (d[0] - 126.0).abs() < 0.5 && d[2].abs() < 0.5;
            let along_z = (d[2] - 126.0).abs() < 0.5 && d[0].abs() < 0.5;
            if !(along_x || along_z) {
                continue;
            }
            pairs += 1;
            let count = if along_x {
                fa.depth.min(fb.depth)
            } else {
                fa.width.min(fb.width)
            };
            for k in 0..count {
                let (ha, hb) = if along_x {
                    (fa.height(fa.width - 1, k), fb.height(0, k))
                } else {
                    (fa.height(k, fa.depth - 1), fb.height(k, 0))
                };
                // World heights: tile origin y plus the field height.
                let wa = a.position[1] + ha * 10.0;
                let wb = b.position[1] + hb * 10.0;
                let diff = (wa - wb).abs();
                n += 1;
                sum += f64::from(diff);
                max = max.max(diff);
                if diff < 0.01 {
                    within_1cm += 1;
                }
            }
        }
    }
    println!(
        "height seams: {pairs} neighbouring pairs, {n} edge points: mean |dh| {:.4} m, max {:.3} m, within 1 cm {within_1cm}",
        sum / n.max(1) as f64,
        max
    );
}
