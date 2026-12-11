//! The enemy spawner: a searchable list of every enemy record in the
//! install, opened from the options screen. Enter places the chosen enemy in
//! front of the player with its own abilities, look and sounds.
//!
//! The list holds every `npc.…` record whose name has an `enemy` part, such
//! as `npc.location.flashpoint.republic.revan.enemy.prison_sith_warrior`.
//! Each row shows the record's last part in words and, after it, where the
//! record sits, so "sith warrior revan" finds that one.

use bevy::input::{ButtonState, keyboard::KeyboardInput};
use bevy::prelude::*;
use play::EntityId;
use swtor_world::arealist::Area;
use viewer::Game;
use viewer::chooser::Picker;
use viewer_bodies::Body;

/// Every enemy record, read once when the abilities are read.
#[derive(Resource, Default)]
pub struct EnemyList {
    pub records: Vec<String>,
}

/// The spawner's list while it is open.
#[derive(Resource)]
pub struct EnemyPicker(pub Picker);

/// An enemy to place, as the spawner asks.
#[derive(Resource)]
pub struct SpawnRequest(pub String);

/// Opens the list, as the options screen asks.
#[derive(Resource)]
pub struct OpenRequest;

/// Removes every enemy, as the options screen asks.
#[derive(Resource)]
pub struct RemoveRequest;

/// The records the list offers: every `npc.` record with an `enemy` part.
pub fn enemy_records(catalog: &swtor_world::catalog::PrototypeCatalog) -> Vec<String> {
    catalog
        .names_starting_with("npc.")
        .into_iter()
        .filter(|n| n.split('.').any(|part| part == "enemy"))
        .collect()
}

/// A list row: the record's last part in words, then the rest of its path
/// in words, so a search can name either.
fn row(record: &str) -> Area {
    let mut parts: Vec<&str> = record.split('.').collect();
    let last = parts.pop().unwrap_or(record);
    let words = |s: &str| s.replace('_', " ");
    let place: Vec<String> = parts
        .iter()
        .skip(1)
        .filter(|p| **p != "enemy" && **p != "location")
        .map(|p| words(p))
        .collect();
    Area {
        id: record.to_string(),
        name: format!("{}  ·  {}", words(last), place.join(" ")),
    }
}

/// Opens the list.
pub fn open(commands: &mut Commands, game: &mut Game, list: Option<&EnemyList>) {
    let Some(list) = list.filter(|l| !l.records.is_empty()) else {
        game.log
            .push("spawner: no enemy records were read from an install".into());
        return;
    };
    let rows: Vec<Area> = list.records.iter().map(|r| row(r)).collect();
    commands.insert_resource(EnemyPicker(Picker::new(&rows)));
    // The list takes the keys while it is open, as the creator does.
    game.creating = true;
}

fn close(commands: &mut Commands, game: &mut Game) {
    commands.remove_resource::<EnemyPicker>();
    game.creating = false;
}

/// The list's keys: typing filters it, the arrows and Page keys move, Enter
/// places the chosen enemy and keeps the list open for another, and Esc
/// clears the filter, then closes the list.
#[allow(clippy::too_many_arguments)]
pub fn keys(
    mut commands: Commands,
    picker: Option<ResMut<EnemyPicker>>,
    open_request: Option<Res<OpenRequest>>,
    list: Option<Res<EnemyList>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut frames: Local<u32>,
) {
    // `OPENHERO_SPAWN=<words>`: a test run places the first enemy whose
    // record holds every word, once the list has been read, and again every
    // `OPENHERO_SPAWN_EVERY` frames (default never).
    static SPAWN_WORDS: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    static SPAWN_EVERY: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let spawn_words = SPAWN_WORDS.get_or_init(|| {
        std::env::var("OPENHERO_SPAWN")
            .ok()
            .map(|w| w.split_whitespace().map(str::to_lowercase).collect())
    });
    if let (Some(words), Some(list)) = (spawn_words.as_deref(), list.as_deref())
        && !list.records.is_empty()
    {
        *frames += 1;
        let every = *SPAWN_EVERY.get_or_init(|| {
            std::env::var("OPENHERO_SPAWN_EVERY")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        });
        if (*frames == 120 || (every > 0 && *frames > 120 && (*frames - 120).is_multiple_of(every)))
            && let Some(record) = list
                .records
                .iter()
                .find(|r| words.iter().all(|w| r.to_lowercase().contains(w)))
        {
            commands.insert_resource(SpawnRequest(record.clone()));
        }
    }
    if open_request.is_some() {
        commands.remove_resource::<OpenRequest>();
        open(&mut commands, &mut game, list.as_deref());
        typed.clear();
        return;
    }
    let Some(mut picker) = picker else {
        typed.clear();
        return;
    };
    let p = &mut picker.0;
    for input in typed.read() {
        if input.state != ButtonState::Pressed {
            continue;
        }
        if let Some(text) = &input.text {
            p.type_text(text);
        }
    }
    if keys.just_pressed(KeyCode::Backspace) {
        p.erase();
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        p.step(-1);
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        p.step(1);
    }
    if keys.just_pressed(KeyCode::PageUp) {
        p.page(-1);
    }
    if keys.just_pressed(KeyCode::PageDown) {
        p.page(1);
    }
    if keys.just_pressed(KeyCode::Home) {
        p.first();
    }
    if keys.just_pressed(KeyCode::End) {
        p.last();
    }
    if keys.just_pressed(KeyCode::Escape) && !p.clear() {
        close(&mut commands, &mut game);
        return;
    }
    if (keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter))
        && let Some(area) = p.chosen()
    {
        commands.insert_resource(SpawnRequest(area.id.clone()));
    }
}

/// The panel's heading and rows, for the HUD.
pub fn pick_list(picker: &EnemyPicker) -> viewer_hud::PickList {
    let p = &picker.0;
    let title = if p.filter().is_empty() {
        format!("Spawn an enemy: {} enemy records", p.total())
    } else {
        format!(
            "Spawn an enemy: {} of {} match \"{}\"",
            p.len(),
            p.total(),
            p.filter()
        )
    };
    viewer_hud::PickList {
        title,
        rows: p.lines(),
        hint: "Type words of a name or place to filter, Backspace erases a letter.\n\
Up/Down move, PageUp/PageDown jump 16, Enter spawns it in front of you, Esc clears or closes"
            .into(),
    }
}

/// The first id no unit uses, from 100 up, so spawned enemies never take
/// the player's or a stand-in's id.
pub fn free_id(world: &sim::World) -> EntityId {
    // Never an id given before, even when its unit has left the world: a
    // foe a mission step parks (`Game::phased_units`) keeps its id.
    static HIGHEST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(99);
    let most = world.units.iter().map(|u| u.id.0).max().unwrap_or(0);
    let next = most.max(HIGHEST.load(std::sync::atomic::Ordering::Relaxed)) + 1;
    HIGHEST.fetch_max(next, std::sync::atomic::Ordering::Relaxed);
    EntityId(next)
}

/// Takes every enemy out: their units, their capsules and their bodies.
pub fn remove_enemies(
    mut commands: Commands,
    request: Option<Res<RemoveRequest>>,
    mut game: ResMut<Game>,
    mut walk: Option<ResMut<viewer::Walk>>,
    bodies: Query<(Entity, &Body)>,
) {
    if request.is_none() {
        return;
    }
    commands.remove_resource::<RemoveRequest>();
    let gone: Vec<EntityId> = game
        .world
        .units
        .iter()
        .filter(|u| u.hostile)
        .map(|u| u.id)
        .collect();
    game.world.units.retain(|u| !u.hostile);
    for id in &gone {
        game.foe_records.remove(id);
        game.foe_names.remove(id);
        if let Some(walk) = walk.as_deref_mut() {
            walk.foes.remove(id);
        }
    }
    for (entity, body) in &bodies {
        if gone.contains(&body.0) {
            commands.entity(entity).despawn();
        }
    }
    if game.soft.current.is_some_and(|t| gone.contains(&t)) {
        game.soft.current = None;
    }
    if let Some(me) = game.world.units.iter_mut().find(|u| u.id == viewer::PLAYER) {
        me.target = None;
    }
    game.log
        .push(format!("spawner: {} enemies removed", gone.len()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_never_given_twice_even_after_its_unit_leaves() {
        let mut world = sim::World::default();
        let first = free_id(&world);
        world.units.push(sim::Unit::new(first, 100, [0, 0, 0], true));
        let second = free_id(&world);
        assert!(second.0 > first.0);
        // The newest foe is parked (taken out of the world): its id stays
        // its own.
        world.units.push(sim::Unit::new(second, 100, [0, 0, 0], true));
        world.units.retain(|u| u.id != second);
        assert!(free_id(&world).0 > second.0);
    }
}
