//! Field ids whose meaning has been worked out, with our own names.
//!
//! How each was found: an ability's tooltip facts (cooldown, cost, range)
//! looked up by hand on Jedipedia's database for four Jedi abilities, whose
//! Global IDs equal the object ids decoded here, then matched to the
//! decoded fields holding exactly those numbers, and checked across all
//! 131,061 abilities in the 32-bit client for consistent types and
//! plausible values. Nothing from Jedipedia is copied; only which field
//! holds which kind of number.

use super::fields::{Fields, Value};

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
