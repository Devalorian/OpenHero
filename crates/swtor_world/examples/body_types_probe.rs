//! Which humanoid body types have their own skeleton and clip folder, and
//! how many clips each folder holds. Usage: body_types_probe
use std::collections::BTreeMap;
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let names = swtor_world::clips::game_clip_names(&install);
    let mut folders: BTreeMap<String, usize> = BTreeMap::new();
    for line in names.lines() {
        let Some(rest) = line.strip_prefix("/resources/anim/") else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 3 {
            *folders
                .entry(format!("{}/{}", parts[0], parts[1]))
                .or_default() += 1;
        }
    }
    for (folder, n) in &folders {
        println!("clips {folder}: {n}");
    }
    let others: usize = folders
        .iter()
        .filter(|(f, _)| !f.starts_with("humanoid/"))
        .count();
    println!("{others} non-humanoid folders");
    let extra: Vec<String> = std::env::args().skip(1).collect();
    for body in ["bfa", "bfb", "bfn", "bfs", "bma", "bmf", "bmn", "bms"]
        .iter()
        .map(|s| s.to_string())
        .chain(extra)
    {
        let body = body.as_str();
        for stem in [format!("{body}new"), body.to_string()] {
            let path = format!("/resources/art/dynamic/spec/{stem}_skeleton.gr2");
            let found = matches!(install.read(&path), Some(Ok(_)));
            println!("skeleton {stem}: {}", if found { "yes" } else { "no" });
        }
    }
}
