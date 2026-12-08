//! Every vertex's three UV sets of one model, to see which an effect's
//! layers tile on.
//!
//! cargo run --release -p cli --example uv_sets -- <model.gr2 path>

fn main() {
    let path = std::env::args().nth(1).expect("usage: uv_sets <model>");
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let model = swtor_world::areas::read_model(&install, &path).expect("model");
    for mesh in &model.meshes {
        println!("mesh {} ({} vertices)", mesh.name, mesh.vertices.len());
        for v in &mesh.vertices {
            println!(
                "  pos {:>7.3?}  uv0 {:>6.3?}  uv1 {:>6.3?}  uv2 {:>6.3?}",
                v.position, v.uv[0], v.uv[1], v.uv[2]
            );
        }
    }
}
