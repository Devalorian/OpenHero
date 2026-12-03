//! Finds which sound banks in the bank archives hold given Wwise events.
//!
//! Usage: sound_bank_probe <archive.tor> <event name>...
//! Each event name is hashed the way Wwise hashes names (lowercase FNV-1),
//! and every bank in the archive is searched for an event with that id.
use fmt_swtor::wwise;
use swtor_world::music::fnv1_32;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = std::path::Path::new(&args[0]);
    let wanted: Vec<(u32, &str)> = args[1..].iter().map(|n| (fnv1_32(n), n.as_str())).collect();
    let bytes = tor_vfs::myp::map(path).expect("archive");
    let entries = tor_vfs::myp::entries(&bytes).expect("entries");
    let (mut banks, mut events) = (0, 0);
    for e in &entries {
        let Ok(head) = tor_vfs::myp::read_prefix(&bytes, e, 4) else {
            continue;
        };
        if &head[..] != b"BKHD" {
            continue;
        }
        let Ok(data) = tor_vfs::myp::read(&bytes, e) else {
            continue;
        };
        let Ok(bank) = wwise::read_bank(&data) else {
            continue;
        };
        banks += 1;
        if std::env::var_os("LIST_BANKS").is_some() {
            println!(
                "bank {} entry {:016x} size {} embedded {} objects {}",
                bank.id,
                e.hash,
                data.len(),
                bank.embedded.len(),
                bank.objects.len()
            );
        }
        let kinds = bank.objects.iter().fold([0usize; 32], |mut k, o| {
            if (o.kind as usize) < 32 {
                k[o.kind as usize] += 1;
            }
            k
        });
        for o in bank.objects_of(4) {
            events += 1;
            if let Some((_, name)) = wanted.iter().find(|(id, _)| *id == o.id) {
                dump(&bank, &data, o.id, 0);
                println!(
                    "{name}: bank entry {:016x} (bank id {}, {} bytes, {} embedded sounds, kinds {:?})",
                    e.hash,
                    bank.id,
                    data.len(),
                    bank.embedded.len(),
                    kinds
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| **n > 0)
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    println!("{banks} banks, {events} events");
}

/// Prints an object and, for an event, action or container, the objects it
/// names, with each object's first bytes in hex.
fn dump(bank: &wwise::Bank, data: &[u8], id: u32, depth: usize) {
    if depth > 6 {
        return;
    }
    let Some(o) = bank.objects.iter().find(|o| o.id == id) else {
        println!("{:indent$}{id} not in this bank", "", indent = depth * 2);
        return;
    };
    let s = &data[o.offset..o.offset + o.len];
    let hex: Vec<String> = s.iter().take(48).map(|b| format!("{b:02x}")).collect();
    println!(
        "{:indent$}kind {} id {} len {}: {}",
        "",
        o.kind,
        o.id,
        o.len,
        hex.join(" "),
        indent = depth * 2
    );
    // Any u32 in the payload that names another object of this bank.
    let mut seen = vec![];
    for pos in 0..s.len().saturating_sub(3) {
        let v = u32::from_le_bytes(s[pos..pos + 4].try_into().unwrap());
        if v != id
            && !seen.contains(&v)
            && bank
                .objects
                .iter()
                .any(|x| x.id == v && matches!(x.kind, 2 | 3 | 5 | 6 | 9))
        {
            seen.push(v);
            println!("{:indent$}@{pos} ->", "", indent = depth * 2 + 2);
            dump(bank, data, v, depth + 1);
        }
    }
}
