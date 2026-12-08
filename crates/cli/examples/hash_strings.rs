//! The readable strings in a file found by its archive hash.
//!
//! cargo run --release -p cli --example hash_strings -- <hex hash> [min length]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let hash = u64::from_str_radix(&a[0], 16).expect("hash");
    let min: usize = a.get(1).and_then(|m| m.parse().ok()).unwrap_or(6);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read_hash(hash)
        .expect("not in the install")
        .expect("read");
    println!("{} bytes", bytes.len());
    let mut run = String::new();
    for b in bytes.iter() {
        if b.is_ascii_graphic() || *b == b' ' {
            run.push(*b as char);
        } else {
            if run.len() >= min {
                println!("{run}");
            }
            run.clear();
        }
    }
}
