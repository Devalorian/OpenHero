//! The game's own abilities, read from the install: the `abl.*` objects and
//! the numbers their verified GOM fields hold.
//!
//! Nothing here is written from memory. An ability's identity is the id the
//! install gives it (its `abl.…` name, hashed as [`play::rotation::ability`]
//! hashes one), so a binding survives a patch and a renaming. Its numbers are
//! the fields checked against real abilities in `fmt_swtor::gom::known`:
//! cooldown, Force and action-point cost, maximum range, the animation it
//! plays, and its direct-damage actions.
//!
//! What this cannot say yet, because no field has been identified for it: an
//! ability's class and discipline, whether it is instant, cast or channelled,
//! and its tooltip text (`[verify]`, looked up by hand the way the numbers
//! were). The catalog carries only what the install verifies rather than
//! guessing the rest, and the umbrella groups `docs/DESIGN.md` §16 wants are
//! filled in once those fields are known.
//!
//! `tor ability <name>` reads one ability this way, so a real install can
//! check the whole chain before anything is built on it.

use crate::catalog::{PrototypeCatalog, PrototypeSource};
use fmt_swtor::gom::fields::Fields;
use fmt_swtor::gom::known::{self, Damage};
use play::AbilityId;

/// One ability, as the install gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ability {
    /// The id the install gives it: its `abl.…` name, hashed.
    pub id: AbilityId,
    /// The install's own name for it (`abl.…`), for lookups and reports.
    pub name: String,
    /// Cooldown, costs, range and animation, from the verified fields.
    pub numbers: known::Ability,
    /// Its direct-damage actions, in the order its rank holds them.
    pub damage: Vec<Damage>,
}

impl Ability {
    /// An ability from its record's name and decoded fields.
    pub fn from_record(name: &str, fields: &Fields) -> Ability {
        Ability {
            id: play::rotation::ability(name),
            name: name.to_string(),
            numbers: known::Ability::from_fields(fields),
            damage: known::damage_actions(&fields.fields),
        }
    }

    pub fn cooldown_ms(&self) -> Option<u32> {
        self.numbers
            .cooldown_seconds
            .map(|s| (s.max(0.0) * 1000.0).round() as u32)
    }

    /// What it spends, as the record names it: Force, or the class resource
    /// the game stores as action points (Focus for a Knight, Rage for a
    /// Warrior, and so on). `None` when it is free.
    pub fn cost(&self) -> Option<(&'static str, f32)> {
        match (self.numbers.force_cost, self.numbers.action_point_cost) {
            (Some(force), _) if force > 0.0 => Some(("Force", force)),
            (_, Some(points)) if points > 0.0 => Some(("action points", points)),
            _ => None,
        }
    }
}

/// Every ability read, in the order it was asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    pub abilities: Vec<Ability>,
}

impl Catalog {
    /// Reads each ability named, from whatever record source is given (the
    /// install or a test's own records). Names that could not be read are
    /// returned with what went wrong rather than skipped silently.
    pub fn read(
        source: &dyn PrototypeSource,
        names: &[String],
    ) -> (Catalog, Vec<(String, String)>) {
        let mut abilities = Vec::with_capacity(names.len());
        let mut unread = Vec::new();
        for name in names {
            match source.fields_by_name(name) {
                Ok(fields) => abilities.push(Ability::from_record(name, &fields)),
                Err(error) => unread.push((name.clone(), error)),
            }
        }
        (Catalog { abilities }, unread)
    }

    /// The ability an id names, when it was read.
    pub fn get(&self, id: AbilityId) -> Option<&Ability> {
        self.abilities.iter().find(|a| a.id == id)
    }

    /// The ability the install names `name` (`abl.…`).
    pub fn by_name(&self, name: &str) -> Option<&Ability> {
        self.abilities
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
    }
}

/// One ability from the install: its full `abl.…` name, a short name that
/// names only one ability, or its 16-hex-digit object id.
///
/// The catalog must have been built with
/// [`PrototypeCatalog::with_abilities`]: ability names are indexed only for
/// the reader that asks for them, so a run that never reads an ability never
/// pays for the ~131,000 of them.
pub fn find(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    spec: &str,
) -> Result<Ability, String> {
    if spec.len() == 16
        && let Ok(id) = u64::from_str_radix(spec, 16)
    {
        let (name, fields) = catalog.fields_and_name_by_id(install, id)?;
        return Ok(Ability::from_record(&name, &fields));
    }
    if spec.contains('.') {
        let fields = catalog.fields_by_name(install, spec)?;
        return Ok(Ability::from_record(spec, &fields));
    }
    let found: Vec<String> = catalog
        .names_ending_with(spec)
        .into_iter()
        .filter(|name| name.starts_with("abl."))
        .collect();
    match found.as_slice() {
        [] => Err(format!("no ability named {spec}")),
        [one] => {
            let fields = catalog.fields_by_name(install, one)?;
            Ok(Ability::from_record(one, &fields))
        }
        many => Err(format!(
            "{spec} names {} abilities: {}",
            many.len(),
            many.join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::fields::{Field, Value};
    use std::collections::HashMap;

    const COOLDOWN: u64 = 0x4000_0000_3d2e_41ff;
    const FORCE_COST: u64 = 0x4000_0000_3d2e_421c;
    const ACTION_COST: u64 = 0x4000_0000_3d2e_421e;
    const RANGE: u64 = 0x4000_0000_3d2e_4220;
    const ANIMATION: u64 = 0x4000_0000_3d2e_41fd;

    fn record(fields: Vec<(u64, Value)>) -> Fields {
        Fields {
            header_ids: vec![],
            class: 0,
            fields: fields
                .into_iter()
                .map(|(id, value)| Field { id, kind: 0, value })
                .collect(),
        }
    }

    fn fixture() -> HashMap<String, Fields> {
        HashMap::from([
            (
                "abl.knight.force_sweep".to_string(),
                record(vec![
                    (COOLDOWN, Value::Float(15.0)),
                    (ACTION_COST, Value::Float(3.0)),
                    (RANGE, Value::Float(0.5)),
                    (ANIMATION, Value::Str("sweep_2h".into())),
                ]),
            ),
            (
                "abl.consular.project".to_string(),
                record(vec![
                    (FORCE_COST, Value::Float(20.0)),
                    (RANGE, Value::Float(3.0)),
                    (ANIMATION, Value::Str("cast".into())),
                ]),
            ),
        ])
    }

    struct FixtureSource(HashMap<String, Fields>);

    impl PrototypeSource for FixtureSource {
        fn fields_by_name(&self, name: &str) -> Result<Fields, String> {
            self.0
                .get(name)
                .cloned()
                .ok_or_else(|| format!("no fixture {name}"))
        }

        fn fields_and_name_by_id(&self, id: u64) -> Result<(String, Fields), String> {
            Err(format!("no fixture id {id:#x}"))
        }
    }

    #[test]
    fn reads_an_abilitys_numbers() {
        let source = FixtureSource(fixture());
        let names = vec![
            "abl.knight.force_sweep".to_string(),
            "abl.consular.project".to_string(),
        ];
        let (catalog, unread) = Catalog::read(&source, &names);
        assert!(unread.is_empty());
        assert_eq!(catalog.abilities.len(), 2);

        let sweep = catalog.by_name("abl.knight.force_sweep").unwrap();
        assert_eq!(sweep.id, play::rotation::ability("abl.knight.force_sweep"));
        assert_eq!(sweep.cooldown_ms(), Some(15_000));
        assert_eq!(sweep.cost(), Some(("action points", 3.0)));
        assert_eq!(sweep.numbers.max_range_metres, Some(5.0));
        assert_eq!(sweep.numbers.animation.as_deref(), Some("sweep_2h"));
        assert!(sweep.damage.is_empty());

        let project = catalog
            .get(play::rotation::ability("abl.consular.project"))
            .unwrap();
        assert_eq!(project.cost(), Some(("Force", 20.0)));
        assert_eq!(project.cooldown_ms(), None);
    }

    #[test]
    fn an_unreadable_name_is_reported() {
        let source = FixtureSource(fixture());
        let (catalog, unread) = Catalog::read(&source, &["abl.missing".to_string()]);
        assert!(catalog.abilities.is_empty());
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].0, "abl.missing");
        assert!(unread[0].1.contains("no fixture"));
    }

    #[test]
    fn a_free_ability_costs_nothing() {
        let a = Ability::from_record("abl.knight.strike", &record(vec![]));
        assert_eq!(a.cost(), None);
        assert_eq!(a.cooldown_ms(), None);
        assert_eq!(a.damage.len(), 0);
    }
}
