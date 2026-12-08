//! A census of the elements and attributes in the install's XML files, and
//! which of them OpenHero's code mentions.
//!
//! Every archive entry whose first bytes look like XML (UTF-8, or UTF-16
//! with its byte-order mark) is read and scanned. The files are grouped by
//! their root element. For each kind of file, the tool counts every element
//! (named with its parent, as `Parent/Element`) and every attribute (as
//! `Element@attribute`): how many files hold it, and one or two sample
//! values.
//!
//! A name counts as "mentioned" when it appears inside a string literal in
//! OpenHero's Rust source. That is a loose test: it says a reader may look
//! at the name, not that it does.
//!
//! ```text
//! OPENHERO_GAME_DIR=<install> cargo run --release -p cli --example xmlfields -- \
//!     <OpenHero checkout> <output folder>
//! ```
//!
//! Files over 4 MB are counted but not scanned, to keep the run bounded.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use tor_vfs::Install;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const SAMPLES: usize = 2;
const PER_ROOT: usize = 40;

fn text(bytes: &[u8]) -> Option<String> {
    let utf16 = bytes.starts_with(&[0xff, 0xfe])
        || (bytes.get(1) == Some(&0) && bytes.first().is_some_and(|b| b.is_ascii()));
    if utf16 {
        let skip = if bytes.starts_with(&[0xff, 0xfe]) {
            2
        } else {
            0
        };
        let units: Vec<u16> = bytes[skip..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf])
        || bytes.starts_with(b"<?xm")
        || bytes.starts_with(b"<")
    {
        Some(String::from_utf8_lossy(bytes).into_owned())
    } else {
        None
    }
}

fn looks_xml(head: &[u8]) -> bool {
    // UTF-16 with a byte-order mark ("<" then a zero), or without one.
    head.starts_with(&[0xff, 0xfe, b'<', 0])
        || head.starts_with(&[b'<', 0])
        || head.starts_with(&[0xef, 0xbb, 0xbf, b'<'])
        || head.starts_with(b"<?xm")
        || (head.first() == Some(&b'<') && head.get(1).is_some_and(|b| b.is_ascii_alphabetic()))
}

#[derive(Default)]
struct Item {
    files: u64,
    samples: Vec<String>,
}

#[derive(Default)]
struct Root {
    files: u64,
    bytes: u64,
    /// `Parent/Element` and `Element@attribute`.
    items: HashMap<String, Item>,
}

fn sample(item: &mut Item, v: &str) {
    let v = v.trim();
    if v.is_empty() || item.samples.len() >= SAMPLES {
        return;
    }
    let cut: String = v.chars().take(40).collect();
    if !item.samples.contains(&cut) {
        item.samples.push(cut);
    }
}

/// A plain scan: element names, their attributes, and leaf text. Enough for
/// a census; it does not check that the file is well formed.
fn scan(s: &str, root: &mut Root) -> Option<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut found: Vec<(String, String)> = Vec::new();
    // (element name as written, name shown in the census)
    let mut stack: Vec<(String, String)> = Vec::new();
    let mut root_name = None;
    let b = s.as_bytes();
    let mut i = 0;
    while let Some(off) = s[i..].find('<') {
        let at = i + off;
        let rest = &s[at + 1..];
        if rest.starts_with('?') || rest.starts_with('!') {
            i = at + 1 + rest.find('>').unwrap_or(rest.len());
            continue;
        }
        let end = at + 1 + rest.find('>').unwrap_or(rest.len());
        let tag = &s[at + 1..end.min(s.len())];
        i = (end + 1).min(s.len());
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim();
            if let Some(pos) = stack.iter().rposition(|(n, _)| n == name) {
                stack.truncate(pos);
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let name_end = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        let name = &tag[..name_end];
        if name.is_empty() {
            continue;
        }
        if root_name.is_none() {
            root_name = Some(name.to_string());
        }
        // Attributes: name="value" pairs.
        let mut attr_list: Vec<(String, String)> = Vec::new();
        let mut attrs = &tag[name_end..];
        while let Some(eq) = attrs.find('=') {
            let aname = attrs[..eq].trim();
            let after = attrs[eq + 1..].trim_start();
            let quote = after.chars().next().unwrap_or('"');
            if quote != '"' && quote != '\'' {
                break;
            }
            let body = &after[1..];
            let close = body.find(quote).unwrap_or(body.len());
            if !aname.is_empty() && !aname.contains(char::is_whitespace) {
                attr_list.push((aname.to_string(), body[..close].to_string()));
            }
            attrs = &body[(close + 1).min(body.len())..];
        }
        // The effect files write every field as <f name='_fxSomething'>, so
        // the field's own name stands in for the element's.
        let field_name = attr_list
            .iter()
            .find(|(a, _)| a == "name")
            .map(|(_, v)| v.clone());
        let name = match &field_name {
            Some(v) if name == "f" => v.as_str(),
            _ => name,
        };
        let parent = stack.last().map(|(_, d)| d.as_str()).unwrap_or("");
        let key = format!("{parent}/{name}");
        // Leaf text: what follows up to the next '<'.
        let leaf = s[i..].split('<').next().unwrap_or("");
        found.push((key, leaf.to_string()));
        for (aname, v) in attr_list {
            if !(aname == "name" && tag.starts_with("f ")) {
                found.push((format!("{name}@{aname}"), v));
            }
        }
        if !self_closing {
            stack.push((tag[..name_end].to_string(), name.to_string()));
        }
        let _ = b;
    }
    for (key, value) in found {
        let item = root.items.entry(key.clone()).or_default();
        if seen.insert(key) {
            item.files += 1;
        }
        sample(item, &value);
    }
    root_name
}

/// Identifier-like words that appear inside string literals in the source.
fn source_words(root: &Path) -> HashSet<String> {
    fn literals(text: &str, out: &mut HashSet<String>) {
        let mut inside = false;
        let mut word = String::new();
        let mut prev = ' ';
        for c in text.chars() {
            if c == '"' && prev != '\\' {
                inside = !inside;
                if !word.is_empty() {
                    out.insert(std::mem::take(&mut word));
                }
            } else if inside && (c.is_ascii_alphanumeric() || c == '_' || c == ':') {
                word.push(c);
            } else if !word.is_empty() {
                out.insert(std::mem::take(&mut word));
            }
            prev = c;
        }
    }
    fn walk(dir: &Path, out: &mut HashSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if !name.starts_with("target") && !name.starts_with('.') && name != "third_party" {
                    walk(&p, out);
                }
            } else if p.extension().and_then(|x| x.to_str()) == Some("rs")
                && let Ok(text) = std::fs::read_to_string(&p)
            {
                literals(&text, out);
            }
        }
    }
    let mut out = HashSet::new();
    walk(&root.join("crates"), &mut out);
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: xmlfields <OpenHero checkout> <output folder>");
        std::process::exit(2);
    }
    let words = source_words(Path::new(&args[0]));
    let out_dir = Path::new(&args[1]);
    std::fs::create_dir_all(out_dir).expect("output folder");
    let install_dir = Install::find().unwrap_or_else(|| {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1)
    });
    let i = Install::open(&install_dir).expect("open install");

    let mut roots: BTreeMap<String, Root> = BTreeMap::new();
    let (mut scanned, mut too_big) = (0u64, 0u64);
    let order = i.sweep_order();
    for (n, h) in order.iter().enumerate() {
        if n % 100_000 == 0 {
            eprintln!("entry {n}/{}: {scanned} XML files", order.len());
        }
        let Some(Ok(head)) = i.read_hash_prefix(*h, 6) else {
            continue;
        };
        if !looks_xml(&head) {
            continue;
        }
        let Some(Ok(bytes)) = i.read_hash(*h) else {
            continue;
        };
        if bytes.len() > MAX_BYTES {
            too_big += 1;
            continue;
        }
        let Some(s) = text(&bytes) else { continue };
        if let Ok(want) = std::env::var("XMLFIELDS_DUMP")
            && s.contains(&format!("<{want}"))
        {
            std::fs::write(out_dir.join(format!("{want}.xml")), &s).expect("dump");
            eprintln!("dumped one {want} ({} bytes)", s.len());
            return;
        }
        let mut r = Root::default();
        let name = scan(&s, &mut r).unwrap_or_else(|| "?".into());
        scanned += 1;
        let into = roots.entry(name).or_default();
        into.files += 1;
        into.bytes += bytes.len() as u64;
        for (k, v) in r.items {
            let item = into.items.entry(k).or_default();
            item.files += v.files;
            for s in v.samples {
                if item.samples.len() < SAMPLES && !item.samples.contains(&s) {
                    item.samples.push(s);
                }
            }
        }
    }

    let mentioned = |key: &str| {
        let name = key.rsplit(['/', '@']).next().unwrap_or(key);
        words.contains(name)
    };
    let mut csv = String::from("root,item,files,mentioned,samples\n");
    let mut report = format!(
        "XML files scanned: {scanned}. Files over {} MB skipped: {too_big}.\n\nKinds of file by root element (files; elements and attributes; mentioned):\n",
        MAX_BYTES / 1024 / 1024
    );
    let mut list: Vec<_> = roots.iter().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.1.files));
    for (name, r) in &list {
        let m = r.items.keys().filter(|k| mentioned(k)).count();
        let _ = writeln!(
            report,
            "  {name:<36} {:>7} files {:>6} MB; {:>5} items; {:>4} mentioned",
            r.files,
            r.bytes / 1_000_000,
            r.items.len(),
            m
        );
    }
    for (name, r) in &list {
        let mut items: Vec<_> = r.items.iter().collect();
        items.sort_by(|a, b| b.1.files.cmp(&a.1.files).then(a.0.cmp(b.0)));
        for (k, it) in &items {
            let _ = writeln!(
                csv,
                "\"{name}\",\"{k}\",{},{},\"{}\"",
                it.files,
                mentioned(k),
                it.samples.join(" | ").replace('"', "'")
            );
        }
        if r.files < 20 {
            continue;
        }
        let _ = writeln!(
            report,
            "\n== {name} ({} files): the most common items OpenHero does not mention",
            r.files
        );
        for (k, it) in items.iter().filter(|(k, _)| !mentioned(k)).take(PER_ROOT) {
            let _ = writeln!(
                report,
                "  {k:<52} {:>7}  {}",
                it.files,
                it.samples.join(" | ")
            );
        }
    }
    std::fs::write(out_dir.join("xml.csv"), csv).expect("csv");
    std::fs::write(out_dir.join("xml-report.txt"), report).expect("report");
    eprintln!("{scanned} XML files; wrote {}", out_dir.display());
}
