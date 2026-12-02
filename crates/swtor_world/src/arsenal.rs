//! The sim's abilities for a fight, built from the install: the player's
//! class loadout and each enemy's own ability package.
//!
//! [`crate::loadout`] reads which abilities a class or an NPC has, and
//! [`crate::combat::definition`] turns one ability record into a
//! `sim::AbilityDef`. This module joins the two for a whole character, and
//! adds what the records do not say: the level the fight is played at, the
//! health each side has ([`Practice`], `data/combat/practice.txt`), and which
//! ability is a class's interrupt.

use crate::abilities::Ability;
use crate::catalog::PrototypeSource;
use crate::combat::{self, Attacker, Caster, Keys, Tables};
use crate::loadout;
use fmt_swtor::gom::fields::Fields;
use fmt_swtor::gom::known;
use play::AbilityId;
use swtor_prep::combat::{Activation, Centi};
use swtor_prep::stats::NpcRank;

/// How long an interrupt locks the interrupted ability, in milliseconds.
/// SWTOR's interrupts lock the school of the cast for 4 seconds.
pub const INTERRUPT_LOCK_MS: u64 = 4_000;

/// The level and health numbers a practice fight is played at
/// (`data/combat/practice.txt`). They are [verify] settings, because no
/// record has been read for them yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Practice {
    pub level: u8,
    /// The player's health, in whole points.
    pub player_health: i64,
    /// An enemy's health by rank, weakest to boss, in whole points.
    pub rank_health: [i64; 6],
}

impl Default for Practice {
    fn default() -> Practice {
        Practice {
            level: 75,
            player_health: 52_295,
            rank_health: [20_000, 40_000, 80_000, 160_000, 320_000, 640_000],
        }
    }
}

impl Practice {
    /// Reads the settings text: one `name value` line each, `#` for
    /// comments. A name it does not know is an error, so a typo is caught.
    pub fn parse(text: &str) -> Result<Practice, String> {
        let mut out = Practice::default();
        for (index, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap_or_default();
            let value: i64 = parts
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("line {}: `{name}` needs a whole number", index + 1))?;
            let rank = |r: NpcRank| r as usize;
            match name {
                "level" => out.level = value.clamp(1, 99) as u8,
                "player_health" => out.player_health = value.max(1),
                "weak" => out.rank_health[rank(NpcRank::Weak)] = value.max(1),
                "standard" => out.rank_health[rank(NpcRank::Standard)] = value.max(1),
                "strong" => out.rank_health[rank(NpcRank::Strong)] = value.max(1),
                "elite" => out.rank_health[rank(NpcRank::Elite)] = value.max(1),
                "champion" => out.rank_health[rank(NpcRank::Champion)] = value.max(1),
                "boss" => out.rank_health[rank(NpcRank::Boss)] = value.max(1),
                other => {
                    return Err(format!("line {}: `{other}` is not a setting", index + 1));
                }
            }
        }
        Ok(out)
    }

    /// The health an enemy of `rank` has, in the sim's hundredths.
    pub fn health(&self, rank: NpcRank) -> Centi {
        self.rank_health[rank as usize] * 100
    }
}

/// An enemy's rank from its record's toughness. The values were matched by
/// looking at records whose role is plain: a trash trooper is 3, a Sith
/// Warrior 4, minibosses and droids 5, and a flashpoint boss 11 ([verify]).
pub fn rank_of_toughness(toughness: Option<i64>) -> NpcRank {
    match toughness.unwrap_or(3) {
        i64::MIN..=2 => NpcRank::Weak,
        3 => NpcRank::Standard,
        4 => NpcRank::Strong,
        5 => NpcRank::Elite,
        6..=10 => NpcRank::Champion,
        _ => NpcRank::Boss,
    }
}

/// What the player can pick in the options: the class's key, the package its
/// bar is read from, its basic attack, its interrupt, and its weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassKit {
    pub class: &'static str,
    /// The package the bar comes from: an advanced class's base package, so
    /// the bar holds that advanced class's weapon attacks.
    pub package: &'static str,
    /// The free attack held on the attack button.
    pub basic: &'static str,
    /// The basic attack's name on screen. Its record name is an internal
    /// one (`strike_optimize`), so the game's own name is written here.
    pub basic_label: &'static str,
    /// The class's interrupt, which has no damage of its own.
    pub interrupt: &'static str,
    pub weapon: Weapon,
}

/// The weapon a loadout fights with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weapon {
    Lightsaber,
    BlasterRifle,
}

/// The two loadouts the options screen offers. The Jedi Knight fights as a
/// Guardian with a lightsaber. The Trooper fights as a Vanguard, whose
/// package is `specialist` in the install, because the Vanguard carries a
/// blaster rifle where the Commando carries an assault cannon.
pub const CLASS_KITS: [ClassKit; 2] = [
    ClassKit {
        class: "jedi_knight",
        package: "apc.jedi_knight.guardian.base",
        basic: "abl.flurry.jedi_knight.strike_optimize",
        basic_label: "Saber Strike",
        interrupt: "abl.jedi_knight.force_kick",
        weapon: Weapon::Lightsaber,
    },
    ClassKit {
        class: "trooper",
        package: "apc.trooper.specialist.base",
        basic: "abl.trooper.hammer_shot",
        basic_label: "Hammer Shot",
        interrupt: "abl.trooper.riot_strike",
        weapon: Weapon::BlasterRifle,
    },
];

/// The kit for a class key, or the Jedi Knight's when the key is unknown.
pub fn class_kit(class: &str) -> ClassKit {
    CLASS_KITS
        .iter()
        .copied()
        .find(|k| k.class == class)
        .unwrap_or(CLASS_KITS[0])
}

/// One character's abilities as the sim plays them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kit {
    /// Every ability, with its install name, in bar order.
    pub abilities: Vec<(sim::AbilityDef, String)>,
    /// The bar: the abilities a key or a brain uses, in order.
    pub bar: Vec<AbilityId>,
    /// The basic attack, when the kit has one.
    pub basic: Option<AbilityId>,
    /// What could not be built, with the reason.
    pub problems: Vec<String>,
}

/// A record's on-screen name in words: `abl.jedi_knight.blade_barrage`
/// becomes "Blade Barrage". The string tables would give the game's own
/// name; this is the stand-in until they are read for abilities.
pub fn display_name(name: &str) -> String {
    let tail = name.rsplit('.').next().unwrap_or(name);
    let tail = tail.split('/').next().unwrap_or(tail);
    tail.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One ability as the sim's definition, with the fixes the records leave to
/// the caller:
/// - a channel's damage is shared out over its ticks;
/// - an area ability with no range of its own reaches as far as a melee
///   swing (5 m), so the sim does not read it as self-only;
/// - an interrupt locks the target's cast for [`INTERRUPT_LOCK_MS`].
fn build(
    a: &Ability,
    tables: &Tables,
    keys: &Keys,
    caster: Caster,
    interrupt: bool,
) -> Result<sim::AbilityDef, String> {
    let mut def = combat::definition_from_record(a, tables, keys, caster)?;
    if let Some(Activation::Channel { ticks, .. }) = def.activation {
        def.damage /= i64::from(ticks.max(1));
    }
    if def.range == 0 && (!a.meta.areas.is_empty() || !a.damage.is_empty()) {
        def.range = sim::MELEE_REACH;
    }
    if interrupt {
        def.interrupts = INTERRUPT_LOCK_MS;
        def.on_gcd = false;
        if def.range == 0 {
            def.range = sim::MELEE_REACH;
        }
    }
    Ok(def)
}

/// How many attacks the player's bar holds. The keyboard bar has 12 slots,
/// and the twelfth is kept for the interrupt.
pub const BAR_ATTACKS: usize = 11;

/// The player's kit for a class: the package's striking abilities, ordered
/// by the level they are learned at, up to [`BAR_ATTACKS`] of them, then the
/// interrupt, with the basic attack kept apart from the bar.
pub fn player_kit(
    source: &dyn PrototypeSource,
    tables: &Tables,
    keys: &Keys,
    kit: ClassKit,
    practice: &Practice,
) -> Kit {
    let mut out = Kit::default();
    let package = match source.fields_by_name(kit.package) {
        Ok(fields) => fields,
        Err(error) => {
            out.problems.push(format!("{}: {error}", kit.package));
            return out;
        }
    };
    let caster = Caster {
        attacker: Attacker::Player,
        level: practice.level,
        bonus_damage: 0.0,
    };
    let (mut read, unread) = loadout::read_package(source, &package);
    out.problems
        .extend(unread.into_iter().map(|(id, why)| format!("{id:016x}: {why}")));
    read.sort_by_key(|(a, e)| (e.level.unwrap_or(0), a.name.clone()));
    for (a, _) in &read {
        let is_basic = a.name == kit.basic;
        let is_interrupt = a.name == kit.interrupt;
        if !(is_basic || is_interrupt || loadout::strikes(a)) {
            continue;
        }
        match build(a, tables, keys, caster, is_interrupt) {
            Ok(def) => {
                let id = def.id;
                out.abilities.push((def, a.name.clone()));
                if is_basic {
                    out.basic = Some(id);
                } else if !is_interrupt && out.bar.len() < BAR_ATTACKS {
                    out.bar.push(id);
                }
            }
            Err(error) => out.problems.push(format!("{}: {error}", a.name)),
        }
    }
    // The interrupt goes last on the bar, where a player looks for it.
    if let Some((def, _)) = out.abilities.iter().find(|(_, n)| n == kit.interrupt) {
        out.bar.push(def.id);
    }
    out
}

/// An enemy's kit from its `npc.…` record: its package's striking
/// abilities, highest priority first, read for its rank.
pub fn npc_kit(
    source: &dyn PrototypeSource,
    tables: &Tables,
    keys: &Keys,
    npc: &Fields,
    practice: &Practice,
) -> (Kit, NpcRank) {
    let mut out = Kit::default();
    let record = known::Npc::from_fields(npc);
    let rank = rank_of_toughness(record.toughness);
    let (name, package) = match loadout::npc_package(source, npc) {
        Ok(found) => found,
        Err(error) => {
            out.problems.push(error);
            return (out, rank);
        }
    };
    let caster = Caster {
        attacker: Attacker::Rank(rank),
        level: practice.level,
        bonus_damage: 0.0,
    };
    let (mut read, unread) = loadout::read_package(source, &package);
    out.problems
        .extend(unread.into_iter().map(|(id, why)| format!("{name}: {id:016x}: {why}")));
    read.sort_by_key(|(a, e)| (-e.priority.unwrap_or(0), a.name.clone()));
    for (a, _) in read.iter().filter(|(a, _)| loadout::strikes(a)) {
        match build(a, tables, keys, caster, false) {
            Ok(def) => {
                out.bar.push(def.id);
                out.abilities.push((def, a.name.clone()));
            }
            Err(error) => out.problems.push(format!("{}: {error}", a.name)),
        }
    }
    (out, rank)
}

/// How close an enemy closes in before it attacks: just inside the reach of
/// its shortest-range attack, in centimetres. A rifleman stands off at 85%
/// of 30 m, and a swordsman closes to 85% of 4 m.
pub fn reach(kit: &Kit) -> i32 {
    kit.abilities
        .iter()
        .map(|(d, _)| d.range)
        .filter(|r| *r > 0)
        .min()
        .map_or(sim::MELEE_REACH, |r| r * 85 / 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_practice_file_reads_its_settings_and_refuses_a_typo() {
        let p = Practice::parse("# c\nlevel 50\nplayer_health 9000\nelite 1234\n").unwrap();
        assert_eq!(p.level, 50);
        assert_eq!(p.player_health, 9_000);
        assert_eq!(p.health(NpcRank::Elite), 123_400);
        assert_eq!(p.health(NpcRank::Boss), Practice::default().health(NpcRank::Boss));
        assert!(Practice::parse("helth 5\n").is_err());
        assert!(Practice::parse("level many\n").is_err());
    }

    #[test]
    fn the_shipped_practice_file_reads() {
        let text = include_str!("../../../data/combat/practice.txt");
        assert_eq!(Practice::parse(text).unwrap(), Practice::default());
    }

    #[test]
    fn toughness_maps_to_ranks() {
        assert_eq!(rank_of_toughness(Some(3)), NpcRank::Standard);
        assert_eq!(rank_of_toughness(Some(4)), NpcRank::Strong);
        assert_eq!(rank_of_toughness(Some(5)), NpcRank::Elite);
        assert_eq!(rank_of_toughness(Some(11)), NpcRank::Boss);
        assert_eq!(rank_of_toughness(None), NpcRank::Standard);
    }

    #[test]
    fn names_read_as_words() {
        assert_eq!(display_name("abl.jedi_knight.blade_barrage"), "Blade Barrage");
        assert_eq!(display_name("abl.npc.ability.rifle.rifle_shot"), "Rifle Shot");
    }

    #[test]
    fn an_unknown_class_gets_the_jedi_knight() {
        assert_eq!(class_kit("trooper").weapon, Weapon::BlasterRifle);
        assert_eq!(class_kit("nobody").class, "jedi_knight");
    }
}
