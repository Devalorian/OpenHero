//! Placed models whose path holds a filter, nearest a point first (metres,
//! following parent chains): to aim a camera at a kind of tree or prop.
//!
//! cargo run --release -p cli --example near_models -- <area id> <filter> <x> <z> [count]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (id, filter) = (&a[0], a[1].to_ascii_lowercase());
    let (x, z): (f32, f32) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let count: usize = a.get(4).and_then(|v| v.parse().ok()).unwrap_or(5);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, id).expect("area");
    let (_, placed, _) = swtor_world::areas::area_models_from(&install, &parsed).expect("models");
    let mut hits: Vec<(f32, &swtor_world::areas::Placed)> = placed
        .iter()
        .filter(|p| p.path.to_ascii_lowercase().contains(&filter))
        .map(|p| {
            (
                ((p.position[0] - x).powi(2) + (p.position[2] - z).powi(2)).sqrt(),
                p,
            )
        })
        .collect();
    hits.sort_by(|l, r| l.0.total_cmp(&r.0));
    for (d, p) in hits.into_iter().take(count) {
        println!(
            "{d:6.1} m  ({:.1}, {:.1}, {:.1})  {}",
            p.position[0], p.position[1], p.position[2], p.path
        );
    }
}
