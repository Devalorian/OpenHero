//! The models an area places in rooms whose name holds a filter, with each
//! model's materials: to see what a skyscene room is made of.
//!
//! cargo run --release -p cli --example room_models -- <area id> <room filter>

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (id, filter) = (&a[0], a[1].to_ascii_lowercase());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, id).expect("area");
    let (_, placed, _) = swtor_world::areas::area_models_from(&install, &parsed).expect("models");
    for p in placed
        .iter()
        .filter(|p| p.room.to_ascii_lowercase().contains(&filter))
    {
        println!(
            "{} ({:.0}, {:.0}, {:.0}) scale {:?} {} {:?}",
            p.room, p.position[0], p.position[1], p.position[2], p.scale, p.path, p.model.materials
        );
    }
}
