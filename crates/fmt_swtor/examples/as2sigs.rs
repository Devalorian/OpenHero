//! Prints the ActionScript 2 functions a Scaleform/Flash movie defines whose
//! name holds a filter, as `name(params)`, followed by the names and numbers
//! each body pushes in order: a rough look at what a function does without
//! a decompiler.
//!
//! cargo run --release -p fmt_swtor --example as2sigs -- <movie.gfx|swf> <filter>[,<filter>...]
//!
//! `AS2_FULL=1` lists every other action too (`<Add>`, `<If(..)>`, ...), to
//! follow arithmetic such as an index into `arguments`.

use swf::avm1::types::{Action, Value};

struct Scan<'a> {
    enc: &'static swf::Encoding,
    filters: Vec<String>,
    pool: Vec<&'a swf::SwfStr>,
}

impl<'a> Scan<'a> {
    fn text(&self, v: &Value<'a>) -> Option<String> {
        match v {
            Value::Str(s) => Some(s.to_str_lossy(self.enc).into_owned()),
            Value::ConstantPool(i) => self
                .pool
                .get(*i as usize)
                .map(|s| s.to_str_lossy(self.enc).into_owned()),
            Value::Int(i) => Some(format!("#{i}")),
            Value::Float(f) => Some(format!("#{f}")),
            Value::Double(f) => Some(format!("#{f}")),
            Value::Bool(b) => Some(format!("#{b}")),
            Value::Register(r) => Some(format!("r{r}")),
            _ => None,
        }
    }

    /// Walks `code`; prints matching functions, and returns everything it
    /// pushed (for the body listing of an enclosing function).
    fn walk(&mut self, code: &'a [u8], depth: usize) -> Vec<String> {
        let mut reader = swf::avm1::read::Reader::new(code);
        let mut pushed: Vec<String> = Vec::new();
        while let Ok(action) = reader.read_action() {
            match action {
                Action::ConstantPool(pool) if depth == 0 || self.pool.is_empty() => {
                    self.pool = pool.strings.clone();
                }
                Action::Push(push) => {
                    for v in push.flatten() {
                        if let Some(t) = self.text(&v) {
                            pushed.push(t);
                        }
                    }
                }
                Action::GetMember => pushed.push(".".into()),
                Action::CallMethod => pushed.push("()".into()),
                Action::CallFunction => pushed.push("call()".into()),
                Action::SetMember => pushed.push("=set".into()),
                Action::DefineFunction(f) => {
                    let f: swf::avm1::types::DefineFunction2 = f.into();
                    self.function(
                        f.name,
                        f.params.iter().map(|p| p.name).collect(),
                        f.actions,
                        &pushed,
                        depth,
                    );
                }
                Action::DefineFunction2(f) => {
                    self.function(
                        f.name,
                        f.params.iter().map(|p| p.name).collect(),
                        f.actions,
                        &pushed,
                        depth,
                    );
                }
                other => {
                    if std::env::var_os("AS2_FULL").is_some() {
                        let text = format!("{other:?}");
                        pushed.push(format!("<{}>", text.chars().take(70).collect::<String>()));
                    }
                }
            }
        }
        pushed
    }

    fn function(
        &mut self,
        name: &'a swf::SwfStr,
        params: Vec<&'a swf::SwfStr>,
        body: &'a [u8],
        before: &[String],
        depth: usize,
    ) {
        let mut name = name.to_str_lossy(self.enc).into_owned();
        if name.is_empty() {
            // `obj.name = function(...)`: the name was the last string pushed.
            name = before
                .iter()
                .rev()
                .find(|s| !s.starts_with('#') && !s.starts_with('r') && *s != "." && *s != "()")
                .cloned()
                .unwrap_or_default();
        }
        let inner = self.walk(body, depth + 1);
        let lower = name.to_ascii_lowercase();
        let body_hit = self.filters.iter().any(|f| {
            f.strip_prefix("body:")
                .is_some_and(|b| inner.iter().any(|s| s.to_ascii_lowercase().contains(b)))
        });
        if body_hit
            || self
                .filters
                .iter()
                .any(|f| !f.starts_with("body:") && lower.contains(f.as_str()))
        {
            let params: Vec<String> = params
                .iter()
                .map(|p| p.to_str_lossy(self.enc).into_owned())
                .collect();
            println!("{name}({})", params.join(", "));
            println!("    {}", inner.join(" "));
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(path), Some(filter)) = (args.first(), args.get(1)) else {
        eprintln!("usage: as2sigs <movie> <filter>[,<filter>...]");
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
    let mut blocks: Vec<&[u8]> = Vec::new();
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
    collect(&movie.tags, &mut blocks);
    let mut scan = Scan {
        enc: swf::SwfStr::encoding_for_version(movie.header.version()),
        filters: filter.split(',').map(|f| f.to_ascii_lowercase()).collect(),
        pool: Vec::new(),
    };
    for block in blocks {
        scan.pool.clear();
        let top = scan.walk(block, 0);
        // `top:NAME` prints what the block's own code (outside functions)
        // pushes around NAME, which is how a class's constants are set.
        for f in scan.filters.iter().filter_map(|f| f.strip_prefix("top:")) {
            for (i, s) in top.iter().enumerate() {
                if s.to_ascii_lowercase() == f {
                    let from = i.saturating_sub(4);
                    println!(
                        "top {}: {}",
                        s,
                        top[from..(i + 40).min(top.len())].join(" ")
                    );
                }
            }
        }
    }
}
