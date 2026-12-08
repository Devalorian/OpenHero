//! Counts terrain spikes: mesh samples that stand far above or below every
//! one of their grid neighbours. Prints the worst tiles and, for one tile,
//! the spike samples with their neighbours, to see what a spike is.
//!
//! cargo run --release -p cli --example terrain_spikes -- <area id> [threshold m]

use std::collections::HashMap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = &args[0];
    let threshold: f32 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(3.0);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (_, tiles, _) = swtor_world::terrain::area_tiles(&install, id).expect("tiles");
    let mut report = vec![];
    let (mut total, mut spikes_all) = (0usize, 0usize);
    for (t, placed) in tiles.iter().enumerate() {
        let tile = &placed.tile;
        let grid: HashMap<(u16, u16), f32> = tile
            .samples
            .iter()
            .map(|s| ((s.i, s.j), s.height))
            .collect();
        let mut spikes = vec![];
        for s in &tile.samples {
            let near: Vec<f32> = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                .iter()
                .filter_map(|(di, dj)| {
                    let (i, j) = (s.i as i32 + di, s.j as i32 + dj);
                    (i >= 0 && j >= 0)
                        .then(|| grid.get(&(i as u16, j as u16)))
                        .flatten()
                        .copied()
                })
                .collect();
            if near.len() < 2 {
                continue;
            }
            // Metres: heights are in 10 m units.
            let off = near
                .iter()
                .map(|h| (s.height - h) * 10.0)
                .fold(f32::MAX, |m, d| if d.abs() < m.abs() { d } else { m });
            if off.abs() > threshold {
                spikes.push((s.i, s.j, s.height, off, near));
            }
        }
        total += tile.samples.len();
        spikes_all += spikes.len();
        report.push((
            spikes.len(),
            t,
            placed.room.clone(),
            tile.samples.len(),
            spikes,
        ));
    }
    // The same count over the front heightfield, and its layer table.
    let (mut field_spikes, mut fields, mut field_points, mut tables) =
        (0usize, 0usize, 0usize, 0usize);
    let mut worst: Vec<(usize, usize)> = vec![];
    for (t, placed) in tiles.iter().enumerate() {
        let Some(f) = &placed.tile.field else {
            continue;
        };
        fields += 1;
        if f.used_layers().count() == placed.tile.layers {
            tables += 1;
        }
        let mut n = 0;
        for y in 1..f.depth - 1 {
            for x in 1..f.width - 1 {
                if !f.is_solid(x, y) {
                    continue;
                }
                field_points += 1;
                let c = f.height(x, y);
                let near = [
                    f.height(x - 1, y),
                    f.height(x + 1, y),
                    f.height(x, y - 1),
                    f.height(x, y + 1),
                ];
                if near.iter().all(|v| (c - v).abs() * 10.0 > threshold) {
                    n += 1;
                }
            }
        }
        field_spikes += n;
        worst.push((n, t));
    }
    worst.sort_by_key(|a| std::cmp::Reverse(a.0));
    println!(
        "front heightfield: {fields} of {} tiles read; {field_points} inner points, {field_spikes} spikes; \
         layer table matches the mesh's layer count in {tables}; worst tiles {:?}",
        tiles.len(),
        &worst[..worst.len().min(6)]
    );
    report.sort_by_key(|a| std::cmp::Reverse(a.0));
    println!(
        "{} tiles, {total} samples, {spikes_all} spikes (> {threshold} m from every neighbour); tiles with any: {}",
        tiles.len(),
        report.iter().filter(|r| r.0 > 0).count()
    );
    for (n, t, room, samples, _) in report.iter().take(12) {
        println!("  tile {t:3} in {room:<32} {n:4} spikes of {samples} samples");
    }
    if let Some((_, t, _, _, spikes)) = report.first() {
        println!(
            "tile {t}: first spikes (i, j, height units, metres off the nearest neighbour, neighbours):"
        );
        for s in spikes.iter().take(10) {
            println!("  {:?}", s);
        }
    }
}
