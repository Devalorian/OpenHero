//! Writes one file from the install, by its path, to a local file, for
//! inspecting it with the other format tools. Never commit what it writes.
//!
//! cargo run --release -p cli --example extract_one -- <path in install> <out file>

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read(&args[0])
        .expect("not in the install")
        .expect("read");
    std::fs::write(&args[1], &bytes).expect("write");
    println!("{} bytes", bytes.len());
}
