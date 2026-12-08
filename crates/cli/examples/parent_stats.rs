//! How many of an area's placed instances name a parent instance
//! (`fmt_swtor::area::PARENT`), what the parents are, and whether the
//! parent is in the same room, another room, or nowhere.
//!
//! cargo run --release -p cli --example parent_stats -- <area id> [filter]

use std::collections::{BTreeMap, HashMap};

fn ext(p: &str) -> String {
    p.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = &args[0];
    let filter = args.get(1).map(|f| f.to_ascii_lowercase());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, id).expect("area");
    let assets = parsed.area.asset_map();
    let mut where_: HashMap<u64, (&str, &fmt_swtor::area::Instance)> = HashMap::new();
    for (room, insts) in &parsed.rooms {
        if let Some(Ok(insts)) = insts {
            for i in insts {
                where_.insert(i.id, (room.as_str(), i));
            }
        }
    }
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let (mut total, mut with_parent) = (
        BTreeMap::<String, usize>::new(),
        BTreeMap::<String, usize>::new(),
    );
    let mut shown = 0;
    for (room, insts) in &parsed.rooms {
        let Some(Ok(insts)) = insts else { continue };
        for i in insts {
            let path = assets.get(&i.asset).copied().unwrap_or("?");
            *total.entry(ext(path)).or_default() += 1;
            let Some(p) = i.parent().filter(|&p| p != 0) else {
                continue;
            };
            *with_parent.entry(ext(path)).or_default() += 1;
            let k = match where_.get(&p) {
                Some((r, pi)) => format!(
                    "{} parent .{}",
                    if *r == room.as_str() {
                        "same room"
                    } else {
                        "other room"
                    },
                    ext(assets.get(&pi.asset).copied().unwrap_or("?"))
                ),
                None => "parent missing".into(),
            };
            *kinds.entry(format!("{} -> {k}", ext(path))).or_default() += 1;
            if filter
                .as_ref()
                .is_some_and(|f| path.to_ascii_lowercase().contains(f.as_str()))
                && shown < 8
            {
                shown += 1;
                let par = where_.get(&p).map(|(r, pi)| {
                    format!(
                        "{r} {} pos {:?} rot {:?} scale {:?}",
                        assets.get(&pi.asset).copied().unwrap_or("?"),
                        pi.position(),
                        pi.rotation(),
                        pi.scale()
                    )
                });
                println!(
                    "{room} {path}\n   pos {:?} rot {:?}\n   parent {par:?}",
                    i.position(),
                    i.rotation()
                );
            }
        }
    }
    println!("instances by type: {total:?}");
    println!("with a parent:     {with_parent:?}");
    for (k, n) in kinds {
        println!("  {n:6}  {k}");
    }
}
