//! SWTOR's creator sliders for one `pcs.` record (by id): its body types,
//! heads, each slider's options and name, and the look of the first choice
//! on each.
//!
//! cargo run --release -p cli --example pcs_dump -- <pcs record id>

use swtor_world::pcs::{Draft, Sliders};

fn main() {
    let id: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .expect("usage: pcs_dump <id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let (name, fields) = catalog.fields_and_name_by_id(&install, id).expect("record");
    let s = Sliders::read(&fields);
    let mut names = std::collections::HashMap::new();
    if let Some(Ok(bytes)) = install.read(&fmt_swtor::stb::path("en-us", "pcs"))
        && let Ok(entries) = fmt_swtor::stb::read(&bytes)
    {
        for e in entries {
            names.insert(e.id, e.text.to_string());
        }
    }
    println!("{name}: {} options", s.options.len());
    for b in &s.bodies {
        println!(
            "  body {} heads {} weight {}",
            b.code,
            b.heads.len(),
            b.weight
        );
    }
    let draft = Draft::new(s.clone());
    for sl in draft.sliders() {
        let label = s
            .names
            .get(&sl.slot)
            .and_then(|i| names.get(i))
            .cloned()
            .unwrap_or_default();
        println!(
            "  slider {:<10} {:<24} {} choices",
            sl.slot, label, sl.count
        );
    }
    print!("{}", draft.record(&[]).write());
}
