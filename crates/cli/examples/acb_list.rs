//! The sounds in a voice bank (`.acb`), by name and size.
//!
//! cargo run --release -p cli --example acb_list -- <bank path>

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: acb_list <bank path>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read(&path)
        .expect("not in the install")
        .expect("read");
    let sounds = fmt_swtor::acb::read(&bytes).expect("acb");
    println!("{path}: {} sounds", sounds.len());
    for s in sounds {
        println!("{}", s.name);
    }
}
