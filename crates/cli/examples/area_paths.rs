//! An area's paths (`area.dat` section): name, record, flags and points,
//! for the paths whose name or record holds a filter.
//!
//! cargo run --release -p cli --example area_paths -- <area id> [filter]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let id = &a[0];
    let filter = a.get(1).map(|f| f.to_ascii_lowercase()).unwrap_or_default();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read(&format!("/resources/world/areas/{id}/area.dat"))
        .unwrap()
        .unwrap();
    let area = fmt_swtor::area::read_area(&bytes).expect("area");
    println!("{} paths", area.paths.len());
    for p in area.paths.iter().filter(|p| {
        filter.is_empty()
            || p.name.to_ascii_lowercase().contains(&filter)
            || p.fqn.to_ascii_lowercase().contains(&filter)
    }) {
        println!(
            "== {} ({}) circular {} smooth {} id {}",
            p.name, p.fqn, p.circular, p.smooth, p.id
        );
        for pt in &p.points {
            let r = pt.rotation.map(f32::to_degrees);
            println!(
                "   point {}: pos ({:.3}, {:.3}, {:.3}) units = ({:.1}, {:.1}, {:.1}) m  rot ({:.1}, {:.1}, {:.1}) deg",
                pt.id,
                pt.position[0],
                pt.position[1],
                pt.position[2],
                pt.position[0] * 10.0,
                pt.position[1] * 10.0,
                pt.position[2] * 10.0,
                r[0],
                r[1],
                r[2]
            );
        }
    }
}
