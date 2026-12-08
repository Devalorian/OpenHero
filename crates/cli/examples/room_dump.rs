//! Every object in one room of an area given by its folder (for areas
//! outside `world/areas`, such as the front end's
//! `world/livecontent/systemgenerated/3758002374`): name, asset, place.
//!
//! cargo run --release -p cli --example room_dump -- <area folder> <room>

use fmt_swtor::area::{Prop, read_area, read_room};

const INSTANCE_NAME: u32 = 0x3980_1eba;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (base, room) = (a[0].trim_end_matches('/'), &a[1]);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let area = read_area(
        &install
            .read(&format!("{base}/area.dat"))
            .expect("area")
            .expect("read"),
    )
    .expect("area.dat");
    let assets = area.asset_map();
    let instances = read_room(
        &install
            .read(&format!("{base}/{room}.dat"))
            .expect("room")
            .expect("read"),
    )
    .expect("room");
    println!("{room}: {} objects", instances.len());
    for inst in &instances {
        let name = inst.props.iter().find_map(|(p, v)| match v {
            Prop::Str(s) if *p == INSTANCE_NAME => Some(s.clone()),
            _ => None,
        });
        println!(
            "{:#x} {:?} {} at {:?} rot {:?} scale {:?} parent {:x?}",
            inst.id,
            name.unwrap_or_default(),
            assets.get(&inst.asset).copied().unwrap_or("?"),
            inst.position(),
            inst.rotation(),
            inst.scale(),
            inst.parent()
        );
        if std::env::var("ROOM_PROPS").is_ok() {
            for (p, v) in &inst.props {
                println!("    {p:#010x} = {v:?}");
            }
        }
    }
}
