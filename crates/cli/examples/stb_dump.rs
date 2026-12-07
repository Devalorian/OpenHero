//! Every string in a string table by its name (`gui.charactercreate`),
//! with its id, optionally only those holding a filter.
//!
//! cargo run --release -p cli --example stb_dump -- <table> [filter] [lang]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let table = &args[0];
    let filter = args
        .get(1)
        .map(|f| f.to_ascii_lowercase())
        .unwrap_or_default();
    let lang = args.get(2).map(String::as_str).unwrap_or("en-us");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let path = fmt_swtor::stb::path(lang, table);
    let bytes = install
        .read(&path)
        .expect("not in the install")
        .expect("read");
    let entries = fmt_swtor::stb::read(&bytes).expect("stb");
    println!("{path}: {} strings", entries.len());
    for e in entries {
        if filter.is_empty() || e.text.to_ascii_lowercase().contains(&filter) {
            println!("{:#x} {:?}", e.id, e.text);
        }
    }
}
