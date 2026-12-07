//! Every NPC appearance (`npp.` record) wearing a head whose name holds a
//! word: the record, its body type and the head with its variant. Shows
//! which heads NPCs of a species actually wear.
//!
//! cargo run --release -p cli --example npp_heads -- <word>

use std::collections::{BTreeMap, HashMap};

use swtor_world::creator::Catalog;

fn main() {
    let word = std::env::args()
        .nth(1)
        .expect("usage: npp_heads <word>")
        .to_ascii_lowercase();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (heads, _) = Catalog::read(&install);
    let wanted: HashMap<u32, String> = heads.parts[0]
        .iter()
        .filter(|a| a.name.to_ascii_lowercase().contains(&word))
        .map(|a| (a.id, a.name.clone()))
        .collect();
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let names = catalog.names_starting_with("npp.");
    let mut worn: BTreeMap<(String, String, Option<u32>), Vec<String>> = BTreeMap::new();
    for name in &names {
        let Ok(look) = swtor_world::appearance::appearance_for_record(&install, &catalog, name)
        else {
            continue;
        };
        for slot in look.slots.iter().filter(|s| s.slot == "head") {
            if let Some(head) = wanted.get(&slot.model) {
                worn.entry((look.body_type.clone(), head.clone(), slot.material))
                    .or_default()
                    .push(name.clone());
            }
        }
    }
    println!("{} npp records read", names.len());
    for ((body, head, material), who) in &worn {
        println!(
            "{body} {head} variant {material:?}: {} ({})",
            who.len(),
            who.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
        );
    }
}
