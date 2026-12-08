//! Every head in the appearance index whose name holds a word: its id,
//! name, body types, races and how many variants (materials) it has.
//!
//! cargo run --release -p cli --example heads_named -- <word>

use swtor_world::creator::Catalog;

fn main() {
    let word = std::env::args()
        .nth(1)
        .expect("usage: heads_named <word>")
        .to_ascii_lowercase();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (catalog, _) = Catalog::read(&install);
    for a in catalog.parts[0]
        .iter()
        .filter(|a| a.name.to_ascii_lowercase().contains(&word))
    {
        println!(
            "{} {} bodies {:?} races {:?} variants {}",
            a.id,
            a.name,
            a.body_types,
            a.races,
            a.materials.len()
        );
    }
}
