//! How an attack lands, as SWTOR resolves it (§0 of DESIGN.md: faithful
//! first). The final numbers were the game's servers', so the order of
//! rolls and the base values here come from documented community testing;
//! each is marked [verify] until checked against the game's own data or
//! careful measurement.
//!
//! 1. **Hit.** Weapon attacks (melee, ranged) roll accuracy against the
//!    target's defence; Force and tech attacks roll only against a resist
//!    chance (none, without a buff that grants it). Accuracy over 100%
//!    eats into defence or resist. Periodic ticks don't roll to hit.
//! 2. **Critical**, if the ability can crit: the attacker's critical
//!    chance; a critical adds the attacker's surge.
//! 3. **Shield**, if the hit didn't crit and the target has a shield: the
//!    target's shield chance; a shielded hit loses the absorb share.
//!    [verify: whether a critical can also be shielded, and which attack
//!    types shields apply to.]
//! 4. **Armour** cuts kinetic and energy damage; internal and elemental
//!    damage ignore it.
//!
//! All shares are in tenths of a percent (per mille) and rolls are integer,
//! so every peer computes the same result from the same seed.

use swtor_prep::combat::Centi;

/// What kind of attack an ability makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Attack {
    #[default]
    Melee,
    Ranged,
    Force,
    Tech,
}

impl Attack {
    /// Weapon attacks can be defended against; Force and tech only resisted.
    pub fn is_weapon(self) -> bool {
        matches!(self, Attack::Melee | Attack::Ranged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DamageType {
    #[default]
    Kinetic,
    Energy,
    Internal,
    Elemental,
}

impl DamageType {
    pub fn armour_applies(self) -> bool {
        matches!(self, DamageType::Kinetic | DamageType::Energy)
    }
}

/// A unit's combat statistics, in per mille (1000 = 100%), except the two
/// bonuses, which are in hundredths of a point (`Centi`) as health is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub accuracy: i32,
    /// Chance to avoid a weapon attack.
    pub defence: i32,
    /// Chance to resist a Force or tech attack.
    pub resist: i32,
    pub crit: i32,
    /// Extra damage on a critical: 500 is +50%.
    pub surge: i32,
    /// Chance to shield a hit (0 without a shield).
    pub shield: i32,
    /// Share of a shielded hit absorbed.
    pub absorb: i32,
    /// Share of kinetic and energy damage removed by armour.
    pub armour: i32,
    /// Chance that a weapon attack on it only glances
    /// (`rtg.glance_chance`): no critical, and `tuning::GLANCE_CUT` less.
    pub glance: i32,
    /// What abilities add on top of their standard-health share.
    pub bonus_damage: Centi,
    /// The same for heals.
    pub bonus_healing: Centi,
}

impl Stats {
    /// A player character with no gear bonuses. [verify] 100% accuracy,
    /// 5% defence, 5% critical chance, +50% surge.
    pub const PLAYER: Stats = Stats {
        accuracy: 1000,
        defence: 50,
        resist: 0,
        crit: 50,
        surge: 500,
        shield: 0,
        absorb: 0,
        armour: 0,
        glance: 0,
        bonus_damage: 0,
        bonus_healing: 0,
    };

    /// A standard enemy: 100% accuracy and the install's own avoidance,
    /// 5% against a weapon attack and 5% against a tech or Force one. Both
    /// come from the client rather than from a guess: `cbtMeleeChance`,
    /// `cbtRangeChance`, `cbtTechChance` and `cbtForceChance` in
    /// `cbtShieldPerLevel` hold 0.05 at every level and every shield tier.
    /// No NPC record names a shield, so the shield chance stays 0 here, and
    /// nothing in the install carries a crit chance for an NPC.
    pub const STANDARD_ENEMY: Stats = Stats {
        accuracy: 1000,
        defence: 50,
        resist: 50,
        crit: 50,
        surge: 500,
        shield: 0,
        absorb: 0,
        armour: 0,
        glance: 0,
        bonus_damage: 0,
        bonus_healing: 0,
    };
}

impl Default for Stats {
    fn default() -> Self {
        Stats::PLAYER
    }
}

/// Armour's damage reduction, in per mille, from an armour rating and the
/// attacker's level: rating / (rating + 240 x level + 800), the commonly
/// cited formula. [verify]
pub fn armour_reduction(rating: i64, level: i64) -> i32 {
    if rating <= 0 {
        return 0;
    }
    (rating * 1000 / (rating + 240 * level + 800)) as i32
}

/// An ability's direct damage before the attack roll, from its numbers in
/// the game's data (`fmt_swtor::gom::known::Damage`): the commonly cited
/// formula, coefficient x bonus damage + standard-health share x standard
/// health + (1 + amount modifier) x weapon damage. The amount modifier
/// scales the weapon's part only, and at -1 or below removes it. Standard
/// health is a per-level table, bonus damage comes from the attacker's
/// stats and the weapon's damage from the weapon table
/// (`cbtWeaponPerLevelPrototype`); `weapon_min..weapon_max` is 0 for an
/// ability that strikes with no weapon. `roll` picks between each range's
/// minimum and maximum, 0..=1000. [verify] the rounding against the game.
#[allow(clippy::too_many_arguments)]
pub fn ability_damage(
    coefficient: f32,
    standard_health_min: f32,
    standard_health_max: f32,
    amount_modifier: f32,
    bonus_damage: f32,
    standard_health: f32,
    weapon_min: f32,
    weapon_max: f32,
    roll: i32,
) -> Centi {
    let t = roll.clamp(0, 1000) as f32 / 1000.0;
    let share = standard_health_min + (standard_health_max - standard_health_min) * t;
    // NPC attacks carry -1 with a standard-health share (Hilt Strike, Rifle
    // Shot): no weapon part, the share alone.
    let weapon = if amount_modifier <= -1.0 {
        0.0
    } else {
        (1.0 + amount_modifier) * (weapon_min + (weapon_max - weapon_min) * t)
    };
    let raw = coefficient * bonus_damage + share * standard_health + weapon;
    (raw * 100.0).round() as Centi
}

#[cfg(test)]
mod ability_damage_tests {
    use super::*;

    #[test]
    fn an_amount_modifier_of_minus_one_keeps_the_share() {
        // Hilt Strike: coefficient 1, share 0.09..0.115, modifier -1.
        let low = ability_damage(1.0, 0.09, 0.115, -1.0, 0.0, 10_000.0, 500.0, 900.0, 0);
        let high = ability_damage(1.0, 0.09, 0.115, -1.0, 0.0, 10_000.0, 500.0, 900.0, 1000);
        assert_eq!((low, high), (90_000, 115_000), "-1 drops the weapon");
    }

    #[test]
    fn the_amount_modifier_scales_only_the_weapon() {
        // Slash: share 0.1 of 10,000 and a 100..200 weapon at +8%.
        assert_eq!(
            ability_damage(1.66, 0.1, 0.1, 0.08, 0.0, 10_000.0, 100.0, 200.0, 0),
            100_000 + 10_800
        );
        assert_eq!(
            ability_damage(1.66, 0.1, 0.1, 0.08, 0.0, 10_000.0, 100.0, 200.0, 1000),
            100_000 + 21_600
        );
        // Bonus damage is never scaled by it.
        assert_eq!(
            ability_damage(1.0, 0.0, 0.0, -0.5, 1_000.0, 10_000.0, 100.0, 100.0, 0),
            100_000 + 5_000
        );
    }
}

/// An ability's healing before the roll, from its numbers in the game's
/// data: coefficient x bonus healing + standard-health share x standard
/// health. A heal has no amount modifier and no weapon, so the damage
/// formula's other terms do not apply. `roll` picks between the share's
/// minimum and maximum, 0..=1000. [verify] the formula against the game.
pub fn ability_healing(
    coefficient: f32,
    standard_health_min: f32,
    standard_health_max: f32,
    bonus_healing: f32,
    standard_health: f32,
    roll: i32,
) -> Centi {
    let share = standard_health_min
        + (standard_health_max - standard_health_min) * (roll.clamp(0, 1000) as f32 / 1000.0);
    ((coefficient * bonus_healing + share * standard_health) * 100.0).round() as Centi
}

/// A character sheet ([`swtor_prep::stats::Sheet`]) as the percentages an
/// attack's resolution reads, in per mille.
pub fn stats_from_sheet(sheet: &swtor_prep::stats::Sheet) -> Stats {
    let per_mille = |percent: f32| (percent * 10.0).round() as i32;
    Stats {
        accuracy: per_mille(sheet.accuracy_percent),
        defence: per_mille(sheet.defence_percent),
        resist: 0,
        crit: per_mille(sheet.crit_percent),
        surge: per_mille(sheet.surge_percent),
        shield: per_mille(sheet.shield_percent),
        absorb: per_mille(sheet.absorb_percent),
        armour: per_mille(sheet.damage_reduction_percent),
        glance: 0,
        bonus_damage: (sheet.bonus_damage * 100.0).round() as Centi,
        bonus_healing: (sheet.bonus_healing * 100.0).round() as Centi,
    }
}

/// A heal as the world resolves it: the ability's own numbers through
/// [`ability_healing`] with the caster's bonus healing, a roll inside the
/// ability's range, and a critical when the caster's critical chance says
/// so (a critical adds their surge). Heals never roll to hit, are never
/// shielded and lose nothing to armour. [verify] that a heal can crit, and
/// that nothing cuts it.
pub fn heal(
    coefficient: f32,
    standard_health_min: f32,
    standard_health_max: f32,
    standard_health: f32,
    stats: &Stats,
    rng: &mut Rng,
) -> (Centi, bool) {
    let roll = (rng.next_u64() % 1001) as i32;
    let base = ability_healing(
        coefficient,
        standard_health_min,
        standard_health_max,
        stats.bonus_healing as f32 / 100.0,
        standard_health,
        roll,
    );
    if rng.chance(stats.crit) {
        (base * (1000 + i64::from(stats.surge)) / 1000, true)
    } else {
        (base, false)
    }
}

/// A small, fast, seedable random number generator (SplitMix64). Its state
/// is part of the world, so peers stay in step and replays repeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// True with a chance of `per_mille` in 1000.
    pub fn chance(&mut self, per_mille: i32) -> bool {
        if per_mille <= 0 {
            return false;
        }
        if per_mille >= 1000 {
            return true;
        }
        ((self.next_u64() % 1000) as i32) < per_mille
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// A weapon attack the target defended against (dodge, parry, deflect).
    Defended,
    /// A Force or tech attack the target resisted.
    Resisted,
    Hit {
        amount: Centi,
        critical: bool,
        shielded: bool,
    },
}

/// An attack's description, as its ability gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Strike {
    pub attack: Attack,
    pub damage_type: DamageType,
    pub damage: Centi,
    pub can_crit: bool,
    /// A periodic tick: never rolls to hit. [verify]
    pub periodic: bool,
}

/// Resolves one attack. Rolls are drawn in a fixed order, only as needed.
pub fn resolve(s: Strike, attacker: &Stats, target: &Stats, rng: &mut Rng) -> Outcome {
    if !s.periodic {
        // Accuracy over 100% eats into the target's avoidance.
        let over = (attacker.accuracy - 1000).max(0);
        let avoid = if s.attack.is_weapon() {
            target.defence
        } else {
            target.resist
        };
        if rng.chance((avoid - over).max(0)) {
            return if s.attack.is_weapon() {
                Outcome::Defended
            } else {
                Outcome::Resisted
            };
        }
    }
    // A weapon blow can glance off: it cannot crit, and it loses a share.
    let glanced = s.attack.is_weapon() && !s.periodic && rng.chance(target.glance);
    let critical = !glanced && s.can_crit && rng.chance(attacker.crit);
    let mut amount = s.damage;
    if glanced {
        amount -= amount * crate::tuning::GLANCE_CUT as i64 / 1000;
    }
    if critical {
        amount += amount * attacker.surge as i64 / 1000;
    }
    let shielded = !critical && target.shield > 0 && rng.chance(target.shield);
    if shielded {
        amount -= amount * target.absorb as i64 / 1000;
    }
    if s.damage_type.armour_applies() {
        amount -= amount * target.armour as i64 / 1000;
    }
    Outcome::Hit {
        amount: amount.max(0),
        critical,
        shielded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate(n: u32, mut f: impl FnMut() -> bool) -> i32 {
        ((0..n).filter(|_| f()).count() as u64 * 1000 / n as u64) as i32
    }

    #[test]
    fn weapon_attacks_land_about_accuracy_minus_defence() {
        let mut rng = Rng(7);
        let s = Strike {
            attack: Attack::Melee,
            damage: 1000,
            ..Default::default()
        };
        let landed = rate(20_000, || {
            matches!(
                resolve(s, &Stats::PLAYER, &Stats::STANDARD_ENEMY, &mut rng),
                Outcome::Hit { .. }
            )
        });
        // The install's avoidance is 5%, so 95% of weapon attacks land.
        assert!((935..=965).contains(&landed), "{landed}");
        // 105% accuracy cancels 5% defence, and more never hurts.
        let sharp = Stats {
            accuracy: 1100,
            ..Stats::PLAYER
        };
        let landed = rate(5_000, || {
            matches!(
                resolve(s, &sharp, &Stats::STANDARD_ENEMY, &mut rng),
                Outcome::Hit { .. }
            )
        });
        assert_eq!(landed, 1000);
    }

    #[test]
    fn force_and_tech_ignore_defence() {
        let mut rng = Rng(1);
        let s = Strike {
            attack: Attack::Force,
            damage: 1000,
            ..Default::default()
        };
        // Defence alone, so the enemy's own 5% Force resistance does not
        // stand in for a dodge.
        let dodgy = Stats {
            defence: 900,
            resist: 0,
            ..Stats::STANDARD_ENEMY
        };
        let landed = rate(2_000, || {
            matches!(
                resolve(s, &Stats::PLAYER, &dodgy, &mut rng),
                Outcome::Hit { .. }
            )
        });
        assert_eq!(landed, 1000);
        let resists = Stats {
            resist: 1000,
            ..Stats::STANDARD_ENEMY
        };
        assert_eq!(
            resolve(s, &Stats::PLAYER, &resists, &mut rng),
            Outcome::Resisted
        );
    }

    #[test]
    fn criticals_shields_and_armour() {
        let mut rng = Rng(3);
        let always = Stats {
            crit: 1000,
            ..Stats::PLAYER
        };
        let s = Strike {
            attack: Attack::Tech,
            damage: 1000,
            can_crit: true,
            ..Default::default()
        };
        assert_eq!(
            resolve(s, &always, &Stats::PLAYER, &mut rng),
            Outcome::Hit {
                amount: 1500,
                critical: true,
                shielded: false
            }
        );
        let tank = Stats {
            shield: 1000,
            absorb: 300,
            armour: 400,
            ..Stats::PLAYER
        };
        let never = Stats {
            crit: 0,
            ..Stats::PLAYER
        };
        assert_eq!(
            resolve(s, &never, &tank, &mut rng),
            Outcome::Hit {
                amount: 420,
                critical: false,
                shielded: true
            },
            "1000, 30% absorbed, then 40% armour"
        );
        let internal = Strike {
            damage_type: DamageType::Internal,
            ..s
        };
        assert_eq!(
            resolve(internal, &never, &tank, &mut rng),
            Outcome::Hit {
                amount: 700,
                critical: false,
                shielded: true
            },
            "internal damage ignores armour"
        );
    }

    #[test]
    fn a_glancing_blow_never_crits_and_loses_a_share() {
        let mut rng = Rng(5);
        let always = Stats {
            crit: 1000,
            ..Stats::PLAYER
        };
        let slippery = Stats {
            defence: 0,
            glance: 1000,
            ..Stats::PLAYER
        };
        let blow = Strike {
            attack: Attack::Melee,
            damage: 1000,
            can_crit: true,
            ..Default::default()
        };
        assert_eq!(
            resolve(blow, &always, &slippery, &mut rng),
            Outcome::Hit {
                amount: 1000 - crate::tuning::GLANCE_CUT as i64,
                critical: false,
                shielded: false
            }
        );
        // Force and tech attacks never glance.
        let force = Strike {
            attack: Attack::Force,
            ..blow
        };
        assert!(matches!(
            resolve(force, &always, &slippery, &mut rng),
            Outcome::Hit { critical: true, .. }
        ));
    }

    #[test]
    fn periodic_ticks_never_miss() {
        let mut rng = Rng(9);
        let s = Strike {
            attack: Attack::Melee,
            damage: 100,
            periodic: true,
            ..Default::default()
        };
        let wall = Stats {
            defence: 1000,
            ..Stats::STANDARD_ENEMY
        };
        assert!(matches!(
            resolve(s, &Stats::PLAYER, &wall, &mut rng),
            Outcome::Hit { .. }
        ));
    }

    #[test]
    fn same_seed_same_rolls() {
        let (mut a, mut b) = (Rng(42), Rng(42));
        assert!((0..100).all(|_| a.next_u64() == b.next_u64()));
        assert_ne!(Rng(1).next_u64(), Rng(2).next_u64());
    }

    #[test]
    fn ability_damage_formula() {
        // 1.87 x 1000 bonus + 0.167..0.207 of 10000 standard health.
        // 1,870 + 1,670, no weapon.
        assert_eq!(
            ability_damage(1.87, 0.167, 0.207, 0.01, 1000.0, 10000.0, 0.0, 0.0, 0),
            354_000
        );
        let low = ability_damage(1.87, 0.167, 0.207, 0.01, 1000.0, 10000.0, 0.0, 0.0, 0);
        let high = ability_damage(1.87, 0.167, 0.207, 0.01, 1000.0, 10000.0, 0.0, 0.0, 1000);
        assert!(high > low);
    }

    #[test]
    fn ability_healing_formula() {
        // 1.8 x 500 bonus healing + 0.12..0.14 of 10,000 standard health.
        let low = ability_healing(1.8, 0.12, 0.14, 500.0, 10_000.0, 0);
        let high = ability_healing(1.8, 0.12, 0.14, 500.0, 10_000.0, 1000);
        assert_eq!(low, 210_000);
        assert_eq!(high, 230_000);
        assert!(high > low);
    }

    #[test]
    fn a_sheet_becomes_the_percentages_an_attack_reads() {
        let sheet = swtor_prep::stats::sheet(
            &swtor_prep::stats::Ratings {
                level: 50,
                crit: 400.0,
                surge: 200.0,
                ..swtor_prep::stats::Ratings::default()
            },
            &swtor_prep::stats::Curves::level_50(),
        );
        let stats = stats_from_sheet(&sheet);
        assert_eq!(stats.accuracy, 1000);
        assert_eq!(stats.defence, 50);
        assert_eq!(stats.surge, (sheet.surge_percent * 10.0).round() as i32);
        assert!(stats.crit > 50);
    }

    #[test]
    fn armour_formula() {
        assert_eq!(armour_reduction(0, 50), 0);
        // 8000 armour against a level-50 attacker: 8000 / (8000 + 12000 + 800).
        assert_eq!(armour_reduction(8_000, 50), 384);
    }
}
