//! Cloth bones, bound to a SWTOR skeleton: reads the particles a `.clo` file
//! defines and binds them into [`physics::cloth::Cloth`].

use std::collections::HashMap;

use fmt_swtor::clo;
use fmt_swtor::gr2::{self, Mat4};
use fmt_swtor::math::V3;

pub use physics::cloth::{Anchor, Bone, Capsule, Cloth, IDENTITY, Link, Sim};

use crate::skin::rest_world;
use crate::spawners::GR2_TO_METRES;

/// A point under a row-vector matrix, in metres.
fn point(m: &Mat4, p: [f32; 3]) -> V3 {
    V3::new(
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    )
}

fn origin(m: &Mat4) -> V3 {
    V3::new(m[3][0], m[3][1], m[3][2])
}

/// The body parts cloth collides with: the bone each capsule starts at, the
/// bone it ends at, and its radius in metres. The names are the humanoid
/// skeleton's (`b*new_skeleton.gr2`); a capsule whose bones a skeleton lacks
/// is left out.
const BODY: &[(&str, &str, f32, bool)] = &[
    ("Pelvis", "LowerBack", 0.15, false),
    ("LowerBack", "Chest1", 0.14, false),
    ("Chest1", "Neck", 0.13, false),
    ("Neck", "Head", 0.05, false),
    ("Head", "Head", 0.09, false),
    // A thigh is this wide on the body type the clothes are authored for.
    // A robe's particles sit inside its own shell, so a thinner capsule let
    // the leg pass through the cloth between two particles.
    ("LeftHip", "LeftKnee", 0.095, false),
    // A knee's armour is wider than the cloth drawn over it, and the cloth is
    // authored close enough that it can start behind the plate. The knee
    // sphere pushes at its whole radius so the hem sits in front of it.
    ("LeftKnee", "LeftKnee", 0.13, true),
    ("LeftKnee", "LeftAnkle", 0.075, false),
    ("RightHip", "RightKnee", 0.095, false),
    ("RightKnee", "RightKnee", 0.13, true),
    ("RightKnee", "RightAnkle", 0.075, false),
    ("LeftShoulder", "LeftElbow", 0.055, false),
    ("RightShoulder", "RightElbow", 0.055, false),
    ("LeftElbow", "LeftWrist", 0.045, false),
    ("RightElbow", "RightWrist", 0.045, false),
];

/// The closest point to `p` on the segment from `a` to `b`.
fn closest_on_segment(p: V3, a: V3, b: V3) -> V3 {
    let ab = b - a;
    let length = ab.dot(ab);
    if length < 1e-10 {
        return a;
    }
    let t = ((p - a).dot(ab) / length).clamp(0.0, 1.0);
    a + ab * t
}

/// Converts a skeleton-frame matrix (`rest_world` / `pose_world`) into the
/// model's own frame (`HALF_TURN_Y * m * HALF_TURN_Y`), so bone origins and
/// rotations match `.clo` rest positions and Bevy's model-space joints.
pub fn model_frame(m: &Mat4) -> Mat4 {
    gr2::mul(&gr2::HALF_TURN_Y, &gr2::mul(m, &gr2::HALF_TURN_Y))
}

/// Converts a slice of skeleton-frame bone matrices into the model's own frame.
pub fn model_pose(posed: &[Mat4]) -> Vec<Mat4> {
    posed.iter().map(model_frame).collect()
}

/// `file`'s particles bound to `skeleton`: each one's place in the rest frame
/// of the bone it names, and links from the file's strands and from
/// particles that sit near each other at rest.
pub fn bind(file: &clo::Cloth, skeleton: &gr2::Model) -> Result<Cloth, String> {
    let place: HashMap<&str, usize> = skeleton
        .skeleton
        .iter()
        .enumerate()
        .map(|(i, bone)| (bone.name.as_str(), i))
        .collect();
    let rest = model_pose(&rest_world(skeleton));
    // A strand's root is the particle the file hangs the chain from, so it
    // stays where the body puts it whatever the file's flag says.
    let mut strand_root = vec![false; file.bones.len()];
    for strand in &file.strands {
        if let Some(root) = strand_root.get_mut(strand.root) {
            *root = true;
        }
    }
    let mut bones = Vec::with_capacity(file.bones.len());
    for bone in &file.bones {
        let Some(&parent) = place.get(bone.parent.as_str()) else {
            return Err(format!(
                "{}: the skeleton has no bone {} for it to hang from",
                bone.name, bone.parent
            ));
        };
        let at = bone.rest.map(|x| x * GR2_TO_METRES);
        let inverse = gr2::inverse(&rest[parent])
            .ok_or_else(|| format!("{}: its parent's rest place cannot be inverted", bone.name))?;
        let hold = if bone.pinned {
            1.0
        } else if let Some(w) = bone.hold {
            w
        } else {
            1.0
        };
        // The `0x68` pin flag marks a particle the body carries rather than
        // one the solver moves. Every particle of a skirt and most of a
        // robe's waistband are flagged, so taking the flag literally left
        // the garment rigid to the knees and the legs passed through it.
        // Only the anchors of the body keep it: the head and neck for hair
        // and lekku, the pelvis for a robe's waistband, and a strand's root.
        let anchor_name = skeleton.skeleton[parent].name.as_str();
        let body_anchor = anchor_name.eq_ignore_ascii_case("Head")
            || anchor_name.eq_ignore_ascii_case("Neck")
            || anchor_name.eq_ignore_ascii_case("Pelvis");
        bones.push(Bone {
            name: bone.name.clone(),
            parent,
            parent_inverse: inverse,
            local: point(&inverse, at).to_array(),
            rest: at,
            hold,
            pinned: bone.pinned && (body_anchor || strand_root[bones.len()]),
            anchor: Anchor::Bone,
            max_angle: std::f32::consts::PI,
        });
    }

    let mut links: Vec<Link> = Vec::new();
    let joined = |links: &[Link], i: usize, j: usize| {
        links
            .iter()
            .any(|l| (l.a == i && l.b == j) || (l.a == j && l.b == i))
    };
    for strand in &file.strands {
        let (a, b) = (strand.root, strand.tip);
        if a == b || a >= bones.len() || b >= bones.len() || joined(&links, a, b) {
            continue;
        }
        let rest = strand.rest_length * GR2_TO_METRES;
        // The file's stretch is the longest the strand may get; a value
        // below the rest length is not a limit.
        let stretch = strand.stretch * GR2_TO_METRES;
        links.push(Link {
            a,
            b,
            rest,
            max: if stretch > rest { stretch } else { rest * 1.1 },
            stiffness: 1.0,
        });
        bones[b].anchor = Anchor::Particle(a);
    }
    let head_or_neck = bones
        .iter()
        .filter(|b| {
            let name = skeleton.skeleton[b.parent].name.as_str();
            name.eq_ignore_ascii_case("Head") || name.eq_ignore_ascii_case("Neck")
        })
        .count();
    let is_hair = !bones.is_empty() && head_or_neck * 2 >= bones.len();
    let has_authored_holds = file.bones.iter().any(|b| b.hold.is_some() || b.pinned);
    if !has_authored_holds {
        // Fallback when a .clo has no 0x68 per-bone hold block: fall off with
        // distance from the parent bone.
        let reach: Vec<f32> = bones
            .iter()
            .map(|b| (V3::from_array(b.rest) - origin(&rest[b.parent])).length())
            .collect();
        let near = reach.iter().cloned().fold(f32::INFINITY, f32::min);
        let far = reach.iter().cloned().fold(0.0, f32::max);
        if far - near > 0.02 {
            for (bone, r) in bones.iter_mut().zip(&reach) {
                let t = (r - near) / (far - near);
                bone.hold = 1.0 - 0.85 * t.clamp(0.0, 1.0);
            }
        }
    }

    // Only build heuristic neighbour links when the file has no strands of its
    // own and actually has dynamic (unpinned) bones.
    if file.strands.is_empty() && bones.iter().any(|b| !b.pinned) {
        let near_of = |i: usize| -> Vec<(f32, usize)> {
            let mut near: Vec<(f32, usize)> = (0..bones.len())
                .filter(|&j| j != i)
                // Never stitch left and right halves of a split skirt or coat.
                .filter(|&j| bones[i].rest[0] * bones[j].rest[0] >= -0.02)
                .map(|j| {
                    let d = V3::from_array(bones[j].rest) - V3::from_array(bones[i].rest);
                    (d.length(), j)
                })
                .filter(|(d, _)| *d <= 0.30)
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            near.truncate(3);
            near
        };
        let neighbours: Vec<Vec<(f32, usize)>> = (0..bones.len()).map(near_of).collect();
        for (i, near) in neighbours.iter().enumerate() {
            for &(d, j) in near {
                if !joined(&links, i, j) {
                    links.push(Link {
                        a: i,
                        b: j,
                        rest: d,
                        max: d * 1.1,
                        stiffness: 1.0,
                    });
                }
            }
        }
        let direct = links.len();
        for i in 0..bones.len() {
            for &(_, j) in &neighbours[i] {
                for &(_, k) in &neighbours[j] {
                    if k == i || joined(&links[..direct], i, k) || joined(&links[direct..], i, k) {
                        continue;
                    }
                    let d =
                        (V3::from_array(bones[k].rest) - V3::from_array(bones[i].rest)).length();
                    links.push(Link {
                        a: i,
                        b: k,
                        rest: d,
                        max: d * 1.2,
                        stiffness: 0.25,
                    });
                }
            }
        }
    }

    let mut capsules = Vec::new();
    for &(a, b, radius, full) in BODY {
        let (Some(&a), Some(&b)) = (place.get(a), place.get(b)) else {
            continue;
        };
        let (pa, pb) = (origin(&rest[a]), origin(&rest[b]));
        let per_particle = bones
            .iter()
            .map(|bone| {
                let p = V3::from_array(bone.rest);
                let d = (p - closest_on_segment(p, pa, pb)).length();
                // A particle that rests inside its capsule keeps the
                // clearance it was authored with. A hair's roots sit inside
                // the head, and a robe's hem passes close to the knees, so
                // pushing those out to the full radius would tear the piece
                // away from the body. One that rests outside takes the whole
                // radius, which is what stops a leg passing through it. A
                // knee plate is the exception: the cloth is authored behind
                // it, so it is lifted to the plate's own radius.
                if full && !is_hair {
                    radius
                } else if d < radius {
                    d
                } else {
                    radius
                }
            })
            .collect();
        capsules.push(Capsule {
            a,
            b,
            radius,
            per_particle,
            full,
        });
    }

    let cone = if is_hair { 0.75 } else { 1.25 };
    for bone in &mut bones {
        bone.max_angle = cone;
    }

    Ok(Cloth {
        bones,
        links,
        capsules,
        gravity: V3::from_array(file.gravity).length(),
        drag: file.drag,
        is_hair,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gr2::{Bone as Gr2Bone, Bounds, Kind, Model};

    fn bone(name: &str, parent: Option<u32>, y: f32) -> Gr2Bone {
        Gr2Bone {
            name: name.to_string(),
            parent,
            local: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, y, 0.0, 1.0],
            ],
            inverse_bind: Default::default(),
        }
    }

    /// A root and a head at 1.6 m.
    fn skeleton() -> Model {
        Model {
            kind: Kind::Skeleton,
            bounds: Bounds::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![bone("Root", None, 0.0), bone("Head", Some(0), 0.16)],
            attachments: vec![],
        }
    }

    fn cloth() -> (clo::Cloth, Model) {
        let file = clo::Cloth {
            gravity: [0.0, -0.3, 0.0],
            drag: 0.0,
            bones: vec![clo::Bone {
                name: "newtonparticle_root".into(),
                parent: "Head".into(),
                rest: [0.005, 0.17, 0.0],
                direction: [0.0, -1.0, 0.0],
                twist: 0.0,
                link: -1,
                hold: None,
                pinned: false,
            }],
            strands: vec![],
        };
        (file, skeleton())
    }

    fn turn_about_y(m: &Mat4, degrees: f32, pivot: V3) -> Mat4 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut turn = [
            [cos, 0.0, sin, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [-sin, 0.0, cos, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let p = pivot.to_array();
        let mut shift = [0f32; 3];
        for (j, slot) in shift.iter_mut().enumerate() {
            *slot = p[j] - (0..3).map(|i| p[i] * turn[i][j]).sum::<f32>();
        }
        turn[3][..3].copy_from_slice(&shift);
        gr2::mul(m, &turn)
    }

    #[test]
    fn a_particle_stays_where_its_parent_rests() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        assert_eq!(bound.bones.len(), 1);
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bound);
        for _ in 0..120 {
            sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        }
        let drop = V3::from_array(sim.cloth.bones[0].rest) - V3::from_array(sim.pos[0].to_array());
        assert!(drop.y > 0.0 && drop.y < 0.03, "{drop:?}");
        assert!(drop.x.abs() < 1e-3 && drop.z.abs() < 1e-3, "{drop:?}");
    }

    #[test]
    fn a_joint_takes_its_particles_place_and_its_parents_turn() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bound);
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        let places = sim.joint_places(&rest);
        let at = V3::new(places[0][3][0], places[0][3][1], places[0][3][2]);
        assert!(
            (at - V3::from_array(sim.pos[0].to_array())).length() < 1e-5,
            "{at:?}"
        );
        assert!((places[0][0][0] - 1.0).abs() < 1e-5, "{:?}", places[0][0]);
        assert!((places[0][2][2] - 1.0).abs() < 1e-5, "{:?}", places[0][2]);

        let head = &rest[1];
        let pivot = V3::new(head[3][0], head[3][1], head[3][2]);
        let mut posed = rest.clone();
        posed[1] = turn_about_y(head, 90.0, pivot);
        for _ in 0..240 {
            sim.step(&posed, &IDENTITY, 1.0 / 120.0);
        }
        let places = sim.joint_places(&posed);
        assert!((places[0][0][2] - 1.0).abs() < 0.05, "{:?}", places[0][0]);
        assert!(places[0][0][0].abs() < 0.05, "{:?}", places[0][0]);
    }

    #[test]
    fn a_turned_parent_carries_its_particle_and_the_particle_lags() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        let rest = rest_world(&skeleton);
        let head = &rest[1];
        let pivot = V3::new(head[3][0], head[3][1], head[3][2]);
        let mut posed = rest.clone();
        posed[1] = turn_about_y(head, 90.0, pivot);
        let mut sim = Sim::new(bound);
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        let start = sim.pos[0];
        sim.step(&posed, &IDENTITY, 1.0 / 120.0);
        let early = sim.pos[0] - start;
        for _ in 0..240 {
            sim.step(&posed, &IDENTITY, 1.0 / 120.0);
        }
        let target = [pivot.x, 1.7, pivot.z + 0.05];
        assert!(
            (sim.pos[0] - physics::cloth::Vec3::from_array(target)).length() < 0.02,
            "{:?}",
            sim.pos[0]
        );
        assert!(early.length() > 0.0 && early.length() < 0.02, "{early:?}");
    }

    #[test]
    fn a_body_that_moves_leaves_its_cloth_behind_for_a_moment() {
        let (file, skeleton) = cloth();
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bind(&file, &skeleton).unwrap());
        for _ in 0..60 {
            sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        }
        let before = sim.pos[0];
        let mut moved = IDENTITY;
        moved[3][0] = 0.05;
        sim.step(&rest, &moved, 1.0 / 60.0);
        let went = sim.pos[0].x - before.x;
        assert!(went > 0.0 && went < 0.05, "{went}");
        let joint = sim.joint_places(&rest)[0];
        assert!(joint[3][0] < sim.cloth.bones[0].rest[0], "{:?}", joint[3]);
        for _ in 0..240 {
            sim.step(&rest, &moved, 1.0 / 120.0);
        }
        assert!(
            (sim.pos[0].x - (before.x + 0.05)).abs() < 0.01,
            "{:?}",
            sim.pos[0]
        );
    }

    #[test]
    fn a_particle_cannot_enter_the_head() {
        let (mut file, skeleton) = cloth();
        file.bones[0].rest = [0.012, 0.16, 0.0];
        let rest = rest_world(&skeleton);
        let mut sim = Sim::new(bind(&file, &skeleton).unwrap());
        sim.cloth.gravity = 0.0;
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        sim.pos[0] = physics::cloth::Vec3::new(0.02, 1.6, 0.0);
        sim.step(&rest, &IDENTITY, 1.0 / 120.0);
        let head = physics::cloth::Vec3::new(0.0, 1.6, 0.0);
        assert!((sim.pos[0] - head).length() >= 0.089, "{:?}", sim.pos[0]);
    }

    #[test]
    fn a_slow_frame_moves_as_far_as_several_fast_ones() {
        let (file, skeleton) = cloth();
        let rest = rest_world(&skeleton);
        let head = &rest[1];
        let pivot = V3::new(head[3][0], head[3][1], head[3][2]);
        let run = |frames: usize| {
            let dt = 0.2 / frames as f32;
            let mut sim = Sim::new(bind(&file, &skeleton).unwrap());
            sim.step(&rest, &IDENTITY, dt);
            for n in 1..=frames {
                let mut posed = rest.clone();
                posed[1] = turn_about_y(head, 90.0 * n as f32 / frames as f32, pivot);
                sim.step(&posed, &IDENTITY, dt);
            }
            sim.pos[0]
        };
        let fast = run(24);
        let slow = run(4);
        assert!((fast - slow).length() < 0.01, "{fast:?} {slow:?}");
    }

    #[test]
    fn head_anchored_cloth_is_detected_as_hair_with_tight_lag() {
        let (file, skeleton) = cloth();
        let bound = bind(&file, &skeleton).unwrap();
        assert!(
            bound.is_hair,
            "Head-anchored cloth should be detected as hair"
        );
        let sim = Sim::new(bound);
        assert!(sim.spring > 200.0);
        assert!(sim.max_lag <= 0.25);
    }

    /// A skeleton with a pelvis and a knee, where a robe and a skirt hang.
    fn leg_skeleton() -> Model {
        Model {
            kind: Kind::Skeleton,
            bounds: Bounds::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![
                bone("Root", None, 0.0),
                bone("Pelvis", Some(0), 1.0),
                bone("LeftKnee", Some(0), 0.4),
            ],
            attachments: vec![],
        }
    }

    #[test]
    fn a_flagged_waistband_stays_put_but_a_flagged_skirt_particle_simulates() {
        let hanging = |name: &str, parent: &str| clo::Bone {
            name: name.into(),
            parent: parent.into(),
            rest: [0.02, 0.1, 0.0],
            direction: [0.0, -1.0, 0.0],
            twist: 0.0,
            link: -1,
            hold: Some(1.0),
            pinned: true,
        };
        let file = clo::Cloth {
            gravity: [0.0, -0.3, 0.0],
            drag: 0.0,
            bones: vec![hanging("waist", "Pelvis"), hanging("hem", "LeftKnee")],
            strands: vec![],
        };
        let bound = bind(&file, &leg_skeleton()).unwrap();
        assert!(bound.bones[0].pinned, "the pelvis carries the waistband");
        assert!(
            !bound.bones[1].pinned,
            "a skirt particle on the knee must be simulated, or the leg passes through it"
        );
    }

    #[test]
    fn hair_sags_less_at_rest_than_a_cape() {
        let (file, skeleton) = cloth();
        let rest = rest_world(&skeleton);
        let mut hair_sim = Sim::new(bind(&file, &skeleton).unwrap());
        let mut cape_cloth = bind(&file, &skeleton).unwrap();
        cape_cloth.is_hair = false;
        let mut cape_sim = Sim::new(cape_cloth);
        for _ in 0..60 {
            hair_sim.step(&rest, &IDENTITY, 1.0 / 60.0);
            cape_sim.step(&rest, &IDENTITY, 1.0 / 60.0);
        }
        let rest_y = hair_sim.cloth.bones[0].rest[1];
        let hair_sag = rest_y - hair_sim.pos[0].y;
        let cape_sag = rest_y - cape_sim.pos[0].y;
        assert!(
            hair_sag < cape_sag * 0.5,
            "hair sag {hair_sag} should be much smaller than cape sag {cape_sag}"
        );
    }

    #[test]
    fn off_centre_and_translated_bones_follow_the_model_frame() {
        // In skeleton space LeftKnee sits at x = -0.1 m; in model space (half
        // a turn about Y) it sits at x = +0.1 m. A particle at x = +0.1 m in
        // model space should bind at local zero and move in -Z when the
        // skeleton translates +Z in skeleton space.
        let mut skel = leg_skeleton();
        skel.skeleton[2].local[3][0] = -0.01;
        let file = clo::Cloth {
            gravity: [0.0, 0.0, 0.0],
            drag: 0.0,
            bones: vec![clo::Bone {
                name: "hem".into(),
                parent: "LeftKnee".into(),
                rest: [0.01, 0.04, 0.0],
                direction: [0.0, -1.0, 0.0],
                twist: 0.0,
                link: -1,
                hold: Some(1.0),
                pinned: false,
            }],
            strands: vec![],
        };
        let bound = bind(&file, &skel).unwrap();
        assert!(
            bound.bones[0].local[0].abs() < 1e-5,
            "particle should sit on the model-space knee: {:?}",
            bound.bones[0].local
        );
        let mut posed = rest_world(&skel);
        posed[2][3][2] = 1.5;
        let model_posed = model_pose(&posed);
        let mut sim = Sim::new(bound);
        sim.snap_to_pose(&model_posed, &IDENTITY);
        let joint = sim.joint_places(&model_posed)[0];
        assert!((joint[3][0] - 0.1).abs() < 1e-5, "{:?}", joint[3]);
        assert!((joint[3][2] + 1.5).abs() < 1e-5, "{:?}", joint[3]);
    }
}
