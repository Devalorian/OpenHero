//! Census of what the install's abilities do: every effect action type,
//! effect initializer, trigger, target filter and condition-like enum the
//! `abl.*` records use, with usage counts, named from the schema's own enums
//! (`client.gom`). The source of `docs/handlers-combat.md`.
//!
//! Usage:
//!   OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example combat_census -- <out.txt>

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use fmt_swtor::gom::fields::{Field, Value};
use fmt_swtor::gom::known;
use fmt_swtor::gom::schema;
use tor_vfs::Install;

/// Player class ability prefixes: what a player can fight with.
const PLAYER: &[&str] = &[
    "abl.jedi_knight.",
    "abl.sith_warrior.",
    "abl.jedi_consular.",
    "abl.sith_inquisitor.",
    "abl.trooper.",
    "abl.bounty_hunter.",
    "abl.smuggler.",
    "abl.imperial_agent.",
    "abl.player.",
    "abl.jedi_wizard.",
    "abl.sith_sorcerer.",
    "abl.spy.",
];

const INITIALIZER: u64 = 0x4000_0004_e251_d1d0;
const INITIALIZERS: u64 = 0x4000_0004_e251_d1c6;

#[derive(Default)]
struct Tally {
    uses: usize,
    abilities: BTreeSet<String>,
    player: BTreeSet<String>,
    /// Parameter keys seen, by kind (f float, i int, s string, b bool, t time).
    params: BTreeMap<(char, i64), usize>,
}

impl Tally {
    fn add(&mut self, ability: &str) {
        self.uses += 1;
        self.abilities.insert(ability.to_string());
        if PLAYER.iter().any(|p| ability.starts_with(p)) {
            self.player.insert(ability.to_string());
        }
    }
}

fn key_of(v: &Value) -> Option<i64> {
    match v {
        Value::Int(x) | Value::Enum(x) => Some(*x),
        _ => None,
    }
}

fn kind_char(v: &Value) -> char {
    match v {
        Value::Float(_) => 'f',
        Value::Int(_) | Value::Enum(_) => 'i',
        Value::Str(_) => 's',
        Value::Bool(_) => 'b',
        Value::Time(_) => 't',
        Value::Ref(_) | Value::Ref2(_) => 'r',
        _ => 'o',
    }
}

#[derive(Default)]
struct Census {
    actions: BTreeMap<i64, Tally>,
    initializers: BTreeMap<i64, Tally>,
    triggers: BTreeMap<i64, Tally>,
    filters: BTreeMap<i64, Tally>,
    /// Every other enum-valued field: field id -> value -> uses.
    enums: BTreeMap<u64, BTreeMap<i64, Tally>>,
    /// Stat modifiers (actions 2 and 88) by stat id (int 6).
    stats: BTreeMap<i64, Tally>,
}

fn params_of(fields: &[Field], tally: &mut Tally) {
    for f in fields {
        if let Value::Map(entries) = &f.value {
            for (k, v) in entries {
                if let Some(k) = key_of(k) {
                    *tally.params.entry((kind_char(v), k)).or_default() += 1;
                }
            }
        }
    }
}

fn walk(fields: &[Field], ability: &str, c: &mut Census) {
    let get = |id: u64| fields.iter().find(|f| f.id == id).map(|f| &f.value);
    if let Some(Value::Enum(t) | Value::Int(t)) = get(known::ACTION_TYPE) {
        let tally = c.actions.entry(*t).or_default();
        tally.add(ability);
        params_of(fields, tally);
        if *t == 2 || *t == 88 || *t == 199 || *t == 200 {
            let stat = fields
                .iter()
                .find(|f| f.id == known::INT_PARAMS)
                .and_then(|f| match &f.value {
                    Value::Map(m) => m
                        .iter()
                        .find_map(|(k, v)| (key_of(k) == Some(6)).then(|| key_of(v)).flatten()),
                    _ => None,
                });
            if let Some(stat) = stat {
                c.stats.entry(stat).or_default().add(ability);
            }
        }
    }
    if let Some(Value::Enum(t) | Value::Int(t)) = get(INITIALIZER) {
        let tally = c.initializers.entry(*t).or_default();
        tally.add(ability);
        params_of(fields, tally);
    }
    if let Some(Value::Enum(t) | Value::Int(t)) = get(known::EFF_TRIGGER_NAME) {
        let tally = c.triggers.entry(*t).or_default();
        tally.add(ability);
        params_of(fields, tally);
    }
    if let Some(Value::Enum(t) | Value::Int(t)) = get(known::EFF_TARGET_FILTER_NAME) {
        let tally = c.filters.entry(*t).or_default();
        tally.add(ability);
        params_of(fields, tally);
    }
    for f in fields {
        match &f.value {
            Value::Enum(v)
                if ![
                    known::ACTION_TYPE,
                    INITIALIZER,
                    known::EFF_TRIGGER_NAME,
                    known::EFF_TARGET_FILTER_NAME,
                ]
                .contains(&f.id) =>
            {
                let tally = c.enums.entry(f.id).or_default().entry(*v).or_default();
                tally.add(ability);
                params_of(fields, tally);
            }
            _ => {}
        }
        walk_value(&f.value, ability, c);
    }
}

fn walk_value(v: &Value, ability: &str, c: &mut Census) {
    match v {
        Value::Object(inner) => walk(inner, ability, c),
        Value::List(items) => items.iter().for_each(|x| walk_value(x, ability, c)),
        Value::Map(entries) => entries.iter().for_each(|(_, x)| walk_value(x, ability, c)),
        _ => {}
    }
}

/// The schema's enums, by the prefix their values share (`effAction`, ...):
/// value n (1-based) is the nth name.
fn enum_names(install: &Install) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Some(Ok(bytes)) = install.read("/resources/systemgenerated/client.gom") else {
        return out;
    };
    let Ok(recs) = schema::read(&bytes) else {
        return out;
    };
    for r in &recs {
        if schema::kind(r) != schema::Kind::Enum {
            continue;
        }
        let Ok(vals) = schema::enum_values(r) else {
            continue;
        };
        let Some(prefix) = vals
            .iter()
            .find_map(|v| v.split_once('_').map(|(p, _)| p.to_string()))
        else {
            continue;
        };
        let vals: Vec<String> = vals.iter().map(|s| s.to_string()).collect();
        let e = out.entry(prefix).or_insert_with(Vec::new);
        if vals.len() > e.len() {
            *e = vals;
        }
    }
    out
}

fn name(names: &BTreeMap<String, Vec<String>>, family: &str, value: i64) -> String {
    names
        .get(family)
        .and_then(|v| v.get((value - 1) as usize))
        .cloned()
        .unwrap_or_else(|| format!("{family}#{value}"))
}

fn section(
    out: &mut String,
    title: &str,
    family: &str,
    rows: &BTreeMap<i64, Tally>,
    names: &BTreeMap<String, Vec<String>>,
) {
    let _ = writeln!(
        out,
        "\n## {title}\nvalue\tname\tuses\tabilities\tplayer_abilities\tparams(top)\texample"
    );
    let mut sorted: Vec<_> = rows.iter().collect();
    sorted.sort_by_key(|(_, t)| std::cmp::Reverse(t.abilities.len()));
    for (value, t) in sorted {
        let mut params: Vec<_> = t.params.iter().collect();
        params.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let params: Vec<String> = params
            .iter()
            .take(8)
            .map(|((k, key), _)| format!("{k}{key}:{}", name(names, "effParam", *key)))
            .collect();
        let example = t
            .player
            .iter()
            .next()
            .or_else(|| t.abilities.iter().next())
            .cloned()
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "{value}\t{}\t{}\t{}\t{}\t{}\t{example}",
            name(names, family, *value),
            t.uses,
            t.abilities.len(),
            t.player.len(),
            params.join(" ")
        );
    }
}

fn main() {
    let out_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "combat_census.txt".into());
    let game_dir = std::env::var("OPENHERO_GAME_DIR").expect("OPENHERO_GAME_DIR");
    let install = Install::open(std::path::Path::new(&game_dir)).expect("open install");
    let names = enum_names(&install);
    let catalog = swtor_world::catalog::PrototypeCatalog::with_abilities(&install);
    let records = catalog.records_starting_with(&install, "abl.");
    let mut c = Census::default();
    let mut abilities = BTreeSet::new();
    for (_, rec_name, fields) in &records {
        let ability = rec_name.split('/').next().unwrap_or(rec_name);
        abilities.insert(ability.to_string());
        walk(&fields.fields, ability, &mut c);
    }
    let player = abilities
        .iter()
        .filter(|a| PLAYER.iter().any(|p| a.starts_with(p)))
        .count();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# combat census: {} abl records, {} abilities ({} player-class)",
        records.len(),
        abilities.len(),
        player
    );
    section(&mut out, "Effect actions", "effAction", &c.actions, &names);
    section(
        &mut out,
        "Effect initializers",
        "effInitializer",
        &c.initializers,
        &names,
    );
    section(
        &mut out,
        "Effect triggers",
        "effTrigger",
        &c.triggers,
        &names,
    );
    section(
        &mut out,
        "Target filters",
        "effTargetOverride",
        &c.filters,
        &names,
    );
    if let Some(rows) = c.enums.get(&0x4000_0004_e251_d1cd) {
        section(
            &mut out,
            "Conditions (field e251d1cd)",
            "effCondition",
            rows,
            &names,
        );
    }
    section(
        &mut out,
        "Stats modified (actions 2, 88, 199, 200; int 6)",
        "STAT",
        &c.stats,
        &names,
    );
    let mut all = String::new();
    for (prefix, vals) in &names {
        for (i, v) in vals.iter().enumerate() {
            let _ = writeln!(all, "{prefix}\t{}\t{v}", i + 1);
        }
    }
    let _ = std::fs::write(format!("{out_path}.enums.tsv"), all);
    std::fs::write(&out_path, out).expect("write census");
    eprintln!("wrote {out_path}");
}
