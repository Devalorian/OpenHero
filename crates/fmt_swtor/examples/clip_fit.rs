//! How well clips fit a skeleton: `clip_fit skeleton.gr2 clip.jba...`.
//! Matches bones by name, then compares each shared bone's offset from its
//! parent: its length in the skeleton's rest pose against its length in the
//! clip's first frame. Ratios near 1 mean the same bones in the same units.
//! Then, with the clip in the skeleton's space ([`fmt_swtor::jba::SkeletonSpace`]),
//! how far each bone's turn is from rest: clips leave many bones (face,
//! fingers) at rest, so a right conversion puts many within 2°.
//! Numbers only; nothing is drawn.
fn main() {
    let mut args = std::env::args().skip(1);
    let skel_path = args.next().expect("a skeleton .gr2");
    let skel = fmt_swtor::gr2::read(&std::fs::read(&skel_path).unwrap()).unwrap();
    let rest_len = |name: &str| {
        skel.skeleton.iter().find(|b| b.name == name).map(|b| {
            let t = b.local[3];
            (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt()
        })
    };
    let mut all = vec![];
    for path in args {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(mut clip) = fmt_swtor::jba::read(&bytes) else {
            continue;
        };
        // The 64-bit client's clips carry no bone names; the game writes them
        // in the skeleton's own order, which is how the viewer names them.
        let names: Vec<&str> = skel.skeleton.iter().map(|b| b.name.as_str()).collect();
        clip.name_bones(&names);
        let pose = clip.pose_at(0.0);
        let near = near_rest(&skel, &clip);
        let (mut matched, mut unmatched, mut ratios) = (0, vec![], vec![]);
        for (bone, (q, t)) in clip.bones.iter().zip(&pose) {
            let Some(name) = bone.name.as_deref() else {
                continue;
            };
            if std::env::var("CLIP_DUMP").is_ok()
                && let Some(b) = skel.skeleton.iter().find(|b| b.name == name)
            {
                let m = b.local;
                println!(
                    "DUMP {name} q {} {} {} {} t {} {} {} m {:?} {:?} {:?} {:?}",
                    q.x, q.y, q.z, q.w, t.x, t.y, t.z, m[0], m[1], m[2], m[3]
                );
            }
            match rest_len(name) {
                Some(rest) => {
                    matched += 1;
                    let clip_len = (t.x * t.x + t.y * t.y + t.z * t.z).sqrt();
                    if rest > 1e-4 && clip_len > 1e-4 {
                        ratios.push(clip_len / rest);
                    }
                }
                None => unmatched.push(name.to_string()),
            }
        }
        ratios.sort_by(f32::total_cmp);
        let at = |q: f32| {
            ratios
                .get(((ratios.len().max(1) - 1) as f32 * q) as usize)
                .copied()
                .unwrap_or(f32::NAN)
        };
        println!(
            "{matched}/{} bones matched{}; length ratio clip/rest: median {:.3}, 10th {:.3}, 90th {:.3}; turned within 2° of rest {:.0}%",
            clip.bones.len(),
            if unmatched.is_empty() {
                String::new()
            } else {
                format!(" (unmatched {:?})", &unmatched[..unmatched.len().min(3)])
            },
            at(0.5),
            at(0.1),
            at(0.9),
            near * 100.0
        );
        all.extend(ratios);
    }
    all.sort_by(f32::total_cmp);
    if !all.is_empty() {
        let at = |q: f32| all[((all.len() - 1) as f32 * q) as usize];
        println!(
            "all clips: median {:.3}, 5th {:.3}, 95th {:.3} over {} bone offsets",
            at(0.5),
            at(0.05),
            at(0.95),
            all.len()
        );
    }
}

/// The share of named bones whose first-frame turn, in the skeleton's
/// space, is within 2° of the skeleton's rest turn.
fn near_rest(skel: &fmt_swtor::gr2::Model, clip: &fmt_swtor::jba::Jba) -> f32 {
    use fmt_swtor::math::{Quat, V3};
    let (mut near, mut all) = (0, 0);
    for (bone, (q, _)) in clip.bones.iter().zip(clip.skeleton_pose_at(0.0)) {
        let Some(b) = bone
            .name
            .as_deref()
            .and_then(|n| skel.skeleton.iter().find(|b| b.name == n))
        else {
            continue;
        };
        // Rows are for row vectors: each row is a column of the rotation.
        let m = b.local;
        let col = |i: usize| V3::new(m[i][0], m[i][1], m[i][2]);
        let rest = Quat::from_columns(col(0), col(1), col(2));
        all += 1;
        if rest.same_turn(q, 1.0 - 1.0f32.to_radians().cos()) {
            near += 1;
        }
    }
    near as f32 / all.max(1) as f32
}
