//! The player's companions and the ability kit each role gives them:
//! `data/abilities/companions.txt` and `data/abilities/companion_kits.txt`.
//!
//! Since the 4.0 rework a companion's role is chosen, not fixed, and the role
//! brings the whole ability set: companions share one kit per role and only the
//! name and animation differ. The roster keeps each companion's weapon and, for
//! those who had one, the role the class story originally gave them, which is
//! what a companion screen opens on; companions added later are `any`.
//!
//! A few companions do not use the shared kits at all and have their own
//! ability sets; the roster marks them `unique` so a display can say so instead
//! of promising a slot that is not there.
//!
//! Influence and presence scale a companion's output and are not here: they are
//! the player's own numbers, read from the game.

use crate::catalog::{Activation, ParseError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Companion {
    /// Ours, stable: `companion.<group>.<name>`.
    pub key: String,
    pub name: String,
    /// `republic`, `empire`, or `both` for the companions anyone can recruit.
    pub faction: String,
    /// The class whose story unlocks them, `ship` for the vessel droid,
    /// `alliance` for the KotFE recruits and special companions, `seasonal`
    /// for the Galactic Seasons rewards.
    pub class: String,
    pub weapon: String,
    /// `healer`, `tank`, `damage`, or `any` for companions who never had a
    /// fixed role.
    pub legacy_role: String,
    /// `shared` for the role kits, `unique` for an ability set of their own.
    pub kit: String,
    pub unlock: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitAbility {
    /// Ours, stable: `kit.<role>.<slot>`.
    pub key: String,
    pub role: String,
    /// What the ability is for: `heal`, `taunt`, `execute`, ...
    pub slot: String,
    /// The Force-user name, used as the label for the slot.
    pub ability: String,
    pub activation: Activation,
    /// As the game shows it, e.g. `10s`; kept as text.
    pub cooldown: String,
    pub effect: String,
    /// The other names this slot appears under.
    pub variants: Vec<String>,
}

pub const CLASSES: &[&str] = &[
    "jedi_knight",
    "jedi_consular",
    "trooper",
    "smuggler",
    "sith_warrior",
    "sith_inquisitor",
    "bounty_hunter",
    "imperial_agent",
    "ship",
    "alliance",
    "seasonal",
];

pub const FACTIONS: &[&str] = &["republic", "empire", "both"];

pub const ROLES: &[&str] = &["healer", "tank", "damage", "any"];

pub const KIT_KINDS: &[&str] = &["shared", "unique"];

pub const SLOTS: &[&str] = &[
    "heal",
    "hot_cleanse",
    "absorb",
    "channel_heal",
    "mez",
    "guardian",
    "gap_closer",
    "taunt",
    "aoe_taunt",
    "aoe_defense",
    "mass_pull",
    "heavy_hit",
    "dot_sunder",
    "execute",
    "aoe",
    "stun",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roster {
    pub companions: Vec<Companion>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kits {
    pub abilities: Vec<KitAbility>,
}

impl Roster {
    pub fn parse(text: &str) -> Result<Roster, ParseError> {
        let mut companions = Vec::new();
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
            if f.len() != 8 {
                return Err(err("expected 8 fields, `|` separated"));
            }
            if !CLASSES.contains(&f[3]) {
                return Err(err(&format!("unknown class `{}`", f[3])));
            }
            if !FACTIONS.contains(&f[2]) {
                return Err(err(&format!("unknown faction `{}`", f[2])));
            }
            if !ROLES.contains(&f[5]) {
                return Err(err(&format!("unknown role `{}`", f[5])));
            }
            if !KIT_KINDS.contains(&f[6]) {
                return Err(err(&format!("unknown kit `{}`", f[6])));
            }
            if f[0].is_empty() || f[1].is_empty() || f[4].is_empty() {
                return Err(err("key, name and weapon are required"));
            }
            companions.push(Companion {
                key: f[0].to_string(),
                name: f[1].to_string(),
                faction: f[2].to_string(),
                class: f[3].to_string(),
                weapon: f[4].to_string(),
                legacy_role: f[5].to_string(),
                kit: f[6].to_string(),
                unlock: f[7].to_string(),
            });
        }
        Ok(Roster { companions })
    }

    pub fn get(&self, key: &str) -> Option<&Companion> {
        self.companions.iter().find(|c| c.key == key)
    }

    pub fn by_name(&self, name: &str) -> Option<&Companion> {
        self.companions
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// The companions one class's story unlocks, in file order.
    pub fn of_class<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a Companion> {
        self.companions.iter().filter(move |c| c.class == class)
    }

    pub fn of_faction<'a>(&'a self, faction: &'a str) -> impl Iterator<Item = &'a Companion> {
        self.companions.iter().filter(move |c| c.faction == faction)
    }

    /// The companions a screen should show first for a role.
    pub fn with_legacy_role<'a>(&'a self, role: &'a str) -> impl Iterator<Item = &'a Companion> {
        self.companions
            .iter()
            .filter(move |c| c.legacy_role == role)
    }

    /// The companions with an ability set of their own.
    pub fn unique_kits(&self) -> impl Iterator<Item = &Companion> {
        self.companions.iter().filter(|c| c.kit == "unique")
    }

    /// Every class that has companions, in catalog order.
    pub fn classes(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for c in &self.companions {
            if !out.contains(&c.class.as_str()) {
                out.push(c.class.as_str());
            }
        }
        out
    }
}

impl Kits {
    pub fn parse(text: &str) -> Result<Kits, ParseError> {
        let mut abilities = Vec::new();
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
            if f.len() != 8 {
                return Err(err("expected 8 fields, `|` separated"));
            }
            if !ROLES.contains(&f[1]) || f[1] == "any" {
                return Err(err(&format!("unknown role `{}`", f[1])));
            }
            if !SLOTS.contains(&f[2]) {
                return Err(err(&format!("unknown slot `{}`", f[2])));
            }
            let activation = match f[4] {
                "instant" => Activation::Instant,
                "cast" => Activation::Cast,
                "channel" => Activation::Channel,
                other => return Err(err(&format!("unknown activation `{other}`"))),
            };
            if f[0].is_empty() || f[3].is_empty() || f[5].is_empty() {
                return Err(err("key, ability and cooldown are required"));
            }
            abilities.push(KitAbility {
                key: f[0].to_string(),
                role: f[1].to_string(),
                slot: f[2].to_string(),
                ability: f[3].to_string(),
                activation,
                cooldown: f[5].to_string(),
                effect: f[6].to_string(),
                variants: f[7]
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "-")
                    .map(str::to_string)
                    .collect(),
            });
        }
        Ok(Kits { abilities })
    }

    pub fn get(&self, key: &str) -> Option<&KitAbility> {
        self.abilities.iter().find(|a| a.key == key)
    }

    pub fn of_role<'a>(&'a self, role: &'a str) -> impl Iterator<Item = &'a KitAbility> {
        self.abilities.iter().filter(move |a| a.role == role)
    }

    /// The slot a name belongs to, whether it is the canonical name or one of
    /// the variants a particular companion uses.
    pub fn by_name(&self, name: &str) -> Option<&KitAbility> {
        self.abilities.iter().find(|a| {
            a.ability.eq_ignore_ascii_case(name)
                || a.variants.iter().any(|v| v.eq_ignore_ascii_case(name))
        })
    }

    /// Every name the slot is known by, canonical first.
    pub fn names(&self, key: &str) -> Vec<&str> {
        match self.get(key) {
            Some(a) => {
                let mut out = vec![a.ability.as_str()];
                out.extend(a.variants.iter().map(String::as_str));
                out
            }
            None => Vec::new(),
        }
    }
}

pub const ROSTER_TEXT: &str = include_str!("../../../data/abilities/companions.txt");
pub const KITS_TEXT: &str = include_str!("../../../data/abilities/companion_kits.txt");

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ROSTER: &str = "# comment\n\
companion.knight.t7o1 | T7-O1 | republic | jedi_knight | blaster_rifle | tank | shared | Tython, chapter 1\n\
companion.knight.doc | Doc | republic | jedi_knight | blaster_pistol | healer | shared | Balmorra, chapter 2\n\
companion.alliance.z0_0m | Z0-0M | both | alliance | blaster_pistol | any | unique | Shroud of Memory\n";

    const KITS: &str = "kit.healer.heal | healer | heal | Soothe | instant | 10s | Heals one target. | Dark Heal, Kolto Quick Scan\n\
kit.damage.stun | damage | stun | Force Stun | instant | 45s | Stuns one target. | -\n";

    #[test]
    fn reads_a_companion() {
        let r = Roster::parse(ROSTER).unwrap();
        assert_eq!(r.companions.len(), 3);
        let c = r.get("companion.knight.t7o1").unwrap();
        assert_eq!(c.name, "T7-O1");
        assert_eq!(c.faction, "republic");
        assert_eq!(c.weapon, "blaster_rifle");
        assert_eq!(c.legacy_role, "tank");
        assert_eq!(c.kit, "shared");
        assert_eq!(r.by_name("doc").unwrap().key, "companion.knight.doc");
        assert_eq!(r.of_class("jedi_knight").count(), 2);
        assert_eq!(r.of_class("trooper").count(), 0);
        assert_eq!(r.with_legacy_role("healer").count(), 1);
        assert_eq!(r.with_legacy_role("any").count(), 1);
        assert_eq!(r.unique_kits().count(), 1);
        assert_eq!(r.classes(), vec!["jedi_knight", "alliance"]);
    }

    #[test]
    fn reads_a_kit() {
        let k = Kits::parse(KITS).unwrap();
        assert_eq!(k.abilities.len(), 2);
        let heal = k.get("kit.healer.heal").unwrap();
        assert_eq!(heal.activation, Activation::Instant);
        assert_eq!(heal.cooldown, "10s");
        assert_eq!(heal.variants.len(), 2);
        assert!(k.get("kit.damage.stun").unwrap().variants.is_empty());
        assert_eq!(
            k.by_name("kolto quick scan").unwrap().key,
            "kit.healer.heal"
        );
        assert_eq!(k.by_name("Soothe").unwrap().key, "kit.healer.heal");
        assert_eq!(k.of_role("damage").count(), 1);
        assert_eq!(
            k.names("kit.healer.heal"),
            vec!["Soothe", "Dark Heal", "Kolto Quick Scan"]
        );
        assert!(k.names("kit.none").is_empty());
    }

    #[test]
    fn a_bad_line_names_itself() {
        let e = Roster::parse("a | b | c").unwrap_err();
        assert_eq!(e.line, 1);
        assert!(e.message.contains("8 fields"));
        let e =
            Roster::parse("k | n | republic | wizard | pistol | tank | shared | x").unwrap_err();
        assert!(e.message.contains("class"));
        let e = Roster::parse("\n\nk | n | republic | trooper | pistol | support | shared | x")
            .unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("role"));
        let e =
            Roster::parse("k | n | republic | trooper | pistol | tank | borrowed | x").unwrap_err();
        assert!(e.message.contains("kit"));
        let e = Roster::parse("k | n | hutt | trooper | pistol | tank | shared | x").unwrap_err();
        assert!(e.message.contains("faction"));
        let e = Kits::parse("k | healer | heal | Soothe | sometimes | 10s | e | -").unwrap_err();
        assert!(e.message.contains("activation"));
        let e = Kits::parse("k | healer | napping | Soothe | instant | 10s | e | -").unwrap_err();
        assert!(e.message.contains("slot"));
        let e = Kits::parse("k | any | heal | Soothe | instant | 10s | e | -").unwrap_err();
        assert!(e.message.contains("role"));
    }

    #[test]
    fn the_shipped_roster_holds_together() {
        let r = Roster::parse(ROSTER_TEXT).unwrap();
        assert_eq!(r.companions.len(), 73);
        let mut keys = HashSet::new();
        for c in &r.companions {
            assert!(keys.insert(c.key.clone()), "duplicate key {}", c.key);
            assert!(!c.weapon.is_empty(), "{} has no weapon", c.key);
            assert!(!c.unlock.is_empty(), "{} has no unlock", c.key);
            assert!(KIT_KINDS.contains(&c.kit.as_str()));
        }
        // Five per class story, two ship droids, the KotFE recruits, the
        // seasonal rewards.
        assert_eq!(r.of_class("ship").count(), 2);
        for class in [
            "jedi_knight",
            "jedi_consular",
            "trooper",
            "smuggler",
            "sith_warrior",
            "sith_inquisitor",
            "bounty_hunter",
            "imperial_agent",
        ] {
            assert_eq!(r.of_class(class).count(), 5, "{class}");
        }
        assert_eq!(r.of_class("alliance").count(), 23);
        assert_eq!(r.of_class("seasonal").count(), 8);
        for role in ["healer", "tank", "damage"] {
            assert!(r.with_legacy_role(role).count() >= 8, "few {role}");
        }
        assert_eq!(r.with_legacy_role("any").count(), 31);
        assert_eq!(r.of_faction("republic").count(), 21);
        assert_eq!(r.of_faction("empire").count(), 21);
        assert_eq!(r.of_faction("both").count(), 31);
        // Companions with their own ability sets, all marked.
        let unique: HashSet<&str> = r.unique_kits().map(|c| c.name.as_str()).collect();
        for name in [
            "Z0-0M",
            "Arcann",
            "HK-51",
            "Treek",
            "B3-S1 Bessie",
            "Shae Vizla",
            "Paxton Rall",
            "Altuur zok Adon",
            "Amity",
        ] {
            assert!(unique.contains(name), "{name} missing from unique kits");
        }
        assert_eq!(unique.len(), 9);
        // The shared kits cover everyone else, as the game has it.
        assert_eq!(r.unique_kits().count(), 9);
        assert_eq!(r.by_name("Darth Hexid").unwrap().kit, "shared");
        assert!(r.get("companion.alliance.lana_beniko").is_some());
        assert!(r.by_name("2V-R8").is_some());
    }

    #[test]
    fn the_shipped_kits_hold_together() {
        let k = Kits::parse(KITS_TEXT).unwrap();
        assert_eq!(k.abilities.len(), 16);
        assert_eq!(k.of_role("healer").count(), 6);
        assert_eq!(k.of_role("tank").count(), 5);
        assert_eq!(k.of_role("damage").count(), 5);
        let mut keys = HashSet::new();
        let mut slots = HashSet::new();
        for a in &k.abilities {
            assert!(keys.insert(a.key.clone()), "duplicate key {}", a.key);
            assert!(slots.insert(a.slot.clone()), "duplicate slot {}", a.slot);
            assert!(!a.cooldown.is_empty(), "{} has no cooldown", a.key);
            assert!(!a.effect.is_empty(), "{} has no effect", a.key);
        }
        assert_eq!(keys.len(), SLOTS.len());
        // The name a companion shows resolves to the right slot.
        assert_eq!(
            k.by_name("Kolto Quick Scan").unwrap().key,
            "kit.healer.heal"
        );
        assert_eq!(k.by_name("Personal Threat").unwrap().slot, "taunt");
        assert_eq!(k.by_name("Finishing Strike").unwrap().slot, "execute");
        assert!(k.names("kit.healer.guardian").len() == 1);
    }
}
