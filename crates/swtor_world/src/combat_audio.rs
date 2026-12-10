//! Verified Wwise combat and locomotion sound event mappings.
//!
//! Every Wwise event name listed here has been verified directly against
//! `swtor_main_bnk_audiodata_1.tor` in the live SWTOR install.

use fmt_swtor::aam;
use fmt_swtor::gom::epp::StepCondition;

use crate::clipset::Weapon;

/// Verified Wwise event names from SWTOR's logic sound banks.
pub const SABER_CLASH: &str = "Play_damage_lightsaber_clash";
pub const SABER_LOCK_LOOP: &str = "Play_cine_weapon_saber_clashloop";
pub const SABER_DEFLECT_1: &str = "Play_impact_saberdeflect_layer1";
pub const SABER_DEFLECT_2: &str = "Play_impact_saberdeflect_layer2";
pub const SABER_IGNITE: &str = "Play_cine_lightsaberactivate_normal_oneoff_01";
pub const SABER_EXTINGUISH: &str = "Play_cine_lightsaberdeactivate_normal_oneoff_01";
pub const SABER_HUM_LOOP: &str = "Play_cine_lightsaberhum_normal_loop_01";
pub const SABER_SWING_RIGHT: &str = "play_weapon_melee_righthand_swing_normal";
pub const SABER_SWING_LEFT: &str = "play_weapon_melee_lefthand_swing_normal";
pub const SABER_WHOOSH_RIGHT: &str = "play_weapon_lightsaber_awesomeness_right";
pub const SABER_WHOOSH_LEFT: &str = "play_weapon_lightsaber_awesomeness_left";
pub const SHIELD_ABSORB: &str = "Play_ability_bountyhunter_interceptorscreen_absorb";
pub const DEFLECTION_CAST: &str = "Play_ability_jediconsular_deflection_cast";
pub const CHOKE_CRUNCH: &str = "Play_ability_sithwarrior_choke_smallcrunch";
pub const CHOKE_VOCAL: &str = "Play_cine_custom_choke_male_medium";
pub const BODYFALL_STONE: &str = "Play_cine_bodyfall_stone_normal_oneoff_01";
pub const BODYFALL_METAL: &str = "Play_cine_bodyfall_metal_normal_oneoff_01";
pub const BODY_LAND: &str = "Play_cine_bodyland_stone_normal_oneoff_01";
pub const FOOTSTEP_RUN: &str = "Play_cine_footstep_runstone_normal_oneoff_01";
pub const FOOTSTEP_WALK: &str = "Play_cine_footstep_walkstone_normal_oneoff_01";
pub const ARMOR_FOLEY: &str = "play_movement_armorfoley";

/// All verified built-in combat and locomotion Wwise events, for startup
/// preloading or live bank verification.
pub const ALL_COMBAT_EVENTS: &[&str] = &[
    SABER_CLASH,
    SABER_LOCK_LOOP,
    SABER_DEFLECT_1,
    SABER_DEFLECT_2,
    SABER_IGNITE,
    SABER_EXTINGUISH,
    SABER_HUM_LOOP,
    SABER_SWING_RIGHT,
    SABER_SWING_LEFT,
    SABER_WHOOSH_RIGHT,
    SABER_WHOOSH_LEFT,
    SHIELD_ABSORB,
    DEFLECTION_CAST,
    CHOKE_CRUNCH,
    CHOKE_VOCAL,
    BODYFALL_STONE,
    BODYFALL_METAL,
    BODY_LAND,
    FOOTSTEP_RUN,
    FOOTSTEP_WALK,
    ARMOR_FOLEY,
];

/// Combat outcome buckets used to route `epp` script sounds by `IfEffResult`
/// and `IfDeathBlow` step conditions instead of playing every step unconditionally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutcomeBucket {
    /// Unconditional caster/use sound.
    Cast,
    /// Normal hit or heal landing sound.
    Hit,
    /// Critical hit sound.
    Crit,
    /// Melee parry / clash sound.
    Parry,
    /// Ranged blaster deflection sound.
    Deflect,
    /// Dodge / miss sound.
    Dodge,
    /// Force or tech resist / immune sound.
    Resist,
    /// Killing blow sound (`IfDeathBlow`).
    DeathBlow,
}

/// Classifies an `epp` script step's `effAppearanceConditions` into an
/// [`OutcomeBucket`]. `default_on_hit` selects between [`OutcomeBucket::Hit`]
/// and [`OutcomeBucket::Cast`] when no outcome condition is present.
pub fn outcome_bucket(conds: &[StepCondition], default_on_hit: bool) -> OutcomeBucket {
    for c in conds {
        if c.kind == 8 {
            return OutcomeBucket::DeathBlow;
        }
        if c.kind == 17 && !c.int_values.is_empty() {
            // effResult enum values from client.gom:
            // 1 = Ok, 3 = Resisted, 10 = Immune, 30 = Miss, 31 = Parry,
            // 32 = Crit, 53 = Deflect, 62 = Dodge.
            let has = |id: i64| c.int_values.contains(&id);
            if has(53) && !has(1) {
                return OutcomeBucket::Deflect;
            }
            if has(31) && !has(1) {
                return OutcomeBucket::Parry;
            }
            if (has(62) || has(30)) && !has(1) {
                return OutcomeBucket::Dodge;
            }
            if (has(3) || has(10)) && !has(1) {
                return OutcomeBucket::Resist;
            }
            if has(32) && !has(1) {
                return OutcomeBucket::Crit;
            }
        }
    }
    if default_on_hit {
        OutcomeBucket::Hit
    } else {
        OutcomeBucket::Cast
    }
}

/// Returns the Wwise event name and relative gain `(event, gain)` to play for
/// a discrete clip event from `anim_library.mph` (`am_humanoid.xml` `<events>`).
pub fn clip_event_sound(event_id: u32, weapon: Weapon) -> Option<(&'static str, f32)> {
    let is_blade = matches!(weapon, Weapon::Saber | Weapon::DualSaber | Weapon::Staff);
    match event_id {
        aam::FS_LEFT_TOE_RUN | aam::FS_RIGHT_TOE_RUN => Some((FOOTSTEP_RUN, 0.25)),
        aam::FS_LEFT_TOE_WALK | aam::FS_RIGHT_TOE_WALK => Some((FOOTSTEP_WALK, 0.16)),
        aam::LAND => Some((BODY_LAND, 0.30)),
        aam::ARMOR_MOVEMENT_FOLEY | aam::SFX_ROLL => Some((ARMOR_FOLEY, 0.14)),
        aam::RIGHT_WEAPON_ON | aam::LEFT_WEAPON_ON if is_blade => Some((SABER_IGNITE, 0.75)),
        aam::RIGHT_WEAPON_OFF | aam::LEFT_WEAPON_OFF if is_blade => Some((SABER_EXTINGUISH, 0.70)),
        aam::RIGHT_WEAPON_SWING_START | aam::RIGHT_WEAPON_SLOW_SWING_START if is_blade => {
            Some((SABER_SWING_RIGHT, 0.55))
        }
        aam::LEFT_WEAPON_SWING_START | aam::LEFT_WEAPON_SLOW_SWING_START if is_blade => {
            Some((SABER_SWING_LEFT, 0.55))
        }
        aam::RIGHT_WEAPON_HANDLING_FOLEY
        | aam::LEFT_WEAPON_HANDLING_FOLEY
        | aam::SFX_WEAPON_MOVEMENT_FOLEY => Some((ARMOR_FOLEY, 0.22)),
        aam::SOUND_BODYFALL_TORSO | aam::SOUND_BODYFALL_HEAD_ARMS | aam::SOUND_BODYFALL_LEGS => {
            Some((BODYFALL_STONE, 0.65))
        }
        aam::SOUND_RIGHT_WEAPON_FALL | aam::SOUND_LEFT_WEAPON_FALL => Some((BODYFALL_METAL, 0.45)),
        aam::SOUND_CHOKE => Some((CHOKE_VOCAL, 0.75)),
        _ => None,
    }
}

/// Returns fallback Wwise sound events `(event, gain)` for a combat defense
/// outcome when the ability's own `epp` script does not supply an outcome-gated
/// sound.
pub fn defence_outcome_sounds(
    defender_weapon: Weapon,
    ranged: bool,
    blocked: bool,
) -> Vec<(&'static str, f32)> {
    let is_blade = matches!(
        defender_weapon,
        Weapon::Saber | Weapon::DualSaber | Weapon::Staff
    );
    if blocked {
        if is_blade {
            return vec![(SABER_CLASH, 0.85), (SHIELD_ABSORB, 0.55)];
        }
        return vec![(SHIELD_ABSORB, 0.80)];
    }
    if ranged && is_blade {
        vec![(SABER_DEFLECT_1, 0.85), (SABER_DEFLECT_2, 0.75)]
    } else if is_blade {
        vec![(SABER_CLASH, 0.85)]
    } else {
        vec![(ARMOR_FOLEY, 0.45)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cond(kind: i64, int_values: Vec<i64>) -> StepCondition {
        StepCondition {
            kind,
            var_name: None,
            values: Vec::new(),
            int_values,
            float_values: Vec::new(),
            ints: Vec::new(),
            int_lists: Vec::new(),
            bools: Vec::new(),
        }
    }

    #[test]
    fn classifies_epp_outcome_conditions() {
        assert_eq!(outcome_bucket(&[], false), OutcomeBucket::Cast);
        assert_eq!(outcome_bucket(&[], true), OutcomeBucket::Hit);
        assert_eq!(
            outcome_bucket(&[cond(8, vec![])], true),
            OutcomeBucket::DeathBlow
        );
        assert_eq!(
            outcome_bucket(&[cond(17, vec![53])], true),
            OutcomeBucket::Deflect
        );
        assert_eq!(
            outcome_bucket(&[cond(17, vec![31])], true),
            OutcomeBucket::Parry
        );
        assert_eq!(
            outcome_bucket(&[cond(17, vec![62])], true),
            OutcomeBucket::Dodge
        );
        assert_eq!(
            outcome_bucket(&[cond(17, vec![3])], true),
            OutcomeBucket::Resist
        );
        assert_eq!(
            outcome_bucket(&[cond(17, vec![32])], true),
            OutcomeBucket::Crit
        );
        assert_eq!(
            outcome_bucket(&[cond(17, vec![1, 32])], true),
            OutcomeBucket::Hit
        );
    }

    #[test]
    fn maps_clip_events_and_defence_outcomes() {
        assert_eq!(
            clip_event_sound(aam::FS_LEFT_TOE_RUN, Weapon::Saber),
            Some((FOOTSTEP_RUN, 0.25))
        );
        assert_eq!(
            clip_event_sound(aam::RIGHT_WEAPON_ON, Weapon::Saber),
            Some((SABER_IGNITE, 0.75))
        );
        assert_eq!(clip_event_sound(aam::RIGHT_WEAPON_ON, Weapon::Rifle), None);
        assert_eq!(
            clip_event_sound(aam::SOUND_BODYFALL_TORSO, Weapon::Rifle),
            Some((BODYFALL_STONE, 0.65))
        );
        assert_eq!(
            defence_outcome_sounds(Weapon::Saber, true, false),
            vec![(SABER_DEFLECT_1, 0.85), (SABER_DEFLECT_2, 0.75)]
        );
        assert_eq!(
            defence_outcome_sounds(Weapon::Saber, false, false),
            vec![(SABER_CLASH, 0.85)]
        );
    }
}
