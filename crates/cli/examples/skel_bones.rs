//! A skeleton's first bones: name, parent and rest offset.
//!
//! cargo run --release -p cli --example skel_bones -- <skeleton.gr2 path> [count]
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install.read(&a[0]).expect("skeleton").expect("read");
    let model = fmt_swtor::gr2::read(&bytes).expect("gr2");
    let n: usize = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(6);
    for (i, b) in model.skeleton.iter().enumerate().take(n) {
        println!(
            "{i} {} parent {:?} offset {:?}",
            b.name, b.parent, b.local[3]
        );
    }
}
