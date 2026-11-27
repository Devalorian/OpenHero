//! Assembles an area from the install, as the viewer does, and reports it:
//! `area_check <area id>` (install from OPENHERO_GAME_DIR). No drawing.
fn main() {
    let id = std::env::args().nth(1).expect("an area id");
    let root = tor_vfs::Install::find().expect("set OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(&root).expect("install");
    let (area, placed, problems) = viewer::model::area_models(&install, &id).expect("area");
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    let mut verts = 0;
    for p in &placed {
        for m in &p.model.meshes {
            verts += m.vertices.len();
            for v in &m.vertices {
                for k in 0..3 {
                    let x = p.position[k] + v.position[k] * 10.0 * p.scale[k];
                    lo[k] = lo[k].min(x);
                    hi[k] = hi[k].max(x);
                }
            }
        }
    }
    println!(
        "{}: {} models placed, {verts} vertices, {} problems",
        area.name,
        placed.len(),
        problems.len()
    );
    println!(
        "extent in metres: x {:.1}..{:.1}, y {:.1}..{:.1}, z {:.1}..{:.1}",
        lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]
    );
    for p in problems.iter().take(5) {
        println!("  {p}");
    }
}
