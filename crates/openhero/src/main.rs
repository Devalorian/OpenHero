//! `openhero`: a window onto the sim, on placeholder shapes.
//!
//! Everything a player does goes through the same layers as the real game
//! will: devices to `input` actions, actions to `play` intents, intents to
//! the deterministic `sim` at 40 ticks a second. Classic and action cameras,
//! keyboard and mouse or gamepad (or both), tab and reticle targeting,
//! hold-to-attack and the one-button rotation all work here.
//!
//! `--demo` (or `OPENHERO_DEMO=1`) plays a captioned tour of every
//! feature on its own, looping.
//!
//! `--demo-ship` (or `OPENHERO_DEMO_SHIP=1`) fills the run's settings from
//! `data/demo/ship.txt`: the Republic ship's area, the droid's conversation,
//! the Jedi Knight class, the quest step that conversation starts at and the
//! two clips, found by name through a hash dictionary, so the first two
//! milestones are one command. A variable the environment already sets wins
//! over the file, and `--preset <path>` reads another one.
//!
//! `OPENHERO_SHOT=out.png` runs a short scripted fight (action camera if
//! `OPENHERO_SHOT_ACTION=1`, the options screen open at the end if
//! `OPENHERO_SHOT_MENU=1`), saves a screenshot and exits: for checking the
//! viewer on a machine with no one at it. `OPENHERO_SHOT_FRAME=n` takes the
//! screenshot at frame n instead of the end of the fight, which is how a
//! still of the opening view is taken.
//!
//! `OPENHERO_MODEL=<path or hash>` shows a `.gr2` model from the install
//! (`OPENHERO_GAME_DIR`) on a stand, checker-textured.
//!
//! `OPENHERO_CNV=<name or id>` reports where a conversation from the
//! install starts for the saved quest log (`OPENHERO_QUEST_STEP=<n>` sets
//! its quests to step n first).
//!
//! `OPENHERO_CLIP=<path or hash>` plays a `.jba` clip from the install on
//! an original mannequin and on the player: a block at each joint of the
//! game's humanoid skeleton (`OPENHERO_SKELETON` names another).
//! `OPENHERO_IDLE_CLIP` and `OPENHERO_WALK_CLIP` supply separate idle and
//! movement clips; without them, `OPENHERO_CLIP` is used for both. A value
//! that starts with `find:` names an animation rather than a path: it is
//! searched for among the install's file names from a hash dictionary
//! (`OPENHERO_NAMES`, or the demo preset's `names`), with the first name it
//! answers winning.
//!
//! `OPENHERO_APPEARANCE=<npc.…|npp.…>` dresses a stand-in beside the
//! mannequin in that record's whole look — body, head, hair and armour,
//! each slot resolved through its own `art/dynamic` index. The parts are in
//! their rest pose; nothing is skinned yet (`tor outfit` prints the same
//! look headlessly).
//!
//! `OPENHERO_PLAYER=<npc.…|npp.…>` does the same for the player: the body
//! replaces the placeholder in an area, skinned to its own body type, and
//! plays that body type's idle, walk, run and backward clips. The moving
//! clip follows the movement's direction and the sprint toggle, and resets
//! when the gait changes. SWTOR has no side-step clip, so a strafe is built
//! from the walk and run clips by yawing the pelvis while the chest stays
//! forward.
//!
//! `--create` (or `OPENHERO_CREATE=1`) opens the character creator as soon
//! as an area has loaded; the options screen opens it too. The creator saves
//! the player's own character as `character.look` in OpenHero's settings
//! folder, and from then on the player wears it whenever `OPENHERO_PLAYER`
//! is not set. `OPENHERO_PLAYER=character` asks for it by name, and
//! `OPENHERO_PLAYER=look:<file>` wears any saved look.
//!
//! The occlusion pass is off unless `OPENHERO_OCCLUSION=1` turns it on.
//! While it is off, every placed prop draws and is decoded as the area is
//! built, rather than as the frame comes to see it. The log counts what the pass hides and times it — the pass's
//! own cost each frame, and each look that decoded a prop's maps — so a prop
//! that vanished, or a hitch when a room came into view, can be laid at the
//! pass's door.

// Bevy's queries spell out their filters; that is how it is meant to read.
#![allow(clippy::type_complexity)]

use bevy::anti_alias::fxaa::Fxaa;
use bevy::camera::{PerspectiveProjection, Projection};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::input::gamepad::{Gamepad, GamepadAxis, GamepadButton};
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::input::{ButtonState, keyboard::KeyboardInput};
use bevy::light::NotShadowCaster;
use bevy::light::cluster::{ClusterConfig, ClusterFarZMode, ClusterZConfig, GlobalClusterSettings};
use bevy::pbr::{DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui::{RelativeCursorPosition, UiScale};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use input::{Action, Device, Frame, Mapper, Modifiers, PadAxis, Profile, Source};
use play::camera::{Mode, Rig};
use play::queue::{Press, Queue};
use play::repeat::Repeater;
use play::rotation::ability;
use play::targeting::{self, Candidate, Soft};
use play::{AbilityId, Aim, EntityId, Intent};
use sim::{Defence, Event, Refusal, World};

mod creator;
use swtor_prep::combat::Refused;
use swtor_world::occlusion::{Box3, Occluder, Occlusion, Sight, View};
use viewer::options::{KEYBOARD, Menu, Nav, Outcome, PAD, SubtitleStyle, bound};
use viewer::*;
use viewer_lighting::*;
use viewer_music::*;
use viewer_bodies::driven;
use viewer_bodies::*;

#[cfg(feature = "flash_hud")]
mod flash;
mod hud;

fn main() {
    if std::env::args().any(|arg| arg == "--setup") {
        let mut app = App::new();
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "OpenHero setup".into(),
                resolution: (760, 420).into(),
                resize_constraints: viewer::display::window_limits(),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(viewer::setup::SetupPlugin)
        .run();
        if viewer::setup::finished() {
            let error = viewer::setup::restart();
            eprintln!("could not restart OpenHero: {error}");
        }
        return;
    }

    viewer::setup::apply_saved_game_dir();
    ship_demo();
    let shot = std::env::var("OPENHERO_SHOT").ok();
    let cmds = console_commands();
    let player_run = viewer::crash::PlayerRun::of(shot.is_some() || cmds.is_some());
    viewer::crash::dialog_on_lost_device(player_run);
    let run_folder = viewer::crash::make_run_folder();
    if let Some(folder) = &run_folder {
        viewer::crash::install_hook(folder.clone(), viewer::crash::facts());
        if player_run.0 {
            viewer::crash::mark(folder, viewer::crash::PLAYER);
            if let Some(runs) = viewer::crash::runs_dir() {
                if let Some(previous) = viewer::crash::unexpected_end(&runs, folder) {
                    viewer::crash::mark(&previous, viewer::crash::SEEN);
                    if viewer::crash::lost_device_in(&previous) {
                        eprintln!(
                            "note: previous run ended after a graphics driver reset ({})",
                            previous.display()
                        );
                    } else {
                        eprintln!(
                            "note: previous run ended unexpectedly ({})",
                            previous.display()
                        );
                    }
                }
                viewer::crash::prune(&runs, 10);
            }
        }
    }

    let reset_display = std::env::args().any(|arg| arg == "--reset-display");
    let (mut display_cfg, display_reset) = viewer::display::Display::load(reset_display);
    if std::env::var("OPENHERO_NO_VSYNC").is_ok_and(|v| v == "1") {
        display_cfg.vsync = false;
    }
    if let Some(reset) = &display_reset {
        eprintln!("note: {}", reset.notice());
    }
    let window_resolution = display_cfg.size.map_or(
        (play::camera::WINDOW_WIDTH, play::camera::WINDOW_HEIGHT),
        |s| (s.x, s.y),
    );

    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "OpenHero viewer".into(),
            // The shape the occlusion pass judges from as well: `ASPECT`
            // says how wide over tall, so the window and the report agree.
            resolution: window_resolution.into(),
            mode: display_cfg.window_mode(),
            present_mode: display_cfg.present_mode(),
            resize_constraints: viewer::display::window_limits(),
            ..default()
        }),
        ..default()
    }))
    .insert_resource(player_run)
    .insert_resource(display_cfg)
    .add_plugins(viewer::crash::DeviceLostPlugin)
    .add_plugins(viewer::display::DisplayPlugin)
    .add_plugins(viewer::colorcube::ColorCubePlugin)
    .add_plugins(viewer::eye::EyePlugin)
    .add_plugins(viewer::tune::TuningPlugin)
    .add_plugins(LightingPlugin)
    .add_plugins(MusicPlugin)
    .add_plugins(BodiesPlugin)
    .configure_sets(Update, MusicSet.after(speak))
    .configure_sets(Update, LightingSet.after(sync))
    .add_systems(Update, light_focus.after(sync).before(LightingSet))
    .add_systems(Startup, viewer::crash::refuse_software_adapter)
    .add_systems(Update, update_crash_breadcrumbs)
    // Bevy packs every shadow-casting SpotLight into layers of the
    // `directional_light_shadow_map_texture` 2D array. At the default 2048 px
    // each layer costs 16 MB, so room transitions that reallocate 24+ layers
    // spike VRAM by ~450 MB and trigger `OutOfMemory` on mid-range GPUs.
    // 1024 px keeps the whole array under 64 MB while keeping crisp shadows.
    .insert_resource(bevy::light::DirectionalLightShadowMap { size: 1024 })
    .insert_resource(Time::<Fixed>::from_hz(1000.0 / sim::TICK as f64))
    .insert_resource(ClearColor(Color::srgb(0.52, 0.62, 0.72)))
    .insert_resource(new_game(shot.is_some()))
    .add_systems(Startup, creator::ask_at_start)
    .init_resource::<Walk>()
    .init_resource::<AreaStages>()
    .init_resource::<CutsceneState>()
    .add_systems(Startup, (load_animations, load_area_play).before(setup))
    .add_systems(Startup, setup)
    .add_systems(Startup, (show_model, spawn_loading_screen).after(setup))
    .add_systems(
        Update,
        (
            (show_area, show_conversation, finish_loading_screen)
                .chain()
                .run_if(area_build_ready),
            tick_loading_screen,
        )
            .chain()
            .before(fit_ui),
    )
    .add_systems(
        Update,
        // Bevy takes at most 20 systems in one tuple, so the frame's ordered
        // run is two chained halves, chained one after the other.
        (
            (
                fit_ui,
                picker,
                read_input,
                creator::update,
                interact,
                aim,
                film,
                sync,
                occlude,
                talk_pointer,
                hud,
            )
                .chain(),
            (
                cursor,
                spin,
                animate_bodies,
                attach_drivers,
                animate_skinned_bodies,
                saber_blades,
                stow_weapons,
                fly_bolts,
                speak,
            )
                .chain(),
        )
            .chain(),
    )
    .add_systems(
        Update,
        (
            watch_look_preview,
            lip_sync.after(speak),
            animate_materials,
        ),
    )
    // A body's pieces carry joint attributes from the moment they are spawned,
    // so the pipeline that draws them is the skinned one. Until [`bind_skins`]
    // gives a piece its joints, the mesh instance has no skin and is handed
    // the model-only bind group, which the skinned pipeline rejects: wgpu
    // reports a validation error and Bevy ends the app. A body built in
    // `Update` (the options screen's player model, an area's NPCs) must
    // therefore be bound before that same frame is drawn. PostUpdate runs
    // after every spawn in Update and before the render world extracts.
    .add_systems(PostUpdate, bind_skins)
    .add_systems(FixedUpdate, step);
    #[cfg(feature = "flash_hud")]
    app.add_plugins(flash::FlashHudPlugin)
        .configure_sets(Update, flash::FlashSet.after(hud));
    if let Some(path) = shot {
        let at = std::env::var("OPENHERO_SHOT_FRAME")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(420);
        app.insert_resource(Shot {
            path,
            frame: 0,
            at,
            started: None,
        })
        .add_systems(Update, scripted.after(read_input).before(sync))
        .add_systems(Update, shot_camera.after(film).after(sync))
        .add_systems(Update, shot_talk.before(speak));
    }
    if std::env::args().any(|a| a == "--demo")
        || std::env::var("OPENHERO_DEMO").is_ok_and(|v| v == "1")
    {
        app.init_resource::<Demo>()
            .add_systems(Update, demo.before(read_input));
    }
    if let Some(commands) = cmds {
        app.insert_resource(console::RunFolder(console_run_folder()))
            .insert_resource(console::CaptureTarget::PrimaryWindow)
            .init_resource::<ConsoleCamera>()
            .add_plugins(console::ConsolePlugin { commands })
            .add_systems(Update, sync_console_state.before(console::ConsoleQueue))
            .add_systems(
                Update,
                apply_console_requests
                    .after(film)
                    .after(sync)
                    .after(console::ConsoleQueue),
            );
    }
    if let Some(reset) = display_reset {
        app.insert_resource(reset);
    }
    app.run();
    if let Some(folder) = &run_folder {
        viewer::crash::mark(folder, viewer::crash::ENDED);
    }
}

/// `--demo-ship` (or `OPENHERO_DEMO_SHIP=1`): fills the run's settings from
/// `data/demo/ship.txt`, so milestones 1 and 2 are one command. `--preset
/// <path>` reads another file on its own, which is how a map is loaded by one
/// command (`data/demo/carrick.txt`). Anything the environment already sets is
/// left alone, so a one-off change is a prefix away. A preset that cannot be
/// read stops the run rather than leaving the practice arena in its place,
/// which would look like the demo and not be it.
fn ship_demo() {
    let asked = std::env::args().any(|arg| arg == "--demo-ship" || arg == "--preset")
        || std::env::var("OPENHERO_DEMO_SHIP").is_ok_and(|value| value == "1");
    if !asked {
        return;
    }
    let path = preset_path();
    let preset = match swtor_world::preset::Preset::read(&path) {
        Ok(preset) => preset,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let count = preset.fillable(|_| false).len();
    eprintln!(
        "preset: {} ({count} setting{}, a variable already set wins)",
        path.display(),
        if count == 1 { "" } else { "s" }
    );
    for (var, value) in preset.fill_environment() {
        eprintln!("  {var}={value}");
    }
    let clips = preset.get("idle_clip").is_some()
        || std::env::var_os("OPENHERO_CLIP").is_some()
        || std::env::var_os("OPENHERO_IDLE_CLIP").is_some();
    if !clips {
        eprintln!(
            "preset: no idle/walk clip in {}; add `idle_clip`/`walk_clip` (a `find:` animation name, a path or a 16-hex hash) to animate the player, the ship's NPCs and the droid's stand-in",
            path.display()
        );
    }
}

/// The preset to read: `--preset <path>`, else `OPENHERO_PRESET`, else the
/// ship demo's own file beside the repository's `data/demo/`.
fn preset_path() -> std::path::PathBuf {
    let args: Vec<String> = std::env::args().collect();
    let env = std::env::var("OPENHERO_PRESET").ok();
    // A release started from a shortcut finds its preset beside the program.
    swtor_world::preset::beside_program(swtor_world::preset::chosen(
        &args,
        env.as_deref(),
        swtor_world::preset::SHIP,
    ))
}

/// The looks the area's practice foes wear: melee foes first, then ranged
/// ones, used in turn. Each record names a humanoid with a weapon, so the
/// animation driver has a stance to fight in.
const FOE_LOOKS_MELEE: [&str; 2] = [
    "npc.location.flashpoint.republic.revan.enemy.prison_sith_warrior",
    "npc.location.flashpoint.imperial.revan.enemy.foundry_jedi_knight",
];
const FOE_LOOKS_RANGED: [&str; 1] =
    ["npc.location.flashpoint.imperial.revan.enemy.foundry_trooper_ranged_v01"];

/// A record's last name part in words: `prison_sith_warrior` becomes
/// "Prison Sith Warrior", and a version suffix such as `_v01` is dropped.
fn foe_label(record: &str) -> String {
    let tail = record.rsplit('.').next().unwrap_or(record);
    tail.split('_')
        .filter(|w| !w.is_empty())
        .filter(|w| {
            !(w.starts_with('v') && w[1..].chars().all(|c| c.is_ascii_digit()) && w.len() > 1)
        })
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Walks a test capsule `distance` metres from `from` along `dir`. Returns
/// where it ends when it got at least 85% of the way, stands on a floor and
/// never dropped further than a step, so a foe placed there can walk back
/// the same way.
fn probe_walk(
    collision: &viewer::collision::Collision,
    body: &viewer::collision::Body,
    from: Vec3,
    dir: Vec3,
    distance: f32,
) -> Option<Vec3> {
    let dt = 1.0 / 60.0;
    let mut motion = viewer::collision::Motion {
        feet: bevy_to_area(from),
        grounded: true,
        ..Default::default()
    };
    let still = bevy_to_area(Vec3::ZERO);
    for _ in 0..10 {
        collision.step(body, &mut motion, still, dt);
    }
    let start = area_to_bevy(motion.feet);
    let stride = 0.2;
    let mut lowest = start.y;
    for _ in 0..(distance / stride).ceil() as usize {
        collision.step(body, &mut motion, bevy_to_area(dir * stride), dt);
        lowest = lowest.min(motion.feet.y);
    }
    for _ in 0..20 {
        collision.step(body, &mut motion, still, dt);
    }
    let end = area_to_bevy(motion.feet);
    let walked = Vec3::new(end.x - start.x, 0.0, end.z - start.z).length();
    let dropped = start.y.min(end.y) - lowest;
    (motion.grounded && walked >= distance * 0.85 && dropped <= body.step).then_some(end)
}

/// Spots the capsule can walk to from `arrival`, found by hops of 3 metres
/// in 16 directions, breadth first, up to eight hops out. Each spot is
/// listed with how many hops it took.
fn walkable_spots(walk: &Walk, arrival: Vec3) -> Vec<(Vec3, usize)> {
    let hop = 3.0;
    let mut found: Vec<(Vec3, usize)> = vec![(arrival, 0)];
    let mut next = 0;
    while next < found.len() && found.len() < 150 {
        let (from, depth) = found[next];
        next += 1;
        if depth >= 8 {
            continue;
        }
        for k in 0..16 {
            let angle = k as f32 * std::f32::consts::TAU / 16.0;
            let dir = Vec3::new(angle.sin(), 0.0, -angle.cos());
            if let Some(at) = probe_walk(&walk.collision, &walk.body, from, dir, hop)
                && found.iter().all(|(s, _)| s.distance(at) > 1.5)
            {
                found.push((at, depth + 1));
            }
        }
    }
    found.remove(0);
    found
}

/// Moves the fight's hostile units to floor near `centre`, each on its own
/// capsule, and makes that spot the place they return to. Foes stand at
/// least 2.5 metres from the centre and from each other, nearest hops
/// first. Returns the ids placed. A unit with no free spot
/// stays where it was.
fn place_foes(game: &mut Game, walk: &mut Walk, centre: Vec3) -> Vec<EntityId> {
    // Melee and ranged foes take turns at the nearest spots, so a short
    // corridor still gets both kinds.
    let ranged = |u: &sim::Unit| u.brain.as_ref().is_some_and(|b| b.reach > 1_000);
    let melee: Vec<EntityId> = game
        .world
        .units
        .iter()
        .filter(|u| u.hostile && !ranged(u))
        .map(|u| u.id)
        .collect();
    let shooters: Vec<EntityId> = game
        .world
        .units
        .iter()
        .filter(|u| u.hostile && ranged(u))
        .map(|u| u.id)
        .collect();
    let mut hostile = vec![];
    for i in 0..melee.len().max(shooters.len()) {
        hostile.extend(melee.get(i));
        hostile.extend(shooters.get(i));
    }
    let mut spots: Vec<Vec3> = vec![];
    for (at, _) in walkable_spots(walk, centre) {
        if spots.len() == hostile.len() {
            break;
        }
        if at.distance(centre) >= 2.5 && spots.iter().all(|s| s.distance(at) >= 2.5) {
            spots.push(at);
        }
    }
    // A foe with no spot would fight from inside a wall, out of sight, so
    // it leaves the fight instead.
    let unplaced: Vec<EntityId> = hostile.iter().skip(spots.len()).copied().collect();
    game.world.units.retain(|u| !unplaced.contains(&u.id));
    let mut placed = vec![];
    for (id, at) in hostile.into_iter().zip(spots) {
        let sim = viewer::from_bevy(at).map(|x| x.round() as i32);
        if let Some(u) = game.world.units.iter_mut().find(|u| u.id == id) {
            u.position = sim;
            if let Some(brain) = u.brain.as_mut() {
                brain.home = sim;
            }
        }
        walk.foes.insert(
            id,
            FoeWalk {
                motion: viewer::collision::Motion {
                    feet: bevy_to_area(at),
                    ..Default::default()
                },
                moving: false,
            },
        );
        placed.push(id);
    }
    placed
}

/// Where a combat style's control schemes are saved: keyboard first, pad
/// second. Each style keeps its own.
fn profile_paths(action: bool) -> Option<[std::path::PathBuf; 2]> {
    let dir = input::settings_dir()?;
    Some(if action {
        [
            dir.join("keyboard_action.txt"),
            dir.join("gamepad_action.txt"),
        ]
    } else {
        [dir.join("keyboard_mouse.txt"), dir.join("gamepad.txt")]
    })
}

/// The saved combat style: SWTOR's own unless the player chose otherwise.
fn load_style() -> bool {
    input::settings_dir()
        .and_then(|d| std::fs::read_to_string(d.join("style.txt")).ok())
        .is_some_and(|s| s.trim() == "action")
}

/// The saved control schemes, or the defaults. A broken file is noted and
/// replaced by the default for this run (the file itself is left alone).
fn load_profiles(action: bool, log: &mut Vec<String>) -> Vec<Profile> {
    let (keys, pad) = viewer::options::defaults(action);
    let defaults = [keys, pad];
    let Some(paths) = profile_paths(action) else {
        return defaults.to_vec();
    };
    paths
        .iter()
        .zip(defaults)
        .map(|(path, d)| {
            let (p, warning) = Profile::load_or(path, d);
            if let Some(w) = warning {
                log.push(format!("controls: {w}"));
            }
            p
        })
        .collect()
}

fn subtitle_path() -> Option<std::path::PathBuf> {
    Some(input::settings_dir()?.join("subtitles.txt"))
}

/// The saved subtitle placement and look, or the defaults.
fn load_subtitles() -> SubtitleStyle {
    subtitle_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map_or_else(SubtitleStyle::default, |s| SubtitleStyle::from_text(&s))
}

fn save_subtitles(g: &mut Game) {
    let Some(path) = subtitle_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&path, g.menu.subtitle.to_text()) {
        g.log
            .push(format!("subtitles not saved: {}: {e}", path.display()));
        return;
    }
    g.log.push(format!("subtitles saved to {}", path.display()));
}

fn save_profiles(g: &mut Game) {
    let Some(paths) = profile_paths(g.world.rules.action) else {
        return;
    };
    for (p, path) in g.mapper.profiles.iter().zip(&paths) {
        if let Err(e) = p.save(path) {
            g.log
                .push(format!("controls not saved: {}: {e}", path.display()));
            return;
        }
    }
    g.log.push(format!(
        "controls saved to {}",
        paths[0].parent().unwrap().display()
    ));
    save_subtitles(g);
}

/// Switches between SWTOR's own combat and the opt-in action style: the
/// sim's rules, the camera and the controls together.
fn set_style(g: &mut Game, action: bool, persist: bool) {
    if std::mem::take(&mut g.menu.dirty) {
        save_profiles(g);
    }
    g.world.rules.action = action;
    g.menu.action_style = action;
    let mut log = vec![];
    g.mapper.release_all();
    g.mapper.profiles = load_profiles(action, &mut log);
    g.log.extend(log);
    g.queued.push(Intent::Block(false));
    g.repeat.release();
    if (g.rig.mode == Mode::Action) != action {
        g.rig.toggle();
    }
    if let Some(dir) = input::settings_dir().filter(|_| persist) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(
            dir.join("style.txt"),
            if action { "action\n" } else { "classic\n" },
        );
    }
}

fn new_game(scripted: bool) -> Game {
    let mut log = vec![];
    let action =
        load_style() || (scripted && std::env::var("OPENHERO_SHOT_ACTION").is_ok_and(|v| v == "1"));
    let (mut world, rotation) = demo_world();
    world.rules.action = action;
    if scripted {
        // Start beside a target so the scripted fight has something to hit.
        world.units[0].position = [0, 550, 0];
    }
    Game {
        world,
        rotation,
        mapper: Mapper::new(load_profiles(action, &mut log)),
        rig: {
            let mut r = Rig::default();
            if action {
                r.toggle();
            }
            r
        },
        // The sim measures in centimetres: a 30 m reach.
        soft: Soft {
            range: 3_000.0,
            ..Soft::default()
        },
        repeat: Repeater::default(),
        queue: Queue::default(),
        queued: vec![],
        movement: (0.0, 0.0),
        frame: Frame::default(),
        facing: 0.0,
        sprinting: false,
        log,
        caption: String::new(),
        talk: None,
        respawn: vec![],
        orbit: false,
        npcs: vec![],
        foe_names: std::collections::HashMap::new(),
        interact: false,
        creating: false,
        menu: Menu {
            action_style: action,
            subtitle: load_subtitles(),
            ..Menu::default()
        },
    }
}

fn name_of(a: AbilityId) -> String {
    DEMO_SLOTS
        .iter()
        .chain(&[BASIC_ATTACK, FOE_SLASH, FOE_HEAVY, FOE_BOLT, FOE_ZAP])
        .find(|n| ability(n) == a)
        .map_or_else(|| format!("{:x}", a.0), |n| n.to_string())
}

/// The bounty hunter's ship interior, which the options screen uses as its
/// test spawn.
const BOUNTY_HUNTER_SHIP: &str = "4611686051849071023";

#[derive(Component)]
struct Reticle;
#[derive(Component)]
struct TargetMarker;

/// A placed prop the frame may hide, with the box it fills: the grid rasters
/// it when it is solid enough to hide others, and tests it on itself.
#[derive(Component)]
struct AreaProp {
    bounds: Box3,
    occluder: Option<Occluder>,
}

/// The material a placed prop names, read and decoded the first time the
/// prop comes into view. An area's props are not all decoded up front, so a
/// room the player never enters costs no texels.
#[derive(Component)]
struct Reveal(String);

/// Marker component on an active conversation voice-line audio entity so
/// skipping a line or closing a conversation stops it immediately.
#[derive(Component)]
struct VoiceLineAudio;

/// The HUD's view of a conversation. `Talk` lives in the viewer library,
/// and the HUD is still part of the program, so this stays here as a trait.
trait TalkScene {
    fn scene(&self) -> hud::Talk;
}

impl TalkScene for Talk {
    /// What the HUD's conversation panel needs, in the same shape.
    fn scene(&self) -> hud::Talk {
        let line = |n: &fmt_swtor::cnv::Node| {
            self.lines
                .get(&n.id)
                .cloned()
                .unwrap_or_else(|| "(no line)".into())
        };
        let Some(n) = self.walk.node() else {
            return hud::Talk {
                speaker: String::new(),
                line: "(the conversation has ended: Esc to close)".into(),
                choices: Vec::new(),
                selected: 0,
                hint: "Esc close".into(),
            };
        };
        let options = self.walk.options_for(&self.class);
        let show_wheel = self.wheel_visible();
        let choices: Vec<String> = if show_wheel {
            options
                .iter()
                .map(|o| {
                    self.wheel_lines
                        .get(&o.id)
                        .cloned()
                        .unwrap_or_else(|| viewer::talk::wheel_text(&line(o)))
                })
                .collect()
        } else {
            Vec::new()
        };
        // A silent cinematic beat (such as an intro camera move or fade-in)
        // has no spoken line and hides the subtitle strip.
        let silent = n.line.is_none() && choices.is_empty();
        let speaker = if silent {
            String::new()
        } else {
            match n.speaker {
                None => "You".to_string(),
                Some(id) => self
                    .speakers
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| format!("{id:016x}")),
            }
        };
        let shown_line = if silent { String::new() } else { line(n) };
        let hint = if !choices.is_empty() {
            if choices.len() <= 9 {
                format!(
                    "1-{} / arrows / click choose   Enter pick   Esc close",
                    choices.len()
                )
            } else {
                "1-9 / arrows / click choose   Enter pick   Esc close".into()
            }
        } else if options.is_empty() {
            "Space end   Esc close".into()
        } else {
            "Space skip   Esc close".into()
        };
        hud::Talk {
            speaker,
            line: shown_line,
            selected: self.selected.min(choices.len().saturating_sub(1)),
            choices,
            hint,
        }
    }
}

/// One string from the install's string tables (English), by reference.
fn resolve_string(install: &tor_vfs::Install, table: &str, id: u64) -> Option<String> {
    let t = table.strip_prefix("str.").unwrap_or(table);
    let bytes = install.read(&fmt_swtor::stb::path("en-us", t))?.ok()?;
    let entries = fmt_swtor::stb::read(&bytes).ok()?;
    fmt_swtor::stb::lookup(&entries, id)
        .first()
        .map(|e| e.text.to_string())
}

/// Each node's spoken line and optional short dialogue wheel paraphrase from
/// the install's string tables. Real text is returned only when `show_text`
/// is true; otherwise a stand-in gives the line's number and length.
fn node_lines(
    install: &tor_vfs::Install,
    c: &fmt_swtor::cnv::Conversation,
    show_text: bool,
) -> (
    std::collections::HashMap<i64, String>,
    std::collections::HashMap<i64, String>,
) {
    let mut tables: std::collections::HashMap<String, Option<Vec<u8>>> = Default::default();
    let mut spoken_out = std::collections::HashMap::new();
    let mut wheel_out = std::collections::HashMap::new();
    for n in &c.nodes {
        let Some((table, id)) = &n.line else { continue };
        let t = table.strip_prefix("str.").unwrap_or(table).to_string();
        let bytes = tables.entry(t.clone()).or_insert_with(|| {
            install
                .read(&fmt_swtor::stb::path("en-us", &t))
                .and_then(|b| b.ok())
                .map(|b| b.to_vec())
        });
        match bytes.as_deref().map(fmt_swtor::stb::read) {
            Some(Ok(entries)) => match fmt_swtor::stb::dialogue_line(&entries, *id) {
                Some((spoken, paraphrase)) => {
                    let shown = if show_text {
                        spoken.to_string()
                    } else {
                        format!("(line {id}, {} characters)", spoken.chars().count())
                    };
                    spoken_out.insert(n.id, shown);
                    if let Some(short) = paraphrase {
                        let shown_short = if show_text {
                            short.to_string()
                        } else {
                            format!("(reply {id}, {} characters)", short.chars().count())
                        };
                        wheel_out.insert(n.id, shown_short);
                    }
                }
                None => {
                    spoken_out.insert(n.id, format!("(line {id}: not in its table)"));
                }
            },
            _ => {
                spoken_out.insert(n.id, format!("(line {id}: table not in the install)"));
            }
        }
    }
    (spoken_out, wheel_out)
}

/// `OPENHERO_AREA`: an area's id, its rooms' models read from the install
/// Read the area and its arrival path before `setup`. Only a valid area
/// becomes area play; otherwise `setup` builds the practice arena.
fn load_area_play(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut images: ResMut<Assets<Image>>,
) {
    let id = std::env::var("OPENHERO_AREA").unwrap_or_default();
    if id.trim().is_empty() {
        open_picker(&mut commands, &mut game);
        return;
    }
    let Some(root) = tor_vfs::Install::find() else {
        game.log.push(format!(
            "area {id}: no game install found; using the practice arena"
        ));
        return;
    };
    let install = match tor_vfs::Install::open(&root) {
        Ok(i) => i,
        Err(e) => {
            game.log
                .push(format!("area {id}: {e}; using the practice arena"));
            return;
        }
    };
    let path = format!("/resources/world/areas/{id}/area.dat");
    let bytes = match install.read(&path) {
        Some(Ok(b)) => b,
        Some(Err(e)) => {
            game.log
                .push(format!("area {id}: {e}; using the practice arena"));
            return;
        }
        None => {
            game.log.push(format!(
                "area {id}: area.dat is not in the install; using the practice arena"
            ));
            return;
        }
    };
    let area = match fmt_swtor::area::read_area(&bytes) {
        Ok(a) => a,
        Err(e) => {
            game.log
                .push(format!("area {id}: {e}; using the practice arena"));
            return;
        }
    };
    if !viewer::area_in_play(Some(&area)) {
        game.log.push(format!(
            "area {} ({id}): no arrival path; using the practice arena",
            area.name
        ));
        return;
    }
    game.log.push(viewer::area_play_report(&area));
    // The room's own light rig, from the settings text beside its rooms. A
    // room can be tried on its own with `OPENHERO_LIGHT_PROFILE`.
    let profile = std::env::var("OPENHERO_LIGHT_PROFILE").ok();
    let lighting = match swtor_world::lighting::of_area(&install, &id, profile.as_deref()) {
        Ok(lighting) => {
            let line = lighting_line(&lighting);
            // The log is drawn on screen, and a still run has no one to read
            // it, so the same line goes to the terminal.
            println!("{line}");
            game.log.push(line);
            Some(lighting)
        }
        Err(error) => {
            game.log.push(format!(
                "lighting: {id}: {error}; the practice arena's sun stands in"
            ));
            None
        }
    };
    // The lights the rooms place, the ramp the room is shaded by, and the
    // cubemap it reflects. Each one is named by the profile the room reads.
    let lamps = match swtor_world::lighting::lamps(&install, &id) {
        Ok(lamps) => lamps,
        Err(error) => {
            game.log.push(format!("lamps: {error}"));
            vec![]
        }
    };
    // Preload room zones, colour cubes, cubemaps, ramps and sky anchors so
    // walking between rooms transitions lighting smoothly without hitching.
    let mut env_cache: std::collections::HashMap<String, Option<(Handle<Image>, f32)>> =
        Default::default();
    let mut lut_cache: std::collections::HashMap<String, Option<Handle<Image>>> =
        Default::default();
    let mut ramp_cache: std::collections::HashMap<String, Option<Vec<[f32; 3]>>> =
        Default::default();
    let mut load_env = |name: &str,
                        images: &mut Assets<Image>,
                        game: &mut Game,
                        announce: bool|
     -> Option<(Handle<Image>, f32)> {
        let key = name.to_ascii_lowercase();
        if let Some(cached) = env_cache.get(&key) {
            return cached.clone();
        }
        let loaded = match swtor_world::lighting::environment_faces(&install, name) {
            Ok((size, faces)) => {
                let mean = mean_radiance(size, &faces);
                if announce {
                    let line =
                        format!("environment map: {size} texels a side, mean radiance {mean:.4}");
                    println!("{line}");
                    game.log.push(line);
                }
                Some((images.add(cube_image(size, faces)), mean))
            }
            Err(error) => {
                if announce {
                    game.log.push(format!("environment map: {error}"));
                }
                None
            }
        };
        env_cache.insert(key, loaded.clone());
        loaded
    };
    let mut load_lut = |name: &str,
                        images: &mut Assets<Image>,
                        game: &mut Game,
                        announce: bool|
     -> Option<Handle<Image>> {
        let key = name.to_ascii_lowercase();
        if let Some(cached) = lut_cache.get(&key) {
            return cached.clone();
        }
        let loaded = match swtor_world::lighting::color_cube(&install, name) {
            Ok((size, rgba)) => {
                if announce {
                    let line = format!("color cube: {name} ({size}x{size}x{size})");
                    println!("{line}");
                    game.log.push(line);
                }
                Some(images.add(viewer::colorcube::cube_image(size, rgba)))
            }
            Err(error) => {
                if announce {
                    game.log.push(format!("color cube: {error}"));
                }
                None
            }
        };
        lut_cache.insert(key, loaded.clone());
        loaded
    };
    let mut load_ramp = |name: &str, game: &mut Game, announce: bool| -> Option<Vec<[f32; 3]>> {
        let key = name.to_ascii_lowercase();
        if let Some(cached) = ramp_cache.get(&key) {
            return cached.clone();
        }
        let loaded = match swtor_world::lighting::ramp(&install, name) {
            Ok(ramp) => Some(ramp),
            Err(error) => {
                if announce {
                    game.log.push(format!("ramp: {error}"));
                }
                None
            }
        };
        ramp_cache.insert(key, loaded.clone());
        loaded
    };

    let ramp = lighting
        .as_ref()
        .and_then(|l| l.illumination_map.as_deref())
        .and_then(|name| load_ramp(name, &mut game, true));
    let environment = lighting
        .as_ref()
        .and_then(|l| l.environment_map.as_deref())
        .and_then(|name| load_env(name, &mut images, &mut game, true));
    let color_cube = lighting
        .as_ref()
        .and_then(|l| l.color_lookup_table.as_deref())
        .and_then(|name| load_lut(name, &mut images, &mut game, true));
    let identity_lut = images.add(viewer::colorcube::identity_cube());

    // Build per-room lighting zones when no single profile was forced by env.
    let raw_zones = if profile.is_some() {
        vec![]
    } else {
        swtor_world::lighting::room_zones(&install, &id).unwrap_or_default()
    };
    let mut sky_anchors: std::collections::HashMap<String, Vec3> = Default::default();
    let mut register_sky = |name: &str| {
        let lower = name.to_ascii_lowercase();
        if sky_anchors.contains_key(&lower) {
            return;
        }
        if let Some(anchor) = swtor_world::lighting::sky_anchor(&install, &id, name) {
            sky_anchors.insert(lower, Vec3::from(anchor));
        }
    };
    if let Some(sky) = lighting.as_ref().and_then(|l| l.skyscene_room.as_deref()) {
        register_sky(sky);
    }
    for room in &area.rooms {
        if room.to_ascii_lowercase().contains("sky") {
            register_sky(room);
        }
    }
    let mut zones = Vec::with_capacity(raw_zones.len());
    for zone in raw_zones {
        if let Some(sky) = zone.lighting.skyscene_room.as_deref() {
            register_sky(sky);
        }
        let z_ramp = zone
            .lighting
            .illumination_map
            .as_deref()
            .and_then(|n| load_ramp(n, &mut game, false));
        let z_env = zone
            .lighting
            .environment_map
            .as_deref()
            .and_then(|n| load_env(n, &mut images, &mut game, false));
        let z_lut = zone
            .lighting
            .color_lookup_table
            .as_deref()
            .and_then(|n| load_lut(n, &mut images, &mut game, false));
        let here: Vec<swtor_world::lighting::Lamp> = lamps
            .iter()
            .filter(|lamp| lamp.room.eq_ignore_ascii_case(&zone.room))
            .cloned()
            .collect();
        let built = room_light(&zone.lighting, z_ramp.as_deref(), &here);
        if std::env::var_os("OPENHERO_LAMP_LOG").is_some() {
            eprintln!(
                "zone {} takes {} of {} lamps",
                zone.room,
                here.len(),
                lamps.len()
            );
        }
        zones.push(LoadedZone {
            zone,
            room: built,
            ramp: z_ramp.clone(),
            lamps: here,
            environment: z_env,
            color_cube: z_lut,
        });
    }
    if !lamps.is_empty() {
        let rooms: std::collections::BTreeSet<&str> =
            lamps.iter().map(|lamp| lamp.room.as_str()).collect();
        let line = format!(
            "lamps: {} placed in {} rooms; the warmest is {:.2},{:.2},{:.2} and the strongest {:.2}",
            lamps.len(),
            rooms.len(),
            lamps
                .iter()
                .map(|lamp| lamp.colour[0])
                .fold(0.0f32, f32::max),
            lamps
                .iter()
                .map(|lamp| lamp.colour[1])
                .fold(0.0f32, f32::max),
            lamps
                .iter()
                .map(|lamp| lamp.colour[2])
                .fold(0.0f32, f32::max),
            lamps
                .iter()
                .map(|lamp| lamp.intensity)
                .fold(0.0f32, f32::max)
        );
        println!("{line}");
        game.log.push(line);
    }
    commands.insert_resource(AreaPlay { id, area });
    if let Some(lighting) = lighting {
        commands.insert_resource(AreaLighting {
            lighting,
            lamps,
            ramp,
            environment,
            color_cube,
            identity_lut,
            zones,
            sky_anchors,
        });
    }
}

/// The area list, when the run named no area: the viewer opens on a picker
/// rather than the practice arena, so any map the install holds can be tried
/// without knowing its folder id. The list is `data/areas.txt`, each id
/// checked against the install, and the arena stays behind the panel because
/// nothing from the install is read until a map is picked.
fn open_picker(commands: &mut Commands, g: &mut Game) {
    let Some(root) = tor_vfs::Install::find() else {
        g.log
            .push("picker: no game install found; using the practice arena".into());
        return;
    };
    let install = match tor_vfs::Install::open(&root) {
        Ok(install) => install,
        Err(error) => {
            g.log.push(format!("picker: {error}"));
            return;
        }
    };
    let path = swtor_world::arealist::path();
    let listed = match swtor_world::arealist::listed(&path) {
        Ok(listed) => listed,
        Err(error) => {
            g.log.push(format!("picker: {error}"));
            return;
        }
    };
    let areas = swtor_world::arealist::catalog(&install, &listed);
    if areas.is_empty() {
        g.log.push(format!(
            "picker: none of the {} listed areas is in the install",
            listed.len()
        ));
        return;
    }
    g.log.push(format!(
        "picker: {} areas in the install, of {} listed",
        areas.len(),
        listed.len()
    ));
    commands.insert_resource(viewer::chooser::Picker::new(&areas));
}

/// Marker for the fullscreen loading overlay shown while an area builds.
#[derive(Component)]
struct LoadingScreen;

/// Defers `show_area` and `show_conversation` by two frames on interactive runs
/// so the window paints the loading screen before decoding meshes, textures,
/// and characters.
#[derive(Resource)]
struct PendingAreaBuild {
    wait_frames: u8,
}

fn area_build_ready(pending: Option<Res<PendingAreaBuild>>) -> bool {
    pending.is_some_and(|p| p.wait_frames == 0)
}

fn tick_loading_screen(pending: Option<ResMut<PendingAreaBuild>>) {
    if let Some(mut pending) = pending
        && pending.wait_frames > 0
    {
        pending.wait_frames -= 1;
    }
}

fn spawn_loading_screen(mut commands: Commands, area_play: Option<Res<AreaPlay>>) {
    let Some(area_play) = area_play else {
        return;
    };
    let shot_mode = std::env::var("OPENHERO_SHOT")
        .ok()
        .is_some_and(|v| !v.trim().is_empty());
    let wait_frames = if shot_mode { 0 } else { 2 };
    commands.insert_resource(PendingAreaBuild { wait_frames });
    let title = format!("Loading {}...", area_play.area.name);
    commands
        .spawn((
            LoadingScreen,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(14.0),
                ..default()
            },
            BackgroundColor(Color::srgb(0.03, 0.05, 0.09)),
            GlobalZIndex(900),
        ))
        .with_children(|parent| {
            parent.spawn((
                Text::new(title),
                TextFont {
                    font_size: FontSize::Px(34.0),
                    ..default()
                },
                TextColor(Color::srgb(0.95, 0.80, 0.36)),
            ));
            parent.spawn((
                Text::new("Reading archives, room geometry, textures, and characters..."),
                TextFont {
                    font_size: FontSize::Px(16.0),
                    ..default()
                },
                TextColor(Color::srgb(0.72, 0.78, 0.86)),
            ));
        });
}

fn finish_loading_screen(mut commands: Commands, screens: Query<Entity, With<LoadingScreen>>) {
    commands.remove_resource::<PendingAreaBuild>();
    for entity in &screens {
        commands.entity(entity).despawn();
    }
}

/// and placed as the game places them, with each placement's rotation.
fn show_area(
    mut commands: Commands,
    mut game: ResMut<Game>,
    area_play: Option<Res<AreaPlay>>,
    area_lighting: Option<Res<AreaLighting>>,
    animation: Option<Res<AnimationSet>>,
    mut music: ResMut<MusicPlayer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(area_play) = area_play else {
        return;
    };
    let id = area_play.id.clone();
    let Some(root) = tor_vfs::Install::find() else {
        game.log
            .push("area: no game install found; set OPENHERO_GAME_DIR".into());
        return;
    };
    let install = match tor_vfs::Install::open(&root) {
        Ok(i) => i,
        Err(e) => {
            game.log.push(format!("area: {e}"));
            return;
        }
    };
    match viewer::model::area_models(&install, &id) {
        Err(e) => game.log.push(format!("area {id}: {e}")),
        Ok((area, placed, problems)) => {
            let sky_anchors = area_lighting
                .as_ref()
                .map(|l| l.sky_anchors.clone())
                .unwrap_or_default();
            let active_sky = area_lighting
                .as_ref()
                .and_then(|l| l.lighting.skyscene_room.as_deref())
                .map(str::to_ascii_lowercase);
            // Exclude skybox rooms from walkable collision geometry.
            let walkable: Vec<&viewer::model::Placed> = placed
                .iter()
                .filter(|p| !sky_anchors.contains_key(&p.room.to_ascii_lowercase()))
                .collect();
            // What the player walks on; `tor walk` walks the same geometry.
            let walkable_owned: Vec<viewer::model::Placed> = walkable
                .into_iter()
                .map(|p| viewer::model::Placed {
                    room: p.room.clone(),
                    path: p.path.clone(),
                    position: p.position,
                    scale: p.scale,
                    rotation: p.rotation,
                    model: p.model.clone(),
                })
                .collect();
            let mut walk = Walk {
                collision: viewer::collision::Collision::from_placed(&walkable_owned),
                ..Default::default()
            };
            let mut arrival_at = None;
            if let Some(point) = area_play.area.arrival().and_then(|p| p.points.first()) {
                let at = Vec3::from(point.position) * viewer::model::GR2_TO_METRES;
                let sim = viewer::from_bevy(at).map(|x| x.round() as i32);
                if let Some(player) = game.world.units.iter_mut().find(|u| u.id == PLAYER) {
                    player.position = sim;
                }
                walk.motion.feet = bevy_to_area(at);
                arrival_at = Some(at);
            }
            let grey = materials.add(StandardMaterial {
                base_color: Color::srgb(0.7, 0.7, 0.72),
                perceptual_roughness: 0.8,
                ..default()
            });
            // One library for the whole area, so a texture shared by many
            // placements is decoded once and a missing one is named once.
            let mut library = viewer::materials::Library::default();
            // The parts of every placement, decided once in the shared crate:
            // the viewer draws them, `tor occlusion` tests the same boxes, so
            // the report and the run agree part for part.
            let parts = viewer::model::placed_parts(&install, &placed);
            let (total, mut solids) = (parts.len(), 0);
            let occlusion = viewer::occlusion_enabled();
            let mut handles: std::collections::HashMap<
                *const fmt_swtor::gr2::Model,
                Vec<Handle<Mesh>>,
            > = Default::default();
            for part in &parts {
                let placement = &placed[part.placement];
                let hs = handles
                    .entry(std::rc::Rc::as_ptr(&placement.model))
                    .or_insert_with(|| {
                        viewer::model::submeshes(&placement.model)
                            .into_iter()
                            .map(|drawn| meshes.add(drawn.mesh))
                            .collect()
                    });
                let room_lower = placement.room.to_ascii_lowercase();
                if let Some(&anchor) = sky_anchors.get(&room_lower) {
                    let material = part
                        .material
                        .as_deref()
                        .and_then(|name| library.named(&install, name, &mut materials, &mut images))
                        .unwrap_or_else(|| grey.clone());
                    let local_offset = Vec3::from(placement.position) - anchor;
                    let visible = active_sky.as_deref() == Some(room_lower.as_str());
                    commands.spawn((
                        Mesh3d(hs[part.index].clone()),
                        MeshMaterial3d(material),
                        Transform::from_translation(local_offset)
                            .with_rotation(viewer::model::placement_rotation(placement.rotation))
                            .with_scale(Vec3::from(placement.scale)),
                        if visible {
                            Visibility::Inherited
                        } else {
                            Visibility::Hidden
                        },
                        SkyPart {
                            room: room_lower,
                            local_offset,
                        },
                        bevy::light::NotShadowCaster,
                        bevy::light::NotShadowReceiver,
                    ));
                    continue;
                }
                solids += usize::from(part.occluder.is_some());
                let transform = Transform::from_translation(Vec3::from(placement.position))
                    .with_rotation(viewer::model::placement_rotation(placement.rotation))
                    .with_scale(Vec3::from(placement.scale));
                if !occlusion {
                    // The pass off: drawn and decoded as the area is built,
                    // exactly as it was before the pass existed.
                    let material = part
                        .material
                        .as_deref()
                        .and_then(|name| library.named(&install, name, &mut materials, &mut images))
                        .unwrap_or_else(|| grey.clone());
                    commands.spawn((
                        Mesh3d(hs[part.index].clone()),
                        MeshMaterial3d(material),
                        transform,
                    ));
                    continue;
                }
                let mut spawned = commands.spawn((
                    Mesh3d(hs[part.index].clone()),
                    MeshMaterial3d(grey.clone()),
                    transform,
                    AreaProp {
                        bounds: part.bounds,
                        occluder: part.occluder,
                    },
                ));
                if let Some(name) = &part.material {
                    spawned.insert(Reveal(name.clone()));
                }
            }
            let spawner_list = viewer::model::area_spawners(&install, &id);
            // The practice foes wait away from the arrival point, so the
            // player walks to the fight: around the spawner
            // `OPENHERO_FOE_ANCHOR` names (part of its name), by default the
            // Jedi ship's cargo hold, where Treek stands. Without one they
            // stand near the arrival point.
            if let Some(arrival) = arrival_at {
                let wanted =
                    std::env::var("OPENHERO_FOE_ANCHOR").unwrap_or_else(|_| "treek".into());
                let anchor = spawner_list.as_ref().ok().and_then(|list| {
                    list.iter()
                        .find(|s| {
                            s.name
                                .to_ascii_lowercase()
                                .contains(&wanted.to_ascii_lowercase())
                        })
                        .map(|s| (s.name.clone(), Vec3::from(s.position)))
                });
                let (label, centre) = match &anchor {
                    Some((name, at)) => (format!("around spawner {name}"), *at),
                    None => ("near the arrival point".to_string(), arrival),
                };
                // `OPENHERO_FOES=0` keeps the area free of practice foes.
                let placed = if std::env::var("OPENHERO_FOES").is_ok_and(|v| v == "0") {
                    game.world.units.retain(|u| !u.hostile);
                    vec![]
                } else {
                    place_foes(&mut game, &mut walk, centre)
                };
                let line = format!(
                    "area {}: {} practice foe(s) placed {label}",
                    area_play.area.name,
                    placed.len()
                );
                println!("{line}");
                game.log.push(line);
            }
            match spawner_list {
                Ok(spawners) => {
                    let catalog = viewer::talk::PrototypeCatalog::new(&install);
                    let mut linked = 0;
                    let mut creatures = 0;
                    let mut placeables = 0;
                    let mut npcs = vec![];
                    for spawner in &spawners {
                        let conversation = catalog
                            .conversation_spec_for_spawner(&install, spawner)
                            .ok();
                        linked += usize::from(conversation.is_some());
                        if spawner.kind == viewer::model::SpawnerKind::Creature {
                            creatures += 1;
                        } else if conversation.is_some() {
                            placeables += 1;
                        }
                        if spawner.kind == viewer::model::SpawnerKind::Creature
                            || conversation.is_some()
                        {
                            let placeable = spawner.kind == viewer::model::SpawnerKind::Placeable;
                            if placeable && conversation.is_some() {
                                spawn_placeable_marker(
                                    &mut commands,
                                    &mut meshes,
                                    &mut materials,
                                    spawner,
                                );
                            }
                            npcs.push(Npc {
                                name: spawner.name.clone(),
                                position: viewer::from_bevy(Vec3::from(spawner.position))
                                    .map(|x| x.round() as i32),
                                conversation,
                            });
                        }
                    }
                    game.npcs = npcs;
                    let animation = animation
                        .as_ref()
                        .map(|set| std::sync::Arc::new((**set).clone()));
                    let mut heads = 0;
                    let head_index = viewer::appearance::head_index(&install);
                    if let Err(e) = &head_index {
                        game.log.push(format!("appearance: head index: {e}"));
                    }
                    // The same walk `tor coverage` reports: every creature
                    // spawner tried once, and the ones that reach no head
                    // named rather than quietly left as a stand-in.
                    let resolved = viewer::appearance::creature_heads(
                        &install,
                        &catalog,
                        head_index.as_ref().ok(),
                        &spawners,
                    );
                    for problem in &resolved.unresolved {
                        game.log.push(format!("appearance {problem}"));
                    }
                    if !resolved.unresolved.is_empty() {
                        game.log.push(format!(
                            "spawners with no head: {}",
                            viewer::appearance::listed(&resolved.unresolved)
                        ));
                    }
                    let by_name: std::collections::HashMap<&str, &viewer::appearance::Head> =
                        resolved
                            .resolved
                            .iter()
                            .map(|(name, head)| (name.as_str(), head))
                            .collect();
                    let mut sets: std::collections::HashMap<
                        String,
                        Option<std::sync::Arc<AnimationSet>>,
                    > = std::collections::HashMap::new();
                    let mut dressed = 0;
                    let mut clip_names: Option<String> = None;
                    let mut placed_looks: Vec<(String, Vec3, String)> = Vec::new();
                    let mut aliases: std::collections::HashMap<String, String> =
                        std::collections::HashMap::new();
                    // The NPCs' looks decode into a budget of their own, the
                    // same size as the props' one. Sharing the props' left
                    // the looks shrunk to a texel or two, drawn flat.
                    let mut look_library = viewer::materials::Library::with_budget(
                        viewer::materials::TEXEL_BUDGET * 4,
                    );
                    let test_library = dress_env_player(
                        &mut commands,
                        &mut game,
                        &install,
                        &catalog,
                        &mut sets,
                        &mut clip_names,
                        &mut meshes,
                        &mut materials,
                        &mut images,
                    );
                    // The practice foes the area placed wear hostile looks:
                    // melee foes a melee record, ranged foes a ranged one.
                    let foe_ids: Vec<EntityId> = walk.foes.keys().copied().collect();
                    let (mut melee_at, mut ranged_at) = (0, 0);
                    for id in foe_ids {
                        let ranged = game
                            .world
                            .unit(id)
                            .and_then(|u| u.brain.as_ref())
                            .is_some_and(|b| b.reach > 1_000);
                        let record = if ranged {
                            ranged_at += 1;
                            FOE_LOOKS_RANGED[(ranged_at - 1) % FOE_LOOKS_RANGED.len()]
                        } else {
                            melee_at += 1;
                            FOE_LOOKS_MELEE[(melee_at - 1) % FOE_LOOKS_MELEE.len()]
                        };
                        let dressed = match viewer::appearance::appearance_for_record(
                            &install, &catalog, record,
                        ) {
                            Ok(appearance) => dress_unit(
                                &mut commands,
                                &mut game,
                                &install,
                                &catalog,
                                &mut sets,
                                &mut clip_names,
                                &mut look_library,
                                &mut meshes,
                                &mut materials,
                                &mut images,
                                record,
                                &appearance,
                                id,
                            ),
                            Err(e) => {
                                let line = format!("foe #{}: {record}: {e}", id.0);
                                println!("{line}");
                                game.log.push(line);
                                None
                            }
                        };
                        if dressed.is_some() {
                            game.foe_names.insert(id, foe_label(record));
                        } else {
                            let line = format!("foe #{}: {record} could not be dressed", id.0);
                            println!("{line}");
                            game.log.push(line);
                        }
                    }
                    let looks = !std::env::var("OPENHERO_NPC_LOOKS").is_ok_and(|v| v == "0");
                    for spawner in &spawners {
                        if spawner.kind != viewer::model::SpawnerKind::Creature {
                            continue;
                        }
                        // A humanoid whose head resolves wears its whole
                        // look, skinned to its own body type and playing its
                        // idle. Anything that cannot be dressed falls back to
                        // the stand-in below.
                        if looks
                            && dress_area_npc(
                                &mut commands,
                                &mut game,
                                &install,
                                &catalog,
                                spawner,
                                &mut sets,
                                &mut clip_names,
                                &mut placed_looks,
                                &mut aliases,
                                &mut look_library,
                                &mut meshes,
                                &mut materials,
                                &mut images,
                            )
                        {
                            dressed += 1;
                            heads += 1;
                            continue;
                        }
                        let head = by_name
                            .get(spawner.name.as_str())
                            .copied()
                            .and_then(|head| {
                                match head_assets(
                                    &install,
                                    head,
                                    &mut library,
                                    &mut meshes,
                                    &mut materials,
                                    &mut images,
                                ) {
                                    Ok(assets) => {
                                        let material = head
                                            .material
                                            .as_deref()
                                            .map(file_name)
                                            .unwrap_or("no material");
                                        game.log.push(format!(
                                            "appearance {}: {} head {} ({material})",
                                            spawner.name,
                                            head.body_type,
                                            file_name(&head.mesh)
                                        ));
                                        heads += 1;
                                        Some(assets)
                                    }
                                    Err(e) => {
                                        game.log.push(format!("appearance {}: {e}", spawner.name));
                                        None
                                    }
                                }
                            });
                        spawn_area_npc(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            animation.clone(),
                            spawner,
                            head,
                        );
                    }
                    game.log.push(format!(
                        "appearance: {heads} creature heads from the install, {dressed} of them wearing their whole look"
                    ));
                    println!(
                        "appearance: {} NPCs wear their whole look, skinned and playing their idle; {} more spawners placed one of them again",
                        dressed - aliases.len(),
                        aliases.len()
                    );
                    commands.insert_resource(SpeakerAliases(aliases));
                    if music_enabled() {
                        match swtor_world::music::MusicBank::load(&install) {
                            Ok(bank) => {
                                if let Some(zone) = swtor_world::music::zone_music_for_area(
                                    &install, &catalog, &area.name, &bank,
                                ) {
                                    let msg = format!(
                                        "music: {} ({}, {} track(s))",
                                        zone.label,
                                        zone.event,
                                        zone.tracks.len()
                                    );
                                    println!("{msg}");
                                    game.log.push(msg);
                                    music.zone_label = Some(zone.label);
                                    music.zone_tracks = zone.tracks;
                                    music.zone_index = 0;
                                    music.resume_zone = true;
                                }
                                music.bank = Some(bank);
                            }
                            Err(e) => {
                                game.log.push(format!("music: {e}"));
                            }
                        }
                    }
                    commands.insert_resource(TestBodyBuilder {
                        catalog,
                        sets,
                        clip_names,
                        library: test_library,
                    });
                    game.log.push(format!(
                        "area {}: {creatures} creature spawners placed, {placeables} conversational placeables, {linked} linked to conversations",
                        area.name
                    ));
                }
                Err(e) => game.log.push(format!("area {id}: spawners: {e}")),
            }
            if occlusion {
                game.log.push(format!(
                    "materials: props decode as they come into view (props at {} px, heads at {} px); tor materials {id} prices the whole area",
                    viewer::materials::PROP_MAX_SIDE,
                    viewer::materials::HEAD_MAX_SIDE
                ));
                game.log.push(format!(
                    "occlusion: on; {solids} of {total} placed parts are solid enough to hide what stands behind them"
                ));
            } else {
                game.log.push(library.report());
                game.log.push(
                    "occlusion: off (OPENHERO_OCCLUSION=1 turns it on); every placed prop draws and is decoded up front"
                        .into(),
                );
            }
            game.log.push(format!(
                "area {}: {} rooms, {} models placed ({total} parts); {} not drawn",
                area.name,
                area.rooms.len(),
                placed.len(),
                problems.len()
            ));
            game.log.push(format!(
                "area {}: walking on {} triangles, with a capsule",
                area.name,
                walk.collision.len()
            ));
            match swtor_world::cutscene::area_stages(&install, &id) {
                Ok(stages) => {
                    let msg = format!(
                        "area {}: {} placed cutscene stage(s)",
                        area.name,
                        stages.len()
                    );
                    println!("{msg}");
                    game.log.push(msg);
                    commands.insert_resource(AreaStages(stages));
                }
                Err(e) => game.log.push(format!("area {id}: stages: {e}")),
            }
            commands.insert_resource(walk);
            commands.insert_resource(AreaMaterials {
                install,
                library,
                reported: 0,
                enabled: occlusion,
                counts: (0, 0, 0),
                cost: viewer::PassCost::default(),
                last_report: std::time::Instant::now(),
            });
        }
    }
}

/// Hides the props the frame cannot see, and decodes the ones it can.
///
/// Bevy culls what is off screen and draws everything else, so without this
/// the far side of every bulkhead and every room not yet walked into draws
/// its props and decoded their textures. Here the frame's solid props are
/// rastered into a small depth grid, and a prop the grid covers whole is set
/// `Hidden`; a prop that comes into view for the first time has its material
/// read and decoded then, never earlier.
///
/// The grid is rebuilt every frame because it pictures one view: testing
/// next frame's props against last frame's grid would hide what that view
/// could not have covered. The first sight of a prop reads and decodes its
/// maps then, which is a hitch the other way round pays for every room in
/// the area whether the player walks into it or not.
fn occlude(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut area: Option<ResMut<AreaMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    camera: Query<(&Transform, &Projection), With<MainCamera>>,
    mut props: Query<(Entity, &AreaProp, &mut Visibility, Option<&Reveal>)>,
) {
    let started = std::time::Instant::now();
    let (Ok((transform, projection)), Some(area)) = (camera.single(), area.as_mut()) else {
        return;
    };
    if !area.enabled {
        return;
    }
    let Projection::Perspective(perspective) = projection else {
        return;
    };
    let rotation = transform.rotation;
    let view = View {
        eye: transform.translation.to_array(),
        right: (rotation * Vec3::X).to_array(),
        up: (rotation * Vec3::Y).to_array(),
        forward: (rotation * Vec3::NEG_Z).to_array(),
        fov_y: perspective.fov.to_degrees(),
        aspect: perspective.aspect_ratio,
    };
    let mut grid = Occlusion::new(view, swtor_world::occlusion::COLUMNS);
    // Only a prop covering a good part of the frame can hide anything worth
    // the work, and only the biggest of those are rastered. `tor occlusion`
    // chooses with the same function, so it names the same structures.
    let boxes: Vec<(Box3, Option<Occluder>)> = props
        .iter()
        .map(|(_, prop, _, _)| (prop.bounds, prop.occluder))
        .collect();
    for at in swtor_world::occlusion::occluders_in_frame(&view, &boxes) {
        if let Some(occluder) = boxes[at].1 {
            grid.add(&occluder);
        }
    }
    let AreaMaterials {
        install,
        library,
        reported,
        counts,
        cost,
        last_report,
        ..
    } = &mut **area;
    let mut decoded = false;
    let mut decoding = std::time::Duration::ZERO;
    let mut decoded_maps = 0;
    let (mut hidden, mut in_view, mut away) = (0, 0, 0);
    for (entity, prop, mut visibility, reveal) in &mut props {
        match grid.sight(&prop.bounds) {
            Sight::Hidden => {
                hidden += 1;
                *visibility = Visibility::Hidden;
            }
            Sight::Visible => {
                in_view += 1;
                *visibility = Visibility::Inherited;
                if let Some(Reveal(name)) = reveal {
                    // What the look costs and what it decoded, so a hitch at
                    // a room's first sight has a figure in the log.
                    let before = library.textures_read();
                    let look = std::time::Instant::now();
                    if let Some(material) =
                        library.named(install, name, &mut materials, &mut images)
                    {
                        commands.entity(entity).insert(MeshMaterial3d(material));
                    }
                    decoding += look.elapsed();
                    decoded_maps += library.textures_read() - before;
                    commands.entity(entity).remove::<Reveal>();
                    decoded = true;
                }
            }
            Sight::OutOfFrame => {
                away += 1;
                *visibility = Visibility::Inherited;
            }
        }
    }
    if decoded && library.textures_read() != *reported {
        *reported = library.textures_read();
        log_line(&mut game, "materials: ", library.report());
    }
    // Everything the frame took but the decoding is the pass itself.
    let pass = started.elapsed().saturating_sub(decoding);
    cost.sample(pass.as_secs_f32() * 1000.0);
    if decoded_maps > 0 {
        cost.decoded(decoded_maps, decoding.as_secs_f64() * 1000.0);
    }
    // The line is rewritten when the counts change, when a look decoded
    // something, and twice a second besides, so the cost can be read while
    // playing without a new string every frame.
    let now = (hidden, in_view, away);
    if now != *counts
        || decoded_maps > 0
        || started.duration_since(*last_report).as_secs_f32() >= 0.5
    {
        *counts = now;
        *last_report = started;
        log_line(
            &mut game,
            "occlusion: ",
            cost.line(hidden, in_view, away, grid.occluders()),
        );
    }
}

/// Writes `line` over the last log line starting with `prefix`, or adds it:
/// a count that keeps changing is read where it stands rather than scrolling
/// the log away.
fn log_line(game: &mut Game, prefix: &str, line: String) {
    match game.log.iter().rposition(|line| line.starts_with(prefix)) {
        Some(at) => game.log[at] = line,
        None => game.log.push(line),
    }
}

/// The kind of weapon an `Equip Weapon` name asks for. A name that says
/// neither is the actor's own weapon, which is whichever one the record gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WeaponKind {
    Melee,
    Ranged,
    Any,
}

fn weapon_kind(name: &str) -> WeaponKind {
    let lower = name.to_ascii_lowercase();
    if ["melee", "saber", "blade", "sword", "staff", "vibro"]
        .iter()
        .any(|word| lower.contains(word))
    {
        return WeaponKind::Melee;
    }
    if ["ranged", "rifle", "blaster", "pistol", "gun", "cannon"]
        .iter()
        .any(|word| lower.contains(word))
    {
        return WeaponKind::Ranged;
    }
    WeaponKind::Any
}

/// A placeholder body for a spawner the area data places. The client-side
/// area files carry no NPC model reference, so the anchor and its name are
/// what matter here.
fn spawn_area_npc(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    animation: Option<std::sync::Arc<AnimationSet>>,
    spawner: &viewer::model::Spawner,
    head: Option<HeadAssets>,
) {
    let gold = materials.add(StandardMaterial {
        base_color: Color::srgb(0.72, 0.58, 0.3),
        metallic: 0.35,
        perceptual_roughness: 0.55,
        ..default()
    });
    if let Some(set) = animation {
        let root = commands
            .spawn((
                Transform::from_translation(Vec3::from(spawner.position))
                    .with_rotation(viewer::model::bevy_turn(spawner.rotation)),
                Visibility::Inherited,
                AreaNpc,
            ))
            .id();
        attach_animated_body(commands, meshes, set, root, gold, head);
        return;
    }
    let dark = materials.add(StandardMaterial {
        base_color: Color::srgb(0.12, 0.1, 0.08),
        perceptual_roughness: 0.8,
        ..default()
    });
    let torso = meshes.add(Cuboid::new(0.42, 0.6, 0.28));
    let face_cube = meshes.add(Cuboid::new(0.24, 0.22, 0.22));
    let leg = meshes.add(Cuboid::new(0.12, 0.68, 0.16));
    let arm = meshes.add(Cuboid::new(0.1, 0.55, 0.1));
    commands
        .spawn((
            Transform::from_translation(Vec3::from(spawner.position))
                .with_rotation(viewer::model::bevy_turn(spawner.rotation)),
            Visibility::Inherited,
            AreaNpc,
        ))
        .with_children(|p| {
            p.spawn((
                Mesh3d(torso),
                MeshMaterial3d(gold.clone()),
                Transform::from_xyz(0.0, 1.0, 0.0),
            ));
            match head {
                Some(head) => {
                    let HeadAssets {
                        meshes: pieces,
                        material,
                    } = head;
                    for mesh in pieces {
                        p.spawn((
                            Mesh3d(mesh),
                            MeshMaterial3d(material.clone()),
                            Transform::from_xyz(0.0, 1.45, 0.0),
                        ));
                    }
                }
                None => {
                    p.spawn((
                        Mesh3d(face_cube),
                        MeshMaterial3d(gold.clone()),
                        Transform::from_xyz(0.0, 1.45, 0.0),
                    ));
                }
            }
            p.spawn((
                Mesh3d(meshes.add(Cuboid::new(0.18, 0.05, 0.02))),
                MeshMaterial3d(dark.clone()),
                Transform::from_xyz(0.0, 1.46, -0.12),
            ));
            for x in [-0.13, 0.13] {
                p.spawn((
                    Mesh3d(leg.clone()),
                    MeshMaterial3d(gold.clone()),
                    Transform::from_xyz(x, 0.4, 0.0),
                ));
                p.spawn((
                    Mesh3d(arm.clone()),
                    MeshMaterial3d(gold.clone()),
                    Transform::from_xyz(x * 2.1, 1.0, 0.0),
                ));
            }
        });
}

/// A visible placeable anchor: placeables have no stand-in body, so a
/// linked one gets a bright post at the point the room places it.
/// Debug pedestal marking an interactive placeable spawner; hidden during
/// cutscenes so it never blocks camera framing.
#[derive(Component)]
struct PlaceableMarker;

fn spawn_placeable_marker(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    spawner: &viewer::model::Spawner,
) {
    let marker = materials.add(StandardMaterial {
        base_color: Color::srgb(0.95, 0.78, 0.2),
        metallic: 0.5,
        perceptual_roughness: 0.35,
        ..default()
    });
    commands
        .spawn((
            Transform::from_translation(Vec3::from(spawner.position))
                .with_rotation(viewer::model::bevy_turn(spawner.rotation)),
            Visibility::Inherited,
            PlaceableMarker,
        ))
        .with_children(|p| {
            p.spawn((
                Mesh3d(meshes.add(Cuboid::new(0.22, 1.15, 0.22))),
                MeshMaterial3d(marker.clone()),
                Transform::from_xyz(0.0, 0.58, 0.0),
            ));
            p.spawn((
                Mesh3d(meshes.add(Cuboid::new(0.52, 0.12, 0.52))),
                MeshMaterial3d(marker),
                Transform::from_xyz(0.0, 1.2, 0.0),
            ));
        });
}

/// `OPENHERO_CNV=<name or 16-hex id>`: finds a conversation in the
/// install and reports where it starts for the player's quest log (read
/// from `quests.txt` in the settings folder; `OPENHERO_QUEST_STEP=<n>` puts
/// every quest it checks at step n first). Node numbers and speakers only.
fn show_conversation(mut game: ResMut<Game>) {
    let from = game.log.len();
    report_conversation(&mut game);
    // Also to the terminal: the HUD log scrolls.
    for line in &game.log[from..] {
        println!("{line}");
    }
}

fn report_conversation(game: &mut Game) {
    // `OPENHERO_TALK_TO=<spawner>` talks to that NPC as the interact key
    // would, wherever the player stands, so a run with no one at it can
    // watch an NPC say its lines.
    if let Ok(wanted) = std::env::var("OPENHERO_TALK_TO") {
        let found = game
            .npcs
            .iter()
            .find(|npc| npc.name == wanted.trim())
            .map(|npc| (npc.name.clone(), npc.conversation.clone()));
        match found {
            Some((name, spec)) => open_npc_conversation(game, &name, spec.as_deref()),
            None => {
                let names: Vec<&str> = game.npcs.iter().map(|npc| npc.name.as_str()).collect();
                let line = format!(
                    "OPENHERO_TALK_TO: no spawner named {wanted} in the area; it has {}",
                    names.join(", ")
                );
                game.log.push(line);
            }
        }
        return;
    }
    let Ok(spec) = std::env::var("OPENHERO_CNV") else {
        return;
    };
    open_conversation(game, &spec);
}

/// Open the conversation the spawner's data linked to, in the same Talk
/// panel the environment path uses.
fn open_npc_conversation(game: &mut Game, npc: &str, spec: Option<&str>) {
    let Some(spec) = spec else {
        return game
            .log
            .push(format!("interact {npc}: no conversation link"));
    };
    open_conversation(game, spec);
    if let Some(talk) = &mut game.talk {
        talk.npc = Some(npc.to_string());
    }
}

fn open_conversation(game: &mut Game, spec: &str) {
    let root = match tor_vfs::Install::find() {
        Some(r) => r,
        None => return game.log.push("conversation: no game install found".into()),
    };
    let install = match tor_vfs::Install::open(&root) {
        Ok(i) => i,
        Err(e) => return game.log.push(format!("conversation: {e}")),
    };
    // One walk of the install finds the conversation and its stage's record.
    let catalog = viewer::talk::PrototypeCatalog::new(&install);
    let (name, c) = match catalog.find_conversation(&install, spec) {
        Ok(x) => x,
        Err(e) => return game.log.push(format!("conversation {spec}: {e}")),
    };
    if let Some(text) =
        input::settings_dir().and_then(|d| std::fs::read_to_string(d.join("quests.txt")).ok())
    {
        let (log, bad) = sim::quests::Log::from_text(&text);
        game.world.quests = log;
        for line in bad {
            game.log.push(format!("quests.txt: can't read {line:?}"));
        }
    }
    let checked = viewer::talk::quests_checked(&c);
    if let Some(step) = std::env::var("OPENHERO_QUEST_STEP")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        for q in &checked {
            game.world.quests.take(*q);
            game.world.quests.set_step(*q, step);
        }
    }
    let mut wanted = checked.clone();
    wanted.extend(c.nodes.iter().filter_map(|n| n.speaker));
    let objects = catalog.objects(&install, &wanted);
    let (quests, names) = (&objects.quests, &objects.names);
    let short = |id: u64| {
        names.get(&id).map_or_else(
            || format!("{id:016x}"),
            |n| n.rsplit('.').next().unwrap_or(n).to_string(),
        )
    };
    game.log
        .push(format!("conversation {name}: {} nodes", c.nodes.len()));
    for q in &checked {
        let at = match game.world.quests.progress(*q) {
            None => "not taken".to_string(),
            Some(sim::quests::Progress::Done) => "done".to_string(),
            Some(sim::quests::Progress::At(s)) => format!("at step {s}"),
        };
        game.log.push(format!("  checks quest {}: {at}", short(*q)));
    }
    match viewer::talk::start(&c, quests, &game.world.quests) {
        Some(id) => {
            let speaker = c
                .node(id)
                .and_then(|n| n.speaker)
                .map_or("the player".into(), short);
            game.log
                .push(format!("  starts at node {id}, spoken by {speaker}"));
            let show_text = std::env::var("OPENHERO_CNV_TEXT").is_ok_and(|v| v == "1");
            let (lines, wheel_lines) = node_lines(&install, &c, show_text);
            // On-screen names from the install's string tables when text is
            // shown; the internal name's last part otherwise.
            let mut found = 0;
            let speaker_fqns: std::collections::HashMap<u64, String> =
                names.iter().map(|(k, v)| (*k, v.clone())).collect();
            let mut speakers: std::collections::HashMap<u64, String> = names
                .iter()
                .map(|(k, v)| (*k, v.rsplit('.').next().unwrap_or(v).to_string()))
                .collect();
            let speaker_ids: std::collections::HashSet<u64> =
                c.nodes.iter().filter_map(|n| n.speaker).collect();
            for (id, (table, sid)) in objects
                .display
                .iter()
                .filter(|(id, _)| speaker_ids.contains(id))
            {
                if let Some(text) = resolve_string(&install, table, *sid) {
                    found += 1;
                    if show_text {
                        speakers.insert(*id, text);
                    }
                }
            }
            let asked = c
                .nodes
                .iter()
                .filter_map(|n| n.speaker)
                .collect::<std::collections::HashSet<_>>()
                .len();
            game.log.push(format!(
                "  speakers' on-screen names: {found} of {asked} found{}",
                if show_text {
                    ""
                } else {
                    " (shown with OPENHERO_CNV_TEXT=1)"
                }
            ));
            let bank = install
                .read(&fmt_swtor::cnv::voice_bank_path("en-us", &name))
                .and_then(|b| b.ok())
                .map(|b| b.to_vec());
            game.log.push(format!(
                "  voice bank: {}",
                if bank.is_some() {
                    "found"
                } else {
                    "not in the install"
                }
            ));
            let film = match viewer::talk::stage(&catalog, &install, &c, player_placement(game)) {
                Ok(stage) => {
                    game.log.push(format!(
                        "  stage {}: {} camera marks",
                        stage.name,
                        stage.marks.len()
                    ));
                    Some(viewer::talk::Camera::new(stage))
                }
                Err(why) => {
                    game.log.push(format!("  stage camera: {why}"));
                    None
                }
            };
            let class = std::env::var("OPENHERO_CLASS").unwrap_or_else(|_| "jedi_knight".into());
            let female = std::env::var("OPENHERO_FEMALE").is_ok_and(|v| v == "1");
            let mut walk = viewer::talk::Walk::new(c.clone(), id);
            walk.skip_silent_routing(&class, female);
            game.talk = Some(Talk {
                walk,
                selected: 0,
                name: name.clone(),
                bank,
                voiced: None,
                voice: VoiceState::default(),
                unvoiced: 0.0,
                stop_voice: false,
                speakers,
                speaker_fqns,
                lines,
                wheel_lines,
                class,
                female,
                director: None,
                film,
                shot: None,
                framed: None,
                npc: None,
                faced: None,
            });
        }
        None => game.log.push("  no start node applies".into()),
    }
}

/// Where the player stands, as a conversation's stage is placed by it: game
/// space (metres, Z up), facing the way the character faces.
fn player_placement(g: &Game) -> swtor_prep::camera::Placement {
    let p = g.world.unit(PLAYER).map_or([0, 0, 0], |u| u.position);
    swtor_prep::camera::Placement {
        position: swtor_prep::math::V3::new(
            p[0] as f32 / 100.0,
            p[1] as f32 / 100.0,
            p[2] as f32 / 100.0,
        ),
        facing: swtor_prep::math::V3::new(g.facing.sin(), g.facing.cos(), 0.0),
    }
}

// The gesture timings (crossfade, hold, release and the pose snapshot's fade)
// are in `data/tuning/animation.txt` (`viewer::tune::Animation`).

// How far the chest turns to aim is `aim_limit_degrees` in
// `data/tuning/animation.txt`.

/// Lights a driven body's lightsaber blades while it is in the combat stance
/// and puts them out when it leaves it, growing each blade out of its hilt.
/// Conversations keep their own weapon handling, so the blades are left
/// alone while one plays.
fn saber_blades(
    time: Res<Time>,
    game: Res<Game>,
    bodies: Query<(&SkinnedBody, &driven::Driven)>,
    mut blades: Query<(&mut driven::SaberBlade, &mut Transform, &mut Visibility)>,
) {
    if game.talk.is_some() {
        return;
    }
    let dt = time.delta_secs();
    for (body, d) in &bodies {
        let on = matches!(d.driver.stance(), swtor_world::clipset::Stance::Combat(_))
            && !d.driver.dead();
        for piece in &body.melee_pieces {
            if let Ok((mut blade, mut transform, mut visibility)) = blades.get_mut(*piece) {
                let shows = blade.step(on, dt, &mut transform);
                *visibility = if shows {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
            }
        }
    }
}

/// Spawns the bolts the guns fired this frame and moves the ones in flight,
/// removing each when it reaches its target.
fn fly_bolts(
    mut commands: Commands,
    time: Res<Time>,
    mut bolts: ResMut<driven::Bolts>,
    mut flying: Query<(Entity, &mut driven::Bolt, &mut Transform)>,
    places: Query<&GlobalTransform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut look: Local<Option<(Handle<Mesh>, Handle<StandardMaterial>)>>,
) {
    let (mesh, material) = look
        .get_or_insert_with(|| {
            (
                meshes.add(Mesh::from(Capsule3d::new(0.02, 0.5))),
                materials.add(StandardMaterial {
                    base_color: Color::srgb(1.0, 0.25, 0.2),
                    emissive: LinearRgba::rgb(8.0, 1.0, 0.6),
                    unlit: true,
                    ..default()
                }),
            )
        })
        .clone();
    for (muzzle, fallback, to) in bolts.0.drain(..) {
        // A gun's muzzle where its model marks one; else in front of the
        // shooter's chest.
        let from = muzzle
            .and_then(|m| places.get(m).ok())
            .map_or(fallback, GlobalTransform::translation);
        let way = (to - from).normalize_or_zero();
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(from).with_rotation(Quat::from_rotation_arc(Vec3::Y, way)),
            NotShadowCaster,
            driven::Bolt {
                from,
                to,
                travelled: 0.0,
            },
        ));
    }
    let step = driven::BOLT_SPEED * time.delta_secs();
    for (entity, mut bolt, mut transform) in &mut flying {
        bolt.travelled += step;
        let length = bolt.from.distance(bolt.to);
        if bolt.travelled >= length {
            commands.entity(entity).despawn();
            continue;
        }
        let way = (bolt.to - bolt.from).normalize_or_zero();
        transform.translation = bolt.from + way * bolt.travelled;
    }
}

/// Moves a driven body's weapon between its hands and its sockets: in hand
/// in the combat stance, on the hip or back otherwise. Putting it away waits
/// [`driven::STOW_DELAY`] so the sheathe clip's hand reaches the socket
/// first. Conversations keep their own weapon handling, and
/// `OPENHERO_STOW=0` keeps every weapon in hand.
fn stow_weapons(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    mut bodies: Query<(&mut SkinnedBody, &driven::Driven)>,
) {
    if game.talk.is_some() || std::env::var("OPENHERO_STOW").is_ok_and(|v| v == "0") {
        return;
    }
    for (mut body, d) in &mut bodies {
        if body.weapon_homes.is_empty() {
            continue;
        }
        let in_hand = matches!(d.driver.stance(), swtor_world::clipset::Stance::Combat(_))
            && !d.driver.dead();
        let want_stowed = !in_hand;
        if want_stowed == body.stowed {
            body.stow_wait = driven::STOW_DELAY;
            continue;
        }
        if want_stowed {
            body.stow_wait -= time.delta_secs();
            if body.stow_wait > 0.0 {
                continue;
            }
        }
        for (piece, hand, socket) in body.weapon_homes.clone() {
            let parent = if want_stowed { socket } else { hand };
            commands.entity(parent).add_child(piece);
        }
        body.stowed = want_stowed;
        body.stow_wait = driven::STOW_DELAY;
    }
}

fn spin(time: Res<Time>, mut shown: Query<&mut Transform, With<Spin>>) {
    for mut t in &mut shown {
        t.rotate_y(time.delta_secs() * 0.6);
    }
}

fn setup(
    tune: Res<Tuned<Lighting>>,
    mut commands: Commands,
    game: Res<Game>,
    area_play: Option<Res<AreaPlay>>,
    lighting: Option<Res<AreaLighting>>,
    animation: Option<Res<AnimationSet>>,
    mut clear_color: ResMut<ClearColor>,
    mut cluster_settings: Option<ResMut<GlobalClusterSettings>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    // Areas like player ships and stations place 100+ point lights, which can
    // overflow the default 1024 Z-slice cluster capacity on the first frames.
    if let Some(settings) = cluster_settings.as_deref_mut()
        && let Some(gpu) = settings.gpu_clustering.as_mut()
    {
        gpu.initial_z_slice_list_capacity = gpu.initial_z_slice_list_capacity.max(4096);
    }
    let area_mode = area_play.is_some();
    if let Some(area_light) = &lighting
        && (!area_light.lighting.outdoor
            || (!area_light.lighting.three_point() && area_light.lighting.polar > 90.0))
    {
        // Indoor rooms and space-facing interiors sit in dark space rather
        // than a bright daytime sky.
        clear_color.0 = Color::srgb(0.02, 0.03, 0.05);
    }
    // A room lights itself from its profile; the practice arena keeps a sun.
    let room = lighting.as_ref().map(|lighting| {
        room_light(
            &lighting.lighting,
            lighting.ramp.as_deref(),
            &lighting.lamps,
        )
    });
    let ambient = match &room {
        Some(room) => AmbientLight {
            color: room.ambient,
            // A room with an environment map lights itself from that, so the
            // flat fill stays low and preserves shadow contrast.
            brightness: ambient_light()
                * if lighting
                    .as_ref()
                    .is_some_and(|lighting| lighting.environment.is_some())
                {
                    room.brightness * tune.environment_ambient
                } else {
                    room.brightness
                },
            ..default()
        },
        None => AmbientLight {
            color: Color::srgb(0.92, 0.95, 1.0),
            brightness: tune.arena_ambient * light_scale(),
            ..default()
        },
    };
    let bloom_scale = lighting
        .as_ref()
        .map_or(1.0, |l| l.lighting.bloom_intensity)
        * bloom_light();
    let camera = commands
        .spawn((
            Camera3d::default(),
            // The pass judges props from `play`'s frame, and `tor occlusion`
            // reads the same one: said out loud rather than left to Bevy's
            // default, so the two cannot drift.
            Projection::Perspective(PerspectiveProjection {
                fov: FOV_Y.to_radians(),
                far: 10_000.0,
                ..default()
            }),
            // Khronos PBR Neutral keeps colours faithful below 0.8 (unlike
            // Reinhard, which greyed midtones) and smoothly compresses HDR
            // highlights and emissive strips into bloom instead of clipping.
            Tonemapping::KhronosPbrNeutral,
            DebandDither::Enabled,
            // SSAO requires MSAA off; FXAA keeps edges smooth at low cost.
            Msaa::Off,
            Fxaa::default(),
            ScreenSpaceAmbientOcclusion::default(),
            // Bevy builds the light cluster grid from the previous frame's
            // contents unless it is told otherwise: the far plane follows the
            // farthest light seen and `dynamic_resizing` follows the index
            // count. A ship with 121 lamps gives those two rules something to
            // oscillate over, and the room strobes between two brightnesses a
            // frame apart. A fixed grid answers the same way every frame.
            ClusterConfig::FixedZ {
                total: 4096,
                z_slices: 24,
                z_config: ClusterZConfig {
                    first_slice_depth: 1.0,
                    far_z_mode: ClusterFarZMode::Constant(tune.cluster_far),
                },
                dynamic_resizing: false,
            },
            ambient,
            Transform::from_xyz(0.0, 3.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
            MainCamera,
        ))
        .id();
    if bloom_scale > 0.01 {
        commands.entity(camera).insert(Bloom {
            intensity: (tune.bloom * bloom_scale).clamp(0.0, tune.bloom_max),
            low_frequency_boost: 0.65,
            low_frequency_boost_curvature: 0.9,
            high_pass_frequency: 1.0,
            prefilter: BloomPrefilter {
                threshold: 1.05,
                threshold_softness: 0.35,
            },
            composite_mode: BloomCompositeMode::Additive,
            ..default()
        });
    }
    if let Some(area_light) = &lighting
        && area_light.lighting.fog_max > 0.01
        && area_light.lighting.fog_ramp > 0.0
    {
        let c = area_light.lighting.fog_colour;
        // [verify] the fog's unit. The ship's interiors give a start of 9 and a
        // ramp of 12 at a 52% maximum; read as 10-metre game units that is a
        // haze from 90 m, which never shows inside a room, and read as metres
        // it is a white wash over a 15 m room that the game's own footage does
        // not show. Until the unit and the colour are settled with a reference
        // frame, the game units stay, so an interior is left unfogged rather
        // than greyed out.
        let start = (area_light.lighting.fog_start * 10.0).max(0.0);
        let end = start + (area_light.lighting.fog_ramp * 10.0).max(1.0);
        commands.entity(camera).insert(DistanceFog {
            color: Color::srgba(
                c[0],
                c[1],
                c[2],
                area_light.lighting.fog_max.clamp(0.0, 1.0),
            ),
            falloff: FogFalloff::Linear { start, end },
            ..default()
        });
    }
    // The room's own cubemap, filtered on the GPU into its diffuse and
    // specular light by Bevy's probe pass.
    if let Some((environment, mean)) = lighting.as_ref().and_then(|lighting| {
        lighting
            .environment
            .as_ref()
            .map(|(handle, mean)| (handle.clone(), *mean))
    }) {
        commands
            .entity(camera)
            .insert(bevy::light::GeneratedEnvironmentMapLight {
                environment_map: environment,
                intensity: tune.environment_light
                    * environment_share(&lighting.as_ref().unwrap().lighting)
                    * environment_light()
                    / mean.max(0.0001),
                ..default()
            });
    }
    if let Some(area_light) = &lighting {
        let active_lut = area_light
            .color_cube
            .clone()
            .unwrap_or_else(|| area_light.identity_lut.clone());
        let lut_strength = if area_light.color_cube.is_some() {
            lut_light().clamp(0.0, 1.0)
        } else {
            0.0
        };
        commands.entity(camera).insert((
            viewer::colorcube::ColorCube {
                lut_a: active_lut.clone(),
                lut_b: active_lut,
            },
            viewer::colorcube::ColorCubeParams::new(0.0, lut_strength),
        ));
        let active_zone = area_light.zones.iter().position(|z| {
            z.zone
                .lighting
                .profile
                .eq_ignore_ascii_case(&area_light.lighting.profile)
        });
        commands.insert_resource(RoomTransition {
            active_zone,
            active_sky: area_light
                .lighting
                .skyscene_room
                .as_deref()
                .map(str::to_ascii_lowercase),
            lut_blend: 1.0,
            active_rim: area_light.lighting.rim,
        });
    }
    match &room {
        Some(room) => {
            for (slot, light) in room.lights.iter().enumerate() {
                commands.spawn((
                    DirectionalLight {
                        color: light.colour,
                        illuminance: light.illuminance,
                        // Cast soft shadows from the primary upper light so the
                        // player and companions ground cleanly on the deck.
                        shadow_maps_enabled: light.shadows || slot == 0,
                        ..default()
                    },
                    light_transform(light.toward),
                    RoomLightSlot(slot),
                ));
            }
            // Subtle camera-relative character rim light driven by the room's
            // `rimlight_intensity` so characters read cleanly in dark alcoves.
            let rim_strength = lighting
                .as_ref()
                .map_or(1.0, |l| l.lighting.rim)
                .clamp(0.0, 3.0);
            commands.spawn((
                DirectionalLight {
                    color: Color::srgb(0.85, 0.92, 1.0),
                    illuminance: tune.character_rim_light * rim_strength * light_scale(),
                    shadow_maps_enabled: false,
                    ..default()
                },
                light_transform(Vec3::new(0.0, 0.35, -1.0)),
                CharacterRimLight,
            ));
        }
        None => {
            commands.spawn((
                DirectionalLight {
                    illuminance: tune.arena_sun * light_scale(),
                    shadow_maps_enabled: true,
                    ..default()
                },
                Transform::from_xyz(4.0, 10.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
                ArenaSun,
            ));
        }
    }
    // The lights the rooms place. Instance positions in `*.dat` are already in
    // Y-up Bevy metres (same space as placed props). Each lamp's range comes
    // from its instance scale (10-metre game units), and its turn is the
    // fixture's own: a lamp's light leaves it along its local +Z, which the
    // ship's own turns point down for 92% of them.
    if let Some(lighting) = &lighting {
        for lamp in &lighting.lamps {
            let reach_scale = (lamp.range / 8.0).clamp(0.35, 1.6);
            // A spot shines along its own -Z, so the fixture's +Z becomes that.
            let shines = viewer::model::placement_rotation(lamp.rotation) * Vec3::Z;
            let turn = Quat::from_rotation_arc(Vec3::NEG_Z, shines.normalize_or(Vec3::NEG_Y));
            commands.spawn((
                SpotLight {
                    color: Color::srgb(lamp.colour[0], lamp.colour[1], lamp.colour[2]),
                    intensity: tune.lamp_lumens * lamp.intensity * reach_scale * lamp_light(),
                    range: lamp.range,
                    // A wide, soft cone: the game's lamps are volume lights that
                    // fill a room rather than spotlights cutting a circle on
                    // the deck. The inner angle keeps the cone's edge from
                    // showing as a ring on the floor.
                    inner_angle: tune.lamp_inner_angle,
                    outer_angle: tune.lamp_outer_angle,
                    radius: 0.15,
                    // A lamp without shadows shines through the bulkhead behind
                    // it and lights the next room, which the game's baked
                    // lighting never does. Only the lamps nearest the camera
                    // turn theirs on, because each one is a shadow map redrawn
                    // every frame.
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(Vec3::from(lamp.position)).with_rotation(turn),
                RoomLamp {
                    strength: lamp.intensity * reach_scale,
                },
            ));
        }
    }
    if !area_mode {
        commands.spawn((
            Mesh3d(meshes.add(Plane3d::default().mesh().size(80.0, 80.0))),
            MeshMaterial3d(materials.add(Color::srgb(0.36, 0.42, 0.33))),
        ));
        // A few pillars, so movement and the camera have something to read
        // against. An area brings its own room shapes instead.
        let pillar = meshes.add(Cuboid::new(0.8, 4.0, 0.8));
        let stone = materials.add(Color::srgb(0.6, 0.58, 0.55));
        for (x, z) in [
            (-12.0, -12.0),
            (12.0, -12.0),
            (-12.0, 12.0),
            (12.0, 12.0),
            (0.0, -20.0),
        ] {
            commands.spawn((
                Mesh3d(pillar.clone()),
                MeshMaterial3d(stone.clone()),
                Transform::from_xyz(x, 2.0, z),
            ));
        }
    }
    let capsule = meshes.add(Capsule3d::new(0.35, 1.1));
    let nose = meshes.add(Cuboid::new(0.2, 0.2, 0.4));
    // `show_area` builds the player's dressed body (defaulting to Vette) once
    // the install is open; the placeholder would otherwise stand in the same place.
    let dressed_player = area_mode
        && !std::env::var("OPENHERO_PLAYER").is_ok_and(|value| {
            let v = value.trim();
            v.is_empty() || v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("off")
        });
    for u in &game.world.units {
        if area_mode && u.id != PLAYER {
            continue;
        }
        if u.id == PLAYER && dressed_player {
            continue;
        }
        let colour = if !u.hostile {
            Color::srgb(0.25, 0.45, 0.85)
        } else if u.brain.as_ref().is_some_and(|b| b.reach > 1_000) {
            Color::srgb(0.75, 0.35, 0.25) // ranged
        } else {
            Color::srgb(0.8, 0.22, 0.22) // melee
        };
        let material = materials.add(colour);
        let root = commands
            .spawn((
                Transform::default(),
                Visibility::Inherited,
                Body(u.id),
                Tint(material.clone(), colour),
            ))
            .id();
        let animated = animation
            .as_ref()
            .filter(|_| u.id == PLAYER)
            .map(|set| std::sync::Arc::new((**set).clone()));
        if let Some(set) = animated {
            attach_animated_body(&mut commands, &mut meshes, set, root, material, None);
        } else {
            commands
                .entity(root)
                .insert((Mesh3d(capsule.clone()), MeshMaterial3d(material.clone())))
                .with_children(|c| {
                    // Shows which way the body faces.
                    c.spawn((
                        Mesh3d(nose.clone()),
                        MeshMaterial3d(material),
                        Transform::from_xyz(0.0, 0.35, -0.4),
                    ));
                });
        }
    }
    if !area_mode {
        commands.spawn((
            Mesh3d(meshes.add(Torus::new(0.5, 0.62))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(1.0, 0.85, 0.2),
                unlit: true,
                ..default()
            })),
            Transform::default(),
            Visibility::Hidden,
            TargetMarker,
        ));
    }
    hud::spawn(&mut commands, &mut images);
    commands.spawn((
        Text::new("+"),
        TextFont {
            font_size: FontSize::Px(28.0),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            margin: UiRect {
                left: Val::Px(-8.0),
                top: Val::Px(-17.0),
                ..default()
            },
            ..default()
        },
        Visibility::Hidden,
        Reticle,
    ));
}

/// The light levels a room's profile is turned into are in
/// `data/tuning/lighting.txt` (`viewer::tune::Lighting`), so they can be
/// changed while the viewer runs.
use viewer::tune::{Lighting, Tunable, Tuned};

/// Tells the room lighting where to judge the room from this frame: the
/// cutscene camera's eye during a conversation shot, the player's cutscene
/// place while a cutscene holds them, and otherwise the player. A cutscene
/// change of room snaps the lights at once instead of easing them.
fn light_focus(game: Res<Game>, cutscene: Res<CutsceneState>, mut focus: ResMut<LightFocus>) {
    focus.0 = if let Some(shot) = game
        .talk
        .as_ref()
        .and_then(|t| t.director.as_ref())
        .and_then(|d| d.shot)
    {
        Some((Vec3::from(shot.eye), true))
    } else if let Some(pose) = cutscene.player_pose {
        Some((Vec3::from(pose.position), true))
    } else {
        game.world
            .units
            .iter()
            .find(|u| u.id == PLAYER)
            .map(|player| (viewer::to_bevy(player.position), false))
    };
}

/// Scrolls `uv_transform` on all `AnimatedUV` displays and holograms.
fn animate_materials(
    time: Res<Time>,
    area: Option<Res<AreaMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(area) = area else { return };
    if area.library.animated.is_empty() {
        return;
    }
    let elapsed = time.elapsed_secs();
    for (handle, speed) in &area.library.animated {
        if let Some(mut mat) = materials.get_mut(handle) {
            let offset = Vec2::new((speed.x * elapsed).fract(), (speed.y * elapsed).fract());
            mat.uv_transform = bevy::math::Affine2::from_translation(offset);
        }
    }
}

/// Voices each conversation node once, as it is reached: its sound from the
/// conversation's bank, turned into Ogg Vorbis and played. Silent cinematic
/// beats (nodes with no dialogue line) are skipped quietly. The player's
/// class (`OPENHERO_CLASS`, else `jedi_knight`) and gender pick among a
/// line's versions.
fn speak(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut sources: ResMut<Assets<AudioSource>>,
    voice_lines: Query<(Entity, Option<&AudioSink>), With<VoiceLineAudio>>,
) {
    let stop_all = |commands: &mut Commands| {
        for (entity, sink) in &voice_lines {
            if let Some(sink) = sink {
                sink.stop();
            }
            commands.entity(entity).despawn();
        }
    };
    let g = &mut *game;
    let Some(t) = &mut g.talk else {
        stop_all(&mut commands);
        return;
    };
    if std::mem::take(&mut t.stop_voice) {
        stop_all(&mut commands);
        commands.remove_resource::<FaceLine>();
    }
    // The line's player despawns itself when the audio ends, so an empty
    // voice list means the line has finished.
    if t.voice.playing && voice_lines.is_empty() {
        t.voice.playing = false;
        t.voice.finished = t.voice.node;
    }
    if t.voiced == t.walk.at {
        return;
    }
    // Cut off the previous line immediately when advancing or skipping.
    stop_all(&mut commands);
    t.voiced = t.walk.at;
    let (Some(node_id), Some(node)) = (t.walk.at, t.walk.node()) else {
        return;
    };
    t.voice = VoiceState {
        node: Some(node_id),
        ..VoiceState::default()
    };
    t.unvoiced = 0.0;
    if node.line.is_none() {
        return;
    }
    let Some(bank) = &t.bank else { return };
    let Ok(sounds) = fmt_swtor::acb::read(bank) else {
        println!("voice bank unreadable");
        return g.log.push("voice bank unreadable".into());
    };
    let wanted = fmt_swtor::cnv::voice_entries(&t.name, node_id, &t.class, t.female);
    let Some(sound) = wanted
        .iter()
        .find_map(|w| sounds.iter().find(|s| s.name == w))
    else {
        let names: Vec<&str> = sounds.iter().take(2).map(|s| s.name).collect();
        let msg = format!(
            "voice: node {node_id} has none (wanted {}, bank has e.g. {names:?})",
            wanted[0]
        );
        println!("{msg}");
        return g.log.push(msg);
    };
    match fmt_swtor::wwise::to_ogg(sound.bytes) {
        Ok(ogg) => {
            let msg = format!("voice: node {node_id}, {} KB", ogg.len() / 1024);
            println!("{msg}");
            g.log.push(msg);
            let source = sources.add(AudioSource { bytes: ogg.into() });
            t.voice.playing = true;
            commands.spawn((
                AudioPlayer(source),
                PlaybackSettings::DESPAWN,
                VoiceLineAudio,
            ));
        }
        Err(e) => {
            let msg = format!("voice: node {node_id}: {e}");
            println!("{msg}");
            g.log.push(msg);
        }
    }
}

/// Restores player and NPC transforms, visibility, and gestures after a
/// cutscene closes.
fn restore_cutscene(
    commands: &mut Commands,
    g: &mut Game,
    cutscene: &mut CutsceneState,
    music: &mut MusicPlayer,
    actors: &mut Query<(
        Entity,
        &mut SkinnedBody,
        Option<&Body>,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    if let Some((_, saved_facing)) = cutscene.saved_player.take() {
        g.facing = saved_facing;
    }
    for (entity, (saved_transform, saved_vis)) in cutscene.saved_npcs.drain() {
        if let Ok((_, _, _, mut transform, mut vis)) = actors.get_mut(entity) {
            *transform = saved_transform;
            *vis = saved_vis;
        }
    }
    for (_, mut body, _, _, _) in actors.iter_mut() {
        body.cutscene_anim.clear();
        body.look_at_target = None;
        body.weapon_drawn = true;
        body.helmet_hidden = false;
        // The record's melee weapon is the one in hand after a conversation.
        let melee = !body.melee_pieces.is_empty();
        for piece in &body.melee_pieces {
            commands.entity(*piece).insert(Visibility::Inherited);
        }
        for piece in &body.ranged_pieces {
            commands.entity(*piece).insert(if melee {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            });
        }
        for piece in &body.helmet_pieces {
            commands.entity(*piece).insert(Visibility::Inherited);
        }
    }
    if music.in_cutscene_cue {
        music.in_cutscene_cue = false;
        music.pending_cue = None;
        music.resume_zone = true;
    }
    commands.remove_resource::<FaceLine>();
    *cutscene = CutsceneState::default();
}

/// Drives the active cutscene: loads placed area stages into the cutscene
/// director, runs per-node timelines (camera cuts, auto cameras, stage actor
/// placement, timed body gestures, and fade-to-black transitions), advances
/// non-choice nodes automatically when their timeline ends, and restores
/// actors cleanly when the conversation closes.
#[allow(clippy::too_many_arguments)]
fn film(
    mut commands: Commands,
    time: Res<Time>,
    mut game: ResMut<Game>,
    walk: Res<Walk>,
    stages: Res<AreaStages>,
    mut cutscene: ResMut<CutsceneState>,
    mut gestures: ResMut<GestureCache>,
    mut music: ResMut<MusicPlayer>,
    area: Option<Res<AreaMaterials>>,
    aliases: Option<Res<SpeakerAliases>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    mut actors: Query<(
        Entity,
        &mut SkinnedBody,
        Option<&Body>,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let now = time.elapsed_secs();
    let dt = time.delta_secs().min(0.1);
    let g = &mut *game;
    if g.talk.is_none() {
        if cutscene.active {
            restore_cutscene(&mut commands, g, &mut cutscene, &mut music, &mut actors);
        }
        return;
    }
    // Check if a new conversation opened (or replaced a previous one).
    let talk_name = g.talk.as_ref().map(|t| t.name.clone()).unwrap_or_default();
    if !cutscene.active || cutscene.conversation != talk_name {
        if cutscene.active {
            restore_cutscene(&mut commands, g, &mut cutscene, &mut music, &mut actors);
        }
        cutscene.active = true;
        cutscene.conversation = talk_name.clone();

        // Match player gender to the active dressed player body when
        // `OPENHERO_FEMALE` is not explicitly set.
        if std::env::var("OPENHERO_FEMALE").is_err()
            && let Some((_, body, _, _, _)) = actors.iter().find(|(_, _, sim, _, vis)| {
                sim.is_some_and(|b| b.0 == PLAYER) && !matches!(**vis, Visibility::Hidden)
            })
            && let Some(t) = &mut g.talk
        {
            t.female = body.body_type.starts_with("bf");
        }

        // Resolve the primary NPC entity in the area.
        let primary_npc = {
            let t = g.talk.as_ref().unwrap();
            let resolve_spawner = |name: &str| -> Option<Entity> {
                let target = aliases
                    .as_deref()
                    .and_then(|a| a.0.get(name).map(String::as_str))
                    .unwrap_or(name);
                actors
                    .iter()
                    .find(|(_, body, _, _, _)| body.spawner.as_deref() == Some(target))
                    .map(|(e, _, _, _, _)| e)
            };
            let by_interact = t.npc.as_deref().and_then(resolve_spawner);
            let by_link = by_interact.or_else(|| {
                g.npcs
                    .iter()
                    .find(|npc| {
                        npc.conversation.as_deref().is_some_and(|c| {
                            c.eq_ignore_ascii_case(&t.name)
                                || t.name.ends_with(c)
                                || c.ends_with(&t.name)
                        })
                    })
                    .and_then(|npc| resolve_spawner(&npc.name))
            });
            by_link.or_else(|| {
                let norm = |s: &str| -> String {
                    s.chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .map(|c| c.to_ascii_lowercase())
                        .collect()
                };
                let first_fqn = t
                    .walk
                    .conversation
                    .nodes
                    .iter()
                    .filter_map(|n| n.speaker)
                    .find_map(|id| t.speaker_fqns.get(&id))
                    .or_else(|| t.walk.conversation.cast.first().map(|(_, f)| f))?;
                let short = norm(first_fqn.rsplit('.').next()?);
                actors
                    .iter()
                    .find(|(_, body, _, _, _)| {
                        body.spawner
                            .as_deref()
                            .is_some_and(|s| norm(s).contains(&short) || short.contains(&norm(s)))
                    })
                    .map(|(e, _, _, _, _)| e)
            })
        };
        cutscene.primary_npc = primary_npc;

        if let (Some(t), Some(area)) = (&mut g.talk, area.as_deref())
            && t.director.is_none()
        {
            let feet = walk.feet(&g.world).unwrap_or(Vec3::ZERO);
            let player_yaw = -g.facing + std::f32::consts::PI;
            let player_pose = swtor_world::cutscene::ActorPose {
                position: feet.to_array(),
                facing: [player_yaw.sin(), 0.0, player_yaw.cos()],
            };
            let npc_pose = primary_npc
                .and_then(|e| actors.get(e).ok())
                .map(|(_, _, _, tr, _)| {
                    let f = tr.rotation * Vec3::Z;
                    let len = (f.x * f.x + f.z * f.z).sqrt().max(1e-5);
                    swtor_world::cutscene::ActorPose {
                        position: tr.translation.to_array(),
                        facing: [f.x / len, 0.0, f.z / len],
                    }
                })
                .unwrap_or_else(|| swtor_world::cutscene::ActorPose {
                    position: [
                        player_pose.position[0] + player_pose.facing[0] * 2.0,
                        player_pose.position[1],
                        player_pose.position[2] + player_pose.facing[2] * 2.0,
                    ],
                    facing: [-player_pose.facing[0], 0.0, -player_pose.facing[2]],
                });
            let primary_fqn = t
                .walk
                .conversation
                .nodes
                .iter()
                .filter_map(|n| n.speaker)
                .find_map(|id| t.speaker_fqns.get(&id).cloned());
            let director = if let Some(b) = builder.as_deref() {
                swtor_world::cutscene::Director::load(
                    &b.catalog,
                    &area.install,
                    &t.walk.conversation,
                    &stages.0,
                    player_pose,
                    npc_pose,
                    primary_fqn,
                )
            } else {
                let catalog = viewer::talk::PrototypeCatalog::new(&area.install);
                swtor_world::cutscene::Director::load(
                    &catalog,
                    &area.install,
                    &t.walk.conversation,
                    &stages.0,
                    player_pose,
                    npc_pose,
                    primary_fqn,
                )
            };
            let msg = format!(
                "cutscene {}: {} stage(s) ready, primary NPC {}",
                t.name,
                director.stages.len(),
                primary_npc
                    .and_then(|e| actors.get(e).ok())
                    .and_then(|(_, b, _, _, _)| b.spawner.clone())
                    .unwrap_or_else(|| "none".into())
            );
            println!("{msg}");
            g.log.push(msg);
            t.director = Some(director);
        }
    }

    // Step the cutscene director and collect timed events for this frame.
    let mut events = Vec::new();
    let mut fallback_log = None;
    {
        let Some(t) = &mut g.talk else { return };
        if let Some(director) = t.director.as_mut() {
            if let Some(node) = t.walk.node().cloned() {
                events.extend(director.enter_node(&t.walk.conversation, &node, &t.class, t.female));
                events.extend(director.advance(dt));
                // Automatically advance non-choice nodes (including silent
                // intro beats and spoken responses) when their timeline ends.
                // A line with no timeline has nothing to time it, so it is
                // done when its voice ends, or after a short reading pause
                // when the install has no audio for it.
                let mut line_done = director.node_finished();
                if director.node_duration <= 0.0 && node.line.is_some() {
                    if t.voice.finished == Some(node.id) {
                        line_done = true;
                    } else if !t.voice.playing {
                        t.unvoiced += dt;
                        line_done =
                            t.unvoiced >= viewer::tune::Talk::current().unvoiced_line_seconds;
                    }
                }
                if !t.walk.is_choice_for(&t.class)
                    && line_done
                    && !t.walk.options_for(&t.class).is_empty()
                    && t.walk.pick_for(&t.class, 0)
                {
                    t.voice.finished = None;
                    t.unvoiced = 0.0;
                    t.walk.skip_silent_routing(&t.class, t.female);
                    t.selected = 0;
                    if let Some(next_node) = t.walk.node().cloned() {
                        events.extend(director.enter_node(
                            &t.walk.conversation,
                            &next_node,
                            &t.class,
                            t.female,
                        ));
                    }
                }
            }
        } else if t.framed != t.walk.at && t.film.is_some() {
            t.framed = t.walk.at;
            if let Some(node) = t.walk.node() {
                let actions = if node.camera.is_empty() {
                    if t.shot.is_some() {
                        Vec::new()
                    } else {
                        t.walk.conversation.camera.clone()
                    }
                } else {
                    node.camera.clone()
                };
                if !actions.is_empty()
                    && let Some(camera) = t.film.as_mut()
                    && let Some((shot, what)) = camera.shot_for(&actions)
                {
                    t.shot = Some((shot, now));
                    fallback_log = Some(format!("camera: {what}"));
                }
            }
        }
    }
    if let Some(msg) = fallback_log {
        g.log.push(msg);
    }

    // Helper to locate an actor entity for a cutscene target.
    let find_target = |target: &swtor_world::cutscene::ActorTarget,
                       primary: Option<Entity>,
                       actors: &Query<(
        Entity,
        &mut SkinnedBody,
        Option<&Body>,
        &mut Transform,
        &mut Visibility,
    )>|
     -> Option<Entity> {
        match target {
            swtor_world::cutscene::ActorTarget::Player => actors
                .iter()
                .find(|(_, _, sim, _, vis)| {
                    sim.is_some_and(|b| b.0 == PLAYER) && !matches!(**vis, Visibility::Hidden)
                })
                .map(|(e, _, _, _, _)| e),
            swtor_world::cutscene::ActorTarget::PrimaryNpc => primary,
            // A group member the area does not place; there is nothing to
            // move yet.
            swtor_world::cutscene::ActorTarget::Party(_) => None,
            swtor_world::cutscene::ActorTarget::CastNpc(fqn) => {
                let norm = |s: &str| -> String {
                    s.chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .map(|c| c.to_ascii_lowercase())
                        .collect()
                };
                let short = norm(fqn.rsplit('.').next()?);
                if short.is_empty() || fqn.starts_with("unknown:") {
                    return None;
                }
                actors
                    .iter()
                    .find(|(_, body, _, _, _)| {
                        body.spawner
                            .as_deref()
                            .is_some_and(|s| norm(s) == short || norm(s).contains(&short))
                    })
                    .map(|(e, _, _, _, _)| e)
            }
        }
    };

    // Apply cutscene events to actors, camera log, and gestures.
    for event in events {
        match event {
            swtor_world::cutscene::CutsceneEvent::Camera { shot, label } => {
                let fwd = viewer::model::bevy_turn(shot.rotation) * Vec3::NEG_Z;
                let msg = format!(
                    "cutscene camera: {label} eye=[{:.2}, {:.2}, {:.2}] fwd=[{:.2}, {:.2}, {:.2}] fov={:.1}",
                    shot.eye[0], shot.eye[1], shot.eye[2], fwd.x, fwd.y, fwd.z, shot.fov_degrees
                );
                println!("{msg}");
                g.log.push(msg);
            }
            swtor_world::cutscene::CutsceneEvent::PlaceActor { target, pose } => match target {
                swtor_world::cutscene::ActorTarget::Player => {
                    if cutscene.saved_player.is_none()
                        && let Some(u) = g.world.unit(PLAYER)
                    {
                        cutscene.saved_player = Some((u.position, g.facing));
                    }
                    cutscene.player_pose = Some(pose);
                    g.facing = pose.sim_facing();
                }
                other => {
                    if let Some(entity) = find_target(&other, cutscene.primary_npc, &actors)
                        && let Ok((_, body, _, mut transform, vis)) = actors.get_mut(entity)
                    {
                        let who = body.spawner.as_deref().unwrap_or("npc");
                        println!(
                            "cutscene place: {who} -> [{:.2}, {:.2}, {:.2}] yaw={:.1} deg",
                            pose.position[0],
                            pose.position[1],
                            pose.position[2],
                            pose.model_yaw().to_degrees()
                        );
                        cutscene
                            .saved_npcs
                            .entry(entity)
                            .or_insert((*transform, *vis));
                        transform.translation = Vec3::from(pose.position);
                        transform.rotation = Quat::from_rotation_y(pose.model_yaw());
                    }
                }
            },
            swtor_world::cutscene::CutsceneEvent::PlayGesture {
                target,
                action,
                start_time,
                looping,
                queued,
            } => {
                let Some(area) = area.as_deref() else {
                    continue;
                };
                let Some(entity) = find_target(&target, cutscene.primary_npc, &actors) else {
                    continue;
                };
                if let Ok((_, mut body, _, _, _)) = actors.get_mut(entity) {
                    let folder = body.set.folder.clone();
                    let skeleton = body.set.skeleton.clone();
                    let mut local_names = None;
                    let names_ref = builder
                        .as_deref_mut()
                        .map(|b| &mut b.clip_names)
                        .unwrap_or(&mut local_names);
                    if let Some((clip, bone_map)) = load_gesture_clip(
                        &mut gestures,
                        &area.install,
                        names_ref,
                        &folder,
                        &skeleton,
                        &action,
                    ) {
                        let who = body.spawner.as_deref().unwrap_or("player");
                        let verb = if queued { "queue" } else { "gesture" };
                        let msg = format!(
                            "cutscene {verb}: {who} ({folder}) -> {action} ({:.1} s)",
                            clip.length
                        );
                        println!("{msg}");
                        g.log.push(msg);
                        let next = ActiveGesture::new(clip, bone_map, start_time.max(0.0), looping);
                        if queued {
                            body.cutscene_anim.enqueue(next);
                        } else {
                            body.cutscene_anim.play(next);
                        }
                    }
                }
            }
            swtor_world::cutscene::CutsceneEvent::SetPosture {
                target,
                posture,
                snap,
            } => {
                let Some(area) = area.as_deref() else {
                    continue;
                };
                let Some(entity) = find_target(&target, cutscene.primary_npc, &actors) else {
                    continue;
                };
                if let Ok((_, mut body, _, _, _)) = actors.get_mut(entity) {
                    let who = body.spawner.clone().unwrap_or_else(|| "player".into());
                    let action = match posture {
                        swtor_world::cutscene::Posture::Normal => {
                            body.cutscene_anim.clear_posture();
                            let msg = format!("cutscene posture: {who} -> normal");
                            println!("{msg}");
                            g.log.push(msg);
                            continue;
                        }
                        swtor_world::cutscene::Posture::Clip(name) => name,
                    };
                    let folder = body.set.folder.clone();
                    let skeleton = body.set.skeleton.clone();
                    let mut local_names = None;
                    let names_ref = builder
                        .as_deref_mut()
                        .map(|b| &mut b.clip_names)
                        .unwrap_or(&mut local_names);
                    if let Some((clip, bone_map)) = load_gesture_clip(
                        &mut gestures,
                        &area.install,
                        names_ref,
                        &folder,
                        &skeleton,
                        &action,
                    ) {
                        let msg = format!(
                            "cutscene posture: {who} ({folder}) -> {action} ({:.1} s{})",
                            clip.length,
                            if snap { ", snapped" } else { "" }
                        );
                        println!("{msg}");
                        g.log.push(msg);
                        body.cutscene_anim.set_posture(clip, bone_map, snap);
                    }
                }
            }
            swtor_world::cutscene::CutsceneEvent::EquipWeapon { target, weapon } => {
                let Some(entity) = find_target(&target, cutscene.primary_npc, &actors) else {
                    continue;
                };
                if let Ok((_, mut body, _, _, _)) = actors.get_mut(entity) {
                    let who = body.spawner.clone().unwrap_or_else(|| "player".into());
                    let (drawn, name) = match &weapon {
                        swtor_world::cutscene::Weapon::None => (false, "none".to_string()),
                        swtor_world::cutscene::Weapon::Drawn(Some(name)) => (true, name.clone()),
                        swtor_world::cutscene::Weapon::Drawn(None) => {
                            (true, "its weapon".to_string())
                        }
                    };
                    // A record can name a melee item and a ranged item. The
                    // action chooses which one is in hand.
                    let (show_melee, show_ranged) = if !drawn {
                        (false, false)
                    } else {
                        match weapon_kind(&name) {
                            WeaponKind::Melee => (true, false),
                            WeaponKind::Ranged => (false, true),
                            // A bare `true` draws whichever the record gives,
                            // and the melee item wins when it gives both.
                            WeaponKind::Any => {
                                let melee = !body.melee_pieces.is_empty();
                                (melee, !melee)
                            }
                        }
                    };
                    let changed = body.weapon_drawn != drawn;
                    body.weapon_drawn = drawn;
                    for piece in &body.melee_pieces {
                        commands.entity(*piece).insert(if show_melee {
                            Visibility::Inherited
                        } else {
                            Visibility::Hidden
                        });
                    }
                    for piece in &body.ranged_pieces {
                        commands.entity(*piece).insert(if show_ranged {
                            Visibility::Inherited
                        } else {
                            Visibility::Hidden
                        });
                    }
                    let count = body.melee_pieces.len() + body.ranged_pieces.len();
                    let msg = format!(
                        "cutscene weapon: {who} -> {name} ({count} piece{}{})",
                        if count == 1 { "" } else { "s" },
                        if changed { "" } else { ", already so" }
                    );
                    println!("{msg}");
                    g.log.push(msg);
                }
            }
            swtor_world::cutscene::CutsceneEvent::HideHelmet { target, hidden } => {
                let Some(entity) = find_target(&target, cutscene.primary_npc, &actors) else {
                    continue;
                };
                if let Ok((_, mut body, _, _, _)) = actors.get_mut(entity) {
                    let who = body.spawner.clone().unwrap_or_else(|| "player".into());
                    // A look with no head part has only the helmet where a head
                    // would be, so hiding it would leave a hole.
                    let hide = hidden && !body.head_pieces.is_empty();
                    let changed = body.helmet_hidden != hide;
                    body.helmet_hidden = hide;
                    for piece in &body.helmet_pieces {
                        commands.entity(*piece).insert(if hide {
                            Visibility::Hidden
                        } else {
                            Visibility::Inherited
                        });
                    }
                    let msg = format!(
                        "cutscene helmet: {who} -> {} ({} piece{}{}{})",
                        if hide { "hidden" } else { "shown" },
                        body.helmet_pieces.len(),
                        if body.helmet_pieces.len() == 1 {
                            ""
                        } else {
                            "s"
                        },
                        if changed { "" } else { ", already so" },
                        if hidden && body.head_pieces.is_empty() {
                            ", no bare head, kept"
                        } else {
                            ""
                        }
                    );
                    println!("{msg}");
                    g.log.push(msg);
                }
            }
            swtor_world::cutscene::CutsceneEvent::LookAt { target, look_at } => {
                let Some(entity) = find_target(&target, cutscene.primary_npc, &actors) else {
                    continue;
                };
                let resolved = match look_at {
                    swtor_world::cutscene::LookAtTarget::Off => None,
                    swtor_world::cutscene::LookAtTarget::Actor(ref whom) => {
                        find_target(whom, cutscene.primary_npc, &actors)
                    }
                };
                if let Ok((_, mut body, _, _, _)) = actors.get_mut(entity) {
                    body.look_at_target = Some(resolved);
                }
            }
            swtor_world::cutscene::CutsceneEvent::HideActor { target, hidden } => {
                if let Some(entity) = find_target(&target, cutscene.primary_npc, &actors)
                    && let Ok((_, _, _, transform, mut vis)) = actors.get_mut(entity)
                {
                    cutscene
                        .saved_npcs
                        .entry(entity)
                        .or_insert((*transform, *vis));
                    *vis = if hidden {
                        Visibility::Hidden
                    } else {
                        Visibility::Inherited
                    };
                }
            }
            swtor_world::cutscene::CutsceneEvent::Fade { to_black, seconds } => {
                let kind = if to_black { "to black" } else { "from black" };
                g.log
                    .push(format!("cutscene fade: {kind} ({seconds:.2} s)"));
            }
            swtor_world::cutscene::CutsceneEvent::PlayMusic { cue } => {
                music.pending_cue = Some(cue);
            }
        }
    }
}

/// Keys and pad buttons while a conversation is open: 1-9 pick directly,
/// arrows or the D-pad move the focus, Enter/Space/A pick it, and B/Menu
/// closes. Space also skips a line with no choices.
fn talk_input(t: &mut Talk, keys: &ButtonInput<KeyCode>, pads: &Query<&Gamepad>) -> bool {
    const DIGITS: [KeyCode; 9] = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    let mut closed = false;
    if t.wheel_visible() {
        let count = t.walk.options_for(&t.class).len();
        let mut step = 0isize;
        if keys.just_pressed(KeyCode::ArrowUp) || keys.just_pressed(KeyCode::ArrowLeft) {
            step -= 1;
        }
        if keys.just_pressed(KeyCode::ArrowDown) || keys.just_pressed(KeyCode::ArrowRight) {
            step += 1;
        }
        let mut pick = DIGITS.iter().position(|k| keys.just_pressed(*k));
        if keys.just_pressed(KeyCode::Enter)
            || keys.just_pressed(KeyCode::NumpadEnter)
            || keys.just_pressed(KeyCode::Space)
        {
            pick = pick.or(Some(t.selected));
        }
        for pad in pads {
            for b in pad.digital().get_just_pressed() {
                match b {
                    GamepadButton::DPadUp | GamepadButton::DPadLeft => step -= 1,
                    GamepadButton::DPadDown | GamepadButton::DPadRight => step += 1,
                    GamepadButton::South => pick = pick.or(Some(t.selected)),
                    GamepadButton::East | GamepadButton::Start => closed = true,
                    _ => {}
                }
            }
        }
        if count > 0 {
            t.selected = (t.selected as isize + step).rem_euclid(count as isize) as usize;
        }
        if let Some(i) = pick
            && t.walk.pick_for(&t.class, i)
        {
            t.walk.skip_silent_routing(&t.class, t.female);
            t.selected = 0;
        }
    } else {
        let mut next = keys.just_pressed(KeyCode::Space);
        for pad in pads {
            for b in pad.digital().get_just_pressed() {
                match b {
                    GamepadButton::South => next = true,
                    GamepadButton::East | GamepadButton::Start => closed = true,
                    _ => {}
                }
            }
        }
        if next && !t.walk.ended() {
            if t.walk.is_choice_for(&t.class) {
                // On a choice node whose NPC line is still playing, Space
                // skips straight to the end of the line so the reaction shot
                // and dialogue wheel appear immediately.
                if let Some(director) = t.director.as_mut() {
                    let _ = director.skip_to_end();
                }
                t.stop_voice = true;
            } else {
                t.walk.pick_for(&t.class, 0);
                t.walk.skip_silent_routing(&t.class, t.female);
                t.selected = 0;
            }
        }
    }
    closed
}

/// The wheel labels are real buttons: hovering moves the focus and a click
/// picks the reply.
fn talk_pointer(
    mut game: ResMut<Game>,
    choices: Query<(&Interaction, &hud::TalkChoice), Changed<Interaction>>,
    labels: Query<(&Interaction, &hud::TalkChoice)>,
    wheel: Query<&RelativeCursorPosition, With<hud::WheelArea>>,
    mouse: Res<ButtonInput<MouseButton>>,
) {
    let Some(t) = &mut game.talk else { return };
    if !t.wheel_visible() {
        return;
    }
    let count = t.walk.options_for(&t.class).len();
    let over_label = labels.iter().any(|(i, choice)| {
        choice.0 < count && matches!(i, Interaction::Hovered | Interaction::Pressed)
    });
    for (interaction, choice) in &choices {
        if !matches!(interaction, Interaction::Hovered | Interaction::Pressed) {
            continue;
        }
        if choice.0 >= count {
            continue;
        }
        t.selected = choice.0;
        if *interaction == Interaction::Pressed && t.walk.pick_for(&t.class, choice.0) {
            t.walk.skip_silent_routing(&t.class, t.female);
            t.selected = 0;
            break;
        }
    }
    if over_label {
        return;
    }
    // Clicking a wedge away from its label works too.
    let Some(pointer) = wheel.single().ok().filter(|r| r.cursor_over()) else {
        return;
    };
    let Some(normalized) = pointer.normalized else {
        return;
    };
    let offset = [
        normalized.x * hud::WHEEL_BOX[0] - hud::WHEEL_HUB[0],
        normalized.y * hud::WHEEL_BOX[1] - hud::WHEEL_HUB[1],
    ];
    if let Some(i) = hud::wheel_reply(offset, count) {
        t.selected = i;
        if mouse.just_pressed(MouseButton::Left) && t.walk.pick_for(&t.class, i) {
            t.walk.skip_silent_routing(&t.class, t.female);
            t.selected = 0;
        }
    }
}

/// Keep the HUD's proportions on any window shape. The layout is drawn for
/// 1280×720; `UiScale` scales its pixels without touching its anchors.
fn fit_ui(window: Query<&Window, With<PrimaryWindow>>, mut scale: ResMut<UiScale>) {
    let Ok(window) = window.single() else { return };
    let target = hud::hud_scale(window.width(), window.height());
    if (scale.0 - target).abs() > 0.001 {
        scale.0 = target;
    }
}

fn read_input(
    mut game: ResMut<Game>,
    picker: Option<Res<viewer::chooser::Picker>>,
    mut commands: Commands,
    mut players: Option<ResMut<TestPlayers>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    area: Option<Res<AreaMaterials>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    bodies: Query<(Entity, &Body)>,
    mut exit: MessageWriter<AppExit>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    pads: Query<&Gamepad>,
    time: Res<Time>,
) {
    let g = &mut *game;
    if g.creating {
        // The creator reads its own keys ([`creator::update`]).
        return;
    }
    if g.menu.open {
        menu_input(
            g,
            &keys,
            &mouse,
            &pads,
            &mut commands,
            players.as_deref_mut(),
            builder.as_deref_mut(),
            area.as_deref(),
            &bodies,
            &mut meshes,
            &mut materials,
            &mut images,
            &mut exit,
        );
        return;
    }
    if picker.is_some() {
        // While the area list is up, its keys are typing, not play: a filter
        // that reads "carrick" must not also walk the arena's placeholder.
        return;
    }
    if let Some(t) = &mut g.talk {
        let closed = talk_input(t, &keys, &pads);
        if closed || keys.just_pressed(KeyCode::Escape) {
            g.talk = None;
        }
        return;
    }
    for k in keys.get_just_pressed() {
        g.mapper.press(Source::Key(key_name(*k)));
    }
    for k in keys.get_just_released() {
        g.mapper.release(Source::Key(key_name(*k)));
    }
    for (b, i) in [
        (MouseButton::Left, 0),
        (MouseButton::Right, 1),
        (MouseButton::Middle, 2),
    ] {
        if mouse.just_pressed(b) {
            g.mapper.press(Source::Mouse(i));
        }
        if mouse.just_released(b) {
            g.mapper.release(Source::Mouse(i));
        }
    }
    let axis =
        |a: KeyCode, b: KeyCode| keys.pressed(b) as i32 as f32 - keys.pressed(a) as i32 as f32;
    g.mapper.key_movement(
        axis(KeyCode::KeyA, KeyCode::KeyD),
        axis(KeyCode::KeyS, KeyCode::KeyW),
    );
    if motion.delta != Vec2::ZERO {
        g.mapper.mouse_motion(motion.delta.x, motion.delta.y);
    }
    for pad in &pads {
        for b in pad.digital().get_just_pressed() {
            if let Some(p) = pad_button(*b) {
                g.mapper.press(Source::Pad(p));
            }
        }
        for b in pad.digital().get_just_released() {
            if let Some(p) = pad_button(*b) {
                g.mapper.release(Source::Pad(p));
            }
        }
        let get = |a: GamepadAxis| pad.get(a).unwrap_or(0.0);
        g.mapper.axis(PadAxis::LeftX, get(GamepadAxis::LeftStickX));
        g.mapper.axis(PadAxis::LeftY, get(GamepadAxis::LeftStickY));
        g.mapper
            .axis(PadAxis::RightX, get(GamepadAxis::RightStickX));
        // Stick up looks up; the rig's pitch takes "down" as positive, as the mouse gives it.
        g.mapper
            .axis(PadAxis::RightY, -get(GamepadAxis::RightStickY));
        g.mapper.axis(
            PadAxis::LeftTrigger,
            pad.get(GamepadButton::LeftTrigger2).unwrap_or(0.0),
        );
        g.mapper.axis(
            PadAxis::RightTrigger,
            pad.get(GamepadButton::RightTrigger2).unwrap_or(0.0),
        );
    }
    g.orbit = mouse.pressed(MouseButton::Right);
    let frame = g.mapper.finish(time.delta_secs());
    act(g, &frame);
    g.frame = frame;
    if g.menu.open {
        // The menu takes over: let go of everything held (running,
        // blocking, a held attack) as if each button were released.
        g.mapper.release_all();
        let released = g.mapper.finish(0.0);
        act(
            g,
            &Frame {
                released: released.released,
                ..default()
            },
        );
        g.movement = (0.0, 0.0);
    }
}

/// Keys and buttons while the options screen is open: they move through
/// it, or (rebinding) become the new binding. None reach the game.
#[allow(clippy::too_many_arguments)]
fn menu_input(
    g: &mut Game,
    keys: &ButtonInput<KeyCode>,
    mouse: &ButtonInput<MouseButton>,
    pads: &Query<&Gamepad>,
    commands: &mut Commands,
    mut players: Option<&mut TestPlayers>,
    mut builder: Option<&mut TestBodyBuilder>,
    area: Option<&AreaMaterials>,
    bodies: &Query<(Entity, &Body)>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    exit: &mut MessageWriter<AppExit>,
) {
    // Only presses after the rebind began count, not the one that began it.
    let awaiting = g.menu.awaiting.is_some();
    let mut navs = vec![];
    let mut captured = None;
    for k in keys.get_just_pressed() {
        let nav = match k {
            KeyCode::ArrowUp => Some(Nav::Up),
            KeyCode::ArrowDown => Some(Nav::Down),
            KeyCode::ArrowLeft => Some(Nav::Left),
            KeyCode::ArrowRight => Some(Nav::Right),
            KeyCode::Enter | KeyCode::NumpadEnter => Some(Nav::Select),
            KeyCode::Escape => Some(Nav::Back),
            _ => None,
        };
        match (awaiting, nav) {
            (true, Some(Nav::Back)) | (false, Some(_)) => navs.extend(nav),
            (true, _) => {
                captured = captured.or(Some((Source::Key(key_name(*k)), Modifiers::default())))
            }
            _ => {}
        }
    }
    if awaiting {
        for (b, i) in [
            (MouseButton::Left, 0),
            (MouseButton::Right, 1),
            (MouseButton::Middle, 2),
        ] {
            if mouse.just_pressed(b) {
                captured = captured.or(Some((Source::Mouse(i), Modifiers::default())));
            }
        }
    }
    for pad in pads {
        let lt = pad.get(GamepadButton::LeftTrigger2).unwrap_or(0.0) > 0.5;
        let rt = pad.get(GamepadButton::RightTrigger2).unwrap_or(0.0) > 0.5;
        for b in pad.digital().get_just_pressed() {
            let nav = match b {
                GamepadButton::DPadUp => Some(Nav::Up),
                GamepadButton::DPadDown => Some(Nav::Down),
                GamepadButton::DPadLeft => Some(Nav::Left),
                GamepadButton::DPadRight => Some(Nav::Right),
                GamepadButton::South => Some(Nav::Select),
                GamepadButton::East => Some(Nav::Back),
                GamepadButton::Start => Some(Nav::Back),
                _ => None,
            };
            if awaiting {
                // Start cancels a rebind; every other button can be bound.
                if *b == GamepadButton::Start {
                    navs.push(Nav::Back);
                } else if let Some(p) = pad_button(*b) {
                    captured = captured.or(Some((Source::Pad(p), Modifiers { lt, rt })));
                } else if *b == GamepadButton::RightTrigger2 {
                    captured = captured.or(Some((
                        Source::Pad(input::PadButton::RightTrigger),
                        Modifiers::default(),
                    )));
                }
            } else {
                navs.extend(nav);
            }
        }
    }
    if let Some((source, held)) = captured {
        g.menu.capture(source, held, &mut g.mapper.profiles);
    }
    let mut starting = false;
    for n in navs {
        match g.menu.nav(n, &mut g.mapper.profiles) {
            Outcome::Closed => {
                close_menu(g);
                return;
            }
            Outcome::StyleChanged => {
                let action = g.menu.action_style;
                set_style(g, action, true);
            }
            Outcome::PlayerChanged => {
                switch_test_player(
                    commands,
                    players.as_deref_mut(),
                    builder.as_deref_mut(),
                    area,
                    bodies,
                    g,
                    meshes,
                    materials,
                    images,
                );
            }
            Outcome::AreaChanged if !starting => {
                starting = spawn_bounty_hunter(g, players.as_deref());
                if starting {
                    exit.write(AppExit::Success);
                }
            }
            Outcome::AreaChanged => {}
            Outcome::OpenCreator => {
                close_menu(g);
                commands.insert_resource(creator::CreatorRequest);
                return;
            }
            Outcome::Stay => {}
        }
    }
}

/// Shows the options screen's chosen body at the player's feet and hides
/// whichever body carried `Body(PLAYER)` before, test model or placeholder.
fn switch_test_player(
    commands: &mut Commands,
    players: Option<&mut TestPlayers>,
    builder: Option<&mut TestBodyBuilder>,
    area: Option<&AreaMaterials>,
    bodies: &Query<(Entity, &Body)>,
    g: &mut Game,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) {
    let index = g.menu.player;
    let Some(players) = players else {
        g.menu.note = "Player models are only built in an area.".into();
        return;
    };
    if players.active == Some(index) {
        return;
    }
    let Some(slot) = players.slots.get(index) else {
        return;
    };
    let label = slot.label.clone();
    let record = slot.record.clone();
    let entity = match slot.body {
        Some(entity) => entity,
        None => {
            let (Some(builder), Some(area)) = (builder, area) else {
                g.menu.note = "Test models need an area the viewer has loaded.".into();
                return;
            };
            let TestBodyBuilder {
                catalog,
                sets,
                clip_names,
                library,
            } = builder;
            let Some(entity) = dress_player(
                commands,
                g,
                &area.install,
                catalog,
                sets,
                clip_names,
                library,
                meshes,
                materials,
                images,
                &record,
            ) else {
                g.menu.note = format!("Could not build {label}.");
                return;
            };
            players.slots[index].body = Some(entity);
            entity
        }
    };
    for (old, body) in bodies {
        if body.0 == PLAYER && old != entity {
            commands.entity(old).remove::<Body>();
            commands.entity(old).insert(Visibility::Hidden);
        }
    }
    let feet = g
        .world
        .unit(PLAYER)
        .map(|unit| to_bevy(unit.position))
        .unwrap_or(Vec3::ZERO);
    commands.entity(entity).insert((
        Body(PLAYER),
        Visibility::Inherited,
        Transform::from_translation(feet),
    ));
    players.active = Some(index);
    g.log.push(format!("player model: {label}"));
}

/// The area picker's keys: typing part of a name narrows the list, Backspace
/// erases a letter, up and down choose, PageUp and PageDown move a page, Home
/// and End go to the ends, and Enter loads the map the cursor is on. Loading
/// starts a second viewer with `OPENHERO_AREA` set and leaves, the way the
/// options screen starts the bounty hunter's ship. Esc clears the filter, and
/// quits once there is nothing to clear.
fn picker(
    picker: Option<ResMut<viewer::chooser::Picker>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(mut picker) = picker else { return };
    let g = &mut *game;
    for input in typed.read() {
        if input.state != ButtonState::Pressed {
            continue;
        }
        // A key that carries text has a character to add; Enter and Tab carry
        // control characters only, which the filter drops.
        if let Some(text) = &input.text {
            picker.type_text(text);
        }
    }
    if keys.just_pressed(KeyCode::Backspace) {
        picker.erase();
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        picker.step(-1);
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        picker.step(1);
    }
    if keys.just_pressed(KeyCode::PageUp) {
        picker.page(-1);
    }
    if keys.just_pressed(KeyCode::PageDown) {
        picker.page(1);
    }
    if keys.just_pressed(KeyCode::Home) {
        picker.first();
    }
    if keys.just_pressed(KeyCode::End) {
        picker.last();
    }
    if keys.just_pressed(KeyCode::Escape) && !picker.clear() {
        exit.write(AppExit::Success);
    }
    if (keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter))
        && let Some(area) = picker.chosen().cloned()
        && spawn_area(g, &area.id)
    {
        exit.write(AppExit::Success);
    }
}

/// Starts a second viewer in `id`'s area, carrying the body and clips this run
/// already had and no conversation, screenshot or model view over it. The
/// caller exits once this returns true.
fn spawn_area(g: &mut Game, id: &str) -> bool {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            g.log.push(format!("Could not find the viewer: {error}"));
            return false;
        }
    };
    let mut command = std::process::Command::new(exe);
    command.env("OPENHERO_AREA", id);
    if std::env::var_os("OPENHERO_CNV_TEXT").is_none() {
        command.env("OPENHERO_CNV_TEXT", "1");
    }
    if std::env::var_os("OPENHERO_CLASS").is_none() {
        command.env("OPENHERO_CLASS", "jedi_knight");
    }
    if std::env::var_os("OPENHERO_QUEST_STEP").is_none() {
        command.env("OPENHERO_QUEST_STEP", "1");
    }
    for key in [
        "OPENHERO_CNV",
        "OPENHERO_DEMO",
        "OPENHERO_DEMO_SHIP",
        "OPENHERO_MODEL",
        "OPENHERO_SHOT",
        "OPENHERO_SHOT_FRAME",
        "OPENHERO_SHOT_ACTION",
        "OPENHERO_SHOT_WALK",
        "OPENHERO_SHOT_RUN",
        "OPENHERO_SHOT_BACK",
        "OPENHERO_SHOT_STRAFE",
        "OPENHERO_SHOT_DIAGONAL",
        "OPENHERO_AIM",
        "OPENHERO_APPEARANCE",
    ] {
        command.env_remove(key);
    }
    match command.spawn() {
        Ok(_) => {
            g.log.push(format!("Opening area {id}"));
            true
        }
        Err(error) => {
            g.log.push(format!("Could not start the viewer: {error}"));
            false
        }
    }
}

/// Starts a second viewer in the bounty hunter's ship, carrying the chosen
/// body and class over. The caller exits once this returns true.
fn spawn_bounty_hunter(g: &mut Game, players: Option<&TestPlayers>) -> bool {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            g.menu.note = format!("Could not find the viewer: {error}");
            return false;
        }
    };
    let mut command = std::process::Command::new(exe);
    command.env("OPENHERO_AREA", BOUNTY_HUNTER_SHIP);
    command.env("OPENHERO_CLASS", "bounty_hunter");
    if let Some(record) = players.and_then(TestPlayers::record) {
        command.env("OPENHERO_PLAYER", record);
    }
    // The ship is a test scene, so it opens clean: no conversation, no demo
    // preset, no screenshot run carried in from the viewer that started it.
    for key in [
        "OPENHERO_CNV",
        "OPENHERO_DEMO",
        "OPENHERO_DEMO_SHIP",
        "OPENHERO_SHOT",
        "OPENHERO_SHOT_FRAME",
        "OPENHERO_SHOT_ACTION",
        "OPENHERO_SHOT_WALK",
        "OPENHERO_SHOT_RUN",
        "OPENHERO_SHOT_BACK",
        "OPENHERO_SHOT_STRAFE",
        "OPENHERO_SHOT_DIAGONAL",
        "OPENHERO_AIM",
        "OPENHERO_APPEARANCE",
    ] {
        command.env_remove(key);
    }
    match command.spawn() {
        Ok(_) => {
            g.menu.note = "Starting the bounty hunter ship...".into();
            true
        }
        Err(error) => {
            g.menu.note = format!("Could not start the viewer: {error}");
            false
        }
    }
}

fn close_menu(g: &mut Game) {
    g.menu.open = false;
    if std::mem::take(&mut g.menu.dirty) {
        save_profiles(g);
    }
}

/// The nearest conversational spawner anchor within interaction reach.
fn near_npc(g: &Game) -> Option<&Npc> {
    let me = g.world.unit(PLAYER)?;
    // The sim counts in centimetres.
    let reach = (viewer::tune::Talk::current().interact_reach * 100.0) as i64;
    g.npcs
        .iter()
        .filter(|n| n.conversation.is_some())
        .filter_map(|n| {
            let dx = i64::from(n.position[0]) - i64::from(me.position[0]);
            let dy = i64::from(n.position[1]) - i64::from(me.position[1]);
            let dz = i64::from(n.position[2]) - i64::from(me.position[2]);
            let d2 = dx * dx + dy * dy + dz * dz;
            (d2 <= reach * reach).then_some((d2, n))
        })
        .min_by_key(|(d2, _)| *d2)
        .map(|(_, n)| n)
}

/// The Interact action opens the nearest spawner's conversation when the
/// player is close enough. No name is assumed: the area load follows the
/// spawner -> NPC -> conversation fields and keeps the resulting spec.
fn interact(mut game: ResMut<Game>) {
    if !std::mem::take(&mut game.interact) {
        return;
    }
    if game.menu.open || game.talk.is_some() {
        return;
    }
    let Some(npc) = near_npc(&game).cloned() else {
        return;
    };
    open_npc_conversation(&mut game, &npc.name, npc.conversation.as_deref());
}

/// A frame's actions, as intents and camera changes.
fn act(g: &mut Game, f: &Frame) {
    for a in &f.pressed {
        match *a {
            // The action camera belongs to the action style.
            Action::ToggleActionCamera if g.world.rules.action => g.rig.toggle(),
            Action::Interact => g.interact = true,
            Action::Menu => g.menu.toggle(),
            Action::Rotation => press(g, Press::Rotation),
            Action::Attack => g.repeat.press(),
            Action::Slot { bar, slot } => {
                // Keyboard bar 0 has 12 slots; the pad's bars have 4 each.
                let i = if bar == 0 {
                    slot as usize
                } else {
                    bar as usize * 4 + slot as usize
                };
                if let Some(name) = DEMO_SLOTS.get(i) {
                    press(g, Press::Ability(ability(name)));
                }
            }
            Action::TargetNext | Action::TargetPrevious | Action::TargetNearest => {
                let me = g
                    .world
                    .unit(PLAYER)
                    .map_or([0.0; 3], |u| u.position.map(|v| v as f32));
                let step = if *a == Action::TargetPrevious { -1 } else { 1 };
                let current = if *a == Action::TargetNearest {
                    None
                } else {
                    g.soft.current
                };
                let t = targeting::cycle(me, &candidates(&g.world), current, 4_000.0, step);
                g.soft.current = t;
                g.queued.push(Intent::SetTarget(t));
            }
            Action::LockTarget => g.soft.toggle_lock(),
            Action::ClearTarget => {
                g.soft.current = None;
                g.soft.locked = false;
                g.queued.push(Intent::SetTarget(None));
            }
            Action::Dodge => {
                let (x, y) = if g.movement == (0.0, 0.0) {
                    camera_relative(0.0, -1.0, g.rig.yaw)
                } else {
                    g.movement
                };
                g.queued.push(Intent::Dodge { x, y });
            }
            Action::Jump => g.queued.push(Intent::Jump),
            Action::Sprint => {
                g.sprinting = !g.sprinting;
                g.log.push(
                    if g.sprinting {
                        "sprint on"
                    } else {
                        "sprint off"
                    }
                    .into(),
                );
            }
            // In the classic camera the right mouse button orbits; it only
            // blocks in the action camera (Q blocks in both).
            Action::Block if !(g.rig.mode == Mode::Classic && g.orbit) => {
                g.queued.push(Intent::Block(true))
            }
            _ => {}
        }
    }
    for a in &f.released {
        match *a {
            Action::Attack => g.repeat.release(),
            Action::Block => g.queued.push(Intent::Block(false)),
            _ => {}
        }
    }
    if g.rig.mode == Mode::Action {
        g.rig.cursor_free = f.held.contains(&Action::ShowCursor);
    }
    let from_pad = f.last_device == Device::Gamepad;
    g.rig.look(f.look.0, f.look.1, g.orbit, from_pad);
    g.movement = camera_relative(f.movement.0, f.movement.1, g.rig.yaw);
}

/// When the player is next free to use an ability on the GCD: the end of
/// the global cooldown or of a cast, whichever is later.
fn busy_until(w: &World) -> u64 {
    w.unit(PLAYER).map_or(0, |u| {
        u.gcd_until.max(u.caster.activating.map_or(0, |a| a.ends))
    })
}

/// A press, through the ability queue: used now if free, held if the GCD
/// is about to end.
fn press(g: &mut Game, p: Press) {
    let (now, busy) = (g.world.now, busy_until(&g.world));
    if let Some(p) = g.queue.press(p, now, busy) {
        fire(g, p);
    }
}

fn fire(g: &mut Game, p: Press) {
    let ability = match p {
        Press::Ability(a) => Some(a),
        Press::Rotation => g.rotation.next(&g.world.view(PLAYER)),
    };
    if let Some(ability) = ability {
        let aim = aim_for(g, ability);
        g.queued.push(Intent::Use { ability, aim });
    }
}

/// Where an ability goes. The classic camera: the current target. The
/// action camera: a locked target, or the reticle's target if it is in the
/// ability's reach, else straight ahead, where it may strike something on
/// the way or nothing at all.
fn aim_for(g: &Game, ability: AbilityId) -> Aim {
    if g.rig.mode == Mode::Classic {
        return Aim::None;
    }
    let w = &g.world;
    let reach = w.ability(ability).map_or(0, |a| a.range) as i64;
    let in_reach = |t: EntityId| {
        let (Some(me), Some(u)) = (w.unit(PLAYER), w.unit(t)) else {
            return false;
        };
        let d: i64 = (0..3)
            .map(|i| ((me.position[i] - u.position[i]) as i64).pow(2))
            .sum();
        u.alive() && d <= reach * reach
    };
    match g.soft.current {
        Some(t) if g.soft.locked => Aim::Target(t),
        Some(t) if in_reach(t) => Aim::Target(t),
        _ => {
            let (s, c) = g.rig.yaw.sin_cos();
            Aim::Facing([s, c, 0.0])
        }
    }
}

fn candidates(w: &World) -> Vec<Candidate> {
    w.units
        .iter()
        .filter(|u| u.alive())
        .map(|u| Candidate {
            id: u.id,
            // The chest, not the feet: what the reticle is aimed at.
            position: [
                u.position[0] as f32,
                u.position[1] as f32,
                u.position[2] as f32 + 100.0,
            ],
            hostile: u.hostile,
            visible: true,
        })
        .collect()
}

/// The action camera's reticle picks the target, every frame.
fn aim(mut game: ResMut<Game>, walk: Res<Walk>) {
    let g = &mut *game;
    if g.rig.mode != Mode::Action {
        return;
    }
    let feet = walk.feet(&g.world).unwrap_or(Vec3::ZERO);
    let (eye, _, _) = camera_view(&g.rig, feet, &walk.collision);
    let before = g.soft.current;
    let now = g
        .soft
        .update(from_bevy(eye), g.rig.forward(), &candidates(&g.world));
    if now != before {
        g.queued.push(Intent::SetTarget(now));
    }
}

/// One sim tick: queued intents, movement, hold-to-attack, respawns.
fn step(
    mut game: ResMut<Game>,
    mut walk: ResMut<Walk>,
    time: Res<Time<Fixed>>,
    pending: Option<Res<PendingAreaBuild>>,
    mut asks: ResMut<driven::Asks>,
    locked: Res<driven::PlayerLocked>,
) {
    if pending.is_some() {
        return;
    }
    let g = &mut *game;
    if g.talk.is_some() {
        return;
    }
    let (now, busy) = (g.world.now, busy_until(&g.world));
    // Where the sim has the player, to hand the area the step it takes.
    let before = g.world.unit(PLAYER).map(|u| u.position);
    // And every foe the area placed, for theirs.
    let foes_before: Vec<(EntityId, [i32; 3])> = walk
        .foes
        .keys()
        .filter_map(|id| g.world.unit(*id).map(|u| (*id, u.position)))
        .collect();
    if let Some(p) = g.queue.ready(now, busy) {
        fire(g, p);
    }
    let mut intents: Vec<(EntityId, Intent)> = g.queued.drain(..).map(|i| (PLAYER, i)).collect();
    // A full-body attack, a hard landing or a death holds the player still.
    if g.movement != (0.0, 0.0) && !locked.0 {
        intents.push((
            PLAYER,
            Intent::Move {
                x: g.movement.0,
                y: g.movement.1,
            },
        ));
    }
    let attack_aim = aim_for(g, ability(BASIC_ATTACK));
    let ready = g
        .world
        .check_aim(PLAYER, ability(BASIC_ATTACK), attack_aim)
        .is_ok();
    // A button press this tick goes first; the held attack waits for the next GCD.
    let pressed_use = intents.iter().any(|(_, i)| matches!(i, Intent::Use { .. }));
    if g.repeat.tick(ready && !pressed_use) {
        intents.push((
            PLAYER,
            Intent::Use {
                ability: ability(BASIC_ATTACK),
                aim: attack_aim,
            },
        ));
    }
    // Using an ability on a target turns you to face it.
    let aimed_at = intents.iter().find_map(|(_, i)| match i {
        Intent::Use {
            aim: Aim::Target(t),
            ..
        } => Some(*t),
        Intent::Use { aim: Aim::None, .. } => g.world.unit(PLAYER).and_then(|u| u.target),
        _ => None,
    });
    if let (Some(me), Some(t)) = (g.world.unit(PLAYER), aimed_at.and_then(|t| g.world.unit(t))) {
        let to = |p: [i32; 3]| p.map(|v| v as f32);
        g.facing = targeting::face_yaw(to(me.position), to(t.position));
    }
    let jumping = intents.iter().any(|(_, i)| matches!(i, Intent::Jump));
    // SWTOR Sprint adds +35% speed out of combat and suspends back to base run
    // speed while any living hostile enemy has the player engaged.
    let in_combat = g
        .world
        .units
        .iter()
        .any(|u| u.hostile && u.alive() && u.target == Some(PLAYER));
    if let Some(me) = g.world.units.iter_mut().find(|u| u.id == PLAYER) {
        me.speed = if g.sprinting && !in_combat {
            sim::SPRINT_SPEED
        } else {
            sim::BASE_RUN_SPEED
        };
    }
    g.world.step(&intents);
    // The sim moves the player in the plane; the area decides how much of
    // that it allows, and where the floor is under the feet.
    if let Some(at) = g.world.unit(PLAYER).map(|u| u.position) {
        let here = to_bevy(at);
        if walk.collision.is_empty() {
            walk.motion.feet = bevy_to_area(here);
        } else {
            let delta = here - to_bevy(before.unwrap_or(at));
            if delta.length() > 2.0 {
                // A respawn or a teleport: the capsule goes with it.
                walk.motion = viewer::collision::Motion {
                    feet: bevy_to_area(here),
                    ..Default::default()
                };
            } else {
                if jumping {
                    walk.jump();
                }
                walk.step(delta, time.delta_secs());
            }
            if let Some(me) = g.world.units.iter_mut().find(|u| u.id == PLAYER) {
                // Keep all three coordinates (including capsule floor height in
                // centimetres) in sync so `near_npc` works across decks/stairs.
                me.position[0] = (walk.motion.feet.x * 100.0).round() as i32;
                me.position[1] = (-walk.motion.feet.z * 100.0).round() as i32;
                me.position[2] = (walk.motion.feet.y * 100.0).round() as i32;
            }
        }
    }
    // Each placed foe's step goes through its own capsule, so it walks on the
    // floor and around walls instead of through them.
    {
        let Walk {
            collision,
            body,
            foes,
            ..
        } = &mut *walk;
        for (id, was) in foes_before {
            let (Some(fw), Some(u)) = (
                foes.get_mut(&id),
                g.world.units.iter_mut().find(|u| u.id == id),
            ) else {
                continue;
            };
            let delta = to_bevy(u.position) - to_bevy(was);
            if delta.length() > 2.0 {
                // A respawn: the capsule goes home with it.
                fw.motion = viewer::collision::Motion {
                    feet: bevy_to_area(to_bevy(u.position)),
                    ..Default::default()
                };
            } else {
                collision.step(body, &mut fw.motion, bevy_to_area(delta), time.delta_secs());
            }
            fw.moving = Vec3::new(delta.x, 0.0, delta.z).length() > 1e-3;
            let feet = area_to_bevy(fw.motion.feet);
            u.position = viewer::from_bevy(feet).map(|x| x.round() as i32);
        }
    }
    let now = g.world.now;
    driven::asks_from_events(&g.world.events, &mut asks);
    for e in g.world.events.clone() {
        let line = match e {
            Event::Used { ability, .. } => format!("used {}", name_of(ability)),
            Event::Refused { ability, why, .. } => format!("{} refused: {why:?}", name_of(ability)),
            Event::Hit {
                on,
                ability,
                amount,
                critical,
                shielded,
                ..
            } => format!(
                "{} hit #{} for {}{}{}",
                name_of(ability),
                on.0,
                amount / 100,
                if critical { " (critical)" } else { "" },
                if shielded { " (shielded)" } else { "" }
            ),
            Event::Healed {
                on,
                ability,
                amount,
                critical,
                ..
            } => format!(
                "{} healed #{} for {}{}",
                name_of(ability),
                on.0,
                amount / 100,
                if critical { " (critical)" } else { "" }
            ),
            Event::Defended { on, ability, .. } => {
                format!("{} defended by #{}", name_of(ability), on.0)
            }
            Event::Resisted { on, ability, .. } => {
                format!("{} resisted by #{}", name_of(ability), on.0)
            }
            Event::CastBroken { by, ability } => {
                format!("#{} {} broken off", by.0, name_of(ability))
            }
            Event::Whiffed { ability, .. } => format!("{} hit nothing", name_of(ability)),
            Event::Blocked {
                on,
                ability,
                amount,
                ..
            } => {
                format!(
                    "#{} BLOCKED {} ({} got through)",
                    on.0,
                    name_of(ability),
                    amount / 100
                )
            }
            Event::Staggered { who, .. } => format!("#{} STAGGERED", who.0),
            Event::Interrupted { who, ability, .. } => {
                format!("#{} INTERRUPTED: {} locked out", who.0, name_of(ability))
            }
            Event::Died { who } => {
                g.respawn.push((who, now + 5_000));
                if g.soft.current == Some(who) {
                    g.soft.current = None;
                    g.soft.locked = false;
                }
                if who == PLAYER {
                    "you were defeated: back in 5 s".to_string()
                } else {
                    format!("#{} defeated", who.0)
                }
            }
        };
        g.log.push(line);
    }
    let keep = g.log.len().saturating_sub(6);
    g.log.drain(..keep);
    let due: Vec<EntityId> = g
        .respawn
        .iter()
        .filter(|(_, at)| *at <= now)
        .map(|(w, _)| *w)
        .collect();
    g.respawn.retain(|(_, at)| *at > now);
    for who in due {
        if let Some(u) = g.world.units.iter_mut().find(|u| u.id == who) {
            u.hp = u.max_hp;
            u.target = None;
            u.blocking = false;
            // Back where it started: its post, or the arena's centre.
            u.position = u.brain.as_ref().map_or([0, 0, 0], |b| b.home);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync(
    mut game: ResMut<Game>,
    time: Res<Time>,
    walk: Res<Walk>,
    cutscene: Res<CutsceneState>,
    creating: Option<Res<creator::CreatorScreen>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut bodies: Query<
        (
            &Body,
            &Tint,
            &mut Transform,
            &mut Visibility,
            Option<&AnimatedBody>,
            Option<&SkinnedBody>,
        ),
        Without<MainCamera>,
    >,
    mut camera: Query<&mut Transform, (With<MainCamera>, Without<Body>, Without<TargetMarker>)>,
    mut projection: Query<&mut Projection, With<MainCamera>>,
    mut marker: Query<
        (&mut Transform, &mut Visibility),
        (
            With<TargetMarker>,
            Without<Body>,
            Without<MainCamera>,
            Without<PlaceableMarker>,
        ),
    >,
    mut placeable_markers: Query<
        &mut Visibility,
        (With<PlaceableMarker>, Without<Body>, Without<TargetMarker>),
    >,
) {
    let g = &mut *game;
    let moving = g.movement != (0.0, 0.0);
    if g.talk.is_none() {
        if g.rig.character_follows(moving) && g.rig.mode == Mode::Action {
            g.facing = g.rig.yaw;
        } else if moving {
            g.facing = g.movement.0.atan2(g.movement.1);
        }
    }
    let feet = walk.feet(&g.world).unwrap_or(Vec3::ZERO);
    // A conversation films itself from its cutscene director's camera shot
    // (or the older stage fallback when no director shot exists), and the
    // player's camera takes over again when it closes.
    let director_shot = g
        .talk
        .as_ref()
        .and_then(|t| t.director.as_ref())
        .and_then(|d| d.shot);
    let legacy_shot = g.talk.as_ref().and_then(|t| {
        let (shot, started) = t.shot.as_ref()?;
        Some(shot.pose_at(time.elapsed_secs() - started))
    });
    // The creator films the character from in front, so the body is never
    // hidden for first person while it is open.
    let filming =
        director_shot.is_some() || legacy_shot.is_some() || g.talk.is_some() || creating.is_some();
    let (eye, look, head) = camera_view(&g.rig, feet, &walk.collision);
    let first_person = head && !filming;
    for (body, tint, mut t, mut vis, animated, skinned) in &mut bodies {
        let Some(u) = g.world.unit(body.0) else {
            continue;
        };
        // A capsule is centred on the body; a skeleton root stands at the
        // feet, where its joint blocks already carry the height. During a
        // cutscene the player stands on the stage's PC mark; otherwise the
        // area's collision places the feet.
        let lift = if animated.is_some() || skinned.is_some() {
            0.0
        } else {
            0.9
        };
        let at = if u.id == PLAYER {
            cutscene
                .player_pose
                .map_or(feet, |pose| Vec3::from(pose.position))
        } else if let Some(fw) = walk.foes.get(&u.id) {
            area_to_bevy(fw.motion.feet)
        } else {
            to_bevy(u.position)
        };
        t.translation = at + Vec3::Y * lift;
        if u.id == PLAYER {
            if let Some(pose) = cutscene.player_pose {
                t.rotation = Quat::from_rotation_y(pose.model_yaw());
            } else {
                // The character models face +Z in their rest pose, while the
                // sim's facing and the camera measure forward as -Z.
                t.rotation = Quat::from_rotation_y(-g.facing + std::f32::consts::PI);
            }
        } else if let Some(goal) = u.target.and_then(|t| g.world.unit(t))
            && u.alive()
        {
            let to = |p: [i32; 3]| p.map(|v| v as f32);
            // A dressed body faces +Z at rest, as the player's does.
            let turn = if skinned.is_some() {
                std::f32::consts::PI
            } else {
                0.0
            };
            t.rotation = Quat::from_rotation_y(
                -targeting::face_yaw(to(u.position), to(goal.position)) + turn,
            );
        }
        let colour = match state(&g.world, u) {
            State::Staggered => Color::srgb(0.55, 0.55, 0.6),
            State::WindingUp => Color::srgb(1.0, 0.55, 0.1),
            State::ForceCast => Color::srgb(0.65, 0.3, 0.95),
            State::Blocking => Color::srgb(0.7, 0.85, 1.0),
            State::Normal => tint.1,
        };
        if let Some(mut m) = materials.get_mut(&tint.0)
            && m.base_color != colour
        {
            m.base_color = colour;
        }
        // In first person the player's own body is in the camera's way. A
        // dressed body stays on show while dead, so its death clip and pose
        // can be seen; the shapes vanish as before.
        let shown = u.alive() || skinned.is_some();
        *vis = if shown && !(u.id == PLAYER && first_person) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    let mut fov = 0.0;
    if let Some(screen) = creating.as_deref() {
        if let Ok(mut c) = camera.single_mut() {
            *c = screen.camera(feet);
        }
    } else if let Some(shot) = director_shot {
        let turn = viewer::model::bevy_turn(shot.rotation);
        if let Ok(mut c) = camera.single_mut() {
            *c = Transform::from_translation(Vec3::from(shot.eye)).with_rotation(turn);
        }
        fov = shot.fov_degrees;
    } else if let Some(pose) = legacy_shot {
        let (eye, turn, shot_fov) = talk_camera(&pose);
        if let Ok(mut c) = camera.single_mut() {
            *c = Transform::from_translation(eye).with_rotation(turn);
        }
        fov = shot_fov;
    } else if let Ok(mut c) = camera.single_mut() {
        *c = Transform::from_translation(eye).looking_at(look, Vec3::Y);
    }
    if let Ok(mut p) = projection.single_mut() {
        set_fov(&mut p, fov);
    }
    let target = g
        .world
        .unit(PLAYER)
        .and_then(|u| u.target)
        .and_then(|t| g.world.unit(t))
        .filter(|t| t.alive());
    if let Ok((mut t, mut vis)) = marker.single_mut() {
        match target {
            Some(u) => {
                t.translation = to_bevy(u.position) + Vec3::Y * 0.03;
                *vis = Visibility::Visible;
            }
            None => *vis = Visibility::Hidden,
        }
    }
    let placeable_vis = if g.talk.is_some() {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut vis in &mut placeable_markers {
        if *vis != placeable_vis {
            *vis = placeable_vis;
        }
    }
}

/// A conversation shot's vertical field of view, in degrees (0 when the
/// mark stored none, which keeps the viewer's own).
fn set_fov(projection: &mut Projection, degrees: f32) {
    let want = if degrees > 1.0 {
        degrees.to_radians()
    } else {
        FOV_Y.to_radians()
    };
    if let Projection::Perspective(p) = projection
        && (p.fov - want).abs() > 1e-4
    {
        p.fov = want;
    }
}

enum State {
    Normal,
    Staggered,
    /// Winding up a blow that blocking turns into a stagger.
    WindingUp,
    /// Casting something unblockable that an interrupt stops.
    ForceCast,
    Blocking,
}

fn state(w: &World, u: &sim::Unit) -> State {
    if u.staggered(w.now) {
        return State::Staggered;
    }
    if u.blocking {
        return State::Blocking;
    }
    let casting = u
        .caster
        .activating
        .and_then(|a| w.abilities.get(a.ability as usize));
    match casting {
        Some(d) if d.defence == Defence::Staggers => State::WindingUp,
        Some(d) if d.interruptible => State::ForceCast,
        _ => State::Normal,
    }
}

/// Enemies about to land something on the player, and the answer to each.
fn threats(w: &World) -> Vec<String> {
    w.units
        .iter()
        .filter(|u| u.alive() && u.hostile && u.target == Some(PLAYER))
        .filter_map(|u| {
            let a = u.caster.activating?;
            let d = w.abilities.get(a.ability as usize)?;
            let answer = match (w.rules.action, d.defence) {
                (_, _) if d.interruptible => "INTERRUPT (Kick) or get away",
                (true, Defence::Staggers) => "BLOCK to stagger it",
                (true, Defence::Blockable) => "block",
                _ => "get out of reach",
            };
            Some(format!(
                "!! #{} {} {}%  -> {answer}",
                u.id.0,
                name_of(d.id),
                u.caster.bar(w.now).unwrap_or(0) / 10
            ))
        })
        .collect()
}

fn percent(value: i64, max: i64) -> u32 {
    if max <= 0 {
        return 0;
    }
    ((value as f32 / max as f32) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32
}

fn short_name(name: &str) -> String {
    name.strip_prefix("demo.")
        .or_else(|| name.strip_prefix("foe."))
        .unwrap_or(name)
        .to_string()
}

/// The player and the target, as SWTOR's own HUD shows them.
#[cfg(feature = "flash_hud")]
fn flash_feed(g: &Game) -> flash::Feed {
    let w = &g.world;
    let Some(me) = w.unit(PLAYER) else {
        return flash::Feed::default();
    };
    let unit = |u: &sim::Unit, distance: Option<f64>| flash::Unit {
        sim_id: u.id.0 as u64,
        name: unit_name(u, &g.foe_names),
        level: 1,
        hp: (u.hp as f64 / 100.0).round(),
        max_hp: (u.max_hp as f64 / 100.0).round(),
        resource: (u.resource.current as f64 / 100.0).round(),
        max_resource: (u.resource.max as f64 / 100.0).round(),
        npc: u.id != PLAYER,
        // An empty string reaches the HUD as null, which it prints; a space
        // leaves the line blank until the viewer knows the class.
        class: if u.hostile {
            "Enemy".into()
        } else {
            " ".into()
        },
        distance,
    };
    let target = me
        .target
        .and_then(|t| w.unit(t))
        .filter(|t| t.alive())
        .map(|t| unit(t, Some(f64::from(hud::distance(me.position, t.position)))));
    flash::Feed {
        player: Some(unit(me, None)),
        target,
    }
}

fn unit_name(u: &sim::Unit, foes: &std::collections::HashMap<EntityId, String>) -> String {
    if u.id == PLAYER {
        "You".into()
    } else if let Some(name) = foes.get(&u.id) {
        name.clone()
    } else if u.hostile {
        format!("Practice droid #{}", u.id.0)
    } else {
        format!("Unit #{}", u.id.0)
    }
}

/// Timed buffs or debuffs on one character, as one short line.
fn effects_line(w: &World, who: EntityId) -> String {
    let mut listed: Vec<String> = w
        .buffs
        .running
        .iter()
        .filter(|b| b.target == who.0)
        .filter_map(|b| {
            let a = w.abilities.get(b.ability as usize)?;
            let left = b.ends.saturating_sub(w.now) as f32 / 1000.0;
            let stacks = if b.stacks > 1 {
                format!(" x{}", b.stacks)
            } else {
                String::new()
            };
            Some(format!("{} {left:.1}s{stacks}", short_name(&name_of(a.id))))
        })
        .collect();
    listed.sort();
    listed.join("   ")
}

/// A cast or channel now running, for the player's or a target's bar.
fn cast_of(w: &World, u: &sim::Unit) -> Option<hud::Cast> {
    let a = u.caster.activating?;
    let def = w.abilities.get(a.ability as usize)?;
    let total = a.ends.saturating_sub(a.started).max(1);
    let elapsed = w.now.saturating_sub(a.started).min(total);
    let kind = if u.id == PLAYER {
        hud::CastKind::Player
    } else if a.interruptible {
        hud::CastKind::Interruptible
    } else {
        hud::CastKind::Unavoidable
    };
    Some(hud::Cast {
        name: short_name(&name_of(def.id)),
        percent: ((elapsed * 100) / total).min(100) as u32,
        left: hud::seconds(a.ends.saturating_sub(w.now)),
        kind,
    })
}

fn slot_model(g: &Game, id: AbilityId, action: Action, suggestion: Option<AbilityId>) -> hud::Slot {
    let w = &g.world;
    let me = w.unit(PLAYER);
    let def = w.ability(id);
    let state = match w.check(PLAYER, id, me.and_then(|m| m.target)) {
        Err(Refusal::Cooling | Refusal::Locked) => hud::SlotState::Cooling,
        Err(Refusal::Cost) => hud::SlotState::Unaffordable,
        Err(Refusal::OutOfRange) => hud::SlotState::OutOfRange,
        Err(Refusal::Gcd | Refusal::Busy) => hud::SlotState::Gcd,
        _ => hud::SlotState::Ready,
    };
    let cooldown = me.and_then(|m| {
        let idx = w.abilities.iter().position(|a| a.id == id)? as u32;
        match m.caster.ready_at(idx, w.now)? {
            Refused::Cooling { ready_at } | Refused::Locked { until: ready_at } => {
                let left = ready_at.saturating_sub(w.now);
                Some((left, def.map_or(left, |d| d.cooldown.max(left))))
            }
            Refused::Busy => None,
        }
    });
    let pad = g.frame.last_device == Device::Gamepad;
    let profile = if pad { PAD } else { KEYBOARD };
    let key = bound(&g.mapper.profiles[profile], action)
        .split(',')
        .next()
        .unwrap_or("-")
        .trim()
        .to_string();
    hud::Slot {
        key,
        name: short_name(&name_of(id)),
        cost: def.map_or(0, |d| d.cost / 100),
        cooldown,
        state,
        suggested: suggestion == Some(id),
    }
}

fn controls_text(action: bool, pad: bool) -> &'static str {
    match (action, pad) {
        (true, true) => {
            "Pad: L stick move, R stick look, RT hold attack, A/B/X/Y abilities (LT: blast, kick), \
             LB block, D-pad up rotation, R stick click lock, D-pad L/R targets, RB dodge, View camera"
        }
        (true, false) => {
            "Keys: WASD move, left mouse hold attack, 1-5 abilities, 6 kick, R rotation, Q or right \
             mouse block, Tab target, V action camera, Shift dodge. Esc: options"
        }
        (false, true) => {
            "Pad: L stick move, R stick look, A/B/X/Y abilities (LT, RT, both: more bars), \
             D-pad up rotation, bumpers target. Menu: options (combat style)"
        }
        (false, false) => {
            "Keys: WASD move, right mouse look, 1-6 abilities (6 kick), Tab target, \
             R one-button rotation. Esc: options (combat style)"
        }
    }
}

/// What the HUD draws this frame, from the sim and the viewer's own state.
fn build_hud(g: &Game, picker: Option<&viewer::chooser::Picker>) -> hud::Model {
    let w = &g.world;
    let pad = g.frame.last_device == Device::Gamepad;
    let mut m = hud::Model::default();
    let Some(me) = w.unit(PLAYER) else {
        return m;
    };
    m.hp_percent = percent(me.hp, me.max_hp);
    m.hp_text = format!("{}%", m.hp_percent);
    m.resource_percent = percent(me.resource.current, me.resource.max);
    m.resource_text = format!(
        "Resource   {:.0} / {:.0}",
        me.resource.current as f32 / 100.0,
        me.resource.max as f32 / 100.0
    );
    m.player_buffs = effects_line(w, PLAYER);
    m.state = match state(w, me) {
        State::Blocking => "BLOCKING".into(),
        State::Staggered => "STAGGERED".into(),
        _ => String::new(),
    };

    let target = me.target.and_then(|t| w.unit(t)).filter(|t| t.alive());
    m.target = target.map(|t| hud::Target {
        name: unit_name(t, &g.foe_names),
        hp_percent: percent(t.hp, t.max_hp),
        hp_text: format!("{}%", percent(t.hp, t.max_hp)),
        locked: g.soft.locked,
        distance: format!("{:.0} m", hud::distance(me.position, t.position)),
        cast: cast_of(w, t),
        debuffs: effects_line(w, t.id),
    });

    m.cast = cast_of(w, me).or_else(|| {
        let left = me.gcd_until.saturating_sub(w.now);
        (left > 0).then(|| {
            let total = sim::GCD.max(1);
            hud::Cast {
                name: "Global cooldown".into(),
                percent: (((total.saturating_sub(left)) * 100) / total).min(100) as u32,
                left: hud::seconds(left),
                kind: hud::CastKind::Gcd,
            }
        })
    });

    let suggestion = g.rotation.next(&w.view(PLAYER));
    let mut slots = Vec::with_capacity(hud::SLOTS);
    for (i, name) in DEMO_SLOTS.iter().enumerate() {
        slots.push(slot_model(
            g,
            ability(name),
            Action::Slot {
                bar: 0,
                slot: i as u8,
            },
            suggestion,
        ));
    }
    slots.push(slot_model(
        g,
        ability(BASIC_ATTACK),
        Action::Attack,
        suggestion,
    ));
    m.slots = slots;
    m.threats = threats(w);
    m.log = g.log.iter().rev().take(6).rev().cloned().collect();
    m.help = controls_text(w.rules.action, pad).into();
    let interact_key = bound(
        &g.mapper.profiles[if pad { PAD } else { KEYBOARD }],
        Action::Interact,
    )
    .split(',')
    .next()
    .unwrap_or("-")
    .trim()
    .to_string();
    m.interact = near_npc(g).map(|npc| format!("{interact_key}   Talk to {}", npc.name));

    let mode = match g.rig.mode {
        Mode::Classic => "Classic (tab targeting)",
        Mode::Action => "Action (reticle targeting)",
    };
    m.status.push(format!(
        "{}  |  {}",
        mode,
        if pad { "gamepad" } else { "keyboard & mouse" }
    ));
    if !g.caption.is_empty() {
        m.status.push(g.caption.clone());
    }
    m.status.push(format!(
        "Rotation suggests: {}",
        suggestion.map_or_else(|| "(waiting)".to_string(), |a| short_name(&name_of(a)))
    ));
    if !m.state.is_empty() {
        m.status.push(m.state.clone());
    }
    let quests: Vec<String> = w
        .quests
        .iter()
        .take(4)
        .map(|(q, p)| match p {
            sim::quests::Progress::At(s) => format!("{q:016x} step {s}"),
            sim::quests::Progress::Done => format!("{q:016x} done"),
        })
        .collect();
    if !quests.is_empty() {
        m.status.push(format!("Quests: {}", quests.join(", ")));
    }
    m.talk = g.talk.as_ref().map(Talk::scene);
    m.fade_alpha = g.talk.as_ref().map_or(0.0, Talk::fade_alpha);
    m.subtitle = g.menu.subtitle;
    m.menu = g.menu.open.then(|| hud::Menu {
        rows: g.menu.lines(&g.mapper.profiles),
    });
    m.picker = picker.map(|p| hud::PickList {
        title: p.title(),
        rows: p.lines(),
        hint: "Type part of a name to filter, Backspace erases a letter.\n\
Up/Down move, PageUp/PageDown jump 16, Home/End ends, Enter loads, Esc clears or quits"
            .into(),
    });
    m
}

#[allow(clippy::too_many_arguments)]
fn hud(
    game: Res<Game>,
    picker: Option<Res<viewer::chooser::Picker>>,
    mut text: Query<(&hud::Part, &mut Text)>,
    mut node: Query<(&hud::Part, &mut Node)>,
    mut background: Query<(&hud::Part, &mut BackgroundColor)>,
    mut border: Query<(&hud::Part, &mut BorderColor)>,
    mut visibility: Query<(&hud::Part, &mut Visibility)>,
    mut colour: Query<(&hud::Part, &mut TextColor)>,
    mut fonts: Query<(&hud::Part, &mut TextFont)>,
    mut reticle: Query<&mut Visibility, (With<Reticle>, Without<hud::Part>)>,
    creating: Option<Res<creator::CreatorScreen>>,
    #[cfg(feature = "flash_hud")] feed: Option<ResMut<flash::Feed>>,
) {
    let g = &*game;
    #[cfg(feature = "flash_hud")]
    if let Some(mut feed) = feed {
        let next = flash_feed(g);
        if *feed != next {
            *feed = next;
        }
    }
    let mut model = build_hud(g, picker.as_deref());
    model.creator = creating.as_deref().map(creator::CreatorScreen::panel);
    hud::apply(
        &model,
        &mut text,
        &mut node,
        &mut background,
        &mut border,
        &mut visibility,
        &mut colour,
        &mut fonts,
    );
    if let Ok(mut v) = reticle.single_mut() {
        *v = if g.rig.mode == Mode::Action && !g.menu.open && !g.creating && g.talk.is_none() {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
}

fn cursor(game: Res<Game>, mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    let Ok(mut c) = windows.single_mut() else {
        return;
    };
    let grab = game.rig.mode == Mode::Action
        && !game.rig.cursor_free
        && !game.menu.open
        && !game.creating
        && game.talk.is_none();
    let (mode, visible) = if grab {
        (CursorGrabMode::Locked, false)
    } else {
        (CursorGrabMode::None, true)
    };
    if c.grab_mode != mode {
        c.grab_mode = mode;
    }
    if c.visible != visible {
        c.visible = visible;
    }
}

#[derive(Resource)]
struct Shot {
    path: String,
    frame: u32,
    /// The frame the screenshot is taken at. `OPENHERO_SHOT_FRAME` moves it,
    /// which is how a still of the opening view is taken.
    at: u32,
    /// When frame 60 began, and the processor time used by then, for the
    /// averages printed at the shot.
    started: Option<(std::time::Instant, Option<f32>)>,
}

/// `frame_007.png` for a numbered frame of a sequence, keeping the extension.
fn numbered(path: &str, index: u32) -> String {
    let (stem, extension) = match path.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (path, String::new()),
    };
    format!("{stem}_{index:03}{extension}")
}

/// The processor time this process has used, in seconds, from Linux's
/// `/proc/self/stat`. `None` elsewhere.
fn cpu_seconds() -> Option<f32> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // The command name may hold spaces, so the fields are counted from the
    // closing bracket after it; user and system time are fields 14 and 15.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let user: f32 = fields.get(11)?.parse().ok()?;
    let system: f32 = fields.get(12)?.parse().ok()?;
    // Linux counts them in ticks of 1/100 s on every common configuration.
    Some((user + system) / 100.0)
}

/// `OPENHERO_TALK_PICKS=1,2,...`: a screenshot run moves an open
/// conversation on by itself, once every 90 frames (1.5 s at 60 frames a
/// second). Each step picks the next number's reply (1 is the first) at a
/// choice, and continues a line that has no choice. When the numbers run
/// out it keeps picking the first reply.
fn shot_talk(mut game: ResMut<Game>, mut step: Local<(u32, usize)>) {
    let Ok(text) = std::env::var("OPENHERO_TALK_PICKS") else {
        return;
    };
    let Some(t) = &mut game.talk else { return };
    step.0 += 1;
    if !step.0.is_multiple_of(90) || t.walk.ended() {
        return;
    }
    let picks: Vec<usize> = text
        .split(',')
        .filter_map(|n| n.trim().parse::<usize>().ok())
        .collect();
    if t.walk.is_choice_for(&t.class) {
        let pick = picks.get(step.1).copied().unwrap_or(1).saturating_sub(1);
        step.1 += 1;
        t.walk.pick_for(&t.class, pick);
        t.walk.skip_silent_routing(&t.class, t.female);
    } else {
        t.walk.pick_for(&t.class, 0);
        t.walk.skip_silent_routing(&t.class, t.female);
    }
    t.selected = 0;
}

/// `OPENHERO_SHOT_CAMERA="x y z tx ty tz"`: a screenshot run films from the
/// eye at (x, y, z) towards (tx, ty, tz), in Bevy's metres with y up,
/// instead of from the camera the game moves. This is how a still of one
/// part of a scene is taken, such as a skinned look's face, on a machine
/// with no one at it.
fn shot_camera(
    mut camera: Query<&mut Transform, With<MainCamera>>,
    bodies: Query<(&Body, &GlobalTransform), Without<MainCamera>>,
) {
    // `OPENHERO_SHOT_FACE=<metres>` films the player's face from that far in
    // front of them, at head height, for judging skin and eyes.
    if let Ok(text) = std::env::var("OPENHERO_SHOT_FACE") {
        let mut parts = text.split(',').map(|part| part.trim().parse::<f32>().ok());
        let distance = parts.next().flatten().unwrap_or(0.8);
        let height = parts.next().flatten().unwrap_or(1.72);
        if let Some((_, at)) = bodies.iter().find(|(body, _)| body.0 == PLAYER) {
            let (_, rotation, feet) = at.to_scale_rotation_translation();
            let front = rotation * Vec3::Z;
            let head = feet + Vec3::Y * height;
            for mut transform in &mut camera {
                *transform = Transform::from_translation(head + front * distance + Vec3::Y * 0.02)
                    .looking_at(head, Vec3::Y);
            }
        }
        return;
    }
    // `OPENHERO_SHOT_ORBIT=<degrees>,<metres>,<height>` films the player from
    // that angle around their facing (0 in front, 90 on their left), that far
    // away, looking at that height above the feet. It is for judging a grip
    // or a swing from the side.
    if let Ok(text) = std::env::var("OPENHERO_SHOT_ORBIT") {
        let mut parts = text.split(',').map(|part| part.trim().parse::<f32>().ok());
        let angle = parts.next().flatten().unwrap_or(90.0).to_radians();
        let distance = parts.next().flatten().unwrap_or(2.5);
        let height = parts.next().flatten().unwrap_or(1.2);
        if let Some((_, at)) = bodies.iter().find(|(body, _)| body.0 == PLAYER) {
            let (_, rotation, feet) = at.to_scale_rotation_translation();
            let way = rotation * Quat::from_rotation_y(angle) * Vec3::Z;
            let focus = feet + Vec3::Y * height;
            for mut transform in &mut camera {
                *transform =
                    Transform::from_translation(focus + way * distance).looking_at(focus, Vec3::Y);
            }
        }
        return;
    }
    let Ok(text) = std::env::var("OPENHERO_SHOT_CAMERA") else {
        return;
    };
    let numbers: Vec<f32> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|part| part.parse().ok())
        .collect();
    let [x, y, z, tx, ty, tz] = numbers[..] else {
        return;
    };
    for mut transform in &mut camera {
        *transform = Transform::from_xyz(x, y, z).looking_at(Vec3::new(tx, ty, tz), Vec3::Y);
    }
}

/// Active camera override set by a `console` `camera` command, held until
/// another `camera` command replaces it.
#[derive(Resource, Default)]
struct ConsoleCamera(Option<console::CameraPose>);

/// Reads `--cmds <script>` from the command line, or `OPENHERO_CMDS` from the
/// environment, and parses it into console commands.
fn console_commands() -> Option<Vec<console::Command>> {
    let args: Vec<String> = std::env::args().collect();
    let script = args
        .windows(2)
        .find(|w| w[0] == "--cmds")
        .map(|w| w[1].clone())
        .or_else(|| std::env::var("OPENHERO_CMDS").ok())?;
    match console::parse(&script) {
        Ok(commands) => Some(commands),
        Err(error) => {
            eprintln!("invalid --cmds script: {error}");
            std::process::exit(2);
        }
    }
}

/// Where `--cmds` writes screenshots and dumps: `--run-dir <path>`, else
/// `OPENHERO_RUN_DIR`, else the current directory.
fn console_run_folder() -> std::path::PathBuf {
    let args: Vec<String> = std::env::args().collect();
    args.windows(2)
        .find(|w| w[0] == "--run-dir")
        .map(|w| std::path::PathBuf::from(&w[1]))
        .or_else(|| std::env::var("OPENHERO_RUN_DIR").ok().map(Into::into))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// Publishes world readiness, simulation clock, and dump facts for `console`.
fn sync_console_state(
    g: Res<Game>,
    mut states: ResMut<console::States>,
    mut world_tick: ResMut<console::WorldTick>,
    mut game_clock: ResMut<console::GameClock>,
    mut facts: ResMut<console::DumpFacts>,
) {
    states.0.insert("world".into(), true);
    let tick = (g.world.now / sim::TICK) as u64;
    world_tick.0 = Some(tick);
    game_clock.0 = Some(g.world.now as f64);
    if facts.wanted() {
        facts.0.insert("tick".into(), serde_json::json!(tick));
        facts
            .0
            .insert("now_ms".into(), serde_json::json!(g.world.now));
        facts
            .0
            .insert("world_hash".into(), serde_json::json!(g.world.hash()));
        facts.0.insert(
            "camera_mode".into(),
            serde_json::json!(match g.rig.mode {
                Mode::Classic => "classic",
                Mode::Action => "action",
            }),
        );
    }
}

/// Applies camera and animation-time overrides requested by `console`.
fn apply_console_requests(
    mut request: ResMut<console::CameraRequest>,
    mut active: ResMut<ConsoleCamera>,
    anim_time: Res<console::AnimationTime>,
    mut clock: ResMut<ClipClock>,
    mut camera: Query<(&mut Transform, &mut Projection), With<MainCamera>>,
) {
    if let Some(pose) = request.0.take() {
        active.0 = Some(pose);
    }
    if let Some(pose) = active.0 {
        let [x, y, z] = pose.position;
        let rotation = Quat::from_euler(
            EulerRot::YXZ,
            pose.yaw.to_radians(),
            pose.pitch.to_radians(),
            0.0,
        );
        for (mut transform, mut projection) in &mut camera {
            transform.translation = Vec3::new(x, y, z);
            transform.rotation = rotation;
            if let Some(fov) = pose.fov
                && let Projection::Perspective(ref mut perspective) = *projection
            {
                perspective.fov = fov.to_radians();
            }
        }
    }
    if let Some(seconds) = anim_time.0 {
        clock.phase = seconds;
        clock.face = seconds;
    }
}

/// Keeps crash breadcrumbs current with the simulation tick and active screen.
fn update_crash_breadcrumbs(g: Res<Game>) {
    let tick = (g.world.now / sim::TICK) as u64;
    let screen = if g.menu.open {
        Some("options".to_string())
    } else {
        None
    };
    viewer::crash::note(|crumbs| {
        crumbs.tick = tick;
        crumbs.screen = screen;
    });
}

/// In the action style, raise a block when a heavy blow is coming and
/// lower it once none is. Whether it did either.
fn block_heavy_blows(g: &mut Game) -> bool {
    let blocking = g.world.unit(PLAYER).is_some_and(|u| u.blocking);
    let threats = threats(&g.world);
    if g.world.rules.action && !blocking && threats.iter().any(|t| t.contains("BLOCK")) {
        g.queued.push(Intent::Block(true));
        true
    } else if blocking && threats.is_empty() {
        g.queued.push(Intent::Block(false));
        true
    } else {
        false
    }
}

/// `--demo` (or `OPENHERO_DEMO=1`): a tour that plays itself, looping
/// through what the viewer can do, each part captioned in the log. Style
/// changes it makes are not saved.
#[derive(Resource, Default)]
struct Demo {
    part: Option<usize>,
    since: f32,
    beat: f32,
}

const DEMO_PART_SECONDS: f32 = 20.0;
const DEMO_PARTS: [&str; 4] = [
    "Demo 1/4: SWTOR's own combat. Classic camera, Tab targeting, and the one-button rotation (R) choosing each ability.",
    "Demo 2/4: the opt-in action style. Free aim, hold to attack, and blocking a heavy blow to stagger the attacker.",
    "Demo 3/4: the options screen. Every binding for keyboard, mouse and gamepad, and the combat style switch.",
    "Demo 4/4: the player and the original mannequin on the game's skeleton, playing real animation clips from your install (OPENHERO_IDLE_CLIP and OPENHERO_WALK_CLIP, or OPENHERO_CLIP for both), if given.",
];

fn demo(
    time: Res<Time>,
    mut demo: ResMut<Demo>,
    mut game: ResMut<Game>,
    animation: Option<Res<AnimationSet>>,
) {
    let now = time.elapsed_secs();
    let part = (now / DEMO_PART_SECONDS) as usize % DEMO_PARTS.len();
    let g = &mut *game;
    if demo.part != Some(part) {
        // Leaving the options screen part: close it.
        if demo.part == Some(2) && g.menu.open {
            g.menu.toggle();
        }
        demo.part = Some(part);
        demo.since = now;
        demo.beat = now;
        g.caption = DEMO_PARTS[part].to_string();
        match part {
            0 => {
                set_style(g, false, false);
                act(
                    g,
                    &Frame {
                        pressed: vec![Action::TargetNearest],
                        ..default()
                    },
                );
            }
            1 => {
                set_style(g, true, false);
                g.rig.pitch = -0.12;
                g.repeat.press();
            }
            2 => {
                set_style(g, false, false);
                if !g.menu.open {
                    g.menu.toggle();
                }
            }
            _ => {
                if animation.is_none() {
                    g.log.push(
                        "  (no clip given: set OPENHERO_GAME_DIR and OPENHERO_IDLE_CLIP / OPENHERO_WALK_CLIP to see it)"
                            .to_string(),
                    );
                }
            }
        }
    }
    let beat = match part {
        0 => 1.0,
        2 => 0.8,
        _ => 0.25,
    };
    if now - demo.beat < beat {
        return;
    }
    demo.beat = now;
    match part {
        0 => act(
            g,
            &Frame {
                pressed: vec![Action::TargetNearest, Action::Rotation],
                ..default()
            },
        ),
        1 => {
            block_heavy_blows(g);
        }
        2 => {
            g.menu.nav(Nav::Down, &mut g.mapper.profiles);
        }
        _ => {}
    }
}

/// The scripted run for `OPENHERO_SHOT`: target, hold attack, press the
/// rotation each GCD, then a screenshot and exit.
fn scripted(
    mut commands: Commands,
    mut shot: ResMut<Shot>,
    mut game: ResMut<Game>,
    mut exit: MessageWriter<AppExit>,
) {
    shot.frame += 1;
    let g = &mut *game;
    match shot.frame {
        2 => {
            if g.world.rules.action {
                g.rig.pitch = -0.12;
            } else {
                g.rig.yaw = 0.0;
            }
            if g.rig.mode == Mode::Classic {
                act(
                    g,
                    &Frame {
                        pressed: vec![Action::TargetNearest],
                        ..default()
                    },
                );
            }
            if g.world.rules.action {
                g.repeat.press();
            }
        }
        // Block a heavy blow aimed at us, to show the stagger.
        3..=400 if block_heavy_blows(g) => {}
        3..=400 if shot.frame.is_multiple_of(20) => {
            act(
                g,
                &Frame {
                    pressed: vec![Action::Rotation],
                    ..default()
                },
            );
        }
        _ => {}
    }
    // `OPENHERO_SHOT_WALK=1`: hold movement away from the camera, so the shot
    // shows the walk clip and the body stays in front of the boom.
    if std::env::var("OPENHERO_SHOT_WALK").is_ok_and(|v| v == "1") && shot.frame > 4 {
        g.movement = (0.0, 1.0);
    }
    // `OPENHERO_SHOT_RUN=1`: the same hold with the sprint toggle on, so a
    // still shows the run clip.
    if std::env::var("OPENHERO_SHOT_RUN").is_ok_and(|v| v == "1") && shot.frame > 4 {
        g.sprinting = true;
        g.movement = (0.0, 1.0);
    }
    // `OPENHERO_SHOT_BACK=1`: hold movement toward the camera, which is the
    // backpedal in the action style. The boom may pull into the head at a
    // wall, so use a short run.
    if std::env::var("OPENHERO_SHOT_BACK").is_ok_and(|v| v == "1") && shot.frame > 4 {
        g.movement = (0.0, -1.0);
    }
    // `OPENHERO_SHOT_STRAFE=1`: leave the doorway first, then move to the
    // right of the camera, where there is room for the action camera's boom.
    if std::env::var("OPENHERO_SHOT_STRAFE").is_ok_and(|v| v == "1") && shot.frame > 4 {
        g.movement = if shot.frame < 45 {
            (0.0, 1.0)
        } else {
            (1.0, 0.0)
        };
    }
    // `OPENHERO_SHOT_DIAGONAL=1`: leave the doorway, then move forward and
    // right at once, the direction only the blended clips can draw.
    if std::env::var("OPENHERO_SHOT_DIAGONAL").is_ok_and(|v| v == "1") && shot.frame > 4 {
        g.movement = if shot.frame < 45 {
            (0.0, 1.0)
        } else {
            (
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            )
        };
    }
    // `OPENHERO_SHOT_JUMP=<frame>`: jump on that frame, so a still or a
    // sequence shows the driver's take-off, air and landing clips.
    if let Some(at) = std::env::var("OPENHERO_SHOT_JUMP")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        && shot.frame == at
    {
        act(
            g,
            &Frame {
                pressed: vec![Action::Jump],
                ..default()
            },
        );
    }
    // `OPENHERO_SHOT_MENU=1`: show the options screen, cursor on a binding.
    if shot.frame == 410 && std::env::var("OPENHERO_SHOT_MENU").is_ok_and(|v| v == "1") {
        g.menu.toggle();
        for _ in 0..5 {
            g.menu.nav(Nav::Down, &mut g.mapper.profiles);
        }
    }
    // The frames' own times between frame 60 and the shot, printed with it,
    // so a slower build shows as a number rather than a feeling.
    // The processor time is printed too, because a window the desktop hides
    // or leaves unfocused is drawn less often, which makes the wall-clock
    // time say little about the viewer's own cost.
    if shot.frame == 60 {
        shot.started = Some((std::time::Instant::now(), cpu_seconds()));
    }
    if shot.frame == shot.at
        && let Some((started, cpu)) = shot.started
        && shot.at > 60
    {
        let frames = (shot.at - 60) as f32;
        let processor = match (cpu, cpu_seconds()) {
            (Some(then), Some(now)) => format!(
                ", {:.2} ms of processor time a frame",
                (now - then) * 1000.0 / frames
            ),
            _ => String::new(),
        };
        println!(
            "frame time: {:.1} ms on average over {frames} frames{processor}",
            started.elapsed().as_secs_f32() * 1000.0 / frames
        );
    }
    // `OPENHERO_SHOT_SEQ=n` saves n frames in a row from `OPENHERO_SHOT_FRAME`
    // on, numbered from `path`, instead of the one still. Comparing them is how
    // a flicker is measured rather than guessed at: a still camera in a still
    // scene gives the same picture twice unless something is moving.
    let sequence: u32 = std::env::var("OPENHERO_SHOT_SEQ")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    if shot.frame >= shot.at && (sequence == 0 || shot.frame < shot.at + sequence) {
        let path = if sequence == 0 {
            shot.path.clone()
        } else {
            numbered(&shot.path, shot.frame - shot.at)
        };
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    }
    let last = if sequence == 0 { 40 } else { sequence + 2 };
    if shot.frame == shot.at + last {
        exit.write(AppExit::Success);
    }
}

#[cfg(test)]
mod animation_tests {
    use super::*;

    #[test]
    fn a_sequence_frame_keeps_its_folder_and_extension() {
        assert_eq!(numbered("/tmp/shot.png", 7), "/tmp/shot_007.png");
        assert_eq!(numbered("shot", 12), "shot_012");
    }

}
