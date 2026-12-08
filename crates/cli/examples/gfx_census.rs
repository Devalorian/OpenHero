//! Every Scaleform movie (`GFX`/`CFX`) in one archive, by hash, with its size
//! and the ActionScript names in it that match a pattern: to find a movie
//! whose path is not known, such as the front end's character select.
//!
//! cargo run --release -p cli --example gfx_census -- <archive.tor> <pattern> [out dir]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let map = tor_vfs::myp::map(std::path::Path::new(&a[0])).expect("map");
    let entries = tor_vfs::myp::entries(&map).expect("entries");
    let pattern = a[1].to_ascii_lowercase();
    let out = a.get(2);
    for e in &entries {
        let Ok(bytes) = tor_vfs::myp::read(&map, e) else {
            continue;
        };
        let swf: Vec<u8> = match bytes.get(..3) {
            Some(b"GFX") | Some(b"FWS") => bytes.to_vec(),
            Some(b"CFX") | Some(b"CWS") => {
                let Ok(body) = miniz_oxide::inflate::decompress_to_vec_zlib(&bytes[8..]) else {
                    continue;
                };
                let mut v = bytes[..8].to_vec();
                v.extend(body);
                v
            }
            _ => continue,
        };
        let text = String::from_utf8_lossy(&swf).to_ascii_lowercase();
        let mut names: Vec<&str> = text
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| w.len() > 3 && w.contains(&pattern))
            .collect();
        names.sort();
        names.dedup();
        println!(
            "{:016x} {:>9} bytes  {} hits {}",
            e.hash,
            bytes.len(),
            names.len(),
            names.iter().take(12).cloned().collect::<Vec<_>>().join(" ")
        );
        if let Some(dir) = out
            && !names.is_empty()
        {
            let _ = std::fs::write(format!("{dir}/{:016x}.swf", e.hash), &swf);
        }
    }
}
