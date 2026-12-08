//! The last sections of an area's `area.dat` (settings and the one after,
//! read as a GUID by SWTOR IO Tools), as hex and as u64 values, to match
//! against ids other tables key areas by.
//!
//! cargo run --release -p cli --example area_guid -- <area id>

fn main() {
    let id = std::env::args().nth(1).expect("usage: area_guid <area id>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read(&format!("/resources/world/areas/{id}/area.dat"))
        .unwrap()
        .unwrap();
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as usize;
    let guid_at = u32_at(0x3c);
    let tail = &bytes[guid_at..bytes.len().min(guid_at + 48)];
    println!(
        "guid section at {guid_at:#x} of {:#x}: {:02x?}",
        bytes.len(),
        tail
    );
    for k in 0..tail.len() / 8 {
        let v = i64::from_le_bytes(tail[k * 8..k * 8 + 8].try_into().unwrap());
        println!("  u64 at +{}: {v} ({:#x})", k * 8, v as u64);
    }
}
