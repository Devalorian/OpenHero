//! "Go to a place" tasks: the area's trigger volumes and the scripts they
//! run (`swtor_world::hydra`). Walking into a volume whose script's "On
//! Enter" sets the quest variable a held mission's current task waits on
//! does that task, and plays the conversation the script plays with it
//! (Vemrin stopping the Sith Warrior in the hallway).
//!
//! Some volumes the scripts were written for are not in the area's rooms
//! (Arm Yourself's `trig_vemrin_forceconvo`); the server places those. For
//! a waiting task none of the area's volumes can do, the mission's own
//! scripts that would do it are read, and the place is taken from them:
//! where the one their conversation is with stands, else the spawner the
//! task marks on the map.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use swtor_world::hydra::{self, Script, Trigger};
use swtor_world::quests::MapTarget;

use crate::{Game, QuestIndex};

/// How near the player must come to the place of a volume the area lacks
/// (an estimate: a hallway volume's reach).
const STAND_IN_REACH_M: f32 = 10.0;

#[derive(Default)]
pub(crate) struct Triggers {
    area: String,
    volumes: Vec<(Trigger, Script)>,
    /// The volumes the player stands in.
    inside: HashSet<usize>,
    /// The scripts of a mission's folder that set each of its variables,
    /// read once per (quest, variable).
    scripts_for: HashMap<(String, String), Vec<Script>>,
    /// The (quest, variable) pairs done by a stand-in place at this log.
    fired: HashSet<(String, String)>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn walk_into_triggers(
    mut game: ResMut<Game>,
    mut index: ResMut<QuestIndex>,
    parsed: Option<Res<crate::armory::ParsedAreaCache>>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    mut state: Local<Triggers>,
    mut frame: Local<u32>,
) {
    *frame = frame.wrapping_add(1);
    if *frame % 6 != 0 || game.talk.is_some() || game.menu.open {
        return;
    }
    let (Some(parsed), Some(install), Some(catalog)) = (parsed, install, catalog) else {
        return;
    };
    if state.area != parsed.0.area_id {
        let mut volumes = vec![];
        for t in hydra::area_triggers(&parsed.0) {
            let Ok(fields) = catalog.0.fields_by_name(&install.0, &t.script) else {
                continue;
            };
            let script = hydra::read(&t.script, &fields.fields);
            if !script.sets("On Enter").is_empty() {
                volumes.push((t, script));
            }
        }
        info!(
            "area triggers: {} volumes set quest variables in {}",
            volumes.len(),
            parsed.0.area_id
        );
        *state = Triggers {
            area: parsed.0.area_id.clone(),
            volumes,
            ..Default::default()
        };
    }
    let Some(me) = game
        .world
        .unit(viewer::PLAYER)
        .map(|u| crate::to_bevy(u.position).to_array())
    else {
        return;
    };
    let Some(missions) = index.loaded() else {
        return;
    };
    // What a volume or a stand-in place did: the variable it set and the
    // conversations it plays.
    let mut fire: Vec<(String, String, Vec<String>)> = vec![];
    let mut now_inside = HashSet::new();
    for (i, (volume, script)) in state.volumes.iter().enumerate() {
        if !volume.contains(me) {
            continue;
        }
        now_inside.insert(i);
        if state.inside.contains(&i) {
            continue;
        }
        for (quest, variable) in script.sets("On Enter") {
            if missions.waits_on_hook(&game.world.quests, &quest, &variable) {
                info!(
                    "area triggers: entered {} ({quest} {variable})",
                    script.name
                );
                fire.push((quest, variable, script.conversations("On Enter")));
            }
        }
    }
    state.inside = now_inside;

    // Waiting tasks no volume of the area does: the place their scripts
    // name instead.
    let placed: HashSet<(String, String)> = state
        .volumes
        .iter()
        .flat_map(|(_, s)| s.sets("On Enter"))
        .collect();
    let waiting: Vec<(String, String, Vec<MapTarget>)> = missions
        .hooked_tasks(&game.world.quests)
        .into_iter()
        .filter_map(|(m, _, t)| {
            let quest = missions.by_index(m)?.name.clone();
            Some((quest, t.hook.clone()?, t.map_targets.clone()))
        })
        .filter(|(q, v, _)| !placed.contains(&(q.clone(), v.clone())))
        .collect();
    for (quest, variable, targets) in waiting {
        let key = (quest.clone(), variable.clone());
        if state.fired.contains(&key) {
            continue;
        }
        let scripts = state
            .scripts_for
            .entry(key.clone())
            .or_insert_with(|| scripts_setting(&catalog.0, &install.0, &quest, &variable));
        if scripts.is_empty() {
            continue;
        }
        let conversations: Vec<String> = scripts
            .iter()
            .flat_map(|s| s.conversations("On Enter"))
            .collect();
        // Where: the one the conversation is with, else the task's spawner.
        let speaker = conversations.iter().find_map(|c| speaker_of(&game, c));
        let spot = speaker.map(|n| crate::to_bevy(n.position)).or_else(|| {
            targets.iter().find_map(|t| match t {
                MapTarget::Spawner { spawner, .. } => game
                    .npcs
                    .iter()
                    .find(|n| !n.phased_out && n.record.eq_ignore_ascii_case(spawner))
                    .map(|n| crate::to_bevy(n.position)),
                _ => None,
            })
        });
        let Some(spot) = spot else {
            continue;
        };
        if Vec3::from(me).distance(spot) <= STAND_IN_REACH_M {
            info!("area triggers: reached the place of {quest} {variable} (no volume in the area)");
            state.fired.insert(key);
            fire.push((quest, variable, conversations));
        }
    }

    for (quest, variable, conversations) in fire {
        let g = &mut *game;
        let changes = missions.record_hook(&mut g.world.quests, &quest, &variable);
        if changes.is_empty() {
            continue;
        }
        crate::combat_input::report_mission_changes(g, missions, changes);
        crate::story::save_quests(g);
        if g.talk.is_some() {
            continue;
        }
        for c in conversations {
            let npc = speaker_of(g, &c).map(|n| n.name.clone());
            info!("area triggers: plays {c} with {npc:?}");
            match npc {
                Some(npc) => viewer_talk::open_npc_conversation_with(
                    g,
                    &npc,
                    Some(&c),
                    Some(&*install.0),
                    Some(&*catalog.0),
                ),
                None => {
                    viewer_talk::open_conversation_with(g, &c, Some(&*install.0), Some(&*catalog.0))
                }
            }
            if g.talk.is_some() {
                break;
            }
        }
    }
    // A new step can wait on a variable a stand-in place did before.
    let open: HashSet<(String, String)> = missions
        .hooked_tasks(&game.world.quests)
        .into_iter()
        .filter_map(|(m, _, t)| Some((missions.by_index(m)?.name.clone(), t.hook.clone()?)))
        .collect();
    state.fired.retain(|k| open.contains(k));
}

/// The scripts in a mission's own folder (`hyd.<its path>.…`) whose "On
/// Enter" sets `variable` of it.
fn scripts_setting(
    catalog: &swtor_world::catalog::PrototypeCatalog,
    install: &tor_vfs::Install,
    quest: &str,
    variable: &str,
) -> Vec<Script> {
    let Some(path) = quest.strip_prefix("qst.") else {
        return vec![];
    };
    let prefix = format!("hyd.{path}.");
    catalog
        .names_starting_with(&prefix)
        .into_iter()
        .filter_map(|name| {
            let fields = catalog.fields_by_name(install, &name).ok()?;
            let script = hydra::read(&name, &fields.fields);
            script
                .sets("On Enter")
                .iter()
                .any(|(q, v)| q == quest && v.eq_ignore_ascii_case(variable))
                .then_some(script)
        })
        .collect()
}

/// The shown NPC a conversation is with: one whose own conversation it is,
/// else one whose name is the conversation's (`vemrin2` is Vemrin's).
fn speaker_of<'a>(game: &'a Game, conversation: &str) -> Option<&'a viewer::Npc> {
    let shown = || game.npcs.iter().filter(|n| !n.phased_out);
    if let Some(n) = shown().find(|n| n.conversation.as_deref() == Some(conversation)) {
        return Some(n);
    }
    let leaf = conversation.rsplit('.').next()?;
    let stem = leaf.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
    if stem.is_empty() {
        return None;
    }
    shown().find(|n| {
        n.name == stem
            || n.name
                .strip_prefix(stem)
                .is_some_and(|rest| rest.starts_with('_'))
    })
}
