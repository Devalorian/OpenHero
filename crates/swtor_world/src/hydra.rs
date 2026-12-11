//! The world's scripts (`hyd.…` records): what an event (a trigger
//! volume's "On Enter", a phase's "On Exit") does, read as data.
//!
//! A script maps event names to groups of actions. An action has a name
//! ("Set Quest State", "Play Conversation") and an argument: a record name,
//! or a key of the script's own toolbox, which names the quest variable a
//! "Set Quest State" sets (`qst.….arm_yourself.hook_go_tremels_office`).
//! Conditions on the groups are left unread: the quest variable an action
//! sets is what the player's current task waits on, which is the check
//! that matters here.
//!
//! Trigger volumes are `\engine\trigger.trg` instances in an area's rooms;
//! the script they run is named on the instance ([`TRIGGER_SCRIPT`]).

use fmt_swtor::gom::fields::{Field, Value};

/// A script's events, by name (`hydScriptMap`).
const EVENTS: u64 = 0x4000_0001_e389_e2e3;
/// An event's groups (`hydScriptBlocks`).
const GROUPS: u64 = 0x4000_0001_e52e_3b17;
/// A group's action blocks (`hydActionBlocks`), each holding actions.
const ACTION_BLOCKS: u64 = 0x4000_0001_e52e_42ef;
const ACTIONS: u64 = 0x4000_0001_e534_715a;
/// An action's name and its argument.
const ACTION_NAME: u64 = 0x4000_0001_e534_6fa0;
const ACTION_ARG: u64 = 0x4000_0001_e534_6faf;
/// The script's toolbox: key -> a named entry (`hydToolbox`).
const TOOLBOX: u64 = 0x4000_001c_ed10_e6a0;
const TOOLBOX_NAME: u64 = 0x4000_0002_080c_e2d2;

/// The room instance property naming the script a trigger volume runs.
pub const TRIGGER_SCRIPT: u32 = 0xd84f_b395;

/// One action of a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// "Set Quest State", "Play Conversation", …
    pub name: String,
    /// Its argument as stored, resolved through the toolbox when it is a
    /// key of it (a quest variable's or a record's full name).
    pub arg: String,
}

/// One event of a script and every action its groups hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Script {
    pub name: String,
    pub events: Vec<Event>,
}

fn get(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn str_of(v: Option<&Value>) -> Option<&str> {
    match v {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

fn objects(v: Option<&Value>) -> impl Iterator<Item = &Vec<Field>> {
    let items: &[Value] = match v {
        Some(Value::List(items)) => items,
        _ => &[],
    };
    items.iter().filter_map(|i| match i {
        Value::Object(f) => Some(f),
        _ => None,
    })
}

/// A script from its record's fields.
pub fn read(name: &str, fields: &[Field]) -> Script {
    let mut toolbox: Vec<(i64, String)> = vec![];
    if let Some(Value::Map(entries)) = get(fields, TOOLBOX) {
        for (k, v) in entries {
            if let (Value::Int(k), Value::Object(f)) = (k, v)
                && let Some(n) = str_of(get(f, TOOLBOX_NAME))
            {
                toolbox.push((*k, n.to_string()));
            }
        }
    }
    let resolve = |arg: &str| {
        arg.trim()
            .parse::<i64>()
            .ok()
            .and_then(|k| toolbox.iter().find(|(t, _)| *t == k))
            .map_or_else(|| arg.to_string(), |(_, n)| n.clone())
    };
    let mut events = vec![];
    if let Some(Value::Map(entries)) = get(fields, EVENTS) {
        for (k, v) in entries {
            let (Value::Str(event), Value::Object(f)) = (k, v) else {
                continue;
            };
            let mut actions = vec![];
            for group in objects(get(f, GROUPS)) {
                for block in objects(get(group, ACTION_BLOCKS)) {
                    for action in objects(get(block, ACTIONS)) {
                        let Some(name) = str_of(get(action, ACTION_NAME)) else {
                            continue;
                        };
                        let arg = str_of(get(action, ACTION_ARG)).unwrap_or("");
                        actions.push(Action {
                            name: name.to_string(),
                            arg: resolve(arg),
                        });
                    }
                }
            }
            events.push(Event {
                name: event.clone(),
                actions,
            });
        }
    }
    Script {
        name: name.to_string(),
        events,
    }
}

impl Script {
    fn event(&self, name: &str) -> impl Iterator<Item = &Action> {
        self.events
            .iter()
            .filter(move |e| e.name.eq_ignore_ascii_case(name))
            .flat_map(|e| &e.actions)
    }

    /// The quest variables an event sets ("Set Quest State"), each as its
    /// quest's name and the variable's (`hook_go_tremels_office`).
    pub fn sets(&self, event: &str) -> Vec<(String, String)> {
        self.event(event)
            .filter(|a| a.name.eq_ignore_ascii_case("Set Quest State"))
            .filter_map(|a| split_variable(&a.arg))
            .collect()
    }

    /// The conversations an event plays.
    pub fn conversations(&self, event: &str) -> Vec<String> {
        self.event(event)
            .filter(|a| a.name.contains("Conversation") && a.arg.starts_with("cnv."))
            .map(|a| a.arg.clone())
            .collect()
    }
}

/// A quest variable's full name as its quest's name and its own:
/// `qst.a.b.hook_x` is (`qst.a.b`, `hook_x`).
pub fn split_variable(full: &str) -> Option<(String, String)> {
    let (quest, var) = full.rsplit_once('.')?;
    quest
        .starts_with("qst.")
        .then(|| (quest.to_string(), var.to_string()))
}

/// A trigger volume an area's rooms place, and the script it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Trigger {
    pub script: String,
    /// Its centre, in the frame and unit spawners use (metres).
    pub centre: [f32; 3],
    /// Half its size along each axis, in metres.
    pub half: [f32; 3],
}

/// The instance properties giving a trigger volume's size along x, y and
/// z, in the rooms' unit (tens of metres).
const TRIGGER_SIZE: [u32; 3] = [0x16b4_f247, 0xd9dd_f326, 0x1b20_5d23];

impl Trigger {
    /// Whether a point (same frame as [`Trigger::centre`]) is inside. The
    /// volume is taken as a box along the world's axes.
    pub fn contains(&self, p: [f32; 3]) -> bool {
        (0..3).all(|i| (p[i] - self.centre[i]).abs() <= self.half[i])
    }
}

/// Every trigger volume of an area that runs a script.
pub fn area_triggers(parsed: &crate::areas::ParsedArea) -> Vec<Trigger> {
    use fmt_swtor::area::Prop;
    let assets = parsed.area.asset_map();
    let mut out = vec![];
    for (_, instances) in &parsed.rooms {
        let Some(Ok(instances)) = instances else {
            continue;
        };
        let objects: std::collections::HashMap<u64, &fmt_swtor::area::Instance> =
            instances.iter().map(|i| (i.id, i)).collect();
        for inst in instances {
            let is_trigger = assets
                .get(&inst.asset)
                .is_some_and(|p| p.to_ascii_lowercase().ends_with("trigger.trg"));
            if !is_trigger {
                continue;
            }
            let script = inst.props.iter().find_map(|(id, v)| match v {
                Prop::Str(s) if *id == TRIGGER_SCRIPT && s.starts_with("hyd.") => Some(s.clone()),
                _ => None,
            });
            let Some(script) = script else {
                continue;
            };
            let Some((at, _)) = crate::spawners::world_transform(&objects, inst.id) else {
                continue;
            };
            let scale = inst.scale().unwrap_or([1.0; 3]);
            let size = TRIGGER_SIZE.map(|id| {
                inst.props
                    .iter()
                    .find_map(|(p, v)| match v {
                        Prop::Word(b) if *p == id => Some(f32::from_le_bytes(*b)),
                        _ => None,
                    })
                    .unwrap_or(0.1)
            });
            let m = crate::spawners::GR2_TO_METRES;
            out.push(Trigger {
                script,
                centre: [at.x * m, at.y * m, at.z * m],
                half: [0, 1, 2].map(|i| (size[i] * scale[i]).abs() * m * 0.5),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: u64, value: Value) -> Field {
        Field { id, kind: 0, value }
    }

    #[test]
    fn an_enter_event_sets_a_hook_and_plays_a_conversation() {
        let action = |name: &str, arg: &str| {
            Value::Object(vec![
                f(ACTION_NAME, Value::Str(name.into())),
                f(ACTION_ARG, Value::Str(arg.into())),
            ])
        };
        let fields = vec![
            f(
                EVENTS,
                Value::Map(vec![(
                    Value::Str("On Enter".into()),
                    Value::Object(vec![f(
                        GROUPS,
                        Value::List(vec![Value::Object(vec![f(
                            ACTION_BLOCKS,
                            Value::List(vec![Value::Object(vec![f(
                                ACTIONS,
                                Value::List(vec![
                                    action("Set Quest State", "-26"),
                                    action("Play Conversation", "cnv.x.vemrin2"),
                                ]),
                            )])]),
                        )])]),
                    )]),
                )]),
            ),
            f(
                TOOLBOX,
                Value::Map(vec![(
                    Value::Int(-26),
                    Value::Object(vec![f(
                        TOOLBOX_NAME,
                        Value::Str("qst.x.arm_yourself.hook_go_tremels_office".into()),
                    )]),
                )]),
            ),
        ];
        let s = read("hyd.x.trig", &fields);
        assert_eq!(
            s.sets("On Enter"),
            [(
                "qst.x.arm_yourself".to_string(),
                "hook_go_tremels_office".to_string()
            )]
        );
        assert_eq!(s.conversations("on enter"), ["cnv.x.vemrin2"]);
        assert!(s.sets("On Exit").is_empty());
    }

    #[test]
    fn a_trigger_holds_the_points_inside_its_box() {
        let t = Trigger {
            script: "hyd.x".into(),
            centre: [-270.0, 18.0, 87.0],
            half: [4.0, 6.0, 9.0],
        };
        assert!(t.contains([-268.0, 15.0, 80.0]));
        assert!(!t.contains([-260.0, 15.0, 80.0]));
    }
}
