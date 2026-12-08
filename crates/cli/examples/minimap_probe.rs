//! Loads an area's minimap pages and triggers (`swtor_world::minimap`) and
//! prints the page for some points, to check floor selection on real data.
//!
//! cargo run --release -p cli --example minimap_probe -- <area id> [x,y,z ...]

use fmt_swtor::math::V3;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id: u64 = args
        .first()
        .and_then(|a| a.parse().ok())
        .expect("usage: minimap_probe <area id> [x,y,z ...]");
    let root = tor_vfs::Install::find().expect("no install; set OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let Some(maps) = swtor_world::minimap::AreaMaps::load(&install, &catalog, id) else {
        println!("area {id}: no map pages");
        return;
    };
    for (i, p) in maps.pages.iter().enumerate() {
        let tex = install.read(&p.texture).map(|r| r.map(|b| b.len()));
        println!(
            "page {i}: {} x {:.1}..{:.1} z {:.1}..{:.1}  texture {} {:?}",
            p.name,
            p.min_xz[0],
            p.max_xz[0],
            p.min_xz[1],
            p.max_xz[1],
            p.texture,
            tex.map(|r| r.ok())
        );
    }
    let mut per_page = vec![0; maps.pages.len()];
    for t in &maps.triggers {
        per_page[t.page] += 1;
    }
    println!("triggers per page: {per_page:?}");
    for a in &args[1..] {
        let v: Vec<f32> = a.split(',').filter_map(|x| x.parse().ok()).collect();
        if let [x, y, z] = v[..] {
            let page = maps.page_at(V3::new(x, y, z), None);
            println!(
                "  ({x}, {y}, {z}) -> {:?}",
                page.map(|i| &maps.pages[i].name)
            );
        }
    }
}
