//! `tor cloth <model.gr2>`: the particle bones behind a hair, a skirt or a
//! cape, read from the `.clo` beside the model, bound to the body skeleton
//! and stepped for a moment so the binding can be checked without a window.

use std::collections::HashMap;

use fmt_swtor::gr2;
use fmt_swtor::math::V3;
use tor_vfs::Install;

use swtor_world::cloth as solver;
use swtor_world::skin;
use swtor_world::spawners::GR2_TO_METRES;

pub struct Ask {
    pub what: String,
    pub skeleton: String,
    pub seconds: f32,
}

/// The `.clo` that goes with a model: the same path, the other extension.
fn cloth_path(what: &str) -> Option<String> {
    let stem = what
        .strip_suffix(".gr2")
        .or_else(|| what.strip_suffix(".GR2"))?;
    Some(format!("{stem}.clo"))
}

fn read(install: &Install, path: &str, what: &str) -> Vec<u8> {
    match swtor_world::clips::read_spec(install, path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{what}: {error}");
            std::process::exit(1)
        }
    }
}

/// A turn about the world's y axis, through `pivot`, after `m` has been
/// applied: a head's turn that leaves the joint where it is.
fn turn_about_y(m: &gr2::Mat4, degrees: f32, pivot: V3) -> gr2::Mat4 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut turn = [
        [cos, 0.0, sin, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [-sin, 0.0, cos, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let p = pivot.to_array();
    for j in 0..3 {
        turn[3][j] = p[j] - (0..3).map(|i| p[i] * turn[i][j]).sum::<f32>();
    }
    gr2::mul(m, &turn)
}

pub fn show(install: &Install, ask: &Ask) {
    let Some(cloth_at) = cloth_path(&ask.what) else {
        eprintln!("{}: name a .gr2 model (its .clo sits beside it)", ask.what);
        std::process::exit(1)
    };
    let model = match gr2::read(&read(install, &ask.what, &ask.what)) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("{}: {error}", ask.what);
            std::process::exit(1)
        }
    };
    let file = match fmt_swtor::clo::read(&read(install, &cloth_at, &cloth_at)) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("{cloth_at}: {error}");
            std::process::exit(1)
        }
    };
    let skeleton = match gr2::read(&read(install, &ask.skeleton, &ask.skeleton)) {
        Ok(skeleton) => skeleton,
        Err(error) => {
            eprintln!("{}: {error}", ask.skeleton);
            std::process::exit(1)
        }
    };

    let vertices: Vec<V3> = model
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.vertices)
        .map(|v| V3::from_array(v.position.map(|x| x * GR2_TO_METRES)))
        .collect();
    println!(
        "{}: {:?}, {} mesh(es), {} vertices",
        ask.what,
        model.kind,
        model.meshes.len(),
        vertices.len()
    );
    println!(
        "skeleton: {} ({} bones)",
        ask.skeleton,
        skeleton.skeleton.len()
    );
    println!(
        "cloth: {} particles, {} strands, gravity {:.2} m/s^2, drag {:.5}",
        file.bones.len(),
        file.strands.len(),
        V3::from_array(file.gravity).length(),
        file.drag
    );

    let bound = match solver::bind(&file, &skeleton) {
        Ok(bound) => bound,
        Err(error) => {
            eprintln!("{cloth_at}: {error}");
            std::process::exit(1)
        }
    };
    let parents: HashMap<usize, usize> =
        bound.bones.iter().fold(HashMap::new(), |mut acc, bone| {
            *acc.entry(bone.parent).or_default() += 1;
            acc
        });
    let names: Vec<String> = parents
        .iter()
        .map(|(parent, count)| format!("{} ({count})", skeleton.skeleton[*parent].name))
        .collect();
    println!(
        "bind: {} particles on {}, {} links",
        bound.bones.len(),
        names.join(", "),
        bound.links.len()
    );

    let mut worst = (0.0f32, "");
    for bone in &bound.bones {
        let at = V3::from_array(bone.rest);
        let nearest = vertices
            .iter()
            .map(|v| (*v - at).length())
            .fold(f32::INFINITY, f32::min);
        if nearest > worst.0 || worst.1.is_empty() {
            worst = (nearest, bone.name.as_str());
        }
        // A skirt's bones sit inside its shell, so a distance to the nearest
        // vertex is only a check for a hair; the model's box is the check
        // that holds for both.
        let p = at.to_array();
        let outside = (0..3).any(|k| {
            p[k] < model.bounds.min[k] * GR2_TO_METRES - 1e-3
                || p[k] > model.bounds.max[k] * GR2_TO_METRES + 1e-3
        });
        println!(
            "  {:<32} from {:<12} rest ({:6.3}, {:6.3}, {:6.3}), nearest vertex {:.3} m{}",
            bone.name,
            skeleton.skeleton[bone.parent].name,
            at.x,
            at.y,
            at.z,
            nearest,
            if outside { ", outside the model" } else { "" }
        );
    }
    println!(
        "rest: worst particle {:.3} m from a mesh vertex ({})",
        worst.0, worst.1
    );

    // Turn the bone most of the cloth hangs from and watch it follow.
    let Some((&parent, _)) = parents.iter().max_by_key(|(_, count)| **count) else {
        println!("simulate: no particle to move");
        return;
    };
    let rest = solver::model_pose(&skin::rest_world(&skeleton));
    let pivot = V3::new(rest[parent][3][0], rest[parent][3][1], rest[parent][3][2]);
    let mut posed = rest.clone();
    posed[parent] = turn_about_y(&rest[parent], 30.0, pivot);

    // How far the clothing travels is only half of it: a cape that is still
    // swinging a second after the body stopped reads as too light. So the
    // run happens twice: once to learn where every particle ends up, and
    // once to time how long it takes to get within a centimetre of that
    // place and stay there.
    let run_to = 2.0f32.max(ask.seconds);
    let samples = [0.05f32, 0.1, 0.2, 0.4, 0.8, 1.2];
    let mut sim = solver::Sim::new(bound.clone());
    // The first step places the cloth on the resting body.
    sim.step(&rest, &solver::IDENTITY, 1e-4);
    let start = sim.pos.clone();
    let mut moved = 0.0f32;
    let mut report = Vec::new();
    let mut next = 0;
    let mut done = 0.0f32;
    while done + 1e-4 < run_to {
        let dt = 0.008f32.min(run_to - done);
        sim.step(&posed, &solver::IDENTITY, dt);
        done += dt;
        let most = sim
            .pos
            .iter()
            .zip(&start)
            .map(|(now, at)| (*now - *at).length())
            .fold(0.0, f32::max);
        moved = moved.max(most);
        while next < samples.len() && done + 1e-3 >= samples[next] {
            report.push(format!("{most:.3} m at {:.2} s", samples[next]));
            next += 1;
        }
    }
    let end = sim.pos.clone();
    let mut sim = solver::Sim::new(bound);
    sim.step(&rest, &solver::IDENTITY, 1e-4);
    let mut settled = None;
    let mut calm = 0.0f32;
    let mut done = 0.0f32;
    while done + 1e-4 < run_to {
        let dt = 0.008f32.min(run_to - done);
        sim.step(&posed, &solver::IDENTITY, dt);
        done += dt;
        let off = sim
            .pos
            .iter()
            .zip(&end)
            .map(|(now, to)| (*now - *to).length())
            .fold(0.0, f32::max);
        if off < 0.01 {
            calm += dt;
            if calm >= 0.2 && settled.is_none() {
                settled = Some(done - calm);
            }
        } else {
            calm = 0.0;
        }
    }
    println!(
        "simulate: {} turned 30 degrees, {}",
        skeleton.skeleton[parent].name,
        report.join(", ")
    );
    let settle = match settled {
        Some(at) => format!("within 1 cm of its end place by {at:.2} s"),
        None => "still moving at the end".to_string(),
    };
    println!(
        "  (largest movement {moved:.3} m, {settle}; spring {:.0}/s^2, damping {:.0}/s)",
        sim.spring, sim.damping
    );
}
