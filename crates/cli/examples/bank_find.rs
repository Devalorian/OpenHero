//! Which archive holds a Wwise bank with an id (its header's second word):
//! every `.tor` in the install's `Assets` is looked through.
//!
//! cargo run --release -p cli --example bank_find -- <bank id> [...]

fn main() {
    let want: Vec<u32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let root = tor_vfs::Install::find().expect("no install");
    let assets = root.join("Assets");
    let mut names: Vec<_> = std::fs::read_dir(&assets)
        .expect("assets")
        .flatten()
        .map(|e| e.path())
        .collect();
    names.sort();
    for path in names {
        let Ok(bytes) = tor_vfs::myp::map(&path) else {
            continue;
        };
        let Ok(entries) = tor_vfs::myp::entries(&bytes) else {
            continue;
        };
        for e in entries {
            let Ok(head) = tor_vfs::myp::read_prefix(&bytes, &e, 16) else {
                continue;
            };
            if head.len() < 16 || &head[0..4] != b"BKHD" {
                continue;
            }
            let id = u32::from_le_bytes(head[12..16].try_into().unwrap());
            if want.contains(&id) {
                println!("{id}: {}", path.display());
            }
        }
    }
}
