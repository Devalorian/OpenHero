//! Lists an area's water bodies (`\engine\basewater.wtr` instances): their
//! placement, and every property, with hex-encoded gzip strings decoded and
//! summarised (length, then the first bytes as u32/f32 words).
//!
//! cargo run --release -p cli --example wtr_dump -- <area id> [max instances] [dump prop]

use fmt_swtor::area::{Prop, read_area, read_room};

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// A gzip member's payload (header flags 0 only, as seen).
pub fn gunzip(b: &[u8]) -> Option<Vec<u8>> {
    if b.len() < 18 || b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return None;
    }
    let mut o = 10;
    let flg = b[3];
    if flg & 4 != 0 {
        let x = u16::from_le_bytes([b[o], b[o + 1]]) as usize;
        o += 2 + x;
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            while b[o] != 0 {
                o += 1;
            }
            o += 1;
        }
    }
    if flg & 2 != 0 {
        o += 2;
    }
    miniz_oxide::inflate::decompress_to_vec(&b[o..b.len() - 8]).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = &args[0];
    let max: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(3);
    let dump: Option<u32> = args.get(2).and_then(|a| u32::from_str_radix(a, 16).ok());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let dir = format!("/resources/world/areas/{id}");
    let area = read_area(&install.read(&format!("{dir}/area.dat")).unwrap().unwrap()).unwrap();
    let water: Vec<u64> = area
        .assets
        .iter()
        .filter(|(_, p)| p.to_ascii_lowercase().ends_with(".wtr"))
        .map(|(a, _)| *a)
        .collect();
    let mut shown = 0;
    let mut total = 0;
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{dir}/{room}.dat")) else {
            continue;
        };
        let Ok(instances) = read_room(&bytes) else {
            continue;
        };
        for inst in instances.iter().filter(|i| water.contains(&i.asset)) {
            total += 1;
            if shown >= max {
                continue;
            }
            shown += 1;
            println!("== {room} instance {:x}", inst.id);
            for (p, v) in &inst.props {
                match v {
                    Prop::Str(s) if s.starts_with("1F8B") => {
                        let Some(raw) = unhex(s).and_then(|b| gunzip(&b)) else {
                            println!("  {p:08x} gzip? (did not decode)");
                            continue;
                        };
                        let words: Vec<String> = raw
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .take(12)
                            .map(|c| {
                                let u = u32::from_le_bytes(*c);
                                let f = f32::from_le_bytes(*c);
                                if u < 0x10000 {
                                    format!("{u}")
                                } else {
                                    format!("{f:.3}")
                                }
                            })
                            .collect();
                        println!("  {p:08x} gzip -> {} bytes: {}", raw.len(), words.join(" "));
                        if dump == Some(*p) {
                            let path = format!("wtr_{:x}_{p:08x}.bin", inst.id);
                            std::fs::write(&path, &raw).unwrap();
                            println!("    wrote {path}");
                        }
                    }
                    Prop::Word(w) => println!("  {p:08x} = {:.4}", f32::from_le_bytes(*w)),
                    Prop::Blob(b) => println!("  {p:08x} blob {} bytes", b.len()),
                    other => println!("  {p:08x} {other:?}"),
                }
            }
        }
    }
    println!("{total} water instances");
}
