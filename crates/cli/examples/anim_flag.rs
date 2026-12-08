//! How `Play Animation`'s flag splits across clip kinds in every
//! conversation: by the clip name's shape (loop / idle / movement /
//! vehicle / other), how often the flag is set, unset or absent.
//!
//! cargo run --release -p cli --example anim_flag

use std::collections::BTreeMap;

fn kind(arg: &str) -> &'static str {
    let a = arg.to_ascii_lowercase();
    if a.starts_with("vehicle.") {
        "vehicle"
    } else if a.contains("_loop") || a.ends_with("loop") {
        "loop-named"
    } else if a.contains("idle") {
        "idle-named"
    } else if a.contains(".movement.")
        || a.contains("mv_walk")
        || a.ends_with("enter")
        || a.ends_with("exit")
    {
        "movement"
    } else if a.contains("sit_") || a.contains("kneel") || a.contains("_talk_") {
        "pose-hold"
    } else {
        "other"
    }
}

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let mut counts: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut samples: BTreeMap<(&str, String), Vec<String>> = BTreeMap::new();
    for (_, _, fields) in catalog.records_starting_with(&install, "cnv.") {
        let Some(c) = fmt_swtor::cnv::read(&fields) else {
            continue;
        };
        for n in &c.nodes {
            for t in &n.timelines {
                for k in &t.keyframes {
                    for a in &k.actions {
                        if a.kind != "Play Animation" {
                            continue;
                        }
                        let key = (kind(&a.arg), format!("{:?}", a.flag));
                        *counts.entry(key.clone()).or_default() += 1;
                        let s = samples.entry(key).or_default();
                        let leaf = a.arg.rsplit('.').next().unwrap_or(&a.arg).to_string();
                        if s.len() < 10 && !s.contains(&leaf) {
                            s.push(leaf);
                        }
                    }
                }
            }
        }
    }
    for (k, n) in &counts {
        println!("{:12} flag {:12} {n:7}  e.g. {:?}", k.0, k.1, samples[k]);
    }
}
