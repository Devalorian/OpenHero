//! The ability catalog and the motion vocabulary: text data in
//! `data/abilities/`, read here, used by the sim and the viewer.
//!
//! - **`catalog.txt`** names every ability in the game: which class and
//!   discipline has it, whether it is instant, cast, channel or passive, which
//!   resource pool it touches, and an umbrella `group` (DESIGN §16) so the
//!   action and KOTOR styles can offer one button for abilities that do the
//!   same thing for the player.
//! - **`motions.txt`** names the body motions abilities share (an overhead
//!   chop is one motion played by a dozen abilities), each with the clip slot
//!   a player's own install fills in, since clip names differ between patches.
//!
//! Numbers are deliberately absent: cooldowns, costs, ranges and damage are in
//! the game's files and are read from the player's install (`fmt_swtor::gom`).
//! The prose version of both files is `docs/ABILITIES.md`.
//!
//! Keys are ours (`knight.guardian.sundering_strike`), never the game's `abl.*`
//! names, which patches renumber; the game's name is looked up by display name
//! when an ability is bound.

use crate::AbilityId;

/// How an ability runs once started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    Instant,
    Cast,
    Channel,
    Passive,
}

/// The class resource an ability touches. Amounts come from the game's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pool {
    Focus,
    Rage,
    Force,
    Energy,
    EnergyCells,
    Heat,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Ours, stable: `class.advanced-class[.discipline].ability`.
    pub key: String,
    pub republic: String,
    pub imperial: String,
    pub class: String,
    /// `-` for the shared class kit.
    pub advanced_class: String,
    /// `-` unless the ability belongs to one discipline.
    pub discipline: String,
    pub activation: Activation,
    pub pool: Pool,
    /// The umbrella a consolidated bar would offer it under.
    pub group: String,
    pub effect: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motion {
    /// `motion.melee.chop` and the like.
    pub id: String,
    pub about: String,
    /// Examples, not the full membership.
    pub examples: Vec<String>,
    /// Bound from the player's install; never shipped.
    pub clip: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Motions {
    pub motions: Vec<Motion>,
}

impl Catalog {
    pub fn parse(text: &str) -> Result<Catalog, ParseError> {
        let mut entries = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: &str| ParseError {
                line: n + 1,
                message: m.to_string(),
            };
            let f: Vec<&str> = line.split('|').map(str::trim).collect();
            if f.len() != 10 {
                return Err(err("expected 10 fields, `|` separated"));
            }
            let activation = match f[6] {
                "instant" => Activation::Instant,
                "cast" => Activation::Cast,
                "channel" => Activation::Channel,
                "passive" => Activation::Passive,
                other => return Err(err(&format!("unknown activation `{other}`"))),
            };
            let pool = match f[7] {
                "focus" => Pool::Focus,
                "rage" => Pool::Rage,
                "force" => Pool::Force,
                "energy" => Pool::Energy,
                "energy_cells" => Pool::EnergyCells,
                "heat" => Pool::Heat,
                "none" => Pool::None,
                other => return Err(err(&format!("unknown pool `{other}`"))),
            };
            if f[0].is_empty() || f[1].is_empty() || f[8].is_empty() {
                return Err(err("key, name and group are required"));
            }
            entries.push(Entry {
                key: f[0].to_string(),
                republic: f[1].to_string(),
                imperial: f[2].to_string(),
                class: f[3].to_string(),
                advanced_class: f[4].to_string(),
                discipline: f[5].to_string(),
                activation,
                pool,
                group: f[8].to_string(),
                effect: f[9].to_string(),
            });
        }
        Ok(Catalog { entries })
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    /// The entry known by either faction's display name.
    pub fn by_name(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| {
            e.republic.eq_ignore_ascii_case(name) || e.imperial.eq_ignore_ascii_case(name)
        })
    }

    /// Every ability a consolidated bar would offer under one button.
    pub fn group(&self, group: &str) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.group == group)
    }

    /// Everything one advanced class can use, kit and disciplines together.
    pub fn of_class<'a>(
        &'a self,
        class: &'a str,
        advanced_class: &'a str,
    ) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(move |e| {
            e.class == class && (e.advanced_class == "-" || e.advanced_class == advanced_class)
        })
    }

    /// The ability an id names, when it was minted by [`Entry::id`].
    pub fn by_id(&self, id: AbilityId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id() == id)
    }
}

impl Entry {
    /// A stable id for this catalog entry, hashed the way the rotation hashes
    /// names, so a bar can hold a catalog ability before the game's own
    /// `abl.*` name for it has been resolved. Not the game's id: use the GOM
    /// name once the ability is bound to real data.
    pub fn id(&self) -> AbilityId {
        crate::rotation::ability(&self.key)
    }
}

impl Motions {
    pub fn parse(text: &str) -> Result<Motions, ParseError> {
        let mut motions = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: &str| ParseError {
                line: n + 1,
                message: m.to_string(),
            };
            let f: Vec<&str> = line.split('|').map(str::trim).collect();
            if f.len() != 4 {
                return Err(err("expected 4 fields, `|` separated"));
            }
            if !f[0].starts_with("motion.") {
                return Err(err("a motion id starts with `motion.`"));
            }
            motions.push(Motion {
                id: f[0].to_string(),
                about: f[1].to_string(),
                examples: f[2]
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect(),
                clip: (f[3] != "-").then(|| f[3].to_string()),
            });
        }
        Ok(Motions { motions })
    }

    pub fn get(&self, id: &str) -> Option<&Motion> {
        self.motions.iter().find(|m| m.id == id)
    }

    /// The clip a motion plays, once the player's install has bound one.
    pub fn clip(&self, id: &str) -> Option<&str> {
        self.get(id).and_then(|m| m.clip.as_deref())
    }

    /// The motion an ability name belongs under, by the examples given.
    pub fn of_ability(&self, name: &str) -> Option<&Motion> {
        self.motions
            .iter()
            .find(|m| m.examples.iter().any(|e| e.eq_ignore_ascii_case(name)))
    }
}

/// The shipped catalog and motion list, for the viewer and tests.
pub const CATALOG_TEXT: &str = include_str!("../../../data/abilities/catalog.txt");
pub const MOTIONS_TEXT: &str = include_str!("../../../data/abilities/motions.txt");

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ONE: &str = "# comment\n\
knight.guardian.sundering_strike | Sundering Strike | Sundering Assault | knight | guardian | - | instant | focus | attack.single | Builds 5 Focus and sunders the target.\n\
warrior.base.shii_cho_form | Shii-Cho Form | Shii-Cho Form | warrior | - | - | passive | rage | passive | +3% damage dealt.\n";

    #[test]
    fn reads_an_entry() {
        let c = Catalog::parse(ONE).unwrap();
        assert_eq!(c.entries.len(), 2);
        let e = c.get("knight.guardian.sundering_strike").unwrap();
        assert_eq!(e.republic, "Sundering Strike");
        assert_eq!(e.imperial, "Sundering Assault");
        assert_eq!(e.activation, Activation::Instant);
        assert_eq!(e.pool, Pool::Focus);
        assert_eq!(c.entries[1].activation, Activation::Passive);
        assert_eq!(c.by_name("sundering assault").unwrap().key, e.key);
    }

    #[test]
    fn a_bad_line_names_itself() {
        let e = Catalog::parse("a | b | c").unwrap_err();
        assert_eq!(e.line, 1);
        assert!(e.message.contains("10 fields"));
        let e = Catalog::parse("k | r | i | knight | guardian | - | sometimes | focus | g | e")
            .unwrap_err();
        assert!(e.message.contains("activation"));
        let e = Catalog::parse("\n\nk | r | i | knight | guardian | - | instant | mana | g | e")
            .unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("pool"));
    }

    #[test]
    fn groups_and_classes_read() {
        let c = Catalog::parse(ONE).unwrap();
        assert_eq!(c.group("attack.single").count(), 1);
        assert_eq!(c.of_class("knight", "guardian").count(), 1);
        assert_eq!(c.of_class("knight", "sentinel").count(), 0);
        assert!(c.by_name("nothing").is_none());
    }

    #[test]
    fn motion_fields_read() {
        let m = Motions::parse(
            "motion.melee.chop | One heavy cut | Slash, Overhead Slash | -\n\
             motion.none | Nothing | Dual Wield | -\n",
        )
        .unwrap();
        assert_eq!(m.motions.len(), 2);
        assert_eq!(m.get("motion.melee.chop").unwrap().examples.len(), 2);
        assert_eq!(m.clip("motion.melee.chop"), None);
        assert_eq!(
            m.of_ability("overhead slash").unwrap().id,
            "motion.melee.chop"
        );
        assert!(
            Motions::parse("melee.chop | x | y | -")
                .unwrap_err()
                .message
                .contains("motion.")
        );
    }

    #[test]
    fn the_shipped_catalog_holds_together() {
        let c = Catalog::parse(CATALOG_TEXT).unwrap();
        assert!(c.entries.len() > 500, "only {} entries", c.entries.len());
        let mut keys = HashSet::new();
        for e in &c.entries {
            assert!(keys.insert(e.key.clone()), "duplicate key {}", e.key);
            assert!(!e.group.is_empty());
            assert!(!e.effect.is_empty());
            assert!(
                [
                    "knight",
                    "warrior",
                    "consular",
                    "inquisitor",
                    "trooper",
                    "bounty_hunter",
                    "smuggler",
                    "imperial_agent"
                ]
                .contains(&e.class.as_str()),
                "odd class {} on {}",
                e.class,
                e.key
            );
        }
        // The kinds of thing a consolidated bar needs are all present.
        for g in [
            "attack.single",
            "attack.aoe",
            "attack.dot",
            "attack.execute",
            "interrupt",
            "control",
            "defense",
            "heal.single",
            "cleanse",
            "mobility",
            "stealth",
            "taunt.single",
        ] {
            assert!(c.group(g).count() > 0, "no abilities in group {g}");
        }
        // Both factions' names are on every mirrored ability.
        assert_eq!(
            c.get("knight.guardian.sundering_strike").unwrap().imperial,
            "Sundering Assault"
        );
        assert_eq!(c.by_name("Resurgence").unwrap().republic, "Resurgence");
        // The two Imperial kits are in the file, not only in the prose.
        assert!(c.get("warrior.base.awe").is_some());
        assert!(c.get("inquisitor.base.overload").is_some());
        // Stable local ids do not collide across the catalog.
        let mut ids = HashSet::new();
        for e in &c.entries {
            assert!(ids.insert(e.id()), "id collision at {}", e.key);
        }
        assert_eq!(c.by_id(c.entries[0].id()).unwrap().key, c.entries[0].key);
    }

    #[test]
    fn the_shipped_motions_hold_together() {
        let m = Motions::parse(MOTIONS_TEXT).unwrap();
        assert!(m.motions.len() >= 30, "only {} motions", m.motions.len());
        let mut ids = HashSet::new();
        for x in &m.motions {
            assert!(ids.insert(x.id.clone()), "duplicate motion {}", x.id);
            assert!(!x.about.is_empty(), "{} has no description", x.id);
            assert!(!x.examples.is_empty(), "{} has no examples", x.id);
            assert!(
                x.clip.is_none(),
                "{} ships a clip; clips come from the install",
                x.id
            );
        }
        assert!(m.get("motion.none").is_some());
        assert!(m.of_ability("Force Lightning").is_some());
    }
}
