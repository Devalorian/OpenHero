//! What an animated placeable's character spec gives: its mesh, skeleton
//! and clip folder, and how many skeleton bones each clip drives.
//!
//! cargo run --release -p cli --example prop_rig -- <spec.mag path> [clip ...]

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let bytes = install.read(&a[0]).expect("spec").expect("read");
    let spec = fmt_swtor::charspec::read(&bytes).expect("charspec");
    println!("{spec:#?}");
    for path in spec.skeleton_path().into_iter() {
        let found = install.read(&path).and_then(|b| b.ok());
        println!(
            "skeleton {path}: {}",
            found
                .as_ref()
                .map_or("-".to_string(), |b| format!("{} bytes", b.len()))
        );
        if let Some(b) = found
            && let Ok(model) = fmt_swtor::gr2::read(&b)
        {
            for (i, b) in model.skeleton.iter().enumerate().take(8) {
                println!(
                    "  bone {i} {} parent {:?} local {:?}",
                    b.name, b.parent, b.local
                );
            }
        }
    }
    if let Some(mesh) = spec.parts.get("Mesh") {
        let path = format!(
            "/resources/{}",
            mesh.replace('\\', "/").trim_start_matches('/')
        );
        let found = install.read(&path).and_then(|b| b.ok());
        println!(
            "mesh {path}: {}",
            found
                .as_ref()
                .map_or("-".to_string(), |b| format!("{} bytes", b.len()))
        );
        if let Some(b) = found
            && let Ok(model) = fmt_swtor::gr2::read(&b)
        {
            println!(
                "  {} meshes, materials {:?}",
                model.meshes.len(),
                model.materials
            );
            for m in &model.meshes {
                println!(
                    "    mesh {} verts {} bones {:?}",
                    m.name,
                    m.vertices.len(),
                    m.bones.iter().take(8).collect::<Vec<_>>()
                );
                let mut lo = [f32::MAX; 3];
                let mut hi = [f32::MIN; 3];
                let mut by_bone: std::collections::BTreeMap<String, usize> = Default::default();
                for v in &m.vertices {
                    for k in 0..3 {
                        lo[k] = lo[k].min(v.position[k]);
                        hi[k] = hi[k].max(v.position[k]);
                    }
                    for (b, w) in v.bones.iter().zip(v.weights) {
                        if w > 0.5 {
                            *by_bone
                                .entry(m.bones.get(*b as usize).cloned().unwrap_or_default())
                                .or_default() += 1;
                        }
                    }
                }
                println!("    bounds {lo:?} .. {hi:?}");
                println!("    main bone counts {by_bone:?}");
            }
        }
    }
    let folder = spec.anim_folder_path().unwrap_or_default();
    println!("folder {folder}");
    let names = swtor_world::clips::library_clip_names(&install, &folder);
    println!("{} clips: {:?}", names.len(), names);
    for want in &a[1..] {
        let path = swtor_world::clips::library_clip(&install, &folder, want);
        println!("clip {want}: {path:?}");
        if let Some(p) = path
            && let Some(Ok(b)) = install.read(&p)
            && let Ok(clip) = fmt_swtor::jba::read(&b)
        {
            let mut clip = clip;
            if let Some(names) = swtor_world::clips::network_names(&install, &p) {
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                clip.name_bones(&refs);
            }
            println!(
                "  length {:.2} s, {} bones, names {:?}",
                clip.length,
                clip.bones.len(),
                clip.bones
                    .iter()
                    .take(6)
                    .map(|b| b.name.clone())
                    .collect::<Vec<_>>()
            );
            for t in [0.0, 2.0, 4.0, 7.0, 9.0, clip.length] {
                let pose = clip.pose_at(t);
                for (i, b) in clip
                    .bones
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| b.name.as_deref() == Some("Root"))
                {
                    println!(
                        "    t {t:.2} {:?}: rot {:?} pos {:?}",
                        b.name, pose[i].0, pose[i].1
                    );
                }
            }
        }
    }
}
