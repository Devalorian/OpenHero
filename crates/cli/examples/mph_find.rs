//! Every animation network (`.mph`, by content) in the install whose rigs
//! name a bone: to find the network of a folder that has no
//! `anim_library.mph` beside its clips.
//!
//! cargo run --release -p cli --example mph_find -- <bone name>

fn main() {
    let want = std::env::args().nth(1).expect("usage: mph_find <bone>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let hashes: Vec<u64> = install.iter().map(|(h, _)| *h).collect();
    let mut seen = 0;
    for h in hashes {
        let Some(Ok(head)) = install.read_hash_prefix(h, 4) else {
            continue;
        };
        if head.get(..4) != Some(fmt_swtor::mph::MAGIC.as_slice()) {
            continue;
        }
        seen += 1;
        let Some(Ok(bytes)) = install.read_hash(h) else {
            continue;
        };
        if !bytes.windows(want.len()).any(|w| w == want.as_bytes()) {
            continue;
        }
        let name = install.name(h).unwrap_or("?").to_string();
        match fmt_swtor::mph::read(&bytes) {
            Ok(n) => {
                let clips: Vec<&str> = n.clips.iter().take(12).map(|c| c.name.as_str()).collect();
                println!("{h:016x} {name}: {} clips, e.g. {clips:?}", n.clips.len());
                if std::env::var_os("ALL").is_some() {
                    let all: Vec<&str> = n.clips.iter().map(|c| c.name.as_str()).collect();
                    println!("  all: {all:?}");
                    for c in n
                        .clips
                        .iter()
                        .filter(|c| c.name.contains("cinematic") || c.name == "mv_landed_idle")
                    {
                        println!("  {} bones {:?}", c.name, n.bones_for(&c.name));
                    }
                }
            }
            Err(e) => println!("{h:016x} {name}: does not read: {e:?}"),
        }
    }
    eprintln!("{seen} networks scanned");
}
