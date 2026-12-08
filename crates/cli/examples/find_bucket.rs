//! Which `/resources/systemgenerated/buckets/<n>.bkt` holds a named game
//! object, for readers that fetch one object without building a catalog.
//!
//! cargo run --release -p cli --example find_bucket -- <object name>

fn main() {
    let name = std::env::args().nth(1).expect("usage: find_bucket <name>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    for n in 0..2000 {
        let path = format!("/resources/systemgenerated/buckets/{n}.bkt");
        let Some(Ok(bytes)) = install.read(&path) else {
            continue;
        };
        let Ok(nodes) = fmt_swtor::gom::bucket::read(&bytes) else {
            continue;
        };
        if nodes.iter().any(|node| node.name == name) {
            println!("{name}: {path}");
        }
    }
}
