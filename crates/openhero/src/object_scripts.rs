//! What using an object does when its record names a script (`plc.…`'s
//! program, a `hyd.…` record): the script's "On Use" groups are tried in
//! order against the character's quest log, and the first whose conditions
//! hold runs. Its conversation plays (the Jedi Temple's council door plays
//! Master Orgus Din's council scene for a Knight reporting to the Council;
//! the supply crate in his chambers plays his call) and the quest variables
//! it sets are set. The use itself counts for the missions naming the
//! object when that conversation is played to its end
//! (`story::follow_conversations`), so the mission moves as the scene does.

use bevy::prelude::*;
use swtor_world::catalog::{InstallSource, PrototypeCatalog, PrototypeSource};
use swtor_world::hydra::{self, Script};

use crate::Game;

/// The script an object's record runs when used, if it names one.
fn program_of(
    catalog: &PrototypeCatalog,
    install: &tor_vfs::Install,
    record: &str,
) -> Option<Script> {
    let source = InstallSource { catalog, install };
    let fields = source.fields_by_name(record).ok()?;
    let id = match swtor_world::catalog::field(&fields, swtor_world::catalog::PLACEABLE_PROGRAM) {
        Some(fmt_swtor::gom::fields::Value::Ref(id)) if *id != 0 => *id,
        _ => return None,
    };
    let (name, fields) = source.fields_and_name_by_id(id).ok()?;
    Some(hydra::read(&name, &fields.fields))
}

/// Runs the "On Use" of the object `record` for the player. Whether it
/// opened a conversation, whose end then counts the use.
pub(crate) fn run_on_use(
    g: &mut Game,
    record: &str,
    missions: &swtor_world::quests::Missions,
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
) -> bool {
    let Some(script) = program_of(catalog, install, record) else {
        return false;
    };
    // An object a group uses together runs "On Party Gathered" once all
    // are at it; alone, the player is the whole party.
    let Some(on_use) = script
        .event_named("On Use")
        .or_else(|| script.event_named("On Party Gathered"))
    else {
        return false;
    };
    missions.mend_done_variables(&mut g.world.quests);
    let log = &g.world.quests;
    let value = |t: &hydra::Term| hydra::quest_value(t, log);
    let test = |c: &hydra::Condition| hydra::test_condition(&script, c, &value);
    let Some(group) = on_use.first_group(test).cloned() else {
        info!("object script: {} ({record}): no group holds", script.name);
        return false;
    };
    info!(
        "object script: {} ({record}) runs {:?}",
        script.name,
        group
            .actions
            .iter()
            .map(|a| format!("{} {}", a.name, a.arg))
            .collect::<Vec<_>>()
    );
    // Its quest variable assignments first: the conversation it plays
    // reads them (which hologram statue was used).
    let assigned = {
        let log = &g.world.quests;
        group.assignments(|id| {
            log.variable(swtor_world::talk::quest_of_variable(id), id)
                .unwrap_or(0)
        })
    };
    for (id, value) in assigned {
        g.world
            .quests
            .set_variable(swtor_world::talk::quest_of_variable(id), id, value);
    }
    for (quest, variable) in group.sets() {
        let changes = missions.record_hook(&mut g.world.quests, &quest, &variable);
        if !changes.is_empty() {
            crate::combat_input::report_mission_changes(g, missions, changes);
            crate::story::save_quests(g);
        }
    }
    if g.talk.is_some() {
        return false;
    }
    for (c, on) in group.actions.iter().filter_map(|a| {
        (a.name.contains("Conversation") && a.arg.starts_with("cnv."))
            .then(|| (a.arg.clone(), a.subject.as_ref().map(|t| t.name.clone())))
    }) {
        // With the one the conversation is with: the spawner the action
        // names, else one shown whose conversation it is.
        let npc = on
            .and_then(|spawner| {
                g.npcs
                    .iter()
                    .find(|n| !n.phased_out && n.record.eq_ignore_ascii_case(&spawner))
                    .map(|n| n.name.clone())
            })
            .or_else(|| crate::area_triggers::speaker_of(g, &c).map(|n| n.name.clone()));
        info!("object script: plays {c} with {npc:?}");
        match npc {
            Some(npc) => viewer_talk::open_npc_conversation_with(
                g,
                &npc,
                Some(&c),
                Some(install),
                Some(catalog),
            ),
            None => viewer_talk::open_conversation_with(g, &c, Some(install), Some(catalog)),
        }
        if g.talk.is_some() {
            g.talk_object = Some(record.to_string());
            return true;
        }
    }
    false
}
