//! Every character specification in the install, one line each.
//!
//! A character specification is a text file that starts
//! `! Character Specification for <name>_skeleton`. It names the body's
//! model, its animation folder, its clip library, its cue lists and its
//! movement speeds. The archive stores no file names, so this tool reads the
//! first bytes of every entry to find them.
//!
//! ```text
//! OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example charspecs -- <output.tsv>
//! ```
//!
//! The output has one row per specification, with the skeleton it is for and
//! every `key=value` line it holds, as `key=value` pairs separated by tabs.

use std::fmt::Write as _;

use tor_vfs::Install;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: charspecs <output.tsv>");
        std::process::exit(2)
    });
    let root = Install::find().unwrap_or_else(|| {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1)
    });
    let i = Install::open(&root).expect("open install");
    let mut rows = String::new();
    let mut count = 0;
    for h in i.sweep_order() {
        let Some(Ok(head)) = i.read_hash_prefix(h, 40) else {
            continue;
        };
        if !head.starts_with(b"!") || !head.windows(9).any(|w| w == b"Character") {
            continue;
        }
        let Some(Ok(bytes)) = i.read_hash(h) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let Some(first) = text.lines().find(|l| l.contains("Character Specification")) else {
            continue;
        };
        let name = first
            .split("Character Specification for")
            .nth(1)
            .unwrap_or("")
            .trim();
        let _ = write!(rows, "{h:016x}\t{name}");
        for line in text.lines() {
            let line = line.trim();
            if line.contains('=') && !line.starts_with('!') {
                let _ = write!(rows, "\t{line}");
            }
        }
        rows.push('\n');
        count += 1;
    }
    std::fs::write(&out, rows).expect("write");
    eprintln!("{count} character specifications written to {out}");
}
