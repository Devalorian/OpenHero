//! Prints every field of each map page in `world.areas.<area id>.mapdata`,
//! to find what links a page to the trigger boxes that choose it.
//!
//! cargo run --release -p cli --example mapfields -- <area id>

use fmt_swtor::gom::fields::Value;

fn short(v: &Value) -> String {
    let s = match v {
        Value::Object(_) => "{object}".to_string(),
        Value::List(l) => format!("[list of {}]", l.len()),
        other => format!("{other:?}"),
    };
    s.chars().take(90).collect()
}

fn main() {
    let id: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .expect("usage: mapfields <area id>");
    let root = tor_vfs::Install::find().expect("no install; set OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    for (name, _, fields) in
        catalog.records_starting_with(&install, &format!("world.areas.{id}.mapdata"))
    {
        println!("== {name}");
        for f in &fields.fields {
            match &f.value {
                Value::List(items) => {
                    println!("  {:#018x} list of {}", f.id, items.len());
                    for (i, item) in items.iter().enumerate() {
                        if let Value::Object(sub) = item {
                            let line: Vec<String> = sub
                                .iter()
                                .map(|s| format!("{:#x}={}", s.id, short(&s.value)))
                                .collect();
                            println!("    [{i}] {}", line.join("  "));
                        }
                    }
                }
                v => println!("  {:#018x} {}", f.id, short(v)),
            }
        }
    }
}
