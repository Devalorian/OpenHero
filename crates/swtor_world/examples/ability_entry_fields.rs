//! The unexplained fields on an ability package entry, with the ability each
//! entry names, for comparing player (`apc.*`) and NPC (`apn.*`) packages.
//!
//! Each entry in `ablPackageAbilitiesList` carries four fields whose meaning
//! is not settled: `0x4000_0002_eeb6_a660` (an int, -1 on most entries),
//! together with `ablAbilityDataPriority` (`0x4000_000a_71b3_36b1`) so the two
//! can be compared, and the `ablAbilityDataSpec` reference it names,
//! `0x4000_004e_142d_b5e8` (a bool), `0x4000_000d_5c7a_4baf` (a list) and
//! `0x4000_004e_55d7_6728` (a list, empty so far). This example prints them
//! beside what the ability record itself says, so a pattern can be read off
//! rather than guessed.
//!
//! Run: `OPENHERO_GAME_DIR=<install> cargo run -p swtor_world --release
//! --example ability_entry_fields`

use std::collections::BTreeMap;
use std::path::PathBuf;

use fmt_swtor::gom::fields::{Field, Fields, Value};
use fmt_swtor::gom::known::{self, ABL_PACKAGE_ABILITIES_LIST};
use fmt_swtor::gom::{bucket, pack, prototype};
use tor_vfs::Install;

const ENTRY_LEVEL: u64 = 0x4000_0002_eeb6_a65c;
const ENTRY_CHANCE: u64 = 0x4000_0002_eeb6_a65f;
const ENTRY_PRIORITY: u64 = 0x4000_000a_71b3_36b1;
const ENTRY_SPEC: u64 = 0x4000_0009_f478_7f5f;
const ENTRY_AUTO_ACQUIRE: u64 = 0x4000_0003_c502_92db;
const ENTRY_UNKNOWN_INT: u64 = 0x4000_0002_eeb6_a660;
const ENTRY_UNKNOWN_LIST_A: u64 = 0x4000_000d_5c7a_4baf;
const ENTRY_UNKNOWN_LIST_B: u64 = 0x4000_004e_55d7_6728;
const ENTRY_FLAG: u64 = 0x4000_004e_142d_b5e8;
const ENTRY_LEVELS: u64 = 0x4000_0003_8b8e_a0df;

/// The ability facts worth comparing against the entry's fields.
#[derive(Clone, Default)]
struct Facts {
    cooldown: Option<f32>,
    gcd: Option<f32>,
    cast: Option<f32>,
    channel: Option<f32>,
    force: Option<f32>,
    points: Option<f32>,
    max_range: Option<f32>,
    target_rule: Option<i64>,
    combat_mode: Option<i64>,
    animation: String,
    effects: usize,
    /// The `/<level>/<rank>` suffix numbers, when the record carries them.
    suffix: (i64, i64),
}

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(Install::find)
        .unwrap_or_else(|| {
            eprintln!("no game install found; set OPENHERO_GAME_DIR");
            std::process::exit(1)
        });
    let install = Install::open(&root).unwrap_or_else(|e| {
        eprintln!("install {}: {e}", root.display());
        std::process::exit(1)
    });

    let mut packages: BTreeMap<String, Fields> = BTreeMap::new();
    let mut facts: BTreeMap<u64, Facts> = BTreeMap::new();
    let mut names: BTreeMap<u64, String> = BTreeMap::new();
    for path in gom_paths(&install) {
        let Some(Ok(bytes)) = install.read(&path) else {
            continue;
        };
        if bytes.starts_with(prototype::MAGIC) {
            if let Ok(node) = prototype::read(&bytes) {
                visit(&node, &mut packages, &mut facts, &mut names);
            }
            continue;
        }
        if !bytes.starts_with(bucket::MAGIC) {
            continue;
        }
        let Ok(nodes) = bucket::read(&bytes) else {
            continue;
        };
        for node in nodes {
            visit(&node, &mut packages, &mut facts, &mut names);
        }
    }

    println!(
        "# packages {}, abilities {}, names {}",
        packages.len(),
        facts.len(),
        names.len()
    );
    for (package, fields) in &packages {
        let Some(Value::Map(entries)) = get(fields, ABL_PACKAGE_ABILITIES_LIST) else {
            continue;
        };
        for (key, value) in entries {
            let Some(id) = reference(key) else { continue };
            let Value::Object(entry) = value else {
                continue;
            };
            let level = int(entry, ENTRY_LEVEL).unwrap_or(-1);
            let chance = int(entry, ENTRY_CHANCE).unwrap_or(-1);
            let priority = int(entry, ENTRY_PRIORITY).unwrap_or(-1);
            let spec = ref_at(entry, ENTRY_SPEC)
                .and_then(reference)
                .map(|s| format!("{s:x} {}", names.get(&s).cloned().unwrap_or_default()))
                .unwrap_or_default();
            let unknown = int(entry, ENTRY_UNKNOWN_INT).unwrap_or(-1);
            let flag = bool_at(entry, ENTRY_FLAG);
            let auto = bool_at(entry, ENTRY_AUTO_ACQUIRE);
            let list_a = ints(entry, ENTRY_UNKNOWN_LIST_A);
            let list_b = ints(entry, ENTRY_UNKNOWN_LIST_B);
            let levels = ints(entry, ENTRY_LEVELS);
            let fact = facts.get(&id).cloned().unwrap_or_default();
            let flag = match (flag, auto) {
                (Some(true), Some(true)) => "learnpath+auto".to_string(),
                (Some(true), Some(false)) => "learnpath".to_string(),
                (Some(true), None) => "learnpath?auto".to_string(),
                (Some(false), Some(true)) => "auto+learnpathfalse".to_string(),
                (Some(false), Some(false)) => "false/false".to_string(),
                (Some(false), None) => "-1".to_string(),
                (None, Some(true)) => "auto".to_string(),
                (None, Some(false)) => "autofalse".to_string(),
                (None, None) => "-1".to_string(),
            };
            let columns = [
                package.clone(),
                level.to_string(),
                names.get(&id).cloned().unwrap_or_default(),
                levels.len().to_string(),
                chance.to_string(),
                priority.to_string(),
                unknown.to_string(),
                flag,
                join(&list_a),
                join(&list_b),
                fact.cooldown.unwrap_or(-1.0).to_string(),
                fact.gcd.unwrap_or(-1.0).to_string(),
                fact.cast.unwrap_or(-1.0).to_string(),
                fact.channel.unwrap_or(-1.0).to_string(),
                fact.force.unwrap_or(-1.0).to_string(),
                fact.points.unwrap_or(-1.0).to_string(),
                fact.max_range.unwrap_or(-1.0).to_string(),
                fact.target_rule.unwrap_or(-1).to_string(),
                fact.combat_mode.unwrap_or(-1).to_string(),
                fact.animation,
                fact.effects.to_string(),
                fact.suffix.0.to_string(),
                fact.suffix.1.to_string(),
                spec,
            ];
            println!("entry\t{}", columns.join("\t"));
        }
    }
}

fn visit(
    node: &fmt_swtor::gom::Node,
    packages: &mut BTreeMap<String, Fields>,
    facts: &mut BTreeMap<u64, Facts>,
    names: &mut BTreeMap<u64, String>,
) {
    names.insert(node.id, node.name.to_string());
    let kind = node.kind().to_string();
    if kind == "abl" {
        if let Ok(fields) = node.decode() {
            facts.insert(node.id, facts_of(&node.name, &fields));
        }
        return;
    }
    if kind != "apc" && kind != "apn" {
        return;
    }
    if let Ok(fields) = node.decode() {
        packages.insert(node.name.to_string(), fields);
    }
}

fn facts_of(name: &str, fields: &Fields) -> Facts {
    let numbers = known::Ability::from_fields(fields);
    let suffix = match name.rsplit_once('/') {
        Some((rest, rank)) => match rest.rsplit_once('/') {
            Some((_, level)) => (level.parse().unwrap_or(-1), rank.parse().unwrap_or(-1)),
            None => (-1, -1),
        },
        None => (-1, -1),
    };
    Facts {
        cooldown: numbers.cooldown_seconds,
        gcd: numbers.global_cooldown_seconds,
        cast: numbers.casting_seconds,
        channel: numbers.channeling_seconds,
        force: numbers.force_cost,
        points: numbers.action_point_cost,
        max_range: numbers.max_range_metres,
        target_rule: numbers.target_rule,
        combat_mode: numbers.combat_mode,
        animation: numbers.animation.unwrap_or_default(),
        effects: numbers.effect_ids.len(),
        suffix,
    }
}

fn join(values: &[i64]) -> String {
    values
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn gom_paths(install: &Install) -> Vec<String> {
    let mut pinf = None;
    let mut pbck = None;
    for (hash, layer) in install.iter() {
        let name = install
            .archive_path(layer.archive)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !name.starts_with("swtor_main_global") {
            continue;
        }
        match install.read_hash_prefix(*hash, 4) {
            Some(Ok(prefix)) if prefix.starts_with(pack::PINF_MAGIC) => pinf = Some(*hash),
            Some(Ok(prefix)) if prefix.starts_with(pack::PBCK_MAGIC) => pbck = Some(*hash),
            _ => {}
        }
    }
    let (Some(pinf), Some(pbck)) = (pinf, pbck) else {
        eprintln!("the install has no object index; this example needs one");
        std::process::exit(1);
    };
    let Some(Ok(objects_bytes)) = install.read_hash(pinf) else {
        eprintln!("the object index could not be read");
        std::process::exit(1);
    };
    let Some(Ok(buckets_bytes)) = install.read_hash(pbck) else {
        eprintln!("the bucket index could not be read");
        std::process::exit(1);
    };
    let Ok(objects) = pack::objects(&objects_bytes) else {
        eprintln!("the object index did not decode");
        std::process::exit(1);
    };
    let Ok(buckets) = pack::buckets(&buckets_bytes) else {
        eprintln!("the bucket index did not decode");
        std::process::exit(1);
    };
    let mut paths: Vec<String> = buckets.iter().map(|b| pack::bucket_path(b)).collect();
    paths.extend(
        objects
            .iter()
            .filter(|o| o.is_prototype())
            .map(|o| pack::prototype_path(o.id)),
    );
    paths
}

fn get<'a>(fields: &'a Fields, id: u64) -> Option<&'a Value> {
    fields.fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn reference(value: &Value) -> Option<u64> {
    match value {
        Value::Ref(id) | Value::Ref2(id) => Some(*id),
        Value::Int(id) if *id > 0 => Some(*id as u64),
        _ => None,
    }
}

fn int(fields: &[Field], id: u64) -> Option<i64> {
    fields
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| match f.value {
            Value::Int(v) => Some(v),
            Value::Enum(v) => Some(v),
            _ => None,
        })
}

fn ints(fields: &[Field], id: u64) -> Vec<i64> {
    match fields.iter().find(|f| f.id == id).map(|f| &f.value) {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|v| match v {
                Value::Int(i) => Some(*i),
                Value::Enum(i) => Some(*i),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

fn ref_at(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn bool_at(fields: &[Field], id: u64) -> Option<bool> {
    fields
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| match f.value {
            Value::Bool(v) => Some(v),
            _ => None,
        })
}
