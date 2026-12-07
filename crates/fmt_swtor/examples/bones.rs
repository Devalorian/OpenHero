//! Prints a .gr2's bones: `bones file.gr2`.
//!
//! A skeleton prints every bone with its parent; a model prints each mesh's
//! bone list. A file with both marks the skeleton bones its meshes use, which
//! is how a hair or skirt bone shows up as present but unweighted.
fn main() {
    let path = std::env::args().nth(1).expect("a .gr2 file");
    let bytes = std::fs::read(&path).unwrap();
    let m = fmt_swtor::gr2::read(&bytes).unwrap();
    println!(
        "{path}: {:?}, {} meshes, {} bones",
        m.kind,
        m.meshes.len(),
        m.skeleton.len()
    );
    let mut used: Vec<&str> = Vec::new();
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for mesh in &m.meshes {
        for v in &mesh.vertices {
            for k in 0..3 {
                lo[k] = lo[k].min(v.position[k]);
                hi[k] = hi[k].max(v.position[k]);
            }
        }
        println!(
            "mesh {}: {} vertices, {} bones",
            mesh.name,
            mesh.vertices.len(),
            mesh.bones.len()
        );
        if !mesh.bones.is_empty() {
            println!("  {}", mesh.bones.join(", "));
        }
        used.extend(mesh.bones.iter().map(String::as_str));
    }
    if lo[0].is_finite() {
        println!("box (gr2 units): {lo:?} to {hi:?}");
    }
    if m.kind == fmt_swtor::gr2::Kind::Cloth
        && let Some(stem) = path.strip_suffix(".gr2")
        && let Ok(bytes) = std::fs::read(format!("{stem}.clo"))
        && let Ok(cloth) = fmt_swtor::clo::read(&bytes)
    {
        println!(
            "clo: {} bones, {} particles, {} edges, {} colliders, {} triangles, gravity {:?}",
            cloth.cloth_bones.len(),
            cloth.particles.len(),
            cloth.edges.len(),
            cloth.colliders.len(),
            cloth.triangles.len(),
            cloth.gravity
        );
        for bone in cloth.cloth_bones.iter().take(6) {
            println!(
                "  {} from {} b2p_trans {:?}",
                cloth.bone_name(bone.bone_name_idx),
                cloth.bone_name(bone.parent_name_idx),
                bone.bone_to_parent_trans
            );
        }
    }
    for (i, bone) in m.skeleton.iter().enumerate() {
        let mark = if used.contains(&bone.name.as_str()) {
            "*"
        } else {
            " "
        };
        let parent = bone
            .parent
            .and_then(|p| m.skeleton.get(p as usize))
            .map_or("-", |p| p.name.as_str());
        println!("{mark} bone {i:3} {:32} parent {parent}", bone.name);
    }
}
