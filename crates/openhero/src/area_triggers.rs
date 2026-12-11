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
    /// Each held mission's phase scripts that play a conversation as the
    /// phase spins up, read once per mission.
    spinups: HashMap<String, Vec<Script>>,
    /// Those that played, while their conditions still hold.
    spun: HashSet<String>,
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
            if !script.sets("On Enter").is_empty()
                || !script.conversations("On Enter").is_empty()
                || !script.conversations("On Exit").is_empty()
            {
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
    let mut scenes: Vec<String> = vec![];
    let mut now_inside = HashSet::new();
    for (i, (volume, script)) in state.volumes.iter().enumerate() {
        if !volume.contains(me) {
            continue;
        }
        now_inside.insert(i);
        if state.inside.contains(&i) {
            continue;
        }
        let mut waited = false;
        for (quest, variable) in script.sets("On Enter") {
            if missions.waits_on_hook(&game.world.quests, &quest, &variable) {
                info!(
                    "area triggers: entered {} ({quest} {variable})",
                    script.name
                );
                waited = true;
                fire.push((quest, variable, script.conversations("On Enter")));
            }
        }
        if !waited && let Some(c) = scene_on(&game.world.quests, missions, script, "On Enter") {
            info!("area triggers: entered {}: its scene {c}", script.name);
            scenes.push(c);
        }
    }
    // Leaving a volume runs its "On Exit".
    for &i in state.inside.difference(&now_inside) {
        let script = &state.volumes[i].1;
        if let Some(c) = scene_on(&game.world.quests, missions, script, "On Exit") {
            info!("area triggers: left {}: its scene {c}", script.name);
            scenes.push(c);
        }
    }
    state.inside = now_inside;
    // A volume whose own conditions call for its conversation, with no
    // task waiting on it.
    if let Some(c) = scenes.into_iter().next()
        && game.talk.is_none()
    {
        play_scene(&mut game, &c, &install.0, &catalog.0);
    }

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
            play_scene(g, &c, &install.0, &catalog.0);
            if g.talk.is_some() {
                break;
            }
        }
    }
    spin_up_phases(&mut game, missions, &install.0, &catalog.0, &mut state, me);
    // A new step can wait on a variable a stand-in place did before.
    let open: HashSet<(String, String)> = missions
        .hooked_tasks(&game.world.quests)
        .into_iter()
        .filter_map(|(m, _, t)| Some((missions.by_index(m)?.name.clone(), t.hook.clone()?)))
        .collect();
    state.fired.retain(|k| open.contains(k));
}

/// Plays a script's conversation with the one it is with, when shown.
fn play_scene(
    g: &mut Game,
    c: &str,
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
) {
    let npc = speaker_of(g, c).map(|n| n.name.clone());
    info!("area triggers: plays {c} with {npc:?}");
    match npc {
        Some(npc) => {
            viewer_talk::open_npc_conversation_with(g, &npc, Some(c), Some(install), Some(catalog))
        }
        None => viewer_talk::open_conversation_with(g, c, Some(install), Some(catalog)),
    }
}

/// The conversation a volume's `event` ("On Enter", "On Exit") plays for
/// this character when no task waits on it: its first group whose conditions hold, when every
/// condition can be told, at least one names a quest variable, and every
/// quest they name is held (a script of a mission not taken plays nothing;
/// its unset variables would read as false). Played on its own, so
/// conditions the client can't tell count as not holding.
fn scene_on(
    log: &sim::quests::Log,
    missions: &swtor_world::quests::Missions,
    script: &Script,
    event: &str,
) -> Option<String> {
    let event = script.event_named(event)?;
    let value = |t: &hydra::Term| hydra::quest_value(t, log);
    let test =
        |c: &hydra::Condition| Some(hydra::test_condition(script, c, &value).unwrap_or(false));
    let group = event.first_group(test)?;
    // A group that does a task is the waiting task's (above).
    if group.conditions.is_empty() || !group.sets().is_empty() {
        return None;
    }
    let held = group.conditions.iter().all(|c| {
        c.subject
            .as_ref()
            .and_then(|t| hydra::split_variable(&t.name))
            .and_then(|(quest, _)| missions.find(&quest))
            .is_some_and(|m| matches!(log.progress(m.id), Some(sim::quests::Progress::At(_))))
    });
    if !held {
        return None;
    }
    group.conversations().into_iter().next()
}

/// Phases a held mission's step puts the player in play their script's
/// "On Spinup" as the player arrives: Attack of the Flesh Raiders'
/// `phase_satele_cnv` plays Master Satele Shan's talk in her meditation
/// room once her call is done (`spoke_to_satele_via_holo`) and until it
/// has been had (`spoke_to_satele_meditation_room`). The phase's region is
/// the server's; the place is the spawner the ambush plays on, reached
/// within [`STAND_IN_REACH_M`]. Before it opens, the step's own "speak to"
/// that no conversation tests is done, as talking to her would.
fn spin_up_phases(
    game: &mut Game,
    missions: &swtor_world::quests::Missions,
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    state: &mut Triggers,
    me: [f32; 3],
) {
    if game.talk.is_some() {
        return;
    }
    let held: Vec<String> = game
        .world
        .quests
        .iter()
        .filter(|(_, p)| matches!(p, sim::quests::Progress::At(_)))
        .filter_map(|(q, _)| Some(missions.get(q)?.name.clone()))
        .collect();
    let mut play: Option<(String, String, String)> = None;
    let mut holding = HashSet::new();
    for quest in held {
        let scripts = state
            .spinups
            .entry(quest.clone())
            .or_insert_with(|| spinup_scripts(catalog, install, &quest));
        for script in scripts.iter() {
            let Some(event) = script.event_named("On Spinup") else {
                continue;
            };
            let log = &game.world.quests;
            let value = |t: &hydra::Term| hydra::quest_value(t, log);
            // Played on its own, so only on conditions that can be told.
            let test = |c: &hydra::Condition| {
                Some(hydra::test_condition(script, c, &value).unwrap_or(false))
            };
            let Some(group) = event.first_group(test) else {
                continue;
            };
            let Some(action) = group
                .actions
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case("Play Ambush Conversation"))
            else {
                continue;
            };
            holding.insert(script.name.clone());
            if state.spun.contains(&script.name) || play.is_some() {
                continue;
            }
            let Some(spawner) = action.subject.as_ref().map(|t| t.name.clone()) else {
                continue;
            };
            let near = game.npcs.iter().find(|n| {
                !n.phased_out
                    && n.record.eq_ignore_ascii_case(&spawner)
                    && Vec3::from(me).distance(crate::to_bevy(n.position)) <= STAND_IN_REACH_M
            });
            if let Some(n) = near {
                play = Some((script.name.clone(), action.arg.clone(), n.name.clone()));
            }
        }
    }
    state.spun.retain(|s| holding.contains(s));
    let Some((script, conversation, npc)) = play else {
        return;
    };
    state.spun.insert(script.clone());
    let record = game
        .npcs
        .iter()
        .find(|n| n.name == npc)
        .map(|n| n.record.clone())
        .unwrap_or_default();
    let changes = missions.record_greeting(&mut game.world.quests, &record);
    if !changes.is_empty() {
        crate::combat_input::report_mission_changes(game, missions, changes);
        crate::story::save_quests(game);
    }
    info!("area triggers: {script} spins up: plays {conversation} with {npc}");
    viewer_talk::open_npc_conversation_with(
        game,
        &npc,
        Some(&conversation),
        Some(install),
        Some(catalog),
    );
}

/// A mission folder's scripts that play a conversation when their phase
/// spins up.
fn spinup_scripts(
    catalog: &swtor_world::catalog::PrototypeCatalog,
    install: &tor_vfs::Install,
    quest: &str,
) -> Vec<Script> {
    let Some(path) = quest.strip_prefix("qst.") else {
        return vec![];
    };
    catalog
        .names_starting_with(&format!("hyd.{path}."))
        .into_iter()
        .filter_map(|name| {
            let fields = catalog.fields_by_name(install, &name).ok()?;
            let script = hydra::read(&name, &fields.fields);
            script
                .event_named("On Spinup")?
                .actions
                .iter()
                .any(|a| a.name.eq_ignore_ascii_case("Play Ambush Conversation"))
                .then_some(script)
        })
        .collect()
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
pub(crate) fn speaker_of<'a>(game: &'a Game, conversation: &str) -> Option<&'a viewer::Npc> {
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
