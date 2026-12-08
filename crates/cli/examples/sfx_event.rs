//! Whether Wwise events resolve to sounds, and how many bytes the first is.
//!
//! cargo run --release -p cli --example sfx_event -- <event> [event ...]
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let banks = swtor_world::sfx::SoundBanks::load(&root).expect("banks");
    for name in std::env::args().skip(1) {
        let refs = banks.event(&name);
        let counts: Vec<usize> = refs.iter().map(Vec::len).collect();
        let mut sizes = Vec::new();
        for s in refs.iter().flatten() {
            match banks.ogg(&install, *s) {
                Ok(b) => sizes.push(format!("{}:{}B", s.source, b.len())),
                Err(e) => sizes.push(format!("{}:ERR({e})", s.source)),
            }
        }
        println!(
            "{name}: {} layers (variants: {counts:?}): {}",
            refs.len(),
            sizes.join(", ")
        );
    }
}
