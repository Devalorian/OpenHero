//! A few examples of each named timeline action across every conversation:
//! argument, parameters and flag, most common first.
//!
//! cargo run --release -p cli --example action_samples -- "<action>" ["<action>" ...]
use std::collections::HashMap;
fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let mut seen: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for (_, _, fields) in catalog.records_starting_with(&install, "cnv.") {
        let Some(c) = fmt_swtor::cnv::read(&fields) else {
            continue;
        };
        for n in &c.nodes {
            for t in &n.timelines {
                for k in &t.keyframes {
                    for a in &k.actions {
                        if wanted.contains(&a.kind) {
                            let key =
                                format!("arg={:?} params={:?} flag={:?}", a.arg, a.params, a.flag);
                            *seen
                                .entry(a.kind.clone())
                                .or_default()
                                .entry(key)
                                .or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    for w in &wanted {
        println!("== {w}");
        let mut v: Vec<_> = seen.get(w).map(|m| m.iter().collect()).unwrap_or_default();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for (k, n) in v.iter().take(8) {
            println!("  {n:6} {}", k.chars().take(170).collect::<String>());
        }
    }
}
