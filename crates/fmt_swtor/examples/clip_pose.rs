//! Poses a skeleton with a clip and reports heights over the clip:
//! `clip_pose skeleton.gr2 clip.jba...`. For a standing humanoid the head
//! stays above the pelvis and the pelvis above the feet. Numbers only.
fn main() {
    let mut args = std::env::args().skip(1);
    let skel =
        fmt_swtor::gr2::read(&std::fs::read(args.next().expect("a skeleton")).unwrap()).unwrap();
    let find = |part: &str| {
        skel.skeleton
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case(part))
    };
    let (head, pelvis, foot) = (find("Head"), find("Pelvis"), find("LeftAnkle"));
    let (Some(head), Some(pelvis), Some(foot)) = (head, pelvis, foot) else {
        println!("no Head/Pelvis/LeftAnkle bone");
        return;
    };
    for path in args {
        let Ok(clip) = fmt_swtor::jba::read(&std::fs::read(&path).unwrap()) else {
            continue;
        };
        let (mut upright, mut lowest, mut highest) = (0, f32::MAX, f32::MIN);
        for f in 0..clip.frames {
            let pose = clip.skeleton_pose_at(f as f32 / clip.fps);
            let world = skel.posed(&|name: &str| {
                clip.bones
                    .iter()
                    .position(|b| b.name.as_deref() == Some(name))
                    .map(|i| pose[i])
            });
            let y = |i: usize| world[i][3][1];
            if y(head) > y(pelvis) && y(pelvis) > y(foot) {
                upright += 1;
            }
            lowest = lowest.min(y(foot) - y(pelvis));
            if f == 0 && std::env::var("CLIP_BOUNDS").is_ok() {
                let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                for m in &world {
                    for k in 0..3 {
                        lo[k] = lo[k].min(m[3][k]);
                        hi[k] = hi[k].max(m[3][k]);
                    }
                }
                println!("  first frame bounds {lo:?} .. {hi:?}");
            }
            highest = highest.max(y(head) - y(pelvis));
        }
        println!(
            "{}: upright in {upright}/{} frames; foot to pelvis down to {lowest:.3}, head up to {highest:.3}",
            path.rsplit('/').next().unwrap_or(&path),
            clip.frames
        );
    }
}
