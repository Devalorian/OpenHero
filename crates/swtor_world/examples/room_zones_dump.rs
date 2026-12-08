//! Every lit room of an area, with its bounds in metres, its light profile
//! and the colour cube it names.
//!
//! Usage: `room_zones_dump [<area id>]`. The default area is the Jedi
//! Knight's ship.
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let area = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "4611686051284476033".into());
    let zones = swtor_world::lighting::room_zones(&install, &area).expect("zones");
    let base = format!("/resources/world/areas/{area}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .expect("area")
        .expect("read");
    if std::env::args().any(|a| a == "--texts") {
        let section = fmt_swtor::area::section(&bytes, 3).expect("section");
        for text in fmt_swtor::area::texts(section) {
            println!("TEXT {}", text.replace('\n', " | "));
        }
        return;
    }
    if std::env::args().any(|a| a == "--cube") {
        let names: Vec<String> = zones
            .iter()
            .filter_map(|z| z.lighting.color_lookup_table.clone())
            .collect();
        for name in names.iter().take(2) {
            let path = swtor_world::lighting::art_texture(name);
            println!(
                "try {name} -> {path} found={}",
                install.read(&path).is_some()
            );
            let (n, rgba) = match swtor_world::lighting::color_cube(&install, name) {
                Ok(c) => c,
                Err(e) => {
                    println!("{e}");
                    continue;
                }
            };
            println!("CUBE {name} size {n}");
            let at = |r: u32, g: u32, b: u32| {
                let i = (((b * n + g) * n + r) * 4) as usize;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            };
            for v in [0, 4, 8, 12, 16, 20, 24, 28, 31] {
                println!("  grey {:3} -> {:?}", v * 255 / (n - 1), at(v, v, v));
            }
            let m = n - 1;
            println!(
                "  red {:?} green {:?} blue {:?} orange(31,16,0) {:?}",
                at(m, 0, 0),
                at(0, m, 0),
                at(0, 0, m),
                at(m, m / 2, 0)
            );
        }
        return;
    }
    if std::env::args().any(|a| a == "--lamps") {
        let lamps = swtor_world::lighting::lamps(&install, &area).expect("lamps");
        let mut ramps = std::collections::BTreeMap::new();
        for l in &lamps {
            println!(
                "LAMP {:<28} at [{:7.2} {:6.2} {:7.2}] range {:5.1} colour {:?} x{} profile {:?} falloff {:?}",
                l.room,
                l.position[0],
                l.position[1],
                l.position[2],
                l.range,
                l.colour,
                l.intensity,
                l.profile,
                l.falloff
            );
            if let Some(p) = &l.profile {
                *ramps.entry(p.clone()).or_insert(0) += 1;
            }
        }
        for (name, count) in ramps {
            let ramp = swtor_world::lighting::ramp(&install, &name);
            let show = match ramp {
                Ok(r) => format!(
                    "dark {:?} mid {:?} bright {:?}",
                    r.first(),
                    r.get(r.len() / 2),
                    r.last()
                ),
                Err(e) => e,
            };
            println!("RAMP {name} used by {count}: {show}");
        }
        return;
    }
    for z in &zones {
        let l = &z.lighting;
        println!(
            "{:<34} min [{:7.2} {:6.2} {:7.2}] max [{:7.2} {:6.2} {:7.2}] profile {} ({}) outdoor {} cube {:?} env {:?}",
            z.room,
            z.min[0],
            z.min[1],
            z.min[2],
            z.max[0],
            z.max[1],
            z.max[2],
            l.profile,
            l.model,
            l.outdoor,
            l.color_lookup_table,
            l.environment_map
        );
    }
}
