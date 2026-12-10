//! Compares the scripts the old name rules kept for each ability with the
//! scripts the effect program plays in a plain fight.
//!
//! cargo run --release -p cli --example script_selection_census -- [prefix] [--all]
//!
//! For each ability it prints the scripts only the old rules keep and the
//! scripts only the effect program plays. The program's set is the ability's
//! own (activation) scripts plus every script its effects play for a
//! default state: an enemy target 5 m away, no talents, no special effects.
//! With `--all` it prints every ability, not only the ones that differ.

use std::collections::BTreeSet;
use swtor_world::abilities::{Ability, AppearanceOrigin};
use swtor_world::effect_program::{EffectProgram, Phase, State};

fn legacy_kept_scripts(name: &str, weapon: &str, scripts: &[String]) -> Vec<String> {
    let name_lower = name.to_ascii_lowercase();
    let scripts_lower: Vec<String> = scripts
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let has_mid_range = scripts_lower.iter().any(|s| s.contains("mid_range"));
    let has_non_double = scripts_lower.iter().any(|s| !s.ends_with("_double"));
    let has_double = scripts_lower.iter().any(|s| s.ends_with("_double"));
    let has_real = scripts_lower.iter().any(|s| s.ends_with("_real"));
    let has_charged = scripts_lower.iter().any(|s| !s.contains("no_charge"));
    let has_non_lod = scripts_lower.iter().any(|s| !s.contains("_lod"));
    let has_non_cell = scripts_lower.iter().any(|s| {
        !s.contains("armorpiercing")
            && !s.contains("plasmaclip")
            && !s.contains("ionclip")
            && !s.contains("combatsupport")
            && !s.contains("combat_support")
            && !s.contains("supercharged")
    });
    let has_non_dual_class = scripts_lower
        .iter()
        .any(|s| !s.contains("marauder") && !s.contains("sentinel"));
    let is_double_weapon = weapon.to_ascii_lowercase().contains("double")
        || weapon.to_ascii_lowercase().contains("2saber");
    let mut kept = Vec::new();
    for script in scripts {
        let s_lower = script.to_ascii_lowercase();
        if has_mid_range && (s_lower.contains("long_range") || s_lower.contains("short_range")) {
            continue;
        }
        if has_non_dual_class
            && !is_double_weapon
            && (s_lower.contains("marauder") || s_lower.contains("sentinel"))
        {
            continue;
        }
        if has_non_lod && s_lower.contains("_lod") {
            continue;
        }
        if has_non_cell
            && (s_lower.contains("armorpiercing")
                || s_lower.contains("plasmaclip")
                || s_lower.contains("ionclip")
                || s_lower.contains("combatsupport")
                || s_lower.contains("combat_support")
                || s_lower.contains("supercharged"))
        {
            continue;
        }
        if has_non_double && has_double {
            if is_double_weapon && !s_lower.ends_with("_double") && s_lower.contains("cast") {
                continue;
            }
            if !is_double_weapon && s_lower.ends_with("_double") {
                continue;
            }
        }
        if has_real && s_lower.ends_with("_burst") {
            continue;
        }
        if has_charged && s_lower.contains("no_charge") {
            continue;
        }
        let is_passive_proc = s_lower.contains(".skill.")
            || s_lower.contains("flash_grenade")
            || s_lower.contains("resonating_restitution")
            || s_lower.contains("forbidding_fervor")
            || s_lower.contains("enduring_bastion")
            || s_lower.ends_with(".channel_end")
            || (name_lower.contains("force_stun") && s_lower.contains("force_slow.debuff"));
        if is_passive_proc {
            continue;
        }
        kept.push(script.clone());
    }
    kept
}


fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = args.iter().any(|a| a == "--all");
    let prefix = args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or("abl.".into());
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::with_abilities(&install);
    let source = swtor_world::catalog::InstallSource { catalog: &catalog, install: &install };
    let (mut abilities, mut differ) = (0usize, 0usize);
    let mut only_old_total: BTreeSet<String> = BTreeSet::new();
    let mut only_new_total: BTreeSet<String> = BTreeSet::new();
    let mut unreached: BTreeSet<String> = BTreeSet::new();
    for name in catalog.names_starting_with(&prefix) {
        let Ok(fields) = catalog.fields_by_name(&install, &name) else { continue };
        let ability = Ability::from_record(&name, &fields).with_effects(&source);
        if ability.scripts.is_empty() {
            continue;
        }
        abilities += 1;
        let old: BTreeSet<String> = legacy_kept_scripts(&name, "saber", &ability.scripts)
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let program = EffectProgram::from_ids(&ability.numbers.effect_ids, &source);
        let mut own: BTreeSet<String> = fmt_swtor::gom::epp::ability_scripts(&fields.fields)
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        for a in &ability.appearances {
            if a.origin == AppearanceOrigin::Activation {
                own.insert(a.script.to_ascii_lowercase());
            }
        }
        let state = State {
            distance: Some(5.0),
            caster_weapons: vec![(5, 3)],
            ..Default::default()
        };
        // An enemy target, then the caster as its own target.
        let mut plays = program.plays(&state);
        plays.extend(program.plays(&State {
            target_is_caster: true,
            target_is_enemy: false,
            target_is_player: true,
            ..state.clone()
        }));
        let mut new = own.clone();
        for p in &plays {
            new.insert(p.script.to_ascii_lowercase());
        }
        let every: BTreeSet<String> = program
            .every_play()
            .into_iter()
            .map(|p| p.script.to_ascii_lowercase())
            .collect();
        for s in &ability.scripts {
            let s = s.to_ascii_lowercase();
            if !own.contains(&s) && !every.contains(&s) {
                unreached.insert(format!("{name}: {s}"));
            }
        }
        let only_old: Vec<_> = old.difference(&new).cloned().collect();
        let only_new: Vec<_> = new.difference(&old).cloned().collect();
        if only_old.is_empty() && only_new.is_empty() && !all {
            continue;
        }
        differ += 1;
        println!("== {name}");
        for s in &only_old {
            println!("  old only: {s}");
            only_old_total.insert(s.clone());
        }
        for s in &only_new {
            let phase = plays
                .iter()
                .find(|p| p.script.eq_ignore_ascii_case(s))
                .map(|p| if p.phase == Phase::Remove { " (at the end)" } else { "" })
                .unwrap_or(" (own)");
            println!("  new only: {s}{phase}");
            only_new_total.insert(s.clone());
        }
    }
    println!();
    println!("{abilities} abilities with scripts, {differ} differ");
    println!("{} scripts only the old rules keep, {} only the program plays", only_old_total.len(), only_new_total.len());
    println!("{} scripts named by an ability but in no sub-effect action:", unreached.len());
    for u in &unreached {
        println!("  {u}");
    }
}
