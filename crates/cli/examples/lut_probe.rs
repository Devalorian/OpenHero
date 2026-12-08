//! What a colour-grading cube (`color_lookup_table`) does to a few colours:
//! greys, the sky blue, grass green, skin, as sRGB bytes in and out.
//!
//! cargo run --release -p cli --example lut_probe -- /art/colorcubes/tyt/clut_tyt_area

fn main() {
    let name = std::env::args()
        .nth(1)
        .expect("usage: lut_probe <art path>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let (n, rgba) = swtor_world::lighting::color_cube(&install, &name).expect("cube");
    let n = n as usize;
    let at = |r: usize, g: usize, b: usize| {
        let o = ((b * n + g) * n + r) * 4;
        [rgba[o], rgba[o + 1], rgba[o + 2]]
    };
    println!("{n}^3; identity would map each input to itself");
    for c in [
        [0u8, 0, 0],
        [64, 64, 64],
        [128, 128, 128],
        [192, 192, 192],
        [255, 255, 255],
        [90, 140, 200],
        [70, 120, 40],
        [200, 150, 120],
    ] {
        let idx = c.map(|v| (usize::from(v) * (n - 1) + 127) / 255);
        println!("  {:?} -> {:?}", c, at(idx[0], idx[1], idx[2]));
    }
}
