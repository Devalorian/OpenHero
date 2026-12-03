//! How well a clip's bone positions fit a skeleton: for every skeleton bone
//! the clip drives, the clip's position at time 0 against the bone's rest
//! position. Usage: clip_fit_probe <skeleton path> <clip query> [more queries]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let names = swtor_world::clips::game_clip_names(&install);
    let bytes = install
        .read(&args[0])
        .expect("skeleton missing")
        .expect("skeleton read");
    let skeleton = fmt_swtor::gr2::read(&bytes).expect("skeleton parse");
    for query in &args[1..] {
        let Some(path) = swtor_world::clips::choose(names.lines(), query) else {
            println!("{query}: no clip");
            continue;
        };
        let bytes = install.read(path).unwrap().unwrap();
        let mut clip = fmt_swtor::jba::read(&bytes).unwrap();
        if !clip.bones.iter().all(|b| b.name.is_some()) {
            let n = swtor_world::clips::network_names(&install, path).unwrap_or_default();
            let refs: Vec<&str> = n.iter().map(String::as_str).collect();
            clip.name_bones(&refs);
        }
        let map = swtor_world::models::match_bones(&skeleton, &clip);
        let pose = clip.skeleton_pose_at(0.0);
        let mut off = vec![];
        let mut driven = 0;
        for (i, bone) in skeleton.skeleton.iter().enumerate() {
            let Some(c) = map.get(i).copied().flatten() else {
                continue;
            };
            driven += 1;
            let rest = bone.local[3];
            let t = pose[c].1;
            let d = ((t.x - rest[0]).powi(2) + (t.y - rest[1]).powi(2) + (t.z - rest[2]).powi(2))
                .sqrt();
            let len = (rest[0].powi(2) + rest[1].powi(2) + rest[2].powi(2)).sqrt();
            off.push((d, bone.name.clone(), len));
        }
        off.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("{path}: {driven} bones driven");
        for (d, name, len) in off.iter().take(8) {
            println!("   {name:28} moved {d:8.3} (rest length {len:.3})");
        }
    }
}
