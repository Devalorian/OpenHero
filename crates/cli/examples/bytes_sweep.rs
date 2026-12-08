//! Every file in the install's archives (up to a size) whose bytes hold a
//! word, ASCII or UTF-16: for finding what names a thing when no text file
//! does.
//!
//! cargo run --release -p cli --example bytes_sweep -- <word> [max MB]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let word = a[0].to_ascii_lowercase();
    let max = a.get(1).and_then(|m| m.parse::<u32>().ok()).unwrap_or(4) * 1024 * 1024;
    let wide: Vec<u8> = word.bytes().flat_map(|b| [b, 0]).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let mut paths: Vec<_> = std::fs::read_dir(root.join("Assets"))
        .expect("assets")
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    for path in paths {
        let Ok(bytes) = tor_vfs::myp::map(&path) else {
            continue;
        };
        let Ok(entries) = tor_vfs::myp::entries(&bytes) else {
            continue;
        };
        let mut hits = 0;
        for e in entries.iter().filter(|e| e.size <= max) {
            let Ok(data) = tor_vfs::myp::read(&bytes, e) else {
                continue;
            };
            let lower = data.to_ascii_lowercase();
            let at = lower
                .windows(word.len())
                .position(|w| w == word.as_bytes())
                .or_else(|| lower.windows(wide.len()).position(|w| w == wide.as_slice()));
            if let Some(at) = at {
                let from = at.saturating_sub(60);
                let snippet: String = data[from..(at + 80).min(data.len())]
                    .iter()
                    .map(|b| {
                        if b.is_ascii_graphic() || *b == b' ' {
                            *b as char
                        } else {
                            '.'
                        }
                    })
                    .collect();
                println!(
                    "{:016x} {} ({} bytes) {}",
                    e.hash,
                    path.file_name().unwrap().to_string_lossy(),
                    e.size,
                    snippet
                );
                hits += 1;
                if hits > 20 {
                    break;
                }
            }
        }
    }
    eprintln!("done");
}
