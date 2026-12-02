//! Which XML files the install holds, and which of them mention an
//! EnvironmentMaterial.
//!
//! The archive tables carry no names, so the only way to find the file that
//! links a material to its environment blend is to read them all. Each XML
//! entry's root element is counted, and any file that mentions
//! `EnvironmentMaterial` without being one is printed.

use std::collections::BTreeMap;
use std::io::Write;

fn text(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) {
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) || bytes.starts_with(b"<?xm") {
        Some(String::from_utf8_lossy(bytes).into_owned())
    } else {
        None
    }
}

fn root(s: &str) -> Option<String> {
    let after = match s.find("?>") {
        Some(i) => &s[i + 2..],
        None => s,
    };
    let start = after.find('<')?;
    let rest = &after[start + 1..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
        .unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn main() {
    let dir = std::env::var("OPENHERO_GAME_DIR").expect("OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(std::path::Path::new(&dir)).expect("install");
    let mut roots: BTreeMap<String, usize> = BTreeMap::new();
    let mut refs = 0;
    let mut out = std::fs::File::create("/tmp/xmlroots.txt").expect("out");
    let mut envs = std::fs::File::create("/tmp/envhashes.txt").expect("envs");
    for h in install.sweep_order() {
        let Some(Ok(head)) = install.read_hash_prefix(h, 4) else {
            continue;
        };
        if text(&head).is_none() {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(h) else {
            continue;
        };
        if bytes.len() > 400_000 {
            continue;
        }
        let Some(s) = text(&bytes) else {
            continue;
        };
        let name = root(&s).unwrap_or_else(|| String::from("?"));
        *roots.entry(name.clone()).or_default() += 1;
        if name == "EnvironmentMaterial" {
            let flavour = s
                .lines()
                .find(|l| l.starts_with("  <BlendDiffuse"))
                .unwrap_or_default();
            writeln!(envs, "{h:016x} {} B {}", bytes.len(), flavour.trim()).ok();
        }
        if s.contains("EnvironmentMaterial") && name != "EnvironmentMaterial" {
            refs += 1;
            let line = s
                .lines()
                .find(|l| l.contains("EnvironmentMaterial"))
                .unwrap_or_default();
            writeln!(out, "{h:016x} {} B {name}: {}", bytes.len(), line.trim()).ok();
        }
    }
    let mut by: Vec<_> = roots.into_iter().collect();
    by.sort_by_key(|k| std::cmp::Reverse(k.1));
    for (name, n) in by.iter().take(25) {
        println!("{n:>7} {name}");
    }
    println!("{refs} files mention an EnvironmentMaterial without being one");
}
