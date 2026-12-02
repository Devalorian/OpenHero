//! The abilities a character fights with, read from the install's ability
//! packages.
//!
//! A player class's abilities are in its base package, `apc.<class>.base`
//! (`apc.jedi_knight.base`, `apc.trooper.base`). An NPC's are in the `apn.…`
//! package its class package names: the `npc.…` record names a
//! `class.npc.…` package (`npcClassPackage`), and that names the `apn.…`
//! package (`chrAbilityPackage`). Some NPC records name an `apn.…` package
//! themselves, and that one is used first.
//!
//! Every package keeps its abilities in one map (`ablPackageAbilitiesList`).
//! Each key is an ability record's id, and each value holds the numbers this
//! module reads. Their names come from swtor-dx12-emu's generated field
//! table (`GomFields.kt`) and its NPC rotation (`CachedPopulation.kt`):
//! - `ablAbilityDataRequiredLevel` (`0x4000_0002_eeb6_a65c`): the level the
//!   ability is learned at;
//! - `ablAbilityDataPriority` (`0x4000_000a_71b3_36b1`): an NPC tries its
//!   abilities highest priority first;
//! - `ablAbilityDataAIChanceToUse` (`0x4000_0002_eeb6_a65f`): the percentage
//!   chance an NPC uses the ability when it could. A missing chance is 100.

use crate::abilities::Ability;
use crate::catalog::PrototypeSource;
use fmt_swtor::gom::fields::{Fields, Value};
use fmt_swtor::gom::known;

/// `ablAbilityDataRequiredLevel`: the level an ability is learned at.
pub const ENTRY_LEVEL: u64 = 0x4000_0002_eeb6_a65c;
/// `ablAbilityDataPriority`: an NPC's order of preference, highest first.
pub const ENTRY_PRIORITY: u64 = 0x4000_000a_71b3_36b1;
/// `ablAbilityDataAIChanceToUse`: an NPC's chance to use it, in percent.
pub const ENTRY_CHANCE: u64 = 0x4000_0002_eeb6_a65f;

/// One ability a package lists.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The ability record's object id.
    pub id: u64,
    /// The level it is learned at, when the package says.
    pub level: Option<i64>,
    /// An NPC's priority for it, highest first (missing is 0).
    pub priority: Option<i64>,
    /// An NPC's chance to use it when it could, in percent (missing is 100).
    pub chance: Option<i64>,
}

impl Entry {
    /// The chance an NPC uses it, in percent: 100 when the package leaves it
    /// out or gives a number outside 1 to 100.
    pub fn chance_percent(&self) -> u32 {
        match self.chance {
            Some(c) if (1..100).contains(&c) => c as u32,
            _ => 100,
        }
    }
}

/// The entries of one package's ability map, in the order the map holds them.
pub fn entries(package: &Fields) -> Vec<Entry> {
    let Some(Value::Map(map)) = package
        .fields
        .iter()
        .find(|f| f.id == known::ABL_PACKAGE_ABILITIES_LIST)
        .map(|f| &f.value)
    else {
        return vec![];
    };
    map.iter()
        .filter_map(|(key, value)| {
            let id = match key {
                Value::Ref(id) | Value::Ref2(id) => *id,
                _ => return None,
            };
            let number = |wanted: u64| match value {
                Value::Object(fields) => {
                    fields
                        .iter()
                        .find(|f| f.id == wanted)
                        .and_then(|f| match f.value {
                            Value::Int(v) | Value::Enum(v) => Some(v),
                            _ => None,
                        })
                }
                _ => None,
            };
            Some(Entry {
                id,
                level: number(ENTRY_LEVEL),
                priority: number(ENTRY_PRIORITY),
                chance: number(ENTRY_CHANCE),
            })
        })
        .collect()
}

/// A package's abilities, read with their effects, and the level and
/// priority the package gives each. An entry whose record cannot be read is
/// returned in the second list with the reason.
pub fn read_package(
    source: &dyn PrototypeSource,
    package: &Fields,
) -> (Vec<(Ability, Entry)>, Vec<(u64, String)>) {
    let mut read = vec![];
    let mut unread = vec![];
    for entry in entries(package) {
        match source.fields_and_name_by_id(entry.id) {
            Ok((name, fields)) if name.starts_with("abl.") => {
                let ability = Ability::from_record(&name, &fields).with_effects(source);
                read.push((ability, entry));
            }
            Ok((name, _)) => unread.push((entry.id, format!("{name} is not an ability"))),
            Err(error) => unread.push((entry.id, error)),
        }
    }
    (read, unread)
}

/// The base package of a player class, such as `apc.jedi_knight.base`.
pub fn class_package_name(class: &str) -> String {
    format!("apc.{class}.base")
}

/// The ability package an NPC record fights with: its own `apn.…` package
/// when it names one, else the one its class package names.
pub fn npc_package(source: &dyn PrototypeSource, npc: &Fields) -> Result<(String, Fields), String> {
    let record = known::Npc::from_fields(npc);
    if let Some(id) = record.ability_package {
        return source.fields_and_name_by_id(id);
    }
    let class = record
        .class_package
        .ok_or("the record names no class package and no ability package")?;
    let (class_name, class_fields) = source.fields_and_name_by_id(class)?;
    let package = known::Npc::from_fields(&class_fields)
        .ability_package
        .ok_or_else(|| format!("{class_name} names no ability package"))?;
    source.fields_and_name_by_id(package)
}

/// Whether an ability belongs on a fighting bar: it strikes an enemy (target
/// rule 2) or an area, and it has a damage action. Passives, weapon
/// proficiencies, buffs and heals are left out, because the sim does not
/// play them yet.
pub fn strikes(ability: &Ability) -> bool {
    let at_enemy = matches!(ability.numbers.target_rule, Some(2) | Some(9) | Some(21))
        || !ability.meta.areas.is_empty();
    at_enemy && !ability.damage.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::gom::fields::Field;

    fn entry(level: i64, chance: i64) -> Value {
        Value::Object(vec![
            Field {
                id: ENTRY_LEVEL,
                kind: 0,
                value: Value::Int(level),
            },
            Field {
                id: ENTRY_CHANCE,
                kind: 0,
                value: Value::Int(chance),
            },
            Field {
                id: ENTRY_PRIORITY,
                kind: 0,
                value: Value::Int(7),
            },
        ])
    }

    #[test]
    fn a_package_lists_each_ability_with_its_level_priority_and_chance() {
        let package = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![Field {
                id: known::ABL_PACKAGE_ABILITIES_LIST,
                kind: 8,
                value: Value::Map(vec![
                    (Value::Ref(0xe000_0001), entry(8, -1)),
                    (Value::Ref(0xe000_0002), entry(1, 150)),
                    (Value::Int(7), entry(1, 1)),
                ]),
            }],
        };
        assert_eq!(
            entries(&package),
            vec![
                Entry {
                    id: 0xe000_0001,
                    level: Some(8),
                    priority: Some(7),
                    chance: Some(-1)
                },
                Entry {
                    id: 0xe000_0002,
                    level: Some(1),
                    priority: Some(7),
                    chance: Some(150)
                },
            ]
        );
    }

    #[test]
    fn the_class_package_is_named_after_the_class() {
        assert_eq!(class_package_name("trooper"), "apc.trooper.base");
    }
}
