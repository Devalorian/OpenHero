//! How many options our character creator model offers each part, for a
//! body type and species: to compare with SWTOR's own `pcs.` records.
//!
//! cargo run --release -p cli --example creator_counts -- <body code> <species label>

use swtor_world::creator::{Catalog, PARTS, SPECIES};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (body, species) = (a[0].as_str(), a[1].as_str());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (catalog, problems) = Catalog::read(&install);
    for p in problems {
        eprintln!("{p}");
    }
    let s = SPECIES
        .iter()
        .find(|s| s.label == species)
        .expect("species");
    for part in PARTS {
        let (options, own) = catalog.options(part, body, s);
        println!(
            "{:<12} {:>4} options{}",
            part.label(),
            options.len(),
            if own { "" } else { " (shared)" }
        );
    }
}
