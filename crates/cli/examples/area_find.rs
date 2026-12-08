//! Every instance in an area whose asset path contains a filter, with its
//! id, parent chain (asset of each parent) and raw position: to find a
//! placed object that the spawner walk skips (a parented placeable).
//!
//! cargo run --release -p cli --example area_find -- <area id> <filter>

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (id, filter) = (&a[0], a[1].to_ascii_lowercase());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, id).expect("area");
    let assets = parsed.area.asset_map();
    for (room, instances) in &parsed.rooms {
        let Some(Ok(instances)) = instances else {
            continue;
        };
        let objects: std::collections::HashMap<u64, &fmt_swtor::area::Instance> =
            instances.iter().map(|i| (i.id, i)).collect();
        for inst in instances.iter() {
            let path = assets.get(&inst.asset).copied().unwrap_or("?");
            if !path.to_ascii_lowercase().contains(&filter) {
                continue;
            }
            let mut chain = vec![];
            let mut next = inst.parent();
            while let Some(p) = next.filter(|p| *p != 0) {
                let Some(o) = objects.get(&p) else {
                    chain.push(format!("{p:#x}(missing)"));
                    break;
                };
                chain.push(format!(
                    "{p:#x} {} at {:?} rot {:?} scale {:?}",
                    assets.get(&o.asset).copied().unwrap_or("?"),
                    o.position(),
                    o.rotation(),
                    o.scale()
                ));
                next = o.parent();
            }
            println!(
                "{room}: {:#x} {path} at {:?} rot {:?}\n    parents: {chain:?}",
                inst.id,
                inst.position(),
                inst.rotation()
            );
        }
    }
}
