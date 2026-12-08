//! Prints the size of each of an area.dat's nine sections, the strings in
//! the ones whose layout is not worked out (4 to 7), and their first bytes.
//!
//! cargo run --release -p cli --example area_sections -- <area id> [hex bytes]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let id = &args[0];
    let hex: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(128);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let dat = install
        .read(&format!("/resources/world/areas/{id}/area.dat"))
        .unwrap()
        .unwrap();
    for s in 0..9 {
        let Ok(bytes) = fmt_swtor::area::section(&dat, s) else {
            println!("section {s}: unreadable");
            continue;
        };
        println!("section {s}: {} bytes", bytes.len());
        if (4..=7).contains(&s) && !bytes.is_empty() {
            let texts = fmt_swtor::area::texts(bytes);
            println!(
                "  {} strings, first: {:?}",
                texts.len(),
                texts.iter().take(30).collect::<Vec<_>>()
            );
            // UTF-16 strings too.
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let wide = String::from_utf16_lossy(&units);
            let words: Vec<&str> = wide
                .split(|c: char| {
                    !(c.is_ascii_alphanumeric() || c == '_' || c == '\\' || c == '/' || c == '.')
                })
                .filter(|w| w.len() >= 6)
                .take(30)
                .collect();
            println!("  utf16 words: {words:?}");
            for (row, chunk) in bytes[..hex.min(bytes.len())].chunks(16).enumerate() {
                let h: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
                println!("    {:5}: {}", row * 16, h.join(" "));
            }
        }
    }
}
