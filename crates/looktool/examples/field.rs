//! What a game object with one id holds. An appearance slot names colours by
//! id (`skincolor 1275746`), and nothing in the art indexes answers for them,
//! so this prints the record's own name and fields.
//!
//! `cargo run --release -p looktool --example field -- <id> [more]\n` (with
//! `OPENHERO_GAME_DIR` set).

use std::path::Path;

use swtor_world::catalog::PrototypeCatalog;
use tor_vfs::Install;

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR").expect("set OPENHERO_GAME_DIR");
    let install = Install::open(Path::new(&root)).expect("the install opens");
    let ids: Vec<u64> = std::env::args()
        .skip(1)
        .filter_map(|arg| arg.trim().parse().ok())
        .collect();
    if ids.is_empty() {
        eprintln!("usage: field <id> [more]");
        return;
    }
    let catalog = PrototypeCatalog::new(&install);
    for id in ids {
        match catalog.fields_and_name_by_id(&install, id) {
            Ok((name, fields)) => {
                println!("{id}\n  {name} (class {})", fields.class);
                let sketch = fmt_swtor::gom::fields::sketch(&fields.fields);
                for line in sketch.lines() {
                    println!("  {line}");
                }
            }
            Err(e) => println!("{id}: {e}"),
        }
    }
}
