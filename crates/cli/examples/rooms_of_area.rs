//! Finds an area's room files when its folder id is not known: every room
//! file in an archive whose objects use that area's assets (its `area.dat`
//! read by hash), with each room's named objects, stages, effects and models.
//!
//! cargo run --release -p cli --example rooms_of_area -- <area.dat hash> <archive file name>

use fmt_swtor::area::{Prop, read_area, read_room};

const INSTANCE_NAME: u32 = 0x3980_1eba;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let hash = u64::from_str_radix(&a[0], 16).expect("hash");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let area = read_area(&install.read_hash(hash).expect("area").expect("read")).expect("area.dat");
    let assets = area.asset_map();
    let bytes = tor_vfs::myp::map(&root.join("Assets").join(&a[1])).expect("archive");
    for e in tor_vfs::myp::entries(&bytes).expect("entries") {
        let Ok(head) = tor_vfs::myp::read_prefix(&bytes, &e, 24) else {
            continue;
        };
        if !head.starts_with(b"ROOM_DAT") {
            continue;
        }
        let Ok(data) = tor_vfs::myp::read(&bytes, &e) else {
            continue;
        };
        let Ok(instances) = read_room(&data) else {
            continue;
        };
        let ours = instances
            .iter()
            .filter(|i| assets.contains_key(&i.asset))
            .count();
        if ours * 2 < instances.len().max(1) {
            continue;
        }
        println!("== room file {:016x}: {} objects", e.hash, instances.len());
        for inst in &instances {
            let name = inst.props.iter().find_map(|(p, v)| match v {
                Prop::Str(s) if *p == INSTANCE_NAME => Some(s.clone()),
                _ => None,
            });
            let path = assets.get(&inst.asset).copied().unwrap_or("?");
            let lower = path.to_ascii_lowercase();
            let notable = lower.ends_with(".stg")
                || lower.ends_with(".prt")
                || lower.ends_with(".fxspec")
                || lower.contains("backdrop")
                || lower.contains("sky");
            if notable || name.as_deref().is_some_and(|n| !n.is_empty()) {
                println!(
                    "   {:?} {path} at {:?}",
                    name.unwrap_or_default(),
                    inst.position()
                );
            }
        }
    }
}
