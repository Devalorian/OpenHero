//! A movie's sprites that place a child by a given instance name: each such
//! sprite's id and frame count, and, for the named child's own sprite, what
//! every frame places, moves, removes and with which blend mode, filters
//! and colour transform. To see what an animation clip does frame by frame.
//!
//! cargo run --release -p fmt_swtor --example swf_clip -- <movie.gfx|swf> <instance name>

use std::collections::HashMap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(path), Some(want)) = (args.first(), args.get(1)) else {
        eprintln!("usage: swf_clip <movie> <instance name>");
        std::process::exit(2);
    };
    let mut bytes = std::fs::read(path).expect("read movie");
    match &bytes[..3] {
        b"GFX" => bytes[..3].copy_from_slice(b"FWS"),
        b"CFX" | b"CWS" => {
            let body = miniz_oxide::inflate::decompress_to_vec_zlib(&bytes[8..]).expect("inflate");
            let mut out = b"FWS".to_vec();
            out.extend_from_slice(&bytes[3..8]);
            out.extend_from_slice(&body);
            bytes = out;
        }
        _ => {}
    }
    let buf = swf::decompress_swf(&bytes[..]).expect("decompress");
    let movie = swf::parse_swf(&buf).expect("parse");
    let enc = swf::SwfStr::encoding_for_version(movie.header.version());
    let mut sprites: HashMap<u16, &swf::Sprite> = HashMap::new();
    let mut exports: HashMap<u16, String> = HashMap::new();
    for tag in &movie.tags {
        match tag {
            swf::Tag::DefineSprite(s) => {
                sprites.insert(s.id, s);
            }
            swf::Tag::ExportAssets(list) => {
                for e in list {
                    exports.insert(e.id, e.name.to_str_lossy(enc).into_owned());
                }
            }
            // `SWF_TEXT=1`: every text field's authored box and settings.
            swf::Tag::DefineEditText(t) if std::env::var_os("SWF_TEXT").is_some() => {
                let b = t.bounds();
                println!(
                    "text field {}: box {:.1}x{:.1} at {:.1},{:.1} size {:?} autosize {} wrap {} var {:?} text {:?}",
                    t.id(),
                    (b.x_max - b.x_min).to_pixels(),
                    (b.y_max - b.y_min).to_pixels(),
                    b.x_min.to_pixels(),
                    b.y_min.to_pixels(),
                    t.height().map(|h| h.to_pixels()),
                    t.flags().contains(swf::EditTextFlag::AUTO_SIZE),
                    t.flags().contains(swf::EditTextFlag::WORD_WRAP),
                    t.variable_name().to_str_lossy(enc),
                    t.initial_text().map(|s| s.to_str_lossy(enc).into_owned())
                );
            }
            _ => {}
        }
    }
    let mut children = vec![];
    for (id, sprite) in &sprites {
        for tag in &sprite.tags {
            if let swf::Tag::PlaceObject(p) = tag
                && let Some(name) = p.name
                && name.to_str_lossy(enc).contains(want.as_str())
            {
                let child = match p.action {
                    swf::PlaceObjectAction::Place(c) | swf::PlaceObjectAction::Replace(c) => {
                        Some(c)
                    }
                    _ => None,
                };
                println!(
                    "sprite {id} ({} frames, exported as {:?}) places {} = character {child:?} depth {} at {:?} blend {:?}",
                    sprite.num_frames,
                    exports.get(id),
                    name.to_str_lossy(enc),
                    p.depth,
                    p.matrix.map(|m| (
                        m.tx.to_pixels(),
                        m.ty.to_pixels(),
                        m.a.to_f32(),
                        m.d.to_f32()
                    )),
                    p.blend_mode
                );
                if let Some(c) = child {
                    children.push(c);
                }
            }
        }
    }
    // `SWF_IDS=1,2`: also show those sprites' timelines.
    if let Ok(ids) = std::env::var("SWF_IDS") {
        children.extend(ids.split(',').filter_map(|i| i.trim().parse::<u16>().ok()));
    }
    children.sort();
    children.dedup();
    for c in children {
        let Some(sprite) = sprites.get(&c) else {
            println!("character {c} is not a sprite");
            continue;
        };
        println!(
            "== sprite {c}: {} frames, exported as {:?}",
            sprite.num_frames,
            exports.get(&c)
        );
        let mut frame = 1;
        for tag in &sprite.tags {
            match tag {
                swf::Tag::ShowFrame => frame += 1,
                swf::Tag::PlaceObject(p) => println!(
                    "  f{frame} depth {} {:?} name {:?} at {:?} alpha {:?} blend {:?} filters {}",
                    p.depth,
                    match p.action {
                        swf::PlaceObjectAction::Place(c) => format!("place {c}"),
                        swf::PlaceObjectAction::Replace(c) => format!("replace {c}"),
                        _ => "move".into(),
                    },
                    p.name.map(|n| n.to_str_lossy(enc).into_owned()),
                    p.matrix.map(|m| (
                        m.tx.to_pixels(),
                        m.ty.to_pixels(),
                        m.a.to_f32(),
                        m.d.to_f32()
                    )),
                    p.color_transform.map(|t| t.a_multiply.to_f32()),
                    p.blend_mode,
                    p.filters.as_ref().map_or(0, |f| f.len())
                ),
                swf::Tag::RemoveObject(r) => println!("  f{frame} remove depth {}", r.depth),
                swf::Tag::DoAction(_) => println!("  f{frame} action"),
                swf::Tag::FrameLabel(l) => {
                    println!("  f{frame} label {}", l.label.to_str_lossy(enc))
                }
                _ => {}
            }
        }
    }
}
