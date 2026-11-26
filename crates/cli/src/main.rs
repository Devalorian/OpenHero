//! `tor`: the first tool. List, extract, hash. Grows a `view` command once
//! the renderer exists.

use std::path::PathBuf;
use tor_vfs::{Install, hash};

fn usage() -> ! {
    eprintln!(
        "usage:\n  tor hash <path>\n  tor ls [glob-substring] [--names dict.txt]\n  tor extract <path> [--out dir]   (copies one file out, for inspection only)\n  tor check                         (every archive table read; patch and version report)\n\nThe install is $OPENHERO_GAME_DIR or the usual Steam folder.\nMods: loose files in $OPENHERO_OVERRIDE or OpenHero's override folder win over the archives."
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
            let data = i
                .read(p)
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
            println!("{} archives, {} entries", i.archives.len(), i.len());
            if !i.notices.is_empty() {
                std::process::exit(1);
            }
        }
        _ => usage(),
    }
}
