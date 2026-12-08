//! Which way round a tile's weights are stored: rock layers should follow
//! slope, so this correlates the summed weight of rock/mountain layers with
//! the heightfield's slope, reading the weights row by row and column by
//! column. The higher correlation is the order the game wrote.
//!
//! cargo run --release -p cli --example terrain_weights_order -- <area id>

fn corr(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    sab / (saa.sqrt() * sbb.sqrt()).max(1e-9)
}

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: terrain_weights_order <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let palette = swtor_world::terrain::area_terrain_materials(&install, &id);
    let rocky: Vec<u8> = palette
        .iter()
        .filter(|m| {
            m.name.contains("rock") || m.name.contains("mountain") || m.name.contains("boulder")
        })
        .map(|m| m.id as u8)
        .collect();
    let (_, tiles, _) = swtor_world::terrain::area_tiles(&install, &id).expect("tiles");
    let (mut slope, mut row_major, mut col_major) = (vec![], vec![], vec![]);
    for t in &tiles {
        let Some(f) = &t.tile.field else { continue };
        let slots = f.layers.len();
        let rock_slots: Vec<usize> = f
            .used_layers()
            .filter(|(_, lid)| rocky.contains(lid))
            .map(|(k, _)| k)
            .collect();
        if rock_slots.is_empty() {
            continue;
        }
        let (gw, gd) = (f.weight_width(), f.weight_depth());
        for y in 1..f.depth - 1 {
            for x in 1..f.width - 1 {
                let dx = (f.height(x + 1, y) - f.height(x - 1, y)) / 0.4;
                let dy = (f.height(x, y + 1) - f.height(x, y - 1)) / 0.4;
                slope.push((dx * dx + dy * dy).sqrt());
                let (wx, wy) = (2 * x, 2 * y);
                let rock = |p: usize| {
                    rock_slots
                        .iter()
                        .map(|k| f32::from(f.weights[p * slots + k]))
                        .sum::<f32>()
                };
                row_major.push(rock(wy * gw + wx));
                col_major.push(rock(wx * gd + wy));
            }
        }
    }
    // Seams: tiles 12.6 units (126 m) apart along x share an edge. Compare
    // the dominant material id along A's high-x edge with B's low-x edge, in
    // each storage order.
    let dominant = |f: &fmt_swtor::hms::Field, x: usize, y: usize, col: bool| -> Option<u8> {
        let (gw, gd) = (f.weight_width(), f.weight_depth());
        let p = if col { x * gd + y } else { y * gw + x };
        let slots = f.layers.len();
        (0..slots)
            .filter(|k| f.layers[*k] != 255)
            .max_by_key(|k| f.weights[p * slots + k])
            .map(|k| f.layers[k])
    };
    let mut seam = [(0usize, 0usize); 2];
    for a in &tiles {
        let Some(fa) = &a.tile.field else { continue };
        for b in &tiles {
            let Some(fb) = &b.tile.field else { continue };
            let d = [
                b.position[0] - a.position[0],
                b.position[1] - a.position[1],
                b.position[2] - a.position[2],
            ];
            if (d[0] - 126.0).abs() > 0.5 || d[2].abs() > 0.5 || fa.depth != fb.depth {
                continue;
            }
            for (o, col) in [false, true].into_iter().enumerate() {
                for y in 0..fa.weight_depth() {
                    if let (Some(ma), Some(mb)) = (
                        dominant(fa, fa.weight_width() - 1, y, col),
                        dominant(fb, 0, y, col),
                    ) {
                        seam[o].1 += 1;
                        if ma == mb {
                            seam[o].0 += 1;
                        }
                    }
                }
            }
        }
    }
    println!(
        "seams along x: dominant material matches across the edge: row by row {}/{}, column by column {}/{}",
        seam[0].0, seam[0].1, seam[1].0, seam[1].1
    );
    println!(
        "{} points; corr(slope, rock weight): row by row {:.3}, column by column {:.3}",
        slope.len(),
        corr(&slope, &row_major),
        corr(&slope, &col_major)
    );
}
