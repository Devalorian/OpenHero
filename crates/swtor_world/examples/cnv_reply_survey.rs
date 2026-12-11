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
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--node") {
        // Which conversations hold a node numbered N (or a generic N).
        let want: i64 = args[1].parse().expect("a number");
        for name in catalog.names_starting_with("cnv.") {
            let Ok(fields) = catalog.fields_by_name(&install, &name) else {
                continue;
            };
            let Some(c) = cnv::read(&fields) else {
                continue;
            };
            for n in &c.nodes {
                if n.id == want || n.generic == Some(want) {
                    println!(
                        "{name} node {} generic {:?} player {}",
                        n.id, n.generic, n.player
                    );
                }
            }
        }
        return;
    }
    for arg in args {
        let found = catalog.names_starting_with(&arg);
        if found.is_empty() {
            println!("{arg}: no conversation");
        }
        names.extend(found.into_iter().filter(|n| n.starts_with("cnv.")));
    }
    names.sort();
    names.dedup();
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    let generic = catalog
        .fields_by_name(&install, cnv::GENERIC_LINES)
        .ok()
        .and_then(|f| cnv::read(&f))
        .expect("generic lines");
    let generic_text = lines_of(&install, &generic);
    let mut banks: HashMap<(String, bool), HashSet<String>> = HashMap::new();
    for name in &names {
        let Ok(fields) = catalog.fields_by_name(&install, name) else {
            continue;
        };
        let Some(c) = cnv::read(&fields) else {
            continue;
        };
        survey(&install, name, &c, &mut totals);
        // Generic replies: the line and the voice for each class and gender.
        let classes: Vec<&str> = class_of(name).map_or(CLASSES.to_vec(), |c| vec![c]);
        let own = lines_of(&install, &c);
        for n in c.nodes.iter().filter(|n| n.player) {
            let Some(number) = n.generic else {
                if own.get(&n.id).is_some_and(|t| t.is_empty()) {
                    println!("  no generic, nothing to say: {name} [{}]", n.id);
                }
                continue;
            };
            for cl in &classes {
                for female in [false, true] {
                    if !n.allows(cl, female) {
                        continue;
                    }
                    let bank = banks.entry((cl.to_string(), female)).or_insert_with(|| {
                        install
                            .read(&cnv::generic_bank_path("en-us", cl, female))
                            .and_then(|b| b.ok())
                            .and_then(|b| {
                                fmt_swtor::acb::read(&b)
                                    .ok()
                                    .map(|s| s.iter().map(|s| s.name.to_string()).collect())
                            })
                            .unwrap_or_default()
                    });
                    let said = cnv::generic_line(&generic, number, cl, female);
                    let voiced = said.is_some_and(|s| {
                        bank.contains(&cnv::generic_voice_entry(s.id, cl, female))
                    });
                    let k: &'static str = match (said.is_some(), voiced) {
                        (true, true) => "generic: line and voice",
                        (true, false) => "generic: line, no voice",
                        _ => "generic: no line for the class",
                    };
                    *totals.entry(k).or_default() += 1;
                    if !voiced || std::env::var_os("SHOW_GENERIC").is_some() {
                        println!(
                            "  generic {name} [{}] {number} {cl} {}: {:?} {:?} -> {:?}",
                            n.id,
                            if female { "f" } else { "m" },
                            own.get(&n.id).map(String::as_str).unwrap_or(""),
                            said.map(|s| s.id),
                            said.and_then(|s| generic_text.get(&s.id)),
                        );
                    }
                }
            }
        }
    }
    println!("\n== totals over {} conversations", names.len());
    for (k, v) in &totals {
        println!("{v:6}  {k}");
    }
}

/// Each node's spoken text (empty when the table's spoken string is).
fn lines_of(install: &Install, c: &Conversation) -> HashMap<i64, String> {
    let mut tables: HashMap<String, Option<Vec<(u64, String)>>> = HashMap::new();
    let mut out = HashMap::new();
    for n in &c.nodes {
        let Some((table, id)) = &n.line else { continue };
        let t = table.strip_prefix("str.").unwrap_or(table).to_string();
        let entries = tables.entry(t.clone()).or_insert_with(|| {
            let bytes = install.read(&fmt_swtor::stb::path("en-us", &t))?.ok()?;
            let e = fmt_swtor::stb::read(&bytes).ok()?;
            Some(e.iter().map(|e| (e.id, e.text.to_string())).collect())
        });
        if let Some(first) = entries
            .as_ref()
            .and_then(|e| e.iter().find(|(i, _)| i == id))
        {
            out.insert(n.id, first.1.clone());
        }
    }
    out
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
        if n.player && n.line.is_some() {
            let silent = spoken.as_ref().is_some_and(|(s, _)| s.trim().is_empty());
            let k: &'static str = match (silent, n.generic.is_some()) {
                (true, true) => "player, empty spoken, generic number",
                (true, false) => "player, empty spoken, no generic number",
                (false, true) => "player, spoken, generic number",
                (false, false) => "player, spoken, no generic number",
            };
            bump(k, totals);
        }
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
