//! Which candidate music event or state names the music bank holds, made
//! from prefixes and names: to find the front end's theme, whose name the
//! data stores only as a hash.
//!
//! cargo run --release -p cli --example music_guess -- <name> [name ...]
//!
//! `MUSIC_OUT=<folder>` also writes each hit's tracks there as `.ogg`, to
//! listen to. Never commit or share what it writes.

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bank = swtor_world::music::MusicBank::load(&install).expect("music bank");
    let prefixes = [
        "",
        "playmusic_",
        "play_music_",
        "play_mus_",
        "play_",
        "mus_",
        "music_",
        "eventtheme.",
        "event.",
        "theme.",
        "playmusic_regionbackground_",
        "playmusic_regionevent_",
        "stop_",
    ];
    for name in std::env::args().skip(1) {
        for p in prefixes {
            let cue = format!("{p}{name}");
            let id = swtor_world::music::fnv1_32(&cue);
            let by_event = bank.resolve_event_id(id);
            let by_state = bank.resolve_state_id(id);
            if !by_event.is_empty() || !by_state.is_empty() {
                println!(
                    "HIT {cue}: {} event tracks, {} state tracks",
                    by_event.len(),
                    by_state.len()
                );
                if let Ok(dir) = std::env::var("MUSIC_OUT") {
                    for (i, track) in by_event.iter().chain(&by_state).enumerate() {
                        match swtor_world::music::read_track_ogg(&install, *track) {
                            Ok(ogg) => {
                                let path = format!("{dir}/{cue}_{i}_{}.ogg", track.source_id);
                                let _ = std::fs::write(&path, &ogg);
                                println!("  wrote {path} ({} KB)", ogg.len() / 1024);
                            }
                            Err(e) => println!("  track {}: {e}", track.source_id),
                        }
                    }
                }
            }
        }
    }
}
