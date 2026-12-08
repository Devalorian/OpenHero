//! Prints a file from the install by its 16-hex hash or path, as text
//! (UTF-16 or UTF-8), for reading an unnamed file a sweep found.
//!
//! cargo run --release -p cli --example cat_hash -- <hash|path>

fn main() {
    let what = std::env::args()
        .nth(1)
        .expect("usage: cat_hash <hash|path>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = match u64::from_str_radix(&what, 16) {
        Ok(h) if what.len() == 16 => install.read_hash(h),
        _ => install.read(&what),
    };
    let Some(Ok(bytes)) = bytes else {
        println!("not found");
        return;
    };
    let text = if bytes.starts_with(&[0xff, 0xfe]) {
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
    println!("{text}");
}
