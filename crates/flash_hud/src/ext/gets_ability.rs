//! Complete `as.GetsAbility` (25 / 25) and `as.GetsEffect` (4 / 4) query handlers.
//!
//! Every method name and return type was verified against `ui_hud.swf`.

use crate::Value;
use crate::game::GameData;

fn arg_u32(args: &[Value], idx: usize) -> Option<u32> {
    match args.get(idx) {
        Some(Value::Number(n)) if n.is_finite() && *n >= 0.0 => Some(*n as u32),
        Some(Value::String(s)) => s.parse::<u32>().ok(),
        _ => None,
    }
}

/// Handle all 25 `as.GetsAbility` and 4 `as.GetsEffect` queries.
pub fn handle(game: &GameData, name: &str, args: &[Value]) -> Option<Value> {
    // A window that names an ability by its game name (`abl.…`) instead of
    // a slot's number finds it under that name.
    let id = arg_u32(args, 0).or_else(|| match args.first() {
        Some(Value::String(s)) if s.starts_with("abl.") => Some(crate::game::fqn_ability_id(s)),
        _ => None,
    });

    // `as.GetsEffect` (4 / 4)
    match name {
        "getsEffectName" => {
            return Some(Value::String(
                id.and_then(|i| game.effect(i))
                    .map_or_else(String::new, |e| e.name),
            ));
        }
        "getsEffectDescription" => {
            return Some(Value::String(
                id.and_then(|i| game.effect(i))
                    .map_or_else(String::new, |e| e.description),
            ));
        }
        "getsEffectIcon" => {
            return Some(Value::String(
                id.and_then(|i| game.effect(i))
                    .map_or_else(String::new, |e| e.icon),
            ));
        }
        "getsEffectTimeRemaining" => {
            return Some(Value::Number(id.and_then(|i| game.effect(i)).map_or(
                0.0,
                |e| {
                    let now = std::time::Instant::now();
                    e.timer.ends.saturating_duration_since(now).as_secs_f64()
                },
            )));
        }
        _ => {}
    }

    // `as.GetsAbility` (25 / 25)
    let ab = id.and_then(|i| game.ability(i));
    let val = match name {
        "getsAbilityName" => Value::String(ab.map_or_else(String::new, |a| a.name)),
        "getsAbilityIcon" => Value::String(ab.map_or_else(String::new, |a| a.icon)),
        "getsAbilityDescription" | "getsAbilityDescriptionByRank" => {
            Value::String(ab.map_or_else(String::new, |a| a.description))
        }
        "getsAbilityCastTime" => Value::Number(ab.map_or(0.0, |a| a.cast_time)),
        "getsAbilityChannelingTime" => Value::Number(ab.map_or(0.0, |a| a.channel_time)),
        "getsAbilityCooldownDuration" => Value::Number(ab.map_or(0.0, |a| a.cooldown)),
        "getsAbilityCooldownChargeDuration" => Value::Number(ab.map_or(0.0, |a| a.cooldown_charge)),
        "getsAbilityGlobalCooldownDuration" => Value::Number(ab.map_or(0.0, |a| a.gcd)),
        "getsAbilityRangeMin" => Value::Number(ab.map_or(0.0, |a| a.range_min)),
        "getsAbilityRangeMax" => Value::Number(ab.map_or(0.0, |a| a.range_max)),
        "getsAbilityActionPointCost" => Value::Number(ab.map_or(0.0, |a| a.action_point_cost)),
        "getsAbilityEnergyCost" => Value::Number(ab.map_or(0.0, |a| a.energy_cost)),
        "getsAbilityForceCost" => Value::Number(ab.map_or(0.0, |a| a.force_cost)),
        "getsAbilityIsPassive" => Value::Bool(ab.is_some_and(|a| a.is_passive)),
        "getsAbilityIsAutoCast" => Value::Bool(ab.is_some_and(|a| a.is_auto_cast)),
        "getsAbilityIsModal" => Value::Bool(ab.is_some_and(|a| a.is_modal)),
        "getsAbilityHasEffectProcVisuals" => {
            Value::Bool(ab.is_some_and(|a| a.has_effect_proc_visuals))
        }
        "getsMountCanFavorite" => Value::Bool(false),
        "getsAbilityContainerCount" => Value::Number(1.0),
        "getsAbilityLevel" => Value::Number(ab.map_or(0.0, |a| f64::from(a.level))),
        "getsAbilityDamageType" => Value::String(ab.map_or_else(String::new, |a| a.damage_type)),
        "getsAbilityPackageTab" => Value::Number(0.0),
        "getsAbilityPackageName" => Value::String(String::new()),
        "getsAbilityOnEquip" => Value::String(ab.map_or_else(String::new, |a| a.on_equip)),
        // `AbilitiesList` (`ui_hud.swf` sprite 20769) tab and ability list queries.
        "getsAbilityTabNames" => {
            let tabs = game.ability_tabs();
            let mut out = Vec::with_capacity(tabs.len() * 6);
            for tab in tabs {
                out.push(Value::Number(f64::from(tab.id)));
                out.push(Value::String(tab.label));
                out.push(Value::Number(0.0)); // abilityType
                out.push(Value::Null); // favoriteCallback
                out.push(Value::Null); // unfavoriteCallback
                out.push(Value::Null); // isAllFavoritedCallback
            }
            Value::List(out)
        }
        "getsAbilityListByTab" => {
            let want_tab = arg_u32(args, 0).unwrap_or(1);
            let tabs = game.ability_tabs();
            let tab = tabs
                .iter()
                .find(|t| t.id == want_tab)
                .or_else(|| tabs.first());
            let Some(tab) = tab else {
                return Some(Value::List(Vec::new()));
            };
            let mut out = Vec::with_capacity(tab.ability_ids.len() * 14);
            for (idx, &ab_id) in tab.ability_ids.iter().enumerate() {
                out.push(Value::Number(idx as f64));
                out.push(Value::Number(crate::hsl_enums::ICONBUTTONID_TYPE_ABILITY));
                out.push(Value::Number(f64::from(ab_id)));
                out.push(Value::Number(0.0)); // range state
                out.push(Value::Bool(false)); // active
                out.push(Value::Number(f64::from(ab_id))); // timer id
                out.push(Value::Number(0.0));
                out.push(Value::Number(0.0));
                out.push(Value::Number(0.0));
                out.push(Value::Number(0.0));
                out.push(Value::Number(1.0)); // charges
                out.push(Value::Bool(false));
                out.push(Value::Bool(false));
                out.push(Value::Number(1.0)); // owner id
            }
            Value::List(out)
        }
        // `IconButtonIdBase.updateIBData` hands this to
        // `IconButtonIdAbility.parseData(data, 1)`, which reads from the
        // second value on: the ability's id, then a quick slot's range
        // state, in use, timer, charge timer, quantity, max quantity,
        // container, rank, queued, auto-cast and owner. The button then asks
        // `GetsAbility` for the icon and name by that id. An unknown ability
        // answers an empty list, which leaves the button empty.
        "getsAbilityIconData" => match (id, ab) {
            (Some(id), Some(_)) => {
                let id = Value::Number(f64::from(id));
                Value::List(vec![
                    id.clone(),
                    id,
                    Value::Number(0.0),
                    Value::Bool(false),
                    Value::Number(0.0),
                    Value::Number(0.0),
                    Value::Number(0.0),
                    Value::Number(0.0),
                    Value::Number(0.0),
                    Value::Number(1.0),
                    Value::Bool(false),
                    Value::Bool(false),
                    Value::Number(1.0),
                ])
            }
            _ => Value::List(Vec::new()),
        },
        _ => return None,
    };

    Some(val)
}
