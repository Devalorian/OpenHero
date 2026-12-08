//! A `.gr2` model's meshes: vertex size and count, how many distinct
//! positions they hold (camera-facing cards share one position per card),
//! UV set ranges, normals, and each piece's material.
//!
//! cargo run --release -p cli --example model_info -- <\art\...gr2>

fn main() {
    let path = std::env::args().nth(1).expect("usage: model_info <path>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    // A 16-hex-digit file hash reads a model whose path is not known.
    let model = match u64::from_str_radix(&path, 16)
        .ok()
        .filter(|_| path.len() == 16)
    {
        Some(hash) => fmt_swtor::gr2::read(
            &install
                .read_hash(hash)
                .expect("not in the install")
                .expect("read"),
        )
        .expect("model")
        .into(),
        None => swtor_world::areas::read_model(&install, &path).expect("model"),
    };
    println!("materials: {:?}", model.materials);
    println!("bounds: {:?} .. {:?}", model.bounds.min, model.bounds.max);
    for m in &model.meshes {
        let mut pos: Vec<[i64; 3]> = m
            .vertices
            .iter()
            .map(|v| v.position.map(|x| (x * 1e4) as i64))
            .collect();
        pos.sort();
        pos.dedup();
        let range = |k: usize| {
            let lo = m
                .vertices
                .iter()
                .map(|v| v.uv[k])
                .fold([f32::MAX; 2], |a, u| [a[0].min(u[0]), a[1].min(u[1])]);
            let hi = m
                .vertices
                .iter()
                .map(|v| v.uv[k])
                .fold([f32::MIN; 2], |a, u| [a[0].max(u[0]), a[1].max(u[1])]);
            format!("[{:.2},{:.2}]..[{:.2},{:.2}]", lo[0], lo[1], hi[0], hi[1])
        };
        println!(
            "mesh {:?}: size {}, {} verts, {} distinct positions, {} tris; uv0 {} uv1 {} uv2 {}",
            m.name,
            m.vertex_size,
            m.vertices.len(),
            pos.len(),
            m.indices.len() / 3,
            range(0),
            range(1),
            range(2)
        );
        for p in &m.pieces {
            println!(
                "   piece {} faces, material {:?}",
                p.faces,
                p.material.and_then(|i| model.materials.get(i as usize))
            );
        }
        for v in m.vertices.iter().take(4) {
            println!(
                "   v pos {:?} uv {:?} n {:?} t {:?}",
                v.position, v.uv, v.normal, v.tangent
            );
        }
    }
}
