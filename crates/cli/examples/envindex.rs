//! Every area's `envmaterial_index`, to see whether it ever points past zero.
//!
//! A settings block in `area.dat` holds `envmaterial_index` as a small
//! integer. If it selects one of the 51 environment blends, some area must
//! hold a value other than zero, and the highest value says how long the list
//! is.

use std::collections::BTreeMap;

fn main() {
    let dir = std::env::var("OPENHERO_GAME_DIR").expect("OPENHERO_GAME_DIR");
    let install = tor_vfs::Install::open(std::path::Path::new(&dir)).expect("install");
    let list = std::fs::read_to_string("data/areas.txt").expect("data/areas.txt");
    let key = b"envmaterial_index";
    let mut values: BTreeMap<String, usize> = BTreeMap::new();
    let mut areas = 0;
    let mut with = 0;
    for line in list.lines() {
        let Some(id) = line.split('\t').next().and_then(|i| i.parse::<u64>().ok()) else {
            continue;
        };
        areas += 1;
        let Some(Ok(bytes)) = install.read(&format!("/resources/world/areas/{id}/area.dat")) else {
            continue;
        };
        let mut found = vec![];
        let mut at = 0;
        while let Some(i) = bytes[at..].windows(key.len()).position(|w| w == key) {
            let start = at + i + key.len();
            // The key is followed by `|type|value|`, the type a small number.
            if let Some(rest) = bytes.get(start..start + 3)
                && rest[0] == b'|'
            {
                // `|type|value|`: skip the type's own digits and its bar.
                let after_type = start
                    + 1
                    + bytes[start + 1..]
                        .iter()
                        .take_while(|b| b.is_ascii_digit())
                        .count()
                    + 1;
                let digits: String = bytes
                    .get(after_type..)
                    .unwrap_or_default()
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .map(|b| *b as char)
                    .collect();
                if !digits.is_empty() {
                    found.push(digits);
                }
            }
            at = start;
        }
        if !found.is_empty() {
            with += 1;
            let name = line.split('\t').nth(1).unwrap_or("");
            println!("{id} {name}: {}", found.join(", "));
            for v in found {
                *values.entry(v).or_default() += 1;
            }
        }
    }
    println!("{areas} areas listed, {with} hold the key");
    println!("values: {values:?}");
}
