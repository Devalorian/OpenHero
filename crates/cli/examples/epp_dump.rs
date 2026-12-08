//! Prints what `epp.` effect scripts do: the animations they play, the
//! effects and sounds they start, weapon events and voice cues.
//!
//! cargo run --release -p cli --example epp_dump -- <epp name> [...]

use fmt_swtor::gom::epp;

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    for name in std::env::args().skip(1) {
        // A name, or a record id (some `epp.` records are found by id only).
        let found = match name.parse::<u64>() {
            Ok(id) => catalog
                .fields_and_name_by_id(&install, id)
                .map(|(n, f)| (n, f)),
            Err(_) => catalog
                .fields_by_name(&install, &name)
                .map(|f| (name.clone(), f)),
        };
        let Ok((name, fields)) = found else {
            println!("{name}: not found");
            continue;
        };
        let s = epp::read(&fields.fields);
        println!("{name}: {} steps", s.steps);
        for a in &s.actions {
            println!("  action {a:?}");
        }
        for e in &s.effects {
            println!("  effect {e:?}");
        }
        for w in &s.weapon_events {
            println!("  weapon {w:?}");
        }
        for v in &s.voice_cues {
            println!("  voice {v:?}");
        }
        for c in &s.stop_effects {
            println!("  stop {c:?}");
        }
    }
}
