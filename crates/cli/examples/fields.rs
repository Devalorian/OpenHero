//! A census of every field the game objects use, and which of them we
//! understand.
//!
//! The game objects are the GOM's records: abilities, effects, NPCs, items,
//! spawners, conversations, tables and the rest. This tool decodes every one
//! of them and counts each field id it meets, at every depth (fields inside
//! embedded objects, lists and maps count too). For each field it notes:
//!
//! - how many objects use it, and of which kinds (`abl`, `npc`, ...);
//! - the value types it is stored as;
//! - a few sample values, and the smallest and largest number seen;
//! - its name, when the swtor-dx12-emu field list has one;
//! - whether OpenHero's code or data mention its id.
//!
//! A field is "understood" here when our code or data mention its id. A
//! field with a name that our code never mentions is known to the emu but not
//! to us. A field with no name at all is a true unknown.
//!
//! ```text
//! OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example fields -- \
//!     <GomFields.kt> <OpenHero checkout> <output folder>
//! ```
//!
//! It writes `fields.csv` (every field) and `fields-report.txt` (the summary).
//! Memory stays small: one bucket is decoded at a time, and each field keeps
//! at most a few samples.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use fmt_swtor::gom::fields::{Field, Value};
use fmt_swtor::gom::{bucket, pack, prototype};
use tor_vfs::Install;

const SAMPLES: usize = 3;
const DISTINCT_CAP: usize = 64;
const TOP: usize = 80;

#[derive(Default)]
struct Stat {
    /// Objects that use the field at least once.
    objects: u64,
    /// Every time the field appears, at any depth.
    uses: u64,
    /// Uses at the top level of an object, as opposed to nested.
    top_level: u64,
    types: BTreeMap<u8, u64>,
    kinds: HashMap<String, u64>,
    samples: Vec<String>,
    distinct: HashSet<String>,
    distinct_capped: bool,
    min: Option<f64>,
    max: Option<f64>,
    example_object: String,
}

fn kind_of(name: &str) -> &str {
    if name.contains('.') {
        name.split('.').next().unwrap_or("")
    } else {
        "table"
    }
}

fn short(v: &Value) -> String {
    match v {
        Value::Str(s) => {
            let cut = s.floor_char_boundary(40);
            if cut < s.len() {
                format!("{:?}...", &s[..cut])
            } else {
                format!("{s:?}")
            }
        }
        Value::List(items) => format!("list[{}]", items.len()),
        Value::Map(entries) => format!("map[{}]", entries.len()),
        Value::Object(fields) => format!("object[{}]", fields.len()),
        Value::Ref(x) => format!("ref {x:016x}"),
        Value::Ref2(x) => format!("ref2 {x:016x}"),
        Value::Int(x) => x.to_string(),
        Value::Enum(x) => format!("enum {x}"),
        Value::Time(x) => format!("time {x}"),
        Value::Bool(b) => b.to_string(),
        Value::Float(f) => format!("{f}"),
        Value::Vec3(v) => format!("({}, {}, {})", v[0], v[1], v[2]),
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Int(x) | Value::Enum(x) | Value::Time(x) => Some(*x as f64),
        Value::Float(f) => Some(*f as f64),
        Value::Bool(b) => Some(*b as u8 as f64),
        _ => None,
    }
}

struct Census {
    stats: HashMap<u64, Stat>,
    objects: u64,
    failed: u64,
    failed_by_kind: BTreeMap<String, u64>,
    by_kind: BTreeMap<String, u64>,
}

impl Census {
    fn note(&mut self, f: &Field, top: bool, kind: &str, object: &str, seen: &mut HashSet<u64>) {
        let s = self.stats.entry(f.id).or_default();
        s.uses += 1;
        if top {
            s.top_level += 1;
        }
        *s.types.entry(f.kind).or_default() += 1;
        if seen.insert(f.id) {
            s.objects += 1;
            *s.kinds.entry(kind.to_string()).or_default() += 1;
            if s.example_object.is_empty() {
                s.example_object = object.to_string();
            }
        }
        let text = short(&f.value);
        if !s.distinct_capped {
            s.distinct.insert(text.clone());
            if s.distinct.len() > DISTINCT_CAP {
                s.distinct_capped = true;
                s.distinct = HashSet::new();
            }
        }
        if s.samples.len() < SAMPLES && !s.samples.contains(&text) {
            s.samples.push(text);
        }
        if let Some(n) = number(&f.value) {
            s.min = Some(s.min.map_or(n, |m| m.min(n)));
            s.max = Some(s.max.map_or(n, |m| m.max(n)));
        }
        self.walk_value(&f.value, kind, object, seen);
    }

    fn walk_value(&mut self, v: &Value, kind: &str, object: &str, seen: &mut HashSet<u64>) {
        match v {
            Value::Object(fields) => {
                for f in fields {
                    self.note(f, false, kind, object, seen);
                }
            }
            Value::List(items) => {
                for item in items {
                    self.walk_value(item, kind, object, seen);
                }
            }
            Value::Map(entries) => {
                for (k, v) in entries {
                    self.walk_value(k, kind, object, seen);
                    self.walk_value(v, kind, object, seen);
                }
            }
            _ => {}
        }
    }

    fn object(&mut self, node: &fmt_swtor::gom::Node) {
        self.objects += 1;
        let kind = kind_of(node.name).to_string();
        *self.by_kind.entry(kind.clone()).or_default() += 1;
        let Ok(decoded) = node.decode() else {
            self.failed += 1;
            *self.failed_by_kind.entry(kind).or_default() += 1;
            return;
        };
        let mut seen = HashSet::new();
        for f in &decoded.fields {
            self.note(f, true, &kind, node.name, &mut seen);
        }
    }
}

/// `const val <name> = <decimal>L`, from the emu's generated field list.
fn emu_names(path: &Path) -> HashMap<u64, String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("cannot read {}: {e}", path.display());
        std::process::exit(1)
    });
    let mut out = HashMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("const val ") else {
            continue;
        };
        let Some((name, value)) = rest.split_once(" = ") else {
            continue;
        };
        let value = value.trim().trim_end_matches('L');
        let id = value
            .parse::<u64>()
            .ok()
            .or_else(|| value.parse::<i64>().ok().map(|x| x as u64));
        if let Some(id) = id {
            out.insert(id, name.to_string());
        }
    }
    out
}

/// Every 64-bit id OpenHero's source and data mention, written in hex
/// (`0x4000_0000_3d2e_41fe`) or in decimal (`4611686019802843646`).
fn mentioned_ids(root: &Path) -> HashSet<u64> {
    fn scan(text: &str, out: &mut HashSet<u64>) {
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'0' && i + 1 < b.len() && (b[i + 1] == b'x' || b[i + 1] == b'X') {
                let mut j = i + 2;
                let mut digits = String::new();
                while j < b.len() && (b[j].is_ascii_hexdigit() || b[j] == b'_') {
                    if b[j] != b'_' {
                        digits.push(b[j] as char);
                    }
                    j += 1;
                }
                if digits.len() >= 9
                    && digits.len() <= 16
                    && let Ok(v) = u64::from_str_radix(&digits, 16)
                {
                    out.insert(v);
                }
                i = j;
            } else if b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
                let mut j = i;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j - i >= 10
                    && let Ok(v) = text[i..j].parse::<u64>()
                {
                    out.insert(v);
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    fn walk(dir: &Path, out: &mut HashSet<u64>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name();
            let name = name.to_string_lossy();
            if p.is_dir() {
                if name.starts_with("target") || name.starts_with('.') || name == "third_party" {
                    continue;
                }
                walk(&p, out);
            } else if matches!(
                p.extension().and_then(|x| x.to_str()),
                Some("rs" | "txt" | "toml" | "ron" | "csv")
            ) && let Ok(text) = std::fs::read_to_string(&p)
            {
                scan(&text, out);
            }
        }
    }
    let mut out = HashSet::new();
    walk(&root.join("crates"), &mut out);
    walk(&root.join("data"), &mut out);
    out
}

fn type_name(t: u8) -> &'static str {
    match t {
        1 => "ref",
        2 => "int",
        3 => "bool",
        4 => "float",
        5 => "enum",
        6 => "string",
        7 => "list",
        8 => "map",
        9 => "object",
        0x0f => "ref2",
        0x12 => "vec3",
        0x14 => "time",
        _ => "?",
    }
}

fn types_text(s: &Stat) -> String {
    s.types
        .keys()
        .map(|t| type_name(*t))
        .collect::<Vec<_>>()
        .join("/")
}

fn kinds_text(s: &Stat, n: usize) -> String {
    let mut k: Vec<_> = s.kinds.iter().collect();
    k.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let mut parts: Vec<String> = k.iter().take(n).map(|(k, c)| format!("{k} {c}")).collect();
    if k.len() > n {
        parts.push(format!("+{} kinds", k.len() - n));
    }
    parts.join(", ")
}

fn values_text(s: &Stat) -> String {
    let distinct = if s.distinct_capped {
        format!(">{DISTINCT_CAP} values")
    } else {
        format!("{} values", s.distinct.len())
    };
    let range = match (s.min, s.max) {
        (Some(a), Some(b)) if a != b => format!(", {a}..{b}"),
        _ => String::new(),
    };
    format!("{distinct}{range}: {}", s.samples.join(" | "))
}

fn csv(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        eprintln!("usage: fields <GomFields.kt> <OpenHero checkout> <output folder>");
        std::process::exit(2);
    }
    let names = emu_names(Path::new(&args[0]));
    let mentioned = mentioned_ids(Path::new(&args[1]));
    let out_dir = Path::new(&args[2]);
    std::fs::create_dir_all(out_dir).expect("output folder");
    eprintln!(
        "{} names from the emu list, {} ids mentioned in OpenHero",
        names.len(),
        mentioned.len()
    );

    let root = Install::find().unwrap_or_else(|| {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1)
    });
    let i = Install::open(&root).expect("open install");

    // The object index names every bucket and prototype file.
    let (mut pinf, mut pbck) = (None, None);
    for (h, l) in i.iter() {
        let archive = i
            .archive_path(l.archive)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !archive.starts_with("swtor_main_global") {
            continue;
        }
        match i.read_hash_prefix(*h, 4) {
            Some(Ok(p)) if p.starts_with(b"PINF") => pinf = Some(*h),
            Some(Ok(p)) if p.starts_with(b"PBCK") => pbck = Some(*h),
            _ => {}
        }
    }
    let objects = pack::objects(&i.read_hash(pinf.expect("PINF")).unwrap().unwrap()).unwrap();
    let buckets = pack::buckets(&i.read_hash(pbck.expect("PBCK")).unwrap().unwrap()).unwrap();

    let mut c = Census {
        stats: HashMap::new(),
        objects: 0,
        failed: 0,
        failed_by_kind: BTreeMap::new(),
        by_kind: BTreeMap::new(),
    };
    let limit: usize = std::env::var("FIELDS_BUCKETS")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(usize::MAX);
    for (n, name) in buckets.iter().take(limit).enumerate() {
        if let Some(Ok(bytes)) = i.read(&pack::bucket_path(name)) {
            for node in bucket::read(&bytes).unwrap_or_default() {
                c.object(&node);
            }
        }
        if n % 100 == 0 {
            eprintln!("bucket {n}/{}: {} objects", buckets.len(), c.objects);
        }
    }
    let protos: Vec<_> = objects.iter().filter(|o| o.is_prototype()).collect();
    for o in protos.iter().take(if limit == usize::MAX {
        usize::MAX
    } else {
        limit * 10
    }) {
        if let Some(Ok(bytes)) = i.read(&pack::prototype_path(o.id))
            && let Ok(node) = prototype::read(&bytes)
        {
            c.object(&node);
        }
    }
    eprintln!("{} objects, {} failed to decode", c.objects, c.failed);

    // Every field, sorted by how many objects use it.
    let mut all: Vec<(&u64, &Stat)> = c.stats.iter().collect();
    all.sort_by(|a, b| b.1.objects.cmp(&a.1.objects).then(a.0.cmp(b.0)));

    let mut table = String::from(
        "id_hex,id_dec,name,mentioned,objects,uses,top_level,types,kinds,values,example_object\n",
    );
    for (id, s) in &all {
        let _ = writeln!(
            table,
            "{id:016x},{id},{},{},{},{},{},{},{},{},{}",
            names.get(id).map(String::as_str).unwrap_or(""),
            mentioned.contains(id),
            s.objects,
            s.uses,
            s.top_level,
            types_text(s),
            csv(&kinds_text(s, 6)),
            csv(&values_text(s)),
            csv(&s.example_object)
        );
    }
    std::fs::write(out_dir.join("fields.csv"), table).expect("write csv");

    // The summary.
    let class = |id: &u64| (names.contains_key(id), mentioned.contains(id));
    let mut r = String::new();
    let _ = writeln!(
        r,
        "Game objects read: {}. Objects that failed to decode: {}. Distinct field ids: {}.\n",
        c.objects,
        c.failed,
        all.len()
    );
    let _ = writeln!(r, "Decode failures by kind: {:?}\n", c.failed_by_kind);
    let mut groups: BTreeMap<(bool, bool), (u64, u64)> = BTreeMap::new();
    for (id, s) in &all {
        let g = groups.entry(class(id)).or_default();
        g.0 += 1;
        g.1 += s.uses;
    }
    let _ = writeln!(r, "Fields by what we know about them (fields, total uses):");
    for ((named, used), (n, uses)) in &groups {
        let label = match (named, used) {
            (_, true) => "mentioned by OpenHero",
            (true, false) => "named by the emu, not mentioned by OpenHero",
            (false, false) => "no name and not mentioned (true unknowns)",
        };
        let _ = writeln!(r, "  {label}: {n} fields, {uses} uses");
    }

    // Per object kind: how many of the fields it uses we read.
    let _ = writeln!(
        r,
        "\nPer object kind (objects; fields used; mentioned; named only; unknown):"
    );
    let mut per_kind: BTreeMap<String, [u64; 4]> = BTreeMap::new();
    for (id, s) in &all {
        for k in s.kinds.keys() {
            let e = per_kind.entry(k.clone()).or_default();
            e[0] += 1;
            match class(id) {
                (_, true) => e[1] += 1,
                (true, false) => e[2] += 1,
                _ => e[3] += 1,
            }
        }
    }
    let mut kinds: Vec<_> = c.by_kind.iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in kinds {
        let e = per_kind.get(k).copied().unwrap_or_default();
        let _ = writeln!(
            r,
            "  {k:<8} {n:>7} objects; {:>5} fields; {:>4} mentioned; {:>5} named only; {:>5} unknown",
            e[0], e[1], e[2], e[3]
        );
    }

    let section = |title: &str, want: (bool, bool), r: &mut String| {
        let _ = writeln!(r, "\n{title}");
        for (id, s) in all.iter().filter(|(id, _)| class(id) == want).take(TOP) {
            let _ = writeln!(
                r,
                "  {id:016x} {:<40} {:>7} obj  {:<12} [{}]  {}",
                names.get(id).map(String::as_str).unwrap_or("-"),
                s.objects,
                types_text(s),
                kinds_text(s, 3),
                values_text(s)
            );
        }
    };
    section(
        &format!("The {TOP} most used fields with no name that OpenHero does not mention:"),
        (false, false),
        &mut r,
    );
    section(
        &format!("The {TOP} most used fields the emu names that OpenHero does not mention:"),
        (true, false),
        &mut r,
    );
    let mut by_kind = String::new();
    let mut ks: Vec<_> = c.by_kind.iter().filter(|(_, n)| **n >= 40).collect();
    ks.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in ks {
        let _ = writeln!(
            by_kind,
            "\n== {k} ({n} objects): fields OpenHero does not mention, most used first"
        );
        for (id, s) in all
            .iter()
            .filter(|(id, s)| !mentioned.contains(id) && s.kinds.contains_key(k.as_str()))
        {
            let _ = writeln!(
                by_kind,
                "  {id:016x} {:<44} {:>7} {:<8} {}",
                names.get(id).map(String::as_str).unwrap_or("-"),
                s.kinds[k.as_str()],
                types_text(s),
                values_text(s).chars().take(90).collect::<String>()
            );
        }
    }
    std::fs::write(out_dir.join("fields-by-kind.txt"), by_kind).expect("write by kind");
    std::fs::write(out_dir.join("fields-report.txt"), r).expect("write report");
    eprintln!("wrote {}", out_dir.display());
}
