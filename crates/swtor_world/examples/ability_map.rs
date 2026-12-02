//! Every class's ability packages, read from the install.
//!
//! An `apc.<base>.<advanced>.<discipline>` record holds
//! `ablPackageAbilitiesList` as a map keyed by an ability's object id. Each
//! entry names the level the ability is granted at and the levels it is
//! available at. Its neighbours `apc.<base>.base`, `apc.<base>.<advanced>.base`,
//! `apc.…​.utility` and `apc.….<discipline>_mods` hold what a character gets
//! before choosing an advanced class, after it, the utility choices, and the
//! discipline path's own tiers.
//!
//! This example prints all of that, with the ability's own name from the
//! English `str.abl` table, so the class/spec/level map is built from the
//! install instead of from memory.
//!
//! Run: `OPENHERO_GAME_DIR=<install> cargo run -p swtor_world --release
//! --example ability_map`

use std::collections::BTreeMap;
use std::path::PathBuf;

use fmt_swtor::gom::fields::{Field, Fields, Value};
use fmt_swtor::gom::known::{self, ABL_PACKAGE_ABILITIES_LIST};
use fmt_swtor::gom::{bucket, pack, prototype};
use fmt_swtor::stb;
use tor_vfs::Install;

/// An ability entry's grant level, as an `Int`.
const ENTRY_LEVEL: u64 = 0x4000_0002_eeb6_a65c;
/// The levels the entry is available at, as a list of `Int`.
const ENTRY_LEVELS: u64 = 0x4000_0003_8b8e_a0df;
/// The chance an NPC uses the ability and the health threshold at which it
/// starts; both are -1 when the package sets neither.
const ENTRY_CHANCE: u64 = 0x4000_0002_eeb6_a65f;
const ENTRY_HEALTH_THRESHOLD: u64 = 0x4000_0002_eeb6_a660;
/// `AutoAcquireLearnPath`, true on what a player learns by levelling.
const ENTRY_LEARN_PATH: u64 = 0x4000_004e_142d_b5e8;
/// `AutoAcquire`, true on what a package hands over whole.
const ENTRY_AUTO_ACQUIRE: u64 = 0x4000_0003_c502_92db;
/// The map of string references a record carries, one per name and tooltip.
const STRING_REFS: u64 = 0x4000_0013_a787_ee87;
/// A class record's display name (`class.pc.*`) or a discipline's short name.
const CLASS_NAME: u64 = 0x4000_0006_a071_4724;
const DISCIPLINE_NAME: u64 = 0x4000_004e_2b4a_ea98;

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
    let mut classes: BTreeMap<String, Fields> = BTreeMap::new();
    let mut disciplines: BTreeMap<String, Fields> = BTreeMap::new();
    let mut names: BTreeMap<u64, String> = BTreeMap::new();
    let mut strings: BTreeMap<u64, u64> = BTreeMap::new();
    for path in gom_paths(&install) {
        let Some(Ok(bytes)) = install.read(&path) else {
            continue;
        };
        if bytes.starts_with(prototype::MAGIC) {
            let Ok(node) = prototype::read(&bytes) else {
                continue;
            };
            visit(
                &node,
                &mut packages,
                &mut classes,
                &mut disciplines,
                &mut names,
                &mut strings,
            );
            continue;
        }
        if !bytes.starts_with(bucket::MAGIC) {
            continue;
        }
        let Ok(nodes) = bucket::read(&bytes) else {
            continue;
        };
        for node in nodes {
            visit(
                &node,
                &mut packages,
                &mut classes,
                &mut disciplines,
                &mut names,
                &mut strings,
            );
        }
    }

    let table = string_table(&install, "en-us", "abl");
    println!(
        "# packages {}, classes {}, disciplines {}, string refs {}, table {}",
        packages.len(),
        classes.len(),
        disciplines.len(),
        strings.len(),
        table.as_ref().map_or(0, |t| t.len())
    );

    for (name, fields) in &packages {
        let Some(Value::Map(entries)) = get(fields, ABL_PACKAGE_ABILITIES_LIST) else {
            continue;
        };
        for (key, value) in entries {
            let Some(id) = reference(key) else { continue };
            let ability = names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| format!("{id:#018x}"));
            let display = strings
                .get(&id)
                .and_then(|string| table.as_ref().and_then(|t| name_of(t, *string)))
                .unwrap_or_default();
            let (level, levels, chance, threshold, learn_path, auto) = match value {
                Value::Object(fields) => {
                    let level = int(fields, ENTRY_LEVEL);
                    let levels = ints(fields, ENTRY_LEVELS);
                    (
                        level,
                        levels,
                        int(fields, ENTRY_CHANCE),
                        int(fields, ENTRY_HEALTH_THRESHOLD),
                        bool_at(fields, ENTRY_LEARN_PATH),
                        bool_at(fields, ENTRY_AUTO_ACQUIRE),
                    )
                }
                _ => (None, vec![], None, None, None, None),
            };
            let first = levels.first().copied().unwrap_or(0);
            let last = levels.last().copied().unwrap_or(0);
            println!(
                "unlock\t{name}\t{}\t{ability}\t{display}\t{}\t{}\t{first}\t{last}\t{}\t{}\t{}",
                level.unwrap_or(-1),
                chance.unwrap_or(-1),
                threshold.unwrap_or(-1),
                learn_path.unwrap_or(false),
                auto.unwrap_or(false),
                levels.len()
            );
        }
    }

    for (name, fields) in &classes {
        let display = string_at(fields, CLASS_NAME);
        println!("class\t{name}\t{display}\t{}", summary(fields));
    }
    for (name, fields) in &disciplines {
        let display = string_at(fields, DISCIPLINE_NAME);
        println!("discipline\t{name}\t{display}\t{}", summary(fields));
    }
}

fn visit(
    node: &fmt_swtor::gom::Node,
    packages: &mut BTreeMap<String, Fields>,
    classes: &mut BTreeMap<String, Fields>,
    disciplines: &mut BTreeMap<String, Fields>,
    names: &mut BTreeMap<u64, String>,
    strings: &mut BTreeMap<u64, u64>,
) {
    names.insert(node.id, node.name.to_string());
    let kind = node.kind().to_string();
    if kind == "abl" {
        if let Ok(fields) = node.decode()
            && let Some(string) = string_ref(&fields, "str.abl")
        {
            strings.insert(node.id, string);
        }
        return;
    }
    if kind != "apc" && kind != "dis" && !node.name.starts_with("class.pc.") {
        return;
    }
    let Ok(fields) = node.decode() else {
        return;
    };
    if kind == "apc" {
        packages.insert(node.name.to_string(), fields);
    } else if node.name.starts_with("class.pc.") {
        classes.insert(node.name.to_string(), fields);
    } else {
        disciplines.insert(node.name.to_string(), fields);
    }
}

/// A string's name: the entry with variant 0.
///
/// A string id's high 32 bits name the string and its low 32 bits a variant
/// of it (`fmt_swtor::stb`): variant 0 is the name, 1 the description, and
/// the ability table holds others such as 257, a message shown when the
/// ability cannot be used.
fn name_of(table: &[stb::Entry<'_>], id: u64) -> Option<String> {
    let found = stb::lookup(table, id);
    let name = found
        .iter()
        .find(|entry| entry.id & 0xffff_ffff == 0)
        .or_else(|| found.first())?;
    Some(name.text.to_string())
}

/// The string id a record names a table's text by, from the map of
/// `Int(key) => { Int(id), Str("str.abl"), … }` entries it carries.
///
/// The entry's own `Int` is the string id; the map's key is a different
/// number, so it is the inner field that is read.
fn string_ref(fields: &Fields, table: &str) -> Option<u64> {
    let Some(Value::Map(entries)) = get(fields, STRING_REFS) else {
        return None;
    };
    for (_, value) in entries {
        let Value::Object(inner) = value else {
            continue;
        };
        let named = inner.iter().any(|f| match &f.value {
            Value::Str(name) => name == table,
            _ => false,
        });
        if !named {
            continue;
        }
        let id = inner.iter().find_map(|f| match f.value {
            Value::Int(id) if id > 0 => Some(id as u64),
            _ => None,
        });
        if id.is_some() {
            return id;
        }
    }
    None
}

/// Every bucket and prototype file the install's object index names.
///
/// The index is `PINF` and `PBCK`, which name every object and its kind and
/// every bucket file, so this reads 11,749 files instead of opening all
/// 812,754 entries: the same route `tor gom` takes, and far kinder to the
/// page cache than a sweep of the whole install.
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

fn string_table(
    install: &Install,
    language: &str,
    table: &str,
) -> Option<Vec<stb::Entry<'static>>> {
    let bytes = match install.read(&stb::path(language, table)) {
        Some(Ok(bytes)) => bytes.into_owned(),
        _ => return None,
    };
    // The entries borrow the bytes, so hand back entries over a leaked copy:
    // this example is a one-shot report, and the table lives for its run.
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    stb::read(bytes).ok()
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

fn string_at(fields: &Fields, id: u64) -> String {
    match get(fields, id) {
        Some(Value::Str(s)) => s.clone(),
        _ => String::new(),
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

fn bool_at(fields: &[Field], id: u64) -> Option<bool> {
    fields
        .iter()
        .find(|f| f.id == id)
        .and_then(|f| match f.value {
            Value::Bool(v) => Some(v),
            _ => None,
        })
}

/// A record's fields as newline-free `id=value` pairs, for a shallow look.
fn summary(fields: &Fields) -> String {
    fields
        .fields
        .iter()
        .map(|f| {
            let value = match &f.value {
                Value::Int(v) | Value::Enum(v) => v.to_string(),
                Value::Float(v) => format!("{v}"),
                Value::Bool(v) => v.to_string(),
                Value::Str(s) => s.clone(),
                Value::Ref(id) | Value::Ref2(id) => format!("ref {id:#x}"),
                Value::List(items) => format!("list of {}", items.len()),
                Value::Map(items) => format!("map of {}", items.len()),
                Value::Object(items) => format!("object of {}", items.len()),
                Value::Vec3(v) => format!("{v:?}"),
                Value::Time(v) => v.to_string(),
            };
            let name = known::name(f.id)
                .map(|n| format!("({n})"))
                .unwrap_or_default();
            format!("{:#x}{name}={value}", f.id)
        })
        .collect::<Vec<_>>()
        .join(" ")
}
