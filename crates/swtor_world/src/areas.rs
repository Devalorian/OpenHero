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
