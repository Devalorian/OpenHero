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

/// The numbers a practice fight is played at (`data/combat/practice.txt`):
/// the level, the health of each side, the Trooper's energy rates and a
/// scale on enemy damage. They are [verify] settings, because no record
/// has been read for them yet. The rank ratios are swtor-dx12-emu's
/// measured ones (`NpcHealthCurve.kt`); its base health above level 10 is
/// an estimate, so the base here is a setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Practice {
    pub level: u8,
    /// The player's health, in whole points.
    pub player_health: i64,
    /// A standard enemy's health at this level, in whole points.
    pub npc_base_health: i64,
    /// Each rank's health as a percentage of `npc_base_health`, weakest to
    /// boss.
    pub rank_percent: [i64; 6],
    /// A scale on every enemy hit, in percent.
    pub npc_damage_percent: i64,
    /// Energy comes back faster the more is left: at or above
    /// `energy_steps[0]` percent it returns `energy_rates[0]` a second, at or
    /// above `energy_steps[1]` percent `energy_rates[1]`, and below that
    /// `energy_rates[2]`. Whole points out of 100.
    pub energy_steps: [i64; 2],
    pub energy_rates: [i64; 3],
}

impl Default for Practice {
    fn default() -> Practice {
        Practice {
            level: 75,
            player_health: 52_295,
            npc_base_health: 40_000,
            rank_percent: [40, 100, 310, 600, 4_000, 4_000],
            npc_damage_percent: 100,
            energy_steps: [60, 20],
            energy_rates: [5, 3, 2],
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
            let values: Vec<i64> = parts.map_while(|v| v.parse().ok()).collect();
            let wanted = match name {
                "energy_steps" => 2,
                "energy_rates" => 3,
                _ => 1,
            };
            if values.len() != wanted {
                return Err(format!(
                    "line {}: `{name}` needs {wanted} whole number(s)",
                    index + 1
                ));
            }
            let value = values[0];
            let rank = |r: NpcRank| r as usize;
            match name {
                "level" => out.level = value.clamp(1, 99) as u8,
                "player_health" => out.player_health = value.max(1),
                "npc_base_health" => out.npc_base_health = value.max(1),
                "npc_damage_percent" => out.npc_damage_percent = value.max(0),
                "weak" => out.rank_percent[rank(NpcRank::Weak)] = value.max(1),
                "standard" => out.rank_percent[rank(NpcRank::Standard)] = value.max(1),
                "strong" => out.rank_percent[rank(NpcRank::Strong)] = value.max(1),
                "elite" => out.rank_percent[rank(NpcRank::Elite)] = value.max(1),
                "champion" => out.rank_percent[rank(NpcRank::Champion)] = value.max(1),
                "boss" => out.rank_percent[rank(NpcRank::Boss)] = value.max(1),
                "energy_steps" => out.energy_steps = [values[0], values[1]],
                "energy_rates" => out.energy_rates = [values[0], values[1], values[2]],
                other => {
                    return Err(format!("line {}: `{other}` is not a setting", index + 1));
                }
            }
        }
        Ok(out)
    }

    /// The health an enemy of `rank` has, in the sim's hundredths: the base
    /// health times the rank's percentage, rounded to 5 points as the game's
    /// health field reads.
    pub fn health(&self, rank: NpcRank) -> Centi {
        let points = self.npc_base_health * self.rank_percent[rank as usize] / 100;
        ((points + 2) / 5 * 5).max(5) * 100
    }

    /// A Trooper's energy pool: 100 points, full, refilling by the steps.
    pub fn energy_pool(&self, now: u64) -> swtor_prep::combat::Pool {
        let [high, mid] = self.energy_steps;
        let [fast, middle, slow] = self.energy_rates;
        swtor_prep::combat::Pool::new(10_000, 10_000, slow * 100, now)
            .with_steps([(high, fast * 100), (mid, middle * 100)])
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

/// One of an advanced class's disciplines, with the package its trade
/// abilities are listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Discipline {
    /// The settings name, which matches the options screen's
    /// `input::options::DISCIPLINES` entry.
    pub key: &'static str,
    /// The package that lists its abilities, such as
    /// `apc.jedi_knight.guardian.defense`.
    pub package: &'static str,
}

/// What the player can pick in the options: the class's key, the packages its
/// bar is read from, its disciplines, its basic attack, its interrupt, and
/// its weapon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassKit {
    pub class: &'static str,
    /// The class's shared package, `apc.<class>.base`. Its marked abilities
    /// are the ones both advanced classes get.
    pub base: &'static str,
    /// The advanced class's base package, so the bar holds that advanced
    /// class's weapon attacks. It is read after [`ClassKit::base`].
    pub package: &'static str,
    /// The advanced class's disciplines, in the order the options screen
    /// offers them.
    pub disciplines: &'static [Discipline],
    pub weapon: Weapon,
}

/// The weapon a loadout fights with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weapon {
    Lightsaber,
    BlasterRifle,
}

/// The Guardian's disciplines, whose trade abilities join the bar.
const JEDI_KNIGHT_DISCIPLINES: &[Discipline] = &[
    Discipline {
        key: "defense",
        package: "apc.jedi_knight.guardian.defense",
    },
    Discipline {
        key: "focus",
        package: "apc.jedi_knight.guardian.focus",
    },
    Discipline {
        key: "vigilance",
        package: "apc.jedi_knight.guardian.vigilance",
    },
];

/// The Vanguard's disciplines, which the install calls `specialist`.
const TROOPER_DISCIPLINES: &[Discipline] = &[
    Discipline {
        key: "plasmatech",
        package: "apc.trooper.specialist.plasmatech",
    },
    Discipline {
        key: "shield_specialist",
        package: "apc.trooper.specialist.shield_specialist",
    },
    Discipline {
        key: "tactics",
        package: "apc.trooper.specialist.tactics",
    },
];

/// The two loadouts the options screen offers. The Jedi Knight fights as a
/// Guardian with a lightsaber. The Trooper fights as a Vanguard, whose
/// package is `specialist` in the install, because the Vanguard carries a
/// blaster rifle where the Commando carries an assault cannon.
pub const CLASS_KITS: [ClassKit; 2] = [
    ClassKit {
        class: "jedi_knight",
        base: "apc.jedi_knight.base",
        package: "apc.jedi_knight.guardian.base",
        disciplines: JEDI_KNIGHT_DISCIPLINES,
        weapon: Weapon::Lightsaber,
    },
    ClassKit {
        class: "trooper",
        base: "apc.trooper.base",
        package: "apc.trooper.specialist.base",
        disciplines: TROOPER_DISCIPLINES,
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
    /// The interrupt, when the kit has one.
    pub interrupt: Option<AbilityId>,
    /// Where each ability's on-screen name is (see
    /// [`crate::abilities::english_names`]).
    pub name_refs: Vec<(AbilityId, (String, u64))>,
    /// For an enemy: each bar ability's chance to be used, in percent, in
    /// bar order.
    pub chances: Vec<u32>,
    /// For an enemy: the health percentage each bar ability waits for, in
    /// bar order. 0 means the ability has no threshold.
    pub thresholds: Vec<u32>,
    /// What could not be built, with the reason.
    pub problems: Vec<String>,
}

/// The health percentage at which an enemy starts using an ability: 0 when
/// the package sets none, and otherwise a number from 1 to 100. The client
/// field is `ablAbilityDataAIHealthThreshold`.
pub fn threshold_of(entry: &loadout::Entry) -> u32 {
    entry.health_threshold.map_or(0, |t| t.clamp(0, 100) as u32)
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
/// At most this many self-only abilities (the rest, then defensive
/// cooldowns such as Saber Ward) share those slots, so the bar keeps most
/// of its attacks. This is our choice.
pub const BAR_DEFENSIVES: usize = 3;

/// The player's kit for a class: its packages' striking abilities, ordered
/// by the level they are learned at, up to [`BAR_ATTACKS`] of them, then the
/// interrupt, with the basic attack kept apart from the bar.
///
/// The class's shared package is read first, the advanced class's second and
/// the discipline's third. An ability several list is kept once, at the level
/// its marked entry gives. `discipline` names one of [`ClassKit::disciplines`]
/// by key; `None` reads the class and advanced class packages only.
pub fn player_kit(
    source: &dyn PrototypeSource,
    tables: &Tables,
    keys: &Keys,
    kit: ClassKit,
    discipline: Option<&str>,
    practice: &Practice,
) -> Kit {
    let mut out = Kit::default();
    let mut packages = vec![];
    for name in [kit.base, kit.package] {
        match source.fields_by_name(name) {
            Ok(fields) => packages.push(fields),
            Err(error) => out.problems.push(format!("{name}: {error}")),
        }
    }
    if let Some(key) = discipline {
        match kit.disciplines.iter().find(|d| d.key == key) {
            Some(found) => match source.fields_by_name(found.package) {
                Ok(fields) => packages.push(fields),
                Err(error) => out.problems.push(format!("{}: {error}", found.package)),
            },
            None => out
                .problems
                .push(format!("{} has no discipline `{key}`", kit.class)),
        }
    }
    if packages.is_empty() {
        return out;
    }
    let caster = Caster {
        attacker: Attacker::Player,
        level: practice.level,
        bonus_damage: 0.0,
    };
    let (mut read, unread) = loadout::read_packages(source, &packages);
    out.problems.extend(
        unread
            .into_iter()
            .map(|(id, why)| format!("{id:016x}: {why}")),
    );
    read.sort_by_key(|(a, e)| (e.level.unwrap_or(0), a.name.clone()));
    let basic = basic_attack(read.iter().map(|(a, _)| a)).map(|a| a.name.clone());
    let interrupt = interrupt_of(read.iter().map(|(a, _)| a)).map(|a| a.name.clone());
    let (mut attacks, mut defensives) = (vec![], vec![]);
    for (a, _) in &read {
        let is_basic = Some(&a.name) == basic.as_ref();
        let is_interrupt = Some(&a.name) == interrupt.as_ref();
        // A defensive cooldown (Saber Ward, Reactive Shield) goes on the
        // bar too, though it strikes nothing.
        // A self-only ability that guards, rests or restores the resource
        // (Saber Ward, Introspection, Recharge Cells) goes on the bar too,
        // though it strikes nothing.
        let guards = a.numbers.max_range_metres.unwrap_or(0.0) <= 0.0
            && (a.controls
                .guard
                .and_then(crate::combat::sim_guard)
                .is_some()
                || a.meta.regen_share.is_some()
                || a.meta.restore.is_some());
        if !(is_basic || is_interrupt || loadout::strikes(a) || guards) || a.numbers.passive {
            continue;
        }
        match build(a, tables, keys, caster, is_interrupt) {
            Ok(def) => {
                let id = def.id;
                let striking = !guards || loadout::strikes(a);
                out.abilities.push((def, a.name.clone()));
                if let Some(r) = &a.name_ref {
                    out.name_refs.push((id, r.clone()));
                }
                if is_basic {
                    out.basic = Some(id);
                } else if is_interrupt {
                    out.interrupt = Some(id);
                } else if striking {
                    attacks.push(id);
                } else if a.meta.regen_share.is_some() {
                    // The rest first: a player reaches for it after every fight.
                    defensives.insert(0, id);
                } else {
                    defensives.push(id);
                }
            }
            Err(error) => out.problems.push(format!("{}: {error}", a.name)),
        }
    }
    // The attacks first, by level, then the defensive cooldowns. When the
    // bar is short of room, a defensive takes the place of the
    // highest-level attack.
    defensives.truncate(BAR_DEFENSIVES);
    attacks.truncate(BAR_ATTACKS - defensives.len());
    out.bar.extend(attacks);
    out.bar.extend(defensives);
    // The interrupt goes last on the bar, where a player looks for it.
    if let Some(id) = out.interrupt {
        out.bar.push(id);
    }
    out
}

/// The basic attack among a class's abilities, in package order: the
/// first free attack with no cooldown and no cast, preferring the game's
/// own `abl.flurry.` basic attacks. The Jedi Knight's is Strike Optimize
/// (Saber Strike on screen), and the Trooper's is Hammer Shot.
pub fn basic_attack<'a>(abilities: impl Iterator<Item = &'a Ability> + Clone) -> Option<&'a Ability> {
    let free = |a: &&Ability| {
        loadout::strikes(a)
            && !a.numbers.passive
            && a.cost().is_none()
            && a.cooldown_ms().unwrap_or(0) == 0
            && a.numbers.casting_seconds.unwrap_or(0.0) <= 0.0
            && a.numbers.channeling_seconds.unwrap_or(0.0) <= 0.0
    };
    abilities
        .clone()
        .filter(free)
        .find(|a| a.name.starts_with("abl.flurry."))
        .or_else(|| abilities.filter(free).next())
}

/// The class's interrupt: the first ability whose effects break a cast
/// (action 25), that deals no damage of its own and reaches a target.
/// Force Leap also interrupts, but it is an attack, and Recharge and
/// Reload breaks only its own channel. The Jedi Knight's is Force Kick,
/// and the Trooper's is Riot Strike.
pub fn interrupt_of<'a>(mut abilities: impl Iterator<Item = &'a Ability>) -> Option<&'a Ability> {
    abilities.find(|a| {
        a.meta.interrupts
            && !a.numbers.passive
            && a.damage.is_empty()
            && a.numbers.max_range_metres.unwrap_or(0.0) > 0.0
    })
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
    out.problems.extend(
        unread
            .into_iter()
            .map(|(id, why)| format!("{name}: {id:016x}: {why}")),
    );
    // Highest priority first. Within one priority the chance-gated
    // specials come before the sure ones, so the basic attack (100%) never
    // starves them (swtor-dx12-emu's `CachedPopulation.rotation`).
    read.sort_by_key(|(a, e)| (-e.priority.unwrap_or(0), e.chance_percent(), a.name.clone()));
    for (a, entry) in read.iter().filter(|(a, _)| loadout::strikes(a)) {
        match build(a, tables, keys, caster, a.meta.interrupts) {
            Ok(mut def) => {
                def.damage = def.damage * practice.npc_damage_percent / 100;
                out.bar.push(def.id);
                out.chances.push(entry.chance_percent());
                out.thresholds.push(threshold_of(entry));
                if let Some(r) = &a.name_ref {
                    out.name_refs.push((def.id, r.clone()));
                }
                out.abilities.push((def, a.name.clone()));
            }
            Err(error) => out.problems.push(format!("{}: {error}", a.name)),
        }
    }
    // An enemy with no sure attack (priority 0 at 100%) also gets the
    // generic NPC basic attack, last in line, so it keeps fighting between
    // its chance-gated specials. The Foundry trooper's only attack, Rifle
    // Shot, has a 10% chance.
    let sure = read.iter().any(|(a, e)| {
        loadout::strikes(a) && e.priority.unwrap_or(0) == 0 && e.chance_percent() == 100
    });
    if !sure {
        let basic = if name.contains("ranged") {
            NPC_RANGED_BASIC
        } else {
            NPC_MELEE_BASIC
        };
        match source
            .fields_by_name(basic)
            .map(|fields| Ability::from_record(basic, &fields).with_effects(source))
            .and_then(|a| build(&a, tables, keys, caster, false))
        {
            Ok(mut def) => {
                def.damage = def.damage * practice.npc_damage_percent / 100;
                out.bar.push(def.id);
                out.chances.push(100);
                out.thresholds.push(0);
                out.abilities.push((def, basic.to_string()));
            }
            Err(error) => out.problems.push(format!("{basic}: {error}")),
        }
    }
    (out, rank)
}

/// The generic basic attacks an enemy falls back on, as swtor-dx12-emu's
/// `CachedPopulation.basicAttack` picks them.
pub const NPC_MELEE_BASIC: &str = "abl.flurry.npc.melee";
pub const NPC_RANGED_BASIC: &str = "abl.flurry.npc.ranged";

/// An enemy's reach: the range of its shortest-range attack, in
/// centimetres. Its brain closes to 85% of this before it attacks, so a
/// rifleman stands off at about 25 m and a swordsman closes to about 3.4 m.
pub fn reach(kit: &Kit) -> i32 {
    kit.abilities
        .iter()
        .map(|(d, _)| d.range)
        .filter(|r| *r > 0)
        .min()
        .unwrap_or(sim::MELEE_REACH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_practice_file_reads_its_settings_and_refuses_a_typo() {
        let p = Practice::parse(
            "# c\nlevel 50\nplayer_health 9000\nnpc_base_health 1000\nelite 250\nenergy_rates 6 4 1\n",
        )
        .unwrap();
        assert_eq!(p.level, 50);
        assert_eq!(p.player_health, 9_000);
        assert_eq!(p.health(NpcRank::Elite), 250_000);
        assert_eq!(p.health(NpcRank::Standard), 100_000);
        assert_eq!(p.energy_rates, [6, 4, 1]);
        assert!(Practice::parse("helth 5\n").is_err());
        assert!(Practice::parse("level many\n").is_err());
        assert!(Practice::parse("energy_steps 60\n").is_err());
    }

    #[test]
    fn health_follows_the_rank_ratio_and_rounds_to_five() {
        let p = Practice::default();
        assert_eq!(p.health(NpcRank::Standard), 4_000_000);
        assert_eq!(p.health(NpcRank::Strong), 12_400_000);
        assert_eq!(p.health(NpcRank::Weak), 1_600_000);
        let odd = Practice {
            npc_base_health: 10_473,
            ..Practice::default()
        };
        assert_eq!(odd.health(NpcRank::Standard), 1_047_500);
    }

    #[test]
    fn a_trooper_starts_with_full_energy() {
        let pool = Practice::default().energy_pool(0);
        assert_eq!((pool.current, pool.max), (10_000, 10_000));
        assert_eq!(pool.rate(), 500);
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
        assert_eq!(
            display_name("abl.jedi_knight.blade_barrage"),
            "Blade Barrage"
        );
        assert_eq!(
            display_name("abl.npc.ability.rifle.rifle_shot"),
            "Rifle Shot"
        );
    }

    #[test]
    fn an_unknown_class_gets_the_jedi_knight() {
        assert_eq!(class_kit("trooper").weapon, Weapon::BlasterRifle);
        assert_eq!(class_kit("nobody").class, "jedi_knight");
    }

    #[test]
    fn a_health_threshold_reads_as_a_percentage_or_none() {
        let entry = |threshold: Option<i64>| loadout::Entry {
            health_threshold: threshold,
            ..loadout::Entry::default()
        };
        assert_eq!(threshold_of(&entry(None)), 0);
        assert_eq!(threshold_of(&entry(Some(-1))), 0);
        assert_eq!(threshold_of(&entry(Some(50))), 50);
        assert_eq!(threshold_of(&entry(Some(150))), 100);
    }

    #[test]
    fn each_class_lists_its_disciplines_in_the_options_order() {
        let knight = class_kit("jedi_knight");
        let keys: Vec<&str> = knight.disciplines.iter().map(|d| d.key).collect();
        assert_eq!(keys, vec!["defense", "focus", "vigilance"]);
        assert_eq!(
            knight.disciplines[0].package,
            "apc.jedi_knight.guardian.defense"
        );
        let trooper = class_kit("trooper");
        let keys: Vec<&str> = trooper.disciplines.iter().map(|d| d.key).collect();
        assert_eq!(keys, vec!["plasmatech", "shield_specialist", "tactics"]);
    }
}
