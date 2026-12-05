//! Per-channel min/mean/max of a texture in the archives, to tell how a
//! map is packed (a game normal map keeps x in alpha, y in green).
//!
//! cargo run --release -p cli --example dds_stats -- </resources/...dds>

fn main() {
    let path = std::env::args().nth(1).expect("usage: dds_stats <path>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install.read(&path).expect("not in the archives").expect("read");
    let d = fmt_swtor::dds::read_capped(&bytes, 4096).expect("decode");
    println!("{} x {}", d.width, d.height);
    for (c, name) in ["r", "g", "b", "a"].iter().enumerate() {
        let v: Vec<u8> = d.rgba.iter().skip(c).step_by(4).copied().collect();
        let mean = v.iter().map(|&x| f64::from(x)).sum::<f64>() / v.len() as f64;
        println!("  {name}: min {} mean {mean:.1} max {}", v.iter().min().unwrap(), v.iter().max().unwrap());
    }
}
