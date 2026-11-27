//! Checks `.jba` clips for smooth motion: `jba_check file...`. For each
//! clip, the bone names it carries and how far bones turn from one frame to
//! the next (real motion is smooth; misread keys jump). No drawing.
fn main() {
    let mut all = vec![];
    for path in std::env::args().skip(1) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(clip) = fmt_swtor::jba::read(&bytes) else {
            println!("{path}: not read");
            continue;
        };
        let names: Vec<&str> = clip
            .bones
            .iter()
            .filter_map(|b| b.name.as_deref())
            .collect();
        let mut steps = vec![];
        let frames = clip.frames.max(2);
        let mut prev = clip.pose_at(0.0);
        for f in 1..frames {
            let pose = clip.pose_at(f as f32 / clip.fps);
            for (k, ((a, _), (b, _))) in prev.iter().zip(&pose).enumerate() {
                let dot = (a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w)
                    .abs()
                    .min(1.0);
                let deg = 2.0 * dot.acos().to_degrees();
                if deg > 40.0 && std::env::var("JBA_JUMPS").is_ok() {
                    println!(
                        "  jump {deg:.0} deg at frame {f} bone {k} {:?}",
                        clip.bones[k].name
                    );
                }
                steps.push(deg);
            }
            prev = pose;
        }
        steps.sort_by(f32::total_cmp);
        let at = |q: f32| steps[((steps.len() - 1) as f32 * q) as usize];
        println!(
            "{} named bones (e.g. {:?}); per-frame turn: median {:.2} deg, 99th percentile {:.1}, max {:.1}",
            names.len(),
            &names[..names.len().min(4)],
            at(0.5),
            at(0.99),
            at(1.0)
        );
        all.extend(steps);
    }
    all.sort_by(f32::total_cmp);
    if !all.is_empty() {
        let at = |q: f32| all[((all.len() - 1) as f32 * q) as usize];
        println!(
            "all clips: median {:.2} deg, 99th {:.1}, 99.9th {:.1}",
            at(0.5),
            at(0.99),
            at(0.999)
        );
    }
}
