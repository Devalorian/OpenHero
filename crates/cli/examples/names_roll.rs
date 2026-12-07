//! Rolls names from a `randomnamegenerator_…` record (by id), as SWTOR's
//! creator does for its name dice.
//!
//! cargo run --release -p cli --example names_roll -- <generator id> [count]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let id: u64 = a[0].parse().expect("id");
    let count: u64 = a.get(1).and_then(|c| c.parse().ok()).unwrap_or(10);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let (name, fields) = catalog.fields_and_name_by_id(&install, id).expect("record");
    let g = swtor_world::names::Generator::read(&fields);
    println!(
        "{name}: {} fragments, {} beginnings, {}..{} (about {})",
        g.fragments.len(),
        g.beginnings.len(),
        g.min,
        g.max,
        g.average
    );
    let names: Vec<String> = (1..=count)
        .filter_map(|i| g.name(i * 0x2545_f491))
        .collect();
    println!("{}", names.join(", "));
}
