//! For one model's mesh piece: its UV range and, sampling a texture at each
//! of its vertices' UVs (as stored, and with v flipped), how many land on
//! texels at or above an alpha cut. Tells whether a cut-out piece's UVs
//! reach the painted part of its texture.
//!
//! cargo run --release -p cli --example uv_probe -- <model.gr2> <piece index> <texture path>

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let model = swtor_world::areas::read_model(&install, &a[0]).expect("model");
    let piece_at: usize = a[1].parse().unwrap();
    let bytes = install.read(&a[2]).expect("texture").expect("read");
    let tex = fmt_swtor::dds::read(&bytes).expect("decode");
    let mesh = &model.meshes[0];
    let piece = &mesh.pieces[piece_at];
    println!(
        "piece {piece_at}: {} faces from {}, material {:?}",
        piece.faces,
        piece.first_face,
        piece.material.and_then(|m| model.materials.get(m as usize))
    );
    let tris = &mesh.indices
        [(piece.first_face as usize) * 3..((piece.first_face + piece.faces) as usize) * 3];
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    let alpha = |u: f32, v: f32| {
        let (w, h) = (tex.width as f32, tex.height as f32);
        let x = ((u.rem_euclid(1.0)) * w) as usize % tex.width as usize;
        let y = ((v.rem_euclid(1.0)) * h) as usize % tex.height as usize;
        tex.rgba[(y * tex.width as usize + x) * 4 + 3]
    };
    let (mut hit, mut hit_flip, mut n) = (0, 0, 0);
    for &i in tris {
        let uv = mesh.vertices[i as usize].uv[0];
        for k in 0..2 {
            lo[k] = lo[k].min(uv[k]);
            hi[k] = hi[k].max(uv[k]);
        }
        n += 1;
        hit += usize::from(alpha(uv[0], uv[1]) >= 128);
        hit_flip += usize::from(alpha(uv[0], 1.0 - uv[1]) >= 128);
    }
    // Also sample triangle centres, which sit inside the painted shape.
    let (mut c_hit, mut c_flip, mut c_n) = (0, 0, 0);
    for t in tris.as_chunks::<3>().0 {
        let uv = t.iter().fold([0.0f32; 2], |s, &i| {
            let u = mesh.vertices[i as usize].uv[0];
            [s[0] + u[0] / 3.0, s[1] + u[1] / 3.0]
        });
        c_n += 1;
        c_hit += usize::from(alpha(uv[0], uv[1]) >= 128);
        c_flip += usize::from(alpha(uv[0], 1.0 - uv[1]) >= 128);
    }
    println!("uv range {lo:?}..{hi:?}");
    println!("vertices on opaque texels: {hit}/{n} as stored, {hit_flip}/{n} v flipped");
    println!(
        "triangle centres on opaque texels: {c_hit}/{c_n} as stored, {c_flip}/{c_n} v flipped"
    );
}
