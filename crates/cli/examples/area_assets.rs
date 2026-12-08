//! Lists an area's assets (area.dat section 1) whose path holds a filter,
//! with how many room instances place each, and the first instance's
//! properties.
//!
//! cargo run --release -p cli --example area_assets -- <area id> <filter> [limit]

use fmt_swtor::area::{Prop, read_area, read_room};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (id, filter) = (&args[0], args[1].to_ascii_lowercase());
    let limit: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(12);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let dir = format!("/resources/world/areas/{id}");
    let area = read_area(&install.read(&format!("{dir}/area.dat")).unwrap().unwrap()).unwrap();
    let wanted: Vec<&(u64, String)> = area
        .assets
        .iter()
        .filter(|(_, p)| p.to_ascii_lowercase().contains(&filter))
        .collect();
    println!("{} assets match", wanted.len());
    for (aid, path) in wanted.iter().take(limit) {
        let exists = install.read(&path.replace('\\', "/")).is_some();
        println!("  {aid:016x} {path} (file in archives: {exists})");
    }
    // The first room instance placing a matching asset.
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{dir}/{room}.dat")) else {
            continue;
        };
        let Ok(instances) = read_room(&bytes) else {
            continue;
        };
        if let Some(inst) = instances
            .iter()
            .find(|i| wanted.iter().any(|(a, _)| *a == i.asset))
        {
            println!("first placed in {room}: instance {:x}", inst.id);
            for (p, v) in &inst.props {
                match v {
                    Prop::Blob(b) => println!("    {p:08x} blob {} bytes", b.len()),
                    Prop::Word(w) => println!("    {p:08x} = {:.4}", f32::from_le_bytes(*w)),
                    other => println!("    {p:08x} {other:?}"),
                }
            }
            break;
        }
    }
}
