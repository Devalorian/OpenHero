//! How far a spoken line's face keys move each face bone from the skeleton's
//! rest place, at several times. Usage:
//! face_fit_probe <skeleton path> <conversation> <node> <body type> <class>
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("install");
    let bytes = install
        .read(&a[0])
        .expect("skeleton missing")
        .expect("read");
    let skeleton = fmt_swtor::gr2::read(&bytes).expect("parse");
    let node: i64 = a[2].parse().unwrap();
    let line = swtor_world::face::spoken_line_for(&install, &a[1], node, &a[3], &a[4], false)
        .expect("line");
    println!("line {:.1} s", line.length());
    for t in [0.0, 0.5, 1.0, 2.0] {
        let keys = line.keys_at(t);
        let mut worst: Vec<(f32, String, f32)> = keys
            .iter()
            .filter_map(|k| {
                let bone = skeleton.skeleton.iter().find(|b| b.name == k.name)?;
                let r = bone.local[3];
                let d = ((k.place.x - r[0]).powi(2)
                    + (k.place.y - r[1]).powi(2)
                    + (k.place.z - r[2]).powi(2))
                .sqrt();
                let rq = quat_of(&bone.local);
                let kq = [k.turn.x, k.turn.y, k.turn.z, k.turn.w];
                let n = |q: [f32; 4]| {
                    let l = q.iter().map(|v| v * v).sum::<f32>().sqrt();
                    q.map(|v| v / l)
                };
                let (rq, kq) = (n(rq), n(kq));
                let dot: f32 = (0..4).map(|i| rq[i] * kq[i]).sum::<f32>().abs().min(1.0);
                let angle = (2.0 * dot.acos()).to_degrees();
                Some((angle, k.name.clone(), d * 1000.0))
            })
            .collect();
        worst.sort_by(|x, y| y.0.total_cmp(&x.0));
        println!("at {t:.1} s, {} keys:", keys.len());
        for (d, n, len) in worst.iter().take(5) {
            println!("   {n:24} turned {d:6.1} deg from rest, moved {len:.1} mm");
        }
    }
}

/// A rotation quaternion (x, y, z, w) from a row-vector matrix's 3x3 part;
/// both conventions give the same angle between two such quaternions.
fn quat_of(m: &[[f32; 4]; 4]) -> [f32; 4] {
    let (m00, m11, m22) = (m[0][0], m[1][1], m[2][2]);
    let tr = m00 + m11 + m22;
    if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [
            (m[1][2] - m[2][1]) / s,
            (m[2][0] - m[0][2]) / s,
            (m[0][1] - m[1][0]) / s,
            0.25 * s,
        ]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [
            0.25 * s,
            (m[0][1] + m[1][0]) / s,
            (m[2][0] + m[0][2]) / s,
            (m[1][2] - m[2][1]) / s,
        ]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [
            (m[0][1] + m[1][0]) / s,
            0.25 * s,
            (m[1][2] + m[2][1]) / s,
            (m[2][0] - m[0][2]) / s,
        ]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [
            (m[2][0] + m[0][2]) / s,
            (m[1][2] + m[2][1]) / s,
            0.25 * s,
            (m[0][1] - m[1][0]) / s,
        ]
    }
}
