//! Field ids whose meaning has been worked out, with our own names.
//!
//! How each was found: an ability's tooltip facts (cooldown, cost, range)
//! looked up by hand on Jedipedia's database for four Jedi abilities, whose
//! Global IDs equal the object ids decoded here, then matched to the
//! decoded fields holding exactly those numbers, and checked across all
//! 131,061 abilities in the 32-bit client for consistent types and
//! plausible values. Nothing from Jedipedia is copied; only which field
//! holds which kind of number.

use super::fields::{Field, Fields, Value};

/// (field id, our name, what it holds)
pub const ABILITY_FIELDS: &[(u64, &str, &str)] = &[
    (0x4000_0000_3d2e_41ff, "cooldown", "seconds (float)"),
    (0x4000_0000_3d2e_421c, "force_cost", "Force points (float)"),
    (
        0x4000_0000_3d2e_421e,
        "action_point_cost",
        "Focus / Rage points (float)",
    ),
    (
        0x4000_0000_3d2e_4220,
        "max_range",
        "in units of 10 metres (float): 0.4 is 4 m, 3.0 is 30 m",
    ),
    (
        0x4000_0000_3d2e_41fd,
        "animation",
        "the animation it plays (string)",
    ),
    (
        0x4000_0000_968a_dca4,
        "effect_visual",
        "its visual effect object, `epp.*` (string)",
    ),
    (
        0x4000_0009_ae2f_555c,
        "self",
        "the ability's own id (reference)",
    ),
    (
        0x4000_0000_2efd_c39f,
        "rank",
        "matches the second number of a variant's name suffix (`/22/7`)",
    ),
];

/// A field's name, if known.
pub fn name(id: u64) -> Option<&'static str> {
    ABILITY_FIELDS
        .iter()
        .find(|(i, _, _)| *i == id)
        .map(|(_, n, _)| *n)
}

/// An ability's combat numbers, from its decoded fields. Missing means the
/// ability doesn't have one (no cooldown, free, no range limit).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ability {
    pub cooldown_seconds: Option<f32>,
    pub force_cost: Option<f32>,
    pub action_point_cost: Option<f32>,
    pub max_range_metres: Option<f32>,
    pub animation: Option<String>,
}

impl Ability {
    pub fn from_fields(f: &Fields) -> Self {
        let mut a = Ability::default();
        for field in &f.fields {
            match (name(field.id), &field.value) {
                (Some("cooldown"), Value::Float(v)) => a.cooldown_seconds = Some(*v),
                (Some("force_cost"), Value::Float(v)) => a.force_cost = Some(*v),
                (Some("action_point_cost"), Value::Float(v)) => a.action_point_cost = Some(*v),
                (Some("max_range"), Value::Float(v)) => a.max_range_metres = Some(*v * 10.0),
                (Some("animation"), Value::Str(s)) => a.animation = Some(s.clone()),
                _ => {}
            }
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gom::fields::Field;

    fn f(id: u64, value: Value) -> Field {
        Field { id, kind: 4, value }
    }

    #[test]
    fn reads_an_abilitys_numbers() {
        let fields = Fields {
            header_ids: vec![],
            class: 64,
            fields: vec![
                f(0x4000_0000_3d2e_41ff, Value::Float(12.0)),
                f(0x4000_0000_3d2e_421c, Value::Float(20.0)),
                f(0x4000_0000_3d2e_4220, Value::Float(0.5)),
                f(0x4000_0000_3d2e_41fd, Value::Str("swing".into())),
                f(0x4000_0000_0000_0001, Value::Int(9)),
            ],
        };
        let a = Ability::from_fields(&fields);
        assert_eq!(a.cooldown_seconds, Some(12.0));
        assert_eq!(a.force_cost, Some(20.0));
        assert_eq!(a.action_point_cost, None);
        assert_eq!(a.max_range_metres, Some(5.0));
        assert_eq!(a.animation.as_deref(), Some("swing"));
    }
}

// --- Effects: what an ability does -------------------------------------
//
// An ability's rank objects (`abl.<...>/<level>/<rank>`) hold its effects
// as a small program: a list of effects (`EFFECTS`), each with lists of
// actions (`ACTIONS`). An action has a type (`ACTION_TYPE`) and three
// parameter maps, keyed by small numbers: strings, integers and floats.
// Conditions (named, such as `InRange`) choose which actions run.
//
// Found on Blade Storm: Jedipedia's page lists its damage effect's
// parameters (two branches); each number is exactly one float parameter of
// one action of type 91 here, in both branches.

pub const EFFECTS: u64 = 0x4000_0004_e251_d1b2;
pub const ACTIONS: u64 = 0x4000_0004_e251_d1bb;
pub const ACTION_TYPE: u64 = 0x4000_0004_e251_d1cc;
pub const STRING_PARAMS: u64 = 0x4000_0004_e251_d1d4;
pub const INT_PARAMS: u64 = 0x4000_0004_e251_d1d5;
pub const FLOAT_PARAMS: u64 = 0x4000_0004_e251_d1d6;

/// Action types.
pub const ACTION_DAMAGE: i64 = 91;

/// Float parameters of a damage action.
pub const PARAM_COEFFICIENT: i64 = 136;
pub const PARAM_STANDARD_HEALTH_MAX: i64 = 20;
pub const PARAM_STANDARD_HEALTH_MIN: i64 = 21;
pub const PARAM_AMOUNT_MODIFIER: i64 = 46;

/// One direct-damage action's numbers, as SWTOR's damage formula takes
/// them (see `sim::resolve::ability_damage`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Damage {
    /// Scales the attacker's bonus damage.
    pub coefficient: f32,
    /// The share of "standard health" (a per-level table) dealt, min and max.
    pub standard_health_min: f32,
    pub standard_health_max: f32,
    /// Added to 1 and multiplied in.
    pub amount_modifier: f32,
}

fn field(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn float_param(params: &[(Value, Value)], key: i64) -> Option<f32> {
    params.iter().find_map(|(k, v)| match (k, v) {
        (Value::Int(k) | Value::Enum(k), Value::Float(x)) if *k == key => Some(*x),
        _ => None,
    })
}

/// Every direct-damage action in a decoded object (an ability's rank), in
/// order, whichever condition branch it is on.
pub fn damage_actions(fields: &[Field]) -> Vec<Damage> {
    let mut out = vec![];
    collect(fields, &mut out);
    out
}

fn collect(fields: &[Field], out: &mut Vec<Damage>) {
    if let Some(Value::Enum(t) | Value::Int(t)) = field(fields, ACTION_TYPE)
        && *t == ACTION_DAMAGE
    {
        let params = match field(fields, FLOAT_PARAMS) {
            Some(Value::Map(m)) => m.as_slice(),
            _ => &[],
        };
        out.push(Damage {
            coefficient: float_param(params, PARAM_COEFFICIENT).unwrap_or(0.0),
            standard_health_min: float_param(params, PARAM_STANDARD_HEALTH_MIN).unwrap_or(0.0),
            standard_health_max: float_param(params, PARAM_STANDARD_HEALTH_MAX).unwrap_or(0.0),
            amount_modifier: float_param(params, PARAM_AMOUNT_MODIFIER).unwrap_or(0.0),
        });
    }
    for f in fields {
        walk(&f.value, out);
    }
}

fn walk(v: &Value, out: &mut Vec<Damage>) {
    match v {
        Value::Object(inner) => collect(inner, out),
        Value::List(items) => items.iter().for_each(|x| walk(x, out)),
        Value::Map(entries) => entries.iter().for_each(|(_, x)| walk(x, out)),
        _ => {}
    }
}

#[cfg(test)]
mod effect_tests {
    use super::*;

    fn fl(id: u64, v: Value) -> Field {
        Field {
            id,
            kind: 0,
            value: v,
        }
    }

    #[test]
    fn finds_damage_actions_in_every_branch() {
        let action = |c: f32, min: f32, max: f32, m: f32| {
            Value::Object(vec![
                fl(ACTION_TYPE, Value::Enum(ACTION_DAMAGE)),
                fl(
                    FLOAT_PARAMS,
                    Value::Map(vec![
                        (Value::Int(PARAM_STANDARD_HEALTH_MAX), Value::Float(max)),
                        (Value::Int(PARAM_STANDARD_HEALTH_MIN), Value::Float(min)),
                        (Value::Int(PARAM_AMOUNT_MODIFIER), Value::Float(m)),
                        (Value::Int(PARAM_COEFFICIENT), Value::Float(c)),
                    ]),
                ),
            ])
        };
        let other = Value::Object(vec![fl(ACTION_TYPE, Value::Enum(5))]);
        let rank = vec![fl(
            EFFECTS,
            Value::List(vec![
                Value::Object(vec![fl(ACTIONS, Value::List(vec![other]))]),
                Value::Object(vec![fl(
                    ACTIONS,
                    Value::List(vec![action(1.5, 0.1, 0.2, 0.05)]),
                )]),
                Value::Object(vec![fl(
                    ACTIONS,
                    Value::List(vec![action(1.0, 0.08, 0.12, 0.0)]),
                )]),
            ]),
        )];
        let d = damage_actions(&rank);
        assert_eq!(d.len(), 2);
        assert_eq!(
            d[0],
            Damage {
                coefficient: 1.5,
                standard_health_min: 0.1,
                standard_health_max: 0.2,
                amount_modifier: 0.05
            }
        );
        assert_eq!(d[1].coefficient, 1.0);
    }
}

// --- Per-level tables --------------------------------------------------
//
// Undotted objects hold the game's tables. `cbtStandardDamageInfo` and
// `cbtStandardHealingInfo` each hold one field: a map from a small key (2
// to 11 in the 32-bit client; meaning not yet known, perhaps an NPC rank or
// tier [verify]) to a map from level to a whole number, rising with level.
// These are the "standard" amounts an ability's standard-health share
// multiplies (`Damage`). Other tables: `cbtArmorPerLevel`,
// `cbtShieldPerLevel`, `cbtWeaponPerLevelPrototype`, `cbtStandardRatingInfo`.

pub const STANDARD_DAMAGE: &str = "cbtStandardDamageInfo";
pub const STANDARD_HEALING: &str = "cbtStandardHealingInfo";

/// A standard table: per key, level -> amount.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StandardTable {
    pub by_key: Vec<(i64, Vec<(i64, i64)>)>,
}

impl StandardTable {
    pub fn from_fields(f: &Fields) -> Self {
        let mut by_key = vec![];
        for field in &f.fields {
            let Value::Map(outer) = &field.value else {
                continue;
            };
            for (k, v) in outer {
                let (Value::Int(k) | Value::Enum(k)) = k else {
                    continue;
                };
                let Value::Map(levels) = v else { continue };
                let mut rows: Vec<(i64, i64)> = levels
                    .iter()
                    .filter_map(|(l, x)| match (l, x) {
                        (Value::Int(l) | Value::Enum(l), Value::Int(x)) => Some((*l, *x)),
                        _ => None,
                    })
                    .collect();
                rows.sort();
                by_key.push((*k, rows));
            }
        }
        by_key.sort_by_key(|(k, _)| *k);
        StandardTable { by_key }
    }

    /// The amount for `key` at `level`, if the table has it.
    pub fn get(&self, key: i64, level: i64) -> Option<i64> {
        let rows = &self.by_key.iter().find(|(k, _)| *k == key)?.1;
        rows.iter().find(|(l, _)| *l == level).map(|(_, x)| *x)
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn reads_a_standard_table() {
        let levels = |base: i64| {
            Value::Map(
                (1..=3)
                    .map(|l| (Value::Int(l), Value::Int(base * l)))
                    .collect(),
            )
        };
        let f = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![Field {
                id: 1,
                kind: 8,
                value: Value::Map(vec![
                    (Value::Int(3), levels(100)),
                    (Value::Int(2), levels(10)),
                ]),
            }],
        };
        let t = StandardTable::from_fields(&f);
        assert_eq!(t.by_key.len(), 2);
        assert_eq!(t.get(2, 3), Some(30));
        assert_eq!(t.get(3, 1), Some(100));
        assert_eq!(t.get(9, 1), None);
    }
}
