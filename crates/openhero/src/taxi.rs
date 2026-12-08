//! SWTOR's taxis. Using a taxi pad opens the HUD's own taxi window
//! (`UI.Window.TaxiWindow`, drawn by `bwaui_taxi`) over the area's map: the
//! area's terminals, the routes between them and each one's fare from here.
//! Clicking one (`cmdTakeTaxiRoute`) pays the fare and flies the player
//! there along the routes' own area paths. A terminal can only be flown to
//! once the character has been to it, as in the game ("You've discovered a
//! new taxi terminal"); the ones found are kept with the character.
//!
//! The network is read from the game's data ([`swtor_world::taxi`]).

use std::collections::HashSet;
use std::sync::Mutex;

use bevy::prelude::*;
use flash_hud::Value;
use swtor_world::taxi::{Terminal, fare, route};

use crate::Game;
use crate::flash::Overlay;

/// `TaxiWindow.TERMINAL_*`: where the player stands, one they can fly to,
/// and one they cannot (yet).
const TERMINAL_ORIGIN: f64 = 0.0;
const TERMINAL_CONNECTED: f64 = 1.0;
const TERMINAL_DISCONNECTED: f64 = 2.0;
/// How close a pad has to be to be the one used, and to be discovered, in
/// metres.
const PAD_REACH: f32 = 15.0;
/// How fast a taxi flies, in metres a second.
const SPEED: f32 = 22.0;
/// The credits a character starts with: the HUD shows the same.
const START_CREDITS: i64 = 10_000;

/// A pad the player used, by its place (metres): set by the interaction,
/// taken by [`open`].
static USED: Mutex<Option<[f32; 3]>> = Mutex::new(None);
/// The terminal the player clicked in the window, by the window's id.
static PICKED: Mutex<Option<u32>> = Mutex::new(None);
/// The window was closed.
static CLOSED: Mutex<bool> = Mutex::new(false);

/// The player used a taxi pad at `at`.
pub(crate) fn use_pad(at: [f32; 3]) {
    if let Ok(mut u) = USED.lock() {
        *u = Some(at);
    }
}

/// The player uses the pad they stand at (the test script's `taxi:open`).
pub(crate) fn use_pad_here() {
    use_pad([f32::NAN; 3]);
}

/// The player clicked a terminal (`cmdTakeTaxiRoute`).
pub(crate) fn pick(id: u32) {
    if let Ok(mut p) = PICKED.lock() {
        *p = Some(id);
    }
}

/// The window was closed (`hideTaxiMap`).
pub(crate) fn close() {
    if let Ok(mut c) = CLOSED.lock() {
        *c = true;
    }
}

/// The area's taxi network, read once per area, and what the player has
/// of it.
#[derive(Resource)]
pub(crate) struct Taxis {
    area: String,
    terminals: Vec<Terminal>,
    /// The terminals the character has been to, by record name.
    discovered: HashSet<String>,
    /// For whom `discovered` was read.
    toon: Option<u32>,
    credits: i64,
}

impl Default for Taxis {
    fn default() -> Self {
        Self {
            area: String::new(),
            terminals: Vec::new(),
            discovered: HashSet::new(),
            toon: None,
            credits: START_CREDITS,
        }
    }
}

impl Taxis {
    fn by_id(&self, id: u64) -> Option<&Terminal> {
        self.terminals.iter().find(|t| t.id == id)
    }

    /// The window's id for a terminal: its place in the list, from 1.
    fn ui_id(&self, id: u64) -> f64 {
        self.terminals
            .iter()
            .position(|t| t.id == id)
            .map_or(0.0, |i| (i + 1) as f64)
    }

    fn known(&self, t: &Terminal) -> bool {
        self.discovered.contains(&t.record)
    }
}

/// A terminal's pad, in metres.
fn pad(t: &Terminal) -> Vec3 {
    Vec3::from(t.at) * swtor_world::spawners::GR2_TO_METRES
}

/// Where the found terminals are kept: beside the character's quest log.
fn discovered_path(toon: Option<u32>) -> Option<std::path::PathBuf> {
    let dir = input::settings_dir()?;
    Some(match toon {
        Some(id) => dir.join("characters").join(format!("{id}.taxis")),
        None => dir.join("taxis.txt"),
    })
}

fn save_discovered(taxis: &Taxis) {
    let Some(path) = discovered_path(taxis.toon) else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut names: Vec<&String> = taxis.discovered.iter().collect();
    names.sort();
    let text: String = names.iter().map(|n| format!("{n}\n")).collect();
    let _ = std::fs::write(path, text);
}

/// Reads the area's network when the area changes, and the character's
/// found terminals when the character does; finds the terminals the player
/// walks up to.
pub(crate) fn track(
    mut taxis: ResMut<Taxis>,
    mut game: ResMut<Game>,
    area: Option<Res<viewer::AreaPlay>>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    walk: Option<Res<viewer::Walk>>,
    time: Res<Time>,
    mut last: Local<f32>,
) {
    let toon = crate::story::current_toon();
    if taxis.toon != toon || (taxis.discovered.is_empty() && taxis.toon.is_none()) {
        taxis.toon = toon;
        taxis.discovered = discovered_path(toon)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|text| {
                text.lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
    }
    let (Some(area), Some(install), Some(catalog)) = (area, install, catalog) else {
        return;
    };
    if taxis.area != area.id {
        taxis.area = area.id.clone();
        taxis.terminals = swtor_world::taxi::terminals(&install.0, &catalog.0, &area.id);
        if !taxis.terminals.is_empty() {
            info!(
                "taxis: {} terminal(s) in area {}",
                taxis.terminals.len(),
                area.id
            );
        }
    }
    if time.elapsed_secs() - *last < 0.5 {
        return;
    }
    *last = time.elapsed_secs();
    let Some(feet) = walk.and_then(|w| w.feet(&game.world)) else {
        return;
    };
    let found: Vec<String> = taxis
        .terminals
        .iter()
        .filter(|t| !taxis.known(t) && pad(t).distance(feet) < PAD_REACH)
        .map(|t| t.record.clone())
        .collect();
    if !found.is_empty() {
        for record in found {
            taxis.discovered.insert(record);
        }
        save_discovered(&taxis);
        game.log
            .push("You've discovered a new taxi terminal".into());
    }
}

/// The taxi window, while it is up: the terminal the player stands at.
#[derive(Resource)]
pub(crate) struct TaxiWindow {
    origin: u64,
}

/// Opens the taxi window when the player uses a pad: the area's terminals
/// on its map, with each one's fare from here.
pub(crate) fn open(
    mut commands: Commands,
    mut taxis: ResMut<Taxis>,
    mut game: ResMut<Game>,
    overlay: Option<ResMut<Overlay>>,
    window: Option<Res<TaxiWindow>>,
    walk: Option<Res<viewer::Walk>>,
) {
    let Some(at) = USED.lock().ok().and_then(|mut u| u.take()) else {
        return;
    };
    let Some(mut overlay) = overlay else { return };
    let at = if at[0].is_nan() {
        match walk.as_deref().and_then(|w| w.feet(&game.world)) {
            Some(feet) => feet,
            None => return,
        }
    } else {
        Vec3::from(at)
    };
    let Some(origin) = taxis
        .terminals
        .iter()
        .min_by(|a, b| pad(a).distance(at).total_cmp(&pad(b).distance(at)))
        .filter(|t| pad(t).distance(at) < PAD_REACH * 2.0)
        .cloned()
    else {
        game.log.push("This terminal appears to be dead.".into());
        return;
    };
    if window.is_some() {
        return;
    }
    if taxis.discovered.insert(origin.record.clone()) {
        save_discovered(&taxis);
    }
    // The window draws the World Map's picture (`img://rtt_worldmap`): the
    // area's top page, where its taxi pads are noted, and its bounds, x
    // then z as the World Map places its notes.
    let bounds = crate::flash::show_taxi_map(&mut overlay, pad(&origin))
        .map(|b| b.map(f64::from))
        .or_else(|| {
            overlay
                .last_map_info
                .bounds
                .map(|b| [b[0], b[2], b[3], b[5]])
        });
    let thread = &overlay.thread;
    if let Some(b) = bounds {
        thread.invoke(
            "setTaxiMapCoordinates",
            b.iter().map(|v| Value::Number(*v)).collect(),
        );
    }
    let origin_ui = taxis.ui_id(origin.id);
    for t in &taxis.terminals {
        let legs = route(&taxis.terminals, origin.id, t.id);
        let (kind, cost) = if t.id == origin.id {
            (TERMINAL_ORIGIN, 0)
        } else {
            match &legs {
                Some(legs) if taxis.known(t) => (TERMINAL_CONNECTED, fare(&taxis.terminals, legs)),
                _ => (TERMINAL_DISCONNECTED, 0),
            }
        };
        let place = pad(t);
        thread.invoke(
            "addTaxiTerminalData",
            vec![
                Value::Number(taxis.ui_id(t.id)),
                Value::Number(f64::from(place.x)),
                Value::Number(f64::from(place.z)),
                Value::String(t.name.clone()),
                Value::Number(kind),
                Value::Number(cost as f64),
                Value::Number(0.0),
                Value::String(String::new()),
            ],
        );
        // The way there, terminal by terminal, for the window's route line.
        let line: Vec<Value> = legs
            .unwrap_or_default()
            .iter()
            .map(|id| Value::Number(taxis.ui_id(*id)))
            .collect();
        flash_hud::set_answer(
            &format!("getsTaxiRoute:{origin_ui}:{}", taxis.ui_id(t.id)),
            Value::List(line),
        );
    }
    for t in &taxis.terminals {
        for r in &t.routes {
            if taxis.by_id(r.to).is_some() {
                thread.invoke(
                    "addTaxiRouteData",
                    vec![
                        Value::Number(taxis.ui_id(t.id)),
                        Value::Number(taxis.ui_id(r.to)),
                    ],
                );
            }
        }
    }
    thread.invoke(
        "setOriginTerminalData",
        vec![Value::Number(origin_ui), Value::String(origin.name.clone())],
    );
    thread.invoke("setPlayerMoney", vec![Value::Number(taxis.credits as f64)]);
    thread.invoke("onChangedGuiTaxiEnabled", vec![Value::Bool(true)]);
    info!("taxis: window open at {}", origin.name);
    commands.insert_resource(TaxiWindow { origin: origin.id });
}

/// The flight under way: the line the speeder follows (metres), how far
/// along it is, where the player steps off, and the speeder.
#[derive(Resource)]
pub(crate) struct TaxiRide {
    line: Vec<Vec3>,
    travelled: f32,
    landing: Vec3,
    to: String,
    /// Where the speeder is and which way it points (yaw, radians).
    at: Vec3,
    yaw: f32,
    speeder: Option<Entity>,
    done: bool,
}

/// The taxi speeder SWTOR parks by its pads and flies its routes with.
const SPEEDER: &str = "/resources/art/static/vehicle/neutral/speeder/veh_neu_taxi_air_speeder.gr2";
/// The clip a passenger sits in.
const SEATED: [&str; 2] = [
    "as_mount_landspeeder_sit_idle_1",
    "as_mount_landspeeder_ride_idle_1",
];
/// Where the passenger's feet are in the speeder (its own space, metres).
const SEAT: Vec3 = Vec3::new(0.0, 0.55, 0.6);
/// The speeder model's nose points down its -Z.
const NOSE_TURN: f32 = std::f32::consts::PI;

/// An area path by name, in metres, the right way round.
fn path_points(paths: &[fmt_swtor::area::Path], name: &str, reversed: bool) -> Option<Vec<Vec3>> {
    let name = name.to_ascii_lowercase();
    let p = paths.iter().find(|p| p.fqn.to_ascii_lowercase() == name)?;
    let mut pts: Vec<Vec3> = p
        .points
        .iter()
        .map(|pt| Vec3::from(pt.position) * swtor_world::spawners::GR2_TO_METRES)
        .collect();
    if reversed {
        pts.reverse();
    }
    (pts.len() >= 2).then_some(pts)
}

/// Acts on the window: a clicked terminal is paid for and flown to; a
/// closed window goes.
pub(crate) fn choose(
    mut commands: Commands,
    mut taxis: ResMut<Taxis>,
    mut game: ResMut<Game>,
    mut overlay: Option<ResMut<Overlay>>,
    window: Option<Res<TaxiWindow>>,
    area: Option<Res<viewer::AreaPlay>>,
    walk: Option<Res<viewer::Walk>>,
) {
    let picked = PICKED.lock().ok().and_then(|mut p| p.take());
    let closed = CLOSED
        .lock()
        .map(|mut c| std::mem::take(&mut *c))
        .unwrap_or(false);
    let Some(window) = window else { return };
    let shut = |commands: &mut Commands, overlay: &mut Option<ResMut<Overlay>>| {
        if let Some(o) = overlay.as_deref_mut() {
            o.thread
                .invoke("onChangedGuiTaxiEnabled", vec![Value::Bool(false)]);
            crate::flash::redraw_maps(o);
        }
        commands.remove_resource::<TaxiWindow>();
    };
    if closed && picked.is_none() {
        shut(&mut commands, &mut overlay);
        return;
    }
    let Some(picked) = picked else { return };
    let Some(to) = taxis
        .terminals
        .get(picked.saturating_sub(1) as usize)
        .cloned()
    else {
        return;
    };
    let Some(legs) = route(&taxis.terminals, window.origin, to.id).filter(|_| taxis.known(&to))
    else {
        game.log
            .push("This taxi does not connect to this destination.".into());
        return;
    };
    let cost = fare(&taxis.terminals, &legs);
    if cost > taxis.credits {
        game.log.push("Insufficient Credits".into());
        return;
    }
    taxis.credits -= cost;
    if let Some(o) = overlay.as_deref() {
        o.thread.invoke(
            "setPlayerMoney",
            vec![
                Value::String(credits_text(taxis.credits)),
                Value::Number(taxis.credits as f64),
            ],
        );
    }
    shut(&mut commands, &mut overlay);
    // The flight: each leg's own path, the right way round; a leg with no
    // path flies straight.
    let paths = area
        .as_deref()
        .map(|a| a.area.paths.as_slice())
        .unwrap_or_default();
    let mut line: Vec<Vec3> = walk.and_then(|w| w.feet(&game.world)).into_iter().collect();
    for pair in legs.windows(2) {
        let (Some(a), Some(b)) = (taxis.by_id(pair[0]), taxis.by_id(pair[1])) else {
            continue;
        };
        let leg = a.routes.iter().find(|r| r.to == b.id);
        let along = leg.and_then(|r| path_points(paths, r.path.as_deref()?, r.reversed));
        match along {
            Some(pts) => line.extend(pts),
            None => line.extend([pad(a) + Vec3::Y * 8.0, pad(b) + Vec3::Y * 8.0]),
        }
    }
    // The terminal's own landing path brings the speeder down at its pad;
    // the passenger steps off where it ends.
    if let Some(pts) = to
        .arrival
        .as_deref()
        .and_then(|a| path_points(paths, a, false))
    {
        line.extend(pts);
    }
    let landing = line
        .last()
        .copied()
        .filter(|l| l.distance(pad(&to)) < 40.0)
        .unwrap_or(pad(&to));
    line.push(landing);
    game.log
        .push(format!("Taking a taxi to {} ({cost} credits)", to.name));
    info!(
        "taxis: flying {} leg(s), {} point(s), to {}",
        legs.len() - 1,
        line.len(),
        to.name
    );
    let start = line.first().copied().unwrap_or(landing);
    commands.insert_resource(TaxiRide {
        line,
        travelled: 0.0,
        landing,
        to: to.name.clone(),
        at: start,
        yaw: game.facing,
        speeder: None,
        done: false,
    });
}

/// `10000` as the HUD writes credits: `10,000`.
fn credits_text(n: i64) -> String {
    let digits = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// Flies the player along the ride's line after the sim has moved them, so
/// nothing of the walk (gravity, the floor) holds them; lands them on the
/// destination's pad.
pub(crate) fn fly(
    ride: Option<ResMut<TaxiRide>>,
    mut game: ResMut<Game>,
    walk: Option<ResMut<viewer::Walk>>,
    time: Res<Time>,
) {
    let (Some(mut ride), Some(mut walk)) = (ride, walk) else {
        return;
    };
    if ride.done {
        return;
    }
    game.movement = (0.0, 0.0);
    ride.travelled += SPEED * time.delta_secs();
    let mut left = ride.travelled;
    let mut at = None;
    let mut heading = None;
    for w in ride.line.windows(2) {
        let seg = w[1] - w[0];
        let len = seg.length();
        if len < 1e-3 {
            continue;
        }
        if left <= len {
            at = Some(w[0] + seg * (left / len));
            heading = Some(seg);
            break;
        }
        left -= len;
    }
    let (here, done) = match at {
        Some(p) => (p, false),
        None => (ride.landing, true),
    };
    if let Some(h) = heading.filter(|h| h.x.abs() + h.z.abs() > 1e-3) {
        // Turning eases in, so a corner of the path does not snap the
        // speeder round.
        let want = h.x.atan2(h.z);
        let mut d = (want - ride.yaw).rem_euclid(std::f32::consts::TAU);
        if d > std::f32::consts::PI {
            d -= std::f32::consts::TAU;
        }
        ride.yaw += d * (time.delta_secs() * 4.0).min(1.0);
    }
    ride.at = here;
    // The passenger sits in the speeder; at the end they stand on the pad.
    let feet = if done {
        here
    } else {
        here + Quat::from_rotation_y(ride.yaw) * SEAT
    };
    walk.motion = viewer::collision::Motion {
        feet: viewer::bevy_to_area(feet),
        ..Default::default()
    };
    // The sim's yaw is from its forward axis, which is Bevy's -Z.
    game.facing = (ride.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU);
    if let Some(me) = game
        .world
        .units
        .iter_mut()
        .find(|u| u.id == sim::demo::PLAYER)
    {
        me.position[0] = (feet.x * 100.0).round() as i32;
        me.position[1] = (-feet.z * 100.0).round() as i32;
        me.position[2] = (feet.y * 100.0).round() as i32;
    }
    if done {
        let line = format!("Arrived at {}", ride.to);
        info!("taxis: {line}");
        game.log.push(line);
        ride.done = true;
    }
}

/// Puts the speeder under the passenger and sits them in it when a ride
/// starts, moves it with the ride, and takes both away when it lands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn speeder(
    mut commands: Commands,
    ride: Option<ResMut<TaxiRide>>,
    area: Option<ResMut<viewer::AreaMaterials>>,
    mut builder: Option<ResMut<viewer_bodies::TestBodyBuilder>>,
    mut gestures: ResMut<viewer_bodies::GestureCache>,
    mut bodies: Query<(&viewer_bodies::Body, &mut viewer_bodies::SkinnedBody)>,
    mut places: Query<&mut Transform>,
    (mut meshes, mut materials, mut images): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<Image>>,
    ),
) {
    let Some(mut ride) = ride else { return };
    let player = bodies
        .iter_mut()
        .find(|(b, _)| b.0 == sim::demo::PLAYER)
        .map(|(_, s)| s);
    if ride.done {
        if let Some(e) = ride.speeder.take() {
            commands.entity(e).despawn();
        }
        if let Some(mut body) = player {
            body.cutscene_anim.clear_posture();
        }
        commands.remove_resource::<TaxiRide>();
        return;
    }
    let turn = Quat::from_rotation_y(ride.yaw + NOSE_TURN);
    if let Some(e) = ride.speeder {
        if let Ok(mut t) = places.get_mut(e) {
            t.translation = ride.at;
            t.rotation = turn;
        }
        return;
    }
    let Some(mut area) = area else {
        warn!("taxis: no area materials for the speeder");
        return;
    };
    let area = &mut *area;
    let install = area.install.clone();
    let root = commands
        .spawn((
            // The model's meshes come in metres already.
            Transform::from_translation(ride.at).with_rotation(turn),
            Visibility::default(),
        ))
        .id();
    let model = install
        .read(SPEEDER)
        .and_then(Result::ok)
        .and_then(|bytes| fmt_swtor::gr2::read(&bytes).ok());
    if model.is_none() {
        warn!("taxis: {SPEEDER} did not read");
    }
    if let Some(mut model) = model {
        // Its collision hull is a mesh of its own, not drawn.
        model
            .meshes
            .retain(|m| !m.name.to_ascii_lowercase().contains("collision"));
        for (name, mesh) in viewer::model::meshes(&model) {
            let material = fmt_swtor::mat::install_path(&name)
                .and_then(|path| {
                    area.library
                        .at(&install, &path, &mut materials, &mut images)
                })
                .unwrap_or_else(|| materials.add(StandardMaterial::default()));
            commands.spawn((
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
                Transform::default(),
                ChildOf(root),
            ));
        }
    }
    ride.speeder = Some(root);
    info!(
        "taxis: speeder up, passenger {}",
        if player.is_some() {
            "seated"
        } else {
            "not found"
        }
    );
    // The passenger sits.
    if let Some(mut body) = player {
        let folder = body.set.folder.clone();
        let skeleton = body.set.skeleton.clone();
        let mut local = None;
        let names = builder
            .as_deref_mut()
            .map(|b| &mut b.clip_names)
            .unwrap_or(&mut local);
        if let Some((clip, map)) = SEATED.iter().find_map(|c| {
            viewer_bodies::load_gesture_clip(&mut gestures, &install, names, &folder, &skeleton, c)
        }) {
            body.cutscene_anim
                .set_posture(clip, map, true, &Default::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_are_written_with_thousands() {
        assert_eq!(credits_text(10_000), "10,000");
        assert_eq!(credits_text(990), "990");
        assert_eq!(credits_text(1_234_567), "1,234,567");
    }
}
