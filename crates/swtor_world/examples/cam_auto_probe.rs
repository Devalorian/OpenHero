//! The `cam.auto.*` camera templates that `auto.<TYPE>` shots use, and one
//! stage's camera redirects.
//!
//! Usage: `cam_auto_probe [<template name> ...]`. With no names it lists
//! every game object whose name starts `cam.`. With names it prints each
//! one's fields.
use swtor_world::catalog::PrototypeCatalog;

fn show(v: &fmt_swtor::gom::fields::Value, depth: usize) -> String {
    use fmt_swtor::gom::fields::Value;
    let pad = "  ".repeat(depth);
    match v {
        Value::Object(fields) => fields
            .iter()
            .map(|f| format!("\n{pad}  {:016x} = {}", f.id, show(&f.value, depth + 1)))
            .collect(),
        Value::List(items) => items
            .iter()
            .map(|i| format!("\n{pad}  - {}", show(i, depth + 1)))
            .collect(),
        Value::Map(entries) => entries
            .iter()
            .map(|(k, v)| {
                format!(
                    "\n{pad}  [{}] => {}",
                    show(k, depth + 1),
                    show(v, depth + 1)
                )
            })
            .collect(),
        other => format!("{other:?}"),
    }
}

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let catalog = PrototypeCatalog::new(&install);
    let names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        let prefix = std::env::var("CAM_PREFIX").unwrap_or_else(|_| "cam.".into());
        let mut all = catalog.names_starting_with(&prefix);
        if let Ok(word) = std::env::var("CAM_HAS") {
            all.retain(|n| n.to_ascii_lowercase().contains(&word));
        }
        all.sort();
        println!("{} objects named {prefix}*", all.len());
        for n in all.iter().take(200) {
            println!("{n}");
        }
        return;
    }
    for n in names {
        match catalog.fields_by_name(&install, &n) {
            Ok(f) => {
                println!("== {n}");
                for field in &f.fields {
                    println!("{:016x} = {}", field.id, show(&field.value, 0));
                }
            }
            Err(e) => println!("== {n}: {e}"),
        }
    }
}
