//! Which conversations grant, end, change and test each quest.
//!
//! cargo run --release -p cli --example story_links -- <quest name part>

use std::collections::BTreeMap;

fn main() {
    let want = std::env::args().nth(1).unwrap_or_default();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let t = std::time::Instant::now();
    let cnvs = catalog.records_starting_with(&install, "cnv.");
    eprintln!(
        "{} conversations read in {:.1} s",
        cnvs.len(),
        t.elapsed().as_secs_f64()
    );
    let quests = catalog.records_starting_with(&install, "qst.");
    let qname: BTreeMap<u64, String> = quests.iter().map(|(id, n, _)| (*id, n.clone())).collect();
    #[derive(Default)]
    struct Uses {
        grants: Vec<String>,
        ends: Vec<String>,
        actions: Vec<String>,
        tests: Vec<String>,
        rewards: Vec<String>,
    }
    let mut uses: BTreeMap<u64, Uses> = BTreeMap::new();
    for (_, name, fields) in &cnvs {
        let Some(c) = fmt_swtor::cnv::read(fields) else {
            continue;
        };
        for n in &c.nodes {
            let at = format!("{name}#{}", n.id);
            for q in &n.grants {
                uses.entry(*q).or_default().grants.push(at.clone());
            }
            for q in &n.ends {
                uses.entry(*q).or_default().ends.push(at.clone());
            }
            if let Some((q, expr)) = &n.action {
                let e: Vec<String> = expr.iter().map(|v| format!("{v:x}")).collect();
                uses.entry(*q)
                    .or_default()
                    .actions
                    .push(format!("{at} [{}]", e.join(" ")));
            }
            if let Some(q) = n.reward_quest {
                uses.entry(q).or_default().rewards.push(at.clone());
            }
            if c.root.contains(&n.id) {
                for qc in &n.quests {
                    let s: Vec<String> = qc
                        .steps
                        .iter()
                        .map(|v| format!("{:x}", *v as u64))
                        .collect();
                    uses.entry(qc.quest).or_default().tests.push(format!(
                        "{at} flag {:?} steps [{}]",
                        qc.flag,
                        s.join(" ")
                    ));
                }
            }
        }
    }
    for (q, u) in &uses {
        let name = qname.get(q).cloned().unwrap_or_else(|| format!("{q:016x}"));
        if !name.contains(&want) {
            continue;
        }
        println!("{name} ({q:016x})");
        for (label, list) in [
            ("granted by", &u.grants),
            ("ended by", &u.ends),
            ("changed by", &u.actions),
            ("rewarded by", &u.rewards),
            ("start tested by", &u.tests),
        ] {
            for l in list {
                println!("  {label}: {l}");
            }
        }
    }
}
