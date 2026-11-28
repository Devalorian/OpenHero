//! An area's placed models, read from the install: every room's instances
//! whose asset is a `.gr2` the install holds, each model read once. No
//! window, so the viewer's assembly and a report share one walk.

use std::rc::Rc;

use fmt_swtor::area::{self, Area};
use fmt_swtor::gr2;

use crate::spawners::GR2_TO_METRES;

/// One model placed in an area: its path, where, how big, and the model.
pub struct Placed {
    pub path: String,
    /// In metres, Bevy space (the game's 10 m units times 10; both are
    /// y-up, so no axes change).
    pub position: [f32; 3],
    pub scale: [f32; 3],
    /// The instance's rotation property as stored: degrees, read as
    /// (pitch about x, yaw about y, roll about z); see
    /// `viewer::model::placement_rotation`.
    pub rotation: [f32; 3],
    pub model: Rc<gr2::Model>,
}

/// An area's placed models, read from the install: every room's instances
/// whose asset is a `.gr2` the install holds. Models are read once each.
pub fn area_models(
    install: &tor_vfs::Install,
    area_id: &str,
) -> Result<(Area, Vec<Placed>, Vec<String>), String> {
    let base = format!("/resources/world/areas/{area_id}");
    let bytes = install
        .read(&format!("{base}/area.dat"))
        .ok_or("area.dat is not in the install")?
        .map_err(|e| e.to_string())?;
    let area = area::read_area(&bytes).map_err(|e| e.to_string())?;
    let mut cache: std::collections::HashMap<u64, Option<Rc<gr2::Model>>> = Default::default();
    let (mut placed, mut problems) = (vec![], vec![]);
    for room in &area.rooms {
        let Some(Ok(bytes)) = install.read(&format!("{base}/{room}.dat")) else {
            continue;
        };
        let instances = match area::read_room(&bytes) {
            Ok(i) => i,
            Err(e) => {
                problems.push(format!("{room}: {e}"));
                continue;
            }
        };
        for inst in instances {
            let Some(path) = area.asset(inst.asset) else {
                continue;
            };
            if !path.ends_with(".gr2") {
                continue;
            }
            let model = cache
                .entry(inst.asset)
                .or_insert_with(|| {
                    let file = format!("/resources{}", path.replace('\\', "/"));
                    let bytes = install.read(&file)?.ok()?;
                    gr2::read(&bytes).ok().map(Rc::new)
                })
                .clone();
            let Some(model) = model else {
                problems.push(format!("not in the install: {path}"));
                continue;
            };
            let p = inst.position().unwrap_or([0.0; 3]);
            placed.push(Placed {
                path: path.to_string(),
                position: p.map(|x| x * GR2_TO_METRES),
                scale: inst.scale().unwrap_or([1.0; 3]),
                rotation: inst.rotation().unwrap_or([0.0; 3]),
                model,
            });
        }
    }
    problems.sort();
    problems.dedup();
    Ok((area, placed, problems))
}

/// Whether an area can replace the practice arena: it needs a readable
/// area and an arrival path with at least one point. Missing area data
/// leaves the practice arena in place.
pub fn area_in_play(area: Option<&Area>) -> bool {
    area.is_some_and(|area| area.arrival().is_some())
}

/// What area play mode reports: the rooms read and the arrival path it
/// chose. Kept separate from the viewer so the choice is testable.
pub fn area_play_report(area: &Area) -> String {
    let rooms = area.rooms.join(", ");
    match area
        .arrival()
        .and_then(|p| p.points.first().map(|point| (p, point)))
    {
        Some((path, point)) => {
            let [x, y, z] = point.position;
            format!(
                "area {}: {} rooms [{}]; spawn {} at ({x:.1}, {y:.1}, {z:.1}) heading {:.1} deg",
                area.name,
                area.rooms.len(),
                rooms,
                path.name,
                point.rotation[1].to_degrees()
            )
        }
        None => format!(
            "area {}: {} rooms [{}]; no arrival path",
            area.name,
            area.rooms.len(),
            rooms
        ),
    }
}

/// The area id an install path names, if it is one: an area is exactly
/// `/resources/world/areas/<id>/area.dat`, and nothing deeper is an area of
/// its own. Paths are matched folded to lower case, as the install hashes
/// them, so a dictionary's capitals do not hide an area.
pub fn area_id(path: &str) -> Option<String> {
    let lower = path.replace('\\', "/").to_ascii_lowercase();
    let rest = lower.strip_prefix("/resources/world/areas/")?;
    let (id, tail) = rest.split_once('/')?;
    if id.is_empty() || tail != "area.dat" {
        return None;
    }
    Some(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_area_or_arrival_keeps_the_practice_arena() {
        let mut area = Area {
            rooms: vec!["cockpit".into()],
            assets: vec![],
            paths: vec![],
            name: "ship".into(),
            id: 5,
        };
        assert!(!area_in_play(None));
        assert!(!area_in_play(Some(&area)), "no arrival path");
        area.paths.push(fmt_swtor::area::Path {
            id: 1,
            name: "Arrival_Jedi_Knight".into(),
            fqn: String::new(),
            color: [1.0; 4],
            circular: false,
            smooth: false,
            points: vec![fmt_swtor::area::PathPoint {
                id: 2,
                position: [0.0; 3],
                rotation: [0.0; 3],
            }],
        });
        assert!(area_in_play(Some(&area)));
    }

    #[test]
    fn area_report_names_the_spawn_and_every_room() {
        use fmt_swtor::area::{Path, PathPoint};
        let area = Area {
            rooms: vec!["cockpit".into(), "commons".into()],
            assets: vec![],
            paths: vec![Path {
                id: 1,
                name: "Arrival_Jedi_Knight".into(),
                fqn: String::new(),
                color: [1.0; 4],
                circular: false,
                smooth: false,
                points: vec![PathPoint {
                    id: 2,
                    position: [12.0, 1.5, -3.0],
                    rotation: [0.0, std::f32::consts::FRAC_PI_2, 0.0],
                }],
            }],
            name: "ship".into(),
            id: 5,
        };
        let report = area_play_report(&area);
        assert!(report.contains("Arrival_Jedi_Knight"), "{report}");
        assert!(report.contains("cockpit, commons"), "{report}");
        assert!(report.contains("12.0, 1.5, -3.0"), "{report}");
        assert!(report.contains("90.0 deg"), "{report}");
    }

    #[test]
    fn an_area_is_the_dat_one_level_below_its_folder() {
        assert_eq!(
            area_id("/resources/world/areas/a010/area.dat").as_deref(),
            Some("a010")
        );
        // A dictionary's backslashes and capitals name the same area.
        assert_eq!(
            area_id(r"\resources\world\areas\A010\area.dat").as_deref(),
            Some("a010")
        );
        // A room is not an area, and neither is anything deeper.
        assert_eq!(area_id("/resources/world/areas/a010/a010.dat"), None);
        assert_eq!(area_id("/resources/world/areas/a010/sub/area.dat"), None);
        assert_eq!(area_id("/resources/world/areas/area.dat"), None);
        assert_eq!(area_id("/resources/art/a010/area.dat"), None);
    }
}
