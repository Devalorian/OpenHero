//! Loot on defeated foes, as SWTOR hands out mission items.
//!
//! A mission task that tracks an item (`swtor_world::quests::MissionTask::item`)
//! is done by holding it, and the records its kill or use names hold the
//! item on their bodies: High-Tech Savages' "Recover a Key from a Flesh
//! Raider Warmaster" leaves the key on the warmaster's corpse. When a foe
//! dies, the player's held missions decide once what its body holds
//! ([`swtor_world::quests::Missions::loot_for`]): only a task the player is
//! on drops its item, as in SWTOR. A body holding loot:
//!
//! - wears the game's loot effect (`fxUsedInScriptProto`'s `items/loot_*`;
//!   a mission item's is `items/loot_quest_new`) and answers the pointer
//!   with the loot cursor and the hover rim;
//! - stays while it holds anything (`Game::corpse_loot`);
//! - opens SWTOR's loot window on a right-click in reach (`flash::loot_ui`);
//!   without the Flash HUD the click takes everything.
//!
//! Taken, a mission item counts towards its mission's item variable and
//! ticks the task ([`swtor_world::quests::Missions::record_loot`]). An
//! emptied body loses its effect and dissolves away over
//! [`crate::CORPSE_LOOTED_FADE_MS`] with the characters' own dissolve
//! (`CharacterDissolve`), on copies of its materials so bodies that share
//! them stay whole.
//!
//! Credits and gear are not dropped: the npc records name loot packages
//! (`0x4000_0042_956d_8c70`, shared ids such as `0x4954_f10c_7137_33c2` on
//! hundreds of mobs) whose tables the install does not hold.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;
use play::EntityId;
use swtor_world::quests::{Drop, Missions};
use viewer_bodies::{Body, SkinnedBody};

use crate::{Game, PLAYER, QuestIndex};

/// The effect on a body holding a mission item (`fxUsedInScriptProto`).
pub(crate) const MISSION_LOOT_FX: &str = "items/loot_quest_new";

/// `conSlotQuest` (51) in the game's container slot enum: an item whose
/// slot list (`itmSlotTypes`) names it goes to the inventory's MISSION ITEMS
/// tab. The Tython mission items list `[31, 51]` (loot, quest); an adrenal
/// `[1, 2, 31, 37, 67]` (inventory, bank, loot, buyback, any).
pub(crate) const CON_SLOT_QUEST: i64 = 51;

/// What a corpse holds.
#[derive(Resource, Default)]
pub(crate) struct CorpseLoot {
    /// Each corpse holding loot, with what it still holds.
    pub(crate) corpses: HashMap<EntityId, Vec<Drop>>,
    /// The dead whose drops were worked out (once, at death).
    seen: HashSet<EntityId>,
    /// Each corpse's loot effect.
    sparkles: HashMap<EntityId, Entity>,
    /// Bodies whose materials were copied for their dissolve.
    fading: HashSet<Entity>,
}

/// An item's name, picture and quality, and whether it is a mission item.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ItemInfo {
    pub(crate) name: String,
    pub(crate) icon: String,
    pub(crate) quality: u32,
    pub(crate) mission: bool,
}

/// Reads an item record's look (its name from `str.itm`).
pub(crate) fn item_info(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    item: u64,
) -> ItemInfo {
    let look = swtor_world::quest_rewards::item_looks(install, catalog, &[item], "en-us")
        .remove(&item)
        .unwrap_or_default();
    let mission = catalog
        .fields_and_name_by_id(install, item)
        .ok()
        .is_some_and(|(_, f)| {
            fmt_swtor::gom::known::ItemRecord::from_fields(&f)
                .slot_types
                .contains(&CON_SLOT_QUEST)
        });
    ItemInfo {
        name: look.name,
        icon: look.icon,
        quality: look.quality,
        mission,
    }
}

pub(crate) struct LootPlugin;

impl Plugin for LootPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CorpseLoot>().add_systems(
            Update,
            (find_drops, take_without_hud, sparkle, fade).chain(),
        );
    }
}

/// The record a mission names a foe by: its own, or its encounter's when
/// only that is named (as a kill is credited).
fn foe_record(g: &Game, missions: &Missions, id: EntityId) -> Option<String> {
    let record = g.foe_records.get(&id)?.clone();
    let encounter = g.foe_spawners.get(&id).and_then(|(_, e)| e.clone());
    Some(match encounter {
        Some(e) if missions.drops(&record).is_empty() && !missions.drops(&e).is_empty() => e,
        _ => record,
    })
}

/// Works out what each newly dead foe's body holds, and forgets the loot of
/// one that came back.
fn find_drops(mut game: ResMut<Game>, mut index: ResMut<QuestIndex>, mut loot: ResMut<CorpseLoot>) {
    let g = &mut *game;
    let revived: Vec<EntityId> = loot
        .seen
        .iter()
        .copied()
        .filter(|id| g.world.unit(*id).is_none_or(|u| u.alive()))
        .collect();
    for id in revived {
        loot.seen.remove(&id);
        loot.corpses.remove(&id);
        g.corpse_loot.remove(&id);
    }
    let dead: Vec<EntityId> = g
        .world
        .units
        .iter()
        .filter(|u| u.id != PLAYER && !u.alive() && !loot.seen.contains(&u.id))
        .map(|u| u.id)
        .collect();
    if dead.is_empty() {
        return;
    }
    let Some(missions) = index.loaded() else {
        return;
    };
    for id in dead {
        loot.seen.insert(id);
        let Some(record) = foe_record(g, missions, id) else {
            continue;
        };
        let drops = missions.loot_for(&g.world.quests, &record);
        if drops.is_empty() {
            continue;
        }
        info!(
            "loot: {record} holds {}",
            drops
                .iter()
                .map(|d| format!("{:016x}", d.item))
                .collect::<Vec<_>>()
                .join(", ")
        );
        loot.corpses.insert(id, drops);
        g.corpse_loot.insert(id, None);
    }
}

/// Takes one item off a corpse: a mission item counts towards its mission
/// and may tick its task. An emptied corpse starts to fade. False when the
/// corpse doesn't hold it.
pub(crate) fn take(
    g: &mut Game,
    missions: &Missions,
    loot: &mut CorpseLoot,
    corpse: EntityId,
    drop: Drop,
    name: &str,
) -> bool {
    let Some(held) = loot.corpses.get_mut(&corpse) else {
        return false;
    };
    let Some(at) = held.iter().position(|d| *d == drop) else {
        return false;
    };
    held.remove(at);
    let emptied = held.is_empty();
    let changes = missions.record_loot(&mut g.world.quests, drop.mission, drop.item);
    let line = format!("looted {name}");
    info!("{line}");
    g.log.push(line);
    crate::report_mission_changes(g, missions, changes);
    crate::story::save_quests(g);
    if emptied {
        loot.corpses.remove(&corpse);
        g.corpse_loot.insert(corpse, Some(g.world.now));
    }
    true
}

/// Without SWTOR's HUD there is no loot window: a right-click on a corpse
/// takes everything it holds.
fn take_without_hud(
    mut game: ResMut<Game>,
    mut index: ResMut<QuestIndex>,
    mut loot: ResMut<CorpseLoot>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
) {
    if game.flash_hud {
        return;
    }
    let Some(corpse) = game.loot_request.take() else {
        return;
    };
    let Some(missions) = index.loaded() else {
        return;
    };
    let held = loot.corpses.get(&corpse).cloned().unwrap_or_default();
    for drop in held {
        let name = match (install.as_deref(), catalog.as_deref()) {
            (Some(i), Some(c)) => item_info(&i.0, &c.0, drop.item).name,
            _ => format!("{:016x}", drop.item),
        };
        take(&mut game, missions, &mut loot, corpse, drop, &name);
    }
}

/// Puts the loot effect on each body holding loot, and takes it off once
/// the body is emptied (or comes back).
fn sparkle(
    mut commands: Commands,
    mut loot: ResMut<CorpseLoot>,
    install: Option<Res<viewer::SharedInstall>>,
    mut spec: Local<Option<Option<swtor_world::fx::ResolvedFx>>>,
) {
    let gone: Vec<EntityId> = loot
        .sparkles
        .keys()
        .copied()
        .filter(|id| !loot.corpses.contains_key(id))
        .collect();
    for id in gone {
        if let Some(effect) = loot.sparkles.remove(&id) {
            viewer_bodies::fx::stop_world_fx(&mut commands, effect);
        }
    }
    let wanted: Vec<EntityId> = loot
        .corpses
        .keys()
        .copied()
        .filter(|id| !loot.sparkles.contains_key(id))
        .collect();
    if wanted.is_empty() {
        return;
    }
    let Some(install) = install else {
        return;
    };
    let resolved = spec.get_or_insert_with(|| {
        let fx = swtor_world::fx::resolve(&install.0, MISSION_LOOT_FX, false);
        if fx.is_none() {
            warn!("loot: effect {MISSION_LOOT_FX} not found");
        }
        fx
    });
    let Some(resolved) = resolved.as_ref() else {
        return;
    };
    for id in wanted {
        // The effect's nodes start at its target's `bip01` (`_fxStartLoc
        // TARGET`): the body is both its owner and its target.
        let effect = viewer_bodies::fx::spawn_actor_fx_at(&mut commands, resolved.clone(), id, id);
        loot.sparkles.insert(id, effect);
    }
}

type CharMaterials<'a> = (
    Option<&'a MeshMaterial3d<viewer::skin::SkinMaterial>>,
    Option<&'a MeshMaterial3d<viewer::hair::HairMaterial>>,
    Option<&'a MeshMaterial3d<viewer::eye::EyeMaterial>>,
    Option<&'a MeshMaterial3d<viewer::garment::GarmentMaterial>>,
    Option<&'a MeshMaterial3d<viewer::garment_scrolling::GarmentScrollingMaterial>>,
    Option<&'a MeshMaterial3d<viewer::creature::CreatureMaterial>>,
    Option<&'a MeshMaterial3d<viewer::uber_hueable::UberHueableMaterial>>,
    Option<&'a MeshMaterial3d<viewer::atlas_char::AtlasCharMaterial>>,
);

/// Gives `entity` its own copy of the material it wears.
fn own_copy<M: Material + Clone>(
    commands: &mut Commands,
    entity: Entity,
    worn: Option<&MeshMaterial3d<M>>,
    assets: &mut Assets<M>,
) {
    if let Some(worn) = worn
        && let Some(copy) = assets.get(&worn.0).cloned()
    {
        commands
            .entity(entity)
            .insert(MeshMaterial3d(assets.add(copy)));
    }
}

/// How far an emptied corpse has dissolved (0 whole, 1 gone).
pub(crate) fn fade_at(emptied: u64, now: u64) -> f32 {
    (now.saturating_sub(emptied) as f32 / crate::CORPSE_LOOTED_FADE_MS as f32).clamp(0.0, 1.0)
}

/// Dissolves each emptied corpse over [`crate::CORPSE_LOOTED_FADE_MS`]. The
/// first frame copies its materials (bodies of one kind share them), the
/// next starts the dissolve; a body that comes back is whole again.
#[allow(clippy::type_complexity)]
fn fade(
    mut commands: Commands,
    game: Res<Game>,
    mut loot: ResMut<CorpseLoot>,
    bodies: Query<
        (
            Entity,
            &Body,
            Option<&viewer::atlas_char::CharacterDissolve>,
        ),
        With<SkinnedBody>,
    >,
    children: Query<&Children>,
    worn: Query<CharMaterials>,
    mut assets: (
        ResMut<Assets<viewer::skin::SkinMaterial>>,
        ResMut<Assets<viewer::hair::HairMaterial>>,
        ResMut<Assets<viewer::eye::EyeMaterial>>,
        ResMut<Assets<viewer::garment::GarmentMaterial>>,
        ResMut<Assets<viewer::garment_scrolling::GarmentScrollingMaterial>>,
        ResMut<Assets<viewer::creature::CreatureMaterial>>,
        ResMut<Assets<viewer::uber_hueable::UberHueableMaterial>>,
        ResMut<Assets<viewer::atlas_char::AtlasCharMaterial>>,
    ),
) {
    for (root, body, dissolve) in &bodies {
        let emptied = game.corpse_loot.get(&body.0).copied().flatten();
        let Some(emptied) = emptied.filter(|_| game.world.unit(body.0).is_some_and(|u| !u.alive()))
        else {
            // Whole again (revived), if it was dissolving.
            if dissolve.is_some_and(|d| d.fade > 0.0) {
                commands
                    .entity(root)
                    .insert(viewer::atlas_char::CharacterDissolve { fade: 0.0 });
            }
            continue;
        };
        if loot.fading.insert(root) {
            for e in std::iter::once(root).chain(children.iter_descendants(root)) {
                let Ok((skin, hair, eye, gar, gs, creature, uh, atlas)) = worn.get(e) else {
                    continue;
                };
                own_copy(&mut commands, e, skin, &mut assets.0);
                own_copy(&mut commands, e, hair, &mut assets.1);
                own_copy(&mut commands, e, eye, &mut assets.2);
                own_copy(&mut commands, e, gar, &mut assets.3);
                own_copy(&mut commands, e, gs, &mut assets.4);
                own_copy(&mut commands, e, creature, &mut assets.5);
                own_copy(&mut commands, e, uh, &mut assets.6);
                own_copy(&mut commands, e, atlas, &mut assets.7);
            }
            continue;
        }
        let fade = fade_at(emptied, game.world.now);
        if dissolve.is_none_or(|d| (d.fade - fade).abs() > 0.001) {
            commands
                .entity(root)
                .insert(viewer::atlas_char::CharacterDissolve { fade });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emptied_corpse_dissolves_over_the_looted_fade() {
        assert_eq!(fade_at(10_000, 10_000), 0.0);
        assert!((fade_at(10_000, 11_000) - 0.5).abs() < 1e-6);
        assert_eq!(fade_at(10_000, 10_000 + crate::CORPSE_LOOTED_FADE_MS), 1.0);
        assert_eq!(fade_at(10_000, 5_000), 0.0, "a clock behind the emptying");
    }

    #[test]
    fn the_quest_slot_is_the_game_s_container_slot_number() {
        // conSlotInventory is 1, conSlotLoot 31, conSlotQuest 51.
        assert_eq!(CON_SLOT_QUEST, 51);
    }
}
