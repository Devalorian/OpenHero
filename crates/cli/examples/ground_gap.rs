//! For every placed model whose path holds a filter (`tree`, `path`, ...):
//! how far its origin sits above (+) or below (-) the terrain under it,
//! following parent chains. Prints a histogram and the worst cases, to find
//! models that float or sink.
//!
//! cargo run --release -p cli --example ground_gap -- <area id> <filter>

use std::collections::{BTreeMap, HashMap};
use swtor_world::terrain::PlacedTile;

fn terrain_at(tiles: &[PlacedTile], x: f32, z: f32) -> Vec<f32> {
    let mut out = Vec::new();
    for t in tiles {
        let Some(f) = &t.tile.field else { continue };
        let (cx, cy) = t.grid_centre();
        let gx = (x - t.position[0]) / 10.0 / 0.2 + cx;
        let gz = (z - t.position[2]) / 10.0 / 0.2 + cy;
        if gx < 0.0 || gz < 0.0 || gx > (f.width - 1) as f32 || gz > (f.depth - 1) as f32 {
            continue;
        }
        let (x0, z0) = (
            (gx.floor() as usize).min(f.width - 2),
            (gz.floor() as usize).min(f.depth - 2),
        );
        if !f.is_solid(x0, z0) {
            continue;
        }
        let (fx, fz) = (gx - x0 as f32, gz - z0 as f32);
        let h = f.height(x0, z0) * (1.0 - fx) * (1.0 - fz)
            + f.height(x0 + 1, z0) * fx * (1.0 - fz)
            + f.height(x0, z0 + 1) * (1.0 - fx) * fz
            + f.height(x0 + 1, z0 + 1) * fx * fz;
        out.push(t.position[1] + h * 10.0);
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (id, filter) = (&args[0], args[1].to_ascii_lowercase());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, id).expect("area");
    let (_, tiles, _) = swtor_world::terrain::area_tiles_from(&parsed).expect("tiles");
    let assets = parsed.area.asset_map();
    let objects: HashMap<u64, &fmt_swtor::area::Instance> = parsed
        .rooms
        .iter()
        .filter_map(|(_, i)| i.as_ref().and_then(|r| r.as_ref().ok()))
        .flatten()
        .map(|i| (i.id, i))
        .collect();
    let mut hist: BTreeMap<i32, usize> = BTreeMap::new();
    let mut worst: Vec<(f32, String)> = Vec::new();
    let mut multi = 0;
    for (room, insts) in &parsed.rooms {
        let Some(Ok(insts)) = insts else { continue };
        for i in insts {
            let Some(path) = assets.get(&i.asset) else {
                continue;
            };
            let lower = path.to_ascii_lowercase();
            if !lower.ends_with(".gr2") || !lower.contains(&filter) {
                continue;
            }
            let (at, _, _) = swtor_world::spawners::world_placement(&objects, i);
            let p = at * 10.0;
            let hs = terrain_at(&tiles, p.x, p.z);
            if hs.is_empty() {
                continue;
            }
            if hs.len() > 1
                && (hs.iter().cloned().fold(f32::MIN, f32::max)
                    - hs.iter().cloned().fold(f32::MAX, f32::min))
                    > 0.5
            {
                multi += 1;
            }
            // The nearest terrain surface to the model's origin.
            let gap = hs
                .iter()
                .map(|h| p.y - h)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap();
            let bucket = if gap.abs() < 0.5 {
                0
            } else {
                (gap / 2.0).round() as i32 * 2
            };
            *hist.entry(bucket.clamp(-20, 20)).or_default() += 1;
            worst.push((
                gap,
                format!(
                    "{room} {path} at ({:.1}, {:.1}, {:.1}) parent {:?}",
                    p.x,
                    p.y,
                    p.z,
                    i.parent()
                ),
            ));
        }
    }
    println!("gap (m, origin above nearest terrain) -> count: {hist:?}");
    println!("points under which tiles disagree by > 0.5 m: {multi}");
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (g, w) in worst.iter().take(8) {
        println!("  {g:+7.2} m  {w}");
    }
}
