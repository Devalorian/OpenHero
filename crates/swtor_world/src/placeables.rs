//! The models that placeable spawners put into an area.
//!
//! An area's room files place the fixed scenery. Lockers, terminals, tables,
//! doors and other usable objects are not in those files. A placeable
//! spawner (`.spn_p`) stands in the room instead, and the `plc.` record it
//! spawns names the model in its `plcModel` field. That field holds one of
//! two things. It is either the path of a `.gr2` model, or the name of a
//! `dyn.` record. A `dyn.` record lists several visuals, each with its own
//! offset, turn, scale and the states it shows in. The placeable starts in
//! the state its `plcdynStartState` field names, so only the visuals of that
//! state are drawn.

use std::collections::HashMap;
use std::sync::Arc;

use fmt_swtor::gom::fields::{Fields, Value};
use fmt_swtor::gr2;
use fmt_swtor::math::{Quat, V3};

use crate::areas::{Placed, read_model};
use crate::catalog::{
    PrototypeSource, SPAWNER_ROWS, as_text, field, object_field, rows, spawned_records_from,
    spawner_fields_from,
};
use crate::spawners::{GR2_TO_METRES, Spawner, SpawnerKind, placement_turn};

/// Field ids of `plc.` and `dyn.` records, named as the field census names
/// them.
const PLC_MODEL: u64 = 0x4000_0000_28cf_6280;
const PLC_START_STATE: u64 = 0x4000_0004_ac42_18f0;
const DYN_OBJECT_LIST: u64 = 0x4000_0004_950f_607a;
const DYN_VISUAL: u64 = 0x4000_0004_961d_7511;
const DYN_POSITION: u64 = 0x4000_0004_950f_6075;
const DYN_ROTATION: u64 = 0x4000_0004_950f_6076;
const DYN_SCALE: u64 = 0x4000_0004_950f_6077;
const DYN_OBJECT_STATES: u64 = 0x4000_0043_b5e2_c372;
const DYN_STATE_NAMES: u64 = 0x4000_0004_950f_607c;
const PLC_INTERACT_ABILITY: u64 = 0x4000_000a_1d6b_4924;
const PLC_CATEGORY: u64 = 0x4000_0011_81e3_0207;
const PLC_LOCALIZED_NAME: u64 = 0x4000_0013_a787_ee87;
const PLC_STR_ID: u64 = 0x4000_0011_5ce8_7488;
/// The placeable's kind as its designers name it (`DYN - Destroyable`).
const PLC_KIND_NAME: u64 = 0x4000_0000_28cf_666b;
/// An ability's casting time in seconds (`abl.` records).
const ABL_CASTING_TIME: u64 = 0x4000_0000_3d2e_4219;

/// Interaction metadata decoded from a `plc.` prototype and its spawner.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceableInfo {
    pub record: String,
    pub position: [f32; 3],
    pub is_dynamic: bool,
    pub is_door: bool,
    pub category: Option<i64>,
    pub has_interact_ability: bool,
    pub string_id: Option<i64>,
    /// How long using it takes: its interact ability's casting time
    /// (`abl.placeables.destroy.attack_set_1`: 1 s), the bar the player
    /// fills. `None` with no ability or an instant one.
    pub use_ms: Option<u64>,
    /// Using it destroys it (`DYN - Destroyable`, or an
    /// `abl.placeables.destroy.*` ability): a mission's "destroy" task
    /// counts it, and it goes to its destroyed state.
    pub destroys: bool,
    /// The interact ability's record name (`plcAbilitySpecOnUse`), such as
    /// `abl.placeables.ship.shipenter` on a spaceport's door to the
    /// player's ship. Its effect scripts are what the player's body plays
    /// while using it (`abl.placeables.rewire.rewire_disable_low`: a
    /// looping tool clip).
    pub use_ability: Option<String>,
    /// The interact ability's id, next to [`Self::use_ability`].
    pub use_ability_id: Option<u64>,
    /// The hydra script the placeable runs (`plcHydraScript`), read.
    /// Placeables that share a script share one copy.
    pub script: Option<Arc<crate::hydra::Script>>,
    /// The elevator package the placeable belongs to (`wnkPackageID`): an
    /// elevator panel's floors ([`crate::elevators`]).
    pub elevator_package: Option<i64>,
}

/// Extracts interactive placeable metadata from area spawners and `plc.` GOM
/// prototypes (doors, terminals, consoles, mission objects).
pub fn placeable_infos(source: &dyn PrototypeSource, spawners: &[Spawner]) -> Vec<PlaceableInfo> {
    let mut out = Vec::new();
    let mut scripts: HashMap<u64, Option<Arc<crate::hydra::Script>>> = HashMap::new();
    for spawner in spawners.iter().filter(|s| s.kind == SpawnerKind::Placeable) {
        let Ok(records) = spawned_records_from(source, spawner) else {
            continue;
        };
        let Some((rec_name, fields)) = records.first() else {
            continue;
        };
        let model = field(fields, PLC_MODEL).and_then(as_text).unwrap_or("");
        let is_dynamic = model.starts_with("dyn.");
        let lower = rec_name.to_ascii_lowercase();
        let is_door = lower.contains("door") || lower.contains("gate") || lower.contains("airlock");
        let category = field(fields, PLC_CATEGORY).and_then(|v| match v {
            Value::Int(n) | Value::Enum(n) => Some(*n),
            _ => None,
        });
        let has_interact_ability = field(fields, PLC_INTERACT_ABILITY).is_some();
        let ability_id = match field(fields, PLC_INTERACT_ABILITY) {
            Some(Value::Ref(id)) => Some(*id),
            _ => None,
        };
        let ability = ability_id.and_then(|id| source.fields_and_name_by_id(id).ok());
        let use_ms = ability
            .as_ref()
            .and_then(|(_, f)| match field(f, ABL_CASTING_TIME) {
                Some(Value::Float(s)) if *s > 0.0 => Some((*s * 1000.0).round() as u64),
                _ => None,
            });
        let destroys = ability
            .as_ref()
            .is_some_and(|(name, _)| name.starts_with("abl.placeables.destroy"))
            || field(fields, PLC_KIND_NAME)
                .and_then(as_text)
                .is_some_and(|k| k.to_ascii_lowercase().contains("destroy"));
        let use_ability = ability.as_ref().map(|(name, _)| name.clone());
        let script = match field(fields, crate::catalog::PLACEABLE_PROGRAM) {
            Some(Value::Ref(id)) => scripts
                .entry(*id)
                .or_insert_with(|| {
                    let (name, fields) = source.fields_and_name_by_id(*id).ok()?;
                    Some(Arc::new(crate::hydra::read(&name, &fields.fields)))
                })
                .clone(),
            _ => None,
        };
        let string_id = field(fields, PLC_LOCALIZED_NAME).and_then(|v| {
            let Value::Map(entries) = v else {
                return None;
            };
            entries.iter().find_map(|(_, entry)| {
                let Value::Object(sub) = entry else {
                    return None;
                };
                sub.iter().find_map(|f| {
                    if f.id == PLC_STR_ID {
                        match f.value {
                            Value::Int(id) => Some(id),
                            _ => None,
                        }
                    } else {
                        None
                    }
                })
            })
        });
        let elevator_package = crate::elevators::package_of(fields);
        if has_interact_ability || is_door || category.is_some() || elevator_package.is_some() {
            out.push(PlaceableInfo {
                record: rec_name.clone(),
                position: spawner.position,
                is_dynamic,
                is_door,
                category,
                has_interact_ability,
                string_id,
                use_ms,
                destroys,
                use_ability,
                use_ability_id: ability_id.filter(|_| ability.is_some()),
                script,
                elevator_package,
            });
        }
    }
    out
}

/// The room name that placeable models carry in [`Placed::room`]. They
/// belong to no room file.
pub const PLACEABLE_ROOM: &str = "placeables";

/// The room name of a placeable that moves around a looping path
/// ([`placeable_loops`]): it is drawn where the path has it, and walking
/// never collides with it.
pub const MOVING_PLACEABLE_ROOM: &str = "placeables_moving";

/// A spawn row's path names (`pth.` names of the area's `area.dat` paths).
const SPAWN_ROW_PATHS: u64 = 0x4000_0002_aa61_0b70;

/// A closed path a placeable travels: each point's place (metres, Bevy
/// space) and turn (degrees, (pitch, yaw, roll) as a placement stores it).
#[derive(Debug, Clone, PartialEq)]
pub struct PathLoop {
    pub points: Vec<([f32; 3], [f32; 3])>,
}

/// Placeable spawners whose spawn row names a closed (`circular`) path of
/// the area, with that path: where each spawner stands (metres), and the
/// loop. Tython's Jedi Temple holocrons are such placeables
/// (`plc.location.tython.elevator.elev_poi04_jedi_temple_*`): the big one
/// hovers over its pedestal and two small ones circle it, while their
/// spawners stand inside the pedestal. A lift's path is open, so a lift
/// stays where it stands.
pub fn placeable_loops(
    source: &dyn PrototypeSource,
    spawners: &[Spawner],
    paths: &[fmt_swtor::area::Path],
) -> Vec<([f32; 3], PathLoop)> {
    let by_name: HashMap<String, &fmt_swtor::area::Path> = paths
        .iter()
        .filter(|p| p.circular && p.points.len() >= 2)
        .map(|p| (p.fqn.to_ascii_lowercase(), p))
        .collect();
    if by_name.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for spawner in spawners.iter().filter(|s| s.kind == SpawnerKind::Placeable) {
        let Ok(fields) = spawner_fields_from(source, spawner) else {
            continue;
        };
        let Some(list) = field(&fields, SPAWNER_ROWS) else {
            continue;
        };
        let path = rows(list).into_iter().find_map(|row| {
            let names = object_field(row, SPAWN_ROW_PATHS)?;
            rows(names)
                .into_iter()
                .filter_map(as_text)
                .find_map(|name| by_name.get(&name.to_ascii_lowercase()).copied())
        });
        if let Some(path) = path {
            out.push((
                spawner.position,
                PathLoop {
                    points: path
                        .points
                        .iter()
                        .map(|pt| {
                            (
                                pt.position.map(|x| x * GR2_TO_METRES),
                                pt.rotation.map(f32::to_degrees),
                            )
                        })
                        .collect(),
                },
            ));
        }
    }
    out
}

/// The room name of a placeable whose record shows one fixed model (its
/// `plcModel` is a model path, not a `dyn.` record with states). Such a
/// placeable has nothing to open: a terminal, a console, or the player
/// ship's exit door (`plc.location.ship.*.ship_door_interior`, a fixed
/// `spc_ps_*_int_door01` model that the player uses to leave, never walks
/// through).
pub const FIXED_PLACEABLE_ROOM: &str = "placeables_fixed";

/// Whether walking collides with a placed model. Everything a room file
/// places collides, and so does a placeable with one fixed model. A
/// placeable drawn from a `dyn.` record does not: doors are those, the game
/// opens a door as the player comes to it, and the viewer does not read
/// door states yet, so a closed door would wall the player in. [verify]
/// which `dyn.` placeables block the player in the game, once door states
/// are read.
pub fn blocks_walking(placed: &Placed) -> bool {
    placed.room != PLACEABLE_ROOM && placed.room != MOVING_PLACEABLE_ROOM
}

/// One model a placeable shows: its path, and its offset, turn and scale
/// relative to the spawner. The offset is in the game's 10 m units, as the
/// record stores it. The knight ship console shows the units: its terminal
/// sits 0.143 above its podium, which is 1.43 m. The turn is degrees
/// in the same (pitch, yaw, roll) order as an area instance's rotation.
#[derive(Debug, Clone, PartialEq)]
pub struct Visual {
    pub path: String,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
}

/// The models a `plc.` record shows when it first appears. A record whose
/// `plcModel` is a model path gives that one model. A record whose
/// `plcModel` names a `dyn.` record gives the `.gr2` visuals of that record
/// which show in the start state. Lights, effects and sounds in a `dyn.`
/// record are left out, because only models are drawn here.
pub fn placeable_visuals(
    source: &dyn PrototypeSource,
    record: &Fields,
) -> Result<Vec<Visual>, String> {
    let model = field(record, PLC_MODEL)
        .and_then(as_text)
        .filter(|text| !text.is_empty())
        .ok_or("the record names no model")?;
    if !model.starts_with("dyn.") {
        return Ok(vec![Visual {
            path: model_path(model),
            offset: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
        }]);
    }
    let dynamic = source.fields_by_name(model)?;
    let start = field(record, PLC_START_STATE)
        .and_then(as_text)
        .map(str::to_string)
        .or_else(|| first_state(&dynamic));
    let list =
        field(&dynamic, DYN_OBJECT_LIST).ok_or_else(|| format!("{model} lists no visuals"))?;
    Ok(rows(list)
        .into_iter()
        .filter(|object| shows_in(object, start.as_deref()))
        .filter_map(|object| {
            let path = object_field(object, DYN_VISUAL).and_then(as_text)?;
            path.to_ascii_lowercase().ends_with(".gr2").then_some(())?;
            Some(Visual {
                path: path.to_string(),
                offset: vec3(object, DYN_POSITION).unwrap_or([0.0; 3]),
                rotation: vec3(object, DYN_ROTATION).unwrap_or([0.0; 3]),
                scale: vec3(object, DYN_SCALE).unwrap_or([1.0; 3]),
            })
        })
        .collect())
}

/// Every model the area's placeable spawners show, placed in the area. A
/// spawner whose record or model cannot be had is named in the second list.
pub fn placeable_models(
    install: &tor_vfs::Install,
    source: &dyn PrototypeSource,
    spawners: &[Spawner],
) -> (Vec<Placed>, Vec<String>) {
    let mut cache: HashMap<String, Result<Arc<gr2::Model>, String>> = HashMap::new();
    let (mut placed, mut problems) = (vec![], vec![]);
    for spawner in spawners.iter().filter(|s| s.kind == SpawnerKind::Placeable) {
        let records = match spawned_records_from(source, spawner) {
            Ok(records) => records,
            Err(problem) => {
                problems.push(format!("{}: {problem}", spawner.name));
                continue;
            }
        };
        // A spawner with several rows spawns one of them. The first row
        // stands for all of them. [verify] how the game picks a row.
        let Some((record_name, record)) = records.first() else {
            continue;
        };
        let visuals = match placeable_visuals(source, record) {
            Ok(visuals) => visuals,
            Err(problem) => {
                problems.push(format!("{} ({record_name}): {problem}", spawner.name));
                continue;
            }
        };
        let fixed = field(record, PLC_MODEL)
            .and_then(as_text)
            .is_some_and(|model| !model.starts_with("dyn."));
        let room = if fixed {
            FIXED_PLACEABLE_ROOM
        } else {
            PLACEABLE_ROOM
        };
        let at = V3::from_array(spawner.position);
        for visual in visuals {
            let model = match cache
                .entry(visual.path.to_ascii_lowercase())
                .or_insert_with(|| read_model(install, &visual.path))
                .clone()
            {
                Ok(model) => model,
                Err(problem) => {
                    problems.push(format!("{} ({record_name}): {problem}", spawner.name));
                    continue;
                }
            };
            let offset = spawner
                .rotation
                .rotate(V3::from_array(visual.offset.map(|x| x * GR2_TO_METRES)));
            let turn = spawner.rotation * placement_turn(visual.rotation);
            placed.push(Placed {
                room: room.to_string(),
                path: visual.path.clone(),
                position: (at + offset).to_array(),
                scale: visual.scale,
                rotation: placement_angles(turn),
                model,
                tint: None,
            });
        }
    }
    problems.sort();
    problems.dedup();
    (placed, problems)
}

/// An area's room models and its placeables' models together, as the viewer
/// places them. The `tor` commands that test what the viewer draws or walks
/// on read the area through this, so they see the same models. A placeable
/// whose model cannot be had is named among the problems.
pub fn area_models_with_placeables(
    install: &tor_vfs::Install,
    area_id: &str,
) -> Result<(fmt_swtor::area::Area, Vec<Placed>, Vec<String>), String> {
    let (area, mut placed, mut problems) = crate::areas::area_models(install, area_id)?;
    let spawners = crate::spawners::area_spawners(install, area_id)?;
    let catalog = crate::catalog::PrototypeCatalog::new(install);
    let source = crate::catalog::InstallSource {
        catalog: &catalog,
        install,
    };
    let (models, missing) = placeable_models(install, &source, &spawners);
    placed.extend(models);
    problems.extend(
        missing
            .into_iter()
            .map(|problem| format!("placeable {problem}")),
    );
    Ok((area, placed, problems))
}

/// Whether a placeable's rig (the visual that is a character spec, as a
/// ship's is) is drawn in each state its `dyn.` record names, by lower-case
/// state name. A cutscene's state change (`Set State Idle_Hidden`) shows or
/// hides the placeable by it. Empty when the record has no such visual.
pub fn rig_state_shows(
    source: &dyn PrototypeSource,
    record: &str,
) -> std::collections::HashMap<String, bool> {
    let mut out = std::collections::HashMap::new();
    let Ok(plc) = source.fields_by_name(record) else {
        return out;
    };
    let Some(model) = field(&plc, PLC_MODEL)
        .and_then(as_text)
        .filter(|m| m.starts_with("dyn."))
    else {
        return out;
    };
    let Ok(dynamic) = source.fields_by_name(model) else {
        return out;
    };
    let Some(list) = field(&dynamic, DYN_OBJECT_LIST) else {
        return out;
    };
    let rig = rows(list).into_iter().find(|object| {
        object_field(object, DYN_VISUAL)
            .and_then(as_text)
            .is_some_and(|path| path.to_ascii_lowercase().ends_with(".mag"))
    });
    if let Some(Value::Map(states)) = rig.and_then(|o| object_field(o, DYN_OBJECT_STATES)) {
        for (key, entry) in states {
            if let Some(name) = as_text(key) {
                out.insert(
                    name.to_ascii_lowercase(),
                    matches!(entry, Value::Object(fields) if !fields.is_empty()),
                );
            }
        }
    }
    out
}

/// Whether a visual shows in a state. A visual with no state list shows in
/// every state. Otherwise it shows in a state whose entry holds a visual
/// state number; an empty entry hides it.
fn shows_in(object: &Value, state: Option<&str>) -> bool {
    let Some(Value::Map(states)) = object_field(object, DYN_OBJECT_STATES) else {
        return true;
    };
    if states.is_empty() {
        return true;
    }
    let Some(state) = state else {
        return true;
    };
    states.iter().any(|(key, entry)| {
        as_text(key).is_some_and(|name| name.eq_ignore_ascii_case(state))
            && matches!(entry, Value::Object(fields) if !fields.is_empty())
    })
}

/// The first state a `dyn.` record names, for a placeable record that names
/// no start state.
fn first_state(dynamic: &Fields) -> Option<String> {
    match field(dynamic, DYN_STATE_NAMES)? {
        Value::Map(entries) => entries
            .first()
            .and_then(|(key, _)| as_text(key))
            .map(str::to_string),
        _ => None,
    }
}

fn vec3(object: &Value, id: u64) -> Option<[f32; 3]> {
    match object_field(object, id)? {
        Value::Vec3(v) if v.iter().all(|x| x.is_finite()) => Some(*v),
        _ => None,
    }
}

/// A `plcModel` path as a file path. The field sometimes leaves out the
/// `.gr2` ending.
fn model_path(model: &str) -> String {
    if model.to_ascii_lowercase().ends_with(".gr2") {
        model.to_string()
    } else {
        format!("{model}.gr2")
    }
}

/// A turn as the (pitch, yaw, roll) degrees that [`placement_turn`] reads,
/// so it can be stored like an area instance's rotation. `placement_turn`
/// applies yaw about y, then pitch about x, then roll about z.
pub fn placement_angles(q: Quat) -> [f32; 3] {
    let [x, y, z, w] = q.normalized().to_xyzw();
    // The rotation matrix entries this needs, for column vectors.
    let m02 = 2.0 * (x * z + w * y);
    let m12 = 2.0 * (y * z - w * x);
    let m22 = 1.0 - 2.0 * (x * x + y * y);
    let m10 = 2.0 * (x * y + w * z);
    let m11 = 1.0 - 2.0 * (x * x + z * z);
    let m00 = 1.0 - 2.0 * (y * y + z * z);
    let m20 = 2.0 * (x * z - w * y);
    let pitch = (-m12).clamp(-1.0, 1.0).asin();
    let (yaw, roll) = if m12.abs() < 0.9999 {
        (m02.atan2(m22), m10.atan2(m11))
    } else {
        // Pointing straight up or down, yaw and roll turn about the same
        // axis. All of the turn goes into yaw, and the first column of the
        // matrix is then the yaw alone.
        ((-m20).atan2(m00), 0.0)
    };
    [pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::fields::Field;

    fn object(fields: Vec<(u64, Value)>) -> Value {
        Value::Object(
            fields
                .into_iter()
                .map(|(id, value)| Field { id, kind: 0, value })
                .collect(),
        )
    }

    #[test]
    fn angles_give_back_the_same_turn() {
        for angles in [
            [0.0, 0.0, 0.0],
            [0.0, -90.0, 0.0],
            [0.0, 159.0, 0.0],
            [20.0, 45.0, -30.0],
            [-60.0, 170.0, 100.0],
            [10.0, -104.5, 180.0],
            [90.0, 30.0, 0.0],
            [-90.0, -120.0, 0.0],
        ] {
            let turn = placement_turn(angles);
            let back = placement_turn(placement_angles(turn));
            assert!(
                turn.same_turn(back, 1e-5),
                "{angles:?} -> {:?}",
                placement_angles(turn)
            );
        }
    }

    #[test]
    fn a_visual_shows_only_in_states_that_give_it_a_number() {
        let states = |normal: bool| {
            object(vec![(
                DYN_OBJECT_STATES,
                Value::Map(vec![
                    (
                        Value::Str("normal".into()),
                        object(if normal {
                            vec![(0x4000_0004_950f_6072, Value::Int(71))]
                        } else {
                            vec![]
                        }),
                    ),
                    (
                        Value::Str("upgrade".into()),
                        object(if normal {
                            vec![]
                        } else {
                            vec![(0x4000_0004_950f_6072, Value::Int(71))]
                        }),
                    ),
                ]),
            )])
        };
        assert!(shows_in(&states(true), Some("normal")));
        assert!(!shows_in(&states(true), Some("upgrade")));
        assert!(shows_in(&states(false), Some("Upgrade")));
        assert!(shows_in(&object(vec![]), Some("normal")));
    }
}
