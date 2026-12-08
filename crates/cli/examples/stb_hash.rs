//! A string table by its file hash: how many strings, and the ones asked for.
//!
//! cargo run --release -p cli --example stb_hash -- <hash> <id>...

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hash = u64::from_str_radix(&args[0], 16).expect("hash");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read_hash(hash)
        .expect("not in the install")
        .expect("read");
    let entries = fmt_swtor::stb::read(&bytes).expect("stb");
    println!("{} strings", entries.len());
    for e in entries.iter().take(4) {
        println!(
            "  id {} ({:#x}): {:?}",
            e.id,
            e.id,
            &e.text[..e.text.len().min(70)]
        );
    }
    for want in &args[1..] {
        let want: u64 = want.parse().unwrap();
        for e in entries.iter().filter(|e| e.id == want) {
            println!("  {want}: {:?}", e.text);
        }
    }
}
