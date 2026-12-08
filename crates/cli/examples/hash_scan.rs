//! Looks for file references in a binary blob: every 8-byte window, read
//! as a little-endian u64, that is a file hash in the install's archives.
//! Prints each hit's offset, hash, size and first bytes, to find what a
//! format refers to when it names files by hash rather than by path.
//!
//! cargo run --release -p cli --example hash_scan -- <file>

fn main() {
    let path = std::env::args().nth(1).expect("usage: hash_scan <file>");
    let bytes = std::fs::read(&path).expect("read");
    let root = tor_vfs::Install::find().expect("no install; set OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let mut hits = 0;
    for at in 0..bytes.len().saturating_sub(8) {
        let h = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        if h == 0 || h == u64::MAX {
            continue;
        }
        if let Some(Ok(data)) = install.read_hash_prefix(h, 4) {
            let size = install
                .read_hash(h)
                .and_then(|r| r.ok())
                .map_or(0, |d| d.len());
            println!(
                "@{at:7} {h:016x} {size:9} bytes, starts {:02x?} {:?}",
                &data[..data.len().min(4)],
                install.name(h)
            );
            hits += 1;
            if hits > 60 {
                break;
            }
        }
    }
    println!("{hits} hits in {} bytes", bytes.len());
}
