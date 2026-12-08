//! Which map page each room's instances name (room property 0x39801eba),
//! with the height range of those instances, to check how an area assigns
//! its floors to map pages.
//!
//! cargo run --release -p cli --example mappages -- <area id>

use fmt_swtor::area::{Prop, read_area, read_room};
use std::collections::BTreeMap;

const MAP_PAGE_PROP: u32 = 0x3980_1eba;

fn main() {
    let id = std::env::args().nth(1).expect("usage: mappages <area id>");
    let root = tor_vfs::Install::find().expect("no install; set OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let dir = format!("/resources/world/areas/{id}");
    let area_bytes = install
        .read(&format!("{dir}/area.dat"))
        .expect("no area.dat")
        .expect("read area.dat");
    let area = read_area(&area_bytes).expect("parse area.dat");
    println!("{} ({}), {} rooms", area.name, area.id, area.rooms.len());
    let mut totals: BTreeMap<String, usize> = BTreeMap::new();
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{dir}/{room}.dat")) else {
            println!("  {room}: not read");
            continue;
        };
        let Ok(instances) = read_room(&bytes) else {
            println!("  {room}: not parsed");
            continue;
        };
        // page -> (count, min y, max y) in metres
        let mut pages: BTreeMap<String, (usize, f32, f32)> = BTreeMap::new();
        for inst in &instances {
            let page = inst
                .props
                .iter()
                .find_map(|(p, v)| match v {
                    Prop::Str(s) if *p == MAP_PAGE_PROP => Some(s.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "<none>".into());
            let y = inst.position().map_or(f32::NAN, |p| p[1] * 10.0);
            let e = pages.entry(page).or_insert((0, f32::MAX, f32::MIN));
            e.0 += 1;
            if y.is_finite() {
                e.1 = e.1.min(y);
                e.2 = e.2.max(y);
            }
        }
        if std::env::args().any(|a| a == "--triggers") {
            for inst in &instances {
                let Some(page) = inst.props.iter().find_map(|(p, v)| match v {
                    Prop::Str(s) if *p == MAP_PAGE_PROP && s.starts_with("map_") => Some(s.clone()),
                    _ => None,
                }) else {
                    continue;
                };
                let m = |v: Option<[f32; 3]>| {
                    v.map_or("-".into(), |v| {
                        format!("({:7.2},{:7.2},{:7.2})", v[0], v[1], v[2])
                    })
                };
                println!(
                    "    TRIGGER {page:<34} asset {} pos {} scale {} rot {}",
                    area.asset(inst.asset).unwrap_or("?"),
                    m(inst
                        .position()
                        .map(|p| [p[0] * 10.0, p[1] * 10.0, p[2] * 10.0])),
                    m(inst.scale()),
                    m(inst.rotation()),
                );
                let mut words = String::new();
                for (p, v) in &inst.props {
                    if let Prop::Word(w) = v {
                        words.push_str(&format!(" {p:08x}={:.4}", f32::from_le_bytes(*w)));
                    }
                }
                println!("        floats:{words}");
            }
        }
        for (page, (n, lo, hi)) in &pages {
            println!("  {room:<28} {page:<36} {n:4}  y {lo:6.1} .. {hi:6.1}");
            *totals.entry(page.clone()).or_default() += n;
        }
    }
    println!("totals: {totals:?}");
}
