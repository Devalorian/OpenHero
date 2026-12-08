//! Looks for the gender condition in conversation nodes' condition streams.
//!
//! The class ids in a node's condition stream (`cnv::CONDITION_STREAM`) were
//! named by pairing each node's `Is Class` track condition with the one
//! class id its stream holds. This probe does the same for gender. For
//! every node whose cinematic tracks carry an `Is Gender` condition, it
//! counts the stream's items that are not class ids, by the gender the
//! track names. It also counts every stream item kind across the install,
//! and the streams' shapes, with class ids as C, gender ids as F and M,
//! other ids as R and small numbers as themselves.
//!
//! Run: `OPENHERO_GAME_DIR=<install> cargo run -p swtor_world --release
//! --example cnv_gender_probe`

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use fmt_swtor::cnv;
use fmt_swtor::gom::fields::{Field, Value};
use fmt_swtor::gom::prototype;
use tor_vfs::Install;

const CLASS_REFS: [u64; 8] = [
    cnv::CLASS_REF_JEDI_KNIGHT,
    cnv::CLASS_REF_JEDI_WIZARD,
    cnv::CLASS_REF_TROOPER,
    cnv::CLASS_REF_SMUGGLER,
    cnv::CLASS_REF_SITH_WARRIOR,
    cnv::CLASS_REF_SITH_SORCERER,
    cnv::CLASS_REF_BOUNTY_HUNTER,
    cnv::CLASS_REF_SPY,
];

fn get(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn nodes_in<'a>(fields: &'a [Field], out: &mut Vec<&'a [Field]>) {
    for top in fields {
        let Value::Map(entries) = &top.value else {
            continue;
        };
        if top.id == cnv::LINKS || top.id == cnv::ROOT {
            continue;
        }
        for (_, v) in entries {
            if let Value::Object(f) = v
                && get(f, cnv::NEXT).is_some()
            {
                out.push(f.as_slice());
            }
        }
    }
}

/// A short name for a stream item: a reference by its id, anything else
/// by its kind and value.
fn item_name(item: &Value) -> String {
    match item {
        Value::Ref(id) | Value::Ref2(id) => format!("ref {id:#018x}"),
        other => {
            let text = format!("{other:?}");
            text.chars().take(60).collect()
        }
    }
}

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(Install::find)
        .expect("no game install found; set OPENHERO_GAME_DIR");
    let install = Install::open(&root).expect("install");
    let mut by_gender: BTreeMap<String, HashMap<String, usize>> = BTreeMap::new();
    let mut gender_nodes: BTreeMap<String, usize> = BTreeMap::new();
    let mut all_items: HashMap<String, usize> = HashMap::new();
    let mut streams = 0usize;
    let mut shapes: HashMap<String, usize> = HashMap::new();
    let mut conversations = 0usize;
    for h in &install.sweep_order() {
        let Some(Ok(head)) = install.read_hash_prefix(*h, 4) else {
            continue;
        };
        if &head[..] != prototype::MAGIC {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(*h) else {
            continue;
        };
        let Ok(proto) = prototype::read(&bytes) else {
            continue;
        };
        if proto.kind() != "cnv" {
            continue;
        }
        let Ok(fields) = proto.decode() else {
            continue;
        };
        let Some(conversation) = cnv::read(&fields) else {
            continue;
        };
        conversations += 1;
        let mut raw = vec![];
        nodes_in(&fields.fields, &mut raw);
        let mut stream_of: HashMap<i64, Vec<String>> = HashMap::new();
        for node in raw {
            let Some(Value::Int(id)) = get(node, cnv::NODE_ID).cloned() else {
                continue;
            };
            let Some(Value::List(items)) = get(node, cnv::CONDITION_STREAM) else {
                continue;
            };
            streams += 1;
            // The stream's shape: each item by a short name, with class and
            // gender ids named, other ids marked, and numbers kept.
            let shape: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::Ref(id) | Value::Ref2(id) if CLASS_REFS.contains(id) => "C".to_string(),
                    Value::Ref(id) | Value::Ref2(id) if *id == cnv::GENDER_REF_FEMALE => {
                        "F".to_string()
                    }
                    Value::Ref(id) | Value::Ref2(id) if *id == cnv::GENDER_REF_MALE => {
                        "M".to_string()
                    }
                    Value::Ref(id) | Value::Ref2(id) if *id < 0x100 => format!("{id}"),
                    Value::Ref(_) | Value::Ref2(_) => "R".to_string(),
                    other => format!("{other:?}").chars().take(12).collect(),
                })
                .collect();
            *shapes.entry(shape.join(" ")).or_default() += 1;
            let mut names = vec![];
            for item in items {
                let is_class =
                    matches!(item, Value::Ref(id) | Value::Ref2(id) if CLASS_REFS.contains(id));
                let name = if is_class {
                    "class ref".to_string()
                } else {
                    item_name(item)
                };
                *all_items.entry(name.clone()).or_default() += 1;
                if !is_class {
                    names.push(name);
                }
            }
            stream_of.insert(id, names);
        }
        for node in &conversation.nodes {
            for t in &node.timelines {
                for c in &t.conditions {
                    if c.kind != "Is Gender" {
                        continue;
                    }
                    let gender = c.arg.to_ascii_lowercase();
                    *gender_nodes.entry(gender.clone()).or_default() += 1;
                    let counts = by_gender.entry(gender).or_default();
                    for name in stream_of.get(&node.id).into_iter().flatten() {
                        *counts.entry(name.clone()).or_default() += 1;
                    }
                }
            }
        }
    }
    println!("{conversations} conversations, {streams} nodes with a condition stream");
    let mut items: Vec<_> = all_items.into_iter().collect();
    items.sort_by_key(|a| std::cmp::Reverse(a.1));
    println!("most common stream items:");
    for (name, n) in items.iter().take(40) {
        println!("  {n:>7}  {name}");
    }
    let mut shapes: Vec<_> = shapes.into_iter().collect();
    shapes.sort_by_key(|a| std::cmp::Reverse(a.1));
    println!("{} stream shapes; the most common:", shapes.len());
    for (shape, n) in shapes.iter().take(45) {
        println!("  {n:>7}  {shape}");
    }
    for (gender, counts) in &by_gender {
        println!(
            "Is Gender {gender}: {} track conditions; their nodes' other stream items:",
            gender_nodes[gender]
        );
        let mut counts: Vec<_> = counts.iter().collect();
        counts.sort_by(|a, b| b.1.cmp(a.1));
        for (name, n) in counts.iter().take(12) {
            println!("  {n:>7}  {name}");
        }
    }
}
