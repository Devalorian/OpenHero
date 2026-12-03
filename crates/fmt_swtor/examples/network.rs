//! What one `.mph` animation network holds, and the bones it gives a clip.
//!
//!     cargo run -p fmt_swtor --example network -- <network.mph> [clip name ...]
//!
//! With no clip names it reports the network's chunks, rigs and clip count.
//! With clip names it prints each clip's bone names in track order, which is
//! how a 64-bit clip's tracks get named, and then the events the clip fires,
//! each with its start and length as fractions of the clip and its event id.

use fmt_swtor::mph;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: network <network.mph> [clip name ...]");
        std::process::exit(2);
    };
    let file = std::fs::read(&path).unwrap_or_else(|error| {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    });
    let network = match mph::read(&file) {
        Ok(network) => network,
        Err(error) => {
            println!("{path}: {error}");
            std::process::exit(1);
        }
    };
    println!(
        "{path}: {} bytes, {} rigs, {} clips",
        file.len(),
        network.rigs.len(),
        network.clips.len()
    );
    let asked: Vec<String> = args.collect();
    for clip in &network.clips {
        if !asked.is_empty() && !asked.iter().any(|a| clip.name.eq_ignore_ascii_case(a)) {
            continue;
        }
        let rig = network.rigs.get(&clip.rig).map_or(0, |rig| rig.bones.len());
        println!(
            "{}: {} tracks from a rig of {} bones, map {}, {} events",
            clip.name,
            clip.bones.len(),
            rig,
            clip.map,
            clip.events.len()
        );
        if !asked.is_empty() {
            for (track, bone) in clip.bones.iter().enumerate() {
                println!("  {track:>3} {bone}");
            }
            for event in &clip.events {
                println!(
                    "  event {:>3} at {:.3}, lasting {:.3}",
                    event.id, event.start, event.length
                );
            }
        }
    }
    for name in &asked {
        if network.bones_for(name).is_none() {
            println!("{name}: not in the network");
        }
    }
}
