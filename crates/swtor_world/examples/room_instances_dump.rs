//! Every instance one room of an area places: its asset path, position,
//! rotation, scale and parent. Usage: room_instances_dump <area id> <room>...
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = &args[0];
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    if id == "--near" {
        // --near <area id> <x> <y> <z> <metres>: the room models placed
        // within that distance, with their materials.
        let at: Vec<f32> = args[2..5]
            .iter()
            .map(|a| a.parse().expect("number"))
            .collect();
        let reach: f32 = args[5].parse().expect("metres");
        let (_, placed, _) = swtor_world::areas::area_models(&install, &args[1]).expect("area");
        for p in placed {
            let d = (0..3)
                .map(|k| (p.position[k] - at[k]).powi(2))
                .sum::<f32>()
                .sqrt();
            if d <= reach {
                println!(
                    "{d:6.2} m {} {} at {:?} scale {:?} materials {:?}",
                    p.room, p.path, p.position, p.scale, p.model.materials
                );
            }
        }
        return;
    }
    if id == "--materials" {
        // --materials <area id>: every material the room models use, with
        // its shader, alpha mode and how many placements use it.
        let (_, placed, _) = swtor_world::areas::area_models(&install, &args[1]).expect("area");
        let mut seen: std::collections::BTreeMap<String, (usize, String)> = Default::default();
        for p in &placed {
            for name in &p.model.materials {
                let e = seen.entry(name.clone()).or_insert((0, p.path.clone()));
                e.0 += 1;
            }
        }
        for (name, (count, first)) in seen {
            let path = format!("/resources/art/shaders/materials/{name}.mat");
            let text = install
                .read(&path)
                .and_then(|r| r.ok())
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default();
            let tag = |t: &str| {
                text.split(&format!("<{t}>"))
                    .nth(1)
                    .and_then(|x| x.split('<').next())
                    .unwrap_or("-")
                    .to_string()
            };
            println!(
                "{name:50} {:16} {:8} {count:4} {first}",
                tag("Derived"),
                tag("AlphaMode")
            );
        }
        return;
    }
    if id == "--file" {
        // --file <install path> <out>: copies one file out of the install.
        let bytes = install
            .read(&args[1])
            .expect("not in the install")
            .expect("read");
        std::fs::write(&args[2], &bytes[..]).expect("write");
        return;
    }
    if id == "--model" {
        let model = swtor_world::areas::read_model(&install, &args[1]).expect("model");
        for m in &model.meshes {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for v in &m.vertices {
                for k in 0..3 {
                    lo[k] = lo[k].min(v.position[k] * 10.0);
                    hi[k] = hi[k].max(v.position[k] * 10.0);
                }
            }
            println!(
                "mesh {} verts {} size {} box {lo:?}..{hi:?}",
                m.name,
                m.vertices.len(),
                m.vertex_size
            );
        }
        for name in &model.materials {
            println!("material {name}");
            let path = format!("/resources/art/shaders/materials/{name}.mat");
            if let Some(Ok(bytes)) = install.read(&path) {
                println!("{}", String::from_utf8_lossy(&bytes));
            } else {
                println!("  (no {path})");
            }
        }
        return;
    }
    let base = format!("/resources/world/areas/{id}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .expect("area")
        .expect("area");
    let area = fmt_swtor::area::read_area(&bytes).expect("area");
    for room in &args[1..] {
        let bytes = install
            .read(&format!("{base}/{room}.dat"))
            .expect("room")
            .expect("room");
        let instances = fmt_swtor::area::read_room(&bytes).expect("room");
        println!("{room}: {} instance(s)", instances.len());
        for i in &instances {
            println!(
                "  {:016x} {} at {:?} rot {:?} scale {:?} parent {:?}",
                i.id,
                area.asset(i.asset).unwrap_or("?"),
                i.position(),
                i.rotation(),
                i.scale(),
                i.parent()
            );
        }
    }
}
