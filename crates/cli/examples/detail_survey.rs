//! An area's detail (grass and scatter) setup: its `dydtex` assets, its
//! `dydchannel` settings, and how much each channel is painted over the
//! terrain tiles.
//!
//! cargo run --release -p cli --example detail_survey -- <area id>

use std::collections::BTreeMap;

fn main() {
    let id = std::env::args()
        .nth(1)
        .expect("usage: detail_survey <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let parsed = swtor_world::areas::ParsedArea::read(&install, &id).expect("area");
    let assets = fmt_swtor::area::detail_assets(&parsed.area_bytes).expect("dydtex");
    let channels = fmt_swtor::area::detail_channels(&parsed.area_bytes).expect("dydchannel");
    let (_, tiles, _) = swtor_world::terrain::area_tiles_from(&parsed).expect("tiles");
    let mut painted: BTreeMap<u8, (usize, u64, usize)> = BTreeMap::new(); // tiles, paint sum, points > 0
    let mut colour_tiles = 0;
    for t in &tiles {
        let Some(f) = &t.tile.field else { continue };
        colour_tiles += usize::from(f.colours.is_some());
        for (cid, paint) in &f.detail {
            let e = painted.entry(*cid).or_default();
            e.0 += 1;
            e.1 += paint.iter().map(|&p| u64::from(p)).sum::<u64>();
            e.2 += paint.iter().filter(|&&p| p > 0).count();
        }
    }
    println!("{} tiles, {colour_tiles} with a colour map", tiles.len());
    for (aid, name) in &assets {
        let ch = channels.iter().find(|c| c.id == *aid);
        let p = painted.get(&(*aid as u8));
        println!(
            "  {aid:3} {name:<55} painted on {:?} tiles, {:?} points; values {:?}",
            p.map(|p| p.0),
            p.map(|p| p.2),
            ch.map(|c| c.values)
        );
    }
    for (cid, p) in &painted {
        if !assets.iter().any(|(a, _)| *a == u32::from(*cid)) {
            println!("  channel {cid} painted on {} tiles but has no asset", p.0);
        }
    }
}
