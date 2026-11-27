//! Prints a .gr2's bounds and first vertices: `gr2_probe file.gr2`.
fn main() {
    let path = std::env::args().nth(1).expect("a .gr2 file");
    let m = fmt_swtor::gr2::read(&std::fs::read(path).unwrap()).unwrap();
    println!("{:?} bounds {:?}", m.kind, m.bounds);
    for mesh in &m.meshes {
        println!(
            "mesh {} size {} verts {}",
            mesh.name,
            mesh.vertex_size,
            mesh.vertices.len()
        );
        for v in mesh.vertices.iter().take(3) {
            println!("  {:?}", v);
        }
    }
}
