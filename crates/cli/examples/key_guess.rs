//! Tries the archive path hash on strings naming an area, against a key a
//! table keys it by (loading screens, audio regions).
//!
//! cargo run --release -p cli --example key_guess -- <key as i64> <string>...

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let want: i64 = args[0].parse().unwrap();
    for s in &args[1..] {
        for v in [s.clone(), s.to_ascii_lowercase()] {
            let h = tor_vfs::hash::file_hash(&v);
            let hit = h as i64 == want || (h.rotate_left(32)) as i64 == want;
            println!("{} {h:016x} {v}", if hit { "HIT" } else { "   " });
        }
    }
}
