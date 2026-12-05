//! An area's taxi points (map notes the picker offers as arrivals).
//!
//! cargo run --release -p cli --example taxis -- <area id>

fn main() {
    let id = std::env::args().nth(1).expect("usage: taxis <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    for t in swtor_world::areas::taxi_points(&install, &id) {
        let p = t.position.map(|v| v * 10.0);
        println!("{:<40} ({:.1}, {:.1}, {:.1}) m", t.name, p[0], p[1], p[2]);
    }
}
