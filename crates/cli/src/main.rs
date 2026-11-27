//! `tor`: the first tool. List, extract, hash. Grows a `view` command once
//! the renderer exists.

use std::path::PathBuf;
use tor_vfs::{Install, hash};

fn usage() -> ! {
    eprintln!(
        "usage:\n  tor hash <path>\n  tor ls [glob-substring] [--names dict.txt]\n  tor extract <path|hash> [--out dir] (copies one file out, for inspection only)\n  tor check                         (every archive table read; patch, version, mod and format-change report)\n  tor scan [--names dict.txt]       (kinds of file by magic; runs the format readers on each)\n\nThe install is $OPENHERO_GAME_DIR or the usual Steam folder.\nMods: loose files in $OPENHERO_OVERRIDE or OpenHero's override folder win over the archives."
    );
    std::process::exit(2)
}

fn open(names: Option<&str>) -> Install {
    let root = Install::find().unwrap_or_else(|| {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1)
    });
    let mut i = Install::open(&root).unwrap_or_else(|e| {
        eprintln!("{}: {e}", root.display());
        std::process::exit(1)
    });
    if let Some(d) = names {
        let n = i.load_names(&std::fs::read_to_string(d).expect("hash dictionary"));
        eprintln!("{n} names loaded");
    }
    i
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| {
        args.iter()
            .position(|a| a == f)
            .and_then(|i| args.get(i + 1))
            .map(|s| s.as_str())
    };
    match args.first().map(|s| s.as_str()) {
        Some("hash") => {
            let p = args.get(1).unwrap_or_else(|| usage());
            println!("{:016x}  {p}", hash::file_hash(p));
        }
        Some("ls") => {
            let filter = args
                .get(1)
                .filter(|a| !a.starts_with("--"))
                .map(|s| s.to_ascii_lowercase());
            let i = open(flag("--names"));
            let mut rows: Vec<_> = i
                .iter()
                .map(|(h, l)| (i.name(*h).map(str::to_string), *h, l.clone()))
                .collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            for (name, h, l) in rows {
                let shown = name.clone().unwrap_or_else(|| format!("{h:016x}"));
                if filter
                    .as_ref()
                    .is_some_and(|f| !shown.to_ascii_lowercase().contains(f))
                {
                    continue;
                }
                println!(
                    "{:>10}  {:?}  {}  [{}]",
                    l.entry.size,
                    l.entry.compression,
                    shown,
                    i.archive_path(l.archive)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                );
            }
            for (h, o) in i.overridden() {
                let shown = i
                    .name(*h)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{h:016x}"));
                if filter
                    .as_ref()
                    .is_some_and(|f| !shown.to_ascii_lowercase().contains(f))
                {
                    continue;
                }
                println!(
                    "{:>10}  Loose  {}  [override: {}]",
                    o.size,
                    shown,
                    o.path.display()
                );
            }
            eprintln!("{} entries", i.len());
        }
        Some("extract") => {
            let p = args.get(1).unwrap_or_else(|| usage());
            let i = open(None);
            // A path, or a file's 16-hex-digit hash when it has no known name.
            let by_hash = (p.len() == 16)
                .then(|| u64::from_str_radix(p, 16).ok())
                .flatten();
            let data = by_hash
                .map_or_else(|| i.read(p), |h| i.read_hash(h))
                .unwrap_or_else(|| {
                    eprintln!("{p}: not in any archive");
                    std::process::exit(1)
                })
                .unwrap_or_else(|e| {
                    eprintln!("{p}: {e}");
                    std::process::exit(1)
                });
            let out = PathBuf::from(flag("--out").unwrap_or("tor-artifacts/extract"))
                .join(p.trim_start_matches('/'));
            std::fs::create_dir_all(out.parent().unwrap()).unwrap();
            std::fs::write(&out, &data).unwrap();
            println!("{} bytes -> {}", data.len(), out.display());
        }
        Some("scan") => {
            scan(&open(flag("--names")));
        }
        Some("check") => {
            let i = open(None);
            for n in &i.notices {
                println!("notice: {n:?}");
            }
            // The last run's manifest, beside the cache, says what a patch changed.
            let saved = std::path::Path::new("tor-artifacts/manifest.txt");
            match std::fs::read_to_string(saved) {
                Ok(old) => {
                    let ch = i.changes_since(&old);
                    if ch.is_empty() {
                        println!("no archive changed since the last check");
                    }
                    for c in ch {
                        println!("{c}");
                    }
                }
                Err(_) => println!("first check: manifest saved"),
            }
            std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
            std::fs::write(saved, i.manifest()).unwrap();
            // Known files: a sample per kind of file, to catch format changes.
            let known_path = std::path::Path::new("tor-artifacts/known.txt");
            let mut warned = false;
            match std::fs::read_to_string(known_path) {
                Ok(old) => {
                    let findings = tor_vfs::known::check(&i, &tor_vfs::known::parse(&old));
                    let (warn, info): (Vec<_>, Vec<_>) =
                        findings.iter().partition(|f| f.is_warning());
                    for f in &warn {
                        println!("{}", f.describe(&i));
                    }
                    if !info.is_empty() {
                        println!(
                            "{} sampled files patched or gone (normal after an update)",
                            info.len()
                        );
                    }
                    warned = !warn.is_empty();
                    // Keep comparing against the last good sample until warnings are dealt with.
                    if !warned {
                        std::fs::write(
                            known_path,
                            tor_vfs::known::to_text(&tor_vfs::known::sample(&i)),
                        )
                        .unwrap();
                    }
                }
                Err(_) => {
                    let s = tor_vfs::known::sample(&i);
                    std::fs::write(known_path, tor_vfs::known::to_text(&s)).unwrap();
                    println!("known files recorded: {} samples", s.len());
                }
            }
            println!("{} archives, {} entries", i.archives.len(), i.len());
            if !i.notices.is_empty() || warned {
                std::process::exit(1);
            }
        }
        _ => usage(),
    }
}

/// A file's first four bytes as a label: text if printable, else hex.
fn magic_label(p: &[u8]) -> String {
    if p.len() >= 4 && p[..4].iter().all(|b| b.is_ascii_graphic()) {
        String::from_utf8_lossy(&p[..4]).into_owned()
    } else {
        p.iter().take(4).map(|b| format!("{b:02x}")).collect()
    }
}

/// Every entry's kind, by magic, and how the format readers do on them: a
/// check of the readers against a real install.
fn scan(i: &tor_vfs::Install) {
    use std::collections::BTreeMap;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut unreadable: BTreeMap<String, usize> = BTreeMap::new();
    let (mut gr2_ok, mut gr2_bad, mut shown) = (0, 0, 0);
    let mut skeleton_shown = false;
    let mut gr2_suspect = 0;
    let mut hashes: Vec<u64> = i.iter().map(|(h, _)| *h).collect();
    hashes.sort_unstable();
    let name = |h: u64| {
        i.name(h)
            .map_or_else(|| format!("{h:016x}"), str::to_string)
    };
    for h in hashes {
        let prefix = match i.read_hash_prefix(h, 4) {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                let kind = format!("{e}")
                    .split(['(', ' ', '{'])
                    .next()
                    .unwrap_or("?")
                    .to_string();
                *unreadable.entry(kind).or_default() += 1;
                continue;
            }
            None => continue,
        };
        let label = magic_label(&prefix);
        *kinds.entry(label.clone()).or_default() += 1;
        if label == "GAWB" {
            match i
                .read_hash(h)
                .unwrap()
                .map_err(|e| e.to_string())
                .and_then(|b| fmt_swtor::gr2::read(&b).map_err(|e| e.to_string()))
            {
                Ok(m) => {
                    gr2_ok += 1;
                    let problems = m.problems();
                    if !problems.is_empty() {
                        gr2_suspect += 1;
                        if gr2_suspect <= 5 {
                            println!("  gr2 {} SUSPECT: {}", name(h), problems.join("; "));
                        }
                    }
                    if !skeleton_shown && !m.skeleton.is_empty() {
                        skeleton_shown = true;
                        let bones: Vec<String> = m
                            .skeleton
                            .iter()
                            .map(|b| match b.parent {
                                Some(p) => format!("{} <- {}", b.name, m.skeleton[p as usize].name),
                                None => format!("{} (root)", b.name),
                            })
                            .collect();
                        println!("  skeleton {}: {}", name(h), bones.join(", "));
                    }
                    if shown < 5 {
                        shown += 1;
                        let v: usize = m.meshes.iter().map(|m| m.vertices.len()).sum();
                        let t: usize = m.meshes.iter().map(|m| m.indices.len() / 3).sum();
                        println!(
                            "  gr2 {}: {:?}, {} meshes, {v} vertices, {t} triangles, materials {:?}, {} bones",
                            name(h),
                            m.kind,
                            m.meshes.len(),
                            m.materials,
                            m.skeleton.len()
                                + m.meshes.iter().map(|m| m.bones.len()).sum::<usize>()
                        );
                    }
                }
                Err(e) => {
                    gr2_bad += 1;
                    println!("  gr2 {} NOT READ: {e}", name(h));
                }
            }
        }
    }
    println!("kinds of file (by their first four bytes):");
    let mut by_count: Vec<_> = kinds.into_iter().collect();
    by_count.sort_by_key(|k| std::cmp::Reverse(k.1));
    for (k, n) in by_count.iter().take(25) {
        println!("  {n:>8}  {k}");
    }
    for (k, n) in &unreadable {
        println!("  {n:>8}  unreadable: {k}");
    }
    if gr2_ok + gr2_bad > 0 {
        println!(".gr2: {gr2_ok} read ({gr2_suspect} with problems), {gr2_bad} not");
    }
}
