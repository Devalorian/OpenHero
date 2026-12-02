//! Prints a .gr2's bounds, first vertices and attachments (the sockets a
//! skeleton carries, the emitters a weapon carries): `gr2_probe file.gr2`.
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
    for a in &m.attachments {
        let t = &a.matrix;
        println!(
            "attachment {} on {}: at {:.3} {:.3} {:.3}, x {:.2} {:.2} {:.2}, y {:.2} {:.2} {:.2}, z {:.2} {:.2} {:.2}",
            a.name,
            a.bone,
            t[12],
            t[13],
            t[14],
            t[0],
            t[1],
            t[2],
            t[4],
            t[5],
            t[6],
            t[8],
            t[9],
            t[10]
        );
    }
}
