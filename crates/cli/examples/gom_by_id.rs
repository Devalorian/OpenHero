//! Names the game object with an id, and tries install paths for a file.
//!
//! cargo run --release -p cli --example gom_by_id -- <id> [path ...]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let source = swtor_world::catalog::InstallSource { catalog: &catalog, install: &install };
    use swtor_world::catalog::PrototypeSource;
    if let Ok(id) = a[0].parse::<u64>() {
        match source.fields_and_name_by_id(id) {
            Ok((name, fields)) => println!("{id}: {name} ({} fields)", fields.fields.len()),
            Err(e) => println!("{id}: {e}"),
        }
    }
    for p in &a[1..] {
        match install.read(p) {
            Some(Ok(b)) => println!("{p}: {} bytes", b.len()),
            _ => println!("{p}: not found"),
        }
    }
}
