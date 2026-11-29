//! The combat numbers the install's own tables hold, joined to the abilities
//! that use them.
//!
//! Two things here are read rather than written down: the per-level standard
//! damage and healing tables (`cbtStandardDamageInfo`, `cbtStandardHealingInfo`),
//! and the level an ability's standard-health share is read at, which is the
//! level the ability is trainable at — the second number of its `/22/7` name
//! suffix — and not the attacker's level.
//!
//! One thing is still a guess, and says so: which of a table's ten keys an
//! attacker uses. Nothing in the install names it yet, so it is a setting
//! (`Keys`, `data/combat/standard_keys.txt`) with a printed probe, the way
//! `swtor_prep` keeps every convention the files leave open.
//!
//! `tor combat <ability>` joins the two with a character sheet's bonus damage
//! (`swtor_prep::stats`) and prints the range `sim::resolve` would roll
//! between, so the whole chain is checked on a real install before the sim's
//! abilities are built from it.

use crate::abilities::Ability;
use crate::catalog::{PrototypeCatalog, PrototypeSource};
use fmt_swtor::gom::known::{self, StandardTable};
use std::path::Path;
use swtor_prep::combat::Centi;
use swtor_prep::stats::NpcRank;

/// Which of the two per-level tables a number comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Damage,
    Healing,
}

impl Kind {
    /// The install's own name for the table.
    pub fn object(self) -> &'static str {
        match self {
            Kind::Damage => known::STANDARD_DAMAGE,
            Kind::Healing => known::STANDARD_HEALING,
        }
    }
}

/// The install's standard damage and healing tables.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables {
    pub damage: StandardTable,
    pub healing: StandardTable,
}

/// One table, or nothing with the reason it was not read.
fn table(source: &dyn PrototypeSource, kind: Kind, problems: &mut Vec<String>) -> StandardTable {
    match source.fields_by_name(kind.object()) {
        Ok(fields) => StandardTable::from_fields(&fields),
        Err(error) => {
            problems.push(format!("{}: {error}", kind.object()));
            StandardTable::default()
        }
    }
}

impl Tables {
    /// Reads both tables from a record source (the install, or a test's own
    /// records). What could not be read is returned rather than skipped.
    pub fn read(source: &dyn PrototypeSource) -> (Tables, Vec<String>) {
        let mut problems = Vec::new();
        let damage = table(source, Kind::Damage, &mut problems);
        let healing = table(source, Kind::Healing, &mut problems);
        (Tables { damage, healing }, problems)
    }

    /// The amount for `key` at `level`, from one of the tables.
    pub fn at(&self, kind: Kind, key: i64, level: i64) -> Option<i64> {
        match kind {
            Kind::Damage => self.damage.at(key, level),
            Kind::Healing => self.healing.at(key, level),
        }
    }

    /// The keys either table holds, in order (both tables carry the same
    /// ones in the 32-bit client).
    pub fn keys(&self) -> Vec<i64> {
        let mut keys = self.damage.keys();
        for key in self.healing.keys() {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys.sort();
        keys
    }
}

/// Reads the tables from an install, through the names the catalog indexes.
pub fn read_tables(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
) -> (Tables, Vec<String>) {
    struct Source<'a> {
        install: &'a tor_vfs::Install,
        catalog: &'a PrototypeCatalog,
    }
    impl PrototypeSource for Source<'_> {
        fn fields_by_name(&self, name: &str) -> Result<fmt_swtor::gom::fields::Fields, String> {
            self.catalog.fields_by_name(self.install, name)
        }
        fn fields_and_name_by_id(
            &self,
            id: u64,
        ) -> Result<(String, fmt_swtor::gom::fields::Fields), String> {
            self.catalog.fields_and_name_by_id(self.install, id)
        }
    }
    Tables::read(&Source { install, catalog })
}

/// The level an ability's standard-health share is read at: the level the
/// ability is trainable at, the second number of its record name's `/22/7`
/// suffix (level 22, rank 7).
///
/// The published formula list is the source: the lookup table's "level is
/// the level the ability is trainable, not the level of the player", and an
/// ability from a skill tree, whose name carries no suffix, uses the
/// character's own level. `None` therefore means "the attacker's level".
pub fn ability_level(name: &str) -> Option<i64> {
    let mut parts = name.rsplit('/');
    let rank = parts.next()?;
    let level = parts.next()?;
    if rank.parse::<i64>().is_err() {
        return None;
    }
    level.parse::<i64>().ok().filter(|level| *level > 0)
}

/// Who is attacking, as the key rule sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attacker {
    Player,
    Rank(NpcRank),
}

/// Which standard-damage table key each kind of attacker uses.
///
/// Nothing in the install names it yet: the tables hold ten keys and no
/// record says whose they are. This is a `[verify]` setting in the spirit of
/// `swtor_prep`'s conventions. The defaults order the keys as the six ranks
/// run, weakest to boss, and put a player on the highest;
/// `data/combat/standard_keys.txt` overrides them without a rebuild, and
/// `tor combat` prints every key's amount, so one ability's tooltip settles
/// the guess by eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub player: i64,
    pub ranks: [i64; 6],
}

impl Default for Keys {
    fn default() -> Keys {
        Keys {
            player: 10,
            ranks: [2, 3, 4, 5, 6, 7],
        }
    }
}

impl Keys {
    /// The key an attacker's standard health is read from.
    pub fn key(&self, attacker: Attacker) -> i64 {
        match attacker {
            Attacker::Player => self.player,
            Attacker::Rank(rank) => self.ranks[rank as usize],
        }
    }

    /// Reads the setting's text: one `name key` line per attacker, `#` for
    /// comments. A name it does not know is an error, so a typo is caught;
    /// an attacker it leaves out keeps its default.
    pub fn parse(text: &str) -> Result<Keys, String> {
        let mut keys = Keys::default();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap_or_default().to_ascii_lowercase();
            let value = parts
                .next()
                .ok_or_else(|| format!("line {}: `{name}` has no key", index + 1))?;
            let key: i64 = value
                .parse()
                .map_err(|_| format!("line {}: `{value}` is not a table key", index + 1))?;
            match name.as_str() {
                "player" => keys.player = key,
                "weak" => keys.ranks[NpcRank::Weak as usize] = key,
                "standard" => keys.ranks[NpcRank::Standard as usize] = key,
                "strong" => keys.ranks[NpcRank::Strong as usize] = key,
                "elite" => keys.ranks[NpcRank::Elite as usize] = key,
                "champion" => keys.ranks[NpcRank::Champion as usize] = key,
                "boss" => keys.ranks[NpcRank::Boss as usize] = key,
                other => {
                    return Err(format!(
                        "line {}: `{other}` is not a kind of attacker",
                        index + 1
                    ));
                }
            }
        }
        Ok(keys)
    }

    /// Reads a keys file, saying which one failed rather than using the
    /// defaults silently.
    pub fn load(path: &Path) -> Result<Keys, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Keys::parse(&text),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }
}

/// An ability's numbers at one level, as the tables and a sheet give them:
/// the range before the attack roll, so `sim::resolve` decides what lands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Worked {
    /// The level the standard-health amount was read at.
    pub level: i64,
    pub key: i64,
    pub standard_health: i64,
    pub min: Centi,
    pub max: Centi,
}

impl Worked {
    /// One tick of an over-time effect that deals this much over `ticks`,
    /// as the game divides it.
    pub fn per_tick(&self, ticks: u32) -> (Centi, Centi) {
        (
            swtor_prep::combat::per_tick(self.min, ticks),
            swtor_prep::combat::per_tick(self.max, ticks),
        )
    }
}

/// The level a record's numbers are read at: its own trainable level, else
/// the attacker's, as the formula list says of skill-tree abilities.
fn read_level(a: &Ability, attacker_level: u8) -> i64 {
    ability_level(&a.name).unwrap_or(i64::from(attacker_level.max(1)))
}

/// An ability's numbers for one kind at an explicit key and level, not the
/// settings' choice: what `tor combat <ability>` prints key by key, so one
/// tooltip can say which key the game used.
pub fn worked(
    a: &Ability,
    tables: &Tables,
    kind: Kind,
    key: i64,
    level: i64,
    bonus: f32,
) -> Result<Worked, String> {
    let (action, object) = match kind {
        Kind::Damage => (a.damage.first(), known::STANDARD_DAMAGE),
        Kind::Healing => (a.heal.first(), known::STANDARD_HEALING),
    };
    let action = *action.ok_or_else(|| match kind {
        Kind::Damage => format!("{} has no direct-damage action", a.name),
        Kind::Healing => format!("{} has no healing action known yet", a.name),
    })?;
    let standard_health = tables
        .at(kind, key, level)
        .ok_or_else(|| format!("{} has no key {key} at level {level}", object))?
        as f32;
    let at = |roll: i32| -> Centi {
        match kind {
            Kind::Damage => sim::resolve::ability_damage(
                action.coefficient,
                action.standard_health_min,
                action.standard_health_max,
                action.amount_modifier,
                bonus,
                standard_health,
                roll,
            ),
            Kind::Healing => sim::resolve::ability_healing(
                action.coefficient,
                action.standard_health_min,
                action.standard_health_max,
                bonus,
                standard_health,
                roll,
            ),
        }
    };
    Ok(Worked {
        level,
        key,
        standard_health: standard_health as i64,
        min: at(0),
        max: at(1000),
    })
}

/// An ability's direct damage, before the attack roll.
pub fn damage(
    a: &Ability,
    tables: &Tables,
    keys: &Keys,
    attacker: Attacker,
    attacker_level: u8,
    bonus_damage: f32,
) -> Result<Worked, String> {
    worked(
        a,
        tables,
        Kind::Damage,
        keys.key(attacker),
        read_level(a, attacker_level),
        bonus_damage,
    )
}

/// An ability's healing, before the roll: the same table read, the healing
/// column and the healing formula (no amount modifier).
pub fn healing(
    a: &Ability,
    tables: &Tables,
    keys: &Keys,
    attacker: Attacker,
    attacker_level: u8,
    bonus_healing: f32,
) -> Result<Worked, String> {
    worked(
        a,
        tables,
        Kind::Healing,
        keys.key(attacker),
        read_level(a, attacker_level),
        bonus_healing,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::fields::{Field, Fields, Value};
    use std::collections::HashMap;

    fn levels(base: i64) -> Value {
        Value::Map(
            (1..=5)
                .map(|level| (Value::Int(level), Value::Int(base * level)))
                .collect(),
        )
    }

    fn table_fields(rows: &[(i64, i64)]) -> Fields {
        Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![Field {
                id: 1,
                kind: 8,
                value: Value::Map(
                    rows.iter()
                        .map(|(key, base)| (Value::Int(*key), levels(*base)))
                        .collect(),
                ),
            }],
        }
    }

    struct Fixture(HashMap<String, Fields>);

    impl PrototypeSource for Fixture {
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

    fn fixture() -> Fixture {
        Fixture(HashMap::from([
            (
                known::STANDARD_DAMAGE.to_string(),
                table_fields(&[(3, 100), (7, 200)]),
            ),
            (
                known::STANDARD_HEALING.to_string(),
                table_fields(&[(3, 150), (7, 300)]),
            ),
        ]))
    }

    fn action(kind: i64, coefficient: f32, min: f32, max: f32) -> Value {
        let params = Value::Map(vec![
            (
                Value::Int(known::PARAM_COEFFICIENT),
                Value::Float(coefficient),
            ),
            (
                Value::Int(known::PARAM_STANDARD_HEALTH_MIN),
                Value::Float(min),
            ),
            (
                Value::Int(known::PARAM_STANDARD_HEALTH_MAX),
                Value::Float(max),
            ),
        ]);
        Value::List(vec![Value::Object(vec![
            Field {
                id: known::ACTION_TYPE,
                kind: 0,
                value: Value::Enum(kind),
            },
            Field {
                id: known::FLOAT_PARAMS,
                kind: 0,
                value: params,
            },
        ])])
    }

    fn ability(name: &str, kind: i64) -> Ability {
        let fields = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![Field {
                id: known::EFFECTS,
                kind: 0,
                value: action(kind, 1.0, 0.1, 0.2),
            }],
        };
        Ability::from_record_with(name, &fields, &known::ActionKinds::default())
    }

    #[test]
    fn the_abilitys_trainable_level_is_read_from_its_name() {
        assert_eq!(ability_level("abl.knight.force_sweep/22/7"), Some(22));
        assert_eq!(ability_level("abl.knight.force_sweep/1/1"), Some(1));
        assert_eq!(ability_level("abl.knight.force_sweep"), None);
        assert_eq!(ability_level("abl.knight.variant/abc/7"), None);
        assert_eq!(ability_level("abl.knight.variant/22/abc"), None);
        assert_eq!(ability_level("abl.knight.variant/0/1"), None);
    }

    #[test]
    fn both_tables_are_read_with_their_keys() {
        let (tables, problems) = Tables::read(&fixture());
        assert!(problems.is_empty());
        assert_eq!(tables.keys(), vec![3, 7]);
        assert_eq!(tables.at(Kind::Damage, 3, 2), Some(200));
        assert_eq!(tables.at(Kind::Healing, 7, 5), Some(1_500));
        assert_eq!(tables.at(Kind::Damage, 9, 2), None);
    }

    #[test]
    fn a_missing_table_is_named_not_guessed() {
        let empty = Fixture(HashMap::new());
        let (tables, problems) = Tables::read(&empty);
        assert_eq!(problems.len(), 2);
        assert!(problems[0].contains(known::STANDARD_DAMAGE));
        assert!(tables.keys().is_empty());
    }

    #[test]
    fn the_key_setting_reads_and_refuses_typos() {
        let keys =
            Keys::parse("# a comment\nplayer 4\nboss 9\n\nweak 2   # beside a comment\n").unwrap();
        assert_eq!(keys.key(Attacker::Player), 4);
        assert_eq!(keys.key(Attacker::Rank(NpcRank::Boss)), 9);
        assert_eq!(keys.key(Attacker::Rank(NpcRank::Weak)), 2);
        assert_eq!(
            keys.key(Attacker::Rank(NpcRank::Elite)),
            Keys::default().key(Attacker::Rank(NpcRank::Elite)),
            "an attacker left out keeps its default"
        );
        assert!(Keys::parse("player").is_err());
        assert!(Keys::parse("player two").is_err());
        assert!(Keys::parse("wizzard 3").is_err());
        // Every rank is a distinct key in the default order.
        let default = Keys::default();
        let ranks: Vec<i64> = [
            NpcRank::Weak,
            NpcRank::Standard,
            NpcRank::Strong,
            NpcRank::Elite,
            NpcRank::Champion,
            NpcRank::Boss,
        ]
        .into_iter()
        .map(|rank| default.key(Attacker::Rank(rank)))
        .collect();
        assert_eq!(ranks, vec![2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn an_abilitys_number_comes_from_its_levels_row() {
        let (tables, _) = Tables::read(&fixture());
        let mut ranks = Keys::default().ranks;
        ranks[NpcRank::Strong as usize] = 3;
        let keys = Keys {
            ranks,
            ..Keys::default()
        };
        // Trainable at level 2, so level 2's amount: 100 x 2.
        let a = ability("abl.fixture.hit/2/1", known::ACTION_DAMAGE);
        let w = damage(&a, &tables, &keys, Attacker::Rank(NpcRank::Strong), 50, 0.0).unwrap();
        assert_eq!(w.level, 2);
        assert_eq!(w.key, 3);
        assert_eq!(w.standard_health, 200);
        assert_eq!(w.min, 2_000, "0.1 of 200, in hundredths");
        assert_eq!(w.max, 4_000, "0.2 of 200");
        assert_eq!(w.per_tick(2), (1_000, 2_000));
        // With bonus damage, the coefficient multiplies it in.
        let with_bonus = damage(
            &a,
            &tables,
            &keys,
            Attacker::Rank(NpcRank::Strong),
            50,
            100.0,
        )
        .unwrap();
        assert_eq!(with_bonus.min, 12_000, "100 x 1.0 + 0.1 of 200");
        // No suffix: the attacker's own level, as a skill-tree ability.
        let untrained = ability("abl.fixture.skill", known::ACTION_DAMAGE);
        let w = damage(
            &untrained,
            &tables,
            &keys,
            Attacker::Rank(NpcRank::Strong),
            4,
            0.0,
        )
        .unwrap();
        assert_eq!(w.level, 4);
        assert_eq!(w.standard_health, 400);
    }

    #[test]
    fn a_missing_action_or_a_missing_row_is_an_error() {
        let (tables, _) = Tables::read(&fixture());
        let keys = Keys::default();
        let nothing = ability("abl.fixture.plain/2/1", 5);
        assert!(damage(&nothing, &tables, &keys, Attacker::Player, 50, 0.0).is_err());
        assert!(healing(&nothing, &tables, &keys, Attacker::Player, 50, 0.0).is_err());
        // A key the table lacks says so rather than reading key 0.
        let a = ability("abl.fixture.hit/2/1", known::ACTION_DAMAGE);
        let keys = Keys {
            player: 11,
            ..Keys::default()
        };
        let error = damage(&a, &tables, &keys, Attacker::Player, 50, 0.0).unwrap_err();
        assert!(error.contains("key 11"), "{error}");
    }
}
