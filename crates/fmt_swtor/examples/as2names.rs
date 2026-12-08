//! Lists the ActionScript 2 names a Scaleform/Flash movie uses: every
//! constant-pool string and pushed string in its DoAction / DoInitAction
//! code, in order, so a movie's interface (the functions it calls on the
//! game and the variables it reads) can be read without a decompiler.
//!
//! cargo run --release -p fmt_swtor --example as2names -- <movie.gfx|swf> [filter]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().expect("usage: as2names <movie> [filter]");
    let filter = args.get(1).map(|f| f.to_ascii_lowercase());
    let mut bytes = std::fs::read(path).expect("read movie");
    // Scaleform's GFX/CFX signatures stand in for FWS/CWS.
    match &bytes[..3] {
        b"GFX" => bytes[..3].copy_from_slice(b"FWS"),
        b"CFX" | b"CWS" => {
            // The vendored swf crate is built without zlib; inflate here.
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
    let mut seen = std::collections::BTreeSet::new();
    let mut code_blocks: Vec<&[u8]> = Vec::new();
    fn collect<'a>(tags: &'a [swf::Tag<'a>], out: &mut Vec<&'a [u8]>) {
        for tag in tags {
            match tag {
                swf::Tag::DoAction(data) => out.push(data),
                swf::Tag::DoInitAction { action_data, .. } => out.push(action_data),
                swf::Tag::DefineSprite(sprite) => collect(&sprite.tags, out),
                _ => {}
            }
        }
    }
    collect(&movie.tags, &mut code_blocks);
    let enc = swf::SwfStr::encoding_for_version(movie.header.version());
    for code in code_blocks {
        let mut reader = swf::avm1::read::Reader::new(code);
        while let Ok(action) = reader.read_action() {
            let mut names: Vec<String> = Vec::new();
            match action {
                swf::avm1::types::Action::ConstantPool(pool) => {
                    for s in &pool.strings {
                        names.push(s.to_str_lossy(enc).into_owned());
                    }
                }
                swf::avm1::types::Action::Push(push) => {
                    for v in push.flatten() {
                        if let swf::avm1::types::Value::Str(s) = v {
                            names.push(s.to_str_lossy(enc).into_owned());
                        }
                    }
                }
                _ => {}
            }
            for n in names {
                if filter
                    .as_ref()
                    .is_none_or(|f| n.to_ascii_lowercase().contains(f))
                    && seen.insert(n.clone())
                {
                    println!("{n}");
                }
            }
        }
    }
}
