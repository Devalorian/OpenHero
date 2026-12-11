//! The player's replies and the nodes a choice leads into, sorted by what
//! they hold: player or not, empty or not, a spoken string or none, a voice
//! for the class and gender or none, a timeline or none. A reply that holds
//! nothing to say, show or play is what plays as a silent "You" beat.
//!
//! Run: `OPENHERO_GAME_DIR=<install> cargo run -p swtor_world --release
//! --example cnv_reply_survey -- <conversation name or prefix>...`

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use fmt_swtor::cnv::{self, Conversation, Node};
use swtor_world::catalog::PrototypeCatalog;
use tor_vfs::Install;

const CLASSES: &[&str] = &[
    "jedi_knight",
    "jedi_wizard",
    "trooper",
    "smuggler",
    "sith_warrior",
    "sith_sorcerer",
    "bounty_hunter",
    "spy",
];

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(Install::find)
        .expect("set OPENHERO_GAME_DIR");
    let install = Install::open(&root).expect("install");
    let catalog = PrototypeCatalog::new(&install);
    let mut names: Vec<String> = vec![];
    for arg in std::env::args().skip(1) {
        let found = catalog.names_starting_with(&arg);
        if found.is_empty() {
            println!("{arg}: no conversation");
        }
        names.extend(found.into_iter().filter(|n| n.starts_with("cnv.")));
    }
    names.sort();
    names.dedup();
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    for name in &names {
        let Ok(fields) = catalog.fields_by_name(&install, name) else {
            continue;
        };
        let Some(c) = cnv::read(&fields) else {
            continue;
        };
        survey(&install, name, &c, &mut totals);
    }
    println!("\n== totals over {} conversations", names.len());
    for (k, v) in &totals {
        println!("{v:6}  {k}");
    }
}

fn class_of(name: &str) -> Option<&'static str> {
    CLASSES.iter().copied().find(|c| {
        name.contains(&format!(".class.{c}."))
            || name.contains(&format!(".class.{c}_new."))
            || name.contains(&format!(".{c}."))
    })
}

fn survey(
    install: &Install,
    name: &str,
    c: &Conversation,
    totals: &mut BTreeMap<&'static str, usize>,
) {
    let lang = "en-us";
    // Lines: spoken and paraphrase, by string id.
    let mut tables: HashMap<String, Option<Vec<(u64, String)>>> = HashMap::new();
    let mut text = |n: &Node| -> Option<(String, Option<String>)> {
        let (table, id) = n.line.as_ref()?;
        let t = table.strip_prefix("str.").unwrap_or(table).to_string();
        let entries = tables.entry(t.clone()).or_insert_with(|| {
            let bytes = install.read(&fmt_swtor::stb::path(lang, &t))?.ok()?;
            let e = fmt_swtor::stb::read(&bytes).ok()?;
            Some(e.iter().map(|e| (e.id, e.text.to_string())).collect())
        });
        let entries = entries.as_ref()?;
        let hits: Vec<&String> = entries
            .iter()
            .filter(|(i, _)| i == id)
            .map(|(_, s)| s)
            .collect();
        let spoken = (*hits.first()?).clone();
        let para = hits.get(1).map(|s| (*s).clone()).filter(|s| !s.is_empty());
        Some((spoken, para))
    };
    let bank: HashSet<String> = install
        .read(&cnv::voice_bank_path(lang, name))
        .and_then(|b| b.ok())
        .and_then(|b| {
            fmt_swtor::acb::read(&b)
                .ok()
                .map(|s| s.iter().map(|s| s.name.to_string()).collect())
        })
        .unwrap_or_default();
    let class = class_of(name);
    let classes: Vec<&str> = class.map_or(CLASSES.to_vec(), |c| vec![c]);
    // Nodes a choice can lead to: options of a node whose options hold a
    // spoken player line (the wheel), and what each option leads to.
    let mut wheel_options: HashSet<i64> = HashSet::new();
    for n in &c.nodes {
        let opts: Vec<&Node> = n.next.iter().filter_map(|i| c.resolve(*i)).collect();
        if opts.iter().any(|o| o.speaker.is_none() && o.line.is_some()) {
            wheel_options.extend(opts.iter().map(|o| o.id));
        }
    }
    let link_targets: HashSet<i64> = c.links.iter().map(|(_, to)| *to).collect();
    let mut lines: Vec<String> = vec![];
    let bump = |k: &'static str, totals: &mut BTreeMap<&'static str, usize>| {
        *totals.entry(k).or_default() += 1;
    };
    for n in &c.nodes {
        let on_wheel = wheel_options.contains(&n.id);
        let spoken = text(n);
        let dur = |cl: &str, f: bool| n.duration(cl, f).unwrap_or(0.0);
        let voices: Vec<String> = classes
            .iter()
            .flat_map(|cl| [(cl, false), (cl, true)])
            .filter(|(cl, f)| n.allows(cl, *f))
            .filter(|(cl, f)| {
                let want = cnv::voice_entries(name, n.id, cl, *f);
                // The player's own line: class and gender only.
                let mine = &want[0];
                if n.speaker.is_none() {
                    !bank.contains(mine)
                } else {
                    !want.iter().any(|w| bank.contains(w))
                }
            })
            .map(|(cl, f)| format!("{cl}_{}", if f { "f" } else { "m" }))
            .collect();
        let kind: &'static str = match (n.player, n.empty, n.speaker.is_some()) {
            (true, true, _) => "player+empty",
            (true, false, false) => "player",
            (true, false, true) => "player with a speaker",
            (false, true, _) => "npc empty",
            (false, false, true) => "npc",
            (false, false, false) => "no speaker, not player",
        };
        bump(kind, totals);
        if n.speaker.is_none() || on_wheel {
            let mut why: Vec<String> = vec![];
            match &spoken {
                None if n.line.is_some() => why.push("line not in its table".into()),
                None => why.push("no line".into()),
                Some((s, _)) if s.trim().is_empty() => why.push("empty spoken text".into()),
                _ => {}
            }
            if n.line.is_some() && !voices.is_empty() {
                why.push(format!("no voice for {}", voices.join(",")));
            }
            let cl = classes[0];
            let t = dur(cl, false).max(dur(cl, true));
            if t <= 0.0 {
                why.push("no timeline".into());
            }
            if n.voice_bank.is_some() {
                why.push(format!(
                    "alien VO {}#{}",
                    n.voice_bank.as_deref().unwrap_or(""),
                    n.sound.unwrap_or(0)
                ));
            }
            if link_targets.contains(&n.id) {
                why.push("a link's target".into());
            }
            let interesting =
                !why.is_empty() && !(why.len() == 1 && why[0] == "no timeline" && spoken.is_some());
            if interesting {
                let key: &'static str = if n.empty {
                    "  silent: empty node"
                } else if spoken.as_ref().is_some_and(|(s, _)| s.trim().is_empty()) {
                    "  silent: empty spoken text"
                } else if spoken.is_none() && n.line.is_some() {
                    "  silent: line not in its table"
                } else if spoken.is_none() {
                    "  silent: no line"
                } else if !voices.is_empty() {
                    "  silent: no voice for some class/gender"
                } else {
                    "  other"
                };
                bump(key, totals);
                if on_wheel {
                    bump("  ...of them wheel options", totals);
                }
                let (s, p) = spoken.clone().unwrap_or_default();
                lines.push(format!(
                    "  [{}] {kind}{} next {:?} t {:.1}s: {} | spoken {:?} | wheel {:?}",
                    n.id,
                    if on_wheel { " (wheel)" } else { "" },
                    n.next,
                    t,
                    why.join("; "),
                    s.chars().take(50).collect::<String>(),
                    p.unwrap_or_default().chars().take(30).collect::<String>()
                ));
            }
        }
    }
    println!(
        "{name}: {} nodes, {} links, bank {} sounds, default speaker {}",
        c.nodes.len(),
        c.links.len(),
        bank.len(),
        c.default_speaker
            .map_or("-".into(), |s| format!("{s:016x}"))
    );
    for l in lines {
        println!("{l}");
    }
}
