//! Whether Wwise events resolve to sounds, and how many bytes the first is.
//!
//! cargo run --release -p cli --example sfx_event -- <event> [event ...]
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let banks = swtor_world::sfx::SoundBanks::load(&root).expect("banks");
    for name in std::env::args().skip(1) {
        let refs = banks.event(&name);
        let first = refs.iter().flatten().next().copied();
        let bytes = first.map(|s| banks.ogg(&install, s).map(|b| b.len()));
        println!(
            "{name}: {} layers, first sound {first:?}: {bytes:?}",
            refs.len()
        );
    }
}
