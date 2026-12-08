//! A light ramp's colours (`art/lights/<name>`), both rows, as sRGB bytes.
//!
//! cargo run --release -p cli --example ramp_dump -- /art/lights/tyt_exterior_lightramp

fn main() {
    let name = std::env::args()
        .nth(1)
        .expect("usage: ramp_dump <art/lights/name>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let path = swtor_world::lighting::art_texture(&name);
    let bytes = install
        .read(&path)
        .expect("not in the install")
        .expect("read");
    let d = fmt_swtor::dds::read(&bytes).expect("decode");
    println!("{path}: {} x {}", d.width, d.height);
    for row in 0..d.height as usize {
        let px: Vec<String> = (0..d.width as usize)
            .map(|x| {
                let o = (row * d.width as usize + x) * 4;
                format!(
                    "{:02x}{:02x}{:02x}",
                    d.rgba[o],
                    d.rgba[o + 1],
                    d.rgba[o + 2]
                )
            })
            .collect();
        println!("row {row}: {}", px.join(" "));
    }
}
