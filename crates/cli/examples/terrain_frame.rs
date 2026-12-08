//! Which way a terrain tile sits on its instance position: from its corner
//! (OpenHero: grid point (0, 0) at the position) or centred (Jedipedia's
//! viewer and SWTOR IO Tools: x from -0.2 * ceil((w - 1) / 2) units). Every
//! creature spawner stands on the ground, so the right frame puts the
//! terrain right under most of them. Counts spawners within 0.5 m and 2 m of
//! the terrain in each frame, and the arrival point's height above it.
//!
//! cargo run --release -p cli --example terrain_frame -- <area id>

use swtor_world::spawners::{SpawnerKind, area_spawners};

/// Terrain height (metres) under world (x, z), bilinear in the cell, with
/// each tile's local origin shifted by `shift(w, d)` grid units.
fn height_at(
    tiles: &[swtor_world::terrain::PlacedTile],
    x: f32,
    z: f32,
    centred: bool,
) -> Option<f32> {
    let mut best: Option<f32> = None;
    for t in tiles {
        let Some(f) = &t.tile.field else { continue };
        let (ox, oz) = if centred {
            (
                -0.2 * ((f.width as f32 - 1.0) * 0.5).ceil(),
                -0.2 * ((f.depth as f32 - 1.0) * 0.5).ceil(),
            )
        } else {
            (0.0, 0.0)
        };
        // Local grid coordinates (tiles here are unturned, unit scale).
        let gx = ((x - t.position[0]) / 10.0 - ox) / 0.2;
        let gz = ((z - t.position[2]) / 10.0 - oz) / 0.2;
        if gx < 0.0 || gz < 0.0 || gx > (f.width - 1) as f32 || gz > (f.depth - 1) as f32 {
            continue;
        }
        let (x0, z0) = (
            (gx.floor() as usize).min(f.width - 2),
            (gz.floor() as usize).min(f.depth - 2),
        );
        let (fx, fz) = (gx - x0 as f32, gz - z0 as f32);
        let h = f.height(x0, z0) * (1.0 - fx) * (1.0 - fz)
            + f.height(x0 + 1, z0) * fx * (1.0 - fz)
            + f.height(x0, z0 + 1) * (1.0 - fx) * fz
            + f.height(x0 + 1, z0 + 1) * fx * fz;
        let y = t.position[1] + h * 10.0;
        // Several tiles can cover a point (rooms overlap); take the one
        // nearest the probe height later, so keep them all: here the max.
        best = Some(best.map_or(y, |b: f32| b.max(y)));
    }
    best
}

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: terrain_frame <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (area, tiles, _) = swtor_world::terrain::area_tiles(&install, &id).expect("tiles");
    let spawners = area_spawners(&install, &id).expect("spawners");
    for centred in [false, true] {
        let (mut n, mut near, mut close) = (0, 0, 0);
        for s in spawners.iter().filter(|s| s.kind == SpawnerKind::Creature) {
            let [x, y, z] = s.position;
            let Some(ty) = height_at(&tiles, x, z, centred) else {
                continue;
            };
            n += 1;
            let d = (y - ty).abs();
            if d < 0.5 {
                close += 1;
            }
            if d < 2.0 {
                near += 1;
            }
        }
        let arrival = area.arrival().and_then(|p| p.points.first()).and_then(|p| {
            let (x, y, z) = (
                p.position[0] * 10.0,
                p.position[1] * 10.0,
                p.position[2] * 10.0,
            );
            height_at(&tiles, x, z, centred).map(|ty| y - ty)
        });
        println!(
            "{}: {n} creature spawners over terrain; within 0.5 m: {close}, within 2 m: {near}; arrival is {:?} m above the terrain",
            if centred {
                "centred frame"
            } else {
                "corner frame "
            },
            arrival
        );
    }
}
