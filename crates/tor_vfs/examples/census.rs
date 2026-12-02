//! A census of every entry in the install, by what it starts with.
//!
//! Scratch tool for an unknown-formats audit, not part of `tor`: it reads
//! each entry's first bytes, groups the entries by those bytes, and prints
//! each group's count, size range, compression, archives and a few
//! hexdumped samples, so a format with no reader can be recognised.

use std::collections::BTreeMap;

use tor_vfs::Install;

#[derive(Default)]
struct Kind {
    count: usize,
    bytes: u64,
    min: u32,
    max: u32,
    compressed: usize,
    archives: BTreeMap<String, usize>,
    samples: Vec<(u32, String, String)>,
}

/// A magic as text when all four bytes are printable, else as hex.
fn label(p: &[u8]) -> String {
    if p.len() >= 4 && p[..4].iter().all(|b| b.is_ascii_graphic()) {
        String::from_utf8_lossy(&p[..4]).into_owned()
    } else {
        p.iter().take(4).map(|b| format!("{b:02x}")).collect()
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn main() {
    let root = Install::find().unwrap_or_else(|| {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1);
    });
    let i = Install::open(&root).unwrap_or_else(|e| {
        eprintln!("{}: {e}", root.display());
        std::process::exit(1);
    });
    eprintln!("{} entries", i.len());
    let located: std::collections::HashMap<u64, tor_vfs::Located> =
        i.iter().map(|(h, l)| (*h, l.clone())).collect();

    let mut kinds: BTreeMap<String, Kind> = BTreeMap::new();
    let mut unreadable: BTreeMap<String, usize> = BTreeMap::new();
    let mut per_archive: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    let mut total_bytes = 0u64;
    let mut named = 0usize;

    for h in i.sweep_order() {
        let Some(l) = located.get(&h).cloned() else {
            continue;
        };
        let archive = i
            .archive_path(l.archive)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let size = l.entry.size;
        total_bytes += u64::from(size);
        if i.name(h).is_some() {
            named += 1;
        }
        let e = per_archive.entry(archive.clone()).or_default();
        e.0 += 1;
        e.1 += u64::from(size);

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
        let key = label(&prefix);
        let k = kinds.entry(key).or_default();
        if k.count == 0 {
            k.min = size;
            k.max = size;
        }
        k.count += 1;
        k.bytes += u64::from(size);
        k.min = k.min.min(size);
        k.max = k.max.max(size);
        if !matches!(l.entry.compression, tor_vfs::myp::Compression::Stored) {
            k.compressed += 1;
        }
        *k.archives.entry(archive).or_default() += 1;
        if k.samples.len() < 4 {
            // A sample's first 96 bytes: enough to see a header and a version.
            let bytes = i.read_hash_prefix(h, 96).and_then(Result::ok);
            if let Some(bytes) = bytes {
                k.samples.push((
                    size,
                    format!("{h:016x}"),
                    hex(&bytes),
                ));
            }
        }
    }

    println!("== totals ==");
    println!("entries: {}", i.len());
    println!("named: {named}");
    println!("bytes: {total_bytes}");
    println!("distinct magics: {}", kinds.len());
    for (k, n) in &unreadable {
        println!("unreadable ({k}): {n}");
    }

    println!("\n== magics by count ==");
    let mut by_count: Vec<_> = kinds.iter().collect();
    by_count.sort_by_key(|(_, k)| std::cmp::Reverse(k.count));
    println!(
        "{:>9}  {:>14}  {:>9}  {:>5}  {:>17}  {}",
        "count", "bytes", "min..max", "comp", "hex", "label"
    );
    for (label, k) in &by_count {
        println!(
            "{:>9}  {:>14}  {:>4}..{:<4}  {:>5}  {}  {}",
            k.count,
            k.bytes,
            k.min,
            k.max,
            k.compressed,
            label,
            ""
        );
    }

    println!("\n== each magic ==");
    for (label, k) in &by_count {
        println!(
            "\n--- {label} --- {} entries, {} bytes, {}-{} bytes, {} compressed",
            k.count, k.bytes, k.min, k.max, k.compressed
        );
        let mut arch: Vec<_> = k.archives.iter().collect();
        arch.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let shown: Vec<String> = arch
            .iter()
            .take(4)
            .map(|(a, n)| format!("{a} {n}"))
            .collect();
        println!("    archives: {}", shown.join(", "));
        for (size, hash, bytes) in &k.samples {
            println!("    {hash} {size} B  {bytes}");
        }
    }

    println!("\n== per archive ==");
    for (a, (n, b)) in &per_archive {
        println!("{n:>8}  {b:>14}  {a}");
    }
}
