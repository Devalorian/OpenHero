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
    if std::env::var("AREA_ROTATIONS").is_ok() {
        for p in &placed {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for m in &p.model.meshes {
                for v in &m.vertices {
                    for k in 0..3 {
                        lo[k] = lo[k].min(v.position[k] * 10.0);
                        hi[k] = hi[k].max(v.position[k] * 10.0);
                    }
                }
            }
            println!(
                "ROT {:?} at {:?} model x {:.2}..{:.2} y {:.2}..{:.2} z {:.2}..{:.2} {}",
                p.rotation, p.position, lo[0], hi[0], lo[1], hi[1], lo[2], hi[2], p.path
            );
        }
    }
    // AREA_NEAR="x y z r" lists every placement whose origin is within r
    // metres of (x, y, z), with its model and the materials it names, to
    // find what draws a given spot of a screenshot.
    if let Ok(near) = std::env::var("AREA_NEAR") {
        let n: Vec<f32> = near
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if let [x, y, z, r] = n[..] {
            for p in &placed {
                let d = ((p.position[0] - x).powi(2)
                    + (p.position[1] - y).powi(2)
                    + (p.position[2] - z).powi(2))
                .sqrt();
                if d <= r {
                    println!(
                        "NEAR {d:5.1} m at {:.1?} {} materials {:?}",
                        p.position, p.path, p.model.materials
                    );
                }
            }
        }
    }
    if std::env::var("AREA_SPAWNERS").is_ok() {
        let spawners = viewer::model::area_spawners(&install, &id).expect("spawners");
        let catalog = viewer::talk::PrototypeCatalog::new(&install);
        println!("{} spawners", spawners.len());
        for s in &spawners {
            let talk = catalog
                .conversation_for_spawner(&install, s)
                .map(|(name, c)| format!("{name} ({} nodes)", c.nodes.len()))
                .unwrap_or_else(|e| match e.strip_prefix("dynamic conversation: ") {
                    Some(detail) => format!("dynamic: {detail}"),
                    None => format!("none: {e}"),
                });
            let slot = s
                .encounter
                .as_ref()
                .map(|e| format!(" slot {} of {}", e.slot, e.fqn))
                .unwrap_or_default();
            let forward = viewer::model::bevy_turn(s.rotation) * bevy::math::Vec3::Z;
            let yaw = forward.x.atan2(forward.z).to_degrees();
            println!(
                "  {:?} {} at ({:.1}, {:.1}, {:.1}) yaw {yaw:.1} deg{slot} -> {talk}",
                s.kind, s.name, s.position[0], s.position[1], s.position[2]
            );
        }
    }
    for p in problems.iter().take(5) {
        println!("  {p}");
    }
}
