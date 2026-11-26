//! SWTOR stats as the numbers KJK's combat reads.
//!
//! KJK's real-time combat keeps KOTOR's numbers (`docs/COMBAT.md`, "A
//! hit"): the share of a blow that lands is `p = (21 + AB − defence) / 20`
//! (held to 5–95%), Strength adds to melee damage, Dexterity to defence up
//! to the armour's cap, a weapon crits on its threat range with its
//! multiplier, and items guard each damage type in percent. This module
//! works out the fields of `sim::combat::sheet::Sheet` (and the weapon's)
//! that give a SWTOR character the same expected results, so that KJK's
//! combat code and rulebook stay as they are.
//!
//! The mapping:
//!
//! | SWTOR | KJK |
//! |---|---|
//! | Endurance / max health | `max_hp` (Constitution stays 10) |
//! | Mastery | Strength (melee) or Dexterity (ranged); Wisdom and Charisma for Force users |
//! | Power | the weapon's damage bonus (and ranged Mastery, which KOTOR's DEX does not add to damage) |
//! | Accuracy, Defense | attack and defence, so that `p` is accuracy − defense |
//! | Critical chance and size | the weapon's threat range and multiplier |
//! | Alacrity | a pace, for the attack cadence and cooldowns |
//! | Armor rating | immunity in percent against kinetic (bludgeoning, piercing, slashing) and energy |
//! | Force pool | `max_fp` |
//!
//! Internal and elemental damage ignore armour in SWTOR: give those blows a
//! damage type that the armour's immunity leaves alone.
//!
//! Every coefficient is in [`Calibration`]; its defaults are placeholders
//! to tune against a test fight (hits to kill, damage per hit), as KJK's
//! `kjk combat worked` checks KOTOR's fights.

/// `Ability` order in KJK (`sim::combat::sheet::Ability`).
pub const STRENGTH: usize = 0;
pub const DEXTERITY: usize = 1;
pub const CONSTITUTION: usize = 2;
pub const INTELLIGENCE: usize = 3;
pub const WISDOM: usize = 4;
pub const CHARISMA: usize = 5;

/// KOTOR's damage type rows (`sim::combat::sheet::type_rows`).
pub const BLUDGEONING: usize = 0;
pub const PIERCING: usize = 1;
pub const SLASHING: usize = 2;
pub const ENERGY: usize = 12;
/// `sim::combat::sheet::DAMAGE_TYPES`.
pub const DAMAGE_TYPES: usize = 13;

/// How the character's main weapon delivers its blows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Melee,
    Ranged,
}

/// A SWTOR character's stats, as the character sheet shows them
/// (percentages already worked out from ratings: [`diminishing`] does
/// that where only a rating is known).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwtorStats {
    pub level: u8,
    pub delivery: Delivery,
    pub force_user: bool,
    /// Maximum health.
    pub max_health: f32,
    pub mastery: f32,
    pub power: f32,
    /// Chance to hit before the target's defense, percent (100 is SWTOR's
    /// base for weapon attacks).
    pub accuracy_percent: f32,
    /// Chance to avoid a weapon attack, percent.
    pub defense_percent: f32,
    /// Critical chance, percent.
    pub critical_percent: f32,
    /// What a critical adds, percent (50 is half again).
    pub critical_bonus_percent: f32,
    /// Activation speed, percent.
    pub alacrity_percent: f32,
    /// Damage reduction from armour, percent (kinetic and energy).
    pub damage_reduction_percent: f32,
    /// The Force pool, for a Force user.
    pub force_pool: f32,
}

/// How a SWTOR critical becomes KOTOR's threat range and multiplier, whose
/// steps are coarse (5% of a d20, and whole multiples).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CritModel {
    /// Keep the average damage crits add: a ×2 multiplier, its threat
    /// range sized so that chance × extra matches SWTOR's. Crits come as
    /// often as their size allows, so smaller SWTOR crits come less often.
    KeepAverage,
    /// Keep the chance (in 5% steps), the multiplier rounded.
    KeepChance,
}

/// Every coefficient of the mapping. The defaults are placeholders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibration {
    /// KOTOR hit points per SWTOR health point (SWTOR's thousands become
    /// KOTOR's tens or hundreds).
    pub hp_per_health: f32,
    /// KOTOR Force points per point of the SWTOR Force pool.
    pub fp_per_force: f32,
    /// Ability score points per point of Mastery, before the level's
    /// share: Mastery grows with level, so its score is Mastery ÷ level ×
    /// this.
    pub score_per_mastery_per_level: f32,
    /// Base attack bonus per level (KOTOR's Jedi classes give 1).
    pub bab_per_level: f32,
    /// Weapon damage bonus per point of Power, and of ranged Mastery, per
    /// level (the same level share as above).
    pub damage_per_power_per_level: f32,
    pub critical_model: CritModel,
    /// The highest ability score the mapping gives.
    pub score_cap: u8,
}

impl Default for Calibration {
    fn default() -> Calibration {
        Calibration {
            hp_per_health: 0.02,
            fp_per_force: 1.0,
            score_per_mastery_per_level: 0.12,
            bab_per_level: 1.0,
            damage_per_power_per_level: 0.05,
            critical_model: CritModel::KeepAverage,
            score_cap: 40,
        }
    }
}

/// The KJK numbers for a SWTOR character. Copy each into its field:
/// `abilities`, `level`, `bab`, `max_hp`, `max_fp`, `defence` and `attack`
/// onto the `Sheet`; `crit_threat`, `crit_mult` and `damage_bonus` onto
/// its main `Weapon` (adding to the weapon's own); `immunity` into its
/// `Guards`; `pace_percent` wherever the cadence and cooldowns are scaled.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetFields {
    pub abilities: [u8; 6],
    pub level: u8,
    pub bab: u8,
    pub max_hp: u16,
    pub max_fp: u16,
    /// `Sheet::defence`: what defence needs beyond 10 + the Dexterity
    /// modifier (no armour cap assumed) to reach SWTOR's defense.
    pub defence: i8,
    /// `Sheet::attack`: what the attack bonus needs beyond the base attack
    /// bonus and the delivery's ability modifier to reach SWTOR's accuracy.
    pub attack: i8,
    pub crit_threat: u8,
    pub crit_mult: u8,
    pub damage_bonus: i8,
    pub immunity: [i8; DAMAGE_TYPES],
    pub pace_percent: u16,
}

/// KOTOR's ability modifier.
pub fn modifier(score: u8) -> i32 {
    (i32::from(score) - 10).div_euclid(2)
}

/// The attack bonus and defence KJK's margin needs for `accuracy` against
/// `defense` (both percent): `p = (21 + AB − D) / 20` equals accuracy −
/// defense when AB is 20 × accuracy − 11 and D is 10 + 20 × defense.
pub fn margin_targets(accuracy_percent: f32, defense_percent: f32) -> (i32, i32) {
    let ab = (20.0 * accuracy_percent / 100.0 - 11.0).round() as i32;
    let defence = (10.0 + 20.0 * defense_percent / 100.0).round() as i32;
    (ab, defence)
}

/// KJK's share of a blow that lands (`docs/COMBAT.md`, "A hit").
pub fn landing_share(attack_bonus: i32, defence: i32) -> f32 {
    ((21 + attack_bonus - defence) as f32 / 20.0).clamp(0.05, 0.95)
}

/// The threat range (faces of the d20 that crit) and multiplier for a
/// critical chance and size.
pub fn critical(chance_percent: f32, bonus_percent: f32, model: CritModel) -> (u8, u8) {
    match model {
        CritModel::KeepAverage => {
            // Extra damage per blow on average: chance × bonus. With a ×2
            // multiplier a crit adds 100%, so the range covers chance ×
            // bonus ÷ 100 of the die, in 5% faces.
            let extra = chance_percent * bonus_percent / 100.0;
            ((extra / 5.0).round().clamp(1.0, 20.0) as u8, 2)
        }
        CritModel::KeepChance => {
            let threat = (chance_percent / 5.0).round().clamp(1.0, 20.0) as u8;
            let mult = (1.0 + bonus_percent / 100.0).round().clamp(2.0, 5.0) as u8;
            (threat, mult)
        }
    }
}

/// SWTOR's diminishing returns, rating to percent, in the shape its early
/// community formulas take: `cap × (1 − (1 − 0.01 ÷ cap)^((rating ÷
/// level) ÷ coefficient))`, with `cap` and the result as fractions of 1 and
/// the level at least `level_floor`. [verify] the constants for the build
/// you read: they changed with the level cap.
pub fn diminishing(rating: f32, level: u8, cap: f32, coefficient: f32, level_floor: u8) -> f32 {
    let level = f32::from(level.max(level_floor).max(1));
    let cap = cap.max(1e-6);
    let base = (1.0 - 0.01 / cap).max(0.0);
    100.0 * cap * (1.0 - base.powf((rating.max(0.0) / level) / coefficient.max(1e-6)))
}

/// Damage reduction from an armour rating, percent, in the early community
/// formula's shape: `armor ÷ (armor + per_level × level + constant)`.
/// [verify] against the build's `cbtArmorPerLevel` table, which likely
/// replaces it.
pub fn armour_reduction(armor: f32, level: u8, per_level: f32, constant: f32) -> f32 {
    let armor = armor.max(0.0);
    100.0 * armor / (armor + per_level * f32::from(level) + constant).max(1e-6)
}

/// SWTOR's NPC ranks (from the NPC classification and `npp` packages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NpcRank {
    Weak,
    Standard,
    Strong,
    Elite,
    Champion,
    Boss,
}

impl NpcRank {
    /// How much health a rank has against a standard enemy of its level.
    /// Placeholders, to tune with the rest.
    pub fn health_multiplier(self) -> f32 {
        match self {
            NpcRank::Weak => 0.5,
            NpcRank::Standard => 1.0,
            NpcRank::Strong => 2.0,
            NpcRank::Elite => 4.0,
            NpcRank::Champion => 8.0,
            NpcRank::Boss => 12.0,
        }
    }
}

fn clamp_i8(v: f32) -> i8 {
    v.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8
}

fn clamp_u16(v: f32) -> u16 {
    v.round().clamp(0.0, f32::from(u16::MAX)) as u16
}

/// The KJK numbers for `stats`.
pub fn sheet_fields(stats: &SwtorStats, calibration: &Calibration) -> SheetFields {
    let level = stats.level.max(1);
    let per_level = 1.0 / f32::from(level);
    let mastery_score = {
        let score =
            10.0 + stats.mastery.max(0.0) * per_level * calibration.score_per_mastery_per_level;
        score.round().clamp(3.0, f32::from(calibration.score_cap)) as u8
    };

    let mut abilities = [10u8; 6];
    let primary = match stats.delivery {
        Delivery::Melee => STRENGTH,
        Delivery::Ranged => DEXTERITY,
    };
    abilities[primary] = mastery_score;
    if stats.force_user {
        abilities[WISDOM] = mastery_score;
        abilities[CHARISMA] = mastery_score;
    }
    let _ = (CONSTITUTION, INTELLIGENCE); // stay at 10: health is set directly

    let bab = (f32::from(level) * calibration.bab_per_level)
        .round()
        .clamp(0.0, 255.0) as u8;
    let (ab_target, defence_target) = margin_targets(stats.accuracy_percent, stats.defense_percent);
    // KJK adds the delivery's modifier to the attack bonus (STR melee, DEX
    // ranged) and DEX to defence: take them back out, so Mastery changes
    // damage only, as in SWTOR.
    let attack = ab_target - i32::from(bab) - modifier(abilities[primary]);
    let defence = defence_target - 10 - modifier(abilities[DEXTERITY]);

    let (crit_threat, crit_mult) = critical(
        stats.critical_percent,
        stats.critical_bonus_percent,
        calibration.critical_model,
    );

    // KOTOR adds STR to melee damage already; ranged Mastery has no such
    // way in, so it joins Power here.
    let damage_points = stats.power.max(0.0)
        + match stats.delivery {
            Delivery::Melee => 0.0,
            Delivery::Ranged => stats.mastery.max(0.0),
        };
    let damage_bonus = clamp_i8(damage_points * per_level * calibration.damage_per_power_per_level);

    let reduction = clamp_i8(stats.damage_reduction_percent.clamp(0.0, 100.0));
    let mut immunity = [0i8; DAMAGE_TYPES];
    for row in [BLUDGEONING, PIERCING, SLASHING, ENERGY] {
        immunity[row] = reduction;
    }

    SheetFields {
        abilities,
        level,
        bab,
        max_hp: clamp_u16(stats.max_health * calibration.hp_per_health).max(1),
        max_fp: if stats.force_user {
            clamp_u16(stats.force_pool * calibration.fp_per_force)
        } else {
            0
        },
        defence: clamp_i8(defence as f32),
        attack: clamp_i8(attack as f32),
        crit_threat,
        crit_mult,
        damage_bonus,
        immunity,
        pace_percent: clamp_u16(100.0 + stats.alacrity_percent.max(0.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knight() -> SwtorStats {
        SwtorStats {
            level: 10,
            delivery: Delivery::Melee,
            force_user: true,
            max_health: 4200.0,
            mastery: 220.0,
            power: 60.0,
            accuracy_percent: 100.0,
            defense_percent: 12.0,
            critical_percent: 20.0,
            critical_bonus_percent: 50.0,
            alacrity_percent: 3.0,
            damage_reduction_percent: 30.0,
            force_pool: 100.0,
        }
    }

    /// The attack bonus KJK totals for a sheet: base, the delivery's
    /// modifier and the sheet's own attack.
    fn kjk_attack_bonus(f: &SheetFields, delivery: Delivery) -> i32 {
        let ability = match delivery {
            Delivery::Melee => STRENGTH,
            Delivery::Ranged => DEXTERITY,
        };
        i32::from(f.bab) + modifier(f.abilities[ability]) + i32::from(f.attack)
    }

    fn kjk_defence(f: &SheetFields) -> i32 {
        10 + modifier(f.abilities[DEXTERITY]) + i32::from(f.defence)
    }

    #[test]
    fn landing_share_is_accuracy_less_defense() {
        for (acc, def) in [(100.0, 10.0), (100.0, 25.0), (110.0, 30.0), (95.0, 5.0)] {
            let (ab, d) = margin_targets(acc, def);
            let want = ((acc - def) / 100.0f32).clamp(0.05, 0.95);
            assert!((landing_share(ab, d) - want).abs() < 0.026, "{acc} {def}");
        }
    }

    #[test]
    fn mastery_changes_damage_not_the_landing_share() {
        let cal = Calibration::default();
        for delivery in [Delivery::Melee, Delivery::Ranged] {
            let mut weak = knight();
            weak.delivery = delivery;
            weak.mastery = 50.0;
            let mut strong = weak;
            strong.mastery = 900.0;
            let (a, b) = (sheet_fields(&weak, &cal), sheet_fields(&strong, &cal));
            assert_eq!(
                kjk_attack_bonus(&a, delivery),
                kjk_attack_bonus(&b, delivery),
                "{delivery:?}"
            );
            assert_eq!(kjk_defence(&a), kjk_defence(&b), "{delivery:?}");
            match delivery {
                Delivery::Melee => assert!(b.abilities[STRENGTH] > a.abilities[STRENGTH]),
                Delivery::Ranged => assert!(b.damage_bonus > a.damage_bonus),
            }
        }
    }

    #[test]
    fn sheet_reaches_the_targets() {
        let s = knight();
        let f = sheet_fields(&s, &Calibration::default());
        let (ab, d) = margin_targets(s.accuracy_percent, s.defense_percent);
        assert_eq!(kjk_attack_bonus(&f, Delivery::Melee), ab);
        assert_eq!(kjk_defence(&f), d);
        assert_eq!(f.abilities[WISDOM], f.abilities[STRENGTH]);
        assert_eq!(f.abilities[CONSTITUTION], 10);
        assert_eq!(f.max_hp, 84);
        assert_eq!(f.max_fp, 100);
        assert_eq!(f.immunity[SLASHING], 30);
        assert_eq!(f.immunity[ENERGY], 30);
        assert_eq!(f.immunity[8], 0, "fire (elemental) is not reduced");
        assert_eq!(f.pace_percent, 103);
    }

    #[test]
    fn crit_keeps_the_average_extra_damage() {
        // 20% chance of +50% is +10% on average: two faces of a ×2 crit.
        assert_eq!(critical(20.0, 50.0, CritModel::KeepAverage), (2, 2));
        assert_eq!(critical(30.0, 100.0, CritModel::KeepAverage), (6, 2));
        // Keeping the chance instead: four faces, ×2 (1.5 rounds up).
        assert_eq!(critical(20.0, 50.0, CritModel::KeepChance), (4, 2));
        // Never less than a natural 20.
        assert_eq!(critical(1.0, 10.0, CritModel::KeepAverage).0, 1);
    }

    #[test]
    fn non_force_users_have_no_force_points() {
        let mut s = knight();
        s.force_user = false;
        let f = sheet_fields(&s, &Calibration::default());
        assert_eq!(f.max_fp, 0);
        assert_eq!(f.abilities[WISDOM], 10);
    }

    #[test]
    fn diminishing_returns_rise_toward_the_cap() {
        let at = |rating| diminishing(rating, 50, 0.3, 0.45, 20);
        assert_eq!(at(0.0), 0.0);
        assert!(at(100.0) < at(400.0));
        assert!(at(400.0) - at(300.0) < at(100.0) - at(0.0));
        assert!(at(1e6) <= 30.0 + 1e-3);
    }

    #[test]
    fn armour_reduction_rises_and_stays_under_100() {
        assert_eq!(armour_reduction(0.0, 50, 240.0, 800.0), 0.0);
        let a = armour_reduction(3000.0, 50, 240.0, 800.0);
        let b = armour_reduction(6000.0, 50, 240.0, 800.0);
        assert!(a < b && b < 100.0);
        // 3000 / (3000 + 240 × 50 + 800)
        assert!((a - 18.987).abs() < 0.01, "{a}");
    }

    #[test]
    fn modifier_rounds_down_like_kotor() {
        assert_eq!(modifier(10), 0);
        assert_eq!(modifier(11), 0);
        assert_eq!(modifier(9), -1);
        assert_eq!(modifier(18), 4);
    }
}
