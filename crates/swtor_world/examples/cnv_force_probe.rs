//! Looks for the amount of light or dark side points a conversation choice
//! gives. For every node with a side (`cnv::FORCE_REWARD`), it counts each
//! field id the node carries and the values of its number fields, next to
//! how often the same field appears on nodes without a side. A field that
//! comes mostly with a side, holding numbers, would be the amount.
//!
//! Run: `OPENHERO_GAME_DIR=<install> cargo run -p swtor_world --release
//! --example cnv_force_probe`

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use fmt_swtor::cnv;
use fmt_swtor::gom::fields::{Field, Value};
use fmt_swtor::gom::prototype;
use tor_vfs::Install;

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

fn main() {
    let root = std::env::var("OPENHERO_GAME_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(Install::find)
        .expect("no game install found; set OPENHERO_GAME_DIR");
    let install = Install::open(&root).expect("install");
    let (mut sided, mut plain) = (0usize, 0usize);
    let mut with_side: HashMap<u64, usize> = HashMap::new();
    let mut without: HashMap<u64, usize> = HashMap::new();
    let mut values: HashMap<u64, BTreeMap<String, usize>> = HashMap::new();
    let mut examples: Vec<String> = vec![];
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
        let mut raw = vec![];
        nodes_in(&fields.fields, &mut raw);
        for node in raw {
            let side = matches!(get(node, cnv::FORCE_REWARD), Some(Value::Enum(2 | 3)));
            if side {
                sided += 1;
                if examples.len() < 3 {
                    examples.push(format!("{node:?}").chars().take(1500).collect());
                }
            } else {
                plain += 1;
            }
            for f in node {
                *if side { &mut with_side } else { &mut without }
                    .entry(f.id)
                    .or_default() += 1;
                if side {
                    let v = match &f.value {
                        Value::Int(n) => Some(format!("Int({n})")),
                        Value::Float(x) => Some(format!("Float({x})")),
                        Value::Enum(n) => Some(format!("Enum({n})")),
                        _ => None,
                    };
                    if let Some(v) = v {
                        *values.entry(f.id).or_default().entry(v).or_default() += 1;
                    }
                }
            }
        }
    }
    println!("nodes with a side: {sided}, without: {plain}");
    let mut ids: Vec<_> = with_side.iter().collect();
    ids.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    for (id, n) in ids {
        let other = without.get(id).copied().unwrap_or(0);
        let vals: Vec<String> = values
            .get(id)
            .map(|m| {
                let mut v: Vec<_> = m.iter().collect();
                v.sort_by_key(|(_, c)| std::cmp::Reverse(**c));
                v.into_iter()
                    .take(8)
                    .map(|(k, c)| format!("{k} x{c}"))
                    .collect()
            })
            .unwrap_or_default();
        println!("{id:#018x}: on {n} sided / {other} plain nodes; values {vals:?}");
    }
    for e in examples {
        println!("example: {e}");
    }
}
