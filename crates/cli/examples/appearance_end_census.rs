//! Counts how the client would end the effects each appearance script plays.
//!
//! An appearance ends right after its steps run, unless it waits on a caster
//! animation or a projectile. When it ends, an effect without a master
//! timeout is removed at once. This tool sorts every `epp.` script by what it
//! waits on, and counts the effects it plays by whether they have a master
//! timeout. Pass `--list` to print every script that waits on nothing and
//! plays an effect without a timeout.
//!
//! cargo run --release -p cli --example appearance_end_census [-- --list]

use fmt_swtor::gom::epp;
use std::collections::{BTreeMap, HashMap};

fn main() {
    let list = std::env::args().any(|a| a == "--list");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::with_abilities(&install);
    // `with_abilities` also indexes the `epp.` scripts abilities name.
    let names = catalog.names_starting_with("epp.");
    // Effect name -> (resolved, has master timeout, master timer type).
    let mut fx_cache: HashMap<String, Option<(bool, String)>> = HashMap::new();
    let mut table: BTreeMap<(&'static str, &'static str), (usize, usize)> = BTreeMap::new();
    let mut scripts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut listed = Vec::new();
    let mut handles: BTreeMap<(&'static str, &'static str), usize> = BTreeMap::new();
    let mut stop_handles: usize = 0;
    for name in &names {
        let Ok(fields) = catalog.fields_by_name(&install, name) else { continue };
        let s = epp::read(&fields.fields);
        let caster_anim = s
            .actions
            .iter()
            .any(|a| a.who == epp::Who::Caster && !a.overlay);
        let projectile = s
            .effects
            .iter()
            .any(|e| e.projectile_speed.is_some() || e.projectile_constant_time.is_some());
        let wait = match (caster_anim, projectile) {
            (true, true) => "animation and projectile",
            (true, false) => "caster animation",
            (false, true) => "projectile",
            (false, false) => "nothing",
        };
        *scripts.entry(wait).or_default() += 1;
        let mut untimed_here = Vec::new();
        for e in &s.effects {
            if e.fx.is_empty() {
                continue;
            }
            let info = fx_cache
                .entry(e.fx.to_ascii_lowercase())
                .or_insert_with(|| {
                    swtor_world::fx::resolve(&install, &e.fx, false)
                        .map(|r| (r.master_timeout > 0.0, format!("{:?}", r.master_timer_type)))
                })
                .clone();
            let kind = match &info {
                None => "effect not found",
                Some((true, _)) => "has master timeout",
                Some((false, t)) if t == "OneShot" => "no timeout, ONESHOT master",
                Some((false, _)) => "no timeout",
            };
            let row = table.entry((wait, kind)).or_default();
            row.0 += 1;
            if kind == "no timeout" || kind == "no timeout, ONESHOT master" {
                untimed_here.push(e.fx.clone());
            }
            if e.is_looping {
                row.1 += 1;
            }
            if (kind == "no timeout" || kind == "no timeout, ONESHOT master") && wait == "nothing" {
                let h = if e.handle.as_deref().is_some_and(|h| !h.is_empty()) { "with handle" } else { "no handle" };
                let l = if e.is_looping { "looping" } else { "not looping" };
                *handles.entry((h, l)).or_default() += 1;
            }
        }
        stop_handles += s.stop_effects.len();
        if wait == "nothing" && !untimed_here.is_empty() {
            listed.push((name.clone(), untimed_here));
        }
    }
    println!("{} appearance scripts, {} distinct effects", names.len(), fx_cache.len());
    println!("\nScripts by what they wait on:");
    for (k, n) in &scripts {
        println!("  {n:6}  {k}");
    }
    println!("\nEffect plays by what the script waits on and the effect's master timeout (plays, of which looping):");
    for ((w, k), (n, l)) in &table {
        println!("  {n:6} {l:6}  {w:26} {k}");
    }
    println!("\nUntimed effects in scripts that wait on nothing, by handle and looping:");
    for ((h, l), n) in &handles {
        println!("  {n:6}  {h}, {l}");
    }
    println!("{stop_handles} StopFX commands in all scripts");
    println!(
        "\n{} scripts wait on nothing and play at least one effect without a master timeout.",
        listed.len()
    );
    if list {
        for (n, fx) in &listed {
            println!("  {n}: {}", fx.join(", "));
        }
    }
}
