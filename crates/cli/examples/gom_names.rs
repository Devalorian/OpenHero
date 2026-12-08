//! Game-object names holding a filter (any part of the name).
//!
//! cargo run --release -p cli --example gom_names -- <filter>

fn main() {
    let filter = std::env::args()
        .nth(1)
        .expect("usage: gom_names <filter>")
        .to_ascii_lowercase();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let mut names: Vec<String> = catalog
        .names_starting_with("")
        .into_iter()
        .filter(|n| n.to_ascii_lowercase().contains(&filter))
        .collect();
    names.sort();
    for n in names.iter().take(60) {
        println!("{n}");
    }
    println!("({} names)", names.len());
}
