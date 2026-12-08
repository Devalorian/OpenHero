//! Which candidate install paths hash to the wanted file hashes: to name a
//! file found by its content.
//!
//! cargo run --release -p cli --example hash_guess -- <hash,hash> <path> [path ...]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let want: Vec<u64> = a[0]
        .split(',')
        .filter_map(|h| u64::from_str_radix(h, 16).ok())
        .collect();
    for p in &a[1..] {
        let h = tor_vfs::hash::file_hash(&tor_vfs::hash::game_path(p));
        if want.contains(&h) {
            println!("HIT {h:016x} {p}");
        }
    }
}
