//! Prints every property of the room instances whose name or asset path
//! holds a filter:
//! to read what a spawner or trigger carries beyond its place.
//!
//! cargo run --release -p cli --example instance_props -- <area id> <filter>

use fmt_swtor::area::{Prop, read_area, read_room};

const INSTANCE_NAME: u32 = 0x3980_1eba;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (id, filter) = (&a[0], a[1].to_ascii_lowercase());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let dir = format!("/resources/world/areas/{id}");
    let area = read_area(&install.read(&format!("{dir}/area.dat")).unwrap().unwrap()).unwrap();
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{dir}/{room}.dat")) else {
            continue;
        };
        let Ok(instances) = read_room(&bytes) else {
            continue;
        };
        for inst in &instances {
            let name = inst.props.iter().find_map(|(p, v)| match v {
                Prop::Str(s) if *p == INSTANCE_NAME => Some(s.clone()),
                _ => None,
            });
            let asset = area
                .asset(inst.asset)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !name
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().contains(&filter))
                && !asset.contains(&filter)
            {
                continue;
            }
            println!(
                "== room {room}: {:?} asset {:?}",
                name,
                area.asset(inst.asset)
            );
            for (p, v) in &inst.props {
                let extra = match v {
                    Prop::Word(w) => format!("  (f32 {})", f32::from_le_bytes(*w)),
                    _ => String::new(),
                };
                println!("  {p:#010x} {v:?}{extra}");
            }
        }
    }
}
