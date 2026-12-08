//! Which of an area's models carry several levels of detail as separate
//! meshes (names ending `_l0`, `_l1`, ... or `_lod1`, ...), and how many
//! drawn vertices the extra levels add over the placements.
//!
//! cargo run --release -p cli --example lod_survey -- <area id>

use std::collections::{BTreeMap, HashMap};

fn lod_of(name: &str) -> Option<(String, u32)> {
    let lower = name.to_ascii_lowercase();
    for tag in ["_lod", "_l"] {
        if let Some(at) = lower.rfind(tag) {
            let digits = &lower[at + tag.len()..];
            if !digits.is_empty() && digits.len() <= 2 && digits.bytes().all(|b| b.is_ascii_digit())
            {
                return Some((lower[..at].to_string(), digits.parse().ok()?));
            }
        }
    }
    None
}

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: lod_survey <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, &id).expect("area");
    let (_, placed, _) = swtor_world::areas::area_models_from(&install, &parsed).expect("models");
    let mut per_model: HashMap<String, (usize, usize, usize)> = HashMap::new(); // placements, all verts, lod0+plain verts
    let mut suffixes: BTreeMap<String, usize> = BTreeMap::new();
    for p in &placed {
        let e = per_model.entry(p.path.clone()).or_insert_with(|| {
            let (mut all, mut keep) = (0, 0);
            for m in p
                .model
                .meshes
                .iter()
                .filter(|m| swtor_world::models::drawn(m))
            {
                all += m.vertices.len();
                match lod_of(&m.name) {
                    Some((_, 0)) | None => keep += m.vertices.len(),
                    Some(_) => {}
                }
            }
            (0, all, keep)
        });
        e.0 += 1;
    }
    let mut with_lods = 0;
    for p in per_model.keys() {
        let model = &placed.iter().find(|x| &x.path == p).unwrap().model;
        let names: Vec<&str> = model.meshes.iter().map(|m| m.name.as_str()).collect();
        let lods: Vec<u32> = names
            .iter()
            .filter_map(|n| lod_of(n).map(|l| l.1))
            .collect();
        if lods.iter().any(|&l| l > 0) {
            with_lods += 1;
            for n in &names {
                if let Some((_, l)) = lod_of(n) {
                    *suffixes.entry(format!("level {l}")).or_default() += 1;
                }
            }
        }
    }
    let (total, keep): (usize, usize) = per_model
        .values()
        .fold((0, 0), |(t, k), (n, all, kp)| (t + n * all, k + n * kp));
    println!(
        "{} placements of {} models; {with_lods} models carry LOD meshes {suffixes:?}",
        placed.len(),
        per_model.len()
    );
    println!(
        "drawn vertices over all placements: {total}; with only level 0: {keep} ({:.0}%)",
        100.0 * keep as f64 / total.max(1) as f64
    );
    let mut top: Vec<(&String, &(usize, usize, usize))> =
        per_model.iter().filter(|(_, v)| v.1 > v.2).collect();
    top.sort_by_key(|(_, v)| std::cmp::Reverse(v.0 * (v.1 - v.2)));
    for (p, (n, all, keep)) in top.iter().take(10) {
        println!("  {n:5} x {all:6} -> {keep:6} verts  {p}");
    }
}
