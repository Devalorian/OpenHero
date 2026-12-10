//! Lists the sound dummies the scripts of some abilities play, with the
//! sound nodes `swtor_world::fx::resolve_sound_dummy` builds for each.
//!
//! cargo run --release -p cli --example sound_dummy_check -- abl.some.ability ...

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--events") {
        return print_events(&root, &args[1..]);
    }
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::with_abilities(&install);
    let source = swtor_world::catalog::InstallSource { catalog: &catalog, install: &install };
    for name in std::env::args().skip(1) {
        let Ok(fields) = catalog.fields_by_name(&install, &name) else { continue };
        let ability = swtor_world::abilities::Ability::from_record(&name, &fields).with_effects(&source);
        println!("== {name}");
        for script in &ability.scripts {
            let Ok(sf) = catalog.fields_by_name(&install, script) else { continue };
            let parsed = fmt_swtor::gom::epp::read(&sf.fields);
            for fx in &parsed.effects {
                if !swtor_world::sfx::is_sound_dummy(&fx.fx) {
                    continue;
                }
                let old = swtor_world::sfx::effect_sounds(&install, fx);
                let new = swtor_world::fx::resolve_sound_dummy(&install, &fx.fx, false, &fx.params);
                let nodes: Vec<String> = new
                    .iter()
                    .flat_map(|r| r.sounds.iter())
                    .map(|n| format!("{}|{} start {:?} stop {:?} vol {} 3d {} dist {}-{}-{}", n.audio_start_event, n.audio_stop_event, n.when_to_start, n.when_to_stop, n.volume, n.is_3d, n.min_distance, n.max_distance, n.cutoff_distance))
                    .collect();
                println!("  {script} step {} {}: old {:?}\n    new {:?}", fx.step, fx.fx, old, nodes);
            }
        }
    }
}

/// Prints the layer count of each named sound event, for `--events NAME...`.
fn print_events(root: &std::path::Path, names: &[String]) {
    let banks = swtor_world::sfx::SoundBanks::load(root).expect("banks");
    for n in names {
        let layers = banks.event(n);
        println!("event {n}: {} layer(s), {} file(s)", layers.len(), layers.iter().map(Vec::len).sum::<usize>());
    }
}
