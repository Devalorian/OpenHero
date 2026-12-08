//! Whether every non-humanoid body type in the install can be dressed and
//! animated: its skeleton, its animation folder, and an idle, a walk and a
//! run found the way the viewer finds them (`clips::body_folder` and
//! `clips::library_clip`), each checked to drive the skeleton's bones.
//!
//! Usage: `creature_sets_probe [body type ...]`. With no body types it takes
//! every body type in `data/anim/bodies.txt` outside `humanoid/`.
fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let mut bodies: Vec<String> = std::env::args().skip(1).collect();
    if bodies.is_empty() {
        bodies = swtor_world::clips::body_table()
            .into_iter()
            .filter(|(_, f)| !f.starts_with("humanoid/"))
            .map(|(b, _)| b)
            .collect();
    }
    let dictionary = swtor_world::clips::game_clip_names(&install);
    let (mut good, mut bad) = (0, 0);
    for body in &bodies {
        let skeleton_path = format!("/resources/art/dynamic/spec/{body}_skeleton.gr2");
        let skeleton = match install.read(&skeleton_path) {
            Some(Ok(b)) => fmt_swtor::gr2::read(&b).ok(),
            _ => None,
        };
        let Some(skeleton) = skeleton else {
            println!("{body:28} NO SKELETON");
            bad += 1;
            continue;
        };
        let folder = swtor_world::clips::body_folder(&install, body).unwrap_or_default();
        let mut parts = vec![];
        let mut ok = true;
        let roles: [(&str, &[&str]); 3] = [
            ("idle", swtor_world::clips::IDLE_NAMES),
            ("walk", &["mv_walk_forward", "walk"]),
            ("run", &["mv_run_forward", "run"]),
        ];
        for (role, names) in roles {
            // The viewer asks the folder's library first, then the lists.
            let found = names.iter().find_map(|n| {
                swtor_world::clips::library_clip(&install, &folder, n).or_else(|| {
                    swtor_world::clips::choose(dictionary.lines(), &format!("{body}/{n}"))
                        .map(str::to_string)
                })
            });
            let Some(path) = found else {
                parts.push(format!("{role}: none"));
                ok &= role != "idle";
                continue;
            };
            let Some(Ok(bytes)) = install.read(&path) else {
                continue;
            };
            let Ok(mut clip) = fmt_swtor::jba::read(&bytes) else {
                parts.push(format!("{role}: unreadable"));
                ok = false;
                continue;
            };
            if !clip.bones.iter().all(|b| b.name.is_some())
                && let Some(n) = swtor_world::clips::network_names(&install, &path)
            {
                let refs: Vec<&str> = n.iter().map(String::as_str).collect();
                clip.name_bones(&refs);
            }
            let map = swtor_world::models::match_bones(&skeleton, &clip);
            let driven = map.iter().filter(|m| m.is_some()).count();
            let fit = swtor_world::retarget::measure(&clip, &skeleton, &map);
            if std::env::var("SETS_DEBUG").is_ok() {
                println!("   {role}: {fit:?}");
            }
            let name = path.rsplit('/').next().unwrap_or(&path);
            parts.push(format!(
                "{role}: {name} ({driven}/{} bones{})",
                skeleton.skeleton.len(),
                if fit.fits() {
                    String::new()
                } else {
                    format!(", retargeted x{:.2}", fit.length_ratio)
                }
            ));
            ok &= driven > 0;
        }
        if ok {
            good += 1
        } else {
            bad += 1
        }
        println!(
            "{body:28} {} {}  {}",
            if ok { "ok " } else { "BAD" },
            if folder.is_empty() {
                "(lists only)"
            } else {
                folder.trim_start_matches("/resources/anim/")
            },
            parts.join("; ")
        );
    }
    println!("{good} body types animate, {bad} do not");
}
