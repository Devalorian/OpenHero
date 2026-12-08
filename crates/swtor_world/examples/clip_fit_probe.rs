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
    if std::env::var("FIT_TREE").is_ok() {
        for (i, b) in skeleton.skeleton.iter().enumerate().take(14) {
            let t = b.local[3];
            println!(
                "{i:3} {:24} parent {:?} offset ({:.3}, {:.3}, {:.3})",
                b.name, b.parent, t[0], t[1], t[2]
            );
        }
    }
    // `--folder <anim folder>`: every clip in the folder, with its fit.
    if args.get(1).map(String::as_str) == Some("--folder") {
        let folder = format!("/anim/{}/", args[2].trim_matches('/'));
        let (mut fit, mut unfit) = (vec![], vec![]);
        for path in names
            .lines()
            .filter(|p| p.contains(&folder) && p.ends_with(".jba"))
        {
            let rest = &path[path.find(&folder).unwrap() + folder.len()..];
            if rest.contains('/') {
                continue;
            }
            let Some(Ok(bytes)) = install.read(path) else {
                continue;
            };
            let Ok(mut clip) = fmt_swtor::jba::read(&bytes) else {
                continue;
            };
            if !clip.bones.iter().all(|b| b.name.is_some()) {
                let n = swtor_world::clips::network_names(&install, path).unwrap_or_default();
                let refs: Vec<&str> = n.iter().map(String::as_str).collect();
                clip.name_bones(&refs);
            }
            let map = swtor_world::models::match_bones(&skeleton, &clip);
            let f = swtor_world::retarget::measure(&clip, &skeleton, &map);
            let line = format!(
                "{rest:48} {:>3}/{:<3} off, ratio {:.2}",
                f.off, f.driven, f.length_ratio
            );
            if f.fits() {
                fit.push(line)
            } else {
                unfit.push(line)
            }
        }
        println!("{} clips fit, {} do not", fit.len(), unfit.len());
        for l in &unfit {
            println!("  does not fit: {l}");
        }
        for l in fit.iter().filter(|l| l.contains("idle")).take(40) {
            println!("  fits: {l}");
        }
        return;
    }
    for query in &args[1..] {
        // A full install path is taken as it is; anything else is looked
        // up in the hash dictionary's clip lists.
        let path = if query.starts_with('/') {
            Some(query.as_str())
        } else {
            swtor_world::clips::choose(names.lines(), query)
        };
        let Some(path) = path else {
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
            let tl = (t.x * t.x + t.y * t.y + t.z * t.z).sqrt();
            off.push((
                d,
                format!(
                    "{}{}",
                    bone.name,
                    if clip.bones[c].moves { " [keys]" } else { "" }
                ),
                len,
                tl,
            ));
        }
        off.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("{path}: {driven} bones driven");
        let show: usize = std::env::var("FIT_SHOW")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(8);
        let off_count = off.iter().filter(|o| o.0 > 0.002).count();
        println!("   {off_count} of {driven} bones are more than 2 cm from rest");
        for (d, name, len, tl) in off.iter().take(show) {
            println!("   {name:28} moved {d:8.3} (rest length {len:.3}, clip length {tl:.3})");
        }
    }
}
