//! An `area.dat` read by its file hash: its rooms and assets. For an area
//! whose id is not known.
//!
//! cargo run --release -p cli --example area_by_hash -- <hex hash>

fn main() {
    let hash = u64::from_str_radix(&std::env::args().nth(1).expect("hash"), 16).expect("hex");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install
        .read_hash(hash)
        .expect("not in the install")
        .expect("read");
    match fmt_swtor::area::read_area(&bytes) {
        Ok(area) => {
            println!("area {} id {}", area.name, area.id);
            println!("rooms: {:?}", area.rooms);
            for (id, path) in area.asset_map().iter().take(40) {
                println!("asset {id:#x} {path}");
            }
        }
        Err(e) => println!("not an area: {e}"),
    }
}
