//! `tor occlusion <area id> [--eye x,y,z] [--look x,y,z] [--fov deg]`: what
//! one frame of an area would hide, which structures cover it, and what the
//! pass costs, without a window or a GPU.
//!
//! The parts, their boxes, which of them are solid and which are rastered
//! are all `swtor_world`'s, and the grid is the viewer's own, so from the
//! same eye this prints what the viewer would do: the same structures, the
//! same props hidden, the same cells covered. It reads each model once and
//! no texture at all, so a whole ship's frame takes a fraction of a second.

use std::time::Instant;

use fmt_swtor::area::Area;
use fmt_swtor::math::V3;
use swtor_world::areas::{Placed, PlacedPart, area_models, placed_parts};
use swtor_world::occlusion::{Box3, COLUMNS, Occluder, Occlusion, Sight, View, occluders_in_frame};
use swtor_world::spawners::{GR2_TO_METRES, placement_turn};
use tor_vfs::Install;

use crate::json;

/// The viewer's camera stands this far above the feet it follows.
const EYE_HEIGHT: f32 = 1.6;

/// The viewer's window is 16:9 and its camera's vertical view 45 degrees,
/// which is Bevy's own default, so a frame checked here is a frame it draws.
const ASPECT: f32 = 16.0 / 9.0;
const FOV_Y: f32 = 45.0;

/// How many structures a hidden part's line names before it says how many
/// more there are.
const NAMED: usize = 3;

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
/// for none: the eye a player starts at, raised to the camera's height, and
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

/// What one frame of the area hides, and what that costs.
pub fn show(
    install: &Install,
    id: &str,
    eye: Option<&str>,
    look: Option<&str>,
    fov: Option<&str>,
    as_json: bool,
) {
    let (area, placed, problems) = match area_models(install, id) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("area {id}: {e}");
            std::process::exit(1);
        }
    };
    let pose = pose(&area, eye, look, fov).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let parts = placed_parts(install, &placed);
    let frame = view(&pose);

    // The same selection and the same grid the viewer's pass builds.
    let props: Vec<(Box3, Option<Occluder>)> = parts
        .iter()
        .map(|part| (part.bounds, part.occluder))
        .collect();
    let solid = props.iter().filter(|(_, hidden)| hidden.is_some()).count();
    let started = Instant::now();
    let mut grid = Occlusion::new(frame, COLUMNS);
    let chosen = occluders_in_frame(&frame, &props);
    for at in &chosen {
        if let Some(occluder) = props[*at].1 {
            grid.add(&occluder);
        }
    }
    let mut hidden = Vec::new();
    let (mut in_view, mut away) = (0, 0);
    for (at, part) in parts.iter().enumerate() {
        match grid.sight(&part.bounds) {
            Sight::Hidden => hidden.push((at, grid.covering(&part.bounds))),
            Sight::Visible => in_view += 1,
            Sight::OutOfFrame => away += 1,
        }
    }
    let pass = started.elapsed();

    // What covers a part is named by the part that does it.
    let named = |covering: &[usize]| -> Vec<String> {
        covering
            .iter()
            .map(|id| name(&placed, &parts, chosen[*id]))
            .collect()
    };

    if as_json {
        let hidden_parts: Vec<String> = hidden
            .iter()
            .map(|(at, covering)| {
                let bounds = parts[*at].bounds.centre();
                format!(
                    "{{\"part\":{},\"at\":[{:.2},{:.2},{:.2}],\"covered_by\":[{}]}}",
                    json::str(&name(&placed, &parts, *at)),
                    bounds[0],
                    bounds[1],
                    bounds[2],
                    named(covering)
                        .iter()
                        .map(|n| json::str(n))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect();
        println!(
            "{{\"area\":{},\"placements\":{},\"parts\":{},\"solid\":{},\"rastered\":{},\"grid\":[{},{}],\"eye\":[{:.2},{:.2},{:.2}],\"forward\":[{:.4},{:.4},{:.4}],\"fov_y\":{:.2},\"pass_ms\":{:.3},\"hidden\":{},\"in_view\":{},\"off_frame\":{},\"hidden_parts\":[{}]}}",
            json::str(id),
            placed.len(),
            parts.len(),
            solid,
            grid.occluders(),
            grid.columns(),
            grid.rows(),
            pose.eye[0],
            pose.eye[1],
            pose.eye[2],
            frame.forward[0],
            frame.forward[1],
            frame.forward[2],
            pose.fov_y,
            pass.as_secs_f64() * 1000.0,
            hidden.len(),
            in_view,
            away,
            hidden_parts.join(",")
        );
        return;
    }

    println!(
        "area {} ({id}): {} placements, {} parts, {solid} solid enough to hide what stands behind them{}",
        area.name,
        placed.len(),
        parts.len(),
        if problems.is_empty() {
            String::new()
        } else {
            format!("; {} could not be read", problems.len())
        }
    );
    println!(
        "view: eye ({:.1}, {:.1}, {:.1}), forward ({:.2}, {:.2}, {:.2}), {:.0} deg vertical, 16:9{}",
        pose.eye[0],
        pose.eye[1],
        pose.eye[2],
        frame.forward[0],
        frame.forward[1],
        frame.forward[2],
        pose.fov_y,
        if pose.from_arrival {
            ", eye from the arrival path"
        } else {
            ""
        }
    );
    println!(
        "grid: {}x{}, {} structures rastered of the {solid} solid",
        grid.columns(),
        grid.rows(),
        grid.occluders()
    );
    println!(
        "pass: {:.2} ms, {} parts hidden, {} in view, {} off frame",
        pass.as_secs_f64() * 1000.0,
        hidden.len(),
        in_view,
        away
    );
    for (at, covering) in &hidden {
        let centre = parts[*at].bounds.centre();
        let names = named(covering);
        let shown = names
            .iter()
            .take(NAMED)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let more = names.len().saturating_sub(NAMED);
        println!(
            "  {} at ({:.1}, {:.1}, {:.1}): hidden by {}{}",
            name(&placed, &parts, *at),
            centre[0],
            centre[1],
            centre[2],
            shown,
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        );
    }
}

/// A part as the report names it: the model's file name and the part's
/// number in it.
fn name(placed: &[Placed], parts: &[PlacedPart], at: usize) -> String {
    let part = &parts[at];
    let path = &placed[part.placement].path;
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    format!("{file}#{}", part.index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::area::{Path, PathPoint};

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
        // Metres, and the camera's own height above the path's point.
        assert_eq!(pose.eye, [10.0, 21.6, 30.0]);
        assert!(pose.from_arrival);
        assert!((pose.fov_y - FOV_Y).abs() < 1e-6);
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
            bounds: Box3::new([0.0; 3], [1.0; 3]),
            occluder: None,
        }];
        assert_eq!(name(&placed, &parts, 0), "prop.gr2#2");
    }
}
