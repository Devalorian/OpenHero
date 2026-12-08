//! An area's terrain palette resolved to materials and textures, and which
//! ids its tiles' layer tables name, to check that every id a tile uses is
//! in the palette and draws.
//!
//! cargo run --release -p cli --example terrain_palette -- <area id>

use std::collections::BTreeMap;

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: terrain_palette <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let palette = swtor_world::terrain::area_terrain_materials(&install, &id);
    println!("{} palette entries:", palette.len());
    for m in &palette {
        let found = m.diffuse.as_ref().map(|p| install.read(p).is_some());
        println!(
            "  {:3} {:<40} uv {:?} diffuse {:?} (in archives: {:?})",
            m.id, m.name, m.uv_scale, m.diffuse, found
        );
    }
    let (_, tiles, _) = swtor_world::terrain::area_tiles(&install, &id).expect("tiles");
    let mut used: BTreeMap<u8, usize> = BTreeMap::new();
    for t in &tiles {
        if let Some(f) = &t.tile.field {
            for (_, lid) in f.used_layers() {
                *used.entry(lid).or_default() += 1;
            }
        }
    }
    let missing: Vec<u8> = used
        .keys()
        .copied()
        .filter(|lid| !palette.iter().any(|m| m.id == u32::from(*lid)))
        .collect();
    println!("ids the tiles use (id: tiles): {used:?}");
    println!("used ids not in the palette: {missing:?}");
}
