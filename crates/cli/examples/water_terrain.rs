//! Checks that water bodies sit where the terrain says water should be:
//! the terrain under a surface triangle's centre should lie below the water,
//! and at the polygon's outline (the shore) near or above it.
//!
//! cargo run --release -p cli --example water_terrain -- <area id>

use swtor_world::terrain::PlacedTile;

/// Terrain height (metres) under world (x, z): the highest tile there.
fn terrain_at(tiles: &[PlacedTile], x: f32, z: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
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
        let (fx, fz) = (gx - x0 as f32, gz - z0 as f32);
        let h = f.height(x0, z0) * (1.0 - fx) * (1.0 - fz)
            + f.height(x0 + 1, z0) * fx * (1.0 - fz)
            + f.height(x0, z0 + 1) * (1.0 - fx) * fz
            + f.height(x0 + 1, z0 + 1) * fx * fz;
        let y = t.position[1] + h * 10.0;
        best = Some(best.map_or(y, |b: f32| b.max(y)));
    }
    best
}

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: water_terrain <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, &id).expect("area");
    let (_, tiles, _) = swtor_world::terrain::area_tiles_from(&parsed).expect("tiles");
    let (bodies, problems) = swtor_world::water::area_water(&parsed);
    println!(
        "{} water bodies, {} problems {:?}",
        bodies.len(),
        problems.len(),
        problems
    );
    let (mut wet_all, mut tris_all, mut shore_all, mut pts_all) = (0, 0, 0, 0);
    for b in &bodies {
        let pts = b.world_points();
        let y = pts.first().map_or(0.0, |p| p.y);
        let (mut wet, mut tris, mut shore, mut over) = (0, 0, 0, 0);
        for t in b.surface.indices.as_chunks::<3>().0 {
            let c = (pts[t[0] as usize] + pts[t[1] as usize] + pts[t[2] as usize]) * (1.0 / 3.0);
            if let Some(h) = terrain_at(&tiles, c.x, c.z) {
                tris += 1;
                if h < y {
                    wet += 1;
                }
            }
        }
        for p in &pts {
            if let Some(h) = terrain_at(&tiles, p.x, p.z) {
                over += 1;
                if h > y - 1.0 {
                    shore += 1;
                }
            }
        }
        let (lx, hx) = pts
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
        let (lz, hz) = pts
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.z), b.max(p.z)));
        println!(
            "  {:<22} {:x}: y {:7.2} m, {:3} pts, {:5.0} x {:5.0} m; centres over terrain below water {wet}/{tris}; outline points with terrain above y-1 m {shore}/{over}",
            b.room,
            b.instance,
            y,
            pts.len(),
            hx - lx,
            hz - lz
        );
        wet_all += wet;
        tris_all += tris;
        shore_all += shore;
        pts_all += over;
    }
    println!("total: centres below water {wet_all}/{tris_all}; shore points {shore_all}/{pts_all}");
}
