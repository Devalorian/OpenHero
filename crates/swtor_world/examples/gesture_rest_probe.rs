//! Which idle a body's conversation gestures start and end in.
//!
//! For each gesture clip, this prints the largest bone turn, in degrees,
//! between the gesture's first and last frames and the first frame of each
//! idle. A gesture made to start and end in an idle is close to it at both
//! ends.
//!
//! Usage: `gesture_rest_probe <folder under /resources/anim/> <idle,idle,...> <gesture> [<gesture> ...]`
use fmt_swtor::jba::Jba;

fn load(
    install: &tor_vfs::Install,
    folder: &str,
    name: &str,
    skeleton: &fmt_swtor::gr2::Model,
) -> Option<(Jba, Vec<Option<usize>>)> {
    let path = format!("/resources/anim/{folder}/{name}.jba");
    let Some(Ok(bytes)) = install.read(&path) else {
        return None;
    };
    let mut clip = fmt_swtor::jba::read(&bytes).ok()?;
    if !clip.bones.iter().all(|b| b.name.is_some()) {
        let names = swtor_world::clips::network_names(install, &path)?;
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        clip.name_bones(&refs);
    }
    let map = swtor_world::models::match_bones(skeleton, &clip);
    Some((clip, map))
}

/// The rotation each skeleton joint takes at time `t`, or None where the
/// clip does not drive it.
type Q = [f32; 4];

fn pose(clip: &Jba, map: &[Option<usize>], joints: usize, t: f32) -> Vec<Option<Q>> {
    // `map` is indexed by skeleton joint and gives the clip bone.
    let at = clip.skeleton_pose_at(t);
    let mut out = vec![None; joints];
    for (j, m) in map.iter().enumerate().take(joints) {
        if let Some(c) = m {
            let q = at[*c].0;
            out[j] = Some([q.x, q.y, q.z, q.w]);
        }
    }
    out
}

/// The largest turn between two poses over the joints both drive, in
/// degrees, leaving out the face bones (`fc_`), which gestures do not set.
fn gap(a: &[Option<Q>], b: &[Option<Q>]) -> f32 {
    a.iter()
        .zip(b)
        .filter_map(|(x, y)| {
            let (x, y) = (x.as_ref()?, y.as_ref()?);
            let dot = (x[0] * y[0] + x[1] * y[1] + x[2] * y[2] + x[3] * y[3])
                .abs()
                .min(1.0);
            Some((2.0 * dot.acos()).to_degrees())
        })
        .fold(0.0, f32::max)
}

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = &args[0];
    let last = folder.rsplit('/').next().unwrap();
    let Some(Ok(b)) = install.read(&format!("/resources/art/dynamic/spec/{last}_skeleton.gr2"))
    else {
        panic!("skeleton")
    };
    let skeleton = fmt_swtor::gr2::read(&b).expect("skeleton");
    let joints = skeleton.skeleton.len();
    let idles: Vec<(String, Vec<Option<Q>>)> = args[1]
        .split(',')
        .filter_map(|n| {
            let (c, m) = load(&install, folder, n, &skeleton)?;
            Some((n.to_string(), pose(&c, &m, joints, 0.0)))
        })
        .collect();
    print!("{:32}", "gesture (start / end)");
    for (n, _) in &idles {
        print!(" {n:>22}");
    }
    println!();
    for g in &args[2..] {
        let Some((c, m)) = load(&install, folder, g, &skeleton) else {
            println!("{g}: not found");
            continue;
        };
        let first = pose(&c, &m, joints, 0.0);
        let end = pose(&c, &m, joints, c.length);
        print!("{g:32}");
        for (_, idle) in &idles {
            print!(" {:>10.1} / {:>9.1}", gap(&first, idle), gap(&end, idle));
        }
        println!();
    }
}
