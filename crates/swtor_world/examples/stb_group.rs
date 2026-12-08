//! Print every string in one of the game's string tables that shares its
//! group (the top 32 bits of the id) with a string matching a search.
//!
//! usage: stb_group <table> <exact text>
//!
//! For example, `stb_group abl "Force Leap"` prints Force Leap's name and
//! every other string stored with it, such as its description. The install
//! is $OPENHERO_GAME_DIR or the usual Steam folder. At most 40 groups print.

use fmt_swtor::stb;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [table, text] = args.as_slice() else {
        return Err("usage: stb_group <table> <exact text>".into());
    };
    let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let bytes = install
        .read(&stb::path("en-us", table))
        .ok_or("no such table")?
        .map_err(|e| e.to_string())?;
    let entries = stb::read(&bytes).map_err(|e| e.to_string())?;
    let mut groups: Vec<u64> = entries
        .iter()
        .filter(|e| e.text == text)
        .map(|e| e.id >> 32)
        .collect();
    groups.dedup();
    for group in groups.into_iter().take(40) {
        println!("== group {group:#x}");
        for e in entries.iter().filter(|e| e.id >> 32 == group) {
            println!(
                "{:#018x} {:?} {}: {}",
                e.id,
                e.flags,
                e.value,
                e.text.replace('\n', " / ")
            );
        }
    }
    Ok(())
}
