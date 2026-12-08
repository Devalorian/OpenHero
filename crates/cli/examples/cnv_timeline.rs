//! Prints every timeline action of a conversation's nodes, track by track:
//! time, action, argument, actor slot and parameters.
//!
//! cargo run --release -p cli --example cnv_timeline -- <cnv name> [node ...]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let (name, c) = catalog
        .find_conversation(&install, &a[0])
        .expect("conversation");
    let wanted: Vec<i64> = a[1..].iter().filter_map(|n| n.parse().ok()).collect();
    println!("{name}: stages {:?}", c.stages);
    if std::env::var_os("CNV_MARKS").is_some() {
        for stage in &c.stages {
            if let Some((name, st)) = catalog.stage(&install, stage) {
                let marks: Vec<String> = st
                    .marks
                    .iter()
                    .map(|m| format!("{}({:?})", m.name, m.kind))
                    .collect();
                println!("  stage {name}: {}", marks.join(" "));
            }
        }
    }
    for (id, fqn) in &c.cast {
        println!("  cast {id} = {fqn}");
    }
    for g in &c.stage_groups {
        println!("  group {}: player {:?}", g.id, g.player);
        for (npc, m) in &g.npcs {
            println!(
                "    npc {} ({:?}) at {:?}",
                npc,
                catalog.name_by_id(&install, *npc),
                m
            );
        }
    }
    for n in &c.nodes {
        if n.stage_group.is_some() && (wanted.is_empty() || wanted.contains(&n.id)) {
            println!("node {} stage group {:?}", n.id, n.stage_group);
        }
        if !wanted.is_empty() && !wanted.contains(&n.id) {
            continue;
        }
        if n.timelines.is_empty() {
            continue;
        }
        println!(
            "node {} -> {:?} speaker {:?} line {:?}",
            n.id,
            n.next,
            n.speaker,
            n.line.as_ref().map(|l| l.1)
        );
        for (i, t) in n.timelines.iter().enumerate() {
            let conds: Vec<String> = t
                .conditions
                .iter()
                .map(|c| format!("{} {}", c.kind, c.arg))
                .collect();
            println!("  track {i} [{}] {}", t.logic, conds.join(", "));
            for k in &t.keyframes {
                for act in &k.actions {
                    let who = match act.actor {
                        fmt_swtor::cnv::ACTOR_SPEAKER => "SPEAKER".to_string(),
                        fmt_swtor::cnv::ACTOR_LISTENER => "LISTENER".to_string(),
                        fmt_swtor::cnv::ACTOR_PLAYER => "PLAYER".to_string(),
                        0 => "-".to_string(),
                        other => c.cast_fqn(other).map_or(other.to_string(), |s| {
                            s.rsplit('.').next().unwrap_or(s).to_string()
                        }),
                    };
                    println!(
                        "    {:6.2} {:28} {:50} {:22} {}{}",
                        k.time,
                        act.kind,
                        act.arg,
                        who,
                        act.params,
                        act.flag.map_or(String::new(), |f| format!(" flag={f}"))
                    );
                }
            }
        }
    }
}
