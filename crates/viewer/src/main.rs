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
use play::rotation::{Priority, ability};
use play::targeting::{self, Candidate, Soft};
use play::{AbilityId, Aim, EntityId, Intent};
use sim::{Defence, Event, Refusal, World};

mod creator;
mod driven;
use swtor_prep::combat::Refused;
use swtor_world::occlusion::{Box3, Occluder, Occlusion, Sight, View};
use viewer::options::{KEYBOARD, Menu, Nav, Outcome, PAD, SubtitleStyle, bound};
use viewer::*;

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
    .add_systems(Update, retune_lights)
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
    .insert_resource(LookPreview::from_env())
    .add_systems(Startup, creator::ask_at_start)
    .init_resource::<Walk>()
    .init_resource::<driven::ClipBank>()
    .init_resource::<driven::Asks>()
    .init_resource::<driven::PlayerLocked>()
    .init_resource::<driven::Bolts>()
    .init_resource::<ClipClock>()
    .init_resource::<AreaStages>()
    .init_resource::<GestureCache>()
    .init_resource::<CutsceneState>()
    .init_resource::<MusicPlayer>()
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
                step_music,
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
            sync_skyscene.after(sync),
            update_room_lighting.after(sync),
            shadow_near_lamps.after(sync),
            update_character_rim.after(sync),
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
    .add_systems(Update, report_environment)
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

#[derive(Resource)]
struct Game {
    world: World,
    rotation: Priority,
    mapper: Mapper,
    rig: Rig,
    soft: Soft,
    repeat: Repeater,
    /// A press held for the end of the GCD (`play::queue`).
    queue: Queue,
    queued: Vec<Intent>,
    /// Sim-space movement this frame, x right / y forward, length ≤ 1.
    movement: (f32, f32),
    frame: Frame,
    facing: f32,
    /// Whether the sprint toggle is on: the player runs instead of walking.
    sprinting: bool,
    log: Vec<String>,
    /// The demo tour's caption for the part playing, shown under the title.
    caption: String,
    /// A conversation being played (`OPENHERO_CNV`), with what the panel
    /// needs: speakers' names, and each node's line.
    talk: Option<Talk>,
    /// Practice targets to bring back: (who, when).
    respawn: Vec<(EntityId, u64)>,
    orbit: bool,
    /// NPC anchors read from the area's spawners.
    npcs: Vec<Npc>,
    /// What each dressed practice foe is called on the target frame, from
    /// the record its look comes from.
    foe_names: std::collections::HashMap<EntityId, String>,
    /// The Interact action was pressed this frame.
    interact: bool,
    /// The options screen (`viewer::options`).
    menu: Menu,
    /// The character creator is open ([`creator::CreatorScreen`]): its own
    /// system takes the keys, and the player stands still.
    creating: bool,
}

/// The area's collision, and the player's capsule in it. With no geometry
/// (the practice arena, or an area that did not load) the sim's own place is
/// where the player walks.
#[derive(Resource, Default)]
struct Walk {
    collision: viewer::collision::Collision,
    body: viewer::collision::Body,
    motion: viewer::collision::Motion,
    /// Each hostile unit placed in the area walks on its own capsule, the
    /// same way the player does.
    foes: std::collections::HashMap<EntityId, FoeWalk>,
}

/// One hostile unit's capsule, and whether it moved on the last tick.
#[derive(Default, Clone)]
struct FoeWalk {
    motion: viewer::collision::Motion,
    moving: bool,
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

impl Walk {
    /// The player's feet this frame: the capsule's, or the sim's where there
    /// is nothing to stand on.
    fn feet(&self, world: &World) -> Option<Vec3> {
        if self.collision.is_empty() {
            world.unit(PLAYER).map(|u| to_bevy(u.position))
        } else {
            Some(area_to_bevy(self.motion.feet))
        }
    }

    /// One tick of walking: the step the sim took, made real by the area.
    fn step(&mut self, delta: Vec3, dt: f32) {
        let Walk {
            collision,
            body,
            motion,
            ..
        } = self;
        collision.step(body, motion, bevy_to_area(delta), dt);
    }

    fn jump(&mut self) {
        if self.motion.grounded {
            self.motion.velocity_y = self.body.jump;
            self.motion.grounded = false;
        }
    }
}

/// The area's axes are Bevy's own (metres, x right, y up, -z forward); the
/// collision crate keeps them as its own vectors.
fn area_to_bevy(p: fmt_swtor::math::V3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

fn bevy_to_area(v: Vec3) -> fmt_swtor::math::V3 {
    fmt_swtor::math::V3::new(v.x, v.y, v.z)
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

/// The area chosen at start-up, after its `area.dat` and arrival path have
/// both been read. Without it the viewer keeps the practice arena.
#[derive(Resource)]
struct AreaPlay {
    id: String,
    area: fmt_swtor::area::Area,
}

/// An NPC anchor from the area data. Its place is in sim centimetres and
/// `conversation` is the spec its spawner's data links to, when it has one.
#[derive(Clone)]
struct Npc {
    name: String,
    position: [i32; 3],
    conversation: Option<String>,
}

#[derive(Component)]
struct AreaNpc;

/// Default dressed player character when `OPENHERO_PLAYER` is not set and
/// the character creator has not saved a character yet.
const DEFAULT_PLAYER_MODEL: &str = "npc.companion.sith_warrior.vette";

/// The test bodies the options screen can put the player in. Each is built
/// once when an area loads, and the screen shows one at a time.
/// The Foundry's Jedi Knight is there for the animation driver: the record
/// carries a lightsaber, so the saber stance and attacks can be seen.
const TEST_PLAYERS: [(&str, &str); 5] = [
    ("Vette", "npc.companion.sith_warrior.vette"),
    ("Kira Carsen", "npc.companion.jedi_knight.kira_carsen"),
    ("Doc", "npc.companion.jedi_knight.doc"),
    ("Scourge", "npc.companion.jedi_knight.scourge"),
    (
        "Foundry Jedi Knight",
        "npc.location.flashpoint.imperial.revan.enemy.foundry_jedi_knight",
    ),
];

/// The bounty hunter's ship interior, which the options screen uses as its
/// test spawn.
const BOUNTY_HUNTER_SHIP: &str = "4611686051849071023";

#[derive(Component)]
struct Body(EntityId);
/// A body's own material and resting colour, recoloured to show what it is
/// doing: winding up, casting, staggered, blocking.
#[derive(Component)]
struct Tint(Handle<StandardMaterial>, Color);
/// The player bodies the options screen switches between, and the one shown.
/// A slot's body is built the first time it is picked, so an area load pays
/// nothing for models the player never looks at.
#[derive(Resource, Default)]
struct TestPlayers {
    slots: Vec<TestSlot>,
    active: Option<usize>,
}

struct TestSlot {
    label: String,
    record: String,
    body: Option<Entity>,
}

impl TestPlayers {
    /// The record of the body on show, for the next viewer to dress.
    fn record(&self) -> Option<&str> {
        self.active
            .and_then(|index| self.slots.get(index))
            .map(|slot| slot.record.as_str())
    }
}

/// What a test body is built from when the options screen first asks for it.
/// The catalog and the animation caches stay, so a later pick does not read
/// the install again.
#[derive(Resource)]
struct TestBodyBuilder {
    catalog: viewer::talk::PrototypeCatalog,
    sets: std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: Option<String>,
    library: viewer::materials::Library,
}
#[derive(Component)]
struct MainCamera;
/// A game model on show, turning slowly.
#[derive(Component)]
struct Spin;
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

/// An area's install and the materials decoded for it so far, for the props
/// that come into view after it is assembled.
#[derive(Resource)]
struct AreaMaterials {
    install: tor_vfs::Install,
    library: viewer::materials::Library,
    /// What the log line last said, so it is only rewritten when the library
    /// has decoded something new.
    reported: usize,
    /// Whether the occlusion pass runs: only `OPENHERO_OCCLUSION=1` turns it on.
    enabled: bool,
    /// What the pass last made of the frame — hidden, in view, off frame —
    /// so its log line is only rewritten when the count changes.
    counts: (usize, usize, usize),
    /// What the pass and the first-sight decoding have cost so far.
    cost: viewer::PassCost,
    /// When the log line was last written: a figure that changes every
    /// frame is no easier to read than none, so it is rewritten twice a
    /// second besides when something changes.
    last_report: std::time::Instant,
}

/// Placed cutscene `.stg` instances read from the active area's rooms.
#[derive(Resource, Default)]
struct AreaStages(Vec<swtor_world::cutscene::PlacedStage>);

/// Component on an active or fading-out music track entity.
#[derive(Component)]
struct MusicTrackPlayer {
    volume: f32,
    fading_out: bool,
}

/// Manages zone background music playlists and cutscene `Play Music` cues,
/// with smooth crossfades and dialogue ducking.
#[derive(Resource, Default)]
struct MusicPlayer {
    bank: Option<swtor_world::music::MusicBank>,
    zone_tracks: Vec<swtor_world::music::TrackSource>,
    zone_index: usize,
    zone_label: Option<String>,
    active: Option<Entity>,
    in_cutscene_cue: bool,
    pending_cue: Option<String>,
    resume_zone: bool,
    cache: std::collections::HashMap<u32, Handle<AudioSource>>,
}

fn music_enabled() -> bool {
    !std::env::var("OPENHERO_MUSIC").is_ok_and(|v| matches!(v.trim(), "0" | "false" | "off"))
}

/// The music volume: `OPENHERO_MUSIC_VOLUME` when it is set, else the
/// `volume` in `data/tuning/music.txt`.
fn music_base_volume() -> f32 {
    std::env::var("OPENHERO_MUSIC_VOLUME")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .unwrap_or_else(|| viewer::tune::Music::current().volume)
        .clamp(0.0, 1.0)
}

/// Lazily loaded cutscene gesture clips keyed by `(animation_folder, action_name)`.
#[derive(Resource, Default)]
struct GestureCache {
    clips: std::collections::HashMap<
        (String, String),
        Option<(std::sync::Arc<fmt_swtor::jba::Jba>, Vec<Option<usize>>)>,
    >,
}

/// Live cutscene state for the open conversation: actor snapshots restored
/// when the conversation closes, the player's current stage pose, and the
/// resolved primary NPC entity.
#[derive(Resource, Default)]
struct CutsceneState {
    active: bool,
    conversation: String,
    primary_npc: Option<Entity>,
    player_pose: Option<swtor_world::cutscene::ActorPose>,
    saved_player: Option<([i32; 3], f32)>,
    saved_npcs: std::collections::HashMap<Entity, (Transform, Visibility)>,
}

/// Marker component on an active conversation voice-line audio entity so
/// skipping a line or closing a conversation stops it immediately.
#[derive(Component)]
struct VoiceLineAudio;

/// What the voice player knows about the line being played.
#[derive(Debug, Clone, Copy, Default)]
struct VoiceState {
    /// The node whose line was last prepared.
    node: Option<i64>,
    /// Whether its audio is still playing.
    playing: bool,
    /// The node whose audio has finished since the last check.
    finished: Option<i64>,
}

struct Talk {
    walk: viewer::talk::Walk,
    /// The reply the wheel has focused.
    selected: usize,
    /// The conversation's name, and its own voice bank if the install has it.
    name: String,
    bank: Option<Vec<u8>>,
    /// The node last voiced, so each is spoken once.
    voiced: Option<i64>,
    /// What the voice player knows about the current line, so a line with no
    /// timeline can move the conversation on when its audio ends.
    voice: VoiceState,
    /// Seconds the current line has waited with no audio to play.
    unvoiced: f32,
    /// Set when the player skips ahead to the dialogue wheel on a choice node
    /// so the current voice line and lip sync stop immediately.
    stop_voice: bool,
    speakers: std::collections::HashMap<u64, String>,
    /// Full GOM names of speakers, used to match cast entries to area NPCs.
    speaker_fqns: std::collections::HashMap<u64, String>,
    /// Per node: its spoken line text (shown only with `OPENHERO_CNV_TEXT=1`;
    /// otherwise a stand-in with the line's number and length).
    lines: std::collections::HashMap<i64, String>,
    /// Per node: the short dialogue wheel paraphrase from the string table,
    /// when one is present.
    wheel_lines: std::collections::HashMap<i64, String>,
    /// The player's class tag (`jedi_knight`, `sith_warrior`, ...), used to
    /// filter class-specific conversation branches and voice lines.
    class: String,
    /// Whether the player body uses female voice and FaceFX lines.
    female: bool,
    /// The timed cutscene director driving stages, cameras, gestures, and fades.
    director: Option<swtor_world::cutscene::Director>,
    /// Fallback camera from the older single-stage path when no director shot exists.
    film: Option<viewer::talk::Camera>,
    /// The fallback shot playing and the second it started.
    shot: Option<(viewer::talk::Shot, f32)>,
    /// The node whose fallback camera instructions were last applied.
    framed: Option<i64>,
    /// The spawner the player talked to, whose body speaks its lines.
    npc: Option<String>,
    /// The node whose face was last started, so each line starts once.
    faced: Option<i64>,
}

impl Talk {
    /// Whether the dialogue wheel should be shown right now: on choice nodes,
    /// SWTOR waits until the NPC's line reaches its final ~0.85 s (or the
    /// player taps Space to skip ahead to the wheel).
    fn wheel_visible(&self) -> bool {
        self.walk.is_choice_for(&self.class)
            && self.director.as_ref().is_none_or(|d| d.wheel_ready())
    }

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

    /// Current fullscreen fade-to-black opacity, from 0.0 to 1.0.
    fn fade_alpha(&self) -> f32 {
        self.director.as_ref().map_or(0.0, |d| d.fade.alpha)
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

/// `OPENHERO_MODEL`: a model's path or 16-hex-digit hash, read from the
/// install (`OPENHERO_GAME_DIR`) and shown on a stand, drawn with a checker
/// texture so bad texture coordinates show. Nothing is stored.
fn show_model(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Ok(spec) = std::env::var("OPENHERO_MODEL") else {
        return;
    };
    match load_model(&spec) {
        Err(e) => game.log.push(format!("model {spec}: {e}")),
        Ok(model) => {
            use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
            let parts = viewer::model::meshes(&model);
            let verts: usize = model.meshes.iter().map(|m| m.vertices.len()).sum();
            let tris: usize = model.meshes.iter().map(|m| m.indices.len() / 3).sum();
            game.log.push(format!(
                "model {spec}: {} meshes, {verts} vertices, {tris} triangles, materials {:?}",
                parts.len(),
                model.materials
            ));
            let size = 256;
            let checker = images.add(Image::new(
                Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                viewer::model::checker(size, 16),
                TextureFormat::Rgba8UnormSrgb,
                bevy::asset::RenderAssetUsages::default(),
            ));
            let material = materials.add(StandardMaterial {
                base_color_texture: Some(checker),
                perceptual_roughness: 0.6,
                ..default()
            });
            // A stand beside the start, the model at chest height above it.
            let at = to_bevy([250, 250, 0]);
            commands.spawn((
                Mesh3d(meshes.add(Cylinder::new(0.4, 1.0))),
                MeshMaterial3d(materials.add(Color::srgb(0.3, 0.3, 0.32))),
                Transform::from_translation(at + Vec3::Y * 0.5),
            ));
            commands
                .spawn((
                    Transform::from_translation(at + Vec3::Y * 1.4),
                    Visibility::Inherited,
                    Spin,
                ))
                .with_children(|c| {
                    for (_, mesh) in parts {
                        c.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone())));
                    }
                });
        }
    }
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

/// One line once Bevy has filtered the camera's cubemap, so a still run can
/// tell whether the probe pass ran at all.
fn report_environment(
    camera: Query<&bevy::light::EnvironmentMapLight, With<MainCamera>>,
    mut said: Local<bool>,
) {
    if *said {
        return;
    }
    if let Ok(light) = camera.single() {
        let line = format!(
            "environment map: diffuse and specular built, intensity {:.2}",
            light.intensity
        );
        println!("{line}");
        *said = true;
    }
}

/// The cubemap's average radiance, from the linear values its sRGB texels
/// decode to. Every fourth texel is enough to find an average.
fn mean_radiance(size: u32, faces: &[u8]) -> f32 {
    let linear = |value: u8| {
        let value = value as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let side = size as usize;
    let mut sum = 0.0f64;
    let mut count = 0.0f64;
    for face in faces.chunks_exact(side * side * 4) {
        for texel in face.chunks_exact(4).step_by(4) {
            let red = linear(texel[0]);
            let green = linear(texel[1]);
            let blue = linear(texel[2]);
            sum += (0.2126 * red + 0.7152 * green + 0.0722 * blue) as f64;
            count += 1.0;
        }
    }
    (sum / count.max(1.0)) as f32
}

/// A cubemap image from its six faces, in the order a cubemap is addressed.
fn cube_image(size: u32, faces: Vec<u8>) -> Image {
    use bevy::render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    };
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        faces,
        // The art is sRGB; a sampler turns it into linear light, which is
        // what an environment light is meant to be.
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image
}

/// Preloaded lighting assets for one room zone in an area.
struct LoadedZone {
    zone: swtor_world::lighting::RoomZone,
    room: RoomLight,
    /// The ramp and the lamps the room was lit from, kept so its lights can
    /// be worked out again when the tuning changes.
    ramp: Option<Vec<[f32; 3]>>,
    lamps: Vec<swtor_world::lighting::Lamp>,
    environment: Option<(Handle<Image>, f32)>,
    color_cube: Option<Handle<Image>>,
}

/// The area's own lighting, read from its files before the scene is built:
/// each room's settings, the lights its rooms place, the ramp the chosen
/// room is shaded by, the cubemap it reflects, its 3D colour cube, per-room
/// lighting zones, and skyscene anchors.
#[derive(Resource)]
struct AreaLighting {
    lighting: swtor_world::lighting::Lighting,
    lamps: Vec<swtor_world::lighting::Lamp>,
    ramp: Option<Vec<[f32; 3]>>,
    /// The room's cubemap, with the average radiance its texels hold.
    environment: Option<(Handle<Image>, f32)>,
    /// The arrival room's 3D colour grading LUT, when named.
    color_cube: Option<Handle<Image>>,
    /// Identity 3D LUT fallback when a room names no colour cube.
    identity_lut: Handle<Image>,
    /// All room zones with matched profiles for dynamic room transitions.
    zones: Vec<LoadedZone>,
    /// Camera anchor (Bevy metres) for each skyscene room, keyed by lowercase name.
    sky_anchors: std::collections::HashMap<String, Vec3>,
}

/// Tags one of the active room's directional lights so `update_room_lighting`
/// can smoothly blend its colour, strength and direction across room transitions.
#[derive(Component)]
struct RoomLightSlot(usize);

/// Subtle camera-relative rim light driven by the active room's
/// `rimlight_intensity`, separating characters from darker alcoves.
#[derive(Component)]
struct CharacterRimLight;

/// A placed skybox / space-scene mesh kept centred on the main camera.
#[derive(Component)]
struct SkyPart {
    room: String,
    local_offset: Vec3,
}

/// Live room-transition state: tracks which room zone the player occupies,
/// crossfades the 3D colour cube, and selects the active skyscene room.
#[derive(Resource)]
struct RoomTransition {
    active_zone: Option<usize>,
    active_sky: Option<String>,
    lut_blend: f32,
    active_rim: f32,
}

/// What a room's profile says, for the run's log: which profile was read,
/// how it lights the room and where its key light stands.
fn lighting_line(lighting: &swtor_world::lighting::Lighting) -> String {
    let c = |colour: [f32; 3]| format!("{:.2},{:.2},{:.2}", colour[0], colour[1], colour[2]);
    let mut line = format!(
        "lighting: profile {} ({}), front {}, side {}, back {}, intensity {:.2}, azimuth {:.1} deg, polar {:.1} deg",
        lighting.profile,
        lighting.model,
        c(lighting.front),
        c(lighting.side),
        c(lighting.back),
        lighting.intensity,
        lighting.azimuth,
        lighting.polar
    );
    if let Some(map) = &lighting.illumination_map {
        line.push_str(&format!(", ramp {map}"));
    }
    if let Some(map) = &lighting.environment_map {
        line.push_str(&format!(", environment map {map}"));
    }
    line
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

/// A resolved head's meshes and material, ready to attach to a body.
struct HeadAssets {
    meshes: Vec<Handle<Mesh>>,
    material: Handle<StandardMaterial>,
}

/// The file name of an install path, for a log line.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// One assembled slot ready to draw: its meshes, each with the material
/// its own group draws with.
struct OutfitPart {
    slot: String,
    pieces: Vec<OutfitPiece>,
    /// For a held weapon: what kind it is, read from its model's file name.
    weapon: Option<swtor_world::clipset::Weapon>,
    /// For a gun: its `fx_muzzle` point under the hand bone, in metres.
    muzzle: Option<Vec3>,
}

/// One mesh of a slot before its material is chosen: the Bevy mesh, its
/// skin, and the model's material group its faces belong to.
struct PieceMesh {
    mesh: Handle<Mesh>,
    /// `None` for a piece no vertex of which is weighted. It is drawn as the
    /// file has it, on the joint its slot names.
    skin: Option<viewer::model::Skin>,
    group: Option<u32>,
}

/// One mesh of a slot, ready to draw.
struct OutfitPiece {
    /// For a lightsaber blade: the hilt's emitter and the way the blade
    /// points, under the weapon joint, so the blade can grow out of the hilt.
    blade: Option<(Vec3, Vec3)>,
    mesh: Handle<Mesh>,
    /// `None` for a piece no vertex of which is weighted. It is drawn as the
    /// file has it, on the joint its slot names.
    skin: Option<viewer::model::Skin>,
    material: Handle<StandardMaterial>,
    is_eye: bool,
    /// Where the piece sits under its joint. A weapon turns onto the body's
    /// barrel axis; a blade sits at the hilt's emitter.
    transform: Transform,
}

/// The slots the game paints with a character's own skin colour. A head's
/// colour map is painted in one neutral tone and the game puts the chosen
/// skin over it; so are the bare hands.
const SKIN_SLOTS: [&str; 2] = ["head", "hand"];

/// The slots a look draws a held weapon from, when its record names one.
/// `mainhand` and `offhand` are a look's own slots; `ranged` is the gun an
/// equipment list names, which also hangs from the right hand.
const WEAPON_SLOTS: [&str; 3] = ["mainhand", "offhand", "ranged"];

/// A whole look read from the install, and the slots that could not be
/// read, named rather than dropped.
struct OutfitAssets {
    parts: Vec<OutfitPart>,
    notes: Vec<String>,
    /// Each cloth model's particles, bound to the skeleton.
    cloth: Vec<ClothPiece>,
    /// The rest place of every cloth joint, appended after the skeleton's.
    cloth_rests: Vec<[f32; 3]>,
}

/// A cloth model's particles and the joint each one was given in the body's
/// joint list. A name two models share keeps one joint.
struct ClothPiece {
    joints: Vec<usize>,
    cloth: swtor_world::cloth::Cloth,
}

/// Reads the `.clo` beside a cloth model and binds it to `skeleton`, adding
/// its particles to the body's joint list. A model that is not cloth, or a
/// file that cannot be read, leaves the look as it was and says why.
fn take_cloth(
    model: &fmt_swtor::gr2::Model,
    path: &str,
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    skeleton: &fmt_swtor::gr2::Model,
    joints_at: &mut std::collections::HashMap<String, usize>,
    rests: &mut Vec<[f32; 3]>,
    pieces: &mut Vec<ClothPiece>,
    notes: &mut Vec<String>,
) {
    if model.kind != fmt_swtor::gr2::Kind::Cloth {
        return;
    }
    let Some(clo_path) = path
        .strip_suffix(".gr2")
        .or_else(|| path.strip_suffix(".GR2"))
        .map(|stem| format!("{stem}.clo"))
    else {
        notes.push(format!("{path}: a cloth model with no .clo path"));
        return;
    };
    let bytes = match read(&clo_path) {
        Ok(bytes) => bytes,
        Err(e) => {
            notes.push(format!("{clo_path}: {e}"));
            return;
        }
    };
    let file = match fmt_swtor::clo::read(&bytes) {
        Ok(file) => file,
        Err(e) => {
            notes.push(format!("{clo_path}: {e}"));
            return;
        }
    };
    let bound = match swtor_world::cloth::bind(&file, skeleton) {
        Ok(bound) => bound,
        Err(e) => {
            notes.push(format!("{clo_path}: {e}"));
            return;
        }
    };
    let mut joints = Vec::with_capacity(bound.bones.len());
    for bone in &bound.bones {
        if let Some(&at) = joints_at.get(&bone.name) {
            joints.push(at);
            continue;
        }
        let at = skeleton.skeleton.len() + rests.len();
        joints_at.insert(bone.name.clone(), at);
        rests.push(bone.rest);
        joints.push(at);
    }
    pieces.push(ClothPiece {
        joints,
        cloth: bound,
    });
}

/// Whether a slot's parts belong on the skeleton's head joint: the head, the
/// helmet or mask over it, the hair, and the paint on it. Everything else is
/// authored around the body's origin.
fn is_head_part(slot: &str) -> bool {
    matches!(
        slot,
        "head"
            | "face"
            | "facehair"
            | "cybernetics"
            | "hair"
            | "eyes"
            | "eyecolor"
            | "facepaint"
            | "complexion"
    )
}

/// Every part of `outfit` read from the player's install: each slot's own
/// mesh and attachment models, with the material its index named (decoded
/// here, never stored). A slot that cannot be read is named in `notes`
/// rather than dropped.
fn outfit_assets(
    install: &tor_vfs::Install,
    outfit: &viewer::appearance::Outfit,
    set: &AnimationSet,
    skin: Option<[u8; 3]>,
    dyes: &std::collections::HashMap<String, viewer::materials::Dye>,
    face: &viewer::materials::FaceLayers,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> OutfitAssets {
    let read = |path: &str| -> Result<Vec<u8>, String> {
        install
            .read(path)
            .ok_or_else(|| format!("{} is not in the install", file_name(path)))?
            .map(|bytes| bytes.to_vec())
            .map_err(|e| e.to_string())
    };
    let untextured = materials.add(StandardMaterial {
        base_color: Color::srgb(0.62, 0.5, 0.44),
        perceptual_roughness: 0.75,
        ..default()
    });
    let mut assets = OutfitAssets {
        parts: vec![],
        notes: vec![],
        cloth: vec![],
        cloth_rests: vec![],
    };
    let mut cloth_at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for part in &outfit.parts {
        // An implant, and some beards, are only their attachments: their
        // part has no base model of its own.
        let mut shapes = if part.mesh.is_empty() {
            vec![]
        } else {
            let model = match read(&part.mesh)
                .and_then(|bytes| fmt_swtor::gr2::read(&bytes).map_err(|e| e.to_string()))
            {
                Ok(model) => model,
                Err(e) => {
                    assets.notes.push(format!("{}: {e}", part.slot));
                    continue;
                }
            };
            take_cloth(
                &model,
                &part.mesh,
                &read,
                &set.skeleton,
                &mut cloth_at,
                &mut assets.cloth_rests,
                &mut assets.cloth,
                &mut assets.notes,
            );
            skinned_pieces(&model, set, meshes, &cloth_at)
        };
        for attachment in &part.attachments {
            let Ok(bytes) = read(attachment) else {
                continue;
            };
            let Ok(model) = fmt_swtor::gr2::read(&bytes) else {
                continue;
            };
            take_cloth(
                &model,
                attachment,
                &read,
                &set.skeleton,
                &mut cloth_at,
                &mut assets.cloth_rests,
                &mut assets.cloth,
                &mut assets.notes,
            );
            shapes.extend(skinned_pieces(&model, set, meshes, &cloth_at));
        }
        if shapes.is_empty() {
            assets.notes.push(format!(
                "{}: {} has no meshes",
                part.slot,
                file_name(&part.mesh)
            ));
            continue;
        }
        // A record's garment slot names two dye hues, and a head and bare
        // hand take the character's own skin. Both are read the way the look
        // tool reads them, so an NPC here wears the colours the look tool
        // previews.
        let part_dye = if part.slot == "hair" {
            None
        } else {
            dyes.get(&part.slot).copied()
        };
        let eye_dye = dyes.get("eyes").copied();
        let part_skin = if part.slot == "hair" {
            // The hair colour paints the hair's map the way skin paints a head's.
            dyes.get("hair").map(|dye| dye.0)
        } else {
            skin.filter(|_| SKIN_SLOTS.contains(&part.slot.as_str()))
        };
        let mut pieces = Vec::with_capacity(shapes.len());
        for shape in shapes {
            // A model's groups do not all draw alike: a head's eyeballs are
            // its second group, and its index swaps the eye material in.
            let path = viewer::appearance::chosen_material(
                shape.group,
                &part.overrides,
                part.material.as_deref(),
            );
            // The skin paints the character's own skin map, not a material
            // the index swaps in: a head's eyes keep their eye texture.
            let skin_here = if path == part.material.as_deref() {
                part_skin
            } else {
                None
            };
            // A head's eyeball group takes the record's eye colour.
            let is_eye = part.slot == "head" && path != part.material.as_deref();
            let dye = if is_eye { eye_dye } else { part_dye };
            let material = path
                .and_then(|path| {
                    // Only the head's own skin wears the face's paint.
                    let face_here = (part.slot == "head" && skin_here.is_some()).then_some(face);
                    library.at_dressed(install, path, dye, skin_here, face_here, materials, images)
                })
                .unwrap_or_else(|| untextured.clone());
            pieces.push(OutfitPiece {
                blade: None,
                mesh: shape.mesh,
                skin: shape.skin,
                material,
                is_eye,
                transform: Transform::default(),
            });
        }
        assets.parts.push(OutfitPart {
            weapon: None,
            muzzle: None,
            slot: part.slot.clone(),
            pieces,
        });
    }
    assets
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

/// The pieces of a held weapon, read from the model its equipment item names.
/// The model's own material gives it the weapon's textures; a material the
/// install lacks leaves a plain dark metal.
fn weapon_assets(
    install: &tor_vfs::Install,
    path: &str,
    slot: &str,
    blade: Option<[f32; 3]>,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Option<OutfitPart> {
    let bytes = install.read(path)?.ok()?;
    let model = fmt_swtor::gr2::read(&bytes).ok()?;
    let material = model
        .materials
        .first()
        .and_then(|name| fmt_swtor::mat::install_path(name))
        .and_then(|path| library.at(install, &path, materials, images))
        .unwrap_or_else(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.16, 0.16, 0.18),
                metallic: 0.7,
                perceptual_roughness: 0.4,
                ..default()
            })
        });
    // A weapon's model is authored in its hand bone's own frame, so it hangs
    // from `RightWeapon` (or `LeftWeapon`, or a stowing socket) with no turn
    // of its own. Checked by eye on a lightsaber, which holds its hilt
    // upright through both fists in the Jedi Knight's guard and hangs
    // straight down at the hip, and on a rifle, which aims forward from the
    // shoulder. SWTOR-Model-Viewer's converter reaches the same grip (see
    // docs/REFERENCES.md). An earlier quarter turn for sabers laid the blade
    // flat.
    //
    // `OPENHERO_WEAPON_TURN` / `OPENHERO_GUN_TURN` ("x y z" degrees, applied
    // in that order) give melee and ranged weapons a turn, for checking a
    // grip against the game.
    let turn = Quat::IDENTITY;
    let var = if slot == "ranged" {
        "OPENHERO_GUN_TURN"
    } else {
        "OPENHERO_WEAPON_TURN"
    };
    let turn = std::env::var(var)
        .ok()
        .and_then(|v| {
            let d: Vec<f32> = v
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            (d.len() == 3).then(|| {
                Quat::from_euler(
                    EulerRot::ZYX,
                    d[2].to_radians(),
                    d[1].to_radians(),
                    d[0].to_radians(),
                )
            })
        })
        .unwrap_or(turn);
    let mut pieces: Vec<OutfitPiece> = viewer::model::meshes(&model)
        .into_iter()
        .map(|(_, mesh)| OutfitPiece {
            blade: None,
            mesh: meshes.add(mesh),
            skin: None,
            material: material.clone(),
            is_eye: false,
            transform: Transform::from_rotation(turn),
        })
        .collect();
    // A lightsaber's blade is built by the game, not stored in the hilt. It
    // grows from each `fx_saber` emitter along the emitter's local -Y.
    if let Some(colour) = blade {
        let glow = materials.add(StandardMaterial {
            base_color: Color::srgb(colour[0], colour[1], colour[2]),
            emissive: LinearRgba::rgb(colour[0] * 4.0, colour[1] * 4.0, colour[2] * 4.0),
            unlit: true,
            ..default()
        });
        let blade_mesh = meshes.add(Mesh::from(Cylinder::new(0.012, 1.0)));
        for attachment in &model.attachments {
            if attachment.name != "fx_saber" && !attachment.name.starts_with("fx_saber_") {
                continue;
            }
            // The attachment matrix is flat and row-major. A saber's blade
            // runs from its `fx_saber` emitter toward the matching `fx_clash`
            // point, which settles the direction at both ends of a dualsaber.
            let matrix = attachment.matrix;
            let from = Vec3::new(matrix[12], matrix[13], matrix[14]);
            let suffix = attachment.name.strip_prefix("fx_saber").unwrap_or("");
            let clash = format!("fx_clash{suffix}");
            let axis = model
                .attachments
                .iter()
                .find(|other| other.name == clash)
                .map(|other| Vec3::new(other.matrix[12], other.matrix[13], other.matrix[14]) - from)
                .unwrap_or_else(|| -Vec3::new(matrix[1], matrix[5], matrix[9]));
            let axis = (turn * axis).normalize_or_zero();
            if axis.length_squared() < 0.5 {
                continue;
            }
            let at = turn * from * viewer::model::GR2_TO_METRES;
            pieces.push(OutfitPiece {
                blade: Some((at, axis)),
                mesh: blade_mesh.clone(),
                skin: None,
                material: glow.clone(),
                is_eye: false,
                transform: Transform {
                    translation: at + axis * 0.5,
                    rotation: Quat::from_rotation_arc(Vec3::Y, axis),
                    scale: Vec3::ONE,
                },
            });
        }
    }
    if pieces.is_empty() {
        return None;
    }
    // A gun's model marks the tip of its barrel with an `fx_muzzle`
    // attachment, which is where its bolts start.
    let muzzle = model
        .attachments
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("fx_muzzle"))
        .map(|a| {
            turn * Vec3::new(a.matrix[12], a.matrix[13], a.matrix[14])
                * viewer::model::GR2_TO_METRES
        });
    Some(OutfitPart {
        slot: slot.into(),
        pieces,
        weapon: Some(driven::weapon_from_model(path, slot)),
        muzzle,
    })
}

/// A model's pieces, skinned where its vertices hang from the skeleton and
/// drawn as the file has them where they do not. A model whose meshes are all
/// unweighted is drawn the way it always was.
fn skinned_pieces(
    model: &fmt_swtor::gr2::Model,
    set: &AnimationSet,
    meshes: &mut Assets<Mesh>,
    cloth_at: &std::collections::HashMap<String, usize>,
) -> Vec<PieceMesh> {
    let skinned = viewer::model::skinned_with(model, &set.skeleton, cloth_at);
    if skinned.is_empty() {
        return viewer::model::meshes(model)
            .into_iter()
            .map(|(_, mesh)| PieceMesh {
                mesh: meshes.add(mesh),
                skin: None,
                group: None,
            })
            .collect();
    }
    skinned
        .into_iter()
        .map(|part| PieceMesh {
            mesh: meshes.add(part.mesh),
            skin: Some(part.skin),
            group: part.group,
        })
        .collect()
}

fn attach_outfit(
    commands: &mut Commands,
    set: &std::sync::Arc<AnimationSet>,
    root: Entity,
    outfit: OutfitAssets,
    speaks: bool,
    who: (&str, Option<&str>),
) {
    let OutfitAssets {
        parts,
        notes: _,
        cloth,
        cloth_rests,
    } = outfit;
    // One entity a skeleton joint, under the root. The GPU skins every
    // piece of the body from these; [`animate_skinned_bodies`] poses them.
    let rest = viewer::model::joint_transforms(&viewer::model::pose_world(
        &set.skeleton,
        &set.idle,
        &set.idle_bone,
        0.0,
    ));
    let mut joints: Vec<Entity> = rest
        .into_iter()
        .map(|at| {
            let joint = commands.spawn((at, Visibility::Inherited)).id();
            commands.entity(root).add_child(joint);
            joint
        })
        .collect();
    // A cloth joint follows the skeleton's own, one a particle, in the order
    // `cloth_rests` was built. It starts at the particle's rest place with no
    // turn, which is the same place the simulation starts from.
    let skeleton_joints = joints.len();
    let cloth_joints: Vec<Entity> = cloth_rests
        .iter()
        .map(|at| {
            let joint = commands
                .spawn((
                    Transform::from_translation(Vec3::from(*at)),
                    Visibility::Inherited,
                ))
                .id();
            commands.entity(root).add_child(joint);
            joint
        })
        .collect();
    joints.extend(cloth_joints.iter().copied());
    let inverse_bind = viewer::model::inverse_bindposes_with(&set.skeleton, &cloth_rests);
    let cloth: Vec<ClothRun> = cloth
        .into_iter()
        .map(|piece| ClothRun {
            joints: piece
                .joints
                .iter()
                .map(|at| cloth_joints[at - skeleton_joints])
                .collect(),
            sim: swtor_world::cloth::Sim::new(piece.cloth),
        })
        .collect();
    let head = set
        .skeleton
        .skeleton
        .iter()
        .position(|bone| bone.name.eq_ignore_ascii_case("Head"));
    // A held weapon hangs from the skeleton's own weapon bones: `RightWeapon`
    // for a main hand and `LeftWeapon` for an off hand. Both are on the body
    // type's skeleton (`bmanew_skeleton.gr2`), beside the back sockets the
    // game uses for a stowed weapon.
    let right_weapon = set
        .skeleton
        .skeleton
        .iter()
        .position(|bone| bone.name.eq_ignore_ascii_case("RightWeapon"));
    let left_weapon = set
        .skeleton
        .skeleton
        .iter()
        .position(|bone| bone.name.eq_ignore_ascii_case("LeftWeapon"));
    let mut skinned = Vec::new();
    let mut melee_pieces = Vec::new();
    let mut ranged_pieces = Vec::new();
    let mut head_pieces = Vec::new();
    let mut helmet_pieces = Vec::new();
    let mut weapon_homes: Vec<(Entity, Entity, Entity)> = Vec::new();
    let mut melee_kind = None;
    let mut ranged_kind = None;
    let mut muzzle = None;
    for part in parts {
        let weapon = WEAPON_SLOTS.contains(&part.slot.as_str());
        // The muzzle is an empty point under the same joint as the gun, and
        // it moves with the gun between hand and socket.
        if let Some(at) = part.muzzle
            && muzzle.is_none()
        {
            let hand = match part.slot.as_str() {
                "offhand" => left_weapon,
                _ => right_weapon,
            }
            .map(|i| joints[i]);
            if let Some(hand) = hand {
                let point = commands
                    .spawn((Transform::from_translation(at), Visibility::Inherited))
                    .id();
                commands.entity(hand).add_child(point);
                if let Some(kind) = part.weapon
                    && let Some(socket) = driven::stow_socket(kind, part.slot == "offhand")
                    && let Some(i) = set
                        .skeleton
                        .skeleton
                        .iter()
                        .position(|bone| bone.name.eq_ignore_ascii_case(socket))
                {
                    weapon_homes.push((point, hand, joints[i]));
                }
                muzzle = Some(point);
            }
        }
        let ranged_weapon = part.slot == "ranged";
        // The `face` slot is the helmet or mask a look wears: its models are
        // named `face_gehelmet…`, `face_bhhelmet…` and the like, while the
        // `head` slot is the face underneath.
        let is_helmet = part.slot == "face";
        let is_head = part.slot == "head";
        for piece in part.pieces {
            // A character does not cast a lamp's shadow. A lamp's shadow map
            // covers a whole room, so on a face a centimetre of skin is a few
            // texels and the hair's own shadow lands on the cheek as blotches.
            // The game's characters are lit by its baked light, with no
            // dynamic shadow of their own, so they look closer this way too.
            let drawn = commands
                .spawn((
                    Mesh3d(piece.mesh),
                    MeshMaterial3d(piece.material),
                    piece.transform,
                    NotShadowCaster,
                ))
                .id();
            if piece.is_eye {
                commands.entity(drawn).insert(viewer::eye::EyeMesh);
            }
            if let Some((hilt, axis)) = piece.blade {
                commands
                    .entity(drawn)
                    .insert(driven::SaberBlade::new(hilt, axis));
            }
            if weapon {
                if ranged_weapon {
                    ranged_pieces.push(drawn);
                } else {
                    melee_pieces.push(drawn);
                }
            }
            if is_helmet {
                helmet_pieces.push(drawn);
            }
            if is_head {
                head_pieces.push(drawn);
            }
            match piece.skin {
                // A skinned piece's vertices are placed on the whole body,
                // so it hangs off the root; the joints move it.
                Some(_) => {
                    commands.entity(root).add_child(drawn);
                    skinned.push(drawn);
                }
                // A piece with no weights is drawn as the file has it: on the
                // weapon bone for a hand slot, on the head joint for a head
                // part, and on the root otherwise.
                None => {
                    let parent = match part.slot.as_str() {
                        "mainhand" | "ranged" => right_weapon.map(|i| joints[i]),
                        "offhand" => left_weapon.map(|i| joints[i]),
                        slot if is_head_part(slot) => head.map(|i| joints[i]),
                        _ => None,
                    }
                    .unwrap_or(root);
                    commands.entity(parent).add_child(drawn);
                    // A weapon also has a socket on the body where it is
                    // stowed out of combat: a hip for a saber or pistol,
                    // the back for a rifle, staff or cannon.
                    if weapon
                        && let Some(kind) = part.weapon
                        && let Some(socket) = driven::stow_socket(kind, part.slot == "offhand")
                        && let Some(at) = set
                            .skeleton
                            .skeleton
                            .iter()
                            .position(|bone| bone.name.eq_ignore_ascii_case(socket))
                    {
                        weapon_homes.push((drawn, parent, joints[at]));
                    }
                    if weapon && let Some(kind) = part.weapon {
                        if ranged_weapon {
                            ranged_kind.get_or_insert(kind);
                        } else if part.slot == "mainhand" {
                            melee_kind = Some(kind);
                        } else if melee_kind == Some(swtor_world::clipset::Weapon::Saber) {
                            melee_kind = Some(swtor_world::clipset::Weapon::DualSaber);
                        }
                    }
                }
            }
        }
    }
    // A record that names both keeps the melee weapon in hand and the gun
    // holstered until a cutscene asks for it.
    let melee_in_hand = !melee_pieces.is_empty();
    for piece in &ranged_pieces {
        if melee_in_hand {
            commands.entity(*piece).insert(Visibility::Hidden);
        }
    }
    commands.entity(root).insert(SkinnedBody {
        set: set.clone(),
        joints,
        pieces: skinned,
        speaks,
        body_type: who.0.to_string(),
        spawner: who.1.map(str::to_string),
        weights: idle_weights(),
        phase: 0.0,
        aim: 0.0,
        cutscene_anim: CutsceneAnim::default(),
        weapon: melee_kind.or(ranged_kind),
        muzzle,
        weapon_homes,
        stowed: false,
        stow_wait: 0.0,
        melee_pieces,
        ranged_pieces,
        weapon_drawn: true,
        head_pieces,
        helmet_pieces,
        helmet_hidden: false,
        look_at_target: None,
        look_at_yaw: 0.0,
        look_at_pitch: 0.0,
        inverse_bind,
        cloth,
    });
}

/// Dresses one area NPC in its whole look: the spawner's record's
/// appearance, every slot's mesh and material, skinned to the skeleton of
/// its own body type and playing that body type's idle. Answers whether it
/// drew anything; a reason it did not is put in the log.
#[allow(clippy::too_many_arguments)]
fn dress_area_npc(
    commands: &mut Commands,
    game: &mut Game,
    install: &tor_vfs::Install,
    catalog: &viewer::talk::PrototypeCatalog,
    spawner: &viewer::model::Spawner,
    sets: &mut std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: &mut Option<String>,
    placed: &mut Vec<(String, Vec3, String)>,
    aliases: &mut std::collections::HashMap<String, String>,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> bool {
    let appearance = match viewer::appearance::appearance_for_spawner(install, catalog, spawner) {
        Ok(appearance) => appearance,
        Err(e) => {
            game.log.push(format!("look {}: {e}", spawner.name));
            return false;
        }
    };
    let outfit = viewer::appearance::outfit_for_appearance(install, &appearance);
    // The colours the record names: the character's own skin, and the dye
    // its garment slots carry. A missing table leaves the art's own colours.
    let skin = viewer::appearance::skin_colour(install, &appearance);
    let dyes = viewer::appearance::look_dyes(install, &appearance);
    let face = viewer::appearance::face_layers(install, &appearance);
    // An area often places one character twice, a spawner for each stage of
    // the story (`kira_carsen` and `kira_carsen_ship`, 10 cm apart), and the
    // game shows only one of them. Drawing both put a second face over the
    // first. The same look within 1.5 m of one already drawn is not drawn
    // again, and its name points at the one that was.
    let look: String = std::iter::once(outfit.body_type.as_str())
        .chain(outfit.parts.iter().map(|part| part.mesh.as_str()))
        .collect::<Vec<_>>()
        .join("|");
    let at = Vec3::from(spawner.position);
    if let Some((_, _, kept)) = placed
        .iter()
        .find(|(other, place, _)| *other == look && place.distance(at) < 1.5)
    {
        aliases.insert(spawner.name.clone(), kept.clone());
        game.log.push(format!(
            "look {}: the same as {kept}, drawn once",
            spawner.name
        ));
        return true;
    }
    if std::env::var("OPENHERO_LOOK_TRACE").is_ok() {
        println!(
            "look trace {}: body {}, parts {:?}, unresolved {:?}",
            spawner.name,
            outfit.body_type,
            outfit
                .parts
                .iter()
                .map(|p| format!("{} {}", p.slot, p.mesh))
                .collect::<Vec<_>>(),
            outfit.unresolved
        );
    }
    let Some(set) = body_set(install, game, sets, clip_names, &outfit.body_type) else {
        return false;
    };
    let mut assets = outfit_assets(
        install, &outfit, &set, skin, &dyes, &face, library, meshes, materials, images,
    );
    let weapons =
        viewer::appearance::weapon_meshes_for_spawner(install, catalog, spawner, &outfit.body_type);
    for (slot, path, blade) in [
        ("mainhand", weapons.melee, weapons.blade),
        ("ranged", weapons.ranged, None),
    ] {
        let Some(path) = path else {
            continue;
        };
        if let Some(part) = weapon_assets(
            install, &path, slot, blade, library, meshes, materials, images,
        ) {
            game.log.push(format!(
                "look {}: {slot} weapon {}",
                spawner.name,
                file_name(&path)
            ));
            assets.parts.push(part);
        }
    }
    if assets.parts.is_empty() {
        game.log
            .push(format!("look {}: no part could be drawn", spawner.name));
        return false;
    }
    placed.push((look, at, spawner.name.clone()));
    let root = commands
        .spawn((
            Transform::from_translation(Vec3::from(spawner.position))
                .with_rotation(viewer::model::bevy_turn(spawner.rotation)),
            Visibility::Inherited,
            AreaNpc,
        ))
        .id();
    let line = format!(
        "look {}: body {}, {} parts, at {:.1?}",
        spawner.name,
        outfit.body_type,
        assets.parts.len(),
        spawner.position
    );
    println!("{line}");
    game.log.push(line);
    if skin.is_some() || !dyes.is_empty() {
        let line = format!(
            "look {}: skin {skin:?}, {} dyed slot(s)",
            spawner.name,
            dyes.len()
        );
        println!("{line}");
        game.log.push(line);
    }
    if !assets.cloth_rests.is_empty() {
        let line = format!(
            "look {}: {} cloth joints for its hair and skirts",
            spawner.name,
            assets.cloth_rests.len()
        );
        println!("{line}");
        game.log.push(line);
    }
    attach_outfit(
        commands,
        &set,
        root,
        assets,
        false,
        (outfit.body_type.as_str(), Some(spawner.name.as_str())),
    );
    true
}

/// The skeleton and clips for a body type, read once a run. A body type
/// whose clips cannot be read is remembered as a failure, so every NPC of
/// that type costs one attempt rather than one each.
fn body_set(
    install: &tor_vfs::Install,
    game: &mut Game,
    sets: &mut std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: &mut Option<String>,
    body_type: &str,
) -> Option<std::sync::Arc<AnimationSet>> {
    sets.entry(body_type.to_string())
        .or_insert_with(|| {
            // The clip names come from the install's own animation lists,
            // read the first time a body type is needed.
            let names =
                clip_names.get_or_insert_with(|| swtor_world::clips::game_clip_names(install));
            match body_type_set(install, names, body_type) {
                Ok(set) => Some(std::sync::Arc::new(set)),
                Err(e) => {
                    game.log.push(format!("look: body type {body_type}: {e}"));
                    None
                }
            }
        })
        .clone()
}

/// The player wears `name`'s whole look, skinned to its body type and
/// playing that body type's idle and walk clips. The body is only dressed in
/// an area; without one the placeholder stays. Answers the root it spawned.
#[allow(clippy::too_many_arguments)]
fn dress_player(
    commands: &mut Commands,
    game: &mut Game,
    install: &tor_vfs::Install,
    catalog: &viewer::talk::PrototypeCatalog,
    sets: &mut std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: &mut Option<String>,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    name: &str,
) -> Option<Entity> {
    let appearance = match player_appearance(install, catalog, name) {
        Ok(appearance) => appearance,
        Err(e) => {
            let line = format!("player {name}: {e}");
            println!("{line}");
            game.log.push(line);
            return None;
        }
    };
    dress_player_as(
        commands,
        game,
        install,
        catalog,
        sets,
        clip_names,
        library,
        meshes,
        materials,
        images,
        name,
        &appearance,
    )
}

/// The file the character creator saves the player's own character to:
/// `character.look` in OpenHero's settings folder.
fn character_file() -> Option<std::path::PathBuf> {
    input::settings_dir().map(|dir| dir.join("character.look"))
}

/// The first usable player in `OPENHERO_PLAYER`'s list. `character` counts
/// only when the creator has saved a character to `saved`; any other name
/// is taken as it is. When nothing in the list is usable, the player is the
/// default test model.
fn pick_player(list: &str, saved: Option<std::path::PathBuf>) -> String {
    for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        if !name.eq_ignore_ascii_case("character") {
            return name.to_string();
        }
        if let Some(path) = saved.as_ref().filter(|p| p.is_file()) {
            return format!("{LOOK_PREFIX}{}", path.display());
        }
    }
    DEFAULT_PLAYER_MODEL.to_string()
}

/// What a player record name starts with when it names a saved look file
/// rather than a record in the install.
const LOOK_PREFIX: &str = "look:";

/// The appearance a player record name gives: a record in the install
/// (`npc.…`, `npp.…`), or with `look:<file>` a saved look such as the one
/// the character creator writes.
fn player_appearance(
    install: &tor_vfs::Install,
    catalog: &viewer::talk::PrototypeCatalog,
    name: &str,
) -> Result<fmt_swtor::appearance::Appearance, String> {
    if let Some(path) = name.strip_prefix(LOOK_PREFIX) {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let record = fmt_swtor::appearance::parse(&text).map_err(|e| format!("{path}: {e}"))?;
        return record.appearance();
    }
    viewer::appearance::appearance_for_record(install, catalog, name)
}

/// As [`dress_player`], from an appearance already read: the creator's
/// draft, or a record or saved look. `name` is only for the log, and names
/// the record whose weapons the body carries when it is one.
#[allow(clippy::too_many_arguments)]
fn dress_player_as(
    commands: &mut Commands,
    game: &mut Game,
    install: &tor_vfs::Install,
    catalog: &viewer::talk::PrototypeCatalog,
    sets: &mut std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: &mut Option<String>,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    name: &str,
    appearance: &fmt_swtor::appearance::Appearance,
) -> Option<Entity> {
    dress_unit(
        commands, game, install, catalog, sets, clip_names, library, meshes, materials, images,
        name, appearance, PLAYER,
    )
}

/// Builds a fighting unit's body from a whole look, and gives it the unit's
/// sim id. The player and the area's practice foes are both built this way.
/// `name` is the record whose weapons the body carries, when it is one, and
/// names the unit in the log.
#[allow(clippy::too_many_arguments)]
fn dress_unit(
    commands: &mut Commands,
    game: &mut Game,
    install: &tor_vfs::Install,
    catalog: &viewer::talk::PrototypeCatalog,
    sets: &mut std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: &mut Option<String>,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    name: &str,
    appearance: &fmt_swtor::appearance::Appearance,
    id: EntityId,
) -> Option<Entity> {
    let who = if id == PLAYER {
        "player".to_string()
    } else {
        format!("foe #{}", id.0)
    };
    let say = |game: &mut Game, line: String| {
        println!("{line}");
        game.log.push(line);
    };
    let appearance = appearance.clone();
    let outfit = viewer::appearance::outfit_for_appearance(install, &appearance);
    let skin = viewer::appearance::skin_colour(install, &appearance);
    let dyes = viewer::appearance::look_dyes(install, &appearance);
    let face = viewer::appearance::face_layers(install, &appearance);
    let Some(set) = body_set(install, game, sets, clip_names, &outfit.body_type) else {
        return None;
    };
    let mut assets = outfit_assets(
        install, &outfit, &set, skin, &dyes, &face, library, meshes, materials, images,
    );
    let weapons = catalog
        .fields_by_name(install, name)
        .ok()
        .map(|record| {
            viewer::appearance::weapon_meshes_for_record(
                install,
                catalog,
                &record,
                &outfit.body_type,
            )
        })
        .unwrap_or_default();
    for (slot, path, blade) in [
        ("mainhand", weapons.melee, weapons.blade),
        ("ranged", weapons.ranged, None),
    ] {
        let Some(path) = path else {
            continue;
        };
        if let Some(part) = weapon_assets(
            install, &path, slot, blade, library, meshes, materials, images,
        ) {
            say(
                game,
                format!("{who} {name}: {slot} weapon {}", file_name(&path)),
            );
            assets.parts.push(part);
        }
    }
    if assets.parts.is_empty() {
        say(game, format!("{who} {name}: no part could be drawn"));
        return None;
    }
    let parts = assets.parts.len();
    // The root only carries the sim's body id and the state tint; its own
    // material is never drawn, so a stagger does not recolour a garment.
    let colour = Color::srgb(0.25, 0.45, 0.85);
    let paint = materials.add(StandardMaterial {
        base_color: colour,
        ..default()
    });
    let root = commands
        .spawn((
            Transform::default(),
            Visibility::Inherited,
            Body(id),
            Tint(paint, colour),
        ))
        .id();
    if !assets.cloth_rests.is_empty() {
        say(
            game,
            format!(
                "{who} {name}: {} cloth joints for its hair and skirts",
                assets.cloth_rests.len()
            ),
        );
    }
    attach_outfit(
        commands,
        &set,
        root,
        assets,
        false,
        (outfit.body_type.as_str(), None),
    );
    say(
        game,
        format!(
            "{who} {name}: body {}, {parts} parts, idle {:.1} s, walk {:.1} s, run {:.1} s, back {:.1}/{:.1} s",
            outfit.body_type,
            set.idle.length,
            set.walk.length,
            set.run.length,
            set.walk_back.length,
            set.run_back.length
        ),
    );
    if skin.is_some() || !dyes.is_empty() {
        say(
            game,
            format!(
                "{who} {name}: skin {skin:?}, hair {:?}, eyes {:?}, {} dyed slot(s)",
                dyes.get("hair").map(|d| d.0),
                dyes.get("eyes").map(|d| d.0),
                dyes.len()
            ),
        );
    }
    Some(root)
}

/// Builds the player named by `OPENHERO_PLAYER`, when one is set, and lists
/// the models the options screen can build later. Nothing else is decoded
/// here, so an area load costs what it did before the menu rows existed. The
/// test looks decode into a budget of their own, so they do not shrink the
/// area's NPCs.
#[allow(clippy::too_many_arguments)]
fn dress_env_player(
    commands: &mut Commands,
    game: &mut Game,
    install: &tor_vfs::Install,
    catalog: &viewer::talk::PrototypeCatalog,
    sets: &mut std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: &mut Option<String>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> viewer::materials::Library {
    let from_env = match std::env::var("OPENHERO_PLAYER") {
        Ok(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("none")
                || trimmed.eq_ignore_ascii_case("off")
            {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        // The player's own character, once the creator has saved one;
        // until then the default test model.
        Err(_) => Some(character_file().filter(|path| path.is_file()).map_or_else(
            || DEFAULT_PLAYER_MODEL.to_string(),
            |path| format!("{LOOK_PREFIX}{}", path.display()),
        )),
    };
    // `OPENHERO_PLAYER=character` asks for the saved character by name. A
    // list separated by commas is tried in order, so
    // `character,npc.companion.jedi_knight.kira_carsen` is the saved
    // character when there is one and Kira until then.
    let from_env = from_env.map(|name| pick_player(&name, character_file()));
    let mut slots: Vec<TestSlot> = vec![];
    if let Some(name) = &from_env {
        slots.push(TestSlot {
            label: model_label(name),
            record: name.clone(),
            body: None,
        });
    }
    for (label, record) in TEST_PLAYERS {
        if from_env.as_deref() != Some(record) {
            slots.push(TestSlot {
                label: label.to_string(),
                record: record.to_string(),
                body: None,
            });
        }
    }
    let mut library = viewer::materials::Library::with_budget(viewer::materials::TEXEL_BUDGET);
    let mut active = None;
    if let Some(name) = &from_env
        && let Some(entity) = dress_player(
            commands,
            game,
            install,
            catalog,
            sets,
            clip_names,
            &mut library,
            meshes,
            materials,
            images,
            name,
        )
    {
        slots[0].body = Some(entity);
        active = Some(0);
    }
    game.menu.player = 0;
    game.menu.players = slots.iter().map(|slot| slot.label.clone()).collect();
    commands.insert_resource(TestPlayers { slots, active });
    library
}

/// "kira_carsen" from a record path, for the options row.
fn model_label(record: &str) -> String {
    if record.starts_with(LOOK_PREFIX) {
        return creator::LABEL.to_string();
    }
    let last = record.rsplit('.').next().unwrap_or(record);
    last.split('_')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A head's meshes and material, read from the player's install: the head
/// model, any attachment models, and the material the index names with its
/// diffuse texture (decoded here, never stored).
fn head_assets(
    install: &tor_vfs::Install,
    head: &viewer::appearance::Head,
    library: &mut viewer::materials::Library,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Result<HeadAssets, String> {
    let read = |path: &str| -> Result<Vec<u8>, String> {
        install
            .read(path)
            .ok_or_else(|| format!("{} is not in the install", file_name(path)))?
            .map(|bytes| bytes.to_vec())
            .map_err(|e| e.to_string())
    };
    let model = fmt_swtor::gr2::read(&read(&head.mesh)?).map_err(|e| e.to_string())?;
    let mut pieces: Vec<Handle<Mesh>> = viewer::model::meshes(&model)
        .into_iter()
        .map(|(_, mesh)| meshes.add(mesh))
        .collect();
    if pieces.is_empty() {
        return Err(format!("{} has no meshes", file_name(&head.mesh)));
    }
    for attachment in &head.attachments {
        let Ok(bytes) = read(attachment) else {
            continue;
        };
        let Ok(model) = fmt_swtor::gr2::read(&bytes) else {
            continue;
        };
        pieces.extend(
            viewer::model::meshes(&model)
                .into_iter()
                .map(|(_, mesh)| meshes.add(mesh)),
        );
    }
    // The head's own material, through the same library the area's props
    // use, so its textures, gloss, cut-outs and two-sided faces come with
    // it. A material the install does not have leaves the stand-in skin.
    let material = head
        .material
        .as_deref()
        .and_then(|path| library.at(install, path, materials, images))
        .unwrap_or_else(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(0.62, 0.5, 0.44),
                perceptual_roughness: 0.75,
                ..default()
            })
        });
    Ok(HeadAssets {
        meshes: pieces,
        material,
    })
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

/// A file from the install by path or 16-hex-digit hash.
fn read_install(spec: &str) -> Result<Vec<u8>, String> {
    let root = tor_vfs::Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let hash = (spec.len() == 16)
        .then(|| u64::from_str_radix(spec, 16).ok())
        .flatten()
        .unwrap_or_else(|| tor_vfs::hash::file_hash(spec));
    let bytes = install
        .read_hash(hash)
        .ok_or("not in the install")?
        .map_err(|e| e.to_string())?;
    Ok(bytes.to_vec())
}

fn load_model(spec: &str) -> Result<fmt_swtor::gr2::Model, String> {
    fmt_swtor::gr2::read(&read_install(spec)?).map_err(|e| e.to_string())
}

/// The skeleton and idle clip of one body type, read from `install`.
///
/// A humanoid body type (`bmn`, `bfn`, `bma`, ...) has its skeleton at
/// `/resources/art/dynamic/spec/<type>new_skeleton.gr2` and its clips under
/// `/resources/anim/humanoid/<type>new/`. A creature's (`protocol`,
/// `astromech`, `assassin`, ...) drops the `new`: C2-N2's skeleton is
/// `spec/protocol_skeleton.gr2` and his clips are under
/// `/resources/anim/droid/protocol/`. The clip's folder is found through the
/// install's own animation lists, so a creature's category (`droid`,
/// `creature`, ...) does not have to be known. The idle is
/// `cc_stand_idle_1` where the body type has one, and otherwise the first
/// clip whose name holds `idle`.
fn body_type_set(
    install: &tor_vfs::Install,
    clip_names: &str,
    body_type: &str,
) -> Result<AnimationSet, String> {
    let read = |path: &str| -> Option<Vec<u8>> {
        match install.read(path) {
            Some(Ok(bytes)) => Some(bytes.into_owned()),
            _ => None,
        }
    };
    let mut skeleton = None;
    let mut folder = body_type.to_string();
    for stem in [format!("{body_type}new"), body_type.to_string()] {
        let path = format!("/resources/art/dynamic/spec/{stem}_skeleton.gr2");
        if let Some(bytes) = read(&path) {
            skeleton = Some(fmt_swtor::gr2::read(&bytes).map_err(|e| format!("{path}: {e}"))?);
            folder = stem;
            break;
        }
    }
    let skeleton = skeleton.ok_or_else(|| format!("no skeleton for body type {body_type}"))?;
    let clip_path = |name: &str| -> Option<String> {
        swtor_world::clips::choose(clip_names.lines(), &format!("{folder}/{name}"))
            .map(str::to_string)
    };
    let load = |path: &str| -> Result<fmt_swtor::jba::Jba, String> {
        let mut clip =
            fmt_swtor::jba::read(&read(path).ok_or_else(|| format!("{path}: not in the install"))?)
                .map_err(|e| format!("{path}: {e}"))?;
        if !clip.bones.iter().all(|bone| bone.name.is_some()) {
            let names = swtor_world::clips::network_names(install, path)
                .ok_or_else(|| format!("{path}: no network names its bones"))?;
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            clip.name_bones(&names);
        }
        Ok(clip)
    };
    let idle_path = ["cc_stand_idle_1", "idle"]
        .iter()
        .find_map(|name| clip_path(name))
        .ok_or_else(|| format!("no idle clip under {folder}/"))?;
    let idle = load(&idle_path)?;
    // Each gait takes its own clip where the body type has one. A body type
    // with no animation of its own keeps the nearest clip it has, so a look
    // never loses its NPCs to a missing clip.
    let pick = |names: &[&str], fallback: &fmt_swtor::jba::Jba| {
        for name in names {
            let Some(path) = clip_path(name) else {
                continue;
            };
            match load(&path) {
                Ok(clip) => return clip,
                Err(e) => eprintln!("clips: {e}; {name} falls back"),
            }
        }
        fallback.clone()
    };
    let walk = pick(&["mv_walk_forward", "walk"], &idle);
    let run = pick(&["mv_run_forward", "run"], &walk);
    let walk_back = pick(&["mv_walk_back", "walk_back"], &walk);
    let run_back = pick(&["mv_run_back", "run_back"], &run);
    let strafe_left = strafe_clip(&walk, 90.0, -12.0);
    let strafe_right = strafe_clip(&walk, -90.0, 12.0);
    let run_strafe_left = strafe_clip(&run, 90.0, -12.0);
    let run_strafe_right = strafe_clip(&run, -90.0, 12.0);
    let idle_bone = viewer::model::match_bones(&skeleton, &idle);
    let walk_bone = viewer::model::match_bones(&skeleton, &walk);
    let run_bone = viewer::model::match_bones(&skeleton, &run);
    let walk_back_bone = viewer::model::match_bones(&skeleton, &walk_back);
    let run_back_bone = viewer::model::match_bones(&skeleton, &run_back);
    Ok(AnimationSet {
        folder,
        skeleton: std::sync::Arc::new(skeleton),
        idle: std::sync::Arc::new(idle),
        walk: std::sync::Arc::new(walk),
        run: std::sync::Arc::new(run),
        walk_back: std::sync::Arc::new(walk_back),
        run_back: std::sync::Arc::new(run_back),
        strafe_left: std::sync::Arc::new(strafe_left),
        strafe_right: std::sync::Arc::new(strafe_right),
        run_strafe_left: std::sync::Arc::new(run_strafe_left),
        run_strafe_right: std::sync::Arc::new(run_strafe_right),
        idle_bone,
        walk_bone: walk_bone.clone(),
        run_bone: run_bone.clone(),
        walk_back_bone,
        run_back_bone,
        strafe_left_bone: walk_bone.clone(),
        strafe_right_bone: walk_bone.clone(),
        run_strafe_left_bone: run_bone.clone(),
        run_strafe_right_bone: run_bone,
    })
}

/// The skeleton the mannequin stands on unless `OPENHERO_SKELETON` names
/// another.
const MANNEQUIN_SKELETON: &str = swtor_world::clips::SKELETON;

/// The clip a moving body plays. `StrafeLeft` and its three siblings are
/// synthesized from the walk and run clips; the install has no side-step
/// clip of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Gait {
    #[default]
    Idle,
    Walk,
    Run,
    WalkBack,
    RunBack,
    StrafeLeft,
    StrafeRight,
    RunStrafeLeft,
    RunStrafeRight,
}

/// The gaits in the order the locomotion weights use.
const GAITS: [Gait; 9] = [
    Gait::Idle,
    Gait::Walk,
    Gait::Run,
    Gait::WalkBack,
    Gait::RunBack,
    Gait::StrafeLeft,
    Gait::StrafeRight,
    Gait::RunStrafeLeft,
    Gait::RunStrafeRight,
];

impl Gait {
    fn index(self) -> usize {
        GAITS.iter().position(|g| *g == self).unwrap_or(0)
    }
}

/// Only the idle has weight when nothing moves.
fn idle_weights() -> [f32; 9] {
    let mut weights = [0.0; 9];
    weights[Gait::Idle.index()] = 1.0;
    weights
}

fn normalize_weights(weights: &mut [f32; 9]) {
    let sum: f32 = weights.iter().sum();
    if sum > 1e-6 {
        for weight in weights.iter_mut() {
            *weight /= sum;
        }
    } else {
        *weights = idle_weights();
    }
}

/// A Morpheme-style 2D blend over the movement direction, with the sprint
/// toggle blending the walk clips into the run clips. The four direction
/// weights are the lobes of the angle, so a diagonal moves half forward and
/// half sideways, and the pose turns half way with it.
fn locomotion_weights(movement: (f32, f32), facing: f32, sprinting: bool) -> [f32; 9] {
    use std::f32::consts::TAU;
    let mut weights = [0.0; 9];
    if movement == (0.0, 0.0) {
        weights[Gait::Idle.index()] = 1.0;
        return weights;
    }
    let off = (movement.0.atan2(movement.1) - facing).rem_euclid(TAU);
    let (sin, cos) = off.sin_cos();
    let (forward, back) = (cos.max(0.0), (-cos).max(0.0));
    let (right, left) = (sin.max(0.0), (-sin).max(0.0));
    let sum = (forward + back + left + right).max(1e-6);
    let run = if sprinting { 1.0 } else { 0.0 };
    let walk = 1.0 - run;
    weights[Gait::Walk.index()] = forward / sum * walk;
    weights[Gait::Run.index()] = forward / sum * run;
    weights[Gait::WalkBack.index()] = back / sum * walk;
    weights[Gait::RunBack.index()] = back / sum * run;
    weights[Gait::StrafeLeft.index()] = left / sum * walk;
    weights[Gait::StrafeRight.index()] = right / sum * walk;
    weights[Gait::RunStrafeLeft.index()] = left / sum * run;
    weights[Gait::RunStrafeRight.index()] = right / sum * run;
    weights
}

/// The clips every stand-in body can play, matched to the game's skeleton
/// once. Each body shares this set; nothing from the install is stored.
#[derive(Resource, Clone)]
struct AnimationSet {
    /// Animation folder name under `/resources/anim/` (`bfnnew`, `bmnnew`,
    /// `protocol`, ...), used to resolve cutscene gesture clips lazily.
    folder: String,
    skeleton: std::sync::Arc<fmt_swtor::gr2::Model>,
    idle: std::sync::Arc<fmt_swtor::jba::Jba>,
    walk: std::sync::Arc<fmt_swtor::jba::Jba>,
    run: std::sync::Arc<fmt_swtor::jba::Jba>,
    walk_back: std::sync::Arc<fmt_swtor::jba::Jba>,
    run_back: std::sync::Arc<fmt_swtor::jba::Jba>,
    strafe_left: std::sync::Arc<fmt_swtor::jba::Jba>,
    strafe_right: std::sync::Arc<fmt_swtor::jba::Jba>,
    run_strafe_left: std::sync::Arc<fmt_swtor::jba::Jba>,
    run_strafe_right: std::sync::Arc<fmt_swtor::jba::Jba>,
    idle_bone: Vec<Option<usize>>,
    walk_bone: Vec<Option<usize>>,
    run_bone: Vec<Option<usize>>,
    walk_back_bone: Vec<Option<usize>>,
    run_back_bone: Vec<Option<usize>>,
    strafe_left_bone: Vec<Option<usize>>,
    strafe_right_bone: Vec<Option<usize>>,
    run_strafe_left_bone: Vec<Option<usize>>,
    run_strafe_right_bone: Vec<Option<usize>>,
}

impl AnimationSet {
    fn clip(&self, gait: Gait) -> (&fmt_swtor::jba::Jba, &[Option<usize>]) {
        match gait {
            Gait::Idle => (&self.idle, &self.idle_bone),
            Gait::Walk => (&self.walk, &self.walk_bone),
            Gait::Run => (&self.run, &self.run_bone),
            Gait::WalkBack => (&self.walk_back, &self.walk_back_bone),
            Gait::RunBack => (&self.run_back, &self.run_back_bone),
            Gait::StrafeLeft => (&self.strafe_left, &self.strafe_left_bone),
            Gait::StrafeRight => (&self.strafe_right, &self.strafe_right_bone),
            Gait::RunStrafeLeft => (&self.run_strafe_left, &self.run_strafe_left_bone),
            Gait::RunStrafeRight => (&self.run_strafe_right, &self.run_strafe_right_bone),
        }
    }
}

// The gesture timings (crossfade, hold, release and the pose snapshot's fade)
// are in `data/tuning/animation.txt` (`viewer::tune::Animation`).

/// One cutscene animation clip playing on top of a body's base pose.
struct ActiveGesture {
    clip: std::sync::Arc<fmt_swtor::jba::Jba>,
    bone_map: Vec<Option<usize>>,
    time: f32,
    weight: f32,
    looping: bool,
    /// Seconds spent holding the last frame after the clip ended.
    held: f32,
}

impl ActiveGesture {
    fn new(
        clip: std::sync::Arc<fmt_swtor::jba::Jba>,
        bone_map: Vec<Option<usize>>,
        time: f32,
        looping: bool,
    ) -> Self {
        Self {
            clip,
            bone_map,
            time,
            weight: 0.0,
            looping,
            held: 0.0,
        }
    }
}

/// Cutscene animation state for one skinned body: an optional looping posture
/// (from `Set Posture`), an active gesture, an outgoing gesture being
/// crossfaded out directly into the incoming one, queued follow-up clips, and
/// a frozen snapshot of the last pose that covers any transition the layers
/// alone would snap through.
#[derive(Default)]
struct CutsceneAnim {
    posture: Option<ActiveGesture>,
    gesture: Option<ActiveGesture>,
    outgoing: Option<ActiveGesture>,
    queue: std::collections::VecDeque<ActiveGesture>,
    /// The final local pose of the previous frame, while a cutscene drives it.
    last_pose: Option<Vec<viewer::model::LocalBone>>,
    /// A frozen pose and its remaining weight (1 down to 0).
    snapshot: Option<(Vec<viewer::model::LocalBone>, f32)>,
    /// Set when a transition happens; the next frame freezes `last_pose`.
    capture: bool,
}

impl CutsceneAnim {
    fn is_active(&self) -> bool {
        self.posture.is_some()
            || self.gesture.is_some()
            || self.outgoing.is_some()
            || self.snapshot.is_some()
            || self.capture
    }

    fn clear(&mut self) {
        self.posture = None;
        self.gesture = None;
        self.outgoing = None;
        self.queue.clear();
        self.capture = true;
    }

    fn set_posture(
        &mut self,
        clip: std::sync::Arc<fmt_swtor::jba::Jba>,
        bone_map: Vec<Option<usize>>,
        snap: bool,
    ) {
        if !snap && self.posture.is_some() {
            self.capture = true;
        }
        let mut next = ActiveGesture::new(clip, bone_map, 0.0, true);
        if snap {
            next.weight = 1.0;
        }
        self.posture = Some(next);
    }

    /// Returns the body to its own standing pose, fading the held posture out
    /// over the snapshot so the actor does not pop upright.
    fn clear_posture(&mut self) {
        if self.posture.take().is_some() {
            self.capture = true;
        }
    }

    /// Moves the active gesture into `outgoing`. If a crossfade is already
    /// running, the pose it shows is frozen into the snapshot first, so the
    /// dropped layer fades out instead of vanishing.
    fn retire_current(&mut self) {
        if let Some(prev) = self.gesture.take()
            && prev.weight > 0.01
        {
            if self.outgoing.is_some() {
                self.capture = true;
            }
            self.outgoing = Some(prev);
        }
    }

    /// Starts a new gesture immediately, crossfading from the active gesture
    /// (or the held last frame of a finished one) instead of from idle.
    fn play(&mut self, next: ActiveGesture) {
        self.queue.clear();
        self.retire_current();
        self.gesture = Some(next);
    }

    /// Queues a gesture to start with a crossfade when the active non-looping
    /// gesture nears its end (or immediately when no gesture is active or the
    /// active one already ended and is only holding its last frame).
    fn enqueue(&mut self, next: ActiveGesture) {
        let idle = match &self.gesture {
            None => true,
            Some(g) => !g.looping && g.time >= g.clip.length.max(0.01),
        };
        if idle {
            self.play(next);
        } else {
            self.queue.push_back(next);
        }
    }

    /// Freezes `pose` as the snapshot if a transition asked for one, blends
    /// the snapshot over `pose`, and remembers the result for the next frame.
    fn finish_pose(&mut self, pose: &mut [viewer::model::LocalBone]) {
        if std::mem::take(&mut self.capture)
            && let Some(last) = self.last_pose.take()
        {
            self.snapshot = Some((last, 1.0));
        }
        if let Some((snap, w)) = &self.snapshot {
            viewer::blend::blend_local_masked(pose, snap, viewer::blend::smoothstep(*w), None);
        }
        self.last_pose = Some(pose.to_vec());
    }

    /// Advances playheads and blend weights by `dt` seconds.
    fn step(&mut self, dt: f32) {
        let tune = viewer::tune::Animation::current();
        let rate = 1.0 / tune.gesture_crossfade.max(0.01);
        if let Some((_, w)) = &mut self.snapshot {
            *w -= dt / tune.pose_snapshot.max(0.01);
            if *w <= 1e-4 {
                self.snapshot = None;
            }
        }
        if let Some(posture) = &mut self.posture {
            let len = posture.clip.length.max(0.01);
            posture.time = (posture.time + dt) % len;
            posture.weight = (posture.weight + dt * rate).min(1.0);
        }
        if let Some(out) = &mut self.outgoing {
            let len = out.clip.length.max(0.01);
            if out.looping {
                out.time = (out.time + dt) % len;
            } else {
                out.time = (out.time + dt).min(len);
            }
            out.weight = (out.weight - dt * rate).max(0.0);
            if out.weight <= 1e-4 {
                self.outgoing = None;
            }
        }
        let mut promote_next = false;
        let mut released = false;
        if let Some(gesture) = &mut self.gesture {
            let len = gesture.clip.length.max(0.01);
            if gesture.looping {
                gesture.time = (gesture.time + dt) % len;
                gesture.weight = (gesture.weight + dt * rate).min(1.0);
            } else {
                gesture.time += dt;
                if !self.queue.is_empty() && gesture.time >= (len - tune.gesture_crossfade).max(0.0)
                {
                    promote_next = true;
                }
                if gesture.time >= len {
                    // Hold the last frame, then release slowly to the base pose.
                    gesture.time = len;
                    if !promote_next {
                        gesture.held += dt;
                    }
                    if gesture.held > tune.gesture_hold {
                        gesture.weight -= dt / tune.gesture_release.max(0.01);
                        released = gesture.weight <= 1e-4;
                    }
                } else {
                    gesture.weight = (gesture.weight + dt * rate).min(1.0);
                }
            }
        }
        if promote_next {
            if let Some(next) = self.queue.pop_front() {
                self.retire_current();
                self.gesture = Some(next);
            }
        } else if released {
            self.gesture = None;
        }
    }
}

/// A look skinned by the GPU: its joint entities, which
/// [`animate_skinned_bodies`] poses each frame, and the pieces they skin.
#[derive(Component)]
struct SkinnedBody {
    /// The skeleton and clip of the body type it is made for.
    set: std::sync::Arc<AnimationSet>,
    /// One entity a skeleton joint, in the skeleton's order.
    joints: Vec<Entity>,
    /// The skinned pieces, which [`bind_skins`] gives their joints.
    pieces: Vec<Entity>,
    /// Whether `OPENHERO_FACE_LINE`'s face plays on it: only the stand-in's.
    speaks: bool,
    /// The body type its face is read for (`bfn`, `bmn`, ...).
    body_type: String,
    /// The spawner it stands for, when it is an area NPC.
    spawner: Option<String>,
    /// The blend weights, in [`GAITS`] order. NPCs hold the idle at 1.
    weights: [f32; 9],
    /// Progress through the blended cycle, 0 to 1. The clips are sampled at
    /// this same fraction of their own length, so their feet stay in step
    /// while their lengths differ.
    phase: f32,
    /// The chest's turn from the body's facing, in radians, eased over time.
    aim: f32,
    /// Active cutscene posture, crossfading gestures, and queued clips.
    cutscene_anim: CutsceneAnim,
    /// The weapon the body fights with: its melee weapon if it has one, else
    /// its gun.
    weapon: Option<swtor_world::clipset::Weapon>,
    /// The point at the tip of a gun's barrel, where its bolts start.
    muzzle: Option<Entity>,
    /// Each weapon piece with its hand joint and the socket joint it is
    /// stowed on out of combat.
    weapon_homes: Vec<(Entity, Entity, Entity)>,
    /// Whether the weapon pieces are on their sockets now.
    stowed: bool,
    /// Seconds left before a sheathed weapon goes onto its socket, so the
    /// sheathe clip's hand reaches the socket first.
    stow_wait: f32,
    /// The pieces the look draws for a melee weapon (`mainhand`, `offhand`).
    melee_pieces: Vec<Entity>,
    /// The pieces the look draws for the ranged weapon a record names.
    ranged_pieces: Vec<Entity>,
    /// Whether a cutscene asks for those pieces to be shown.
    weapon_drawn: bool,
    /// The pieces the look draws for its head (the `head` slot).
    head_pieces: Vec<Entity>,
    /// The pieces the look draws for its helmet or mask (the `face` slot).
    helmet_pieces: Vec<Entity>,
    /// Whether a cutscene hid those helmet pieces. A look with no head part
    /// keeps its helmet, because hiding it would leave nothing there.
    helmet_hidden: bool,
    /// Explicit cutscene `Set Look At` override: `None` uses default
    /// speaker/listener tracking, `Some(None)` disables it (`OFF`), and
    /// `Some(Some(e))` tracks `e`.
    look_at_target: Option<Option<Entity>>,
    /// Eased head/neck look-at yaw (radians) in local space.
    look_at_yaw: f32,
    /// Eased head/neck look-at pitch (radians) in local space.
    look_at_pitch: f32,
    /// The inverse bind place of every joint: the skeleton's, then the cloth
    /// particles'. One array serves every piece of the body.
    inverse_bind: Vec<bevy::math::Mat4>,
    /// The cloth models this body wears, stepped every frame.
    cloth: Vec<ClothRun>,
}

/// One cloth model bound to a body: its simulation and one joint a particle.
struct ClothRun {
    sim: swtor_world::cloth::Sim,
    joints: Vec<Entity>,
}

/// Gives a new skinned body's pieces their joints and the skeleton's inverse
/// bind matrices, which is what turns on Bevy's skinning for them.
fn bind_skins(
    mut commands: Commands,
    bodies: Query<&SkinnedBody, Added<SkinnedBody>>,
    mut bindposes: ResMut<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>,
) {
    for body in &bodies {
        let handle = bindposes.add(body.inverse_bind.clone());
        for piece in &body.pieces {
            commands
                .entity(*piece)
                .insert(bevy::mesh::skinning::SkinnedMesh {
                    inverse_bindposes: handle.clone(),
                    joints: body.joints.clone(),
                });
        }
    }
}

/// The clip clock every skinned piece reads, so all the pieces of a look stay
/// in step with each other.
#[derive(Resource, Default)]
struct ClipClock {
    /// Seconds since the first skinned piece was posed. Each body type's
    /// idle takes this modulo its own length.
    phase: f32,
    /// Seconds into the face's line, which loops on its own length.
    face: f32,
}

/// `OPENHERO_FACE_LINE="<conversation> <node>"`: the line's FaceFX face,
/// played over the look's idle clip and looped. The face is read for the
/// look's own body type, so a look with a head speaks the line with its own
/// jaw, lips, eyes and brows.
#[derive(Resource)]
struct FaceLine {
    line: swtor_world::face::SpokenLine,
    /// The body that speaks it: `None` for `OPENHERO_FACE_LINE`'s, which
    /// plays on the stand-in.
    body: Option<Entity>,
    /// Whether it loops. A conversation's line plays once, with its voice.
    looping: bool,
}

/// Spawners that were not drawn because another spawner already drew the
/// same character there, each pointing at the one that was drawn.
#[derive(Resource, Default)]
struct SpeakerAliases(std::collections::HashMap<String, String>);

/// Starts each conversation line's FaceFX face on the speaking body (either
/// the NPC or the player's own dressed head) as the line is reached. Silent
/// cinematic beats and droids without a FaceFX actor are skipped quietly.
fn lip_sync(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut clock: ResMut<ClipClock>,
    area: Option<Res<AreaMaterials>>,
    aliases: Option<Res<SpeakerAliases>>,
    cutscene: Res<CutsceneState>,
    bodies: Query<(Entity, &SkinnedBody, Option<&Body>, &Visibility)>,
) {
    let g = &mut *game;
    let Some(t) = &mut g.talk else { return };
    if t.faced == t.walk.at {
        return;
    }
    t.faced = t.walk.at;
    let (Some(node_id), Some(node), Some(area)) = (t.walk.at, t.walk.node().cloned(), area) else {
        return;
    };
    if node.line.is_none() {
        return;
    }
    let player_speaking = node.speaker.is_none();
    let (entity, body_type, label, female) = if player_speaking {
        let Some((entity, body, _, _)) = bodies.iter().find(|(_, _, sim, vis)| {
            sim.is_some_and(|b| b.0 == PLAYER) && !matches!(**vis, Visibility::Hidden)
        }) else {
            return;
        };
        (
            entity,
            body.body_type.clone(),
            "player".to_string(),
            t.female,
        )
    } else {
        let found = cutscene
            .primary_npc
            .and_then(|e| bodies.get(e).ok())
            .or_else(|| {
                let npc = t.npc.as_deref()?;
                let resolved = aliases
                    .as_deref()
                    .and_then(|a| a.0.get(npc).map(String::as_str))
                    .unwrap_or(npc);
                bodies
                    .iter()
                    .find(|(_, body, _, _)| body.spawner.as_deref() == Some(resolved))
            });
        let Some((entity, body, _, _)) = found else {
            return;
        };
        let label = body.spawner.clone().unwrap_or_else(|| "npc".to_string());
        (entity, body.body_type.clone(), label, false)
    };
    // Droids and creatures without a FaceFX actor cannot lip-sync; skip
    // quietly instead of logging a missing `.fxa` on every line.
    if area
        .install
        .read(&fmt_swtor::facefx::actor_path(&body_type))
        .is_none()
    {
        return;
    }
    match swtor_world::face::spoken_line_for(
        &area.install,
        &t.name,
        node_id,
        &body_type,
        &t.class,
        female,
    ) {
        Ok(line) => {
            let said = format!("face: {label} says node {node_id} ({:.1} s)", line.length());
            println!("{said}");
            g.log.push(said);
            clock.face = 0.0;
            commands.insert_resource(FaceLine {
                line,
                body: Some(entity),
                looping: false,
            });
        }
        Err(e) => {
            let said = format!("face: {label}, node {node_id}: {e}");
            println!("{said}");
            g.log.push(said);
        }
    }
}

/// Reads the line `OPENHERO_FACE_LINE` names for a look of `body_type`, and
/// says what happened in the log.
fn load_face_line(
    commands: &mut Commands,
    game: &mut Game,
    install: &tor_vfs::Install,
    body_type: &str,
) {
    let Ok(text) = std::env::var("OPENHERO_FACE_LINE") else {
        return;
    };
    let mut parts = text.split_whitespace();
    let (Some(conversation), Some(node)) = (
        parts.next(),
        parts.next().and_then(|n| n.parse::<i64>().ok()),
    ) else {
        let line =
            format!("face: OPENHERO_FACE_LINE wants \"<conversation> <node>\", not {text:?}");
        println!("{line}");
        game.log.push(line);
        return;
    };
    let class = std::env::var("OPENHERO_CLASS").unwrap_or_else(|_| "jedi_knight".into());
    let line = match swtor_world::face::spoken_line(install, conversation, node, body_type, &class)
    {
        Ok(line) => {
            let said = format!(
                "face: node {node} of {conversation}, {} ({:.1} s), on body {body_type}",
                line.anim.name,
                line.length()
            );
            println!("{said}");
            game.log.push(said);
            line
        }
        Err(e) => {
            let said = format!("face: {e}");
            println!("{said}");
            game.log.push(said);
            return;
        }
    };
    commands.insert_resource(FaceLine {
        line,
        body: None,
        looping: true,
    });
}

// How far the chest turns to aim is `aim_limit_degrees` in
// `data/tuning/animation.txt`.

/// The spine bones the aim twist is shared between, with each one's share of
/// the turn. The pelvis and the legs are left alone, which is what lets the
/// legs keep their locomotion while the chest faces a target.
const AIM_CHAIN: [(&str, f32); 6] = [
    ("LowerBack", 0.10),
    ("Chest", 0.20),
    ("Chest1", 0.20),
    ("Chest2", 0.20),
    ("Neck", 0.20),
    ("Neck1", 0.10),
];

/// `OPENHERO_AIM=<degrees>`: forces the player's chest turn, so the layer can
/// be seen without a hostile target. Positive turns the chest to the body's
/// left in the viewer's axes.
fn forced_aim() -> Option<f32> {
    static AIM: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *AIM.get_or_init(|| {
        std::env::var("OPENHERO_AIM")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .map(f32::to_radians)
    })
}

/// The chest turn for a target at `want` when the body faces `facing`, both
/// in sim yaw. The body root turns by `-facing`, so a chest turn toward the
/// target is the negative of the target's offset. The turn is capped so a
/// target behind the player does not spin the chest round.
fn aim_offset(want: f32, facing: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let off = (want - facing + PI).rem_euclid(TAU) - PI;
    let limit = viewer::tune::Animation::current()
        .aim_limit_degrees
        .to_radians();
    -off.clamp(-limit, limit)
}

/// The yaw the player's chest wants, relative to the direction the body
/// faces, as a Bevy turn about +Y. The action camera's soft target wins,
/// then the classic camera's tab target, then the camera's own yaw.
fn aim_twist(g: &Game) -> f32 {
    let Some(me) = g.world.unit(PLAYER) else {
        return 0.0;
    };
    let target = g.soft.current.or(me.target);
    let want = match target.and_then(|t| g.world.unit(t)) {
        Some(u) => targeting::face_yaw(me.position.map(|v| v as f32), u.position.map(|v| v as f32)),
        None if g.rig.mode == Mode::Action => g.rig.yaw,
        None => return 0.0,
    };
    aim_offset(want, g.facing)
}

fn is_descendant(skeleton: &fmt_swtor::gr2::Model, mut bone: usize, ancestor: usize) -> bool {
    loop {
        if bone == ancestor {
            return true;
        }
        match skeleton.skeleton.get(bone).and_then(|b| b.parent) {
            Some(parent) => bone = parent as usize,
            None => return false,
        }
    }
}

/// Turns the spine chain about each bone's own joint, so the chest and head
/// face `yaw` while the pelvis keeps the locomotion's facing. The joint
/// transforms are flat under the body root, so turning a world transform and
/// its descendants is the whole operation.
fn aim_transforms(skeleton: &fmt_swtor::gr2::Model, places: &mut [Transform], yaw: f32) {
    if yaw.abs() < 1e-5 {
        return;
    }
    for (name, share) in AIM_CHAIN {
        let Some(index) = skeleton
            .skeleton
            .iter()
            .position(|bone| bone.name.eq_ignore_ascii_case(name))
        else {
            continue;
        };
        if index >= places.len() {
            continue;
        }
        let pivot = places[index].translation;
        let turn = Quat::from_rotation_y(yaw * share);
        for (joint, place) in places.iter_mut().enumerate() {
            if !is_descendant(skeleton, joint, index) {
                continue;
            }
            place.translation = pivot + turn * (place.translation - pivot);
            place.rotation = turn * place.rotation;
        }
    }
}

/// Bones that share a cutscene `Set Look At` head turn.
const HEAD_LOOK_CHAIN: [(&str, f32); 3] = [("Neck", 0.25), ("Neck1", 0.25), ("Head", 0.50)];

/// Computes the local yaw and pitch (radians) needed for a `+Z`-facing actor
/// at `actor_pos` with heading `actor_yaw` to look at `target_pos`. Returns
/// `(0.0, 0.0)` when the target sits behind the actor so heads never twist
/// unnaturally backwards.
fn head_look_angles(actor_pos: Vec3, actor_yaw: f32, target_pos: Vec3) -> (f32, f32) {
    let delta = target_pos - actor_pos;
    let local = Quat::from_rotation_y(-actor_yaw) * delta;
    if local.z <= 0.15 {
        return (0.0, 0.0);
    }
    let horiz = (local.x * local.x + local.z * local.z).sqrt().max(1e-4);
    let max_yaw = 55f32.to_radians();
    let max_pitch = 25f32.to_radians();
    let yaw = local.x.atan2(local.z).clamp(-max_yaw, max_yaw);
    // In right-handed Y-up space, a positive X rotation tilts +Z downward, so
    // looking up toward +Y takes a negative X angle.
    let pitch = (-local.y.atan2(horiz)).clamp(-max_pitch, max_pitch);
    (yaw, pitch)
}

/// Applies a smooth cutscene head/neck look-at turn across whichever bones of
/// [`HEAD_LOOK_CHAIN`] exist in `skeleton`, normalizing their shares so a rig
/// with only `Neck` and `Head` still completes the full turn.
fn head_look_transforms(
    skeleton: &fmt_swtor::gr2::Model,
    places: &mut [Transform],
    yaw: f32,
    pitch: f32,
) {
    if yaw.abs() < 1e-4 && pitch.abs() < 1e-4 {
        return;
    }
    let mut chain: Vec<(usize, f32)> = Vec::new();
    let mut weight_sum = 0.0f32;
    for (name, share) in HEAD_LOOK_CHAIN {
        if let Some(index) = skeleton
            .skeleton
            .iter()
            .position(|bone| bone.name.eq_ignore_ascii_case(name))
            && index < places.len()
        {
            chain.push((index, share));
            weight_sum += share;
        }
    }
    if weight_sum <= 1e-5 {
        return;
    }
    for (index, share) in chain {
        let s = share / weight_sum;
        let pivot = places[index].translation;
        let turn = Quat::from_rotation_y(yaw * s) * Quat::from_rotation_x(pitch * s);
        for (joint, place) in places.iter_mut().enumerate() {
            if !is_descendant(skeleton, joint, index) {
                continue;
            }
            place.translation = pivot + turn * (place.translation - pivot);
            place.rotation = turn * place.rotation;
        }
    }
}

/// The clip-frame world matrices for a posed set of joint transforms.
fn world_from_transforms(places: &[Transform]) -> Vec<fmt_swtor::gr2::Mat4> {
    places
        .iter()
        .map(|place| {
            fmt_swtor::gr2::mul(
                &place.to_matrix().to_cols_array_2d(),
                &fmt_swtor::gr2::HALF_TURN_Y,
            )
        })
        .collect()
}

/// Pose a skeleton from a weighted set of clips. Every clip is sampled at the
/// same fraction of its own length, so a walk and a run stay in step while
/// their lengths differ. The first clip is the base and each further clip is
/// blended in with its share of the total, which is the same result as a
/// normalized weighted blend and keeps every quaternion on its short path.
/// `aim` turns the spine chain on top of the blend and never moves the legs.
/// Samples and blends all active locomotion gaits in local bone space so bone
/// lengths stay exact through every gait transition.
fn pose_blended_local(
    set: &AnimationSet,
    weights: &[f32; 9],
    phase: f32,
) -> Vec<viewer::model::LocalBone> {
    let fallback = idle_weights();
    let weights = if weights.iter().any(|weight| *weight > 1e-4) {
        weights
    } else {
        &fallback
    };
    let mut active = GAITS
        .iter()
        .zip(weights)
        .filter(|(_, weight)| **weight > 1e-4);
    let Some((gait, _)) = active.next() else {
        return pose_blended_local(set, &fallback, phase);
    };
    let sample = |gait: Gait| {
        let (clip, bone) = set.clip(gait);
        viewer::model::sample_local(&set.skeleton, clip, bone, phase * clip.length)
    };
    let mut local = sample(*gait);
    let mut total = weights[gait.index()];
    for (gait, _) in active {
        let weight = weights[gait.index()];
        if weight <= 1e-4 {
            continue;
        }
        let next = sample(*gait);
        let t = weight / (total + weight);
        viewer::blend::blend_local_masked(&mut local, &next, t, None);
        total += weight;
    }
    local
}

/// Applies optional FaceFX lip-sync keys once in local space, runs forward
/// kinematics once, and applies additive spine aim and cutscene head look-at.
fn finish_local_pose(
    skeleton: &fmt_swtor::gr2::Model,
    mut local: Vec<viewer::model::LocalBone>,
    aim: f32,
    look_at: Option<(f32, f32)>,
    face_keys: Option<&[fmt_swtor::facefx::SkeletonKey]>,
) -> (Vec<Transform>, Vec<fmt_swtor::gr2::Mat4>) {
    if let Some(keys) = face_keys {
        viewer::model::apply_face_local(skeleton, &mut local, keys);
    }
    let world_fk = viewer::model::world_from_local(skeleton, &local);
    let mut places = viewer::model::joint_transforms(&world_fk);
    let mut turned = false;
    if aim.abs() >= 1e-5 {
        aim_transforms(skeleton, &mut places, aim);
        turned = true;
    }
    if let Some((yaw, pitch)) = look_at {
        head_look_transforms(skeleton, &mut places, yaw, pitch);
        turned = true;
    }
    if turned {
        let world = world_from_transforms(&places);
        (places, world)
    } else {
        (places, world_fk)
    }
}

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

/// Gives each humanoid body that fights (it carries a sim id) its animation
/// driver. `OPENHERO_DRIVER=0` turns the driver off.
fn attach_drivers(
    mut commands: Commands,
    area: Option<Res<AreaMaterials>>,
    mut bank: ResMut<driven::ClipBank>,
    bodies: Query<(Entity, &SkinnedBody, &Body), Without<driven::Driven>>,
) {
    let Some(area) = area else {
        return;
    };
    if std::env::var("OPENHERO_DRIVER").is_ok_and(|v| v == "0") {
        return;
    }
    for (entity, body, sim) in &bodies {
        // Humanoid folders end in `new` (`bfnnew`); creatures have no
        // weapon stances to drive yet.
        if !body.set.folder.ends_with("new") {
            continue;
        }
        let weapon = body.weapon.unwrap_or(swtor_world::clipset::Weapon::Unarmed);
        let mut driver = driven::Driven::new(&mut bank, &area.install, &body.set, weapon, sim.0.0);
        // `OPENHERO_SHOT_COMBAT=1` starts the player with the weapon drawn,
        // for stills of the combat stance with no foe about.
        if sim.0 == PLAYER && std::env::var("OPENHERO_SHOT_COMBAT").is_ok_and(|v| v == "1") {
            driver.ask(driven::Ask::Fight, &mut bank, &area.install, &body.set);
        }
        commands.entity(entity).insert(driver);
    }
}

/// Pose every skinned piece of a look at the clip clock's own time. The bones
/// are worked out once a frame and shared, because every piece of a body
/// hangs from the same skeleton.
#[allow(clippy::too_many_arguments)]
fn animate_skinned_bodies(
    time: Res<Time>,
    game: Res<Game>,
    cutscene: Res<CutsceneState>,
    mut clock: ResMut<ClipClock>,
    face: Option<Res<FaceLine>>,
    mut bodies: Query<(
        Entity,
        &mut SkinnedBody,
        Option<&Body>,
        &Visibility,
        &Transform,
        &GlobalTransform,
        Option<&mut driven::Driven>,
    )>,
    mut transforms: Query<&mut Transform, Without<SkinnedBody>>,
    area: Option<Res<AreaMaterials>>,
    mut bank: ResMut<driven::ClipBank>,
    mut asks: ResMut<driven::Asks>,
    mut locked: ResMut<driven::PlayerLocked>,
    walk: Res<Walk>,
    mut waiting: Local<Vec<(EntityId, driven::Ask, f32)>>,
    mut bolts: ResMut<driven::Bolts>,
) {
    // Asks that wait (a blow's reaction until the swing lands) count down
    // here, and the ones that are due go to their bodies this frame.
    waiting.extend(std::mem::take(&mut asks.0));
    let frame = time.delta_secs();
    let mut asked: Vec<(EntityId, driven::Ask)> = Vec::new();
    waiting.retain_mut(|(who, ask, wait)| {
        *wait -= frame;
        if *wait <= 0.0 {
            asked.push((*who, *ask));
            false
        } else {
            true
        }
    });
    if bodies.is_empty() {
        return;
    }
    clock.phase += time.delta_secs();
    // Snapshot visible actor world transforms once per frame for head look-at.
    let mut actor_positions: std::collections::HashMap<Entity, Vec3> =
        std::collections::HashMap::new();
    let mut player_entity: Option<Entity> = None;
    for (entity, _, sim, visibility, transform, _, _) in bodies.iter() {
        if matches!(*visibility, Visibility::Hidden) {
            continue;
        }
        actor_positions.insert(entity, transform.translation);
        if sim.is_some_and(|b| b.0 == PLAYER) {
            player_entity = Some(entity);
        }
    }
    let keys = face.as_deref().and_then(|face| {
        let line_length = face.line.length().max(0.001);
        clock.face += time.delta_secs();
        if face.looping {
            clock.face %= line_length;
        } else if clock.face > line_length {
            // A line that has been said leaves the face at rest.
            return None;
        }
        Some(face.line.keys_at(clock.face))
    });
    let speaker = face.as_deref().and_then(|face| face.body);
    // Each body type's skeleton is posed once a frame, and once more for the
    // body that speaks; every body of that type shares the pose.
    let mut posed: Vec<(
        *const AnimationSet,
        bool,
        [u32; 9],
        u32,
        u32,
        Vec<Transform>,
        Vec<fmt_swtor::gr2::Mat4>,
    )> = Vec::new();
    for (entity, mut body, sim, visibility, transform, global, mut driven) in &mut bodies {
        // A hidden test body waits its turn; posing it would only cost time.
        if matches!(*visibility, Visibility::Hidden) {
            continue;
        }
        let player = sim.is_some_and(|body| body.0 == PLAYER);
        let in_cutscene = game.talk.is_some();
        let foe_moving = sim
            .and_then(|b| walk.foes.get(&b.0))
            .is_some_and(|fw| fw.moving);
        let target = if player && !in_cutscene {
            locomotion_weights(game.movement, game.facing, game.sprinting)
        } else if foe_moving && !in_cutscene {
            // A foe faces where it goes, so it runs straight ahead.
            locomotion_weights((0.0, 1.0), 0.0, true)
        } else {
            idle_weights()
        };
        // Morpheme transitions are timed blends; every weight here reaches
        // its target with the same 0.18 s ease.
        let dt = time.delta_secs();
        let k = 1.0 - (-dt / 0.18).exp();
        for (weight, target) in body.weights.iter_mut().zip(target) {
            *weight += (target - *weight) * k;
        }
        normalize_weights(&mut body.weights);
        let aim = if player && !in_cutscene {
            forced_aim().unwrap_or_else(|| aim_twist(&game))
        } else {
            0.0
        };
        body.aim += (aim - body.aim) * (1.0 - (-dt / 0.12).exp());
        // Step cutscene head look-at toward the active target (or neutral).
        let look_entity = match body.look_at_target {
            Some(explicit) => explicit,
            None if in_cutscene => {
                if player {
                    cutscene.primary_npc
                } else if cutscene.primary_npc == Some(entity) {
                    player_entity
                } else {
                    None
                }
            }
            None => None,
        };
        let (want_yaw, want_pitch) = look_entity
            .and_then(|e| actor_positions.get(&e).copied())
            .map(|target_pos| {
                let fwd = transform.rotation * Vec3::Z;
                let actor_yaw = fwd.x.atan2(fwd.z);
                head_look_angles(transform.translation, actor_yaw, target_pos)
            })
            .unwrap_or((0.0, 0.0));
        let look_k = 1.0 - (-dt / 0.18).exp();
        body.look_at_yaw += (want_yaw - body.look_at_yaw) * look_k;
        body.look_at_pitch += (want_pitch - body.look_at_pitch) * look_k;
        let has_look_at = body.look_at_yaw.abs() > 1e-4 || body.look_at_pitch.abs() > 1e-4;
        // The driver picks the movement set for its stance, and its layers
        // play over the movement below. Conversations keep the plain set.
        let install = area.as_deref().map(|a| &a.install);
        let mut set = body.set.clone();
        if let (Some(d), Some(install)) = (driven.as_deref_mut(), install)
            && !in_cutscene
        {
            let id = sim.map(|b| b.0);
            for (who, ask) in &asked {
                if Some(*who) == id {
                    d.ask(*ask, &mut bank, install, &body.set);
                    // A gun's shot draws a bolt from the shooter's chest to
                    // the target's.
                    if matches!(ask, driven::Ask::Ability(_))
                        && driven::shoots(d.driver.weapon)
                        && let Some(me) = id.and_then(|id| game.world.unit(id))
                        && let Some(them) = me.target.and_then(|t| game.world.unit(t))
                    {
                        let feet = |u: &sim::Unit| {
                            if u.id == PLAYER && !walk.collision.is_empty() {
                                area_to_bevy(walk.motion.feet)
                            } else if let Some(fw) = walk.foes.get(&u.id) {
                                area_to_bevy(fw.motion.feet)
                            } else {
                                to_bevy(u.position)
                            }
                        };
                        let from = feet(me) + Vec3::Y * 1.4;
                        let to = feet(them) + Vec3::Y * 1.2;
                        let start = from + (to - from).normalize_or_zero() * 0.6;
                        bolts.0.push((body.muzzle, start, to));
                    }
                }
            }
            let alive = id
                .and_then(|id| game.world.unit(id))
                .is_some_and(|u| u.alive());
            if d.driver.dead() && alive {
                d.revive(&mut bank, install, &body.set);
            }
            let motion = if player {
                swtor_world::driver::Motion {
                    moving: game.movement != (0.0, 0.0),
                    running: game.sprinting,
                    grounded: walk.collision.is_empty() || walk.motion.grounded,
                    vertical_speed: if walk.collision.is_empty() {
                        0.0
                    } else {
                        walk.motion.velocity_y
                    },
                    turn_rate: 0.0,
                }
            } else {
                swtor_world::driver::Motion {
                    moving: foe_moving,
                    running: foe_moving,
                    ..Default::default()
                }
            };
            let facing = player.then_some(game.facing);
            set = d.step(dt, motion, facing, &mut bank, install, &body.set);
            if player {
                locked.0 = d.pose.as_ref().is_some_and(|p| p.locked);
            }
        }
        let driving = driven.is_some() && install.is_some() && !in_cutscene;
        let length: f32 = GAITS
            .iter()
            .zip(&body.weights)
            .map(|(gait, weight)| weight * set.clip(*gait).0.length)
            .sum::<f32>()
            .max(0.001);
        if player {
            body.phase = (body.phase + dt / length) % 1.0;
        } else {
            body.phase = (clock.phase / length) % 1.0;
        }
        // Step any active cutscene posture, outgoing crossfade, and gesture.
        body.cutscene_anim.step(dt);
        let weights = body.weights;
        let speaks = keys.is_some()
            && match speaker {
                Some(speaker) => speaker == entity,
                None => body.speaks,
            };
        let face_keys = keys.as_deref().filter(|_| speaks);
        let sample_clip = |clip: &fmt_swtor::jba::Jba, bone_map: &[Option<usize>], t: f32| {
            let t = t.min(clip.length.max(0.0));
            viewer::model::sample_local(&set.skeleton, clip, bone_map, t)
        };
        let (gesture_places, gesture_world) =
            if body.cutscene_anim.is_active() || has_look_at || driving {
                let mut base = pose_blended_local(&set, &weights, body.phase);
                // Layer any cutscene standing/sitting posture over the base in local bone space.
                if let Some(posture) = &body.cutscene_anim.posture {
                    let p_local = sample_clip(&posture.clip, &posture.bone_map, posture.time);
                    viewer::blend::blend_local_masked(&mut base, &p_local, posture.weight, None);
                }
                // Crossfade directly from outgoing gesture into incoming gesture
                // in local bone space so consecutive gestures never snap through idle
                // or shrink limbs mid-swing.
                match (&body.cutscene_anim.outgoing, &body.cutscene_anim.gesture) {
                    (Some(out), Some(inc)) => {
                        let w_out = out.weight.clamp(0.0, 1.0);
                        let w_in = inc.weight.clamp(0.0, 1.0);
                        let total = w_out + w_in;
                        if total > 1e-4 {
                            let mut combined = sample_clip(&out.clip, &out.bone_map, out.time);
                            let inc_local = sample_clip(&inc.clip, &inc.bone_map, inc.time);
                            viewer::blend::blend_local_masked(
                                &mut combined,
                                &inc_local,
                                w_in / total,
                                None,
                            );
                            viewer::blend::blend_local_masked(
                                &mut base,
                                &combined,
                                total.min(1.0),
                                None,
                            );
                        }
                    }
                    (Some(out), None) => {
                        let out_local = sample_clip(&out.clip, &out.bone_map, out.time);
                        viewer::blend::blend_local_masked(&mut base, &out_local, out.weight, None);
                    }
                    (None, Some(inc)) => {
                        let inc_local = sample_clip(&inc.clip, &inc.bone_map, inc.time);
                        viewer::blend::blend_local_masked(&mut base, &inc_local, inc.weight, None);
                    }
                    (None, None) => {}
                }
                if driving && let (Some(d), Some(install)) = (driven.as_deref_mut(), install) {
                    d.apply(&mut base, &mut bank, install, &set);
                }
                body.cutscene_anim.finish_pose(&mut base);
                let look = has_look_at.then_some((body.look_at_yaw, body.look_at_pitch));
                let (places, world) =
                    finish_local_pose(&set.skeleton, base, body.aim, look, face_keys);
                (Some(places), Some(world))
            } else {
                body.cutscene_anim.last_pose = None;
                (None, None)
            };
        let (places_ref, world_ref): (&[Transform], &[fmt_swtor::gr2::Mat4]) =
            if let (Some(places), Some(world)) = (&gesture_places, &gesture_world) {
                (places.as_slice(), world.as_slice())
            } else {
                let key = (
                    std::sync::Arc::as_ptr(&set),
                    speaks,
                    weights.map(f32::to_bits),
                    body.phase.to_bits(),
                    body.aim.to_bits(),
                );
                let at = match posed
                    .iter()
                    .position(|(s, f, w, t, a, _, _)| (*s, *f, *w, *t, *a) == key)
                {
                    Some(at) => at,
                    None => {
                        let local = pose_blended_local(&set, &weights, body.phase);
                        let (places, world) =
                            finish_local_pose(&set.skeleton, local, body.aim, None, face_keys);
                        posed.push((key.0, key.1, key.2, key.3, key.4, places, world));
                        posed.len() - 1
                    }
                };
                (&posed[at].5, &posed[at].6)
            };
        for (joint, place) in body.joints.iter().zip(places_ref) {
            if let Ok(mut transform) = transforms.get_mut(*joint) {
                *transform = *place;
            }
        }
        // Hair and skirts hang from the same pose: each particle's joint is
        // placed where its simulation put it, and turned toward where it
        // hangs. The simulation runs in the world, so the body's own walk
        // and turn reach the cloth too. Bevy's column matrix, read as rows,
        // is the solver's row-vector matrix.
        if !body.cloth.is_empty() {
            let cloth_physics = std::env::var("OPENHERO_CLOTH_PHYSICS")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let dt = time.delta_secs();
            let placed = global.to_matrix().to_cols_array_2d();
            for run in &mut body.cloth {
                if cloth_physics {
                    run.sim.step(world_ref, &placed, dt);
                } else {
                    run.sim.snap_to_pose(world_ref, &placed);
                }
                for (joint, place) in run.joints.iter().zip(run.sim.joint_places(world_ref)) {
                    if let Ok(mut transform) = transforms.get_mut(*joint) {
                        *transform = viewer::model::cloth_joint_transform(&place);
                    }
                }
            }
        }
    }
}

/// A stand-in body posed by [`animate_bodies`]. The root carries the body's
/// world transform; one child block per skeleton bone carries the pose.
#[derive(Component)]
struct AnimatedBody {
    set: std::sync::Arc<AnimationSet>,
    /// One entry a skeleton joint, `None` for a joint that gets no block
    /// (see [`shows_a_block`]).
    bones: Vec<Option<Entity>>,
    /// The idle and walk weights, in that order.
    weights: [f32; 2],
    /// Progress through the blended cycle, 0 to 1.
    phase: f32,
}

/// `OPENHERO_CLIP` (or `OPENHERO_IDLE_CLIP` / `OPENHERO_WALK_CLIP`): loads
/// real clips on the game's skeleton and makes the shared animated-body
/// setup used by the player, area NPCs and the demo mannequin.
fn load_animations(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let env = |key: &str| std::env::var(key).ok().filter(|v| !v.trim().is_empty());
    let fallback = env("OPENHERO_CLIP");
    let walk_spec = env("OPENHERO_WALK_CLIP");
    let Some(idle_spec) = env("OPENHERO_IDLE_CLIP")
        .or_else(|| fallback.clone())
        .or_else(|| walk_spec.clone())
    else {
        return;
    };
    let walk_spec = walk_spec.unwrap_or_else(|| idle_spec.clone());
    let (idle_spec, walk_spec) = resolve_clips(&mut game, &idle_spec, &walk_spec);
    let skel_spec =
        std::env::var("OPENHERO_SKELETON").unwrap_or_else(|_| MANNEQUIN_SKELETON.to_string());
    let skeleton = match load_model(&skel_spec) {
        Ok(s) => s,
        Err(e) => {
            return game
                .log
                .push(format!("animation skeleton {skel_spec}: {e}"));
        }
    };
    let names: Vec<&str> = skeleton.skeleton.iter().map(|b| b.name.as_str()).collect();
    let load_clip = |spec: &str| {
        let bytes = swtor_world::clips::readable_clip(
            read_install(spec)?,
            spec,
            swtor_world::clips::clips_32bit_folder().as_deref(),
        )?;
        let mut clip = fmt_swtor::jba::read(&bytes).map_err(|e| e.to_string())?;
        // A 64-bit clip stores no bone names. Its folder's network does, so
        // that is preferred; the skeleton's own order is the last resort.
        // Which names a clip got is printed, because the skeleton's order
        // is wrong for the 64-bit clips and scatters every joint.
        let stored = clip.bones.iter().all(|bone| bone.name.is_some());
        match swtor_world::clips::network_names_for_spec(spec) {
            Some(network) if !stored => {
                let network: Vec<&str> = network.iter().map(String::as_str).collect();
                clip.name_bones(&network);
                println!("clips: {spec}: bone names from its folder's network");
            }
            _ if stored => println!("clips: {spec}: bone names stored in the clip"),
            _ => {
                clip.name_bones(&names);
                println!(
                    "clips: {spec}: no network names its bones, so the skeleton's order is used \
                     and the pose may be wrong"
                );
            }
        }
        Ok::<_, String>(clip)
    };
    let idle = match load_clip(&idle_spec) {
        Ok(c) => c,
        Err(e) => return game.log.push(format!("animation idle {idle_spec}: {e}")),
    };
    let walk = if walk_spec == idle_spec {
        idle.clone()
    } else {
        match load_clip(&walk_spec) {
            Ok(c) => c,
            Err(e) => return game.log.push(format!("animation walk {walk_spec}: {e}")),
        }
    };
    let skeleton = std::sync::Arc::new(skeleton);
    let idle = std::sync::Arc::new(idle);
    let walk = std::sync::Arc::new(walk);
    let idle_bone = viewer::model::match_bones(&skeleton, &idle);
    let walk_bone = viewer::model::match_bones(&skeleton, &walk);
    game.log.push(format!(
        "animation: idle {idle_spec} ({:.1} s), walk {walk_spec} ({:.1} s), {} of {} bones keyed",
        idle.length,
        walk.length,
        idle_bone.iter().flatten().count(),
        skeleton.skeleton.len()
    ));
    let set = std::sync::Arc::new(AnimationSet {
        folder: String::new(),
        skeleton,
        idle,
        // One clip named for the environment stands in for every gait,
        // since the environment names only an idle and a walk.
        walk: walk.clone(),
        run: walk.clone(),
        walk_back: walk.clone(),
        run_back: walk.clone(),
        strafe_left: walk.clone(),
        strafe_right: walk.clone(),
        run_strafe_left: walk.clone(),
        run_strafe_right: walk,
        idle_bone,
        walk_bone: walk_bone.clone(),
        run_bone: walk_bone.clone(),
        walk_back_bone: walk_bone.clone(),
        run_back_bone: walk_bone.clone(),
        strafe_left_bone: walk_bone.clone(),
        strafe_right_bone: walk_bone.clone(),
        run_strafe_left_bone: walk_bone.clone(),
        run_strafe_right_bone: walk_bone,
    });
    commands.insert_resource((*set).clone());

    // A look, when one is named, is the body the clips play on: a real body
    // skinned to the skeleton, instead of a block at each joint. Without one
    // there is no body mesh to draw, and the blocks are what shows the clip.
    let stand_in = spawn_dressed_standin(
        &mut commands,
        &mut game,
        &mut meshes,
        &mut materials,
        &mut images,
        &set,
    );
    if stand_in.is_none() {
        let root = commands
            .spawn((
                Transform::from_translation(to_bevy([-250, 250, 0])),
                Visibility::Inherited,
            ))
            .id();
        let paint = materials.add(Color::srgb(0.85, 0.55, 0.2));
        attach_animated_body(&mut commands, &mut meshes, set.clone(), root, paint, None);
    }
}

/// The clips a run plays: a `find:` value is resolved through the install's
/// own names, so the demo's preset can name an animation (`mv_walk_fwd`)
/// rather than a hash. A value nothing answers is left as it is, so the clip
/// loader's own line still names it, after this says what to do about it.
fn resolve_clips(game: &mut Game, idle: &str, walk: &str) -> (String, String) {
    use swtor_world::clips;
    let values = [idle, walk];
    if !values.iter().any(|value| clips::searches(value)) {
        return (idle.to_string(), walk.to_string());
    }
    let say = |game: &mut Game, line: String| {
        game.log.push(line.clone());
        println!("{line}");
    };
    // A dictionary file wins when one is named or found. Without one, the
    // install's own animation lists name its clips.
    let dictionary = clips::dictionary(std::env::var("OPENHERO_NAMES").ok().as_deref());
    let (names, source) = match &dictionary {
        Some(path) => (clips::Names::open(path), path.display().to_string()),
        None => (
            clips::Names::from_game(),
            "the install's own animation lists".to_string(),
        ),
    };
    let names = match names {
        Ok(names) => names,
        Err(error) => {
            for value in values.iter().filter(|value| clips::searches(value)) {
                say(game, format!("clips: {value}: {error}; {}", clips::HINT));
            }
            return (idle.to_string(), walk.to_string());
        }
    };
    say(game, format!("clips: names from {source}"));
    let mut resolved = [idle.to_string(), walk.to_string()];
    for (i, answer) in clips::resolve(&values, |query| names.find(query))
        .into_iter()
        .enumerate()
    {
        match answer {
            Ok(path) => {
                if clips::searches(values[i]) {
                    say(game, format!("clips: {} -> {path}", values[i]));
                }
                resolved[i] = path;
            }
            Err(error) => say(game, format!("clips: {}: {error}", values[i])),
        }
    }
    let [idle, walk] = resolved;
    (idle, walk)
}

/// `OPENHERO_APPEARANCE=<npc.…|npp.…>`: a stand-in beside the mannequin
/// wearing that record's whole look — body, head, hair and armour, each slot
/// assembled through its own index — resolved from the install. It is the
/// same shared appearance record an area NPC uses, so a humanoid whose area
/// is not loaded can still be looked at, and `tor outfit <name>` prints the
/// same parts without a window.
///
/// `OPENHERO_LOOK=<file>` lays a saved look over that record, which is how
/// the look tool's draft is watched as it is edited ([`watch_look_preview`]).
fn spawn_dressed_standin(
    commands: &mut Commands,
    game: &mut Game,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    set: &std::sync::Arc<AnimationSet>,
) -> Option<Entity> {
    let Ok(name) = std::env::var("OPENHERO_APPEARANCE") else {
        return None;
    };
    let name = name.trim().to_string();
    if name.is_empty() {
        return None;
    }
    dressed_standin(commands, game, meshes, materials, images, set, &name, None)
}

/// One stand-in: the look `name` resolves to, with `look` worn over it when
/// one is given, drawn in its rest pose beside the mannequin. Answers the
/// root that was spawned, so a watcher can take it away and draw it again.
#[allow(clippy::too_many_arguments)]
fn dressed_standin(
    commands: &mut Commands,
    game: &mut Game,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    set: &std::sync::Arc<AnimationSet>,
    name: &str,
    look: Option<&fmt_swtor::appearance::Record>,
) -> Option<Entity> {
    // A headless run has no one to read the on-screen log, so every reason a
    // look did not draw is printed as well.
    let say = |game: &mut Game, line: String| {
        println!("{line}");
        game.log.push(line);
    };
    let Some(root) = tor_vfs::Install::find() else {
        say(game, "appearance: no game install found".into());
        return None;
    };
    let install = match tor_vfs::Install::open(&root) {
        Ok(i) => i,
        Err(e) => {
            say(game, format!("appearance: {e}"));
            return None;
        }
    };
    let catalog = viewer::talk::PrototypeCatalog::new(&install);
    let appearance = match viewer::appearance::appearance_for_record(&install, &catalog, name) {
        Ok(appearance) => appearance,
        Err(e) => {
            say(game, format!("appearance {name}: {e}"));
            return None;
        }
    };
    // A look names only what it changes, so it is worn over the record's own
    // appearance rather than replacing it.
    let worn = match look {
        Some(record) => record.apply(&appearance),
        None => appearance,
    };
    let outfit = viewer::appearance::outfit_for_appearance(&install, &worn);
    let skin = viewer::appearance::skin_colour(&install, &worn);
    let dyes = viewer::appearance::look_dyes(&install, &worn);
    let face = viewer::appearance::face_layers(&install, &worn);
    load_face_line(commands, game, &install, &outfit.body_type);
    let source = match look {
        Some(record) => format!(", {} slots from the look", record.slots.len()),
        None => String::new(),
    };
    say(
        game,
        format!(
            "appearance {name}: body {}, {} parts{source}",
            outfit.body_type,
            outfit.parts.len()
        ),
    );
    if !outfit.no_index.is_empty() {
        say(
            game,
            format!(
                "appearance {name}: slots with no mesh: {}",
                outfit.no_index.join(", ")
            ),
        );
    }
    for why in outfit.unresolved.clone() {
        say(game, format!("appearance {name}: {why}"));
    }
    let mut library = viewer::materials::Library::default();
    let assets = outfit_assets(
        &install,
        &outfit,
        set,
        skin,
        &dyes,
        &face,
        &mut library,
        meshes,
        materials,
        images,
    );
    for note in assets.notes.clone() {
        say(game, format!("appearance {name}: {note}"));
    }
    if assets.parts.is_empty() {
        say(game, format!("appearance {name}: nothing to draw"));
        return None;
    }
    let drawn = assets.parts.len();
    let skinned: usize = assets
        .parts
        .iter()
        .map(|part| {
            part.pieces
                .iter()
                .filter(|piece| piece.skin.is_some())
                .count()
        })
        .sum();
    // Left of the player's start, where the joint mannequin used to stand, so
    // a look and the player are in one frame.
    let body = commands
        .spawn((
            Transform::from_translation(to_bevy([-250, 250, 0])),
            Visibility::Inherited,
        ))
        .id();
    attach_outfit(
        commands,
        set,
        body,
        assets,
        true,
        (outfit.body_type.as_str(), None),
    );
    say(
        game,
        format!("appearance {name}: {drawn} parts drawn, {skinned} pieces skinned to the clip"),
    );
    if skin.is_some() || !dyes.is_empty() {
        say(
            game,
            format!(
                "appearance {name}: skin {skin:?}, {} dyed slot(s)",
                dyes.len()
            ),
        );
    }
    Some(body)
}

/// `OPENHERO_LOOK=<file>`: the look tool's draft, worn over the record
/// `OPENHERO_APPEARANCE` names. The file is read again whenever it changes,
/// so the stand-in follows an edit as it is made.
#[derive(Resource, Default)]
struct LookPreview {
    /// The file to follow, when `OPENHERO_LOOK` names one.
    file: Option<std::path::PathBuf>,
    /// Its length and modification time when it was last read.
    stamp: Option<(u64, u128)>,
    /// The stand-in drawn from it, taken away before the next one.
    stand_in: Option<Entity>,
}

impl LookPreview {
    fn from_env() -> Self {
        let file = std::env::var("OPENHERO_LOOK")
            .ok()
            .map(|path| path.trim().to_string())
            .filter(|path| !path.is_empty())
            .map(std::path::PathBuf::from);
        if let Some(path) = &file {
            println!("look: following {}", path.display());
        }
        LookPreview { file, ..default() }
    }
}

/// Draws a stand-in from the look file whenever the file changes. A file
/// that cannot be read or parsed is named in the log, and the stand-in that
/// is already there stays as it was.
fn watch_look_preview(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    animations: Option<Res<AnimationSet>>,
    mut preview: ResMut<LookPreview>,
) {
    let Some(path) = preview.file.clone() else {
        return;
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return;
    };
    let stamp = (
        meta.len(),
        meta.modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|since| since.as_nanos())
            .unwrap_or(0),
    );
    if preview.stamp == Some(stamp) {
        return;
    }
    preview.stamp = Some(stamp);
    let Some(set) = animations else {
        return;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => {
            game.log.push(format!("look {}: {e}", path.display()));
            return;
        }
    };
    let record = match fmt_swtor::appearance::parse(&text) {
        Ok(record) => record,
        Err(e) => {
            game.log.push(format!("look {}: {e}", path.display()));
            return;
        }
    };
    // The look names the NPC it belongs to; the record it is worn over is
    // the one `OPENHERO_APPEARANCE` names, so a draft is watched before it
    // has been saved into a mod.
    let name = record
        .key
        .clone()
        .or_else(|| std::env::var("OPENHERO_APPEARANCE").ok())
        .unwrap_or_default();
    let name = name.trim().to_string();
    if name.is_empty() {
        game.log.push(format!(
            "look {}: it names no record, and OPENHERO_APPEARANCE is not set",
            path.display()
        ));
        return;
    }
    if let Some(old) = preview.stand_in.take() {
        commands.entity(old).despawn();
    }
    let set = std::sync::Arc::new((*set).clone());
    preview.stand_in = dressed_standin(
        &mut commands,
        &mut game,
        &mut meshes,
        &mut materials,
        &mut images,
        &set,
        &name,
        Some(&record),
    );
    game.log
        .push(format!("look {}: drawn over {name}", path.display()));
}

/// Give one root a block per skeleton joint and the shared clip playback.
fn attach_animated_body(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    set: std::sync::Arc<AnimationSet>,
    root: Entity,
    material: Handle<StandardMaterial>,
    head: Option<HeadAssets>,
) {
    let block = meshes.add(Cuboid::new(0.05, 0.05, 0.05));
    let bones: Vec<Option<Entity>> = set
        .skeleton
        .skeleton
        .iter()
        .map(|joint| {
            if !shows_a_block(&joint.name) {
                return None;
            }
            let bone = commands
                .spawn((Mesh3d(block.clone()), MeshMaterial3d(material.clone())))
                .id();
            commands.entity(root).add_child(bone);
            Some(bone)
        })
        .collect();
    // A real head sits on the skeleton's head joint, so it moves with the
    // body; without a head joint it stands where a head would be.
    if let Some(head) = head {
        let joint = set
            .skeleton
            .skeleton
            .iter()
            .position(|bone| bone.name.eq_ignore_ascii_case("Head"));
        let parent = joint
            .and_then(|i| bones.get(i).copied().flatten())
            .unwrap_or(root);
        let at = if joint.is_some() {
            Transform::IDENTITY
        } else {
            Transform::from_xyz(0.0, 1.5, 0.0)
        };
        for mesh in head.meshes {
            let piece = commands
                .spawn((Mesh3d(mesh), MeshMaterial3d(head.material.clone()), at))
                .id();
            commands.entity(parent).add_child(piece);
        }
    }
    commands.entity(root).insert(AnimatedBody {
        set,
        bones,
        weights: [1.0, 0.0],
        phase: 0.0,
    });
}

/// Only the player uses the moving clips, and only while movement input is
/// active. Area NPCs and the demo mannequin stay idle.
fn uses_walk_clip(moving: bool, id: Option<EntityId>) -> bool {
    moving && id == Some(PLAYER)
}

/// A side-step made from a forward clip: the pelvis is yawed a quarter turn
/// so its leg swing runs across the body, while the torso (a sibling of the
/// pelvis under `Root`) keeps facing forward. The root sways sideways over
/// the cycle. `side` is the pelvis yaw in degrees; `sway` is the root's
/// sideways travel in clip units, where a hundred is about a metre.
fn strafe_clip(walk: &fmt_swtor::jba::Jba, side: f32, sway: f32) -> fmt_swtor::jba::Jba {
    use fmt_swtor::math::{Quat, V3};
    let mut clip = walk.clone();
    let yaw = Quat::from_axis_degrees(V3::Z, side);
    let pelvis = clip
        .bones
        .iter()
        .position(|bone| bone.name.as_deref() == Some("Pelvis"));
    let root = clip
        .bones
        .iter()
        .position(|bone| bone.name.as_deref() == Some("Root"));
    let Some(pelvis) = pelvis else {
        return clip;
    };
    for frame in 0..clip.frames {
        let turn = clip.bones[pelvis].rotations[frame];
        clip.bones[pelvis].rotations[frame] = (yaw * turn).normalized();
        if let Some(root) = root {
            let phase = frame as f32 / clip.frames.max(1) as f32 * std::f32::consts::TAU;
            clip.bones[root].translations[frame].x += sway * phase.sin();
        }
    }
    clip
}

#[cfg(test)]
mod gait_tests {
    use super::*;

    fn weight(weights: [f32; 9], gait: Gait) -> f32 {
        weights[gait.index()]
    }

    #[test]
    fn forward_and_back_weights() {
        // Facing 0 is +y, so (0, 1) is straight ahead and (0, -1) behind.
        let walk = locomotion_weights((0.0, 1.0), 0.0, false);
        assert!((weight(walk, Gait::Walk) - 1.0).abs() < 1e-5);
        let run = locomotion_weights((0.0, 1.0), 0.0, true);
        assert!((weight(run, Gait::Run) - 1.0).abs() < 1e-5);
        let back = locomotion_weights((0.0, -1.0), 0.0, false);
        assert!((weight(back, Gait::WalkBack) - 1.0).abs() < 1e-5);
        let run_back = locomotion_weights((0.0, -1.0), 0.0, true);
        assert!((weight(run_back, Gait::RunBack) - 1.0).abs() < 1e-5);
        let idle = locomotion_weights((0.0, 0.0), 0.0, true);
        assert!((weight(idle, Gait::Idle) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn sides_and_diagonals_blend() {
        // Facing +y, moving +x is to the right, and -x is to the left.
        let right = locomotion_weights((1.0, 0.0), 0.0, false);
        assert!((weight(right, Gait::StrafeRight) - 1.0).abs() < 1e-5);
        let left = locomotion_weights((-1.0, 0.0), 0.0, false);
        assert!((weight(left, Gait::StrafeLeft) - 1.0).abs() < 1e-5);
        // Facing +x, moving +y is to the player's left.
        let left = locomotion_weights((0.0, 1.0), std::f32::consts::FRAC_PI_2, false);
        assert!((weight(left, Gait::StrafeLeft) - 1.0).abs() < 1e-5);
        // A diagonal is half forward and half sideways.
        let diagonal = locomotion_weights((1.0, 1.0), 0.0, false);
        assert!((weight(diagonal, Gait::Walk) - 0.5).abs() < 1e-5);
        assert!((weight(diagonal, Gait::StrafeRight) - 0.5).abs() < 1e-5);
        assert!((diagonal.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        let diagonal = locomotion_weights((1.0, 1.0), 0.0, true);
        assert!((weight(diagonal, Gait::Run) - 0.5).abs() < 1e-5);
        assert!((weight(diagonal, Gait::RunStrafeRight) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn aim_turns_toward_a_target_on_either_side() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_3};
        // A target to the right is a negative chest turn, capped at 60 deg.
        assert!((aim_offset(FRAC_PI_2, 0.0) + FRAC_PI_3).abs() < 1e-5);
        // A target to the left is the positive mirror.
        assert!((aim_offset(-FRAC_PI_2, 0.0) - FRAC_PI_3).abs() < 1e-5);
        // A target behind is capped rather than turned all the way round;
        // straight behind has no side, so either sign is a full cap.
        assert!((aim_offset(std::f32::consts::PI, 0.0).abs() - FRAC_PI_3).abs() < 1e-5);
        assert!((aim_offset(0.9 * std::f32::consts::PI, 0.0) + FRAC_PI_3).abs() < 1e-5);
    }

    #[test]
    fn aim_turns_the_spine_and_leaves_the_pelvis() {
        use fmt_swtor::gr2::{Bone, Kind, Model};
        let skeleton = Model {
            kind: Kind::Skeleton,
            bounds: Default::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![
                Bone {
                    name: "LowerBack".into(),
                    parent: None,
                    local: Default::default(),
                    inverse_bind: Default::default(),
                },
                Bone {
                    name: "Head".into(),
                    parent: Some(0),
                    local: Default::default(),
                    inverse_bind: Default::default(),
                },
                Bone {
                    name: "Pelvis".into(),
                    parent: None,
                    local: Default::default(),
                    inverse_bind: Default::default(),
                },
            ],
            attachments: vec![],
        };
        let mut places = vec![
            Transform::from_xyz(0.0, 0.0, 0.0),
            Transform::from_xyz(0.0, 0.0, 2.0),
            Transform::from_xyz(0.0, 0.0, 1.0),
        ];
        aim_transforms(&skeleton, &mut places, std::f32::consts::FRAC_PI_2);
        // LowerBack keeps 0.10 of the turn and Head hangs under it.
        let turn = std::f32::consts::FRAC_PI_2 * 0.10;
        assert!((places[1].translation.x - 2.0 * turn.sin()).abs() < 1e-4);
        assert!(places[1].translation.z > 1.9);
        // The pelvis is not in the chain, so it does not move.
        assert_eq!(places[2].translation, Vec3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn cutscene_anim_crossfades_directly_and_promotes_queued_clips() {
        use fmt_swtor::jba::Jba;
        let make_clip = |length: f32| {
            std::sync::Arc::new(Jba {
                length,
                fps: 30.0,
                frames: 31,
                bones: vec![],
                root_motion: Default::default(),
            })
        };
        let mut anim = CutsceneAnim::default();
        anim.play(ActiveGesture::new(make_clip(2.0), vec![], 0.0, false));
        // After 0.45 s the first gesture reaches full weight.
        anim.step(0.45);
        assert!((anim.gesture.as_ref().unwrap().weight - 1.0).abs() < 1e-4);

        // Starting a second gesture moves the first to `outgoing` so total
        // gesture weight stays at 1.0 across the crossfade (zero snap to idle).
        anim.play(ActiveGesture::new(make_clip(2.0), vec![], 0.0, false));
        assert!(anim.outgoing.is_some());
        for _ in 0..8 {
            anim.step(0.05);
            let w_out = anim.outgoing.as_ref().map_or(0.0, |g| g.weight);
            let w_in = anim.gesture.as_ref().map_or(0.0, |g| g.weight);
            assert!(
                (w_out + w_in - 1.0).abs() < 1e-4,
                "crossfade total weight must stay 1.0, got {w_out} + {w_in}"
            );
        }
        // After 0.4 s total, outgoing has finished fading out.
        assert!(anim.outgoing.is_none());

        // Queuing a third clip promotes it smoothly as the second nears its end.
        anim.enqueue(ActiveGesture::new(make_clip(1.5), vec![], 0.0, false));
        assert_eq!(anim.queue.len(), 1);
        anim.step(1.6);
        assert!(anim.queue.is_empty());
        assert!(anim.outgoing.is_some());
        assert!(anim.gesture.is_some());

        // A finished gesture holds its last frame at full weight, then releases.
        for _ in 0..40 {
            anim.step(0.05);
        }
        let g = anim.gesture.as_ref().unwrap();
        assert!(
            (g.weight - 1.0).abs() < 1e-4,
            "held gesture must keep full weight"
        );
        let tune = viewer::tune::Animation::default();
        for _ in 0..((tune.gesture_hold + tune.gesture_release) / 0.05) as usize + 2 {
            anim.step(0.05);
        }
        assert!(anim.gesture.is_none());
    }

    #[test]
    fn head_look_angles_and_transforms_turn_head_toward_target() {
        use fmt_swtor::gr2::{Bone, Kind, Model};
        // Actor at origin facing +Z (yaw = 0); target to the actor's left (+X) and slightly up (+Y).
        let (yaw, pitch) = head_look_angles(Vec3::ZERO, 0.0, Vec3::new(1.0, 0.3, 2.0));
        assert!(yaw > 0.4 && yaw < 0.6, "yaw={yaw}");
        assert!(pitch < -0.1 && pitch > -0.3, "pitch={pitch}");
        // Target behind the actor returns (0, 0).
        assert_eq!(
            head_look_angles(Vec3::ZERO, 0.0, Vec3::new(0.0, 0.0, -2.0)),
            (0.0, 0.0)
        );

        // Skeleton with only Neck and Head normalizes shares to 100% of the turn.
        let skeleton = Model {
            kind: Kind::Skeleton,
            bounds: Default::default(),
            meshes: vec![],
            materials: vec![],
            skeleton: vec![
                Bone {
                    name: "Neck".into(),
                    parent: None,
                    local: Default::default(),
                    inverse_bind: Default::default(),
                },
                Bone {
                    name: "Head".into(),
                    parent: Some(0),
                    local: Default::default(),
                    inverse_bind: Default::default(),
                },
            ],
            attachments: vec![],
        };
        let mut places = vec![
            Transform::from_xyz(0.0, 1.5, 0.0),
            Transform::from_xyz(0.0, 1.6, 0.0),
        ];
        head_look_transforms(&skeleton, &mut places, 0.5, 0.0);
        let fwd = places[1].rotation * Vec3::Z;
        assert!((fwd.x.atan2(fwd.z) - 0.5).abs() < 1e-3, "fwd={fwd:?}");
    }

    #[test]
    fn a_strafe_yaws_the_lower_body_and_sways_the_root() {
        use fmt_swtor::jba::{BoneKeys, Jba};
        use fmt_swtor::math::{Quat, V3};
        let bone = |name: &str| BoneKeys {
            name: Some(name.into()),
            decoding: Default::default(),
            rotations: vec![Quat::IDENTITY; 3],
            translations: vec![V3::ZERO; 3],
            moves: false,
        };
        let walk = Jba {
            length: 2.0 / 30.0,
            fps: 30.0,
            frames: 3,
            bones: vec![bone("Root"), bone("Pelvis")],
            root_motion: Default::default(),
        };
        let strafe = strafe_clip(&walk, 90.0, 12.0);
        assert!(strafe.bones[1].rotations[0].same_turn(Quat::from_axis_degrees(V3::Z, 90.0), 1e-4));
        assert_eq!(strafe.bones[0].translations[0].x, 0.0);
        let expected = 12.0 * (std::f32::consts::TAU / 3.0).sin();
        assert!((strafe.bones[0].translations[1].x - expected).abs() < 1e-3);
    }
}

/// Pose every animated body. The player switches to the walk clip while the
/// sim is moving; the demo mannequin and area NPCs stay idle.
fn posed_mannequin(
    posed: &mut Vec<(*const fmt_swtor::jba::Jba, u32, Vec<Vec3>)>,
    skeleton: &fmt_swtor::gr2::Model,
    clip: &fmt_swtor::jba::Jba,
    clip_bone: &[Option<usize>],
    seconds: f32,
) -> usize {
    let key = (clip as *const fmt_swtor::jba::Jba, seconds.to_bits());
    if let Some(at) = posed.iter().position(|(c, p, _)| (*c, *p) == key) {
        return at;
    }
    let joints = viewer::model::mannequin_joints(skeleton, clip, clip_bone, seconds);
    posed.push((key.0, key.1, joints));
    posed.len() - 1
}

fn animate_bodies(
    time: Res<Time>,
    game: Res<Game>,
    mut bodies: Query<(&mut AnimatedBody, Option<&Body>)>,
    mut transforms: Query<&mut Transform, Without<AnimatedBody>>,
) {
    let dt = time.delta_secs();
    let moving = game.movement != (0.0, 0.0);
    // Bodies that play the same clip at the same moment share one pose, so
    // the mannequin and a placeholder player do not pose the same clip twice.
    let mut posed: Vec<(*const fmt_swtor::jba::Jba, u32, Vec<Vec3>)> = Vec::new();
    for (mut body, sim) in &mut bodies {
        let target = if uses_walk_clip(moving, sim.map(|b| b.0)) {
            1.0
        } else {
            0.0
        };
        // The same 0.18 s ease and normalized phase the skinned bodies use.
        let k = 1.0 - (-dt / 0.18).exp();
        body.weights[0] += (1.0 - target - body.weights[0]) * k;
        body.weights[1] += (target - body.weights[1]) * k;
        let sum = body.weights[0] + body.weights[1];
        if sum > 1e-6 {
            body.weights = [body.weights[0] / sum, body.weights[1] / sum];
        } else {
            body.weights = if target > 0.5 { [0.0, 1.0] } else { [1.0, 0.0] };
        }
        let weights = body.weights;
        let set = body.set.clone();
        let length = (weights[0] * set.idle.length + weights[1] * set.walk.length).max(0.001);
        body.phase = (body.phase + dt / length) % 1.0;
        let idle_at = posed_mannequin(
            &mut posed,
            &set.skeleton,
            &set.idle,
            &set.idle_bone,
            body.phase * set.idle.length,
        );
        let walk_at = (weights[1] > 1e-4).then(|| {
            posed_mannequin(
                &mut posed,
                &set.skeleton,
                &set.walk,
                &set.walk_bone,
                body.phase * set.walk.length,
            )
        });
        let joints: Vec<Vec3> = if let Some(walk_at) = walk_at {
            (0..set.skeleton.skeleton.len())
                .map(|i| posed[idle_at].2[i].lerp(posed[walk_at].2[i], weights[1]))
                .collect()
        } else {
            posed[idle_at].2.clone()
        };
        for (entity, at) in body.bones.iter().zip(&joints) {
            if let Some(entity) = entity
                && let Ok(mut transform) = transforms.get_mut(*entity)
            {
                transform.translation = *at;
            }
        }
    }
}

/// Whether a joint of a stand-in body gets a block. The face's 29 `fc_*`
/// joints, the 30 finger joints and the helper joints (camera, name plate,
/// effects, weapon and twist joints) sit inside or on top of the bigger
/// joints, where a 5 cm block shows nothing. Leaving them out takes a body
/// from 140 moving entities to about 40, which is what kept a ship of 40
/// animated NPCs from holding 60 frames a second.
fn shows_a_block(joint: &str) -> bool {
    let name = joint.to_ascii_lowercase();
    !(name.starts_with("fc_")
        || name.contains("finger")
        || name.contains("twist")
        || name.contains("blend")
        || name.contains("weapon")
        || name.contains("skirt")
        || matches!(
            name.as_str(),
            "camera" | "nameplate" | "fxroot" | "god" | "master"
        ))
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

/// A placed lamp, so the viewer can decide which ones cast shadows. The
/// strength is the lamp's own, scaled by its reach, before the tuned lumens
/// multiply it, so a change to the lumens can be applied to lamps already
/// placed.
#[derive(Component)]
struct RoomLamp {
    strength: f32,
}

/// The practice arena's sun, so a change to its tuned strength reaches it.
#[derive(Component)]
struct ArenaSun;

/// Applies new values from `data/tuning/lighting.txt` to the lights that are
/// already placed: every lamp's strength and cone, the camera's cluster
/// reach, and the practice arena's sun and fill. Room lights and the cubemap
/// are handled by `update_room_lighting`, which eases them to the new levels.
fn retune_lights(
    tune: Res<Tuned<Lighting>>,
    area_lighting: Option<Res<AreaLighting>>,
    mut lamps: Query<(&RoomLamp, &mut SpotLight)>,
    mut camera: Query<(&mut ClusterConfig, &mut AmbientLight), With<MainCamera>>,
    mut suns: Query<&mut DirectionalLight, With<ArenaSun>>,
) {
    if !tune.is_changed() || tune.is_added() {
        return;
    }
    for (lamp, mut light) in &mut lamps {
        light.intensity = tune.lamp_lumens * lamp.strength * lamp_light();
        light.inner_angle = tune.lamp_inner_angle;
        light.outer_angle = tune.lamp_outer_angle;
    }
    for mut sun in &mut suns {
        sun.illuminance = tune.arena_sun * light_scale();
    }
    if let Ok((mut clusters, mut ambient)) = camera.single_mut() {
        if let ClusterConfig::FixedZ { z_config, .. } = &mut *clusters {
            z_config.far_z_mode = ClusterFarZMode::Constant(tune.cluster_far);
        }
        if area_lighting.is_none() {
            ambient.brightness = tune.arena_ambient * light_scale();
        }
    }
}

/// `OPENHERO_LAMP_LIGHT`, `OPENHERO_ENV_LIGHT`, `OPENHERO_BLOOM`,
/// `OPENHERO_LUT`, `OPENHERO_RAMP_LIGHT` and `OPENHERO_AMBIENT_LIGHT`:
/// multipliers for tuning visuals without rebuilding.
fn lamp_light() -> f32 {
    multiplier("OPENHERO_LAMP_LIGHT")
}

/// A multiplier on the two directional lights a `textured` room's ramp makes,
/// so how much a room is carried by that light is checked against the game
/// without a build.
fn ramp_light() -> f32 {
    multiplier("OPENHERO_RAMP_LIGHT")
}

/// A multiplier on the flat fill a room's profile makes.
fn ambient_light() -> f32 {
    multiplier("OPENHERO_AMBIENT_LIGHT")
}

fn environment_light() -> f32 {
    multiplier("OPENHERO_ENV_LIGHT")
}

fn bloom_light() -> f32 {
    multiplier("OPENHERO_BLOOM")
}

fn lut_light() -> f32 {
    multiplier("OPENHERO_LUT")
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

/// Keeps the active `skyscene` room's skyboxes and starfields centred on the
/// main camera so cockpit windows and outdoor skies always show the sky scene.
fn sync_skyscene(
    transition: Option<Res<RoomTransition>>,
    camera: Query<&Transform, (With<MainCamera>, Without<SkyPart>)>,
    mut skies: Query<(&SkyPart, &mut Transform, &mut Visibility)>,
) {
    let Ok(cam) = camera.single() else { return };
    let active = transition.as_ref().and_then(|t| t.active_sky.as_deref());
    for (sky, mut transform, mut vis) in &mut skies {
        let show = active.is_none_or(|name| name == sky.room);
        *vis = if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if show {
            transform.translation = cam.translation + sky.local_offset;
        }
    }
}

/// Keeps the subtle character rim light oriented opposite the camera's forward
/// direction so characters in darker rooms retain crisp rim separation.
fn update_character_rim(
    transition: Option<Res<RoomTransition>>,
    camera: Query<&Transform, (With<MainCamera>, Without<CharacterRimLight>)>,
    mut rim: Query<(&mut Transform, &mut DirectionalLight), With<CharacterRimLight>>,
) {
    let Ok(cam) = camera.single() else { return };
    let Ok((mut transform, mut light)) = rim.single_mut() else {
        return;
    };
    let mut back = cam.forward().as_vec3();
    back.y = 0.0;
    let back = back.normalize_or(Vec3::NEG_Z);
    let toward = (back * 0.85 + Vec3::Y * 0.45).normalize();
    *transform = light_transform(toward);
    let rim_mult = transition
        .as_ref()
        .map_or(1.0, |t| t.active_rim)
        .clamp(0.0, 3.0);
    light.illuminance = Lighting::current().character_rim_light * rim_mult * light_scale();
}

/// The share of a room's cubemap that lights it. A room with a sky over it
/// takes the whole map; an interior takes the tuned `environment_light_interior`
/// share of it.
fn environment_share(lighting: &swtor_world::lighting::Lighting) -> f32 {
    if lighting.outdoor {
        1.0
    } else {
        Lighting::current().environment_light_interior
    }
}
fn lamps_to_shadow(mut lamps: Vec<(f32, Entity)>, count: usize, reach: f32) -> Vec<Entity> {
    lamps.retain(|(distance, _)| *distance <= reach);
    lamps.sort_by(|a, b| a.0.total_cmp(&b.0));
    lamps
        .into_iter()
        .take(count)
        .map(|(_, lamp)| lamp)
        .collect()
}

/// How many lamps are allowed shadows this frame. `OPENHERO_LAMP_SHADOWS` sets
/// the count, which is how the leak is measured: the same room with and without
/// shows what a lamp was lighting through a bulkhead.
fn lamp_shadow_count() -> usize {
    std::env::var("OPENHERO_LAMP_SHADOWS")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or_else(|| Lighting::current().lamp_shadows_near)
}

/// Turns shadows on for the lamps nearest the camera and off for the rest.
///
/// A placed lamp lights in a wide cone, so one in the next room shines through
/// the bulkhead between them and the room the player stands in picks up light
/// from rooms they cannot see. A shadow map fixes that, and only the nearest
/// handful are worth one each.
fn shadow_near_lamps(
    camera: Query<&GlobalTransform, With<MainCamera>>,
    lamps: Query<(Entity, &GlobalTransform), With<RoomLamp>>,
    mut lights: Query<(Entity, &mut SpotLight), With<RoomLamp>>,
) {
    let Ok(camera) = camera.single() else {
        return;
    };
    let eye = camera.translation();
    let mut distances: Vec<(f32, Entity)> = Vec::with_capacity(lamps.iter().len());
    for (entity, transform) in &lamps {
        distances.push((transform.translation().distance(eye), entity));
    }
    let casters = lamps_to_shadow(
        distances,
        lamp_shadow_count(),
        Lighting::current().lamp_shadow_reach,
    );
    for (entity, mut light) in &mut lights {
        let wanted = casters.contains(&entity);
        if light.shadow_maps_enabled != wanted {
            light.shadow_maps_enabled = wanted;
        }
    }
}

/// Tracks which room zone the player stands in and smoothly blends ambient
/// fill, directional lights, bloom, fog, environment cubemap, 3D colour cube,
/// and active skyscene room as the player walks between rooms.
fn update_room_lighting(
    mut commands: Commands,
    time: Res<Time>,
    game: Res<Game>,
    cutscene: Res<CutsceneState>,
    tune: Res<Tuned<Lighting>>,
    area_lighting: Option<ResMut<AreaLighting>>,
    transition: Option<ResMut<RoomTransition>>,
    mut clear_color: ResMut<ClearColor>,
    mut camera: Query<
        (
            Entity,
            &mut AmbientLight,
            Option<&mut Bloom>,
            Option<&mut DistanceFog>,
            Option<&mut viewer::colorcube::ColorCube>,
            Option<&mut viewer::colorcube::ColorCubeParams>,
        ),
        With<MainCamera>,
    >,
    mut dir_lights: Query<(&RoomLightSlot, &mut DirectionalLight, &mut Transform)>,
) {
    let (Some(mut area_lighting), Some(mut transition)) = (area_lighting, transition) else {
        return;
    };
    if area_lighting.zones.is_empty() {
        return;
    }
    // New values in `data/tuning/lighting.txt`: every room's lights are worked
    // out again, and forgetting the active room makes this frame apply its
    // cubemap strength again as well. The lights then ease to the new levels
    // like they do on a room change.
    if tune.is_changed() && !tune.is_added() {
        for zone in &mut area_lighting.zones {
            zone.room = room_light(&zone.zone.lighting, zone.ramp.as_deref(), &zone.lamps);
        }
        transition.active_zone = None;
    }
    let area_lighting = &*area_lighting;
    let (pos, snap_cutscene_cut) = if let Some(shot) = game
        .talk
        .as_ref()
        .and_then(|t| t.director.as_ref())
        .and_then(|d| d.shot)
    {
        (Vec3::from(shot.eye), true)
    } else if let Some(pose) = cutscene.player_pose {
        (Vec3::from(pose.position), true)
    } else {
        let Some(player) = game.world.units.iter().find(|u| u.id == PLAYER) else {
            return;
        };
        (viewer::to_bevy(player.position), false)
    };
    let raw_zones: Vec<swtor_world::lighting::RoomZone> =
        area_lighting.zones.iter().map(|z| z.zone.clone()).collect();
    // Pick the best room zone containing or nearest to the camera, by the same
    // rule the lighting tests pin down: the nearest room, then indoors before
    // outdoors, then the smaller room.
    let Some(target_idx) = swtor_world::lighting::zone_at(&raw_zones, pos.to_array()) else {
        return;
    };
    let dt = time.delta_secs().min(0.1);
    let target = &area_lighting.zones[target_idx];
    let Ok((cam_entity, mut ambient, bloom, fog, cube, cube_params)) = camera.single_mut() else {
        return;
    };

    // `OPENHERO_LIGHT_LOG=1` prints the room the lights are easing toward and
    // the numbers they ease to, every frame. A flicker shows here as a value
    // that jumps up and down from one line to the next.
    if std::env::var_os("OPENHERO_LIGHT_LOG").is_some() {
        let illums: Vec<f32> = target.room.lights.iter().map(|l| l.illuminance).collect();
        eprintln!(
            "light {} amb {:.1} dirs {:?}",
            target.zone.room, target.room.brightness, illums
        );
    }

    // Detect room change for discrete resources (cubemap, LUT crossfade, sky).
    let room_changed = transition.active_zone != Some(target_idx);
    let alpha = if snap_cutscene_cut && room_changed {
        1.0
    } else {
        1.0 - (-dt * tune.room_blend_rate).exp()
    };
    if room_changed {
        // `OPENHERO_ROOM_LOG=1` prints every room change with the position it
        // was judged from, so a room that keeps changing back and forth shows
        // as a run of alternating lines rather than a feeling of flicker.
        if std::env::var_os("OPENHERO_ROOM_LOG").is_some() {
            eprintln!(
                "room {} from ({:.2}, {:.2}, {:.2})",
                target.zone.room, pos.x, pos.y, pos.z
            );
        }
        transition.active_zone = Some(target_idx);
        transition.active_sky = target
            .zone
            .lighting
            .skyscene_room
            .as_deref()
            .map(str::to_ascii_lowercase);
        if let Some((env, mean)) = &target.environment {
            commands
                .entity(cam_entity)
                .insert(bevy::light::GeneratedEnvironmentMapLight {
                    environment_map: env.clone(),
                    intensity: tune.environment_light
                        * environment_share(&target.zone.lighting)
                        * environment_light()
                        / mean.max(0.0001),
                    ..default()
                });
        }
        if let Some(mut cc) = cube {
            let next_lut = target
                .color_cube
                .clone()
                .unwrap_or_else(|| area_lighting.identity_lut.clone());
            cc.lut_a = cc.lut_b.clone();
            cc.lut_b = next_lut;
            transition.lut_blend = if snap_cutscene_cut { 1.0 } else { 0.0 };
        }
    }

    // Smoothly advance 3D colour cube crossfade.
    transition.lut_blend = (transition.lut_blend + dt * tune.colour_cube_blend_rate).min(1.0);
    transition.active_rim += (target.zone.lighting.rim - transition.active_rim) * alpha;
    if let Some(mut params) = cube_params {
        params.blend = transition.lut_blend;
        let target_strength = if target.color_cube.is_some() {
            lut_light().clamp(0.0, 1.0)
        } else {
            0.0
        };
        params.strength += (target_strength - params.strength) * alpha;
    }

    // Smoothly blend ambient fill.
    let target_ambient_brightness = ambient_light()
        * if target.environment.is_some() {
            target.room.brightness * tune.environment_ambient
        } else {
            target.room.brightness
        };
    ambient.brightness += (target_ambient_brightness - ambient.brightness) * alpha;
    let a_cur = ambient.color.to_srgba();
    let a_tgt = target.room.ambient.to_srgba();
    ambient.color = Color::srgb(
        a_cur.red + (a_tgt.red - a_cur.red) * alpha,
        a_cur.green + (a_tgt.green - a_cur.green) * alpha,
        a_cur.blue + (a_tgt.blue - a_cur.blue) * alpha,
    );

    // Smoothly blend directional room lights.
    for (slot, mut light, mut transform) in &mut dir_lights {
        if let Some(tgt) = target.room.lights.get(slot.0) {
            light.illuminance += (tgt.illuminance - light.illuminance) * alpha;
            let c_cur = light.color.to_srgba();
            let c_tgt = tgt.colour.to_srgba();
            light.color = Color::srgb(
                c_cur.red + (c_tgt.red - c_cur.red) * alpha,
                c_cur.green + (c_tgt.green - c_cur.green) * alpha,
                c_cur.blue + (c_tgt.blue - c_cur.blue) * alpha,
            );
            let target_rot = light_transform(tgt.toward).rotation;
            transform.rotation = transform.rotation.slerp(target_rot, alpha);
        } else {
            light.illuminance *= 1.0 - alpha;
        }
    }

    // Smoothly blend bloom and fog.
    if let Some(mut bloom) = bloom {
        let target_bloom = (tune.bloom * target.zone.lighting.bloom_intensity * bloom_light())
            .clamp(0.0, tune.bloom_max);
        bloom.intensity += (target_bloom - bloom.intensity) * alpha;
    }
    if let Some(mut fog) = fog {
        let c = target.zone.lighting.fog_colour;
        let f_cur = fog.color.to_srgba();
        let tgt_a = target.zone.lighting.fog_max.clamp(0.0, 1.0);
        fog.color = Color::srgba(
            f_cur.red + (c[0] - f_cur.red) * alpha,
            f_cur.green + (c[1] - f_cur.green) * alpha,
            f_cur.blue + (c[2] - f_cur.blue) * alpha,
            f_cur.alpha + (tgt_a - f_cur.alpha) * alpha,
        );
    }

    // Smoothly adjust clear colour between indoor space and outdoor sky.
    let dark_sky = !target.zone.lighting.outdoor
        || (!target.zone.lighting.three_point() && target.zone.lighting.polar > 90.0);
    let tgt_clear = if dark_sky {
        [0.02, 0.03, 0.05]
    } else {
        [0.52, 0.62, 0.72]
    };
    let cc = clear_color.0.to_srgba();
    clear_color.0 = Color::srgb(
        cc.red + (tgt_clear[0] - cc.red) * alpha,
        cc.green + (tgt_clear[1] - cc.green) * alpha,
        cc.blue + (tgt_clear[2] - cc.blue) * alpha,
    );
}

fn multiplier(name: &str) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|value: &f32| value.is_finite() && *value >= 0.0)
        .unwrap_or(1.0)
}

/// `OPENHERO_LIGHT_SCALE`: a multiplier on every light a room's profile
/// makes, so two runs can be compared without a build.
fn light_scale() -> f32 {
    std::env::var("OPENHERO_LIGHT_SCALE")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .filter(|scale: &f32| scale.is_finite() && *scale >= 0.0)
        .unwrap_or(1.0)
}

/// One room's profile as Bevy lights: its ambient fill and up to three
/// directional lights.
struct RoomLight {
    ambient: Color,
    brightness: f32,
    lights: Vec<OneLight>,
}

struct OneLight {
    colour: Color,
    illuminance: f32,
    /// Towards the light, in Bevy's axes.
    toward: Vec3,
    shadows: bool,
}

/// The darkest and brightest colours of a room's ramp, each scaled so the
/// ramp's brightest texel is full.
///
/// The texels are a gradient of hue and relative strength, not a light
/// level; the room's own intensity sets the level. `fill_warm_space` runs
/// from black to a warm grey, and the ship's interior ramp from a dark blue
/// to a lighter one. A room that names no ramp falls back to its front
/// colour, at a tenth of it for the dark end.
fn ramp_ends(ramp: Option<&[[f32; 3]]>, front: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let Some(ramp) = ramp.filter(|ramp| !ramp.is_empty()) else {
        return ([front[0] * 0.1, front[1] * 0.1, front[2] * 0.1], front);
    };
    let peak = ramp
        .iter()
        .flat_map(|colour| *colour)
        .fold(0.0f32, f32::max)
        .max(0.001);
    let scale = |colour: [f32; 3]| {
        [
            colour[0] / peak * front[0],
            colour[1] / peak * front[1],
            colour[2] / peak * front[2],
        ]
    };
    (scale(ramp[0]), scale(ramp[ramp.len() - 1]))
}

/// A light standing ten metres along `toward`, shining at the origin.
///
/// `looking_at` has no answer when the light looks straight along its up
/// axis, and a ceiling light does exactly that: its up is leaned onto z
/// first so the transform is a turn rather than a nan.
fn light_transform(toward: Vec3) -> Transform {
    let toward = toward.normalize_or(Vec3::Y);
    let up = if toward.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    Transform::from_translation(toward * 10.0).looking_at(Vec3::ZERO, up)
}

/// Turns a room's profile into the lights the viewer spawns.
///
/// A `three_point` room gets its key light along `light_azimuth`/
/// `light_polar`, a fill from the other side in the profile's side colour and
/// a rim in its back colour. A `textured` room gets no sun, because the game
/// shades it from the ramp its `illumination_map` names: its brightest end
/// lights the room from above and its darkest from below. Both get an ambient
/// fill mixed from the front and side colours, tinted the way the room is and
/// strong enough to carry an interior on its own.
fn room_light(
    lighting: &swtor_world::lighting::Lighting,
    ramp: Option<&[[f32; 3]]>,
    lamps: &[swtor_world::lighting::Lamp],
) -> RoomLight {
    let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let colour = |c: [f32; 3]| Color::srgb(c[0], c[1], c[2]);
    let fill = mix(lighting.front, lighting.side, 0.5);
    // The ambient's colour carries the room's tint; its strength carries the
    // brightness, so a grey side light does not dim the tint as well.
    let brightest = fill[0].max(fill[1]).max(fill[2]).max(0.001);
    let tint = [
        fill[0] / brightest,
        fill[1] / brightest,
        fill[2] / brightest,
    ];
    let scale = light_scale();
    let tune = Lighting::current();
    let mut lights = Vec::new();
    let toward = viewer::dir_to_bevy(lighting.toward());
    if lighting.three_point() {
        // A polar past the horizon puts the light below the room, which the
        // game uses to say there is none; hold it just above instead.
        let key = if toward.y < 0.08 {
            Vec3::new(toward.x, 0.08, toward.z).normalize_or(Vec3::Y)
        } else {
            toward.normalize_or(Vec3::Y)
        };
        lights.push(OneLight {
            colour: colour(lighting.front),
            illuminance: tune.key_light * lighting.intensity * luma(lighting.front),
            toward: key,
            shadows: lighting.shadows,
        });
        lights.push(OneLight {
            colour: colour(lighting.side),
            illuminance: tune.fill_light * lighting.intensity * luma(lighting.side),
            toward: Vec3::new(-key.x, 0.35, -key.z).normalize_or(Vec3::Y),
            shadows: false,
        });
        if luma(lighting.back) > 0.02 {
            lights.push(OneLight {
                colour: colour(lighting.back),
                illuminance: tune.rim_light
                    * lighting.intensity
                    * lighting.rim
                    * luma(lighting.back),
                toward: Vec3::new(-key.x, 0.1, -key.z).normalize_or(Vec3::NEG_Z),
                shadows: false,
            });
        }
    } else {
        // The room's ramp runs from its darkest end to its brightest. Two
        // slightly angled opposing directional lights approximate that ramp
        // across both horizontal floors and vertical walls without blowing out
        // flat decks or overpowering the room's placed lamps.
        let (low, high) = ramp_ends(ramp, lighting.front);
        lights.push(OneLight {
            colour: colour(high),
            illuminance: tune.ramp_high_light * lighting.intensity * ramp_light(),
            toward: Vec3::new(0.25, 0.94, 0.22).normalize(),
            shadows: false,
        });
        lights.push(OneLight {
            colour: colour(low),
            illuminance: tune.ramp_low_light * lighting.intensity * ramp_light(),
            toward: Vec3::new(-0.25, -0.94, -0.22).normalize(),
            shadows: false,
        });
    }
    // The room's own fixtures. Its lamps hang at the ceiling, so the light a
    // room gets from them comes from above, in their colour rather than the
    // profile's ramp colour. This is what makes the barracks read warm and a
    // corridor read blue: rooms whose lamps are amber get amber from above.
    if let Some((lamp_colour, lamp_strength)) = lamp_fill(lamps) {
        lights.push(OneLight {
            colour: colour(lamp_colour),
            illuminance: tune.lamp_room_fill * lighting.intensity * lamp_strength,
            toward: Vec3::Y,
            shadows: false,
        });
    }
    for light in &mut lights {
        light.illuminance *= scale;
    }
    RoomLight {
        ambient: colour(tint),
        brightness: scale * tune.ambient_fill * lighting.intensity * luma(fill),
        lights,
    }
}

/// The colour a room's fixtures put into it, weighted by their strength, and
/// their mean strength. `None` when the room places no lamp at all.
fn lamp_fill(lamps: &[swtor_world::lighting::Lamp]) -> Option<([f32; 3], f32)> {
    let mut sum = [0.0f32; 3];
    let mut weights = 0.0f32;
    for lamp in lamps {
        let weight = lamp.intensity.max(0.0);
        for (axis, part) in sum.iter_mut().enumerate() {
            *part += lamp.colour[axis] * weight;
        }
        weights += weight;
    }
    if lamps.is_empty() || weights <= 0.0 {
        return None;
    }
    let colour = [sum[0] / weights, sum[1] / weights, sum[2] / weights];
    Some((colour, weights / lamps.len() as f32))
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

/// Drives zone background music playlists and cutscene `Play Music` cues with
/// smooth crossfades and dialogue volume ducking.
#[allow(clippy::too_many_arguments)]
fn step_music(
    mut commands: Commands,
    time: Res<Time>,
    mut game: ResMut<Game>,
    mut music: ResMut<MusicPlayer>,
    area: Option<Res<AreaMaterials>>,
    mut sources: ResMut<Assets<AudioSource>>,
    mut tracks: Query<(Entity, &mut MusicTrackPlayer, Option<&mut AudioSink>)>,
) {
    if !music_enabled() {
        return;
    }
    let dt = time.delta_secs().min(0.1);
    let base_vol = music_base_volume();
    let tune = viewer::tune::Music::current();
    let target_vol = if game.talk.is_some() {
        base_vol * tune.talk_share
    } else {
        base_vol
    };
    let fade_rate = base_vol.max(0.05) / tune.fade_seconds.max(0.01);

    // 1. Start a pending cutscene `Play Music` cue if one arrived.
    if let Some(cue) = music.pending_cue.take()
        && let Some(area) = area.as_deref()
        && let Some(bank) = music.bank.as_ref()
    {
        let resolved = bank.resolve_cue(&cue);
        if let Some(source) = resolved.first().copied() {
            let handle = if let Some(cached) = music.cache.get(&source.source_id) {
                Some(cached.clone())
            } else {
                match swtor_world::music::read_track_ogg(&area.install, source) {
                    Ok(ogg) => {
                        let h = sources.add(AudioSource { bytes: ogg.into() });
                        music.cache.insert(source.source_id, h.clone());
                        Some(h)
                    }
                    Err(e) => {
                        game.log.push(format!("cutscene music {cue}: {e}"));
                        None
                    }
                }
            };
            if let Some(handle) = handle {
                if let Some(prev) = music.active.take()
                    && let Ok((_, mut tp, _)) = tracks.get_mut(prev)
                {
                    tp.fading_out = true;
                }
                let entity = commands
                    .spawn((
                        AudioPlayer(handle),
                        PlaybackSettings::ONCE.with_volume(bevy::audio::Volume::Linear(0.0)),
                        MusicTrackPlayer {
                            volume: 0.0,
                            fading_out: false,
                        },
                    ))
                    .id();
                music.active = Some(entity);
                music.in_cutscene_cue = true;
                music.resume_zone = false;
                let msg = format!("cutscene music: {cue} (wem {})", source.source_id);
                println!("{msg}");
                game.log.push(msg);
            }
        } else {
            game.log
                .push(format!("cutscene music: {cue} (no playable track in bank)"));
        }
    }

    // 2. Check if the active track finished playing.
    let mut active_finished = false;
    for (entity, mut tp, sink) in &mut tracks {
        if tp.fading_out {
            tp.volume = (tp.volume - fade_rate * dt).max(0.0);
            if let Some(mut sink) = sink {
                sink.set_volume(bevy::audio::Volume::Linear(tp.volume));
                if tp.volume <= 1e-4 || sink.empty() {
                    commands.entity(entity).despawn();
                }
            } else if tp.volume <= 1e-4 {
                commands.entity(entity).despawn();
            }
        } else {
            if tp.volume < target_vol {
                tp.volume = (tp.volume + fade_rate * dt).min(target_vol);
            } else {
                tp.volume = (tp.volume - fade_rate * dt).max(target_vol);
            }
            if let Some(mut sink) = sink {
                sink.set_volume(bevy::audio::Volume::Linear(tp.volume));
                if sink.empty() && music.active == Some(entity) {
                    active_finished = true;
                }
            }
        }
    }
    if active_finished {
        if let Some(done) = music.active.take() {
            commands.entity(done).despawn();
        }
        if !music.in_cutscene_cue && !music.zone_tracks.is_empty() {
            music.zone_index = (music.zone_index + 1) % music.zone_tracks.len();
            music.resume_zone = true;
        }
    }

    // 3. Start or resume the area's zone music playlist when requested.
    if music.resume_zone
        && !music.zone_tracks.is_empty()
        && let Some(area) = area.as_deref()
    {
        music.resume_zone = false;
        let count = music.zone_tracks.len();
        let mut started = None;
        for step in 0..count {
            let idx = (music.zone_index + step) % count;
            let src = music.zone_tracks[idx];
            if let Some(cached) = music.cache.get(&src.source_id) {
                started = Some((idx, src.source_id, cached.clone()));
                break;
            }
            if let Ok(ogg) = swtor_world::music::read_track_ogg(&area.install, src) {
                let h = sources.add(AudioSource { bytes: ogg.into() });
                music.cache.insert(src.source_id, h.clone());
                started = Some((idx, src.source_id, h));
                break;
            }
        }
        if let Some((idx, _src_id, handle)) = started {
            music.zone_index = idx;
            if let Some(prev) = music.active.take()
                && let Ok((_, mut tp, _)) = tracks.get_mut(prev)
            {
                tp.fading_out = true;
            }
            let entity = commands
                .spawn((
                    AudioPlayer(handle),
                    PlaybackSettings::ONCE.with_volume(bevy::audio::Volume::Linear(0.0)),
                    MusicTrackPlayer {
                        volume: 0.0,
                        fading_out: false,
                    },
                ))
                .id();
            music.active = Some(entity);
        }
    }
}

/// Loads (and caches) a cutscene gesture `.jba` clip for a body's animation
/// folder (`bfnnew`, `bmnnew`, `protocol`, ...).
fn load_gesture_clip(
    cache: &mut GestureCache,
    install: &tor_vfs::Install,
    clip_names: &mut Option<String>,
    folder: &str,
    skeleton: &fmt_swtor::gr2::Model,
    action: &str,
) -> Option<(std::sync::Arc<fmt_swtor::jba::Jba>, Vec<Option<usize>>)> {
    if folder.is_empty() || action.trim().is_empty() {
        return None;
    }
    let key = (folder.to_string(), action.trim().to_ascii_lowercase());
    if let Some(hit) = cache.clips.get(&key) {
        return hit.clone();
    }
    let names_list = clip_names.get_or_insert_with(|| swtor_world::clips::game_clip_names(install));
    let candidates = swtor_world::cutscene::gesture_clip_candidates(action);
    let mut loaded = None;
    for stem in candidates {
        let query = format!("{folder}/{stem}");
        let Some(path) = swtor_world::clips::choose(names_list.lines(), &query) else {
            continue;
        };
        let Some(Ok(bytes)) = install.read(path) else {
            continue;
        };
        let Ok(mut clip) = fmt_swtor::jba::read(&bytes) else {
            continue;
        };
        if !clip.bones.iter().all(|b| b.name.is_some()) {
            let Some(bone_names) = swtor_world::clips::network_names(install, path) else {
                continue;
            };
            let refs: Vec<&str> = bone_names.iter().map(String::as_str).collect();
            clip.name_bones(&refs);
        }
        let bone_map = viewer::model::match_bones(skeleton, &clip);
        if bone_map.iter().any(Option::is_some) {
            loaded = Some((std::sync::Arc::new(clip), bone_map));
            break;
        }
    }
    cache.clips.insert(key, loaded.clone());
    loaded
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
    fn a_room_takes_the_colour_of_its_lamps_weighted_by_strength() {
        let lamp = |colour: [f32; 3], intensity: f32| swtor_world::lighting::Lamp {
            room: "a_room".into(),
            position: [0.0; 3],
            range: 8.0,
            colour,
            intensity,
            profile: None,
            falloff: None,
            lens: None,
            rotation: [0.0; 3],
        };
        assert!(lamp_fill(&[]).is_none(), "a room with no lamp adds no fill");
        let warm = lamp_fill(&[lamp([1.0, 0.5, 0.0], 1.0), lamp([1.0, 0.5, 0.0], 3.0)]);
        assert_eq!(warm, Some(([1.0, 0.5, 0.0], 2.0)));
        let mixed = lamp_fill(&[lamp([0.0, 0.0, 1.0], 1.0), lamp([1.0, 1.0, 1.0], 1.0)]);
        assert_eq!(mixed.map(|(colour, _)| colour), Some([0.5, 0.5, 1.0]));
    }

    #[test]
    fn only_the_nearest_lamps_inside_reach_cast_shadows() {
        let lamp = Entity::from_bits;
        // A lamp every metre along a corridor, so more of them sit inside the
        // 30 m reach than the cap allows and the cap is what decides.
        let mut asked: Vec<(f32, Entity)> =
            (0..40).map(|i| (i as f32, lamp(100 + i as u64))).collect();
        // One lamp far beyond any room the player could be in.
        let tune = Lighting::default();
        asked.push((tune.lamp_shadow_reach + 1.0, lamp(999)));
        let chosen = lamps_to_shadow(asked, tune.lamp_shadows_near, tune.lamp_shadow_reach);
        assert_eq!(chosen.len(), tune.lamp_shadows_near);
        assert_eq!(chosen[0], lamp(100), "the nearest lamp comes first");
        assert!(
            !chosen.contains(&lamp(999)),
            "a lamp out of reach is left dark"
        );
        assert!(
            !chosen.contains(&lamp(100 + tune.lamp_shadows_near as u64)),
            "one lamp past the cap is left without a shadow"
        );
    }

    #[test]
    fn a_sequence_frame_keeps_its_folder_and_extension() {
        assert_eq!(numbered("/tmp/shot.png", 7), "/tmp/shot_007.png");
        assert_eq!(numbered("shot", 12), "shot_012");
    }

    #[test]
    fn only_a_moving_player_uses_the_walk_clip() {
        assert!(uses_walk_clip(true, Some(PLAYER)));
        assert!(!uses_walk_clip(false, Some(PLAYER)));
        assert!(!uses_walk_clip(true, Some(EntityId(10))));
        assert!(!uses_walk_clip(true, None));
    }

    #[test]
    fn the_player_list_falls_back_until_a_character_is_saved() {
        let dir = std::env::temp_dir().join(format!("openhero-pick-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let saved = dir.join("character.look");
        let _ = std::fs::remove_file(&saved);
        let kira = "npc.companion.jedi_knight.kira_carsen";
        let list = format!("character, {kira}");
        // No saved character yet: the next name in the list.
        assert_eq!(pick_player(&list, Some(saved.clone())), kira);
        assert_eq!(pick_player("character", Some(saved.clone())), DEFAULT_PLAYER_MODEL);
        assert_eq!(pick_player("character", None), DEFAULT_PLAYER_MODEL);
        std::fs::write(&saved, "key player\nbody bfn\n").unwrap();
        let look = format!("{LOOK_PREFIX}{}", saved.display());
        assert_eq!(pick_player(&list, Some(saved.clone())), look);
        assert_eq!(pick_player("CHARACTER", Some(saved.clone())), look);
        // A record named first wins over the saved character.
        assert_eq!(pick_player(&format!("{kira},character"), Some(saved.clone())), kira);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
