//! SWTOR's mission markers over NPCs: the NPC a held mission sends the
//! player to talk to ("Speak to Derrin Weller") carries the marker over its
//! head, purple for a class mission and gold for any other, as long as that
//! task is open, drawn with SWTOR's own picture for it.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use swtor_world::quests::{Mission, Objective};

use crate::{Game, QuestIndex};

/// What an NPC's marker says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Marker {
    /// A held mission's open task is to talk to this NPC.
    Talk { class: bool },
}

/// The marker an NPC carries, from the tasks an interaction with it would
/// tick (`objectives`): one on the step its mission is at and not done yet.
/// A task its death also ticks (`kills`, "Defeat Flesh Raiders") is a foe to
/// fight, not someone to talk to, and SWTOR marks no foe overhead. A class
/// mission's marker wins over another's.
pub(crate) fn marker_for<'a>(
    objectives: &[Objective],
    kills: &[Objective],
    mission: impl Fn(usize) -> Option<&'a Mission>,
    log: &sim::quests::Log,
) -> Option<Marker> {
    let mut found = None;
    for o in objectives {
        if kills.contains(o) {
            continue;
        }
        let Some(m) = mission(o.mission) else {
            continue;
        };
        if m.hidden || log.step(m.id) != Some(o.step) {
            continue;
        }
        if o.count > 0 && log.task_count(m.id, o.key) >= o.count {
            continue;
        }
        if m.class_quest {
            return Some(Marker::Talk { class: true });
        }
        found = Some(Marker::Talk { class: false });
    }
    found
}

impl Marker {
    /// SWTOR's picture for it: the purple story triangle with the green one
    /// inside for a class mission, the gold for any other. The game's
    /// overhead effects (`art/fx/fxspec/worlddesign/quests/icon_overhead_*`)
    /// draw these over the NPC's `nameplate` bone.
    fn picture(self) -> &'static str {
        match self {
            Marker::Talk { class: true } => {
                "/resources/art/fx/texture/symbol/quest_icon_story_complete.dds"
            }
            Marker::Talk { class: false } => {
                "/resources/art/fx/texture/symbol/quest_icon_complete.dds"
            }
        }
    }
}

/// How wide the marker is, in metres, and how far above the `nameplate`
/// bone its centre sits.
const MARKER_SIZE: f32 = 0.48;
const MARKER_RISE: f32 = 1.12;

/// One marker on show: the quad, the joint it sits over, its NPC.
#[derive(Component)]
pub(crate) struct MarkerQuad {
    over: Entity,
}

/// The markers on show, by the NPC's spawner name, and each marker's
/// material once its picture is read.
#[derive(Resource, Default)]
pub(crate) struct MissionMarkers {
    shown: HashMap<String, (Marker, Entity)>,
    materials: HashMap<Marker, Option<Handle<StandardMaterial>>>,
    quad: Option<Handle<Mesh>>,
}

/// Puts each marker over its NPC once the NPC is dressed, and takes it off
/// when the task is done. None show while a conversation plays.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_mission_markers(
    mut commands: Commands,
    game: Res<Game>,
    mut index: ResMut<QuestIndex>,
    install: Option<Res<viewer::SharedInstall>>,
    mut markers: ResMut<MissionMarkers>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    bodies: Query<(Entity, &viewer_bodies::SkinnedBody)>,
    mut since_talk: Local<u8>,
) {
    // For a few frames after a conversation closes its "speak to" task has
    // not ticked yet (`story::follow_conversations` does that after it).
    if game.talk.is_some() {
        *since_talk = 4;
    }
    let talking = *since_talk > 0;
    *since_talk = since_talk.saturating_sub(1);
    let mut wanted: HashMap<&str, Marker> = HashMap::new();
    if !talking && let Some(missions) = index.loaded() {
        for npc in game.npcs.iter().filter(|n| !n.phased_out) {
            if let Some(marker) = marker_for(
                missions.talks(&npc.record),
                missions.kills(&npc.record),
                |i| missions.by_index(i),
                &game.world.quests,
            ) {
                wanted.insert(npc.name.as_str(), marker);
            }
        }
    }
    markers.shown.retain(|name, (marker, quad)| {
        let keep = wanted.get(name.as_str()) == Some(marker);
        if !keep {
            commands.entity(*quad).try_despawn();
        }
        keep
    });
    let Some(install) = install else {
        return;
    };
    for (name, marker) in wanted {
        if markers.shown.contains_key(name) {
            continue;
        }
        // Not dressed yet: the next frame looks again.
        let Some((body, skinned)) = bodies
            .iter()
            .find(|(_, skinned)| skinned.spawner.as_deref() == Some(name))
        else {
            continue;
        };
        let over = skinned
            .set
            .skeleton
            .skeleton
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("nameplate"))
            .and_then(|i| skinned.joints.get(i).copied())
            .unwrap_or(body);
        let Some(material) = markers
            .materials
            .entry(marker)
            .or_insert_with(|| {
                let picture = install
                    .0
                    .read(marker.picture())
                    .and_then(Result::ok)
                    .ok_or_else(|| "not in the install".to_string())
                    .and_then(|bytes| viewer::dds::image(&bytes));
                match picture {
                    Ok(image) => Some(materials.add(StandardMaterial {
                        base_color_texture: Some(images.add(image)),
                        alpha_mode: AlphaMode::Blend,
                        unlit: true,
                        double_sided: true,
                        cull_mode: None,
                        ..default()
                    })),
                    Err(why) => {
                        warn!("mission marker: {}: {why}", marker.picture());
                        None
                    }
                }
            })
            .clone()
        else {
            continue;
        };
        let quad = markers
            .quad
            .get_or_insert_with(|| meshes.add(Rectangle::new(MARKER_SIZE, MARKER_SIZE)))
            .clone();
        let entity = commands
            .spawn((
                Mesh3d(quad),
                MeshMaterial3d(material),
                Transform::default(),
                Visibility::Hidden,
                bevy::light::NotShadowCaster,
                MarkerQuad { over },
            ))
            .id();
        info!("mission marker: {marker:?} over {name}");
        markers.shown.insert(name.to_string(), (marker, entity));
    }
}

/// SWTOR's phasing: the spawners a mission's steps show or hide come and go
/// with the player's step (Benor Unaw captured, then freed; Derrin Weller
/// gone once the Gnarls call comes). Worked out again when the log or the
/// area's NPCs change; a hidden NPC's body is hidden and it can't be talked
/// to. A conversation keeps its cast as it is until it closes.
pub(crate) fn apply_phasing(
    mut game: ResMut<Game>,
    mut index: ResMut<QuestIndex>,
    mut bodies: Query<(Entity, &viewer_bodies::SkinnedBody, &mut Visibility)>,
    mut last: Local<Option<(sim::quests::Log, usize)>>,
    mut hidden: Local<HashSet<String>>,
    mut ours: Local<HashSet<Entity>>,
) {
    let Some(missions) = index.loaded() else {
        return;
    };
    let same = last
        .as_ref()
        .is_some_and(|(log, n)| *log == game.world.quests && *n == game.npcs.len());
    if !same {
        let log = game.world.quests.clone();
        for npc in &mut game.npcs {
            npc.phased_out = missions.phase(&npc.record, &log) == Some(false);
        }
        // A body knows only its spawner's short name, which unrelated
        // spawners share ("guardian"): hide a name only when every NPC
        // with it is phased out.
        let shown: HashSet<&str> = game
            .npcs
            .iter()
            .filter(|n| !n.phased_out)
            .map(|n| n.name.as_str())
            .collect();
        *hidden = game
            .npcs
            .iter()
            .filter(|n| n.phased_out && !shown.contains(n.name.as_str()))
            .map(|n| n.name.clone())
            .collect();
        if !hidden.is_empty() {
            let mut some: Vec<&str> = hidden.iter().map(String::as_str).take(6).collect();
            some.sort_unstable();
            info!(
                "phasing: {} hidden by the player's missions ({}, …)",
                hidden.len(),
                some.join(", ")
            );
        }
        *last = Some((log, game.npcs.len()));
    }
    if game.talk.is_some() {
        return;
    }
    for (entity, skinned, mut shown) in &mut bodies {
        let Some(name) = skinned.spawner.as_deref() else {
            continue;
        };
        if hidden.contains(name) {
            if *shown != Visibility::Hidden {
                *shown = Visibility::Hidden;
            }
            ours.insert(entity);
        } else if ours.remove(&entity) {
            *shown = Visibility::Inherited;
        }
    }
}

/// Keeps each marker over its NPC's head, facing the camera.
pub(crate) fn face_mission_markers(
    cameras: Query<&GlobalTransform, With<viewer::MainCamera>>,
    places: Query<&GlobalTransform, Without<MarkerQuad>>,
    mut quads: Query<(&MarkerQuad, &mut Transform, &mut Visibility)>,
) {
    let Ok(eye) = cameras.single() else {
        return;
    };
    for (quad, mut at, mut shown) in &mut quads {
        let Ok(over) = places.get(quad.over) else {
            *shown = Visibility::Hidden;
            continue;
        };
        let centre = over.translation() + Vec3::Y * MARKER_RISE;
        // Square on to the camera, tilting with it, as SWTOR's billboard
        // particle (`OrientationAxis=XYZ`) does.
        *at = Transform::from_translation(centre)
            .looking_at(centre - (eye.translation() - centre), Vec3::Y);
        *shown = Visibility::Inherited;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mission(id: u64, class: bool) -> Mission {
        Mission {
            id,
            class_quest: class,
            ..Default::default()
        }
    }

    fn talk(mission: usize, step: i64) -> Objective {
        Objective {
            mission,
            step,
            key: 7,
            count: 1,
        }
    }

    #[test]
    fn the_npc_a_held_step_sends_you_to_carries_the_marker() {
        let missions = [mission(10, true), mission(20, false)];
        let at = |i: usize| missions.get(i);
        let mut log = sim::quests::Log::default();
        log.take(10);
        log.set_step(10, 2);
        // Its mission is at another step, or not held: no marker.
        assert_eq!(marker_for(&[talk(0, 3)], &[], at, &log), None);
        assert_eq!(marker_for(&[talk(1, 2)], &[], at, &log), None);
        assert_eq!(
            marker_for(&[talk(0, 2)], &[], at, &log),
            Some(Marker::Talk { class: true })
        );
        // Spoken to: the task is done and the marker goes.
        log.add_task(10, 7, 1);
        assert_eq!(marker_for(&[talk(0, 2)], &[], at, &log), None);
    }

    #[test]
    fn a_class_mission_marker_wins_and_hidden_missions_show_none() {
        let mut hidden = mission(30, false);
        hidden.hidden = true;
        let missions = [mission(10, true), mission(20, false), hidden];
        let at = |i: usize| missions.get(i);
        let mut log = sim::quests::Log::default();
        for id in [10, 20, 30] {
            log.take(id);
            log.set_step(id, 1);
        }
        assert_eq!(
            marker_for(&[talk(1, 1), talk(0, 1)], &[], at, &log),
            Some(Marker::Talk { class: true })
        );
        assert_eq!(
            marker_for(&[talk(1, 1)], &[], at, &log),
            Some(Marker::Talk { class: false })
        );
        assert_eq!(marker_for(&[talk(2, 1)], &[], at, &log), None);
    }

    #[test]
    fn a_foe_a_task_has_you_defeat_carries_no_marker() {
        let missions = [mission(10, true)];
        let at = |i: usize| missions.get(i);
        let mut log = sim::quests::Log::default();
        log.take(10);
        log.set_step(10, 4);
        // "Defeat Flesh Raiders" lists the raiders both to kill and to use.
        assert_eq!(marker_for(&[talk(0, 4)], &[talk(0, 4)], at, &log), None);
        assert_eq!(
            marker_for(&[talk(0, 4)], &[], at, &log),
            Some(Marker::Talk { class: true })
        );
    }
}
