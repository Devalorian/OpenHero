//! Sweeps every text-like file in the install (XML or UTF-16 text, up to a
//! size cap) for words, and prints each file that holds one: its hash, its
//! name when known, its size and a snippet around the first hit. For
//! finding which files define something when nothing names them.
//!
//! cargo run --release -p cli --example text_sweep -- <word>[,<word>...] [max hits]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<String> = args[0].split(',').map(|w| w.to_ascii_lowercase()).collect();
    let max_hits: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(80);
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (mut seen, mut texty, mut hits) = (0usize, 0usize, 0usize);
    let mut by_word = vec![0usize; words.len()];
    for h in install.sweep_order() {
        seen += 1;
        let Some(Ok(head)) = install.read_hash_prefix(h, 4) else {
            continue;
        };
        let utf16 = head.starts_with(&[0xff, 0xfe]);
        let xml = head.starts_with(b"<") || head.starts_with(&[0xef, 0xbb, 0xbf]);
        if !(utf16 || xml) {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(h) else {
            continue;
        };
        if bytes.len() > 4 << 20 {
            continue;
        }
        texty += 1;
        let text = if utf16 {
            let units: Vec<u16> = bytes[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let lower = text.to_ascii_lowercase();
        for (wi, w) in words.iter().enumerate() {
            if let Some(at) = lower.find(w.as_str()) {
                by_word[wi] += 1;
                if hits < max_hits {
                    let from = lower[..at]
                        .char_indices()
                        .rev()
                        .nth(80)
                        .map_or(0, |(i, _)| i);
                    let to = lower[at..]
                        .char_indices()
                        .nth(120)
                        .map_or(lower.len(), |(i, _)| at + i);
                    let snippet: String = text[from..to]
                        .chars()
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect();
                    println!(
                        "{h:016x} {:>8} {:?} [{w}] ...{snippet}...",
                        bytes.len(),
                        install.name(h)
                    );
                }
                hits += 1;
                break;
            }
        }
    }
    println!(
        "{seen} files, {texty} text files; hits by word: {:?}",
        words.iter().zip(&by_word).collect::<Vec<_>>()
    );
}
