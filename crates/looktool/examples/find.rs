//! Which of a list of candidate folders the install actually has. Each
//! lookup is a hash against the archive tables, so one process can try
//! hundreds of names much faster than one `tor extract` a name.
//!
//! `cargo run --release -p looktool --example find -- <root> <name> [more]`
//! prints the `<root>/<name>/index.xml` path for every name that is there.
//! With `OPENHERO_GAME_DIR` set.

use std::path::Path;

use tor_vfs::Install;

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR").expect("set OPENHERO_GAME_DIR");
    let install = Install::open(Path::new(&root)).expect("the install opens");
    let mut args = std::env::args().skip(1);
    let Some(where_) = args.next() else {
        eprintln!("usage: find <root folder> <name> [more]");
        return;
    };
    let mut hits = 0;
    for name in args {
        let path = format!(
            "{}/{name}/index.xml",
            where_.trim_end_matches('/')
        );
        if install.read(&path).is_some_and(|read| read.is_ok()) {
            println!("{path}");
            hits += 1;
        }
    }
    eprintln!("{hits} of the names tried are there");
}
