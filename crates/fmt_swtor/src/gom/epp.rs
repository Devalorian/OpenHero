//! Effect scripts (`epp.…` records): what an ability does to the bodies
//! involved, step by step.
//!
//! An ability record names the effect scripts it runs by their full names
//! (`epp.jedi_knight.leg_slash.leg_slash_real`). A script is a list of
//! steps. Each step holds commands, and one kind of command asks a body to
//! play an action from the action table (`crate::aam`). The other kinds
//! start particle effects, sounds and so on, which this reader keeps only
//! as their kind and strings.
//!
//! Step 1 runs when the script starts. The script's trigger map then says
//! which later steps run on which trigger. Trigger 0 starts steps at once.
//! The other trigger numbers are not known yet. They are not the action
//! table's clip event ids: Leg Slash starts its damage reaction on trigger
//! 17, which is a footstep sound in the table's event list, and Precision
//! Slash starts its reactions on trigger 12. The ids were read from those
//! two Jedi Knight scripts:
//!
//! - The steps are the list in field `0x4000_0000_e9ae_6b7a`. Each step's
//!   commands are the list in `0x4000_0006_efa6_aed2`.
//! - The trigger map is `0x4000_0000_e9ae_6b74`. Its keys are trigger
//!   numbers and its values are lists of step numbers, counted from 1.
//! - A command's kind is the enum in `0x4000_0006_efa6_aecb`. Kind 5 plays
//!   an action. Its string map (`…aeda`) holds the action name under key 11
//!   or under key 12. Key 12 names an overlay reaction, such as
//!   `overlayCritDamage`. Its int map (`…aed8`) holds 1 under key 13 when
//!   the caster plays it and 0 when the target does ([verify] on more
//!   scripts). Its float map (`…aed7`) holds a number under key 87 whose
//!   meaning is not known yet (0.57 and 0.17 in the two scripts read).

use super::fields::{Field, Value};

/// The field holding a script's steps.
pub const STEPS: u64 = 0x4000_0000_e9ae_6b7a;
/// The field holding a script's trigger map (event id to step numbers).
pub const TRIGGERS: u64 = 0x4000_0000_e9ae_6b74;
/// Repeatable trigger map (event id to step numbers).
pub const TRIGGERS_REPEATABLE: u64 = 0x4000_0001_abe5_0c32;
/// Projectile-collision trigger map (projectile name to step numbers).
pub const TRIGGERS_PROJECTILE_COLLIDE: u64 = 0x4000_0001_be54_e580;
/// Projectile-near trigger map (projectile name to step numbers).
pub const TRIGGERS_PROJECTILE_NEAR: u64 = 0x4000_0001_be54_e581;
/// Steps that fire when the appearance script ends.
pub const TRIGGERS_ON_END: u64 = 0x4000_000e_617f_1d5f;
/// A step's command list.
pub const COMMANDS: u64 = 0x4000_0006_efa6_aed2;
/// A command's kind.
pub const COMMAND_KIND: u64 = 0x4000_0006_efa6_aecb;
/// A command's float, int, string and bool maps.
pub const COMMAND_FLOATS: u64 = 0x4000_0006_efa6_aed7;
pub const COMMAND_INTS: u64 = 0x4000_0006_efa6_aed8;
pub const COMMAND_STRINGS: u64 = 0x4000_0006_efa6_aeda;

/// The command kind that plays an action.
pub const PLAY_ACTION: i64 = 5;
/// The command kind that starts an effect (`.fxspec`): particles, or a
/// sound through the `audio_ability_general_dummy` effect, whose `@audio`
/// parameter names a Wwise event such as
/// `Play_ability_jediknight_forceleap_force`. Read from Force Leap's script.
pub const PLAY_FX: i64 = 6;
/// The command kind that launches a projectile from a caster bone toward a
/// target bone (`Enum(7)` in `epp` scripts).
pub const LAUNCH_PROJECTILE: i64 = 7;
/// Dynamic parameter binding list key in string-list and int-list maps.
pub const KEY_FX_DYN_BIND: i64 = 64;
/// Projectile float keys: arc height (`49`) and speed (`50`, decametres/s).
pub const KEY_PROJ_ARC: i64 = 49;
pub const KEY_PROJ_SPEED: i64 = 50;
/// Projectile string keys: type/name (`44`), target bone (`46`), source bone (`56`).
pub const KEY_PROJ_KIND: i64 = 44;
pub const KEY_PROJ_TARGET_BONE: i64 = 46;
pub const KEY_PROJ_SOURCE_BONE: i64 = 56;
/// Projectile int keys: source role (`54`) and target role (`55`).
pub const KEY_PROJ_CASTER: i64 = 54;
pub const KEY_PROJ_TARGET: i64 = 55;
/// The string key of the effect's name, such as
/// `abilities/all/all_dynamic_hilt_flares`.
pub const KEY_FX: i64 = 21;
/// Optional caster attach bone override on a `PlayFx` command.
pub const KEY_FX_CASTER_BONE: i64 = 22;
/// Optional target attach bone override on a `PlayFx` command.
pub const KEY_FX_TARGET_BONE: i64 = 23;
/// The key of the effect's parameters: a list of name and value strings
/// in turn, such as `@Stop_Delay`, `0:00:00.75`.
pub const KEY_FX_PARAMS: i64 = 31;
/// The int key that maps an effect's `CASTER` slot (`3` = ability caster,
/// `4` = ability target).
pub const KEY_FX_CASTER: i64 = 26;
/// The int key that maps an effect's `TARGET` slot (`3` = ability caster,
/// `4` = ability target).
pub const KEY_FX_TARGET: i64 = 27;
/// The effect that only plays a sound.
pub const SOUND_FX: &str = "audio_ability_general_dummy";
/// The string key of an action a body plays outright.
pub const KEY_ACTION: i64 = 11;
/// The string key of an overlay reaction (damage, critical damage).
pub const KEY_OVERLAY: i64 = 12;
/// The int key that says who plays the action.
pub const KEY_WHO: i64 = 13;

/// An ability record's field that lists the effect scripts it runs. It is a
/// map of small numbers to objects, and each object holds the script's
/// name in [`SCRIPT_NAME`].
pub const ABILITY_SCRIPTS: u64 = 0x4000_0002_f5e6_dc5c;
pub const SCRIPT_NAME: u64 = 0x4000_0002_f5e6_dc5a;

/// Who plays an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Caster,
    Target,
}

/// One action a script asks a body to play.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayAction {
    /// The action's name in the action table.
    pub action: String,
    /// True for an overlay reaction (string key 12), false for an action
    /// played outright (string key 11).
    pub overlay: bool,
    pub who: Who,
    /// The step it sits in, counted from 1.
    pub step: usize,
    /// The trigger number that starts its step, or `None` for step 1,
    /// which runs at the start. Only trigger 0 is known: it also means at
    /// the start.
    pub trigger: Option<u32>,
    /// The number under float key 87, when the command has one.
    pub float_87: Option<f32>,
}

/// One effect a script starts.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayFx {
    /// The effect's name, such as `abilities/all/all_dynamic_sparks_thin`.
    pub fx: String,
    /// Its parameters as name and value pairs, such as
    /// (`@audio`, `Play_damage_lightsaber_impale`).
    pub params: Vec<(String, String)>,
    /// The step it sits in, counted from 1.
    pub step: usize,
    /// The trigger number that starts its step, or `None` for step 1.
    pub trigger: Option<u32>,
    /// Override for the `.fxspec`'s `CASTER` slot from `COMMAND_INTS[26]`
    /// (`3` = caster, `4` = target).
    pub fx_caster: Option<Who>,
    /// Override for the `.fxspec`'s `TARGET` slot from `COMMAND_INTS[27]`
    /// (`3` = caster, `4` = target).
    pub fx_target: Option<Who>,
    /// Optional caster attach bone override from `COMMAND_STRINGS[22]`.
    pub caster_bone: Option<String>,
    /// Optional target attach bone override from `COMMAND_STRINGS[23]`.
    pub target_bone: Option<String>,
    /// True when this step is triggered by projectile collision or proximity.
    pub on_projectile_hit: bool,
    /// True when this step is triggered when the appearance script ends.
    pub on_appearance_end: bool,
    /// When launched by `COMMAND_KIND = 7` (`LAUNCH_PROJECTILE`), holds the
    /// projectile speed in HeroEngine units/sec (`Enum(50)`).
    pub projectile_speed: Option<f32>,
    /// When launched by `COMMAND_KIND = 7` (`LAUNCH_PROJECTILE`), holds the
    /// parabolic arc height in HeroEngine units (`Enum(49)`).
    pub projectile_arc: Option<f32>,
}

impl PlayFx {
    /// The Wwise event the effect plays, when it names one.
    pub fn sound(&self) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("@audio"))
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }
}

/// What an effect script plays, in step order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Script {
    pub actions: Vec<PlayAction>,
    /// The effects it starts (particles and sounds).
    pub effects: Vec<PlayFx>,
    /// The trigger map: trigger number and the step numbers it starts.
    pub triggers: Vec<(u32, Vec<usize>)>,
    /// How many steps the script has.
    pub steps: usize,
}

impl Script {
    /// The actions the caster plays.
    pub fn caster_actions(&self) -> impl Iterator<Item = &PlayAction> {
        self.actions.iter().filter(|a| a.who == Who::Caster)
    }

    /// The actions the target plays.
    pub fn target_actions(&self) -> impl Iterator<Item = &PlayAction> {
        self.actions.iter().filter(|a| a.who == Who::Target)
    }

    /// The trigger that starts step `step`, if any.
    pub fn trigger_of(&self, step: usize) -> Option<u32> {
        self.triggers
            .iter()
            .find(|(_, steps)| steps.contains(&step))
            .map(|(event, _)| *event)
    }
}

fn field(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn key(v: &Value) -> Option<i64> {
    match v {
        Value::Int(k) | Value::Enum(k) => Some(*k),
        _ => None,
    }
}

fn map_get(fields: &[Field], id: u64, k: i64) -> Option<&Value> {
    match field(fields, id) {
        Some(Value::Map(entries)) => entries
            .iter()
            .find(|(mk, _)| key(mk) == Some(k))
            .map(|(_, v)| v),
        _ => None,
    }
}

/// Reads a script's fields.
pub fn read(fields: &[Field]) -> Script {
    let mut script = Script::default();
    for trig_field in [TRIGGERS, TRIGGERS_REPEATABLE] {
        if let Some(Value::Map(entries)) = field(fields, trig_field) {
            for (k, v) in entries {
                let (Some(trigger), Value::List(steps)) = (key(k), v) else {
                    continue;
                };
                let steps: Vec<usize> = steps
                    .iter()
                    .filter_map(key)
                    .filter_map(|s| usize::try_from(s).ok())
                    .collect();
                if let Ok(trigger) = u32::try_from(trigger) {
                    script.triggers.push((trigger, steps));
                }
            }
        }
    }
    let mut proj_hit_steps: Vec<usize> = Vec::new();
    for proj_field in [TRIGGERS_PROJECTILE_COLLIDE, TRIGGERS_PROJECTILE_NEAR] {
        if let Some(Value::Map(entries)) = field(fields, proj_field) {
            for (_, v) in entries {
                if let Value::List(steps) = v {
                    for s in steps
                        .iter()
                        .filter_map(key)
                        .filter_map(|s| usize::try_from(s).ok())
                    {
                        if !proj_hit_steps.contains(&s) {
                            proj_hit_steps.push(s);
                        }
                    }
                }
            }
        }
    }
    let mut end_steps: Vec<usize> = Vec::new();
    if let Some(Value::List(steps)) = field(fields, TRIGGERS_ON_END) {
        for s in steps
            .iter()
            .filter_map(key)
            .filter_map(|s| usize::try_from(s).ok())
        {
            if !end_steps.contains(&s) {
                end_steps.push(s);
            }
        }
    }
    let Some(Value::List(steps)) = field(fields, STEPS) else {
        return script;
    };
    script.steps = steps.len();
    for (at, step) in steps.iter().enumerate() {
        let number = at + 1;
        let Value::Object(step_fields) = step else {
            continue;
        };
        let Some(Value::List(commands)) = field(step_fields, COMMANDS) else {
            continue;
        };
        for command in commands {
            let Value::Object(c) = command else {
                continue;
            };
            let kind = field(c, COMMAND_KIND).and_then(key);
            let text = |k| match map_get(c, COMMAND_STRINGS, k) {
                Some(Value::Str(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
                _ => None,
            };
            if kind == Some(PLAY_FX) {
                if let Some(fx) = text(KEY_FX) {
                    let fx_role = |k| match map_get(c, COMMAND_INTS, k).and_then(key) {
                        Some(3) => Some(Who::Caster),
                        Some(4) => Some(Who::Target),
                        _ => None,
                    };
                    script.effects.push(PlayFx {
                        fx,
                        params: fx_params(c),
                        step: number,
                        trigger: None,
                        fx_caster: fx_role(KEY_FX_CASTER),
                        fx_target: fx_role(KEY_FX_TARGET),
                        caster_bone: text(KEY_FX_CASTER_BONE),
                        target_bone: text(KEY_FX_TARGET_BONE),
                        on_projectile_hit: proj_hit_steps.contains(&number),
                        on_appearance_end: end_steps.contains(&number),
                        projectile_speed: None,
                        projectile_arc: None,
                    });
                }
                continue;
            }
            if kind == Some(LAUNCH_PROJECTILE) {
                let fx_name = text(KEY_FX).or_else(|| text(KEY_PROJ_KIND));
                if let Some(fx) = fx_name {
                    let fx_role = |k| match map_get(c, COMMAND_INTS, k).and_then(key) {
                        Some(3) => Some(Who::Caster),
                        Some(4) => Some(Who::Target),
                        _ => None,
                    };
                    let speed = match map_get(c, COMMAND_FLOATS, KEY_PROJ_SPEED) {
                        Some(Value::Float(x)) if *x > 0.0 => Some(*x),
                        _ => None,
                    };
                    let arc = match map_get(c, COMMAND_FLOATS, KEY_PROJ_ARC) {
                        Some(Value::Float(x)) if *x > 0.0 => Some(*x),
                        _ => None,
                    };
                    script.effects.push(PlayFx {
                        fx,
                        params: fx_params(c),
                        step: number,
                        trigger: None,
                        fx_caster: fx_role(KEY_PROJ_CASTER),
                        fx_target: fx_role(KEY_PROJ_TARGET),
                        caster_bone: text(KEY_PROJ_SOURCE_BONE),
                        target_bone: text(KEY_PROJ_TARGET_BONE),
                        on_projectile_hit: proj_hit_steps.contains(&number),
                        on_appearance_end: end_steps.contains(&number),
                        projectile_speed: speed,
                        projectile_arc: arc,
                    });
                }
                continue;
            }
            if kind != Some(PLAY_ACTION) {
                continue;
            }
            let (action, overlay) = match (text(KEY_ACTION), text(KEY_OVERLAY)) {
                (Some(a), _) => (a, false),
                (None, Some(o)) => (o, true),
                (None, None) => continue,
            };
            let who = match map_get(c, COMMAND_INTS, KEY_WHO).and_then(key) {
                Some(0) => Who::Target,
                _ => Who::Caster,
            };
            let float_87 = match map_get(c, COMMAND_FLOATS, 87) {
                Some(Value::Float(x)) => Some(*x),
                _ => None,
            };
            script.actions.push(PlayAction {
                action,
                overlay,
                who,
                step: number,
                trigger: None,
                float_87,
            });
        }
    }
    let triggers = script.triggers.clone();
    for fx in &mut script.effects {
        fx.trigger = triggers
            .iter()
            .find(|(_, steps)| steps.contains(&fx.step))
            .map(|(trigger, _)| *trigger);
    }
    for action in &mut script.actions {
        action.trigger = triggers
            .iter()
            .find(|(_, steps)| steps.contains(&action.step))
            .map(|(trigger, _)| *trigger);
    }
    script
}

/// An effect command's parameters: the list under [`KEY_FX_PARAMS`] in any
/// of its maps, read as name and value pairs, plus any dynamic bindings in
/// [`KEY_FX_DYN_BIND`] (string-list key 64 paired with int-list key 64).
fn fx_params(c: &[Field]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut bind_names: Vec<String> = Vec::new();
    let mut bind_ints: Vec<i64> = Vec::new();
    for f in c {
        let Value::Map(entries) = &f.value else {
            continue;
        };
        for (k, v) in entries {
            if key(k) == Some(KEY_FX_PARAMS)
                && let Value::List(items) = v
            {
                let words: Vec<String> = items
                    .iter()
                    .filter_map(|i| match i {
                        Value::Str(s) => Some(s.trim().to_string()),
                        _ => None,
                    })
                    .collect();
                out.extend(
                    words
                        .chunks(2)
                        .filter(|p| p.len() == 2)
                        .map(|p| (p[0].clone(), p[1].clone())),
                );
            } else if key(k) == Some(KEY_FX_DYN_BIND)
                && let Value::List(items) = v
            {
                for item in items {
                    match item {
                        Value::Str(s) if !s.trim().is_empty() => {
                            bind_names.push(s.trim().to_string())
                        }
                        Value::Int(n) | Value::Enum(n) => bind_ints.push(*n),
                        _ => {}
                    }
                }
            }
        }
    }
    for (name, val) in bind_names.into_iter().zip(bind_ints.into_iter()) {
        if !out.iter().any(|(k, _)| k.eq_ignore_ascii_case(&name)) {
            out.push((name, val.to_string()));
        }
    }
    out
}

fn collect_epp_refs(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::Str(s) if s.starts_with("epp.") && !out.contains(s) => {
            out.push(s.clone());
        }
        Value::List(items) => {
            for i in items {
                collect_epp_refs(i, out);
            }
        }
        Value::Map(entries) => {
            for (k, v) in entries {
                collect_epp_refs(k, out);
                collect_epp_refs(v, out);
            }
        }
        Value::Object(fields) => {
            for f in fields {
                collect_epp_refs(&f.value, out);
            }
        }
        _ => {}
    }
}

/// The effect scripts an ability record names, in the order of their keys,
/// plus any channel/cast `epp.*` scripts stored in other ability fields.
pub fn ability_scripts(fields: &[Field]) -> Vec<String> {
    let mut out = Vec::new();
    // Channeled abilities store their `channel_loop` script directly in the
    // ability's fields rather than inside ABILITY_SCRIPTS; put those first so
    // channel animations and FX lead.
    let mut extra = Vec::new();
    for f in fields {
        if f.id != ABILITY_SCRIPTS {
            collect_epp_refs(&f.value, &mut extra);
        }
    }
    for name in extra {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    if let Some(Value::Map(entries)) = field(fields, ABILITY_SCRIPTS) {
        let mut entries: Vec<&(Value, Value)> = entries.iter().collect();
        entries.sort_by_key(|(k, _)| key(k).unwrap_or(i64::MAX));
        for (_, v) in entries {
            if let Value::Object(inner) = v
                && let Some(Value::Str(name)) = field(inner, SCRIPT_NAME)
                && !name.is_empty()
                && !out.contains(name)
            {
                out.push(name.clone());
            }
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

    fn command(kind: i64, strings: Vec<(i64, &str)>, who: Option<i64>, f87: Option<f32>) -> Value {
        let mut fields = vec![
            f(COMMAND_KIND, Value::Enum(kind)),
            f(
                COMMAND_STRINGS,
                Value::Map(
                    strings
                        .into_iter()
                        .map(|(k, s)| (Value::Enum(k), Value::Str(s.into())))
                        .collect(),
                ),
            ),
        ];
        if let Some(who) = who {
            fields.push(f(
                COMMAND_INTS,
                Value::Map(vec![(Value::Enum(KEY_WHO), Value::Int(who))]),
            ));
        }
        if let Some(x) = f87 {
            fields.push(f(
                COMMAND_FLOATS,
                Value::Map(vec![(Value::Enum(87), Value::Float(x))]),
            ));
        }
        Value::Object(fields)
    }

    fn step(commands: Vec<Value>) -> Value {
        Value::Object(vec![f(COMMANDS, Value::List(commands))])
    }

    #[test]
    fn reads_who_plays_what_and_on_which_trigger() {
        let fields = vec![
            f(
                TRIGGERS,
                Value::Map(vec![
                    (Value::Int(0), Value::List(vec![Value::Int(2)])),
                    (Value::Int(12), Value::List(vec![Value::Int(3)])),
                ]),
            ),
            f(
                STEPS,
                Value::List(vec![
                    step(vec![
                        command(10, vec![], None, None),
                        command(5, vec![(11, "swing_one"), (12, "")], Some(1), Some(0.5)),
                    ]),
                    step(vec![command(6, vec![(21, "a_sound")], None, None)]),
                    step(vec![command(5, vec![(12, "hurtOverlay")], Some(0), None)]),
                ]),
            ),
        ];
        let s = read(&fields);
        assert_eq!(s.steps, 3);
        assert_eq!(s.actions.len(), 2);
        let swing = &s.actions[0];
        assert_eq!(
            (swing.action.as_str(), swing.overlay, swing.who, swing.step),
            ("swing_one", false, Who::Caster, 1)
        );
        assert_eq!(swing.trigger, None);
        assert_eq!(swing.float_87, Some(0.5));
        let hurt = s.target_actions().next().unwrap();
        assert_eq!(hurt.action, "hurtOverlay");
        assert!(hurt.overlay);
        assert_eq!(hurt.trigger, Some(12));
        assert_eq!(s.trigger_of(2), Some(0));
    }

    #[test]
    fn reads_play_fx_caster_and_target_roles() {
        let fx_cmd = Value::Object(vec![
            f(COMMAND_KIND, Value::Enum(PLAY_FX)),
            f(
                COMMAND_STRINGS,
                Value::Map(vec![(Value::Enum(KEY_FX), Value::Str("401".into()))]),
            ),
            f(
                COMMAND_INTS,
                Value::Map(vec![
                    (Value::Enum(KEY_FX_CASTER), Value::Int(4)),
                    (Value::Enum(KEY_FX_TARGET), Value::Int(3)),
                ]),
            ),
        ]);
        let s = read(&[f(STEPS, Value::List(vec![step(vec![fx_cmd])]))]);
        assert_eq!(s.effects.len(), 1);
        assert_eq!(s.effects[0].fx, "401");
        assert_eq!(s.effects[0].fx_caster, Some(Who::Target));
        assert_eq!(s.effects[0].fx_target, Some(Who::Caster));
    }

    #[test]
    fn lists_an_abilitys_scripts_once_in_key_order() {
        let script = |name: &str| Value::Object(vec![f(SCRIPT_NAME, Value::Str(name.into()))]);
        let fields = vec![f(
            ABILITY_SCRIPTS,
            Value::Map(vec![
                (Value::Int(2), script("epp.b")),
                (Value::Int(1), script("epp.a")),
                (Value::Int(3), script("epp.a")),
            ]),
        )];
        assert_eq!(ability_scripts(&fields), vec!["epp.a", "epp.b"]);
    }
}
