//! `tor occlusion <area id> [--eye x,y,z] [--look x,y,z] [--fov deg]
//! [--sweep [--step deg]]`: what one frame of an area would hide, which
//! structures cover it, and what the pass costs, without a window or a GPU;
//! swept, the same from every way round, so the headings where the pass
//! hides too much stand out and the structure doing it is named.
//!
//! The parts, their boxes, which of them are solid and which are rastered
//! are all `swtor_world`'s, the grid is the viewer's own, and the frame's
//! view, shape and eye height are `play::camera`'s, the same ones the run
//! draws from. So from the same eye this prints what the viewer would do:
//! the same structures, the same props hidden, the same cells covered. It
//! reads each model once and no texture at all, so a whole ship's sweep
//! takes a second or two.

use std::time::{Duration, Instant};

use fmt_swtor::area::Area;
use fmt_swtor::math::V3;
use play::camera::{ASPECT, EYE_HEIGHT, FOV_Y};
use swtor_world::areas::{Placed, PlacedPart, area_models, placed_parts};
use swtor_world::occlusion::{Box3, COLUMNS, Occluder, Occlusion, Sight, View, occluders_in_frame};
use swtor_world::spawners::{GR2_TO_METRES, placement_turn};
use tor_vfs::Install;

use crate::json;

/// How many structures a hidden part's line names before it says how many
/// more there are.
const NAMED: usize = 3;

/// Degrees between headings when a sweep is asked for and none is given:
/// twenty-four ways round.
const SWEEP_STEP: f32 = 15.0;

/// How many structures a sweep's summary names.
const TOP: usize = 5;

/// What the command line asked for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    pub eye: Option<&'a str>,
    pub look: Option<&'a str>,
    pub fov: Option<&'a str>,
    /// Turn from the arrival point all the way round, a frame a heading.
    pub sweep: bool,
    /// Degrees between a sweep's headings.
    pub step: Option<&'a str>,
    pub json: bool,
}

/// A camera pose for the check: where the eye is, the way it looks, and its
/// vertical field of view in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub fov_y: f32,
    /// Whether the eye came from the area's arrival path rather than the
    /// command line.
    pub from_arrival: bool,
}

/// The pose the command line asks for, or the arrival path's when it asks
/// for none: the point the player's camera orbits, raised to eye height, and
/// looking the way the arrival point is turned.
pub fn pose(
    area: &Area,
    eye: Option<&str>,
    look: Option<&str>,
    fov: Option<&str>,
) -> Result<Pose, String> {
    let arrival = area
        .arrival()
        .and_then(|path| path.points.first().map(|point| (path, point)));
    let from_arrival = eye.is_none();
    let eye = match (eye, arrival) {
        (Some(text), _) => vec3(text, "--eye")?,
        (None, Some((_, point))) => {
            let at = point.position.map(|x| x * GR2_TO_METRES);
            [at[0], at[1] + EYE_HEIGHT, at[2]]
        }
        (None, None) => {
            return Err(format!(
                "area {} has no arrival path; pass --eye x,y,z",
                area.name
            ));
        }
    };
    let forward = match look {
        Some(text) => vec3(text, "--look")?,
        None => match arrival {
            Some((_, point)) => placement_turn(point.rotation)
                .rotate(V3::new(0.0, 0.0, -1.0))
                .to_array(),
            None => [0.0, 0.0, -1.0],
        },
    };
    let fov_y = match fov {
        Some(text) => text
            .parse::<f32>()
            .map_err(|_| format!("--fov {text}: not a number of degrees"))?,
        None => FOV_Y,
    };
    if !(1.0..179.0).contains(&fov_y) {
        return Err(format!(
            "--fov {fov_y}: a vertical view is between 1 and 179 degrees"
        ));
    }
    Ok(Pose {
        eye,
        forward,
        fov_y,
        from_arrival,
    })
}

/// The view a pose makes: the camera's own frame, its three axes square to
/// each other and of length one. A look straight up or down has no right
/// side to it, and is given Bevy's.
pub fn view(pose: &Pose) -> View {
    let forward = V3::from_array(pose.forward)
        .normalized()
        .unwrap_or(V3::new(0.0, 0.0, -1.0));
    let right = forward.cross(V3::Y).normalized().unwrap_or(V3::X);
    let up = right.cross(forward);
    View {
        eye: pose.eye,
        right: right.to_array(),
        up: up.to_array(),
        forward: forward.to_array(),
        fov_y: pose.fov_y,
        aspect: ASPECT,
    }
}

/// `forward` turned `degrees` about the vertical, counter-clockwise seen
/// from above, in the space the placements are in (x right, y forward, z
/// up). Its rise or fall is kept: a sweep looks round, it does not tilt.
pub fn turned(forward: [f32; 3], degrees: f32) -> [f32; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [
        forward[0] * cos - forward[1] * sin,
        forward[0] * sin + forward[1] * cos,
        forward[2],
    ]
}

/// The ways a sweep looks: how far each heading is turned, and the way it
/// looks, a step at a time all the way round from `base`.
pub fn headings(base: [f32; 3], step: f32) -> Vec<(f32, [f32; 3])> {
    let count = (360.0 / step).floor().max(1.0) as usize;
    (0..count)
        .map(|at| {
            let turn = at as f32 * step;
            (turn, turned(base, turn))
        })
        .collect()
}

/// `x,y,z` as a point or a direction.
fn vec3(text: &str, flag: &str) -> Result<[f32; 3], String> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(format!("{flag} {text}: three numbers, as x,y,z"));
    }
    let mut out = [0.0; 3];
    for (at, part) in parts.iter().enumerate() {
        out[at] = part
            .parse::<f32>()
            .map_err(|_| format!("{flag} {text}: `{part}` is not a number"))?;
    }
    Ok(out)
}

/// Says what was asked for wrongly and stops.
fn fail(problem: &str) -> ! {
    eprintln!("{problem}");
    std::process::exit(1)
}

/// The area, its parts, and what a frame makes of each of them: what every
/// report this command prints is drawn from.
struct Scene<'a> {
    id: &'a str,
    area: &'a Area,
    placed: &'a [Placed],
    parts: &'a [PlacedPart],
    /// Each part's box and, when it is solid enough to hide what stands
    /// behind it, the structure the pass rasteres.
    props: &'a [(Box3, Option<Occluder>)],
    solid: usize,
    /// Placements whose model could not be read.
    problems: usize,
}

impl Scene<'_> {
    /// A part as the report names it: the model's file name and the part's
    /// number in it.
    fn name(&self, at: usize) -> String {
        let part = &self.parts[at];
        let path = &self.placed[part.placement].path;
        let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
        format!("{file}#{}", part.index)
    }

    /// A part's box in metres, wide by tall by deep.
    fn size(&self, at: usize) -> [f32; 3] {
        self.parts[at].bounds.half().map(|h| h * 2.0)
    }
}

/// One frame's outcome.
struct Frame {
    /// The parts the pass hides, each with the structures that covered it,
    /// as positions in `chosen`.
    hidden: Vec<(usize, Vec<usize>)>,
    /// The parts rastered as structures, in the order they went in.
    chosen: Vec<usize>,
    in_view: usize,
    away: usize,
    columns: u32,
    rows: u32,
    pass: Duration,
}

/// Builds one frame's grid from the box of every part solid enough to hide
/// something, and asks it about every prop: the work the viewer's pass does
/// each frame, on the same selection.
fn frame(view: &View, props: &[(Box3, Option<Occluder>)]) -> Frame {
    let started = Instant::now();
    let mut grid = Occlusion::new(*view, COLUMNS);
    let chosen = occluders_in_frame(view, props);
    for at in &chosen {
        if let Some(occluder) = props[*at].1 {
            grid.add(&occluder);
        }
    }
    let mut hidden = Vec::new();
    let (mut in_view, mut away) = (0, 0);
    for (at, (bounds, _)) in props.iter().enumerate() {
        match grid.sight(bounds) {
            Sight::Hidden => hidden.push((at, grid.covering(bounds))),
            Sight::Visible => in_view += 1,
            Sight::OutOfFrame => away += 1,
        }
    }
    Frame {
        hidden,
        chosen,
        in_view,
        away,
        columns: grid.columns(),
        rows: grid.rows(),
        pass: started.elapsed(),
    }
}

/// What one frame hides, which structures covered it, and what it cost.
pub fn show(install: &Install, id: &str, ask: Ask) {
    let step = match (ask.sweep, ask.step) {
        (false, Some(_)) => fail("--step needs --sweep"),
        (_, None) => SWEEP_STEP,
        (_, Some(text)) => text
            .parse::<f32>()
            .ok()
            .filter(|degrees| (0.0..=360.0).contains(degrees) && *degrees > 0.0)
            .unwrap_or_else(|| fail(&format!("--step {text}: degrees more than 0, at most 360"))),
    };
    let (area, placed, problems) = match area_models(install, id) {
        Ok(found) => found,
        Err(e) => fail(&format!("area {id}: {e}")),
    };
    let pose = pose(&area, ask.eye, ask.look, ask.fov).unwrap_or_else(|e| fail(&e));
    let parts = placed_parts(install, &placed);
    let props: Vec<(Box3, Option<Occluder>)> = parts
        .iter()
        .map(|part| (part.bounds, part.occluder))
        .collect();
    let scene = Scene {
        id,
        area: &area,
        placed: &placed,
        parts: &parts,
        props: &props,
        solid: props.iter().filter(|(_, solid)| solid.is_some()).count(),
        problems: problems.len(),
    };
    if ask.sweep {
        sweep(&scene, &pose, step, ask.json);
    } else {
        single(&scene, &pose, ask.json);
    }
}

/// The frame from one pose, part by part.
fn single(scene: &Scene, pose: &Pose, as_json: bool) {
    let view = view(pose);
    let frame = frame(&view, scene.props);
    let pass_ms = frame.pass.as_secs_f64() * 1000.0;

    if as_json {
        let hidden: Vec<String> = frame
            .hidden
            .iter()
            .map(|(at, covering)| {
                let centre = scene.parts[*at].bounds.centre();
                let covered_by: Vec<String> = covering
                    .iter()
                    .map(|chosen| json::str(&scene.name(frame.chosen[*chosen])))
                    .collect();
                format!(
                    "{{\"part\":{},\"at\":[{:.2},{:.2},{:.2}],\"covered_by\":[{}]}}",
                    json::str(&scene.name(*at)),
                    centre[0],
                    centre[1],
                    centre[2],
                    covered_by.join(",")
                )
            })
            .collect();
        println!(
            "{{\"area\":{},\"placements\":{},\"parts\":{},\"solid\":{},\"rastered\":{},\"grid\":[{},{}],\"eye\":[{:.2},{:.2},{:.2}],\"forward\":[{:.4},{:.4},{:.4}],\"fov_y\":{:.2},\"aspect\":{:.3},\"pass_ms\":{:.3},\"hidden\":{},\"in_view\":{},\"off_frame\":{},\"hidden_parts\":[{}]}}",
            json::str(scene.id),
            scene.placed.len(),
            scene.parts.len(),
            scene.solid,
            frame.chosen.len(),
            frame.columns,
            frame.rows,
            pose.eye[0],
            pose.eye[1],
            pose.eye[2],
            view.forward[0],
            view.forward[1],
            view.forward[2],
            pose.fov_y,
            view.aspect,
            pass_ms,
            frame.hidden.len(),
            frame.in_view,
            frame.away,
            hidden.join(",")
        );
        return;
    }

    println!(
        "area {} ({}): {} placements, {} parts, {} solid enough to hide what stands behind them{}",
        scene.area.name,
        scene.id,
        scene.placed.len(),
        scene.parts.len(),
        scene.solid,
        if scene.problems > 0 {
            format!("; {} could not be read", scene.problems)
        } else {
            String::new()
        },
    );
    println!(
        "view: eye ({:.1}, {:.1}, {:.1}), forward ({:.2}, {:.2}, {:.2}), {:.0} deg vertical, {:.3}:1{}",
        pose.eye[0],
        pose.eye[1],
        pose.eye[2],
        view.forward[0],
        view.forward[1],
        view.forward[2],
        pose.fov_y,
        view.aspect,
        if pose.from_arrival {
            ", eye from the arrival path"
        } else {
            ""
        }
    );
    println!(
        "grid: {}x{}, {} structures rastered of the {} solid",
        frame.columns,
        frame.rows,
        frame.chosen.len(),
        scene.solid
    );
    println!(
        "pass: {pass_ms:.2} ms, {} parts hidden, {} in view, {} off frame",
        frame.hidden.len(),
        frame.in_view,
        frame.away
    );
    for (at, covering) in &frame.hidden {
        let centre = scene.parts[*at].bounds.centre();
        let names: Vec<String> = covering
            .iter()
            .map(|chosen| scene.name(frame.chosen[*chosen]))
            .collect();
        let more = names.len().saturating_sub(NAMED);
        println!(
            "  {} at ({:.1}, {:.1}, {:.1}): hidden by {}{}",
            scene.name(*at),
            centre[0],
            centre[1],
            centre[2],
            names
                .iter()
                .take(NAMED)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        );
    }
}

/// The frame from every way round the point, a step at a time: where the
/// pass hides most, which structures do it, and the props it never lets
/// through.
fn sweep(scene: &Scene, base: &Pose, step: f32, as_json: bool) {
    let headings = headings(base.forward, step);
    let mut hidden_from = vec![0usize; scene.parts.len()];
    let mut hides = vec![0usize; scene.parts.len()];
    let mut frames = Vec::with_capacity(headings.len());
    let mut total = Duration::ZERO;
    for (turn, forward) in headings {
        let view = view(&Pose { forward, ..*base });
        let frame = frame(&view, scene.props);
        total += frame.pass;
        // What each structure hid this heading, and each part's count.
        let mut by = vec![0usize; scene.parts.len()];
        for (part, covering) in &frame.hidden {
            hidden_from[*part] += 1;
            for chosen in covering {
                by[frame.chosen[*chosen]] += 1;
            }
        }
        for (at, count) in by.iter().enumerate() {
            hides[at] += count;
        }
        let most = by
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
            .max_by_key(|(_, count)| **count)
            .map(|(at, count)| (at, *count));
        frames.push((turn, view.forward, frame, most));
    }
    let pass_ms = total.as_secs_f64() * 1000.0;
    // The structures that hid the most parts over the whole sweep, biggest
    // first: a box too large for what it stands for hides from every way.
    let mut coverers: Vec<usize> = (0..scene.parts.len()).filter(|at| hides[*at] > 0).collect();
    coverers.sort_by(|a, b| hides[*b].cmp(&hides[*a]));
    let everywhere: Vec<usize> = (0..scene.parts.len())
        .filter(|at| hidden_from[*at] == frames.len())
        .collect();

    if as_json {
        let headings: Vec<String> = frames
            .iter()
            .map(|(turn, forward, frame, most)| {
                let most = match most {
                    Some((at, count)) => format!(
                        ",\"most_by\":{},\"most_by_hides\":{count}",
                        json::str(&scene.name(*at))
                    ),
                    None => String::new(),
                };
                format!(
                    "{{\"turn\":{turn:.1},\"forward\":[{:.4},{:.4},{:.4}],\"hidden\":{},\"in_view\":{},\"off_frame\":{},\"pass_ms\":{:.3}{most}}}",
                    forward[0],
                    forward[1],
                    forward[2],
                    frame.hidden.len(),
                    frame.in_view,
                    frame.away,
                    frame.pass.as_secs_f64() * 1000.0
                )
            })
            .collect();
        let coverers: Vec<String> = coverers
            .iter()
            .take(TOP)
            .map(|at| {
                let size = scene.size(*at);
                format!(
                    "{{\"part\":{},\"hides\":{},\"size\":[{:.2},{:.2},{:.2}]}}",
                    json::str(&scene.name(*at)),
                    hides[*at],
                    size[0],
                    size[1],
                    size[2]
                )
            })
            .collect();
        let everywhere: Vec<String> = everywhere
            .iter()
            .map(|at| json::str(&scene.name(*at)))
            .collect();
        println!(
            "{{\"area\":{},\"placements\":{},\"parts\":{},\"solid\":{},\"eye\":[{:.2},{:.2},{:.2}],\"fov_y\":{:.2},\"aspect\":{:.3},\"step\":{step:.1},\"headings\":[{}],\"pass_ms\":{pass_ms:.3},\"everywhere\":[{}],\"coverers\":[{}]}}",
            json::str(scene.id),
            scene.placed.len(),
            scene.parts.len(),
            scene.solid,
            base.eye[0],
            base.eye[1],
            base.eye[2],
            base.fov_y,
            ASPECT,
            headings.join(","),
            everywhere.join(","),
            coverers.join(",")
        );
        return;
    }

    println!(
        "area {} ({}): {} placements, {} parts, {} solid enough to hide what stands behind them{}",
        scene.area.name,
        scene.id,
        scene.placed.len(),
        scene.parts.len(),
        scene.solid,
        if scene.problems > 0 {
            format!("; {} could not be read", scene.problems)
        } else {
            String::new()
        },
    );
    println!(
        "sweep: eye ({:.1}, {:.1}, {:.1}), {:.0} deg vertical, {:.3}:1, {} headings every {:.0} deg from {}",
        base.eye[0],
        base.eye[1],
        base.eye[2],
        base.fov_y,
        ASPECT,
        frames.len(),
        step,
        if base.from_arrival {
            "the arrival's way"
        } else {
            "the way given"
        }
    );
    for (turn, _, frame, most) in &frames {
        println!(
            "  +{turn:>3.0} deg: {} hidden ({} in view, {} off frame), {:.2} ms{}",
            frame.hidden.len(),
            frame.in_view,
            frame.away,
            frame.pass.as_secs_f64() * 1000.0,
            match most {
                Some((at, count)) => format!(", most by {} ({count})", scene.name(*at)),
                None => String::new(),
            }
        );
    }
    let counts: Vec<usize> = frames.iter().map(|(_, _, f, _)| f.hidden.len()).collect();
    let average = counts.iter().sum::<usize>() as f32 / counts.len().max(1) as f32;
    let least = counts
        .iter()
        .enumerate()
        .min_by_key(|(_, count)| **count)
        .map(|(at, _)| frames[at].0);
    let most = counts
        .iter()
        .enumerate()
        .max_by_key(|(_, count)| **count)
        .map(|(at, _)| frames[at].0);
    println!(
        "summary: {} to {} of {} hidden per heading ({average:.0} on average), least at +{:.0} deg, most at +{:.0} deg",
        counts.iter().min().copied().unwrap_or(0),
        counts.iter().max().copied().unwrap_or(0),
        scene.parts.len(),
        least.unwrap_or(0.0),
        most.unwrap_or(0.0)
    );
    println!(
        "cost: {pass_ms:.1} ms for {} frames, {:.2} ms each",
        frames.len(),
        pass_ms / frames.len().max(1) as f64
    );
    if coverers.is_empty() {
        println!("coverers: nothing hid anything from any heading");
    } else {
        let named: Vec<String> = coverers
            .iter()
            .take(TOP)
            .map(|at| {
                let size = scene.size(*at);
                format!(
                    "{} hid {} ({:.1} x {:.1} x {:.1} m)",
                    scene.name(*at),
                    hides[*at],
                    size[0],
                    size[1],
                    size[2]
                )
            })
            .collect();
        println!("coverers: {}", named.join(", "));
    }
    if !everywhere.is_empty() {
        let more = everywhere.len().saturating_sub(TOP);
        let named: Vec<String> = everywhere
            .iter()
            .take(TOP)
            .map(|at| scene.name(*at))
            .collect();
        println!(
            "everywhere: {} hidden from all {} headings{}",
            named.join(", "),
            frames.len(),
            if more > 0 {
                format!(", and {more} more")
            } else {
                String::new()
            }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::area::{Path, PathPoint};
    use fmt_swtor::math::Quat;

    fn area(points: Vec<PathPoint>) -> Area {
        Area {
            rooms: vec!["cockpit".into()],
            assets: vec![],
            paths: if points.is_empty() {
                vec![]
            } else {
                vec![Path {
                    id: 1,
                    name: "Arrival_Jedi_Knight".into(),
                    fqn: String::new(),
                    color: [1.0; 4],
                    circular: false,
                    smooth: false,
                    points,
                }]
            },
            name: "ship".into(),
            id: 5,
        }
    }

    #[test]
    fn a_pose_is_read_from_three_numbers() {
        assert_eq!(vec3("1, 2.5,-3", "--eye").unwrap(), [1.0, 2.5, -3.0]);
        assert!(vec3("1,2", "--eye").unwrap_err().contains("three numbers"));
        assert!(vec3("1,2,x", "--look").unwrap_err().contains("`x`"));
    }

    #[test]
    fn the_arrival_path_gives_the_pose_when_none_is_asked_for() {
        let place = PathPoint {
            id: 2,
            position: [1.0, 2.0, 3.0],
            // A quarter turn about the vertical.
            rotation: [0.0, 90.0, 0.0],
        };
        let pose = pose(&area(vec![place]), None, None, None).unwrap();
        // Metres, and the camera's own height above the path's point, from
        // the one place the run and the report both read.
        assert_eq!(pose.eye, [10.0, 20.0 + EYE_HEIGHT, 30.0]);
        assert!(pose.from_arrival);
        assert_eq!(pose.fov_y, FOV_Y);
        assert_eq!(view(&pose).aspect, ASPECT);
        // Turned a quarter about y, Bevy's forward (-z) points along -x.
        assert!(pose.forward[2].abs() < 1e-5, "{:?}", pose.forward);
        assert!(pose.forward[0].abs() > 0.99, "{:?}", pose.forward);
    }

    #[test]
    fn an_area_with_no_arrival_path_needs_an_eye() {
        let err = pose(&area(vec![]), None, None, None).unwrap_err();
        assert!(err.contains("no arrival path"), "{err}");
        let asked = pose(&area(vec![]), Some("1,2,3"), Some("0,0,-1"), None).unwrap();
        assert_eq!(asked.eye, [1.0, 2.0, 3.0]);
        assert!(!asked.from_arrival);
    }

    #[test]
    fn the_view_is_square_and_looks_where_it_is_told() {
        let pose = Pose {
            eye: [0.0; 3],
            forward: [0.0, 0.0, -2.0],
            fov_y: 60.0,
            from_arrival: false,
        };
        let frame = view(&pose);
        assert_eq!(frame.forward, [0.0, 0.0, -1.0], "normalised");
        assert_eq!(frame.right, [1.0, 0.0, 0.0]);
        assert_eq!(frame.up, [0.0, 1.0, 0.0]);
        // A look straight up has no right side; it still gets a frame.
        let upright = view(&Pose {
            forward: [0.0, 1.0, 0.0],
            ..pose
        });
        assert!(upright.right[0].abs() > 0.99 || upright.right[2].abs() > 0.99);
    }

    #[test]
    fn a_sweep_turns_all_the_way_round_a_step_at_a_time() {
        // Looking along the placements' +y, a quarter turn to the left is
        // -x, another is -y.
        let base = [0.0, 1.0, 0.0];
        let quarter = turned(base, 90.0);
        assert!(quarter[0].abs() > 0.99 && quarter[0] < 0.0, "{quarter:?}");
        assert!(quarter[1].abs() < 1e-6, "{quarter:?}");
        let half = turned(base, 180.0);
        assert!(half[1] < -0.99, "{half:?}");
        // A look with a rise keeps it.
        assert_eq!(turned([0.0, 1.0, 0.5], 90.0)[2], 0.5);

        let ways = headings(base, 90.0);
        assert_eq!(ways.len(), 4);
        assert_eq!(ways[0].0, 0.0);
        assert_eq!(ways[0].1, base);
        assert!((ways[3].0 - 270.0).abs() < 1e-5);
        assert_eq!(headings(base, 15.0).len(), 24);
        // A step that does not divide the circle stops before repeating it.
        assert_eq!(headings(base, 7.0).len(), 51);
        assert_eq!(headings(base, 360.0).len(), 1);
    }

    /// A wall across the view and a prop behind it: one frame's plumbing,
    /// selection and all, without a GPU.
    #[test]
    fn a_frame_hides_what_a_structure_covers() {
        let wall = Box3::new([-6.0, -4.0, -2.2], [6.0, 4.0, -2.0]);
        let prop = Box3::new([-0.2, -0.2, -5.2], [0.2, 0.2, -4.8]);
        let props = vec![
            (prop, None),
            (
                wall,
                Some(Occluder::placed(&wall, [0.0; 3], Quat::IDENTITY, [1.0; 3])),
            ),
        ];
        let view = View {
            eye: [0.0; 3],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            fov_y: FOV_Y,
            aspect: ASPECT,
        };
        let one = frame(&view, &props);
        assert_eq!(one.chosen, vec![1], "the wall is the only structure");
        assert_eq!(one.hidden.len(), 1, "the prop behind it");
        assert_eq!(one.hidden[0].0, 0);
        assert_eq!(one.hidden[0].1, vec![0], "covered by the wall");
        // The same prop, once the wall is out of the frame, is seen.
        let aside = View {
            forward: [1.0, 0.0, 0.0],
            right: [0.0, 0.0, 1.0],
            ..view
        };
        assert_eq!(frame(&aside, &props).hidden.len(), 0);
    }

    #[test]
    fn a_part_is_named_by_its_model_and_number() {
        let placed = vec![Placed {
            path: r"\world\areas\ship\prop.gr2".into(),
            position: [0.0; 3],
            scale: [1.0; 3],
            rotation: [0.0; 3],
            model: std::rc::Rc::new(fmt_swtor::gr2::Model {
                kind: fmt_swtor::gr2::Kind::Model,
                bounds: Default::default(),
                meshes: vec![],
                materials: vec![],
                skeleton: vec![],
                attachments: vec![],
            }),
        }];
        let parts = vec![PlacedPart {
            placement: 0,
            index: 2,
            material: None,
            bounds: Box3::new([0.0; 3], [2.0, 4.0, 6.0]),
            occluder: None,
        }];
        let props = vec![(parts[0].bounds, None)];
        let scene = Scene {
            id: "ship",
            area: &area(vec![]),
            placed: &placed,
            parts: &parts,
            props: &props,
            solid: 0,
            problems: 0,
        };
        assert_eq!(scene.name(0), "prop.gr2#2");
        assert_eq!(scene.size(0), [2.0, 4.0, 6.0]);
    }
}
