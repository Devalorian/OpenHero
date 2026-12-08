//! How long building mip chains takes for an area's model textures, to keep
//! `viewer::mips` cheap enough for loading. Decodes up to `n` textures the
//! area's materials name and times `chain` on them.
//!
//! cargo run --release -p viewer --example mips_bench -- <texture path>...

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    for path in std::env::args().skip(1) {
        let Some(Ok(bytes)) = install.read(&path) else {
            println!("{path}: not read");
            continue;
        };
        let d = fmt_swtor::dds::read(&bytes).expect("decode");
        let cut = viewer::mips::is_cutout(&d.rgba);
        let t = std::time::Instant::now();
        let (_, levels) = viewer::mips::chain(d.width, d.height, &d.rgba, cut);
        let first = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box(viewer::mips::chain(d.width, d.height, &d.rgba, cut));
        }
        let plain = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
        let t = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box(viewer::mips::chain(d.width, d.height, &d.rgba, false));
        }
        let no_cov = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
        println!(
            "{path}: {}x{} cut-out {cut}, {levels} levels: first {first:.2} ms, then {plain:.2} ms, without coverage {no_cov:.2} ms",
            d.width, d.height
        );
    }
}
