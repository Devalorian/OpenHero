//! Reads music tracks by their Wwise source id (a streamed
//! `/resources/bnk2/streamed/<id>.wem` or one embedded in the music media
//! bank) and says whether each decodes, writing each as `.ogg` to listen to
//! when `MUSIC_OUT=<folder>` is set. Never commit or share what it writes.
//!
//! cargo run --release -p cli --example music_track -- <id> [id ...]

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    for id in std::env::args().skip(1) {
        let Ok(source_id) = id.parse::<u32>() else {
            println!("{id}: not a number");
            continue;
        };
        let source = swtor_world::music::TrackSource {
            stream_type: 1,
            source_id,
        };
        match swtor_world::music::read_track_ogg(&install, source) {
            Ok(ogg) => {
                println!("{id}: {} KB of Ogg", ogg.len() / 1024);
                if let Ok(dir) = std::env::var("MUSIC_OUT") {
                    let path = format!("{dir}/{id}.ogg");
                    let _ = std::fs::write(&path, &ogg);
                    println!("  wrote {path}");
                }
            }
            Err(e) => println!("{id}: {e}"),
        }
    }
}
