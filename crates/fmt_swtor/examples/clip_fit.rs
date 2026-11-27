//! How well clips fit a skeleton: `clip_fit skeleton.gr2 clip.jba...`.
//! Matches bones by name, then compares each shared bone's offset from its
//! parent: its length in the skeleton's rest pose against its length in the
//! clip's first frame. Ratios near 1 mean the same bones in the same units.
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
        let Ok(clip) = fmt_swtor::jba::read(&bytes) else {
            continue;
        };
        let pose = clip.pose_at(0.0);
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
            "{matched}/{} bones matched{}; length ratio clip/rest: median {:.3}, 10th {:.3}, 90th {:.3}",
            clip.bones.len(),
            if unmatched.is_empty() {
                String::new()
            } else {
                format!(" (unmatched {:?})", &unmatched[..unmatched.len().min(3)])
            },
            at(0.5),
            at(0.1),
            at(0.9)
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
