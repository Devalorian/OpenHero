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
use bevy::light::cluster::{ClusterConfig, ClusterFarZMode, ClusterZConfig, GlobalClusterSettings};
use bevy::pbr::{DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use input::{Action, Device, Frame, Mapper, Modifiers, PadAxis, Profile, Source};
use play::camera::{Mode, Rig};
use play::queue::{Press, Queue};
use play::repeat::Repeater;
use play::rotation::ability;
use play::targeting::{self, Candidate, Soft};
use play::{AbilityId, Aim, EntityId, Intent};
use sim::{Defence, Event, Refusal, World};

#[cfg(unix)]
mod control;
mod creator;
mod portrait;
mod cast;
mod spawner;
mod story;
use swtor_prep::combat::Refused;
use swtor_world::occlusion::{Box3, Occluder, Occlusion, PropBudget, Sight, View};
use viewer::options::{KEYBOARD, Menu, Nav, Outcome, PAD, SubtitleStyle, bound};
use viewer::*;
use viewer_bodies::driven;
use viewer_bodies::*;
use viewer_hud as hud;
use viewer_hud::{HudPlugin, HudSet, TalkScene};
use viewer_lighting::*;
use viewer_music::*;
use viewer_talk::*;

#[cfg(feature = "flash_hud")]
mod flash;
mod grass;
mod loading_screen;
mod main_menu;

/// Keeps Windows from replacing the window with its greyed "Not
/// Responding" ghost while an area builds. The build runs on the main
/// thread for several seconds, and Windows ghosts a window that has not
/// taken its messages for five; with ghosting off, the loading screen
/// stays up until the area is ready. (`DisableProcessWindowsGhosting`,
/// user32, process-wide.)
#[cfg(windows)]
fn keep_window_during_builds() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn DisableProcessWindowsGhosting();
    }
    // SAFETY: takes no arguments, returns nothing, and only changes how
    // the window manager treats this process's windows.
    unsafe { DisableProcessWindowsGhosting() };
}

fn main() {
    #[cfg(windows)]
    keep_window_during_builds();
    viewer::setup::apply_saved_game_dir();
    // The setup screen asks for the game's folder. It opens when asked for,
    // and on a run that needs the game's files but cannot find them.
    let no_install = tor_vfs::Install::find().is_none();
    if no_install {
        eprintln!("No SWTOR install was found, so the setup screen opens.");
    }
    if no_install || std::env::args().any(|arg| arg == "--setup") {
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

    ship_demo();
    apply_defaults();
    let shot = std::env::var("OPENHERO_SHOT").ok();
    let cmds = console_commands();
    let player_run = viewer::crash::PlayerRun::of(shot.is_some() || cmds.is_some());
    viewer::crash::dialog_on_lost_device(player_run);
    let run_folder = viewer::crash::make_run_folder();
    if let Some(folder) = &run_folder {
        viewer::crash::start_run_log(folder);
        viewer::crash::install_hook(folder.clone(), viewer::crash::facts());
        viewer::crash::install_signal_handlers(folder);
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
                    let crash_file = previous.join(viewer::crash::CRASH);
                    if crash_file.exists() {
                        eprintln!("  crash report: {}", crash_file.display());
                    }
                    let log_file = previous.join(viewer::crash::LOG);
                    if log_file.exists() {
                        eprintln!("  run log: {}", log_file.display());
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
    .add_plugins(viewer::skin::SkinPlugin)
    .add_plugins(viewer::hair::HairPlugin)
    .add_plugins(viewer::garment::GarmentPlugin)
    .add_plugins(viewer::hologram::HologramPlugin)
    .add_plugins(viewer::saber::SaberPlugin)
    .add_plugins(viewer::terrain_hms::HmsTerrainPlugin)
    .add_plugins(viewer::terrain_splat::TerrainSplatPlugin)
    .add_plugins(viewer::vegetation::VegetationPlugin)
    .add_plugins(viewer::tune::TuningPlugin)
    .add_plugins(StagesPlugin)
    .add_plugins(viewer::drawn::DrawnFramesPlugin)
    .add_plugins(LightingPlugin)
    .add_plugins(MusicPlugin)
    .add_plugins(BodiesPlugin)
    .add_plugins(TalkPlugin)
    .add_plugins(HudPlugin)
    .add_plugins(portrait::PortraitPlugin)
    .add_systems(
        Update,
        light_focus.in_set(Stage::Lighting).before(LightingSet),
    )
    .add_systems(Startup, viewer::crash::refuse_software_adapter)
    .add_systems(
        Update,
        (play_fx_sounds, step_fx_sound_fades)
            .chain()
            .in_set(Stage::Audio)
            .after(MusicSet),
    )
    .add_systems(
        Update,
        update_crash_breadcrumbs
            .in_set(Stage::Audio)
            .after(MusicSet)
            .after(lip_sync),
    )
    .add_systems(Update, sync_character_texture_options)
    // Bevy packs every shadow-casting SpotLight into layers of the
    // `directional_light_shadow_map_texture` 2D array. At the default 2048 px
    // each layer costs 16 MB, so room transitions that reallocate 24+ layers
    // spike VRAM by ~450 MB and trigger `OutOfMemory` on mid-range GPUs.
    // 1024 px keeps the whole array under 64 MB while keeping crisp shadows.
    .insert_resource(bevy::light::DirectionalLightShadowMap { size: 1024 })
    .insert_resource(Time::<Fixed>::from_hz(1000.0 / sim::TICK as f64))
    .insert_resource(ClearColor(Color::srgb(0.03, 0.05, 0.09)))
    .insert_resource(new_game(shot.is_some()))
    .add_systems(Startup, creator::ask_at_start)
    .init_resource::<Walk>()
    .init_resource::<QuestIndex>()
    .init_resource::<story::StoryIndex>()
    .init_resource::<StartupClock>()
    // Start-up builds only the camera and the HUD, then opens the area
    // picker or starts loading what the run asked for. The area's own
    // start-up work runs in `AreaStartup` once the loading screen is up.
    .add_systems(Startup, (setup_base, choose_start).chain())
    .add_systems(Update, story_start_progress)
    .add_systems(
        AreaStartup,
        (
            perf_mark::<0>,
            load_animations,
            perf_mark::<1>,
            load_area_play,
            arm,
            perf_mark::<2>,
            prepare_missions,
            perf_mark::<3>,
            setup,
            perf_mark::<4>,
            show_model,
            perf_mark::<5>,
            start_spawner_walk,
        )
            .chain(),
    )
    // The area's start-up work runs first in the loading stage, then the
    // area build, then the system that takes the loading screen away. The
    // start-up work has the whole world to itself while it runs, so its
    // order against Bevy's own systems does not matter.
    .add_systems(
        Update,
        run_area_startup
            .in_set(Stage::Loading)
            .before(show_area)
            .ambiguous_with_all(),
    )
    .add_systems(
        Update,
        reveal_area
            .in_set(Stage::Loading)
            .after(tick_loading_screen),
    )
    .add_systems(Update, (loading_screen::dress, loading_screen::animate).in_set(Stage::Loading).before(run_area_startup))
    .add_systems(Update, (finish_catalog_build, finish_clips_build, start_arm_build, finish_arm_build).chain().in_set(Stage::Loading).before(run_area_startup))
    .add_systems(Update, (start_pending_sounds, finish_sounds_build))
    .add_systems(Update, (finish_spawner_walk, finish_look_prefetch).in_set(Stage::Loading).before(show_area))
    .add_systems(
        Update,
        (
            (show_area, show_conversation, finish_loading_screen)
                .chain()
                .run_if(area_build_ready),
            tick_loading_screen,
        )
            .chain()
            .in_set(Stage::Loading),
    )
    .add_systems(
        Update,
        (
            picker,
            spawner::keys,
            read_input,
            click_target,
            creator::update,
            interact,
            aim,
        )
            .chain()
            .in_set(Stage::Input),
    )
    .add_systems(
        Update,
        (
            cast::spawn_conversation_cast,
            cast::debug_cast,
            cast::debug_heights,
            story::follow_conversations,
            story::play_intro,
            story::story_shots,
        )
            .chain()
            .after(interact)
            .in_set(Stage::Input),
    )
    .add_systems(Update, sync.in_set(Stage::World))
    .add_systems(
        Update,
        (stream_prop_chunks, occlude)
            .chain()
            .after(sync)
            .in_set(Stage::World),
    )
    .add_systems(
        Update,
        (
            update_terrain_lod,
            grass::stream,
            animate_water,
            move_on_paths,
            stream_area_npcs,
        )
            .after(sync)
            .in_set(Stage::World),
    )
    .add_systems(Last, log_hitches.run_if(|| viewer_bodies::hitch_log()))
    .add_systems(First, stage_mark_start.run_if(fps_log_enabled))
    .add_systems(
        Update,
        stage_mark_pre
            .before(Stage::Window)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        Update,
        stage_mark_world
            .after(Stage::World)
            .before(Stage::Lighting)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        Update,
        stage_mark_light
            .after(Stage::Lighting)
            .before(Stage::Hud)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        Update,
        stage_mark_hud
            .after(Stage::Hud)
            .before(Stage::Animation)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        Update,
        stage_mark_anim
            .after(Stage::Animation)
            .before(Stage::Audio)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        Update,
        stage_mark_audio
            .after(Stage::Audio)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        PostUpdate,
        stage_mark_post_xform
            .after(bevy::transform::TransformSystems::Propagate)
            .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        PostUpdate,
        stage_mark_post_vis
            .after(bevy::camera::visibility::VisibilitySystems::CheckVisibility)
            .before(bevy::light::SimulationLightSystems::CheckLightVisibility)
            .run_if(fps_log_enabled),
    )
    .add_systems(
        PostUpdate,
        stage_mark_post_light
            .after(bevy::light::SimulationLightSystems::CheckLightVisibility)
            .run_if(fps_log_enabled),
    )
    .add_systems(Last, log_fps.run_if(fps_log_enabled))
    .add_systems(
        Update,
        (spawn_enemy, spawner::remove_enemies)
            .in_set(Stage::World)
            .before(sync),
    )
    .add_systems(
        Update,
        swap_loadout
            .run_if(resource_exists::<LoadoutRequest>)
            .in_set(Stage::World)
            .before(sync),
    )
    .add_systems(
        Update,
        swap_player_model
            .run_if(resource_exists::<PlayerModelRequest>)
            .in_set(Stage::World)
            .before(sync),
    )
    .add_systems(
        Update,
        restart_test_area
            .run_if(resource_exists::<TestAreaRequest>)
            .in_set(Stage::World)
            .before(sync),
    )
    .add_systems(
        Update,
        restart_into_story
            .run_if(resource_exists::<story::StoryTestRequest>)
            .in_set(Stage::World)
            .before(sync),
    )
    .init_resource::<main_menu::MainMenuState>()
    .add_systems(Startup, main_menu::setup)
    .add_systems(Update, main_menu::update.in_set(Stage::Hud))
    .add_systems(
        Update,
        handle_open_picker
            .run_if(resource_exists::<main_menu::OpenPickerRequest>)
            .in_set(Stage::Input),
    )
    .add_systems(
        Update,
        (hud, cursor).chain().in_set(Stage::Hud).after(HudSet),
    )
    .add_systems(
        Update,
        animate_materials.in_set(Stage::Animation).after(fly_bolts),
    )
    .add_systems(
        FixedUpdate,
        step.run_if(not(resource_exists::<AreaLoad>))
            .run_if(not(resource_exists::<Picking>)),
    );
    #[cfg(feature = "flash_hud")]
    app.add_plugins(flash::FlashHudPlugin)
        .configure_sets(Update, flash::FlashSet.in_set(Stage::Hud).after(hud));
    #[cfg(unix)]
    if let Some(socket_path) = control::socket_path_from_env() {
        app.add_plugins(control::ControlPlugin { socket_path });
    }
    // `OPENHERO_RENDER_STATS=1`: Bevy's per-pass render timings (CPU and
    // GPU) and a count of what the frame draws, every five seconds, to see
    // where frame time goes and how well props batch.
    if std::env::var("OPENHERO_RENDER_STATS").is_ok_and(|v| v == "1") {
        app.add_plugins((
            bevy::render::diagnostic::RenderDiagnosticsPlugin,
            bevy::diagnostic::FrameTimeDiagnosticsPlugin::default(),
            bevy::diagnostic::LogDiagnosticsPlugin {
                wait_duration: std::time::Duration::from_secs(5),
                ..default()
            },
        ))
        .add_systems(Last, log_draw_stats);
    }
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
        .add_systems(
            Update,
            scripted
                .in_set(Stage::Input)
                .after(creator::update)
                .before(interact),
        )
        .add_systems(Update, shot_camera.in_set(Stage::World).after(occlude))
        .add_systems(Update, shot_talk.in_set(Stage::Audio).before(speak));
    }
    if std::env::args().any(|a| a == "--demo")
        || std::env::var("OPENHERO_DEMO").is_ok_and(|v| v == "1")
    {
        app.init_resource::<Demo>().add_systems(
            Update,
            demo.in_set(Stage::Input).after(picker).before(read_input),
        );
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

/// Fills every setting that neither the environment nor a preset gave from
/// `data/defaults.txt` beside the program. A missing file is not an error:
/// the program then runs with its built-in choices.
fn apply_defaults() {
    let path = swtor_world::preset::beside_program(std::path::PathBuf::from("data/defaults.txt"));
    if !path.exists() {
        eprintln!(
            "defaults: {} is missing; using the built-in choices",
            path.display()
        );
        return;
    }
    match swtor_world::preset::Preset::read(&path) {
        Ok(defaults) => {
            let filled = defaults.fill_environment();
            eprintln!(
                "defaults: {} ({} setting(s) filled)",
                path.display(),
                filled.len()
            );
        }
        Err(error) => eprintln!("defaults: {error}"),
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

/// The record or weapon preset key the player carries for each loadout.
/// Prefixed keys (`dual:...`, `staff:red`, `staff:blue`, `cannon`, `sniper`)
/// are resolved in `viewer_bodies` so every class and subclass equips its
/// matching single, dual, double-bladed, cannon, or sniper weapon setup.
fn weapon_record(class: swtor_world::arsenal::ClassKit) -> &'static str {
    use swtor_world::arsenal::Weapon;
    match class.weapon {
        Weapon::Lightsaber if class.imperial() => FOE_LOOKS_MELEE[0],
        Weapon::Lightsaber => FOE_LOOKS_MELEE[1],
        Weapon::DualLightsabers if class.imperial() => {
            "dual:npc.location.flashpoint.republic.revan.enemy.prison_sith_warrior"
        }
        Weapon::DualLightsabers => {
            "dual:npc.location.flashpoint.imperial.revan.enemy.foundry_jedi_knight"
        }
        Weapon::DoubleBladedLightsaber if class.imperial() => "staff:red",
        Weapon::DoubleBladedLightsaber => "staff:blue",
        Weapon::BlasterRifle => FOE_LOOKS_RANGED[0],
        Weapon::AssaultCannon => "cannon",
        Weapon::SniperRifle => "sniper",
        Weapon::BlasterPistol => PISTOL_LOOK,
        Weapon::DualBlasterPistols => {
            "dual:npc.location.flashpoint.raid.hutt_palace.enemy.difficulty_1.boss_bounty_hunter_1"
        }
    }
}

/// A record that carries a blaster pistol, for the Bounty Hunter.
const PISTOL_LOOK: &str =
    "npc.location.flashpoint.raid.hutt_palace.enemy.difficulty_1.boss_bounty_hunter_1";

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

/// How many practice foes stand together and pull as one encounter group,
/// as SWTOR's enemies come in small groups. This is our choice.
const FOE_GROUP_SIZE: usize = 2;
/// How far apart the practice foes' groups stand, in metres, when the floor
/// has room. A gap this wide lets the player pull one group at a time.
const FOE_GROUP_GAP: f32 = 15.0;

/// Picks a spot for each of `count` foes from `spots`, in groups of
/// [`FOE_GROUP_SIZE`]. A group's first foe stands at least `gap` metres
/// from every other group's first foe, and the rest of the group stand
/// within 6 metres of it. Every foe stands at least 2.5 metres from the
/// centre and from every other foe. When the floor has no room for the gap,
/// the gap shrinks, down to 2.5 metres, which is one tight cluster.
fn group_spots(spots: &[Vec3], centre: Vec3, count: usize, gap: f32) -> Vec<Vec3> {
    let free = |at: Vec3, taken: &[Vec3]| {
        at.distance(centre) >= 2.5 && taken.iter().all(|s| s.distance(at) >= 2.5)
    };
    let mut gap = gap;
    loop {
        let mut taken: Vec<Vec3> = vec![];
        let mut leaders: Vec<Vec3> = vec![];
        while taken.len() < count {
            let Some(&leader) = spots
                .iter()
                .find(|&&at| free(at, &taken) && leaders.iter().all(|l| l.distance(at) >= gap))
            else {
                break;
            };
            leaders.push(leader);
            taken.push(leader);
            for _ in 1..FOE_GROUP_SIZE {
                if taken.len() == count {
                    break;
                }
                if let Some(&near) = spots
                    .iter()
                    .find(|&&at| free(at, &taken) && at.distance(leader) <= 6.0)
                {
                    taken.push(near);
                }
            }
        }
        if taken.len() == count || gap <= 2.5 {
            return taken;
        }
        gap = (gap * 0.75).max(2.5);
    }
}

/// Moves the fight's hostile units to floor near `centre`, each on its own
/// capsule, and makes that spot the place they return to. The foes stand
/// in groups of [`FOE_GROUP_SIZE`] (see [`group_spots`]), and each group is
/// an encounter group, so its members pull together. Returns the ids placed.
/// A unit with no free spot leaves the fight.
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
    let floor: Vec<Vec3> = walkable_spots(walk, centre)
        .into_iter()
        .map(|(at, _)| at)
        .collect();
    let spots = group_spots(&floor, centre, hostile.len(), FOE_GROUP_GAP);
    // A foe with no spot would fight from inside a wall, out of sight, so
    // it leaves the fight instead.
    let unplaced: Vec<EntityId> = hostile.iter().skip(spots.len()).copied().collect();
    game.world.units.retain(|u| !unplaced.contains(&u.id));
    let mut placed = vec![];
    for (i, (id, at)) in hostile.into_iter().zip(spots).enumerate() {
        let sim = viewer::from_bevy(at).map(|x| x.round() as i32);
        if let Some(u) = game.world.units.iter_mut().find(|u| u.id == id) {
            u.position = sim;
            if let Some(brain) = u.brain.as_mut() {
                brain.home = sim;
                brain.aggro_group = Some((i / FOE_GROUP_SIZE) as u32 + 1);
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
    if std::env::var("OPENHERO_DRIVER_LOG").is_ok() {
        for u in game.world.units.iter().filter(|u| u.hostile) {
            if let Some(b) = &u.brain {
                println!(
                    "foe #{} at {:?} group {:?} pull radius {} cm",
                    u.id.0, u.position, b.aggro_group, b.aggro
                );
            }
        }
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

pub(crate) fn save_profiles(g: &mut Game) {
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
    save_gameplay(g);
    save_hud_scale(g.menu.hud_scale);
}

fn hud_scale_path() -> Option<std::path::PathBuf> {
    Some(input::settings_dir()?.join("hud_scale.txt"))
}

fn load_hud_scale() -> f32 {
    if let Ok(v) = std::env::var("OPENHERO_HUD_SCALE")
        && let Ok(s) = v.trim().parse::<f32>()
    {
        return s.clamp(0.5, 1.5);
    }
    hud_scale_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| s.trim().parse::<f32>().ok())
        .map(|s| s.clamp(0.5, 1.5))
        .unwrap_or(0.0)
}

pub(crate) fn save_hud_scale(scale: f32) {
    let Some(path) = hud_scale_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let val = if scale <= 0.0 { 1.0 } else { scale.clamp(0.5, 1.5) };
    let _ = std::fs::write(path, format!("{val:.4}\n"));
}

fn gameplay_path() -> Option<std::path::PathBuf> {
    Some(input::settings_dir()?.join("gameplay.txt"))
}

/// The saved class loadout and cloth physics setting, or the defaults.
/// `OPENHERO_CLOTH_PHYSICS=0` turns cloth physics off for one run, and
/// `OPENHERO_LOADOUT=trooper` picks the loadout for one run.
fn load_gameplay() -> input::options::Gameplay {
    let mut gameplay = gameplay_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map_or_else(input::options::Gameplay::default, |s| {
            input::options::Gameplay::from_text(&s)
        });
    if let Ok(v) = std::env::var("OPENHERO_CLOTH_PHYSICS") {
        gameplay.cloth_physics = v != "0" && !v.eq_ignore_ascii_case("false");
    }
    if let Ok(v) = std::env::var("OPENHERO_GOD_MODE") {
        gameplay.god_mode = v == "1" || v.eq_ignore_ascii_case("true");
    }
    if let Ok(v) = std::env::var("OPENHERO_AUTOPLAY") {
        gameplay.autoplay = v == "1" || v.eq_ignore_ascii_case("true");
    }
    if let Ok(v) = std::env::var("OPENHERO_LOADOUT")
        && let Some(i) = input::options::LOADOUTS.iter().position(|(k, _)| *k == v)
    {
        gameplay.loadout = i;
    }
    // A discipline key picks the advanced class too, such as `watchman`
    // for the Sentinel.
    if let Ok(v) = std::env::var("OPENHERO_DISCIPLINE")
        && let Some(i) = input::options::DISCIPLINES[gameplay.loadout]
            .iter()
            .position(|d| d.key == v)
    {
        gameplay.discipline = i;
    }
    gameplay
}

fn save_gameplay(g: &mut Game) {
    let Some(path) = gameplay_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&path, g.menu.gameplay.to_text()) {
        g.log
            .push(format!("play settings not saved: {}: {e}", path.display()));
    }
}

/// Switches between SWTOR's own combat and the opt-in action style: the
/// sim's rules, the camera and the controls together.
pub(crate) fn set_style(g: &mut Game, action: bool, persist: bool) {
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
    // Where the way back puts the player after a defeat, until an area
    // names its own entrance.
    let return_to = world
        .units
        .iter()
        .find(|u| u.id == PLAYER)
        .map_or([0, 0, 0], |u| u.position);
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
        walking: false,
        steer_keys: Default::default(),
        picked_npc: None,
        sound_cues: vec![],
        steered: false,
        turn_rate: 0.0,
        log,
        caption: String::new(),
        talk: None,
        respawn: vec![],
        defeat: None,
        return_to,
        orbit: false,
        mouse_steer: false,
        mouse_run: false,
        zoom_target: Rig::default().distance,
        body_yaw: 0.0,
        npcs: vec![],
        foe_names: std::collections::HashMap::new(),
        foe_records: std::collections::HashMap::new(),
        foe_levels: std::collections::HashMap::new(),
        player_weapons: None,
        bar: DEMO_SLOTS.iter().map(|n| ability(n)).collect(),
        bar_keys: Vec::new(),
        hud_pointer: false,
        hud_clicks: Vec::new(),
        basic: ability(BASIC_ATTACK),
        interact: false,
        creating: false,
        flash_hud: false,
        flash_prefs_open: false,
        menu: Menu {
            action_style: action,
            subtitle: load_subtitles(),
            gameplay: load_gameplay(),
            hud_scale: load_hud_scale(),
            ..Menu::default()
        },
    }
}

/// The on-screen names of the abilities the armory read, by id, so the log
/// and the bar can name a real ability.
static ABILITY_NAMES: std::sync::Mutex<Option<std::collections::HashMap<AbilityId, String>>> =
    std::sync::Mutex::new(None);

/// The game's own English name for each ability read, filled once by
/// [`arm`]. A name missing here falls back to the record name, tidied.
static GAME_NAMES: std::sync::Mutex<Option<std::collections::HashMap<AbilityId, String>>> =
    std::sync::Mutex::new(None);
/// Incremented whenever `GAME_NAMES`, `GAME_DESCRIPTIONS`, `ABILITY_ICONS`, or
/// `GAME_DESC_TOKENS` is updated so `flash_feed`'s bar cache invalidates cleanly
/// once background ability loading finishes.
static ABILITY_META_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The game's own English tooltip description for each ability read, filled
/// once by [`arm`] from `str.abl` variant 1.
static GAME_DESCRIPTIONS: std::sync::Mutex<Option<std::collections::HashMap<AbilityId, String>>> =
    std::sync::Mutex::new(None);

/// Each read ability's icon, a file name in `/resources/gfx/icons/`, filled
/// by [`add_kit`] for the SWTOR HUD's bar.
static ABILITY_ICONS: std::sync::Mutex<Option<std::collections::HashMap<AbilityId, String>>> =
    std::sync::Mutex::new(None);

/// Parsed `ablDescriptionTokens` per ability, filled by [`add_kit`].
static GAME_DESC_TOKENS: std::sync::Mutex<
    Option<std::collections::HashMap<AbilityId, Vec<swtor_world::abilities::DescriptionToken>>>,
> = std::sync::Mutex::new(None);

fn desc_tokens_of(id: AbilityId) -> Vec<swtor_world::abilities::DescriptionToken> {
    GAME_DESC_TOKENS
        .lock()
        .ok()
        .and_then(|map| map.as_ref().and_then(|m| m.get(&id).cloned()))
        .unwrap_or_default()
}

fn icon_of(id: AbilityId) -> Option<String> {
    ABILITY_ICONS
        .lock()
        .ok()
        .and_then(|icons| icons.as_ref().and_then(|i| i.get(&id).cloned()))
}

fn game_name(id: AbilityId) -> Option<String> {
    GAME_NAMES
        .lock()
        .ok()
        .and_then(|names| names.as_ref().and_then(|n| n.get(&id).cloned()))
}

fn game_description(id: AbilityId) -> String {
    GAME_DESCRIPTIONS
        .lock()
        .ok()
        .and_then(|descs| descs.as_ref().and_then(|d| d.get(&id).cloned()))
        .unwrap_or_default()
}

fn remember_name(id: AbilityId, label: String) {
    if let Ok(mut names) = ABILITY_NAMES.lock() {
        names.get_or_insert_with(Default::default).insert(id, label);
    }
}

fn name_of(a: AbilityId) -> String {
    if let Some(name) = ABILITY_NAMES
        .lock()
        .ok()
        .and_then(|names| names.as_ref().and_then(|n| n.get(&a).cloned()))
    {
        return name;
    }
    DEMO_SLOTS
        .iter()
        .chain(&[BASIC_ATTACK, FOE_SLASH, FOE_HEAVY, FOE_BOLT, FOE_ZAP])
        .find(|n| ability(n) == a)
        .map_or_else(|| format!("{:x}", a.0), |n| n.to_string())
}

/// Asks for the player's weapon and ability bar to be rebuilt for the
/// loadout the options screen chose.
#[derive(Resource)]
pub(crate) struct LoadoutRequest;

/// Asks for the player's body model to be swapped to `g.menu.player`.
#[derive(Resource)]
pub(crate) struct PlayerModelRequest;

/// Asks for the viewer to restart in the Bounty Hunter ship test area.
#[derive(Resource)]
pub(crate) struct TestAreaRequest;

/// Active install language for localized ability names and descriptions
/// (`OPENHERO_LANG`, defaulting to `"en-us"`).
fn active_lang() -> String {
    std::env::var("OPENHERO_LANG")
        .ok()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "en-us".to_string())
}

/// The abilities read from the install for this fight: the player's kit for
/// each class and discipline, keyed by the class's settings name and the
/// discipline's, and the kit, rank and pull radius of each record the
/// practice foes fight as.
#[derive(Resource)]
struct Armory {
    /// The player's kits, built the first time a loadout asks for one.
    /// Reading every class and discipline took 1.8 s of the launch, and a
    /// player only ever has one bar.
    player: std::sync::Mutex<
        std::collections::HashMap<
            (&'static str, String),
            std::sync::Arc<swtor_world::arsenal::Kit>,
        >,
    >,
    foes: std::collections::HashMap<String, (swtor_world::arsenal::NpcFight, i32)>,
    practice: swtor_world::arsenal::Practice,
    /// What an enemy placed later needs for its kit and clips.
    tables: swtor_world::combat::Tables,
    keys: swtor_world::combat::Keys,
    actions: Option<fmt_swtor::aam::ActionTable>,
    /// The catalog with the ability names indexed, which the generic NPC
    /// attacks are looked up by.
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
}

impl Armory {
    /// The player's kit for a class and discipline, read the first time one is
    /// asked for: its abilities, the string table's names for them, and the
    /// clips their own effect scripts name. `None` when it was built before.
    fn player_kit(
        &self,
        install: &tor_vfs::Install,
        class: swtor_world::arsenal::ClassKit,
        discipline: &str,
    ) -> Option<std::sync::Arc<swtor_world::arsenal::Kit>> {
        let key = (class.class, discipline.to_string());
        if let Ok(kits) = self.player.lock()
            && let Some(kit) = kits.get(&key)
        {
            return Some(kit.clone());
        }
        let source = swtor_world::catalog::InstallSource {
            catalog: &self.catalog,
            install,
        };
        let kit = std::sync::Arc::new(swtor_world::arsenal::player_kit(
            &source,
            &self.tables,
            &self.keys,
            class,
            Some(discipline),
            &self.practice,
        ));
        let refs: Vec<_> = kit.name_refs.to_vec();
        let lang = active_lang();
        if let Ok(mut names) = GAME_NAMES.lock() {
            names
                .get_or_insert_with(Default::default)
                .extend(swtor_world::abilities::localized_names(install, &lang, &refs));
        }
        if let Ok(mut descs) = GAME_DESCRIPTIONS.lock() {
            descs
                .get_or_insert_with(Default::default)
                .extend(swtor_world::abilities::localized_descriptions(install, &lang, &refs));
        }
        ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
        if let Some(table) = &self.actions {
            register_kit_clips(
                install,
                &self.catalog,
                &source,
                table,
                &kit,
                weapon_of(class),
            );
        }
        if let Ok(mut kits) = self.player.lock() {
            kits.insert(key, kit.clone());
        }
        Some(kit)
    }
}

/// The action table's weapon value for a class's kit (`Saber`, `DualSaber`,
/// `Polearm`, `Rifle`, `BFG`, `Pistol`, `DualPistol`).
fn weapon_of(class: swtor_world::arsenal::ClassKit) -> &'static str {
    use swtor_world::arsenal::Weapon;
    match class.weapon {
        Weapon::Lightsaber => "Saber",
        Weapon::DualLightsabers => "DualSaber",
        Weapon::DoubleBladedLightsaber => "Polearm",
        Weapon::BlasterRifle | Weapon::SniperRifle => "Rifle",
        Weapon::AssaultCannon => "BFG",
        Weapon::BlasterPistol => "Pistol",
        Weapon::DualBlasterPistols => "DualPistol",
    }
}

/// Registers each of a kit's abilities' own clips, and a channel's length, for
/// the body driver. Answers how many named a clip.
fn register_kit_clips(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    table: &fmt_swtor::aam::ActionTable,
    kit: &swtor_world::arsenal::Kit,
    weapon: &str,
) -> usize {
    let mut named = 0;
    for (def, name) in &kit.abilities {
        let (clips, fx_use, fx_hit) =
            ability_clips_and_fx(install, catalog, source, table, name, weapon);
        if !clips.is_empty() {
            named += 1;
        }
        if std::env::var("OPENHERO_DRIVER_LOG").is_ok() {
            let names: Vec<&str> = clips.iter().map(|(n, _)| n.as_str()).collect();
            println!("ability clips {name} ({weapon}): {}", names.join(", "));
        }
        viewer_bodies::driven::set_ability_clips(def.id, clips);
        let fx_total = fx_use.len() + fx_hit.len();
        if fx_total > 0 && std::env::var("OPENHERO_FX_LOG").is_ok() {
            println!("ability fx {name}: {} use, {} hit", fx_use.len(), fx_hit.len());
        }
        viewer_bodies::fx::set_ability_fx(def.id, false, fx_use);
        viewer_bodies::fx::set_ability_fx(def.id, true, fx_hit);
        match def.activation {
            Some(swtor_prep::combat::Activation::Channel { interval, ticks }) => {
                let dur = (interval as f32 * ticks.max(1) as f32) / 1000.0;
                let int_s = (interval as f32) / 1000.0;
                viewer_bodies::driven::set_ability_channel(def.id, dur);
                viewer_bodies::fx::set_ability_channel(def.id, dur, int_s);
            }
            Some(swtor_prep::combat::Activation::Cast { ms }) if ms > 0 => {
                viewer_bodies::fx::set_ability_cast(def.id, ms as f32 / 1000.0);
            }
            _ => {
                let aura_ms = def
                    .guard
                    .map(|g| g.ms)
                    .or_else(|| def.debuff.map(|(_, ms)| ms))
                    .or_else(|| def.slow.map(|(_, ms)| ms))
                    .unwrap_or(def.stun);
                if aura_ms > 0 {
                    viewer_bodies::fx::set_ability_buff_duration(def.id, aura_ms as f32 / 1000.0);
                }
            }
        }
    }
    named
}

/// A file from `data/combat`, found in the working folder or beside the
/// program.
fn combat_setting(name: &str) -> Option<String> {
    let path = swtor_world::preset::beside_program(std::path::PathBuf::from(format!(
        "data/combat/{name}"
    )));
    std::fs::read_to_string(path).ok()
}

#[derive(Resource, Clone)]
struct ParsedAreaCache(std::sync::Arc<swtor_world::areas::ParsedArea>);

/// Named times inside one loading step, printed as one `perf:` line at its
/// end. A step whose total is surprising then says which phase grew, instead
/// of leaving it inside the total.
struct Marks {
    started: std::time::Instant,
    last: std::time::Instant,
    parts: Vec<(&'static str, f64)>,
}

impl Marks {
    fn new() -> Self {
        let now = std::time::Instant::now();
        Self {
            started: now,
            last: now,
            parts: Vec::new(),
        }
    }

    /// Records the time since the previous mark under this name.
    fn mark(&mut self, name: &'static str) {
        let now = std::time::Instant::now();
        self.parts
            .push((name, now.duration_since(self.last).as_secs_f64() * 1000.0));
        self.last = now;
    }

    fn line(&self, what: &str) -> String {
        let parts: Vec<String> = self
            .parts
            .iter()
            .map(|(name, ms)| format!("{name} {ms:.0} ms"))
            .collect();
        format!(
            "perf: {what} took {:.0} ms in all ({})",
            self.started.elapsed().as_secs_f64() * 1000.0,
            parts.join(", ")
        )
    }
}

fn open_or_shared_install(
    commands: &mut Commands,
    shared: Option<&viewer::SharedInstall>,
) -> Option<std::sync::Arc<tor_vfs::Install>> {
    if let Some(shared) = shared {
        return Some(shared.0.clone());
    }
    let started = std::time::Instant::now();
    let root = tor_vfs::Install::find()?;
    let install = std::sync::Arc::new(tor_vfs::Install::open(&root).ok()?);
    info!(
        "perf: Install::open took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    commands.insert_resource(viewer::SharedInstall(install.clone()));
    Some(install)
}

/// Logs how long each step of an area's start-up took (marks 0..5 between
/// `load_animations`, `load_area_play` + `arm`, `prepare_missions`, `setup`
/// and `show_model`).
fn perf_mark<const N: usize>(mut last: Local<Option<std::time::Instant>>, mut since: bevy::ecs::system::ResMut<StartupClock>) {
    let _ = &mut last;
    let now = std::time::Instant::now();
    if N > 0 && let Some(t) = since.0 {
        let step = ["", "load_animations", "load_area_play + arm", "prepare_missions", "setup", "show_model"][N];
        info!("perf: start-up step {step} took {:.0} ms", (now - t).as_secs_f64() * 1000.0);
    }
    since.0 = Some(now);
}

/// When the last start-up step ended (`perf_mark`).
#[derive(Resource, Default)]
struct StartupClock(Option<std::time::Instant>);

/// The record catalog being built on a worker (`start_catalog_build`). While
/// it is present, an area's start-up waits for it with the loading screen
/// drawing, instead of building it again on the main thread.
#[derive(Resource)]
struct CatalogBuild(bevy::tasks::Task<std::sync::Arc<swtor_world::catalog::PrototypeCatalog>>);

fn start_catalog_build(commands: &mut Commands, install: std::sync::Arc<tor_vfs::Install>) {
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let catalog = std::sync::Arc::new(swtor_world::catalog::PrototypeCatalog::with_abilities(&install));
        info!(
            "perf: PrototypeCatalog::with_abilities took {:.1} ms (on a worker)",
            started.elapsed().as_secs_f64() * 1000.0
        );
        catalog
    });
    commands.insert_resource(CatalogBuild(task));
}

/// The run's clips being read on a worker (`viewer_bodies::prepare_clips`).
#[derive(Resource)]
struct ClipsBuild(
    bevy::tasks::Task<Option<(Result<viewer_bodies::PreparedClips, String>, Vec<String>)>>,
);

/// Hands the clips to `load_animations` once their worker is done.
fn finish_clips_build(mut commands: Commands, build: Option<ResMut<ClipsBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(answer) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(viewer_bodies::PreparedAnimations(answer));
        commands.remove_resource::<ClipsBuild>();
    }
}

/// Ability sounds read on a worker: the banks, each ability's sound sets,
/// and every sound file's Ogg bytes (or `None` where it could not be read).
struct SoundsRead {
    banks: swtor_world::sfx::SoundBanks,
    abilities: Vec<(
        play::AbilityId,
        Vec<Vec<swtor_world::sfx::SoundRef>>,
        Vec<Vec<swtor_world::sfx::SoundRef>>,
    )>,
    files: Vec<(swtor_world::sfx::SoundRef, Option<Vec<u8>>)>,
    started: std::time::Instant,
}

#[derive(Resource)]
struct SoundsBuild(bevy::tasks::Task<Result<SoundsRead, String>>);

/// The abilities whose sounds are read once the area is up.
#[derive(Resource)]
struct PendingSounds {
    install: std::sync::Arc<tor_vfs::Install>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    wanted: Vec<(play::AbilityId, String)>,
}

/// Starts the sound worker when no area is loading.
fn start_pending_sounds(
    mut commands: Commands,
    pending: Option<Res<PendingSounds>>,
    loading: (Option<Res<AreaLoad>>, Option<Res<PendingAreaBuild>>, Option<Res<RevealArea>>),
) {
    let Some(pending) = pending else { return };
    if loading.0.is_some() || loading.1.is_some() || loading.2.is_some() {
        return;
    }
    start_sounds_build(&mut commands, pending.install.clone(), pending.catalog.clone(), pending.wanted.clone());
    commands.remove_resource::<PendingSounds>();
}

fn start_sounds_build(
    commands: &mut Commands,
    install: std::sync::Arc<tor_vfs::Install>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    wanted: Vec<(play::AbilityId, String)>,
) {
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let banks = swtor_world::sfx::SoundBanks::load(&install.root)?;
        let source = swtor_world::catalog::InstallSource { catalog: &catalog, install: &install };
        let mut abilities = Vec::new();
        let mut seen_ability = std::collections::HashSet::new();
        let mut seen_file = std::collections::HashSet::new();
        let mut files = Vec::new();
        for (id, name) in wanted {
            if !seen_ability.insert(id) {
                continue;
            }
            let (used, hit) = ability_sounds(&install, &catalog, &source, &name, &banks);
            for s in used.iter().chain(hit.iter()).flatten() {
                if seen_file.insert(*s) {
                    files.push((*s, banks.ogg(&install, *s).ok()));
                }
            }
            abilities.push((id, used, hit));
        }
        Ok(SoundsRead { banks, abilities, files, started })
    });
    commands.insert_resource(SoundsBuild(task));
}

/// Turns the worker's sound files into audio sources and gives each ability
/// its sounds, once the worker is done.
fn finish_sounds_build(
    mut commands: Commands,
    build: Option<ResMut<SoundsBuild>>,
    mut sounds: ResMut<viewer_music::sfx::AbilitySounds>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut game: ResMut<Game>,
) {
    let _slow = SlowSystem::new("finish_sounds_build");
    let Some(mut build) = build else { return };
    let Some(answer) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) else { return };
    commands.remove_resource::<SoundsBuild>();
    let read = match answer {
        Ok(read) => read,
        Err(error) => return game.log.push(format!("sounds: {error}")),
    };
    for (s, ogg) in read.files {
        if sounds.files.contains_key(&s) {
            continue;
        }
        let handle = match ogg {
            Some(ogg) => Some(audio.add(AudioSource { bytes: ogg.into() })),
            None => {
                sounds.failed += 1;
                None
            }
        };
        sounds.files.insert(s, handle);
    }
    for (id, used, hit) in read.abilities {
        if sounds.by_ability.contains_key(&id) {
            continue;
        }
        let to_handles = |sets: Vec<Vec<swtor_world::sfx::SoundRef>>| {
            sets.into_iter()
                .map(|set| set.into_iter().filter_map(|s| sounds.files.get(&s).cloned().flatten()).collect::<Vec<_>>())
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
        };
        let entry = (to_handles(used), to_handles(hit));
        sounds.by_ability.insert(id, entry);
    }
    let voiced = sounds.by_ability.values().filter(|(u, h)| !u.is_empty() || !h.is_empty()).count();
    let line = format!(
        "sounds: {voiced} abilities have sounds, {} sound files read in {:.1} s on a worker{}",
        sounds.files.values().filter(|h| h.is_some()).count(),
        read.started.elapsed().as_secs_f32(),
        if sounds.failed > 0 { format!(", {} could not be read", sounds.failed) } else { String::new() }
    );
    println!("{line}");
    game.log.push(line);
    commands.insert_resource(viewer_music::sfx::SfxBanks(std::sync::Arc::new(read.banks)));
}

/// Each of an area's spawners' conversation (as `area_spawners_from` lists
/// them), looked up on a worker during the loading screen: the walk took
/// seconds of `show_area`'s frame.
#[derive(Resource)]
struct SpawnerWalk {
    area_id: String,
    conversations: Vec<Option<String>>,
}

#[derive(Resource)]
struct SpawnerWalkBuild(bevy::tasks::Task<SpawnerWalk>);

fn start_spawner_walk(
    mut commands: Commands,
    parsed: Option<Res<ParsedAreaCache>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    install: Option<Res<viewer::SharedInstall>>,
    area_play: Option<Res<AreaPlay>>,
) {
    let (Some(parsed), Some(catalog), Some(install)) = (parsed, catalog, install) else { return };
    let (parsed, catalog, install) = (parsed.0.clone(), catalog.0.clone(), install.0.clone());
    // The looks of the NPCs by the arrival point, and their materials,
    // read on a worker too (`LookPrefetch`).
    if let Some(arrival) = area_play
        .as_deref()
        .and_then(|play| play.area.arrival().and_then(|p| p.points.first()).map(|p| p.position))
        .filter(|_| std::env::var("OPENHERO_LOOKS").map_or(true, |v| v != "0"))
    {
        start_look_prefetch(
            &mut commands,
            parsed.clone(),
            catalog.clone(),
            install.clone(),
            Vec3::from(arrival) * viewer::model::GR2_TO_METRES,
        );
    }
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let spawners = swtor_world::spawners::area_spawners_from(&parsed).1;
        let conversations = spawners
            .iter()
            .map(|s| catalog.conversation_spec_for_spawner(&install, s).ok())
            .collect();
        info!(
            "perf: spawner walk ({} spawners) took {:.0} ms on a worker",
            spawners.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        SpawnerWalk { area_id: parsed.area_id.clone(), conversations }
    });
    commands.insert_resource(SpawnerWalkBuild(task));
}

/// NPC looks read and their materials decoded on a worker for the creature
/// spawners within the NPC stream radius (and 10 m more) of the arrival
/// point: a superset of the ones `show_area` dresses up front.
#[derive(Resource)]
struct LookPrefetch {
    area_id: String,
    looks: std::collections::HashMap<String, Result<viewer_bodies::AreaLook, String>>,
    libraries: Vec<(swtor_world::materials::Library, usize)>,
    jobs: usize,
}

#[derive(Resource)]
struct LookPrefetchBuild(bevy::tasks::Task<LookPrefetch>);

fn start_look_prefetch(
    commands: &mut Commands,
    parsed: std::sync::Arc<swtor_world::areas::ParsedArea>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    install: std::sync::Arc<tor_vfs::Install>,
    arrival: Vec3,
) {
    let radius = npc_stream_radius() + 10.0;
    let task = bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        let started = std::time::Instant::now();
        let spawners = swtor_world::spawners::area_spawners_from(&parsed).1;
        let near: Vec<&viewer::model::Spawner> = spawners
            .iter()
            .filter(|s| s.kind == viewer::model::SpawnerKind::Creature)
            .filter(|s| Vec3::from(s.position).distance_squared(arrival) <= radius * radius)
            .collect();
        let mut looks = std::collections::HashMap::new();
        for spawner in near {
            looks
                .entry(spawner.name.clone())
                .or_insert_with(|| viewer_bodies::read_area_look(&install, &catalog, spawner));
        }
        let jobs: Vec<_> = looks
            .values()
            .filter_map(|l| l.as_ref().ok())
            .flat_map(|look| look.material_jobs())
            .collect();
        let libraries = viewer_bodies::decode_look_materials(&install, &jobs);
        info!(
            "perf: {} NPC looks and {} materials read in {:.0} ms on a worker",
            looks.len(),
            jobs.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
        LookPrefetch { area_id: parsed.area_id.clone(), looks, libraries, jobs: jobs.len() }
    });
    commands.insert_resource(LookPrefetchBuild(task));
}

fn finish_look_prefetch(mut commands: Commands, build: Option<ResMut<LookPrefetchBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(done) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(done);
        commands.remove_resource::<LookPrefetchBuild>();
    }
}

fn finish_spawner_walk(mut commands: Commands, build: Option<ResMut<SpawnerWalkBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(walk) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(walk);
        commands.remove_resource::<SpawnerWalkBuild>();
    }
}

/// Hands the catalog to the run once its worker is done.
fn finish_catalog_build(mut commands: Commands, build: Option<ResMut<CatalogBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(catalog) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(viewer::SharedCatalog(catalog));
        commands.remove_resource::<CatalogBuild>();
    }
}

fn build_or_shared_catalog(
    commands: &mut Commands,
    shared: Option<&viewer::SharedCatalog>,
    install: &tor_vfs::Install,
) -> std::sync::Arc<swtor_world::catalog::PrototypeCatalog> {
    if let Some(shared) = shared {
        return shared.0.clone();
    }
    let started = std::time::Instant::now();
    let catalog = std::sync::Arc::new(swtor_world::catalog::PrototypeCatalog::with_abilities(
        install,
    ));
    info!(
        "perf: PrototypeCatalog::with_abilities took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    commands.insert_resource(viewer::SharedCatalog(catalog.clone()));
    catalog
}

/// Reads the fight's abilities from the install (on a worker, see
/// [`ArmBuild`]): both player class kits and
/// the practice foes' records, then arms the player with the chosen loadout
/// and each practice foe with its record's own abilities and health. With
/// no install, the stand-in abilities stay.
fn prepare_arm(
    install: std::sync::Arc<tor_vfs::Install>,
    catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    loadout: usize,
    discipline: String,
) -> ArmPrep {
    let started = std::time::Instant::now();
    let mut log: Vec<String> = Vec::new();
    let source = swtor_world::catalog::InstallSource {
        catalog: &catalog,
        install: &install,
    };
    let (tables, problems) = swtor_world::combat::Tables::read(&source);
    for problem in problems {
        log.push(format!("abilities: {problem}"));
    }
    match tables.shield.first() {
        Some(row) => {
            let tiers: Vec<String> = tables
                .shield
                .tiers
                .iter()
                .map(|(tier, row)| format!("{tier}: {:.0}%", row.melee_absorb * 100.0))
                .collect();
            log.push(format!(
                "shields: a hit is avoided {:.0}% of the time against melee and ranged and {:.0}% against tech and Force, and a shielded one absorbs {} of it (tier: share)",
                row.melee_chance * 100.0,
                row.tech_chance * 100.0,
                tiers.join(", ")
            ));
        }
        None => log.push("shields: the install's shield table was not read".into()),
    }
    match (tables.rating.at(100), tables.rating.max()) {
        (Some(hundred), Some(last)) => log.push(format!(
            "ratings: an item rating of 100 buys {:.0} in a stat, {:.0} in bonus damage and {:.0} in bonus healing, and the install's curve ends at {:.0}, {:.0} and {:.0}",
            hundred.stat, hundred.damage, hundred.healing, last.stat, last.damage, last.healing
        )),
        _ => log.push("ratings: the install's rating curves were not read".into()),
    }
    let keys = combat_setting("standard_keys.txt")
        .and_then(|text| swtor_world::combat::Keys::parse(&text).ok())
        .unwrap_or_default();
    let practice =
        match combat_setting("practice.txt").map(|t| swtor_world::arsenal::Practice::parse(&t)) {
            Some(Ok(practice)) => practice,
            Some(Err(error)) => {
                log.push(format!("data/combat/practice.txt: {error}"));
                swtor_world::arsenal::Practice::default()
            }
            None => swtor_world::arsenal::Practice::default(),
        };
    let mut marks = Marks::new();
    marks.mark("tables");
    // The loadout the player has now, and its class. Every other class's kit
    // is built if the options screen asks for one (`Armory::player_kit`),
    // because reading them all cost 1.8 s of the launch.
    let class = kit_of(
        input::options::LOADOUTS[loadout.min(input::options::LOADOUTS.len() - 1)].0,
        &discipline,
    );
    marks.mark("player kits");
    let mut foes = std::collections::HashMap::new();
    for record in FOE_LOOKS_MELEE.iter().chain(FOE_LOOKS_RANGED.iter()) {
        match catalog.fields_by_name(&install, record) {
            Ok(fields) => {
                let fight =
                    swtor_world::arsenal::npc_fight(&source, &tables, &keys, &fields, &practice);
                let aggro = fmt_swtor::gom::known::Npc::from_fields(&fields)
                    .aggro_package
                    .as_deref()
                    .and_then(fmt_swtor::gom::known::aggro_radius_metres)
                    .unwrap_or(fmt_swtor::gom::known::STANDARD_AGGRO_RADIUS_METRES);
                for problem in &fight.kit.problems {
                    log.push(format!("abilities: {record}: {problem}"));
                }
                log.push(format!(
                    "abilities: {record}: level {}, {} health",
                    fight.level,
                    fight.max_hp / 100
                ));
                foes.insert(record.to_string(), (fight, (aggro * 100.0) as i32));
            }
            Err(error) => log.push(format!("abilities: {record}: {error}")),
        }
    }
    marks.mark("foe kits");
    // The foes' abilities' names, from the game's string table. The player's
    // kit reads its own when it is built.
    let refs: Vec<_> = foes
        .values()
        .flat_map(|(fight, _)| fight.kit.name_refs.iter().cloned())
        .collect();
    let lang = active_lang();
    let named = swtor_world::abilities::localized_names(&install, &lang, &refs);
    if let Ok(mut names) = GAME_NAMES.lock() {
        names.get_or_insert_with(Default::default).extend(named);
    }
    let described = swtor_world::abilities::localized_descriptions(&install, &lang, &refs);
    if let Ok(mut descs) = GAME_DESCRIPTIONS.lock() {
        descs.get_or_insert_with(Default::default).extend(described);
    }
    ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
    marks.mark("names");
    // Each of the foes' abilities' own clips, from its effect scripts. The
    // player's kit registers its own when it is built.
    let mut action_table = None;
    match swtor_world::actions::table(&install, swtor_world::actions::HUMANOID_ACTIONS) {
        Ok(table) => {
            for (record, (fight, _)) in &foes {
                let weapon = if FOE_LOOKS_RANGED.contains(&record.as_str()) {
                    "Rifle"
                } else {
                    "Saber"
                };
                register_kit_clips(&install, &catalog, &source, &table, &fight.kit, weapon);
            }
            action_table = Some(table);
        }
        Err(error) => log.push(format!("abilities: no action table: {error}")),
    }
    marks.mark("clips");
    // Every enemy record, for the spawner's list.
    let enemies = spawner::EnemyList {
        records: spawner::enemy_records(&catalog),
    };
    let armory = Armory {
        player: std::sync::Mutex::new(std::collections::HashMap::new()),
        foes,
        practice,
        tables,
        keys,
        actions: action_table,
        catalog,
    };
    // The player's own kit, read now: the fight it is armed for starts before
    // any options screen is opened.
    let armed = armory.player_kit(&install, class, &discipline);
    marks.mark("player kit");
    // Each ability's sounds, from its effect scripts. Reading the sound files
    // of every class's kit cost 5 s of the launch, and only the kit in hand
    // and the foes can play one, so a loadout switch reads its sounds when it
    // arms them (`swap_loadout`).
    // The sound files are read and converted on a worker (`SoundsBuild`):
    // seconds of work the area does not wait for. They join the player's
    // abilities when ready.
    let mut wanted: Vec<(play::AbilityId, String)> = Vec::new();
    if let Some(kit) = &armed {
        wanted.extend(kit.abilities.iter().map(|(def, name)| (def.id, name.clone())));
    }
    for (fight, _) in armory.foes.values() {
        wanted.extend(fight.kit.abilities.iter().map(|(def, name)| (def.id, name.clone())));
    }
    // Started once the area is up (`start_pending_sounds`): run beside the
    // area's build, the reading competed with it for the disk and the cores
    // and slowed it by seconds.
    let sounds = PendingSounds {
        install: install.clone(),
        catalog: armory.catalog.clone(),
        wanted,
    };
    marks.mark("sounds");
    ArmPrep {
        armory,
        armed_count: armed.as_ref().map_or(0, |kit| kit.abilities.len()),
        enemies,
        sounds,
        log,
        marks: marks.line("arm"),
        started,
        install,
        loadout,
        discipline,
    }
}

/// What [`prepare_arm`] read, for [`arm`] to hand out.
struct ArmPrep {
    armory: Armory,
    armed_count: usize,
    enemies: spawner::EnemyList,
    sounds: PendingSounds,
    log: Vec<String>,
    marks: String,
    started: std::time::Instant,
    install: std::sync::Arc<tor_vfs::Install>,
    loadout: usize,
    discipline: String,
}

/// The fight's abilities being read on a worker while the loading screen is
/// up: done in [`arm`]'s frame, the reading froze the loading screen for
/// about a second (Korriban: 1.0 s, of it 0.6 s the player's kit).
#[derive(Resource)]
struct ArmBuild(bevy::tasks::Task<ArmPrep>);

/// [`ArmBuild`]'s answer, waiting for [`arm`].
#[derive(Resource)]
struct ArmReady(std::sync::Mutex<Option<ArmPrep>>);

/// Starts [`ArmBuild`] once an area is loading and the catalog is ready.
fn start_arm_build(
    mut commands: Commands,
    load: Option<Res<AreaLoad>>,
    build: Option<Res<ArmBuild>>,
    ready: Option<Res<ArmReady>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    game: Res<Game>,
) {
    if load.is_none() || build.is_some() || ready.is_some() {
        return;
    }
    let (Some(install), Some(catalog)) = (shared_install, shared_catalog) else {
        return;
    };
    let (install, catalog) = (install.0.clone(), catalog.0.clone());
    let loadout = game.menu.gameplay.loadout;
    let discipline = game.menu.gameplay.discipline_key().to_string();
    commands.insert_resource(ArmBuild(bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
        prepare_arm(install, catalog, loadout, discipline)
    })));
}

/// Hands [`ArmBuild`]'s answer to [`arm`].
fn finish_arm_build(mut commands: Commands, build: Option<ResMut<ArmBuild>>) {
    let Some(mut build) = build else { return };
    if let Some(prep) = bevy::tasks::block_on(bevy::tasks::poll_once(&mut build.0)) {
        commands.insert_resource(ArmReady(std::sync::Mutex::new(Some(prep))));
        commands.remove_resource::<ArmBuild>();
    }
}

/// Arms the player with the chosen loadout and each practice foe with its
/// record's own abilities and health, from [`ArmReady`] when the worker read
/// them, else reading them here. With no install, the stand-in abilities
/// stay.
fn arm(
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    ready: Option<Res<ArmReady>>,
    mut game: ResMut<Game>,
) {
    let ready = ready.and_then(|r| r.0.lock().ok().and_then(|mut p| p.take()));
    commands.remove_resource::<ArmReady>();
    let prep = match ready {
        Some(prep) => prep,
        None => {
            let Some(install) = open_or_shared_install(&mut commands, shared_install.as_deref()) else {
                game.log
                    .push("abilities: no game install, so the stand-in abilities stay".into());
                return;
            };
            let catalog = build_or_shared_catalog(&mut commands, shared_catalog.as_deref(), &install);
            let loadout = game.menu.gameplay.loadout;
            let discipline = game.menu.gameplay.discipline_key().to_string();
            prepare_arm(install, catalog, loadout, discipline)
        }
    };
    let ArmPrep {
        armory,
        armed_count,
        enemies,
        sounds,
        log,
        marks,
        started,
        install,
        loadout,
        discipline,
    } = prep;
    game.log.extend(log);
    commands.insert_resource(enemies);
    commands.insert_resource(sounds);
    arm_player(&mut game, &armory, &install, loadout, &discipline);
    arm_foes(&mut game, &armory);
    let line = format!(
        "abilities: {armed_count} player abilities and {} foe kits read in {:.1} s",
        armory.foes.len(),
        started.elapsed().as_secs_f32()
    );
    println!("{line}");
    game.log.push(line);
    info!("{marks}");
    commands.insert_resource(armory);
}

/// The clips an ability's effect scripts ask its caster to play: for each
/// action the caster plays on its whole body, the clip the action table
/// gives it, then the action's own name (see
/// `viewer_bodies::driven::set_ability_clips`). `weapon` is the action
/// table's weapon value (`Saber`, `Rifle`).
/// Finds the seconds into a caster animation clip when `trigger_id` fires,
/// using the humanoid `anim_library.mph` event track and `.jba` clip length.
fn clip_trigger_times(
    install: &tor_vfs::Install,
    clip_candidates: &[String],
    trigger_id: u32,
) -> Vec<f32> {
    let folder = swtor_world::clips::body_folder(install, "bmn")
        .unwrap_or_else(|| "/resources/anim/humanoid/bmnnew".to_string());
    let Some(lib) = swtor_world::clips::library(install, &folder) else {
        return Vec::new();
    };
    for clip_name in clip_candidates {
        let Some(events) = lib.events_for(clip_name) else {
            continue;
        };
        let fracs: Vec<f32> = events
            .iter()
            .filter(|ev| ev.id == trigger_id)
            .map(|ev| ev.start.clamp(0.0, 1.0))
            .collect();
        if fracs.is_empty() {
            continue;
        }
        let jba_path = format!("{folder}/{}.jba", clip_name.trim_end_matches(".jba"));
        let length = install
            .read(&jba_path)
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::jba::read(&bytes).ok())
            .map(|c| c.length)
            .unwrap_or(1.0);
        return fracs.into_iter().map(|f| f * length).collect();
    }
    Vec::new()
}

fn clip_length(install: &tor_vfs::Install, clip_candidates: &[String]) -> Option<f32> {
    let folder = swtor_world::clips::body_folder(install, "bmn")
        .unwrap_or_else(|| "/resources/anim/humanoid/bmnnew".to_string());
    for clip_name in clip_candidates {
        let jba_path = format!("{folder}/{}.jba", clip_name.trim_end_matches(".jba"));
        if let Some(len) = install
            .read(&jba_path)
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::jba::read(&bytes).ok())
            .map(|c| c.length)
            .filter(|&l| l > 0.05)
        {
            return Some(len);
        }
    }
    None
}

fn ability_clips_and_fx(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    table: &fmt_swtor::aam::ActionTable,
    name: &str,
    weapon: &str,
) -> (
    Vec<(String, bool)>,
    Vec<swtor_world::fx::ResolvedFx>,
    Vec<swtor_world::fx::ResolvedFx>,
) {
    let Ok(fields) = catalog.fields_by_name(install, name) else {
        return (vec![], vec![], vec![]);
    };
    let ability = swtor_world::abilities::Ability::from_record(name, &fields).with_effects(source);
    let own_scripts = fmt_swtor::gom::epp::ability_scripts(&fields.fields);
    let mut out: Vec<(String, bool)> = vec![];
    let mut fx_use: Vec<swtor_world::fx::ResolvedFx> = Vec::new();
    let mut fx_hit: Vec<swtor_world::fx::ResolvedFx> = Vec::new();
    let mut seen_use: Vec<(
        String,
        Option<swtor_world::fx::AttachTarget>,
        Option<swtor_world::fx::AttachTarget>,
        Option<String>,
        Option<String>,
        f32,
    )> = Vec::new();
    let mut seen_hit: Vec<(
        String,
        Option<swtor_world::fx::AttachTarget>,
        Option<swtor_world::fx::AttachTarget>,
        Option<String>,
        Option<String>,
        f32,
    )> = Vec::new();
    let scripts_lower: Vec<String> = ability
        .scripts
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
    for script in
        swtor_world::actions::plays(install, catalog, &ability.scripts, table, Some(weapon))
    {
        let s_lower = script.script.to_ascii_lowercase();
        if has_mid_range
            && (s_lower.contains("long_range") || s_lower.contains("short_range"))
        {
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
        let mut script_clips: Vec<String> = Vec::new();
        for played in script.played {
            if played.who != fmt_swtor::gom::epp::Who::Caster || played.overlay {
                continue;
            }
            let full = played
                .entry
                .as_ref()
                .is_some_and(|e| e.full_body || e.locked);
            let mut candidates = vec![
                played.clip().map(str::to_string),
                Some(played.action.clone()),
            ];
            candidates.extend(network_action_clips(&played.action).into_iter().map(Some));
            for candidate in candidates.into_iter().flatten() {
                if !script_clips.iter().any(|c| c == &candidate) {
                    script_clips.push(candidate.clone());
                }
                if !out.iter().any(|(n, _)| *n == candidate) {
                    out.push((candidate, full));
                }
            }
        }
        let weapon_lower = weapon.to_ascii_lowercase();
        let is_dual_wield = weapon_lower.contains("dual") || weapon_lower.contains("staff");
        let step_passes_raw = |step: usize| -> bool {
            let Some((_, conds)) = script.step_conditions.iter().find(|(s, _)| *s == step) else {
                return true;
            };
            for cond in conds {
                match cond.kind {
                    // IfDeathBlow(8), IfNotInCombat(14), IfInCover(15), IfStealthed(19), IfMounted(42)
                    8 | 14 | 15 | 19 | 42 => return false,
                    // IfEffResult(17): skip steps gated strictly on Miss(30), Parry(31),
                    // Deflect(53), Dodge(62), Immune(10), or Resisted(3).
                    17 if !cond.int_values.is_empty()
                        && !cond.int_values.iter().any(|&v| v == 1 || v == 32) =>
                    {
                        return false;
                    }
                    // IfNotEffResult(18): skip if it excludes effResultOk(1).
                    18 if cond.int_values.contains(&1) => return false,
                    _ => {}
                }
            }
            true
        };
        let step_passes = |step: usize| -> bool {
            if let Some((_, conds)) = script.step_conditions.iter().find(|(s, _)| *s == step)
                && conds.iter().any(|c| c.kind == 29)
                && step > 1
                && step_passes_raw(step - 1)
            {
                // Else(29): skip when the preceding sibling step passed.
                return false;
            }
            step_passes_raw(step)
        };
        let role_default_bone = |role: Option<fmt_swtor::gom::epp::ActorRole>| -> Option<&'static str> {
            use fmt_swtor::gom::epp::ActorRole;
            match role? {
                ActorRole::CasterPrimaryMelee => Some("fx_saber"),
                ActorRole::CasterSecondaryMelee => Some("leftweapon"),
                ActorRole::CasterPrimaryRanged => Some("fx_muzzle"),
                ActorRole::CasterSecondaryRanged => Some("leftweapon"),
                ActorRole::TargetPrimaryMelee => Some("fx_clash"),
                _ => None,
            }
        };
        let landing = !own_scripts
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&script.script));
        let mut cached_clip_len: Option<Option<f32>> = None;
        let mut cached_triggers: std::collections::HashMap<u32, Vec<f32>> =
            std::collections::HashMap::new();
        for fx in &script.effects {
            if !step_passes(fx.step) {
                continue;
            }
            if !is_dual_wield
                && matches!(
                    fx.fx_caster_role,
                    Some(
                        fmt_swtor::gom::epp::ActorRole::CasterSecondaryMelee
                            | fmt_swtor::gom::epp::ActorRole::CasterSecondaryRanged
                    )
                )
                || (!is_dual_wield
                    && matches!(
                        fx.fx_target_role,
                        Some(
                            fmt_swtor::gom::epp::ActorRole::CasterSecondaryMelee
                                | fmt_swtor::gom::epp::ActorRole::CasterSecondaryRanged
                        )
                    ))
            {
                continue;
            }
            let on_hit =
                landing || fx.on_projectile_hit || swtor_world::sfx::plays_on_hit(fx.trigger);
            let (bucket, seen) = if on_hit {
                (&mut fx_hit, &mut seen_hit)
            } else {
                (&mut fx_use, &mut seen_use)
            };
            let Some(mut resolved) = swtor_world::fx::resolve(install, &fx.fx, on_hit).or_else(|| {
                fx.projectile_speed.map(|spd| {
                    swtor_world::fx::resolve_projectile_fallback(
                        &fx.fx,
                        fx.caster_bone
                            .as_deref()
                            .or_else(|| role_default_bone(fx.fx_caster_role))
                            .unwrap_or("fx_muzzle"),
                        fx.target_bone
                            .as_deref()
                            .or_else(|| role_default_bone(fx.fx_target_role))
                            .unwrap_or("vfx_aim01"),
                        spd,
                        fx.projectile_arc.unwrap_or(0.0),
                    )
                })
            }) else {
                continue;
            };
            resolved.apply_params(&fx.params);
            resolved.is_looping = fx.is_looping;
            resolved.projectile_start_offset = (fx.projectile_start_offset * 10.0).clamp(0.0, 20.0);
            if fx.projectile_trajectory == fmt_swtor::gom::epp::ProjectileTrajectory::Straight {
                for arc in &mut resolved.arcs {
                    arc.arc_size = 0.0;
                }
                for m in &mut resolved.models {
                    if let Some(arc) = &mut m.arc {
                        arc.arc_size = 0.0;
                    }
                }
            }
            let travel_time = fx.projectile_constant_time.or_else(|| {
                fx.projectile_speed
                    .filter(|&s| s > 0.01)
                    .map(|s| (12.0 / (s * 10.0)).clamp(0.12, 1.5))
            });
            resolved.dynamic_travel_speed = fx
                .projectile_speed
                .filter(|&s| s > 0.01)
                .map(|s| s * 10.0);
            resolved.fallback_travel_time = travel_time;
            resolved.implicit_bindings = fx.implicit_bindings.clone();
            let eff_caster_bone = fx
                .caster_bone
                .as_deref()
                .or_else(|| role_default_bone(fx.fx_caster_role));
            let eff_target_bone = if fx.projectile_trajectory == fmt_swtor::gom::epp::ProjectileTrajectory::Ground {
                Some("root")
            } else {
                fx.target_bone
                    .as_deref()
                    .or_else(|| role_default_bone(fx.fx_target_role))
            };
            resolved.apply_bone_overrides(eff_caster_bone, eff_target_bone);
            let map_who = |w: fmt_swtor::gom::epp::Who| match w {
                fmt_swtor::gom::epp::Who::Caster => swtor_world::fx::AttachTarget::Caster,
                fmt_swtor::gom::epp::Who::Target => swtor_world::fx::AttachTarget::Target,
            };
            resolved.caster_override = fx.fx_caster.map(map_who);
            resolved.target_override = fx.fx_target.map(map_who);
            if fx.on_appearance_end {
                let len = *cached_clip_len.get_or_insert_with(|| clip_length(install, &script_clips));
                resolved.instance_start_delay += len.unwrap_or(0.6);
            }
            if let Some(handle) = fx.handle.as_deref().filter(|h| !h.is_empty())
                && let Some(stop_cmd) = script
                    .stop_effects
                    .iter()
                    .find(|s| s.handle.eq_ignore_ascii_case(handle) && step_passes(s.step))
            {
                let stop_time = stop_cmd
                    .trigger
                    .filter(|&t| t != 0)
                    .and_then(|t| {
                        cached_triggers
                            .entry(t)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                            .first()
                            .copied()
                    })
                    .or_else(|| {
                        *cached_clip_len.get_or_insert_with(|| clip_length(install, &script_clips))
                    });
                if let Some(st) = stop_time.filter(|&t| t > 0.05) {
                    resolved.stop_after = Some(st);
                }
            }
            let cb_key = eff_caster_bone.map(|s| s.to_ascii_lowercase());
            let tb_key = eff_target_bone.map(|s| s.to_ascii_lowercase());
            let mut trigger_delays = match fx.trigger {
                Some(t) if t != 0 && !on_hit => cached_triggers
                    .entry(t)
                    .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                    .clone(),
                _ => Vec::new(),
            };
            if trigger_delays.is_empty()
                && let Some(t) = fx.trigger.filter(|&t| t != 0 && !on_hit)
                && let Some(hn) = script
                    .hit_notes
                    .iter()
                    .find(|h| h.note == t && step_passes(h.step))
            {
                let hn_delay = hn
                    .trigger
                    .filter(|&ht| ht != 0)
                    .and_then(|ht| {
                        cached_triggers
                            .entry(ht)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, ht))
                            .first()
                            .copied()
                    })
                    .unwrap_or(0.0);
                trigger_delays.push(hn_delay);
            }
            if trigger_delays.is_empty() {
                if !seen.iter().any(|(n, co, to, cb, tb, d)| {
                    n.eq_ignore_ascii_case(&resolved.name)
                        && *co == resolved.caster_override
                        && *to == resolved.target_override
                        && *cb == cb_key
                        && *tb == tb_key
                        && (*d - resolved.instance_start_delay).abs() < 0.02
                }) {
                    seen.push((
                        resolved.name.clone(),
                        resolved.caster_override,
                        resolved.target_override,
                        cb_key,
                        tb_key,
                        resolved.instance_start_delay,
                    ));
                    bucket.push(resolved);
                }
            } else {
                for delay in trigger_delays {
                    let mut timed = resolved.clone();
                    timed.instance_start_delay += delay;
                    if !seen.iter().any(|(n, co, to, cb, tb, d)| {
                        n.eq_ignore_ascii_case(&timed.name)
                            && *co == timed.caster_override
                            && *to == timed.target_override
                            && *cb == cb_key
                            && *tb == tb_key
                            && (*d - timed.instance_start_delay).abs() < 0.02
                    }) {
                        seen.push((
                            timed.name.clone(),
                            timed.caster_override,
                            timed.target_override,
                            cb_key.clone(),
                            tb_key.clone(),
                            timed.instance_start_delay,
                        ));
                        bucket.push(timed);
                    }
                }
            }
        }
        let shakes: Vec<(f32, f32)> = script
            .camera_shakes
            .iter()
            .filter(|sh| step_passes(sh.step) && sh.magnitude > 0.01 && sh.duration > 0.01)
            .map(|sh| (sh.magnitude, sh.duration))
            .collect();
        if !shakes.is_empty() {
            if let Some(first) = fx_hit.first_mut().or_else(|| fx_use.first_mut()) {
                first.camera_shakes.extend(shakes);
            } else {
                let mut shake_only = swtor_world::fx::ResolvedFx {
                    name: format!("shake:{}", script.script),
                    master_timeout: shakes
                        .iter()
                        .map(|(_, d)| *d)
                        .fold(0.5f32, f32::max),
                    camera_shakes: shakes,
                    ..Default::default()
                };
                shake_only.master_name = "shake".to_string();
                fx_use.push(shake_only);
            }
        }
        let wevts: Vec<(i64, f32)> = script
            .weapon_events
            .iter()
            .filter(|we| step_passes(we.step))
            .map(|we| {
                let d = we
                    .trigger
                    .filter(|&t| t != 0)
                    .and_then(|t| {
                        cached_triggers
                            .entry(t)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                            .first()
                            .copied()
                    })
                    .unwrap_or(0.0);
                (we.kind, d)
            })
            .collect();
        let vcues: Vec<(String, f32)> = script
            .voice_cues
            .iter()
            .filter(|vc| step_passes(vc.step))
            .filter_map(|vc| {
                let evt = if !vc.is_bark {
                    match vc.grunt_event {
                        Some(1) => "Play_voc_grunt_attack_normal".to_string(),
                        Some(2) => "Play_voc_grunt_attack_success".to_string(),
                        Some(9) => "Play_voc_grunt_pain_critical".to_string(),
                        Some(10) => "Play_voc_grunt_pain_light".to_string(),
                        Some(11) => "Play_voc_grunt_pain_normal".to_string(),
                        Some(14) => "Play_voc_grunt_attack_aggro".to_string(),
                        _ => return None,
                    }
                } else {
                    return None;
                };
                let d = vc
                    .trigger
                    .filter(|&t| t != 0)
                    .and_then(|t| {
                        cached_triggers
                            .entry(t)
                            .or_insert_with(|| clip_trigger_times(install, &script_clips, t))
                            .first()
                            .copied()
                    })
                    .unwrap_or(0.0);
                Some((evt, d))
            })
            .collect();
        let rolled_bones: Vec<(String, i64)> = script
            .rolls
            .iter()
            .filter(|r| step_passes(r.step) && r.var_name.eq_ignore_ascii_case("varTargetBone"))
            .flat_map(|r| r.choices.iter().cloned())
            .collect();
        if !wevts.is_empty() || !vcues.is_empty() || !rolled_bones.is_empty() {
            if let Some(first) = fx_use.first_mut().or_else(|| fx_hit.first_mut()) {
                first.weapon_events.extend(wevts);
                first.voice_cues.extend(vcues);
                if first.rolled_target_bones.is_empty() {
                    first.rolled_target_bones = rolled_bones;
                }
            }
        }
    }
    fx_use.truncate(24);
    fx_hit.truncate(24);
    (out, fx_use, fx_hit)
}

/// Smoothly ramps volume for 3D-attenuated FX sound cues with `fade_in` / `fade_out`.
#[derive(Component)]
struct FxSoundFade {
    age: f32,
    target_vol: f32,
    fade_in: f32,
    fade_out: f32,
}

/// Tags a playing FX sound with its Wwise `stop_event` so it can be stopped early.
#[derive(Component)]
struct FxSoundTag {
    stop_event: String,
}

/// Background WEM→OGG decode task for a first-time FX sound event.
#[derive(Component)]
struct PendingFxSound {
    event_key: String,
    sref: swtor_world::sfx::SoundRef,
    ev: viewer_bodies::fx::AttenuatedSoundEvent,
    task: bevy::tasks::Task<Option<Vec<u8>>>,
}

fn spawn_fx_sound_entity(
    commands: &mut Commands,
    handle: Handle<AudioSource>,
    ev: &viewer_bodies::fx::AttenuatedSoundEvent,
    effects_volume: f32,
) -> bool {
    let target_vol = (effects_volume * ev.gain).clamp(0.0, 2.0);
    if target_vol <= 0.01 {
        return false;
    }
    let start_vol = if ev.fade_in > 0.02 { 0.01 } else { target_vol };
    let mut ec = commands.spawn((
        viewer_music::sfx::AbilitySound,
        AudioPlayer(handle),
        PlaybackSettings::DESPAWN.with_volume(bevy::audio::Volume::Linear(start_vol)),
    ));
    if !ev.stop_event.is_empty() {
        ec.insert(FxSoundTag {
            stop_event: ev.stop_event.clone(),
        });
    }
    if ev.fade_in > 0.02 || ev.fade_out > 0.02 {
        ec.insert(FxSoundFade {
            age: 0.0,
            target_vol,
            fade_in: ev.fade_in,
            fade_out: ev.fade_out,
        });
    }
    true
}

/// Drains `viewer_bodies::fx::FxSoundQueue` and plays 3D-attenuated `_fx3DSoundList`
/// / `_fxSoundList` events through Bevy's audio player with async WEM decoding.
#[allow(clippy::too_many_arguments)]
fn play_fx_sounds(
    mut commands: Commands,
    mut queue: ResMut<viewer_bodies::fx::FxSoundQueue>,
    install: Option<Res<viewer::SharedInstall>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    sounds: Option<ResMut<viewer_music::sfx::AbilitySounds>>,
    mut audio: ResMut<Assets<AudioSource>>,
    playing: Query<(), With<viewer_music::sfx::AbilitySound>>,
    tagged: Query<(Entity, &FxSoundTag)>,
    mut pending: Query<(Entity, &mut PendingFxSound)>,
) {
    let _slow = SlowSystem::new("play_fx_sounds");
    let tune = viewer::tune::Music::current();
    let mut count = playing.iter().count();

    // Poll any in-flight async FX sound decode tasks first.
    if let Some(mut sounds) = sounds {
        for (ent, mut p) in &mut pending {
            if let Some(decoded) =
                bevy::tasks::futures_lite::future::block_on(bevy::tasks::poll_once(&mut p.task))
            {
                let handle = decoded.map(|ogg| audio.add(AudioSource { bytes: ogg.into() }));
                sounds.files.insert(p.sref, handle.clone());
                let entry = sounds.by_event.entry(p.event_key.clone()).or_default();
                if let Some(h) = handle {
                    entry.push(h.clone());
                    if count < viewer_music::sfx::MOST_SOUNDS
                        && spawn_fx_sound_entity(&mut commands, h, &p.ev, tune.effects_volume)
                    {
                        count += 1;
                    }
                }
                commands.entity(ent).try_despawn();
            }
        }

        if queue.0.is_empty() {
            return;
        }
        let events = std::mem::take(&mut queue.0);
        let (Some(install), Some(banks)) = (install, banks) else {
            return;
        };
        for ev in events {
            // Stop-only cue emitted when an FxInstance ends or is cancelled.
            if ev.start_event.is_empty() {
                if !ev.stop_event.is_empty() {
                    for (ent, tag) in &tagged {
                        if tag.stop_event.eq_ignore_ascii_case(&ev.stop_event) {
                            commands.entity(ent).try_despawn();
                        }
                    }
                }
                continue;
            }
            if count >= viewer_music::sfx::MOST_SOUNDS {
                continue;
            }
            let key = ev.start_event.to_ascii_lowercase();
            if let Some(choices) = sounds.by_event.get(&key) {
                if let Some(h) = choices.first()
                    && spawn_fx_sound_entity(&mut commands, h.clone(), &ev, tune.effects_volume)
                {
                    count += 1;
                }
                continue;
            }
            // Pick only one variation to decode instead of decoding every variation.
            let Some(sref) = banks
                .0
                .event(&ev.start_event)
                .into_iter()
                .flatten()
                .next()
            else {
                sounds.by_event.insert(key, Vec::new());
                continue;
            };
            if let Some(cached) = sounds.files.get(&sref).cloned() {
                let choices = cached.into_iter().collect::<Vec<_>>();
                if let Some(h) = choices.first()
                    && spawn_fx_sound_entity(&mut commands, h.clone(), &ev, tune.effects_volume)
                {
                    count += 1;
                }
                sounds.by_event.insert(key, choices);
                continue;
            }
            // Skip duplicate in-flight decode for the same event key.
            if pending.iter().any(|(_, p)| p.event_key == key) {
                continue;
            }
            let install_arc = install.0.clone();
            let banks_arc = banks.0.clone();
            let task = bevy::tasks::AsyncComputeTaskPool::get()
                .spawn(async move { banks_arc.ogg(&install_arc, sref).ok() });
            commands.spawn(PendingFxSound {
                event_key: key,
                sref,
                ev,
                task,
            });
        }
    } else {
        queue.0.clear();
    }
}

fn step_fx_sound_fades(
    mut commands: Commands,
    time: Res<Time>,
    mut sinks: Query<(Entity, &mut FxSoundFade, &mut AudioSink)>,
) {
    let dt = time.delta_secs();
    for (entity, mut fade, mut sink) in &mut sinks {
        fade.age += dt;
        let mut vol = fade.target_vol;
        let fading_in = fade.fade_in > 0.02 && fade.age < fade.fade_in;
        let has_fade_out = fade.fade_out > 0.02;
        if fading_in {
            vol *= (fade.age / fade.fade_in).clamp(0.0, 1.0);
        } else if has_fade_out && fade.age > fade.fade_in + 0.5 {
            let fo_t = ((fade.age - (fade.fade_in + 0.5)) / fade.fade_out).clamp(0.0, 1.0);
            vol *= 1.0 - fo_t;
            if fo_t >= 1.0 {
                commands.entity(entity).try_despawn();
                continue;
            }
        }
        sink.set_volume(bevy::audio::Volume::Linear(vol));
        if !fading_in && !has_fade_out {
            commands.entity(entity).remove::<FxSoundFade>();
        }
    }
}

/// Reads the sounds of every ability in `kit` that has none yet, turning
/// each sound file into an audio asset once.
fn load_kit_sounds(
    install: &tor_vfs::Install,
    source: &swtor_world::catalog::InstallSource,
    banks: &swtor_world::sfx::SoundBanks,
    audio: &mut Assets<AudioSource>,
    sounds: &mut viewer_music::sfx::AbilitySounds,
    kit: &swtor_world::arsenal::Kit,
) {
    for (def, name) in &kit.abilities {
        if sounds.by_ability.contains_key(&def.id) {
            continue;
        }
        let (used, hit) = ability_sounds(install, source.catalog, source, name, banks);
        let mut to_handles = |sets: Vec<Vec<swtor_world::sfx::SoundRef>>| {
            sets.into_iter()
                .map(|set| {
                    set.into_iter()
                        .filter_map(|s| {
                            if !sounds.files.contains_key(&s) {
                                let handle = match banks.ogg(install, s) {
                                    Ok(ogg) => Some(audio.add(AudioSource { bytes: ogg.into() })),
                                    Err(_) => {
                                        sounds.failed += 1;
                                        None
                                    }
                                };
                                sounds.files.insert(s, handle);
                            }
                            sounds.files[&s].clone()
                        })
                        .collect::<Vec<_>>()
                })
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
        };
        let (used, hit) = (to_handles(used), to_handles(hit));
        sounds.by_ability.insert(def.id, (used, hit));
    }
}

/// With `OPENHERO_HITCHES=1`, logs every frame that took longer than 40 ms,
/// with the frame number and what the fight was doing.
fn log_hitches(time: Res<Time<Real>>, game: Res<Game>, mut frame: Local<u64>) {
    *frame += 1;
    let ms = time.delta_secs_f64() * 1000.0;
    if ms > 40.0 && *frame > 5 {
        let me = game.world.units.iter().find(|u| u.id == viewer::PLAYER);
        eprintln!(
            "hitch: frame {} took {:.0} ms (player has a target: {}, sim time {} ms)",
            *frame,
            ms,
            me.is_some_and(|u| u.target.is_some()),
            game.world.now,
        );
    }
}

/// Every five seconds with `OPENHERO_RENDER_STATS=1`: how many meshes the
/// frame can see, and how many distinct meshes, materials and (mesh,
/// material) pairs they use. Bevy batches draws of one pair, so the pair
/// count is roughly the draw count; a prop with its own copy of a mesh or a
/// material breaks its batch.
fn log_draw_stats(
    time: Res<Time<Real>>,
    mut last: Local<f32>,
    standard: Query<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &ViewVisibility)>,
    vegetation: Query<(&Mesh3d, &MeshMaterial3d<viewer::vegetation::VegetationMaterial>, &ViewVisibility)>,
    props: Query<&ViewVisibility, With<AreaProp>>,
) {
    let now = time.elapsed_secs();
    if now - *last < 5.0 {
        return;
    }
    *last = now;
    let mut meshes = std::collections::HashSet::new();
    let mut materials = std::collections::HashSet::new();
    let mut pairs = std::collections::HashSet::new();
    let mut visible = 0usize;
    for (mesh, material, seen) in &standard {
        if seen.get() {
            visible += 1;
            meshes.insert(mesh.0.id());
            materials.insert(format!("s{:?}", material.0.id()));
            pairs.insert((mesh.0.id(), format!("s{:?}", material.0.id())));
        }
    }
    for (mesh, material, seen) in &vegetation {
        if seen.get() {
            visible += 1;
            meshes.insert(mesh.0.id());
            materials.insert(format!("v{:?}", material.0.id()));
            pairs.insert((mesh.0.id(), format!("v{:?}", material.0.id())));
        }
    }
    let props_seen = props.iter().filter(|v| v.get()).count();
    info!(
        "draw stats: {visible} visible meshes (standard + vegetation; {props_seen} area props), {} distinct meshes, {} distinct materials, {} distinct mesh+material pairs",
        meshes.len(),
        materials.len(),
        pairs.len()
    );
}

/// With `OPENHERO_HITCHES=1`, a system that took more than 12 ms in one
/// frame says so when it returns (`let _slow = SlowSystem::new("name");`
/// at its top), so a hitch while walking names its cause.
pub(crate) struct SlowSystem(&'static str, std::time::Instant);

impl SlowSystem {
    pub(crate) fn new(name: &'static str) -> Self {
        SlowSystem(name, std::time::Instant::now())
    }
}

impl Drop for SlowSystem {
    fn drop(&mut self) {
        if viewer_bodies::hitch_log() {
            let ms = self.1.elapsed().as_secs_f64() * 1000.0;
            if ms > 12.0 {
                eprintln!("slow: {} took {ms:.0} ms", self.0);
            }
        }
    }
}

#[derive(Resource, Default)]
struct StageTimings {
    last_end: Option<std::time::Instant>,
    last_mark: Option<std::time::Instant>,
    gap_ms: f64,
    pre_ms: f64,
    world_ms: f64,
    anim_ms: f64,
    light_ms: f64,
    hud_ms: f64,
    audio_ms: f64,
    post_xform_ms: f64,
    post_vis_ms: f64,
    post_light_ms: f64,
    post_ms: f64,
    samples: u32,
}

fn fps_log_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("OPENHERO_FPS_LOG").is_some())
}

fn stage_mark_start(mut commands: Commands, timings: Option<ResMut<StageTimings>>) {
    let now = std::time::Instant::now();
    if let Some(mut t) = timings {
        if let Some(prev_end) = t.last_end {
            t.gap_ms += now.duration_since(prev_end).as_secs_f64() * 1000.0;
        }
        t.last_mark = Some(now);
    } else {
        commands.insert_resource(StageTimings {
            last_mark: Some(now),
            ..Default::default()
        });
    }
}

fn stage_mark_pre(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.pre_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_world(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.world_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_anim(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.anim_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_audio(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.audio_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_post_xform(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.post_xform_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_post_vis(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.post_vis_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_post_light(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.post_light_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_light(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.light_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn stage_mark_hud(mut timings: Option<ResMut<StageTimings>>) {
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.hud_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_mark = Some(now);
    }
}

fn log_fps(
    time: Res<Time<Real>>,
    props: Query<&Visibility, With<AreaProp>>,
    chunks: Option<Res<PropChunks>>,
    terrains: Query<(&TerrainTile, &Visibility)>,
    lamps: Query<&Visibility, With<viewer_lighting::RoomLamp>>,
    mut timings: Option<ResMut<StageTimings>>,
    mut accum: Local<(f64, u32, f64)>,
) {
    let dt = time.delta_secs_f64();
    if dt <= 0.0 {
        return;
    }
    if let Some(t) = timings.as_deref_mut()
        && let Some(prev) = t.last_mark
    {
        let now = std::time::Instant::now();
        t.post_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        t.last_end = Some(now);
        t.samples += 1;
    }
    accum.0 += dt;
    accum.1 += 1;
    accum.2 = accum.2.max(dt * 1000.0);
    if accum.0 >= 1.0 {
        let fps = accum.1 as f64 / accum.0;
        let avg_ms = (accum.0 / accum.1 as f64) * 1000.0;
        let max_ms = accum.2;
        let mut props_vis = 0usize;
        let mut props_tot = 0usize;
        for v in &props {
            props_tot += 1;
            if *v != Visibility::Hidden {
                props_vis += 1;
            }
        }
        let mut terr_vis = 0usize;
        let mut terr_coarse = 0usize;
        let mut terr_tot = 0usize;
        for (t, v) in &terrains {
            terr_tot += 1;
            if *v != Visibility::Hidden {
                terr_vis += 1;
                if t.using_coarse {
                    terr_coarse += 1;
                }
            }
        }
        let mut lamps_vis = 0usize;
        let mut lamps_tot = 0usize;
        for v in &lamps {
            lamps_tot += 1;
            if *v != Visibility::Hidden {
                lamps_vis += 1;
            }
        }
        let stage_str = if let Some(t) = timings.as_deref_mut()
            && t.samples > 0
        {
            let n = t.samples as f64;
            let s = format!(
                " | gap {:.1} pre {:.1} world {:.1} light {:.1} hud {:.1} anim {:.1} audio {:.1} | pxform {:.1} pvis {:.1} plight {:.1} prest {:.1}ms",
                t.gap_ms / n,
                t.pre_ms / n,
                t.world_ms / n,
                t.light_ms / n,
                t.hud_ms / n,
                t.anim_ms / n,
                t.audio_ms / n,
                t.post_xform_ms / n,
                t.post_vis_ms / n,
                t.post_light_ms / n,
                t.post_ms / n,
            );
            t.gap_ms = 0.0;
            t.pre_ms = 0.0;
            t.world_ms = 0.0;
            t.anim_ms = 0.0;
            t.light_ms = 0.0;
            t.hud_ms = 0.0;
            t.audio_ms = 0.0;
            t.post_xform_ms = 0.0;
            t.post_vis_ms = 0.0;
            t.post_light_ms = 0.0;
            t.post_ms = 0.0;
            t.samples = 0;
            s
        } else {
            String::new()
        };
        let streamed = chunks.as_deref().map_or(0, |c| c.total_streamed_props);
        println!(
            "fps: {fps:.1} (avg {avg_ms:.1} ms, max {max_ms:.1} ms){stage_str} | props {props_vis}/{props_tot} (streamed {streamed}) | terrain {terr_vis}/{terr_tot} (coarse {terr_coarse}) | lamps {lamps_vis}/{lamps_tot}"
        );
        *accum = (0.0, 0, 0.0);
    }
}

/// Places the enemy the spawner asked for in front of the player: its kit
/// from its record, its clips and sounds, and its look. An enemy that cannot
/// be dressed (OpenHero dresses humanoids only so far) is not placed.
#[allow(clippy::too_many_arguments)]
fn spawn_enemy(
    mut commands: Commands,
    request: Option<Res<spawner::SpawnRequest>>,
    mut game: ResMut<Game>,
    armory: Option<Res<Armory>>,
    area: Option<Res<AreaMaterials>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    mut walk: Option<ResMut<Walk>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    mut sounds: ResMut<viewer_music::sfx::AbilitySounds>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(request) = request else { return };
    commands.remove_resource::<spawner::SpawnRequest>();
    let record = request.0.clone();
    let g = &mut *game;
    let (Some(armory), Some(area), Some(builder), Some(walk)) =
        (armory, area, builder.as_deref_mut(), walk.as_deref_mut())
    else {
        g.log
            .push("spawner: enemies can be placed only once an area is loaded".into());
        return;
    };
    let install = &area.install;
    let source = swtor_world::catalog::InstallSource {
        catalog: &armory.catalog,
        install,
    };
    let mut lap = std::time::Instant::now();
    let mut step = |what: &str| {
        if viewer_bodies::hitch_log() {
            eprintln!(
                "hitch: spawn {what} took {:.0} ms",
                lap.elapsed().as_secs_f64() * 1000.0
            );
        }
        lap = std::time::Instant::now();
    };
    let fields = match armory.catalog.fields_by_name(install, &record) {
        Ok(f) => f,
        Err(e) => {
            g.log.push(format!("spawner: {record}: {e}"));
            return;
        }
    };
    let fight = swtor_world::arsenal::npc_fight(
        &source,
        &armory.tables,
        &armory.keys,
        &fields,
        &armory.practice,
    );
    let (level, max_hp, rank) = (fight.level, fight.max_hp, fight.rank);
    let kit = fight.kit;
    if kit.bar.is_empty() {
        g.log.push(format!(
            "spawner: {} has no ability OpenHero can play yet",
            foe_label(&record)
        ));
        return;
    }
    let aggro = fmt_swtor::gom::known::Npc::from_fields(&fields)
        .aggro_package
        .as_deref()
        .and_then(fmt_swtor::gom::known::aggro_radius_metres)
        .unwrap_or(fmt_swtor::gom::known::STANDARD_AGGRO_RADIUS_METRES);
    // Names, clips and sounds for its abilities.
    step("kit");
    let english = swtor_world::abilities::english_names(install, &kit.name_refs);
    for (def, name) in &kit.abilities {
        let label = english
            .get(&def.id)
            .cloned()
            .unwrap_or_else(|| swtor_world::arsenal::display_name(name));
        remember_name(def.id, label);
    }
    step("names");
    let weapons =
        viewer::appearance::weapon_meshes_for_record(install, &builder.catalog, &fields, "bmf");
    let weapon = match (&weapons.melee, &weapons.ranged) {
        (Some(_), _) => "Saber",
        (None, Some(path)) if path.contains("rifle") => "Rifle",
        (None, Some(_)) => "Pistol",
        (None, None) => "Saber",
    };
    if let Some(table) = &armory.actions {
        for (def, name) in &kit.abilities {
            let (clips, fx_use, fx_hit) =
                ability_clips_and_fx(install, &armory.catalog, &source, table, name, weapon);
            if !clips.is_empty() {
                viewer_bodies::driven::set_ability_clips(def.id, clips);
            }
            viewer_bodies::fx::set_ability_fx(def.id, false, fx_use);
            viewer_bodies::fx::set_ability_fx(def.id, true, fx_hit);
            match def.activation {
                Some(swtor_prep::combat::Activation::Channel { interval, ticks }) => {
                    let dur = (interval as f32 * ticks.max(1) as f32) / 1000.0;
                    let int_s = (interval as f32) / 1000.0;
                    viewer_bodies::fx::set_ability_channel(def.id, dur, int_s);
                }
                Some(swtor_prep::combat::Activation::Cast { ms }) if ms > 0 => {
                    viewer_bodies::fx::set_ability_cast(def.id, ms as f32 / 1000.0);
                }
                _ => {
                    let aura_ms = def
                        .guard
                        .map(|g| g.ms)
                        .or_else(|| def.debuff.map(|(_, ms)| ms))
                        .or_else(|| def.slow.map(|(_, ms)| ms))
                        .unwrap_or(def.stun);
                    if aura_ms > 0 {
                        viewer_bodies::fx::set_ability_buff_duration(
                            def.id,
                            aura_ms as f32 / 1000.0,
                        );
                    }
                }
            }
        }
    }
    if let Some(banks) = &banks {
        step("clips");
        load_kit_sounds(install, &source, &banks.0, &mut audio, &mut sounds, &kit);
    }
    add_kit(&mut g.world, &kit);
    step("sounds");
    // A walkable spot 4 to 12 metres from the player, or 5 metres ahead.
    let feet = walk.feet(&g.world).unwrap_or_else(|| {
        g.world
            .unit(PLAYER)
            .map_or(Vec3::ZERO, |u| to_bevy(u.position))
    });
    let ahead = Vec3::new(-g.rig.yaw.sin(), 0.0, -g.rig.yaw.cos());
    // Walk straight out from the player in 16 directions, the camera's own
    // first, and take the first spot reached. A full flood of the floor
    // (walkable_spots) took about a second, as each probe is 45 capsule steps.
    let mut directions: Vec<Vec3> = (0..16)
        .map(|k| {
            let angle = k as f32 * std::f32::consts::TAU / 16.0;
            Vec3::new(angle.sin(), 0.0, -angle.cos())
        })
        .collect();
    directions.sort_by(|a, b| b.dot(ahead).total_cmp(&a.dot(ahead)));
    let at = directions
        .iter()
        .flat_map(|dir| [6.0, 9.0, 4.5].map(|d| (*dir, d)))
        .find_map(|(dir, distance)| {
            probe_walk(&walk.collision, &walk.body, feet, dir, distance)
                .filter(|at| (4.0..=12.0).contains(&at.distance(feet)))
        })
        .unwrap_or(feet + ahead * 5.0);
    step("find a spot");
    let id = spawner::free_id(&g.world);
    let sim_at = viewer::from_bevy(at).map(|x| x.round() as i32);
    let health = max_hp;
    let mut unit = sim::Unit::new(id, health, sim_at, true);
    // The avoidance the install gives a fighter, from its own shield table
    // rather than the sim's default.
    if let Some(row) = armory.tables.shield.first() {
        unit.stats.defence = (row.melee_chance * 1000.0).round() as i32;
        unit.stats.resist = (row.force_chance * 1000.0).round() as i32;
    }
    unit.speed = 12;
    let mut brain = sim::ai::Brain::swtor(
        sim_at,
        kit.bar.clone(),
        swtor_world::arsenal::reach(&kit),
        (aggro * 100.0) as i32,
        None,
    );
    brain.chances = kit.chances.clone();
    brain.thresholds = kit.thresholds.clone();
    unit.brain = Some(brain);
    g.world.units.push(unit);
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
    let dressed =
        match viewer::appearance::appearance_for_record(install, &builder.catalog, &record) {
            Ok(appearance) => {
                step("read the look");
                dress_unit(
                    &mut commands,
                    g,
                    install,
                    &builder.catalog,
                    &mut builder.sets,
                    &mut builder.clip_names,
                    &mut builder.library,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                    &record,
                    &appearance,
                    id,
                )
            }
            Err(_) => None,
        };
    step("dress");
    if dressed.is_none() {
        g.world.units.retain(|u| u.id != id);
        walk.foes.remove(&id);
        g.log.push(format!(
            "spawner: {} could not be dressed (only humanoids can be shown so far)",
            foe_label(&record)
        ));
        return;
    }
    g.foe_records.insert(id, record.clone());
    g.foe_names.insert(id, foe_label(&record));
    g.foe_levels.insert(id, level);
    g.log.push(format!(
        "spawned {} ({:?}, level {level}, {} health, {} abilities)",
        foe_label(&record),
        rank,
        max_hp / 100,
        kit.bar.len()
    ));
}

/// An ability's sounds, as the sound banks name them: those played when it
/// is used and those played when it hits (see `swtor_world::sfx`). Each
/// inner list is one sound's random variants.
fn ability_sounds(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    source: &swtor_world::catalog::InstallSource,
    name: &str,
    banks: &swtor_world::sfx::SoundBanks,
) -> (
    Vec<Vec<swtor_world::sfx::SoundRef>>,
    Vec<Vec<swtor_world::sfx::SoundRef>>,
) {
    let (mut used, mut hit) = (vec![], vec![]);
    let Ok(fields) = catalog.fields_by_name(install, name) else {
        return (used, hit);
    };
    // The ability's own scripts run on the caster when it is used. Its
    // effects' scripts (Cryo Grenade's `target`) run when it lands, so their
    // sounds play on the hit.
    let own = fmt_swtor::gom::epp::ability_scripts(&fields.fields);
    let scripts = swtor_world::abilities::Ability::from_record(name, &fields)
        .with_effects(source)
        .scripts;
    let mut seen = std::collections::HashSet::new();
    for script in scripts {
        let Ok(fields) = catalog.fields_by_name(install, &script) else {
            continue;
        };
        let landing = !own.contains(&script);
        for fx in fmt_swtor::gom::epp::read(&fields.fields).effects {
            let on_hit = landing || swtor_world::sfx::plays_on_hit(fx.trigger);
            for event in swtor_world::sfx::effect_sounds(install, &fx) {
                // The same event in two scripts (Force Leap's charged and
                // uncharged copies) plays once.
                if !seen.insert((event.to_ascii_lowercase(), on_hit)) {
                    continue;
                }
                let sets = banks.event(&event);
                if on_hit {
                    hit.extend(sets)
                } else {
                    used.extend(sets)
                }
            }
        }
    }
    (used, hit)
}

/// Clips for an action the table sends to an animation network (see
/// `data/combat/action_clips.txt`): `SaberSpecial2Attack4` plays
/// `cb_saber_sp2_attack_right_4` (or the double-bladed saber's copy), and
/// the settings file names the rest ([verify] until the networks are read).
fn network_action_clips(action: &str) -> Vec<String> {
    let mut out = vec![];
    if let Some(rest) = action.strip_prefix("SaberSpecial")
        && let Some((special, attack)) = rest.split_once("Attack")
        && special.chars().all(|c| c.is_ascii_digit())
        && attack.chars().all(|c| c.is_ascii_digit())
        && !special.is_empty()
        && !attack.is_empty()
    {
        for weapon in ["saber", "2saber"] {
            out.push(format!("cb_{weapon}_sp{special}_attack_right_{attack}"));
        }
    }
    static TABLE: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        combat_setting("action_clips.txt")
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let line = line.split('#').next()?.trim();
                let (action, clip) = line.split_once(char::is_whitespace)?;
                Some((action.to_string(), clip.trim().to_string()))
            })
            .collect()
    });
    out.extend(
        table
            .iter()
            .filter(|(a, _)| a == action)
            .map(|(_, clip)| clip.clone()),
    );
    out
}

/// Adds a kit's abilities to the world, once each, and remembers their names.
fn add_kit(world: &mut sim::World, kit: &swtor_world::arsenal::Kit) {
    if let Ok(mut icons) = ABILITY_ICONS.lock() {
        icons
            .get_or_insert_with(Default::default)
            .extend(kit.icons.iter().cloned());
    }
    if let Ok(mut tokens) = GAME_DESC_TOKENS.lock() {
        tokens
            .get_or_insert_with(Default::default)
            .extend(kit.desc_tokens.iter().cloned());
    }
    ABILITY_META_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
    for (def, name) in &kit.abilities {
        remember_name(
            def.id,
            game_name(def.id).unwrap_or_else(|| swtor_world::arsenal::display_name(name)),
        );
        if world.ability(def.id).is_none() {
            world.abilities.push(def.clone());
        }
    }
}

/// The advanced class a class's discipline belongs to, as its kit. Each
/// discipline key belongs to one of the class's two advanced classes.
fn kit_of(class: &str, discipline: &str) -> swtor_world::arsenal::ClassKit {
    let advanced = input::options::disciplines_of(class)
        .iter()
        .find(|d| d.key == discipline)
        .map_or("", |d| d.advanced);
    swtor_world::arsenal::advanced_kit(class, advanced)
}

/// Gives the player the kit for a class and discipline: its bar, basic
/// attack, health and resource, and a rotation that uses the bar's hardest
/// hitters first.
fn arm_player(
    g: &mut Game,
    armory: &Armory,
    install: &tor_vfs::Install,
    loadout: usize,
    discipline: &str,
) {
    let loadouts = &input::options::LOADOUTS;
    let class = kit_of(loadouts[loadout.min(loadouts.len() - 1)].0, discipline);
    let Some(kit) = armory.player_kit(install, class, discipline) else {
        g.log
            .push(format!("loadout: no kit for {} {discipline}", class.class));
        return;
    };
    if kit.bar.is_empty() {
        for problem in &kit.problems {
            g.log.push(format!("abilities: {problem}"));
        }
        g.log
            .push("abilities: the class loadout read empty, so the stand-ins stay".into());
        return;
    }
    add_kit(&mut g.world, &kit);
    g.bar = kit.bar.clone();
    g.basic = kit.basic.unwrap_or(kit.bar[0]);
    if let Ok(mut i) = PLAYER_INTERRUPT.lock() {
        *i = kit.interrupt;
    }
    g.player_weapons = Some(weapon_record(class).to_string());
    let now = g.world.now;
    if let Some(me) = g.world.units.iter_mut().find(|u| u.id == PLAYER) {
        me.max_hp = armory.practice.player_health * 100;
        me.hp = me.max_hp;
        // A Knight's Focus starts empty and is built by attacks, up to 12.
        // A Trooper's energy starts full at 100 and comes back faster the
        // more of it is left. A Consular's Force starts full at 600 and
        // comes back at 8 a second. The pools count hundredths.
        me.resource = match class.resource {
            swtor_world::arsenal::Resource::Focus => {
                swtor_prep::combat::Pool::new(0, 1_200, 0, now)
            }
            swtor_world::arsenal::Resource::Energy => armory.practice.energy_pool(now),
            swtor_world::arsenal::Resource::Force => {
                swtor_prep::combat::Pool::new(60_000, 60_000, 800, now)
            }
        };
    }
    let mut ordered: Vec<&(sim::AbilityDef, String)> = kit
        .abilities
        .iter()
        // The one-button rotation leaves the interrupt and the defensive
        // cooldowns to the player, as SWTOR's own helper does.
        .filter(|(d, _)| {
            kit.bar.contains(&d.id)
                && d.interrupts == 0
                && d.guard.is_none()
                && d.regen == 0
                && !(d.damage == 0 && d.builds > 0 && d.range == 0)
        })
        .collect();
    ordered.sort_by_key(|(d, _)| std::cmp::Reverse(d.damage));
    let mut text = format!("discipline {discipline}\n");
    for (_, name) in ordered {
        text.push_str(&format!("use {name} if ready, in_range\n"));
    }
    if let Some((_, name)) = kit.abilities.iter().find(|(d, _)| Some(d.id) == kit.basic) {
        text.push_str(&format!("use {name} if ready, in_range\n"));
    }
    match play::rotation::parse(&text) {
        Ok(rotation) => g.rotation = rotation,
        Err(error) => g.log.push(format!("abilities: rotation: {error:?}")),
    }
    g.log.push(format!(
        "loadout: {} {}, {} abilities on the bar",
        swtor_world::arsenal::display_name(class.class),
        swtor_world::arsenal::display_name(discipline),
        g.bar.len()
    ));
}

/// Gives each practice foe a record to fight as, melee foes a melee record
/// and ranged foes a ranged one in turn, with that record's abilities,
/// health by rank, pull radius and reach.
fn arm_foes(g: &mut Game, armory: &Armory) {
    let ids: Vec<EntityId> = g
        .world
        .units
        .iter()
        .filter(|u| u.hostile)
        .map(|u| u.id)
        .collect();
    let (mut melee_at, mut ranged_at) = (0, 0);
    for id in ids {
        let ranged = g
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
        let Some((fight, aggro)) = armory.foes.get(record) else {
            continue;
        };
        let kit = &fight.kit;
        if kit.bar.is_empty() {
            continue;
        }
        add_kit(&mut g.world, kit);
        let health = fight.max_hp;
        if let Some(u) = g.world.units.iter_mut().find(|u| u.id == id) {
            let home = u.brain.as_ref().map_or(u.position, |b| b.home);
            let group = u.brain.as_ref().and_then(|b| b.aggro_group);
            u.max_hp = health;
            u.hp = health;
            let mut brain = sim::ai::Brain::swtor(
                home,
                kit.bar.clone(),
                swtor_world::arsenal::reach(kit),
                *aggro,
                group,
            );
            brain.chances = kit.chances.clone();
            brain.thresholds = kit.thresholds.clone();
            u.brain = Some(brain);
        }
        g.foe_records.insert(id, record.to_string());
        g.foe_levels.insert(id, fight.level);
    }
}

/// Swaps the player's loadout when the options screen asks: the bar, the
/// basic attack and the resource, and the weapon in the body's hands. The
/// body is built again with the new weapon, because a body's parts are made
/// once when it is dressed.
#[allow(clippy::too_many_arguments)]
fn swap_loadout(
    mut commands: Commands,
    mut game: ResMut<Game>,
    armory: Option<Res<Armory>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    banks: Option<Res<viewer_music::sfx::SfxBanks>>,
    mut sounds: Option<ResMut<viewer_music::sfx::AbilitySounds>>,
    mut audio: ResMut<Assets<AudioSource>>,
    mut players: Option<ResMut<TestPlayers>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    area: Option<Res<AreaMaterials>>,
    bodies: Query<(Entity, &Body)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.remove_resource::<LoadoutRequest>();
    let index = game.menu.gameplay.loadout;
    let discipline = game.menu.gameplay.discipline_key();
    let Some(armory) = armory else {
        game.log
            .push("loadout: no class loadouts were read from an install".into());
        return;
    };
    let Some(shared) = shared_install.as_deref() else {
        game.log
            .push("loadout: no game install, so the kit cannot be read".into());
        return;
    };
    let install: &tor_vfs::Install = &shared.0;
    let before = game.player_weapons.clone();
    arm_player(&mut game, &armory, install, index, &discipline);
    // The kit's sounds are read when it is armed. At startup only the kit in
    // hand and the foes' were read, so a class this run has not played yet
    // pays for its own sound files here rather than every class paying at the
    // launch.
    if let (Some(banks), Some(sounds)) = (banks.as_deref(), sounds.as_deref_mut()) {
        let banks = &banks.0;
        let class = kit_of(
            input::options::LOADOUTS[index.min(input::options::LOADOUTS.len() - 1)].0,
            &discipline,
        );
        if let Some(kit) = armory.player_kit(install, class, &discipline) {
            let source = swtor_world::catalog::InstallSource {
                catalog: &armory.catalog,
                install,
            };
            load_kit_sounds(install, &source, banks, &mut audio, sounds, &kit);
        }
    }
    if game.player_weapons == before {
        return;
    }
    // Every built test body carries the old weapon, so all are rebuilt when
    // next shown; the one on screen is rebuilt now. Despawn the old bodies
    // after `switch_test_player` so it never queues commands on a despawned
    // entity.
    let mut despawned = Vec::new();
    if let Some(players) = players.as_deref_mut() {
        for slot in &mut players.slots {
            if let Some(old) = slot.body.take() {
                despawned.push(old);
            }
        }
        players.active = None;
    }
    switch_test_player(
        &mut commands,
        players.as_deref_mut(),
        builder.as_deref_mut(),
        area.as_deref(),
        &bodies,
        &mut game,
        &mut meshes,
        &mut materials,
        &mut images,
    );
    for old in despawned {
        commands.entity(old).despawn();
    }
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

/// A placeable that travels a looping path ([`swtor_world::placeables::placeable_loops`]).
#[derive(Component)]
struct PathMover {
    path: std::sync::Arc<swtor_world::placeables::PathLoop>,
    scale: Vec3,
}

/// How long a path mover takes from one point to the next, in seconds.
/// [verify] The path holds no speed; this is close to the Jedi Temple
/// holocrons' slow drift in the game.
const PATH_SEGMENT_SECONDS: f32 = 8.0;

/// Where a looping path has its traveller `t` seconds in: a smooth curve
/// through the points (Catmull-Rom), turned between each point's turn.
fn path_pose(points: &[([f32; 3], [f32; 3])], t: f32) -> (Vec3, Quat) {
    let n = points.len();
    if n == 0 {
        return (Vec3::ZERO, Quat::IDENTITY);
    }
    if n == 1 {
        return (Vec3::from(points[0].0), viewer::model::placement_rotation(points[0].1));
    }
    let u = (t / PATH_SEGMENT_SECONDS).rem_euclid(n as f32);
    let i = (u.floor() as usize) % n;
    let f = u - u.floor();
    let p = |k: usize| Vec3::from(points[(i + n + k - 1) % n].0);
    let (p0, p1, p2, p3) = (p(0), p(1), p(2), p(3));
    let (f2, f3) = (f * f, f * f * f);
    let at = 0.5
        * ((2.0 * p1)
            + (p2 - p0) * f
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * f2
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * f3);
    let a = viewer::model::placement_rotation(points[i].1);
    let b = viewer::model::placement_rotation(points[(i + 1) % n].1);
    (at, a.slerp(b, f))
}

/// Moves every [`PathMover`] to where its loop has it now.
fn move_on_paths(time: Res<Time>, mut movers: Query<(&PathMover, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (mover, mut transform) in &mut movers {
        let (at, turn) = path_pose(&mover.path.points, t);
        *transform = Transform::from_translation(at)
            .with_rotation(turn)
            .with_scale(mover.scale);
    }
}

/// XZ cell size in metres for spatial chunk streaming of regular area props.
const PROP_CHUNK_SIZE: f32 = 80.0;

/// XZ cell size in metres for spatial chunk streaming of large structures
/// (buildings, cliffs, trees >= 12 m) which stay visible out to 500 m.
const LARGE_PROP_CHUNK_SIZE: f32 = 200.0;

/// Minimum prop bounding-box diagonal in metres to stream in the wider
/// large-structure tier instead of the regular 80 m tier.
const LARGE_PROP_DIAG: f32 = 12.0;

/// Minimum prop bounding-box diagonal in metres to keep permanently spawned
/// across the whole planet (giant mountains, temples, distant skyline).
const LANDMARK_PROP_DIAG: f32 = 80.0;

/// Areas with more than this many managed props stream props in XZ chunks
/// around the camera instead of keeping tens of thousands of hidden entities
/// in the ECS world.
const PROP_STREAM_THRESHOLD: usize = 2000;

/// Blueprint for a deferred static area prop stored in [`PropChunks`].
struct PropBlueprint {
    mesh: Handle<Mesh>,
    aabb: Option<bevy::camera::primitives::Aabb>,
    transform: Transform,
    bounds: Box3,
    occluder: Option<Occluder>,
    material_name: Option<String>,
    no_shadow_caster: bool,
    /// For one level of a model that stores several (`lod_range`).
    lod_range: Option<bevy::camera::visibility::VisibilityRange>,
}

/// The camera distances (metres) between which one level of detail of a
/// model is drawn: the finest level up to 30 m, the next to 80 m, the
/// coarsest beyond. SWTOR's own switch distances are not known; these are
/// chosen by eye [verify]. Abrupt, because a crossfade draws both levels.
fn lod_range(level: u32, coarsest: u32) -> bevy::camera::visibility::VisibilityRange {
    const SWITCH: [f32; 3] = [0.0, 30.0, 80.0];
    let start = SWITCH.get(level as usize).copied().unwrap_or(80.0);
    let end = if level >= coarsest {
        f32::MAX
    } else {
        SWITCH.get(level as usize + 1).copied().unwrap_or(f32::MAX)
    };
    bevy::camera::visibility::VisibilityRange::abrupt(start, end)
}

/// One spatial XZ tier of static area props streamed around the camera.
struct PropChunkTier {
    cell_size: f32,
    load_radius: f32,
    unload_radius: f32,
    chunks: std::collections::HashMap<(i32, i32), Vec<PropBlueprint>>,
    loaded: std::collections::HashMap<(i32, i32), Vec<Entity>>,
}

/// Two-tier spatial XZ grid of static area props streamed into and out of the
/// ECS as the camera moves across large hubs and outdoor planets.
#[derive(Resource)]
struct PropChunks {
    regular: PropChunkTier,
    large: PropChunkTier,
    grey: Handle<StandardMaterial>,
    defer_materials: bool,
    last_eye: Option<Vec2>,
    total_streamed_props: usize,
}

fn prop_chunk_key(bounds: &Box3, cell_size: f32) -> (i32, i32) {
    let cx = 0.5 * (bounds.min[0] + bounds.max[0]);
    let cz = 0.5 * (bounds.min[2] + bounds.max[2]);
    (
        (cx / cell_size).floor() as i32,
        (cz / cell_size).floor() as i32,
    )
}

/// One placed `.hms` terrain tile with a fine (LOD 0) mesh and an optional
/// coarser LOD mesh for distant outdoor sightlines.
#[derive(Component)]
struct TerrainTile {
    bounds: Box3,
    fine: Handle<Mesh>,
    coarse: Option<Handle<Mesh>>,
    using_coarse: bool,
}

/// Default distance in metres from the player within which creature spawners
/// are dressed immediately; spawners further away in large areas stream in as
/// the player approaches. `OPENHERO_NPC_STREAM_RADIUS=0` or `off` disables
/// lazy NPC streaming.
const DEFAULT_NPC_STREAM_RADIUS: f32 = 65.0;

/// Areas with at most this many creature spawners dress all of them up front.
const NPC_STREAM_THRESHOLD: usize = 40;

fn npc_stream_radius() -> f32 {
    match std::env::var("OPENHERO_NPC_STREAM_RADIUS")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        None | Some("") => DEFAULT_NPC_STREAM_RADIUS,
        Some(v) if v.eq_ignore_ascii_case("off") => 0.0,
        Some(v) => v
            .parse::<f32>()
            .ok()
            .filter(|d| d.is_finite())
            .map(|d| d.max(0.0))
            .unwrap_or(DEFAULT_NPC_STREAM_RADIUS),
    }
}

/// Default maximum draw distance in metres for outdoor `.hms` terrain tiles.
/// `OPENHERO_TERRAIN_DISTANCE=0` or `off` disables terrain distance culling.
const DEFAULT_TERRAIN_DISTANCE: f32 = 900.0;

fn terrain_draw_distance() -> f32 {
    match std::env::var("OPENHERO_TERRAIN_DISTANCE")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        None | Some("") => DEFAULT_TERRAIN_DISTANCE,
        Some(v) if v.eq_ignore_ascii_case("off") => 0.0,
        Some(v) => v
            .parse::<f32>()
            .ok()
            .filter(|d| d.is_finite())
            .map(|d| d.max(0.0))
            .unwrap_or(DEFAULT_TERRAIN_DISTANCE),
    }
}

/// Deferred creature spawners waiting to be dressed once the player walks
/// within `stream_radius` metres, keeping initial load time low on large hubs
/// and planets.
#[derive(Resource)]
struct PendingAreaNpcs {
    install: std::sync::Arc<tor_vfs::Install>,
    catalog: std::sync::Arc<viewer::talk::PrototypeCatalog>,
    pending: Vec<viewer::model::Spawner>,
    stream_radius: f32,
    looks_enabled: bool,
    sets: std::collections::HashMap<String, Option<std::sync::Arc<AnimationSet>>>,
    clip_names: Option<String>,
    /// `clip_names`, shared with the look workers once known.
    shared_clip_names: Option<std::sync::Arc<String>>,
    placed_looks: Vec<(String, Vec3, String)>,
    look_library: viewer::materials::Library,
    mesh_cache: viewer_bodies::OutfitMeshCache,
    /// Looks being read, and their materials decoded, on a worker for the
    /// NPCs the player is nearing, by spawner name; dressing one waits for
    /// its look instead of reading it in the frame (220-300 ms an NPC).
    reading: std::collections::HashMap<String, bevy::tasks::Task<NpcLookRead>>,
    /// Looks the workers have read, by spawner name.
    read: std::collections::HashMap<String, Result<viewer_bodies::AreaLook, String>>,
}

/// One NPC's look, read on a worker, with its materials' decoded maps.
struct NpcLookRead {
    look: Result<viewer_bodies::AreaLook, String>,
    libraries: Vec<(swtor_world::materials::Library, usize)>,
    /// Its head and hands, painted on the worker too.
    skins: Vec<viewer::materials::PreparedSkin>,
    /// The images for its libraries' maps, mips and all.
    images: Vec<((usize, bool), Image)>,
    /// Its body type's skeleton and clips, when the area had not loaded that
    /// body type yet (~130 ms on the main thread), with the clip-name list
    /// it used.
    body: Option<(String, Result<AnimationSet, String>, std::sync::Arc<String>)>,
}

/// Builds a tiled ground material for outdoor `.hms` terrain tiles, preferring
/// the area's first non-blank `.emt` environment blend texture when present
/// and falling back to an earthy matte surface.
/// One of an area's water surfaces (`swtor_world::water`), with the
/// material its ripples scroll on.
#[derive(Component)]
struct WaterSurface(Handle<StandardMaterial>);

/// Scrolls each water surface's normal map slowly, so it ripples.
fn animate_water(
    time: Res<Time>,
    water: Query<&WaterSurface>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let _slow = SlowSystem::new("animate_water");
    let t = time.elapsed_secs();
    for surface in &water {
        if let Some(mut m) = materials.get_mut(&surface.0) {
            m.uv_transform = bevy::math::Affine2::from_translation(Vec2::new(t * 0.011, t * 0.007));
        }
    }
}

/// Spawns an area's water bodies as flat, translucent, glossy surfaces in
/// each body's own deep colour, rippled by the normal map the body names
/// (`rt\water\water_bump_map_n.dds`), scrolled by [`animate_water`]. The
/// game's water shader (shallow colour, its own scroll and wave numbers,
/// the per-body byte map) is not reproduced. Returns a log line when the
/// area has water.
fn spawn_area_water(
    commands: &mut Commands,
    install: &tor_vfs::Install,
    parsed: Option<&swtor_world::areas::ParsedArea>,
    area_id: &str,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> Option<String> {
    let started = std::time::Instant::now();
    let read;
    let parsed = match parsed {
        Some(p) => p,
        None => {
            read = swtor_world::areas::ParsedArea::read(install, area_id).ok()?;
            &read
        }
    };
    let (bodies, problems) = swtor_world::water::area_water(parsed);
    if bodies.is_empty() && problems.is_empty() {
        return None;
    }
    // The bodies' ripple map, packed as the game packs normal maps.
    let mut normal_maps: std::collections::HashMap<String, Option<Handle<Image>>> = Default::default();
    let mut tris = 0usize;
    for body in &bodies {
        let points = body.world_points();
        let indices = body.upward_indices();
        if points.is_empty() || indices.is_empty() {
            continue;
        }
        tris += indices.len() / 3;
        // World-space UVs, so a later wave texture tiles evenly across
        // bodies (one repeat per 10 m [verify] against the game).
        let uvs: Vec<[f32; 2]> = points.iter().map(|p| [p.x / 8.0, p.z / 8.0]).collect();
        let n = points.len();
        let mut mesh = Mesh::new(
            bevy::render::render_resource::PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, points.iter().map(|p| p.to_array()).collect::<Vec<_>>());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; n]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0f32, 0.0, 0.0, 1.0]; n]);
        mesh.insert_indices(bevy::mesh::Indices::U32(indices));
        let normal_map = body.normal_map.as_ref().and_then(|path| {
            normal_maps
                .entry(path.clone())
                .or_insert_with(|| load_terrain_image(install, path, false, true, images))
                .clone()
        });
        let (min, max) = points.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), p| (lo.min(Vec3::from(p.to_array())), hi.max(Vec3::from(p.to_array()))),
        );
        let [r, g, b, _] = body.deep;
        let material = StandardMaterial {
            base_color: Color::srgba(r, g, b, 0.8),
            perceptual_roughness: 0.06,
            reflectance: 0.6,
            metallic: 0.0,
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            cull_mode: None,
            normal_map_texture: normal_map,
            ..default()
        };
        let material = materials.add(material);
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material.clone()),
            Transform::IDENTITY,
            bevy::camera::primitives::Aabb::from_min_max(min - Vec3::Y * 0.1, max + Vec3::Y * 0.1),
            bevy::light::NotShadowCaster,
            WaterSurface(material),
        ));
    }
    Some(format!(
        "water: {} bod(ies) placed ({tris} triangles, {} problem(s)) in {:.1} ms",
        bodies.len(),
        problems.len(),
        started.elapsed().as_secs_f64() * 1000.0
    ))
}

fn load_terrain_image(
    install: &tor_vfs::Install,
    path: &str,
    srgb: bool,
    unpack_normal: bool,
    images: &mut Assets<Image>,
) -> Option<Handle<Image>> {
    let bytes = install.read(path)?.ok()?;
    let mut decoded = fmt_swtor::dds::read_capped(&bytes, 512).ok()?;
    if unpack_normal {
        decoded = fmt_swtor::dds::unpacked_normal(&decoded);
    }
    let format = if srgb {
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb
    } else {
        bevy::render::render_resource::TextureFormat::Rgba8Unorm
    };
    // Mipped (`viewer::mips`); grass and other cut-outs keep coverage.
    let keep = srgb && viewer::mips::is_cutout(&decoded.rgba);
    let (data, levels) = viewer::mips::chain(decoded.width, decoded.height, &decoded.rgba, keep);
    let mut img = Image::new(
        bevy::render::render_resource::Extent3d {
            width: decoded.width,
            height: decoded.height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        data,
        format,
        bevy::asset::RenderAssetUsages::default(),
    );
    img.texture_descriptor.mip_level_count = levels;
    img.sampler = bevy::image::ImageSampler::Descriptor(bevy::image::ImageSamplerDescriptor {
        address_mode_u: bevy::image::ImageAddressMode::Repeat,
        address_mode_v: bevy::image::ImageAddressMode::Repeat,
        mag_filter: bevy::image::ImageFilterMode::Linear,
        min_filter: bevy::image::ImageFilterMode::Linear,
        mipmap_filter: bevy::image::ImageFilterMode::Linear,
        ..default()
    });
    Some(images.add(img))
}

fn build_terrain_material(
    install: &tor_vfs::Install,
    area_id: &str,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> (Handle<StandardMaterial>, viewer::terrain_hms::HmsTerrainMesh) {
    let (blends, _) = swtor_world::materials::area_environment_blends(install, area_id);
    let usable: Vec<_> = blends
        .into_iter()
        .filter(|b| !b.name.to_ascii_lowercase().contains("blank") && b.diffuse_dds.is_some())
        .collect();

    let mut base_color_texture = None;
    let mut normal_map_texture = None;
    let mut base_idx = None;
    for (idx, blend) in usable.iter().enumerate() {
        if let Some(diff_path) = blend.diffuse_dds.as_deref()
            && let Some(tex) = load_terrain_image(install, diff_path, true, false, images)
        {
            base_color_texture = Some(tex);
            if let Some(norm_path) = blend.normal_dds.as_deref() {
                normal_map_texture = load_terrain_image(install, norm_path, false, true, images);
            }
            base_idx = Some(idx);
            break;
        }
    }

    // Prefer a rock/cliff/stone layer for steep slopes, otherwise pick the next
    // distinct blend layer.
    let mut cliff_texture = None;
    let mut cliff_idx = None;
    let is_rock = |name: &str| {
        let lower = name.to_ascii_lowercase();
        lower.contains("rock") || lower.contains("cliff") || lower.contains("stone")
    };
    for prefer_rock in [true, false] {
        if cliff_texture.is_some() {
            break;
        }
        for (idx, blend) in usable.iter().enumerate() {
            if Some(idx) == base_idx || (prefer_rock && !is_rock(&blend.name)) {
                continue;
            }
            if let Some(diff_path) = blend.diffuse_dds.as_deref()
                && let Some(tex) = load_terrain_image(install, diff_path, true, false, images)
            {
                cliff_texture = Some(tex);
                cliff_idx = Some(idx);
                break;
            }
        }
    }

    // Pick a third distinct blend layer for low-frequency macro ground variation.
    let mut accent_texture = None;
    for (idx, blend) in usable.iter().enumerate() {
        if Some(idx) == base_idx || Some(idx) == cliff_idx {
            continue;
        }
        if let Some(diff_path) = blend.diffuse_dds.as_deref()
            && let Some(tex) = load_terrain_image(install, diff_path, true, false, images)
        {
            accent_texture = Some(tex);
            break;
        }
    }

    let mat = if base_color_texture.is_some() {
        materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture,
            normal_map_texture,
            perceptual_roughness: 0.92,
            reflectance: 0.15,
            uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(16.0)),
            ..default()
        })
    } else {
        materials.add(StandardMaterial {
            base_color: Color::srgb(0.38, 0.42, 0.30),
            perceptual_roughness: 0.92,
            reflectance: 0.15,
            ..default()
        })
    };
    (
        mat,
        viewer::terrain_hms::HmsTerrainMesh {
            cliff_texture,
            accent_texture,
        },
    )
}

/// An area's terrain layers on the GPU: every palette material's diffuse in
/// one array, and where each palette id sits in it with its tiling.
struct TerrainLayers {
    array: Handle<Image>,
    /// Palette id -> (array layer, repeats per metre).
    slot: std::collections::HashMap<u8, (i32, f32)>,
}

/// The side every terrain layer texture is drawn at.
const TERRAIN_LAYER_SIDE: u32 = 512;

/// Reads an area's terrain palette (`area.dat` section 4) and decodes each
/// material's diffuse into one mipmapped texture array. `None` when the
/// area has no palette or none of its textures decode.
fn build_terrain_layers(
    install: &tor_vfs::Install,
    area_id: &str,
    images: &mut Assets<Image>,
) -> Option<TerrainLayers> {
    let palette = swtor_world::terrain::area_terrain_materials(install, area_id);
    let side = TERRAIN_LAYER_SIDE;
    let mut layers: Vec<Vec<u8>> = Vec::new();
    let mut by_path: std::collections::HashMap<String, i32> = std::collections::HashMap::new();
    let mut slot = std::collections::HashMap::new();
    for m in &palette {
        let Some(path) = &m.diffuse else { continue };
        let index = if let Some(&i) = by_path.get(path) {
            i
        } else {
            let Some(Ok(bytes)) = install.read(path) else { continue };
            let Ok(d) = fmt_swtor::dds::read_capped(&bytes, side) else { continue };
            // Every layer the same size: resample to `side` (nearest).
            let mut rgba = vec![0u8; (side * side * 4) as usize];
            for y in 0..side {
                for x in 0..side {
                    let sx = (x * d.width / side).min(d.width - 1);
                    let sy = (y * d.height / side).min(d.height - 1);
                    let s = ((sy * d.width + sx) * 4) as usize;
                    let o = ((y * side + x) * 4) as usize;
                    rgba[o..o + 4].copy_from_slice(&d.rgba[s..s + 4]);
                }
            }
            layers.push(rgba);
            let i = (layers.len() - 1) as i32;
            by_path.insert(path.clone(), i);
            i
        };
        // `UvScaling` repeats per game unit of ground, and a game unit is
        // 10 m ([verify] against the game's ground).
        let scale = m.uv_scale[0].max(0.01) / viewer::model::GR2_TO_METRES;
        if let Ok(id) = u8::try_from(m.id) {
            slot.insert(id, (index, scale));
        }
    }
    if layers.is_empty() {
        return None;
    }
    info!(
        "terrain: {} palette entries, {} layer textures",
        palette.len(),
        layers.len()
    );
    let array = images.add(viewer::terrain_splat::layer_array(side, &layers, true));
    Some(TerrainLayers { array, slot })
}

/// A tile's own terrain material: its layer slots mapped into the area's
/// array, and its weights as a texture. `None` when the tile has no field.
fn terrain_splat_material(
    tile: &swtor_world::terrain::PlacedTile,
    layers: &TerrainLayers,
    images: &mut Assets<Image>,
    base: &StandardMaterial,
) -> Option<viewer::terrain_splat::TerrainSplatMaterial> {
    use viewer::terrain_splat::{MAX_SLOTS, TerrainSplatExt, TerrainSplatUniform};
    let f = tile.tile.field.as_ref()?;
    let slots = f.layers.len().min(MAX_SLOTS);
    let mut uniform = TerrainSplatUniform {
        layer: [IVec4::splat(-1); 4],
        scale: [Vec4::ONE; 4],
        weights_size: Vec4::new(
            f.weight_width() as f32,
            f.weight_depth() as f32,
            slots as f32,
            0.0,
        ),
    };
    for k in 0..slots {
        // Unused slots (255) and ids the palette lacks (id 0 on Tython)
        // draw nothing; the other layers' weights are renormalised.
        if let Some(&(index, scale)) = layers.slot.get(&f.layers[k]) {
            uniform.layer[k / 4][k % 4] = index;
            uniform.scale[k / 4][k % 4] = scale;
        }
    }
    let weights = images.add(viewer::terrain_splat::weight_array(
        f.weight_width() as u32,
        f.weight_depth() as u32,
        f.layers.len(),
        &f.weights,
    ));
    Some(viewer::terrain_splat::TerrainSplatMaterial {
        base: base.clone(),
        extension: TerrainSplatExt {
            uniform,
            layers: layers.array.clone(),
            weights,
        },
    })
}

/// The material a placed prop names, read and decoded the first time the
/// prop comes into view. An area's props are not all decoded up front, so a
/// room the player never enters costs no texels.
#[derive(Component)]
struct Reveal(String);

/// Reads the chosen area and its arrival path before `setup`. Only a valid
/// area becomes area play; otherwise `setup` builds the practice arena.
fn load_area_play(
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    mut game: ResMut<Game>,
    mut images: ResMut<Assets<Image>>,
    choice: Res<AreaChoice>,
) {
    let started = std::time::Instant::now();
    let AreaChoice { id, spawn } = &*choice;
    let id = id.trim().to_string();
    let spawn = spawn.clone();
    let Some(install) = open_or_shared_install(&mut commands, shared_install.as_deref()) else {
        game.log.push(format!(
            "area {id}: no game install found; using the practice arena"
        ));
        return;
    };
    let parse_started = std::time::Instant::now();
    let parsed = match swtor_world::areas::ParsedArea::read(&install, &id) {
        Ok(p) => std::sync::Arc::new(p),
        Err(e) => {
            game.log
                .push(format!("area {id}: {e}; using the practice arena"));
            return;
        }
    };
    info!(
        "perf: ParsedArea::read({id}, {} rooms) took {:.1} ms",
        parsed.area.rooms.len(),
        parse_started.elapsed().as_secs_f64() * 1000.0
    );
    let mut area = parsed.area.clone();
    if let Some(taxi) = &spawn {
        swtor_world::areas::set_spawn_point(&mut area, taxi);
        let line = format!(
            "area {}: spawning at taxi point {} ({:.1}, {:.1}, {:.1})",
            area.name, taxi.name, taxi.position[0], taxi.position[1], taxi.position[2]
        );
        println!("{line}");
        game.log.push(line);
    }
    // Warzones and arenas have no arrival path: the player starts at the
    // Republic team's respawn instead.
    if area.arrival().is_none() {
        let (_, spawners, _) = swtor_world::spawners::area_spawners_from(&parsed);
        if let Some(start) = swtor_world::areas::add_team_start(&mut area, &spawners) {
            let line = format!(
                "area {}: no arrival path; the player starts at {start}",
                area.name
            );
            println!("{line}");
            game.log.push(line);
        }
    }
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
    let override_arrival = area
        .arrival()
        .and_then(|path| path.points.first())
        .map(|path| path.position);
    let lighting =
        match swtor_world::lighting::of_area_from(&parsed, profile.as_deref(), override_arrival) {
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
    let lamps = swtor_world::lighting::lamps_from(&parsed);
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
        let loaded = match swtor_world::lighting::environment_faces(&*install, name) {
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
        let loaded = match swtor_world::lighting::color_cube(&*install, name) {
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
        let loaded = match swtor_world::lighting::ramp(&*install, name) {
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
        swtor_world::lighting::room_zones_from(&parsed).unwrap_or_default()
    };
    let mut sky_anchors: std::collections::HashMap<String, Vec3> = Default::default();
    let mut register_sky = |name: &str| {
        let lower = name.to_ascii_lowercase();
        if sky_anchors.contains_key(&lower) {
            return;
        }
        if let Some(anchor) = swtor_world::lighting::sky_anchor_from(&parsed, name) {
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
        // The warmest lamp is the one whose red most exceeds its blue. Each
        // channel's own highest value, which this line printed before, came
        // from different lamps and always read as white.
        let warmest = lamps
            .iter()
            .map(|lamp| lamp.colour)
            .max_by(|a, b| (a[0] - a[2]).total_cmp(&(b[0] - b[2])))
            .unwrap_or([1.0; 3]);
        let line = format!(
            "lamps: {} placed in {} rooms; the warmest is {:.2},{:.2},{:.2} and the strongest {:.2}",
            lamps.len(),
            rooms.len(),
            warmest[0],
            warmest[1],
            warmest[2],
            lamps
                .iter()
                .map(|lamp| lamp.intensity)
                .fold(0.0f32, f32::max)
        );
        println!("{line}");
        game.log.push(line);
    }
    info!(
        "perf: load_area_play({id}) took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let portals = swtor_world::lighting::room_portals_from(&parsed);
    let fx_lights = swtor_world::lighting::area_fx_lights_from(&install, &parsed);
    commands.insert_resource(ParsedAreaCache(parsed));
    commands.insert_resource(AreaPlay { id, area });
    if let Some(lighting) = lighting {
        commands.insert_resource(AreaLighting {
            lighting,
            lamps,
            fx_lights,
            ramp,
            environment,
            color_cube,
            identity_lut,
            zones,
            portals,
            sky_anchors,
        });
    }
}

/// Present while the program shows the area picker. Nothing is built behind
/// the picker, so the window shows a plain dark background, and the sim does
/// not run.
#[derive(Resource)]
pub(crate) struct Picking;

/// The area list, when the run named no area: the program opens on a picker
/// over a plain background, so any map the install holds can be tried without
/// knowing its folder id. The list is `data/areas.txt`, each id checked
/// against the install.
fn open_picker(
    commands: &mut Commands,
    shared_install: Option<&viewer::SharedInstall>,
    g: &mut Game,
) {
    let Some(install) = open_or_shared_install(commands, shared_install) else {
        g.log.push("picker: no game install found".into());
        return;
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
pub(crate) struct LoadingScreen;

/// Defers `show_area` and `show_conversation` until the loading screen shows
/// the area's name, before decoding meshes, textures and characters.
#[derive(Resource)]
struct PendingAreaBuild {
    wait_frames: u8,
}

fn area_build_ready(
    pending: Option<Res<PendingAreaBuild>>,
    walk: Option<Res<SpawnerWalkBuild>>,
    looks: Option<Res<LookPrefetchBuild>>,
) -> bool {
    // The workers (spawner walk, NPC looks) are done first; the loading
    // screen draws meanwhile.
    pending.is_some_and(|p| p.wait_frames == 0) && walk.is_none() && looks.is_none()
}

fn tick_loading_screen(pending: Option<ResMut<PendingAreaBuild>>) {
    if let Some(mut pending) = pending
        && pending.wait_frames > 0
    {
        pending.wait_frames -= 1;
    }
}

/// What a run loads: an area by its id (with an optional taxi spawn point).
/// A plain run chooses in the area picker; `OPENHERO_AREA` chooses at start-up.
#[derive(Resource, Clone, Debug, PartialEq)]
struct AreaChoice {
    id: String,
    spawn: Option<swtor_world::areas::TaxiPoint>,
}

/// What the run asked for at start-up, if anything: `OPENHERO_AREA`.
/// `None` opens the area picker.
fn start_choice() -> Option<AreaChoice> {
    match std::env::var("OPENHERO_AREA") {
        Ok(id) if !id.trim().is_empty() => Some(AreaChoice {
            id: id.trim().to_string(),
            spawn: None,
        }),
        _ => None,
    }
}

/// Opens the area picker, or starts loading what the run asked for.
/// How far out a skyscene part is drawn, in metres: behind every area's
/// geometry, and inside the 10,000 m far plane with room for a dome's own
/// size.
const SKY_DEPTH: f32 = 7000.0;

fn choose_start(
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    catalog_build: Option<ResMut<CatalogBuild>>,
    mut index: ResMut<QuestIndex>,
    mut stories: ResMut<story::StoryIndex>,
    mut game: ResMut<Game>,
    drawn: Res<viewer::drawn::DrawnFrames>,
) {
    // `OPENHERO_STORY=<class>`: a new character of that class, at its
    // intro (`story`). Where it starts is read on a worker behind a loading
    // screen ([`story_start_progress`]), so the window draws and answers.
    if let Some(class) = story::requested_class()
        && open_or_shared_install(&mut commands, shared_install.as_deref()).is_some()
    {
        let camera = commands
            .spawn((
                Camera2d,
                Camera {
                    order: 1,
                    clear_color: ClearColorConfig::None,
                    ..default()
                },
                story::StoryWait,
            ))
            .id();
        let screen = spawn_loading_screen(
            &mut commands,
            camera,
            format!("Reading the {} story...", swtor_world::story::words(&class)),
        );
        commands.entity(screen).insert(story::StoryWait);
        commands.insert_resource(story::StoryStart { class, task: None });
        let _ = (shared_catalog, catalog_build, &mut index, &mut stories);
        return;
    }
    match start_choice() {
        // `OPENHERO_TAXI=<part of a name>`: arrive at that taxi point of the
        // area instead of its arrival point (`Jeditemple` on Tython).
        Some(AreaChoice { id, spawn: None })
            if std::env::var("OPENHERO_TAXI").is_ok_and(|t| !t.trim().is_empty()) =>
        {
            let want = std::env::var("OPENHERO_TAXI").unwrap_or_default().trim().to_ascii_lowercase();
            let spawn = open_or_shared_install(&mut commands, shared_install.as_deref()).and_then(|install| {
                // The exact name first: "Jeditemple" is also part of
                // "Gnarlsoutpost To Jeditemple".
                let taxis = swtor_world::areas::taxi_points(&install, &id);
                let squash = |s: &str| s.to_ascii_lowercase().replace([' ', '_'], "");
                let want = squash(&want);
                let pick = taxis
                    .iter()
                    .position(|t| squash(&t.name) == want)
                    .or_else(|| taxis.iter().position(|t| squash(&t.name).starts_with(&want)))
                    .or_else(|| taxis.iter().position(|t| squash(&t.name).contains(&want)));
                pick.map(|i| taxis[i].clone())
            });
            if spawn.is_none() {
                game.log.push(format!("no taxi point named like {want:?} in area {id}"));
            }
            // `OPENHERO_SPAWN_TURN=<degrees>`: turn the arrival about the
            // vertical, to face somewhere other than the pad's own way.
            let mut spawn = spawn;
            if let (Some(taxi), Some(turn)) = (
                spawn.as_mut(),
                std::env::var("OPENHERO_SPAWN_TURN").ok().and_then(|t| t.trim().parse::<f32>().ok()),
            ) {
                taxi.rotation[1] += turn;
            }
            // `OPENHERO_SPAWN_AT=x,y,z[,yaw]` (metres, degrees): start at that
            // spot instead of the taxi's, to look at one place.
            if let (Some(taxi), Ok(at)) = (spawn.as_mut(), std::env::var("OPENHERO_SPAWN_AT")) {
                let v: Vec<f32> = at.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if v.len() >= 3 {
                    taxi.position = [v[0] / 10.0, v[1] / 10.0, v[2] / 10.0];
                    if let Some(yaw) = v.get(3) {
                        taxi.rotation[1] = *yaw;
                    }
                }
            }
            begin_load(&mut commands, &drawn, AreaChoice { id, spawn }, None);
        }
        Some(choice) => begin_load(&mut commands, &drawn, choice, None),
        None => {
            if !main_menu::MainMenuState::should_show_at_start() {
                open_picker(&mut commands, shared_install.as_deref(), &mut game);
            }
            commands.insert_resource(Picking);
        }
    }
}

/// Puts up the loading screen and asks for `choice` to be loaded once the
/// screen has been drawn. The title names the area when its name is known,
/// and its id otherwise.
fn begin_load(
    commands: &mut Commands,
    drawn: &viewer::drawn::DrawnFrames,
    choice: AreaChoice,
    name: Option<&str>,
) {
    let title = match (&choice.spawn, name) {
        (Some(taxi), Some(name)) => format!("Loading {name} ({})...", taxi.name),
        (None, Some(name)) => format!("Loading {name}..."),
        (_, None) => format!("Loading area {}...", choice.id),
    };
    let camera = commands
        .spawn((
            Camera2d,
            Camera {
                // After the area's camera, and over what it drew.
                order: 1,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            LoadingCamera,
        ))
        .id();
    commands.insert_resource(choice);
    commands.insert_resource(AreaLoad {
        drawn: drawn.count(),
        since: std::time::Instant::now(),
    });
    spawn_loading_screen(commands, camera, title);
}

/// The start-up work of an area or the practice arena: reading the clips and
/// the area, building the lights and the scene, and the model view. It runs
/// once the loading screen has been drawn, instead of before the first frame.
#[derive(bevy::ecs::schedule::ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct AreaStartup;

/// Present while the loading screen waits to be drawn before the area's
/// start-up work. The sim does not run while it is present. `drawn` is the
/// renderer's count of complete frames when the loading screen was spawned.
#[derive(Resource)]
struct AreaLoad {
    drawn: u32,
    since: std::time::Instant,
}

/// How many complete frames the loading screen is drawn in before the
/// area's start-up work begins. Bevy compiles its shaders in the background,
/// so the first frames of a run can come out empty; only a frame drawn with
/// every shader ready shows the loading screen.
const LOADING_SCREEN_FRAMES: u32 = 2;

/// How long the loading screen waits for those frames at most. A run whose
/// renderer never reports a complete frame still loads after this.
const LOADING_SCREEN_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The camera that draws the loading screen, on top of the area's own
/// camera. The area's camera draws nothing at all until Bevy has compiled the
/// shaders of its tone mapping, bloom, ambient occlusion and anti-aliasing,
/// so the loading screen keeps a plain camera of its own until the area's
/// camera is drawing.
#[derive(Component)]
struct LoadingCamera;

/// Present once the area has been built. The loading screen stays until the
/// renderer has drawn this many more complete frames, so the area's camera
/// is drawing when the screen goes.
#[derive(Resource)]
struct RevealArea {
    drawn: u32,
    since: std::time::Instant,
}

/// The loading screen's heading, which names the area once it has been read.
#[derive(Component)]
struct LoadingTitle;

/// Runs the area's start-up work once the loading screen has been drawn.
/// The program does not answer the window while this runs, but the loading
/// screen stays on it.
fn run_area_startup(world: &mut bevy::ecs::world::World) {
    // The catalog's worker is still going: the loading screen keeps
    // drawing until it is done.
    // The abilities are read on a worker too (`ArmBuild`), started once
    // the catalog is ready: with an install, wait for its answer.
    if world.contains_resource::<CatalogBuild>()
        || world.contains_resource::<ClipsBuild>()
        || world.contains_resource::<ArmBuild>()
        || (world.contains_resource::<viewer::SharedInstall>() && !world.contains_resource::<ArmReady>())
    {
        return;
    }
    let drawn = world.resource::<viewer::drawn::DrawnFrames>().count();
    let Some(load) = world.get_resource::<AreaLoad>() else {
        return;
    };
    let shown = drawn.saturating_sub(load.drawn) >= LOADING_SCREEN_FRAMES;
    if !shown && load.since.elapsed() < LOADING_SCREEN_LIMIT {
        return;
    }
    let frame = world.resource::<bevy::diagnostic::FrameCount>().0;
    info!(
        "loading screen: {} after {:.2} s, at frame {frame}",
        if shown {
            "drawn"
        } else {
            "not reported as drawn, going ahead"
        },
        load.since.elapsed().as_secs_f32()
    );
    world.remove_resource::<AreaLoad>();
    world.run_schedule(AreaStartup);
    if let Some(name) = world
        .get_resource::<AreaPlay>()
        .map(|play| play.area.name.clone())
    {
        let mut titles = world.query_filtered::<&mut Text, With<LoadingTitle>>();
        for mut title in titles.iter_mut(world) {
            title.0 = format!("Loading {name}...");
        }
    }
    // Two more frames let the area's name be drawn before the build.
    world.insert_resource(PendingAreaBuild { wait_frames: 2 });
}

/// The full-window loading screen, drawn over everything else until
/// [`finish_loading_screen`] removes it.
fn spawn_loading_screen(commands: &mut Commands, camera: Entity, title: String) -> Entity {
    commands
        .spawn((
            LoadingScreen,
            UiTargetCamera(camera),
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
                LoadingTitle,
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
        })
        .id()
}

/// Carries a story start ([`story::StoryStart`]) on: once the catalog is
/// built, reads where the story starts on a worker; once that is read, sets
/// the game up and loads its area. A start the install does not give opens
/// the area picker, as a run with no area named does.
#[allow(clippy::too_many_arguments)]
fn story_start_progress(
    mut commands: Commands,
    start: Option<ResMut<story::StoryStart>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    catalog_build: Option<Res<CatalogBuild>>,
    mut index: ResMut<QuestIndex>,
    mut stories: ResMut<story::StoryIndex>,
    mut game: ResMut<Game>,
    drawn: Res<viewer::drawn::DrawnFrames>,
    waits: Query<Entity, With<story::StoryWait>>,
) {
    let Some(mut start) = start else { return };
    let Some(install) = open_or_shared_install(&mut commands, shared_install.as_deref()) else {
        return;
    };
    // The catalog's own worker is finished by `finish_catalog_build`, which
    // shares it; polling that task here too panicked once it was done.
    let catalog = match (shared_catalog.as_deref(), catalog_build.is_some()) {
        (Some(shared), _) => shared.0.clone(),
        (None, true) => return,
        (None, false) => build_or_shared_catalog(&mut commands, None, &install),
    };
    let class = start.class.clone();
    let Some(task) = start.task.as_mut() else {
        start.task = Some(story::spawn_read(install, catalog, class));
        return;
    };
    let Some(read) = bevy::tasks::block_on(bevy::tasks::poll_once(task)) else {
        return;
    };
    commands.remove_resource::<story::StoryStart>();
    for entity in &waits {
        commands.entity(entity).despawn();
    }
    match read {
        Ok(found) => {
            let (id, spawn) = story::apply_start(
                &mut commands,
                &mut game,
                &mut index,
                &mut stories,
                &install,
                &catalog,
                &class,
                found,
            );
            begin_load(&mut commands, &drawn, AreaChoice { id, spawn: Some(spawn) }, None);
        }
        Err(why) => {
            info!("{why}");
            game.log.push(why);
            open_picker(&mut commands, shared_install.as_deref(), &mut game);
            commands.insert_resource(Picking);
        }
    }
}

/// Ends the area build. The loading screen stays up until [`reveal_area`]
/// sees the area's camera drawing.
fn finish_loading_screen(mut commands: Commands, drawn: Res<viewer::drawn::DrawnFrames>) {
    commands.remove_resource::<PendingAreaBuild>();
    commands.insert_resource(RevealArea {
        drawn: drawn.count(),
        since: std::time::Instant::now(),
    });
}

/// Takes the loading screen and its camera away once the renderer has drawn
/// two complete frames since the area was built, or after ten seconds if it
/// never reports one.
fn reveal_area(
    mut commands: Commands,
    reveal: Option<Res<RevealArea>>,
    drawn: Res<viewer::drawn::DrawnFrames>,
    screens: Query<Entity, Or<(With<LoadingScreen>, With<LoadingCamera>)>>,
) {
    let _slow = SlowSystem::new("reveal_area");
    let Some(reveal) = reveal else {
        return;
    };
    let shown = drawn.count().saturating_sub(reveal.drawn) >= LOADING_SCREEN_FRAMES;
    if !shown && reveal.since.elapsed() < LOADING_SCREEN_LIMIT {
        return;
    }
    info!(
        "loading screen: area {} after {:.2} s",
        if shown {
            "drawn"
        } else {
            "not reported as drawn, revealed anyway"
        },
        reveal.since.elapsed().as_secs_f32()
    );
    commands.remove_resource::<RevealArea>();
    for entity in &screens {
        commands.entity(entity).despawn();
    }
}

/// and placed as the game places them, with each placement's rotation.
// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments)]
fn show_area(
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
    parsed_area: Option<Res<ParsedAreaCache>>,
    mut game: ResMut<Game>,
    area_play: Option<Res<AreaPlay>>,
    area_lighting: Option<Res<AreaLighting>>,
    animation: Option<Res<AnimationSet>>,
    mut music: ResMut<MusicPlayer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut splats: ResMut<Assets<viewer::terrain_splat::TerrainSplatMaterial>>,
    spawner_walk: Option<Res<SpawnerWalk>>,
    mut look_prefetch: Option<ResMut<LookPrefetch>>,
) {
    let show_started = std::time::Instant::now();
    let mut marks = Marks::new();
    let Some(area_play) = area_play else {
        return;
    };
    let id = area_play.id.clone();
    let Some(install) = open_or_shared_install(&mut commands, shared_install.as_deref()) else {
        game.log
            .push("area: no game install found; set OPENHERO_GAME_DIR".into());
        return;
    };
    let models_started = std::time::Instant::now();
    let area_models_result = if let Some(parsed) = parsed_area.as_deref()
        && parsed.0.area_id == id
    {
        swtor_world::areas::area_models_from(&install, &parsed.0)
    } else {
        viewer::model::area_models(&install, &id)
    };
    let models_ms = models_started.elapsed().as_secs_f64() * 1000.0;
    match area_models_result {
        Err(e) => game.log.push(format!("area {id}: {e}")),
        Ok((area, mut placed, problems)) => {
            // The record catalog and the spawner list, read once: the
            // placeables' models join the room models below, and the
            // spawner pass further down uses both again.
            let catalog =
                build_or_shared_catalog(&mut commands, shared_catalog.as_deref(), &install);
            let spawner_list = if let Some(parsed) = parsed_area.as_deref()
                && parsed.0.area_id == id
            {
                Ok(swtor_world::spawners::area_spawners_from(&parsed.0).1)
            } else {
                viewer::model::area_spawners(&install, &id)
            };
            // Placeables that travel a looping path, by their index in
            // `placed`; drawn on their own and moved by `move_on_paths`.
            let mut movers: std::collections::HashMap<usize, std::sync::Arc<swtor_world::placeables::PathLoop>> =
                std::collections::HashMap::new();
            if let Ok(spawners) = &spawner_list {
                commands.insert_resource(viewer::AreaPropSpawners(
                    spawners
                        .iter()
                        .filter(|s| s.kind == viewer::model::SpawnerKind::Placeable)
                        .map(|s| swtor_world::cutscene::PlacedStage {
                            // The spawner's whole record path: two classes'
                            // intros on Hutta each place an `intro_transport`.
                            fqn: s.fqn.clone(),
                            room: String::new(),
                            position: s.position,
                            rotation: s.rotation,
                        })
                        .collect(),
                ));
                let source = swtor_world::catalog::InstallSource {
                    catalog: &catalog,
                    install: &install,
                };
                let (mut models, missing) =
                    swtor_world::placeables::placeable_models(&install, &source, spawners);
                let area_paths = if let Some(parsed) = parsed_area.as_deref()
                    && parsed.0.area_id == id
                {
                    parsed.0.area.paths.clone()
                } else {
                    install
                        .read(&format!("/resources/world/areas/{id}/area.dat"))
                        .and_then(Result::ok)
                        .and_then(|bytes| fmt_swtor::area::read_area(&bytes).ok())
                        .map(|area| area.paths)
                        .unwrap_or_default()
                };
                let loops = swtor_world::placeables::placeable_loops(&source, spawners, &area_paths);
                for (i, model) in models.iter_mut().enumerate() {
                    let at = Vec3::from(model.position);
                    if let Some((_, path_loop)) = loops
                        .iter()
                        .find(|(spawner, _)| Vec3::from(*spawner).distance_squared(at) < 1e-4)
                    {
                        model.room = swtor_world::placeables::MOVING_PLACEABLE_ROOM.to_string();
                        movers.insert(placed.len() + i, std::sync::Arc::new(path_loop.clone()));
                    }
                }
                if !movers.is_empty() {
                    println!("area {id}: {} placeable(s) move along looping paths", movers.len());
                }
                let line = format!(
                    "area {id}: {} placeable model(s) placed; {} placeable(s) without a model",
                    models.len(),
                    missing.len()
                );
                println!("{line}");
                game.log.push(line);
                for problem in missing {
                    game.log.push(format!("placeable {problem}"));
                }
                placed.extend(models);
            }
            let sky_anchors = area_lighting
                .as_ref()
                .map(|l| l.sky_anchors.clone())
                .unwrap_or_default();
            let active_sky = area_lighting
                .as_ref()
                .and_then(|l| l.lighting.skyscene_room.as_deref())
                .map(str::to_ascii_lowercase);
            // Compute drawable parts first so we know which placed models are
            // purely translucent (such as phase-gate forcefields and energy
            // barriers) and should not block walking.
            let parts_started = std::time::Instant::now();
            let parts = viewer::model::placed_parts(&*install, &placed);
            let parts_ms = parts_started.elapsed().as_secs_f64() * 1000.0;
            let mut has_any_part = vec![false; placed.len()];
            let mut has_solid_part = vec![false; placed.len()];
            for part in &parts {
                has_any_part[part.placement] = true;
                if part.occluder.is_some() {
                    has_solid_part[part.placement] = true;
                }
            }
            let coll_started = std::time::Instant::now();
            // Exclude skybox rooms, non-blocking placeables, phase barriers,
            // and purely translucent meshes from walkable collision geometry.
            let walkable: Vec<&viewer::model::Placed> = placed
                .iter()
                .enumerate()
                .filter(|(_, p)| !sky_anchors.contains_key(&p.room.to_ascii_lowercase()))
                .filter(|(_, p)| swtor_world::placeables::blocks_walking(p))
                .filter(|(idx, p)| {
                    // Exclude level-designer blocking volumes (such as story
                    // phase doorway blockers under `art/static/designblockout`)
                    // and phase/barrier meshes so the player can freely explore
                    // out of instanced spawn rooms.
                    if swtor_world::areas::design_helper(&p.path)
                        || swtor_world::areas::fade_portal(&p.path)
                    {
                        return false;
                    }
                    let lower = p.path.to_ascii_lowercase();
                    if lower.contains("phase")
                        || lower.contains("barrier")
                        || lower.contains("forcefield")
                        || lower.contains("blocker")
                        || lower.contains("story_gate")
                    {
                        return false;
                    }
                    // Let players walk through purely translucent meshes such
                    // as energy curtains and phase walls.
                    !has_any_part[*idx] || has_solid_part[*idx]
                })
                .map(|(_, p)| p)
                .collect();
            let mut walk = Walk {
                collision: viewer::collision::Collision::from_placed_refs(&walkable),
                ..Default::default()
            };
            // Decode and spawn `.hms` terrain tiles (for outdoor planets such
            // as Tython) and add them as O(1) heightfield colliders.
            let terrain_result = if let Some(parsed) = parsed_area.as_deref()
                && parsed.0.area_id == id
            {
                swtor_world::terrain::area_tiles_from(&parsed.0)
            } else {
                swtor_world::terrain::area_tiles(&install, &id)
            };
            if let Ok((_, terrain_tiles, terrain_problems)) = terrain_result {
                if !terrain_tiles.is_empty() {
                    let terrain_started = std::time::Instant::now();
                    walk.collision.add_terrain_tiles(&terrain_tiles);
                    let (terrain_mat, terrain_hms) =
                        build_terrain_material(&install, &id, &mut materials, &mut images);
                    // The game's own painting: the area's palette, and each
                    // tile's layers and weights (`terrain_splat`).
                    let terrain_layers = build_terrain_layers(&install, &id, &mut images);
                    let splat_base = materials
                        .get(&terrain_mat)
                        .cloned()
                        .map(|mut m| {
                            m.base_color = Color::WHITE;
                            m.base_color_texture = None;
                            m.normal_map_texture = None;
                            m.uv_transform = bevy::math::Affine2::IDENTITY;
                            m
                        })
                        .unwrap_or_default();
                    let n_tiles = terrain_tiles.len();
                    let t_workers = std::thread::available_parallelism()
                        .map(|p| p.get())
                        .unwrap_or(4)
                        .min(n_tiles.max(1));
                    let built_tiles: Vec<(usize, Box3, swtor_world::terrain::TerrainMesh, Option<swtor_world::terrain::TerrainMesh>)> =
                        if t_workers <= 1 || n_tiles <= 4 {
                            terrain_tiles
                                .iter()
                                .enumerate()
                                .filter_map(|(i, t)| {
                                    let (low, high) = t.bounds()?;
                                    let bounds = Box3::new(low.to_array(), high.to_array());
                                    let fine = t.to_mesh_lod(0);
                                    let coarse = (!t.tile.lod_triangles.is_empty())
                                        .then(|| t.to_mesh_lod(t.tile.lod_triangles.len()));
                                    Some((i, bounds, fine, coarse))
                                })
                                .collect()
                        } else {
                            let next = std::sync::atomic::AtomicUsize::new(0);
                            std::thread::scope(|scope| {
                                let mut handles = Vec::with_capacity(t_workers);
                                for _ in 0..t_workers {
                                    handles.push(scope.spawn(|| {
                                        let mut out = Vec::new();
                                        loop {
                                            let i = next
                                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                            if i >= n_tiles {
                                                break;
                                            }
                                            let t = &terrain_tiles[i];
                                            if let Some((low, high)) = t.bounds() {
                                                let bounds =
                                                    Box3::new(low.to_array(), high.to_array());
                                                let fine = t.to_mesh_lod(0);
                                                let coarse = (!t.tile.lod_triangles.is_empty())
                                                    .then(|| {
                                                        t.to_mesh_lod(t.tile.lod_triangles.len())
                                                    });
                                                out.push((i, bounds, fine, coarse));
                                            }
                                        }
                                        out
                                    }));
                                }
                                handles
                                    .into_iter()
                                    .flat_map(|h| h.join().unwrap_or_default())
                                    .collect()
                            })
                        };
                    let mut terrain_tris = 0usize;
                    let spawned_tiles = built_tiles.len();
                    let mut painted = 0usize;
                    for (ti, bounds, fine_tm, coarse_tm) in built_tiles {
                        terrain_tris += fine_tm.indices.len() / 3;
                        let fine = meshes.add(viewer::terrain::terrain_bevy_mesh(&fine_tm));
                        let coarse = coarse_tm
                            .map(|tm| meshes.add(viewer::terrain::terrain_bevy_mesh(&tm)));
                        let aabb = bevy::camera::primitives::Aabb::from_min_max(
                            Vec3::from(bounds.min),
                            Vec3::from(bounds.max),
                        );
                        let splat = terrain_layers.as_ref().and_then(|layers| {
                            terrain_splat_material(&terrain_tiles[ti], layers, &mut images, &splat_base)
                        });
                        let mut entity = commands.spawn(Mesh3d(fine.clone()));
                        match splat {
                            Some(m) => {
                                painted += 1;
                                entity.insert(MeshMaterial3d(splats.add(m)));
                            }
                            None => {
                                entity.insert((MeshMaterial3d(terrain_mat.clone()), terrain_hms.clone()));
                            }
                        }
                        entity.insert((
                            Transform::IDENTITY,
                            aabb,
                            bevy::camera::visibility::NoAutoAabb,
                            TerrainTile {
                                bounds,
                                fine,
                                coarse,
                                using_coarse: false,
                            },
                            // Terrain receives shadows from buildings and
                            // characters but does not cast 2.4M triangles into
                            // every directional shadow cascade.
                            bevy::light::NotShadowCaster,
                        ));
                    }
                    if let Some(parsed) = parsed_area.as_deref().filter(|p| p.0.area_id == id)
                        && let Some(line) = grass::setup(
                            &mut commands,
                            &install,
                            &parsed.0.area_bytes,
                            &terrain_tiles,
                            &mut materials,
                            &mut images,
                            |path, images| load_terrain_image(&install, path, true, false, images),
                        )
                    {
                        println!("{line}");
                        game.log.push(line);
                    }
                    let line = format!(
                        "terrain: {spawned_tiles} tile(s) placed ({terrain_tris} triangles, {painted} painted with their own layers, {} problem(s)) in {:.1} ms",
                        terrain_problems.len(),
                        terrain_started.elapsed().as_secs_f64() * 1000.0
                    );
                    println!("{line}");
                    game.log.push(line);
                }
            }
            {
                let line = spawn_area_water(
                    &mut commands,
                    &install,
                    parsed_area.as_deref().map(|p| &*p.0).filter(|p| p.area_id == id),
                    &id,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                );
                if let Some(line) = line {
                    println!("{line}");
                    game.log.push(line);
                }
            }
            let coll_ms = coll_started.elapsed().as_secs_f64() * 1000.0;
            let mut arrival_at = None;
            if let Some(point) = area_play.area.arrival().and_then(|p| p.points.first()) {
                let placed = Vec3::from(point.position) * viewer::model::GR2_TO_METRES;
                // An arrival point under the ground (some areas place theirs
                // below the terrain) stands on the nearest floor above it.
                let at = area_to_bevy(
                    walk.collision
                        .spawn_feet(&walk.body, bevy_to_area(placed)),
                );
                if at != placed {
                    info!(
                        "spawn: arrival point {placed:?} is under the ground; standing at {at:?}"
                    );
                }
                let sim = viewer::from_bevy(at).map(|x| x.round() as i32);
                if let Some(player) = game.world.units.iter_mut().find(|u| u.id == PLAYER) {
                    player.position = sim;
                }
                // The way back after a defeat is the way in.
                game.return_to = sim;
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
            // `parts` was already computed above for collision filtering.
            let (total, mut solids) = (parts.len(), 0);
            let occlusion = viewer::occlusion_enabled();
            let draw_distance = viewer::draw_distance();
            let prop_budget = viewer::prop_budget();
            let decode_budget = viewer::decode_budget();
            let manage_props = occlusion || draw_distance > 0.0 || prop_budget > 0;
            let defer_materials = occlusion || (manage_props && total > 2000);
            // Build Bevy submeshes (including MikkTSpace tangents) in parallel
            // across unique `.gr2` models before inserting into `Assets<Mesh>`.
            let mesh_started = std::time::Instant::now();
            let mut unique_models: Vec<&fmt_swtor::gr2::Model> = Vec::new();
            let mut model_index: std::collections::HashMap<*const fmt_swtor::gr2::Model, usize> =
                Default::default();
            for part in &parts {
                let model = &placed[part.placement].model;
                let ptr = std::rc::Rc::as_ptr(model);
                model_index.entry(ptr).or_insert_with(|| {
                    let idx = unique_models.len();
                    unique_models.push(&**model);
                    idx
                });
            }
            let n_models = unique_models.len();
            let workers = std::thread::available_parallelism()
                .map(|p| p.get())
                .unwrap_or(4)
                .min(n_models.max(1));
            let built_submeshes: Vec<Vec<viewer::model::ModelMesh>> =
                if workers <= 1 || n_models <= 4 {
                    unique_models
                        .iter()
                        .map(|m| viewer::model::submeshes(m))
                        .collect()
                } else {
                    let next = std::sync::atomic::AtomicUsize::new(0);
                    let mut slots: Vec<Option<Vec<viewer::model::ModelMesh>>> =
                        (0..n_models).map(|_| None).collect();
                    let per_worker = std::thread::scope(|scope| {
                        let mut handles = Vec::with_capacity(workers);
                        for _ in 0..workers {
                            handles.push(scope.spawn(|| {
                                let mut out = Vec::new();
                                loop {
                                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    if i >= n_models {
                                        break;
                                    }
                                    out.push((i, viewer::model::submeshes(unique_models[i])));
                                }
                                out
                            }));
                        }
                        handles
                            .into_iter()
                            .flat_map(|h| h.join().unwrap_or_default())
                            .collect::<Vec<_>>()
                    });
                    for (i, sub) in per_worker {
                        slots[i] = Some(sub);
                    }
                    slots.into_iter().map(|s| s.expect("submeshes")).collect()
                };
            let handles_by_model: Vec<Vec<(Handle<Mesh>, Option<bevy::camera::primitives::Aabb>, Option<bevy::camera::visibility::VisibilityRange>)>> =
                built_submeshes
                    .into_iter()
                    .map(|sub| {
                        sub.into_iter()
                            .map(|drawn| {
                                let aabb = bevy::camera::primitives::MeshAabb::compute_aabb(&drawn.mesh);
                                let range = drawn.lod.map(|(level, coarsest)| lod_range(level, coarsest));
                                (meshes.add(drawn.mesh), aabb, range)
                            })
                            .collect()
                    })
                    .collect();
            let mesh_ms = mesh_started.elapsed().as_secs_f64() * 1000.0;
            let use_prop_chunks = manage_props && total > PROP_STREAM_THRESHOLD;
            let mut prop_chunks: std::collections::HashMap<(i32, i32), Vec<PropBlueprint>> =
                Default::default();
            let mut large_prop_chunks: std::collections::HashMap<(i32, i32), Vec<PropBlueprint>> =
                Default::default();
            let mut total_streamed_props = 0usize;
            for part in &parts {
                let placement = &placed[part.placement];
                let hs = &handles_by_model[model_index[&std::rc::Rc::as_ptr(&placement.model)]];
                let room_lower = placement.room.to_ascii_lowercase();
                if let Some(&anchor) = sky_anchors.get(&room_lower) {
                    // Skip skybox parts whose material could not be loaded:
                    // falling back to an opaque grey material draws a giant
                    // grey wall right in front of the camera.
                    let Some(base_mat) = part
                        .material
                        .as_deref()
                        .and_then(|name| library.named(&install, name, &mut materials, &mut images))
                    else {
                        continue;
                    };
                    // Skyboxes in SWTOR are pre-lit painted domes/clouds/moons
                    // and must not be washed out by directional sunlight or
                    // DistanceFog.
                    let material = if let Some(mat) = materials.get(&base_mat).cloned() {
                        if mat.fog_enabled || !mat.unlit {
                            let mut sky_mat = mat;
                            sky_mat.fog_enabled = false;
                            sky_mat.unlit = true;
                            materials.add(sky_mat)
                        } else {
                            base_mat
                        }
                    } else {
                        base_mat
                    };
                    // Scale small skyscene rooms (like space-station backdrops
                    // authored at 20 m radius) outward to ~600 m so they never
                    // clip through large interiors, while keeping planetary
                    // sky domes (already hundreds of metres wide) well inside
                    // the 10,000 m far clip plane.
                    let raw_offset = Vec3::from(placement.position) - anchor;
                    let part_extent = raw_offset.length().max(
                        Vec3::from(part.bounds.max)
                            .distance(Vec3::from(part.bounds.min))
                            * 0.5,
                    );
                    // The game draws its skyscene behind the whole world. The
                    // parts stay centred on the camera, so scaling them out
                    // changes nothing but depth: each is pushed to about
                    // SKY_DEPTH, past the farthest area geometry and inside
                    // the far plane. At their authored few hundred metres,
                    // Tython's blended mountain cards stood in front of the
                    // distant temple and it showed through them.
                    let sky_scale = if part_extent > 1.0 {
                        (SKY_DEPTH / part_extent).clamp(1.0, SKY_DEPTH)
                    } else {
                        1.0
                    };
                    let local_offset = raw_offset * sky_scale;
                    let visible = active_sky.as_deref() == Some(room_lower.as_str());
                    let (mesh_handle, mesh_aabb, _) = &hs[part.index];
                    let mut sky_ent = commands.spawn((
                        Mesh3d(mesh_handle.clone()),
                        MeshMaterial3d(material),
                        Transform::from_translation(local_offset)
                            .with_rotation(viewer::model::placement_rotation(placement.rotation))
                            .with_scale(Vec3::from(placement.scale) * sky_scale),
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
                    if let Some(aabb) = *mesh_aabb {
                        sky_ent.insert((aabb, bevy::camera::visibility::NoAutoAabb));
                    }
                    continue;
                }
                solids += usize::from(part.occluder.is_some());
                let (mesh_handle, mesh_aabb, lod_range) = &hs[part.index];
                let transform = Transform::from_translation(Vec3::from(placement.position))
                    .with_rotation(viewer::model::placement_rotation(placement.rotation))
                    .with_scale(Vec3::from(placement.scale));
                // A placeable on a looping path is drawn on its own, outside
                // the prop budget and streaming, which assume a fixed place.
                if let Some(path_loop) = movers.get(&part.placement) {
                    let material = part
                        .material
                        .as_deref()
                        .and_then(|name| library.named(&install, name, &mut materials, &mut images))
                        .unwrap_or_else(|| grey.clone());
                    let mut ent = commands.spawn((
                        Mesh3d(mesh_handle.clone()),
                        MeshMaterial3d(material),
                        transform,
                        PathMover {
                            path: path_loop.clone(),
                            scale: Vec3::from(placement.scale),
                        },
                    ));
                    if let Some(aabb) = *mesh_aabb {
                        ent.insert((aabb, bevy::camera::visibility::NoAutoAabb));
                    }
                    continue;
                }
                if !manage_props {
                    // Culling and occlusion both off: draw and decode everything up front.
                    let material = part
                        .material
                        .as_deref()
                        .and_then(|name| library.named(&install, name, &mut materials, &mut images))
                        .unwrap_or_else(|| grey.clone());
                    let mut ent = commands.spawn((
                        Mesh3d(mesh_handle.clone()),
                        MeshMaterial3d(material),
                        transform,
                    ));
                    if let Some(aabb) = *mesh_aabb {
                        ent.insert((aabb, bevy::camera::visibility::NoAutoAabb));
                    }
                    if let Some(range) = lod_range {
                        ent.insert(range.clone());
                    }
                    continue;
                }
                let b = &part.bounds;
                let dx = (b.max[0] - b.min[0]).max(0.0);
                let dy = (b.max[1] - b.min[1]).max(0.0);
                let dz = (b.max[2] - b.min[2]).max(0.0);
                let diag_sq = dx * dx + dy * dy + dz * dz;
                let no_shadow_caster = diag_sq < 2.5 * 2.5;
                if use_prop_chunks && diag_sq < LANDMARK_PROP_DIAG * LANDMARK_PROP_DIAG {
                    let bp = PropBlueprint {
                        mesh: mesh_handle.clone(),
                        aabb: *mesh_aabb,
                        transform,
                        bounds: part.bounds,
                        occluder: part.occluder,
                        material_name: part.material.clone(),
                        no_shadow_caster,
                        lod_range: lod_range.clone(),
                    };
                    if diag_sq < LARGE_PROP_DIAG * LARGE_PROP_DIAG {
                        let key = prop_chunk_key(&part.bounds, PROP_CHUNK_SIZE);
                        prop_chunks.entry(key).or_default().push(bp);
                    } else {
                        let key = prop_chunk_key(&part.bounds, LARGE_PROP_CHUNK_SIZE);
                        large_prop_chunks.entry(key).or_default().push(bp);
                    }
                    total_streamed_props += 1;
                    continue;
                }
                let material = if defer_materials {
                    grey.clone()
                } else {
                    part.material
                        .as_deref()
                        .and_then(|name| library.named(&install, name, &mut materials, &mut images))
                        .unwrap_or_else(|| grey.clone())
                };
                let mut spawned = commands.spawn((
                    Mesh3d(mesh_handle.clone()),
                    MeshMaterial3d(material),
                    transform,
                    Visibility::Hidden,
                    AreaProp {
                        bounds: part.bounds,
                        occluder: part.occluder,
                    },
                ));
                if let Some(aabb) = *mesh_aabb {
                    spawned.insert((aabb, bevy::camera::visibility::NoAutoAabb));
                }
                if let Some(range) = lod_range {
                    spawned.insert(range.clone());
                }
                let tiny_clutter = mesh_aabb
                    .is_some_and(|aabb| aabb.half_extents.length() < 0.30);
                if no_shadow_caster || tiny_clutter {
                    spawned.insert(bevy::light::NotShadowCaster);
                }
                if defer_materials && let Some(name) = &part.material {
                    spawned.insert(Reveal(name.clone()));
                }
            }
            if use_prop_chunks && total_streamed_props > 0 {
                let load_radius = if draw_distance > 0.0 {
                    draw_distance.max(120.0) + 40.0
                } else {
                    240.0
                };
                let large_load_radius = if draw_distance > 0.0 {
                    (draw_distance * 2.5).max(450.0)
                } else {
                    500.0
                };
                commands.insert_resource(PropChunks {
                    regular: PropChunkTier {
                        cell_size: PROP_CHUNK_SIZE,
                        load_radius,
                        unload_radius: load_radius + 60.0,
                        chunks: prop_chunks,
                        loaded: Default::default(),
                    },
                    large: PropChunkTier {
                        cell_size: LARGE_PROP_CHUNK_SIZE,
                        load_radius: large_load_radius,
                        unload_radius: large_load_radius + 100.0,
                        chunks: large_prop_chunks,
                        loaded: Default::default(),
                    },
                    grey: grey.clone(),
                    defer_materials,
                    last_eye: None,
                    total_streamed_props,
                });
            } else {
                commands.remove_resource::<PropChunks>();
            }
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
                let middle = spawner_list
                    .as_ref()
                    .ok()
                    .and_then(|list| swtor_world::areas::warzone_middle(list));
                // `OPENHERO_FOES_AT_START=1` puts them by the player instead,
                // for a quick test.
                let middle = middle.filter(|_| std::env::var("OPENHERO_FOES_AT_START").is_err());
                let (label, centre) = match (&anchor, middle) {
                    (Some((name, at)), _) => (format!("around spawner {name}"), *at),
                    (None, Some(at)) => {
                        ("in the middle of the warzone".to_string(), Vec3::from(at))
                    }
                    (None, None) => ("near the arrival point".to_string(), arrival),
                };
                // The area starts free of enemies; the options screen's
                // spawner places them. `OPENHERO_PRACTICE_FOES=1` (or
                // `OPENHERO_FOES_AT_START=1`) brings back the old practice
                // foes for a quick test.
                let practice = std::env::var("OPENHERO_PRACTICE_FOES").is_ok_and(|v| v == "1")
                    || std::env::var("OPENHERO_FOES_AT_START").is_ok();
                let placed = if !practice || std::env::var("OPENHERO_FOES").is_ok_and(|v| v == "0")
                {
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
                    let mut linked = 0;
                    let mut creatures = 0;
                    let mut placeables = 0;
                    let mut npcs = vec![];
                    // The worker's walk, when it was of this area and list.
                    let walked = spawner_walk
                        .as_deref()
                        .filter(|w| w.area_id == id && w.conversations.len() == spawners.len());
                    for (at, spawner) in spawners.iter().enumerate() {
                        let conversation = match walked {
                            Some(w) => w.conversations[at].clone(),
                            None => catalog.conversation_spec_for_spawner(&install, spawner).ok(),
                        };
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
                                record: spawner.fqn.clone(),
                                position: viewer::from_bevy(Vec3::from(spawner.position))
                                    .map(|x| x.round() as i32),
                                conversation,
                            });
                        }
                    }
                    game.npcs = npcs;
                    game.picked_npc = None;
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
                    marks.mark("spawner walk");
                    let resolved = viewer::appearance::creature_heads(
                        &install,
                        &catalog,
                        head_index.as_ref().ok(),
                        &spawners,
                    );
                    marks.mark("creature heads");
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
                    look_library.track_upscale = false;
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
                    marks.mark("player look");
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
                        // The record the armory gave the foe, so it wears
                        // the look of the character whose abilities it uses.
                        let armed = game.foe_records.get(&id).cloned();
                        let record: &str = match &armed {
                            Some(record) => record,
                            None if ranged => {
                                ranged_at += 1;
                                FOE_LOOKS_RANGED[(ranged_at - 1) % FOE_LOOKS_RANGED.len()]
                            }
                            None => {
                                melee_at += 1;
                                FOE_LOOKS_MELEE[(melee_at - 1) % FOE_LOOKS_MELEE.len()]
                            }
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
                    marks.mark("foe looks");
                    look_library.track_upscale = true;
                    // On large hubs and planets with many creature spawners,
                    // dress only the NPCs near the arrival point up front and
                    // stream the rest as the player walks toward them.
                    let stream_radius = npc_stream_radius();
                    let creature_spawners: Vec<&viewer::model::Spawner> = spawners
                        .iter()
                        .filter(|s| s.kind == viewer::model::SpawnerKind::Creature)
                        .collect();
                    let use_streaming = stream_radius > 0.0
                        && arrival_at.is_some()
                        && !creature_spawners.is_empty();
                    // The NPCs by the arrival point are dressed here, behind
                    // the loading screen, with their materials decoded in
                    // parallel first. `OPENHERO_NPC_STREAM_ALL=1` leaves them
                    // all to the streamer instead: the loading frame is
                    // shorter, but the streamer decodes one NPC's materials
                    // at a time on the main thread, and the first seconds of
                    // play stall for it (2.3 s, 4.3 s, 1.3 s frames on
                    // Tython), so it is off by default.
                    let upfront = !std::env::var("OPENHERO_NPC_STREAM_ALL").is_ok_and(|v| v == "1")
                        || creature_spawners.len() <= NPC_STREAM_THRESHOLD;
                    let stream_r2 = if upfront { stream_radius * stream_radius } else { -1.0 };
                    let mut immediate_spawners: Vec<&viewer::model::Spawner> = Vec::new();
                    let mut deferred_spawners: Vec<viewer::model::Spawner> = Vec::new();
                    for spawner in creature_spawners {
                        let near = !use_streaming
                            || upfront && arrival_at.is_none_or(|origin| {
                                Vec3::from(spawner.position).distance_squared(origin) <= stream_r2
                            });
                        if near {
                            immediate_spawners.push(spawner);
                        } else {
                            deferred_spawners.push(spawner.clone());
                        }
                    }
                    let mut area_looks: std::collections::HashMap<String, viewer_bodies::AreaLook> =
                        std::collections::HashMap::new();
                    // The worker's looks and decoded materials, when it read
                    // this area: only the looks it did not read are read here.
                    let mut ahead = look_prefetch
                        .as_deref_mut()
                        .filter(|p| p.area_id == id)
                        .map(|p| (std::mem::take(&mut p.looks), std::mem::take(&mut p.libraries), p.jobs));
                    let mut prefetched = 0;
                    let mut read_here = Vec::new();
                    if let Some((_, libraries, _)) = ahead.as_mut() {
                        for (mut made, count) in libraries.drain(..) {
                            look_library.absorb(&mut made);
                            prefetched += count;
                        }
                    }
                    for spawner in &immediate_spawners {
                        let early = ahead.as_mut().and_then(|(looks, _, _)| looks.remove(&spawner.name));
                        let answer = match early {
                            Some(answer) => answer,
                            None => {
                                read_here.push(spawner.name.clone());
                                viewer_bodies::read_area_look(&install, &catalog, spawner)
                            }
                        };
                        match answer {
                            Ok(look) => {
                                area_looks.insert(spawner.name.clone(), look);
                            }
                            Err(e) => game.log.push(format!("look {}: {e}", spawner.name)),
                        }
                    }
                    let jobs: Vec<_> = area_looks
                        .iter()
                        .filter(|(name, _)| ahead.is_none() || read_here.contains(name))
                        .flat_map(|(_, look)| look.material_jobs())
                        .collect();
                    prefetched +=
                        viewer_bodies::prefetch_look_materials(&install, &jobs, &mut look_library);
                    marks.mark("look materials");
                    let line = format!(
                        "looks: {} read ({} deferred for streaming), {prefetched} materials of {} decoded ahead of the dressing",
                        area_looks.len(),
                        deferred_spawners.len(),
                        jobs.len()
                    );
                    println!("{line}");
                    game.log.push(line);
                    let looks = !std::env::var("OPENHERO_NPC_LOOKS").is_ok_and(|v| v == "0");
                    let mut mesh_cache = viewer_bodies::OutfitMeshCache::default();
                    let mut empty_spawners = 0;
                    for spawner in &immediate_spawners {
                        // A humanoid whose head resolves wears its whole
                        // look, skinned to its own body type and playing its
                        // idle. Anything that cannot be dressed falls back to
                        // the stand-in below.
                        if looks
                            && viewer_bodies::dress_area_npc_cached(
                                &mut commands,
                                &mut game,
                                &install,
                                &catalog,
                                spawner,
                                area_looks.get(&spawner.name),
                                &mut sets,
                                &mut clip_names,
                                &mut placed_looks,
                                &mut aliases,
                                &mut look_library,
                                &mut mesh_cache,
                                &mut meshes,
                                &mut materials,
                                &mut images,
                            )
                        {
                            dressed += 1;
                            heads += 1;
                            continue;
                        }
                        // A marker spawner that spawns nothing has no body
                        // in the game, so it gets no stand-in either.
                        if catalog.spawns_nothing(&install, spawner) {
                            empty_spawners += 1;
                            continue;
                        }
                        game.log.push(format!(
                            "stand-in body: {} ({}) could not be dressed",
                            spawner.name, spawner.fqn
                        ));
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
                        let head_body_type = by_name
                            .get(spawner.name.as_str())
                            .map(|h| h.body_type.as_str());
                        let npc_anim = match head_body_type {
                            Some(bt)
                                if bt.starts_with("bm")
                                    && animation
                                        .as_deref()
                                        .is_some_and(|a| !a.folder.starts_with("bm")) =>
                            {
                                None
                            }
                            Some(bt)
                                if bt.starts_with("bf")
                                    && animation
                                        .as_deref()
                                        .is_some_and(|a| !a.folder.starts_with("bf")) =>
                            {
                                None
                            }
                            _ => animation.clone(),
                        };
                        spawn_area_npc(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            npc_anim,
                            spawner,
                            head,
                        );
                    }
                    marks.mark("npc looks");
                    game.log.push(format!(
                        "appearance: {heads} creature heads from the install, {dressed} of them wearing their whole look"
                    ));
                    println!(
                        "appearance: {} NPCs wear their whole look, skinned and playing their idle; {} more spawners placed one of them again",
                        dressed - aliases.len(),
                        aliases.len()
                    );
                    println!(
                        "appearance: {empty_spawners} marker spawner(s) spawn nothing and are not drawn"
                    );
                    commands.insert_resource(SpeakerAliases(aliases));
                    let mut upscale_pairs = look_library.upscale_pairs.clone();
                    upscale_pairs.extend(test_library.upscale_pairs.iter().cloned());
                    commands.insert_resource(CharacterUpscalePairs(upscale_pairs));
                    if !deferred_spawners.is_empty() {
                        commands.insert_resource(PendingAreaNpcs {
                            install: install.clone(),
                            catalog: catalog.clone(),
                            pending: deferred_spawners,
                            stream_radius,
                            looks_enabled: looks,
                            sets: sets.clone(),
                            shared_clip_names: clip_names.clone().map(std::sync::Arc::new),
                            clip_names: clip_names.clone(),
                            placed_looks,
                            look_library,
                            mesh_cache,
                            reading: Default::default(),
                            read: Default::default(),
                        });
                    }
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
            marks.mark("props and music");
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
            marks.mark("stages");
            info!("{}", marks.line(&format!("show_area({id})")));
            info!(
                "perf: show_area({id}) total {:.1} ms (models {:.1} ms, collision {:.1} ms, parts {:.1} ms, meshes+tangents {:.1} ms, {} unique models, {} parts)",
                show_started.elapsed().as_secs_f64() * 1000.0,
                models_ms,
                coll_ms,
                parts_ms,
                mesh_ms,
                n_models,
                total
            );
            commands.insert_resource(walk);
            commands.insert_resource(AreaMaterials {
                install,
                library,
                reported: 0,
                enabled: occlusion,
                draw_distance,
                prop_budget,
                decode_budget,
                counts: (0, 0, 0),
                cost: viewer::PassCost::default(),
                last_report: std::time::Instant::now(),
                decoding: Default::default(),
                decoded: Default::default(),
            });
        }
    }
}

/// `OPENHERO_SYNC_MATERIALS=1`: decode a prop's materials in the frame
/// that first sees it, as before the workers did it.
fn sync_materials() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("OPENHERO_SYNC_MATERIALS").is_ok_and(|v| v == "1"))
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
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
/// Streams one spatial chunk tier into and out of the ECS around `eye`.
/// Returns `true` if more chunks remain to be streamed on subsequent frames.
#[allow(clippy::too_many_arguments)]
fn stream_prop_tier(
    tier: &mut PropChunkTier,
    eye: Vec2,
    initial: bool,
    grey: &Handle<StandardMaterial>,
    defer_materials: bool,
    commands: &mut Commands,
    area: &mut Option<ResMut<AreaMaterials>>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
) -> bool {
    let cell = tier.cell_size;
    let load_r2 = tier.load_radius * tier.load_radius;
    let unload_r2 = tier.unload_radius * tier.unload_radius;
    let half_chunk = cell * 0.5;
    let chunk_dist_sq = |k: (i32, i32)| -> f32 {
        let cx = k.0 as f32 * cell + half_chunk;
        let cz = k.1 as f32 * cell + half_chunk;
        let dx = (eye.x - cx).abs().saturating_sub_f32(half_chunk);
        let dz = (eye.y - cz).abs().saturating_sub_f32(half_chunk);
        dx * dx + dz * dz
    };

    let to_unload: Vec<(i32, i32)> = tier
        .loaded
        .keys()
        .copied()
        .filter(|&k| chunk_dist_sq(k) > unload_r2)
        .collect();
    for key in to_unload {
        if let Some(entities) = tier.loaded.remove(&key) {
            for entity in entities {
                commands.entity(entity).despawn();
            }
        }
    }

    let min_x = ((eye.x - tier.load_radius) / cell).floor() as i32;
    let max_x = ((eye.x + tier.load_radius) / cell).floor() as i32;
    let min_z = ((eye.y - tier.load_radius) / cell).floor() as i32;
    let max_z = ((eye.y + tier.load_radius) / cell).floor() as i32;
    let mut to_load: Vec<((i32, i32), f32)> = Vec::new();
    for cx in min_x..=max_x {
        for cz in min_z..=max_z {
            let key = (cx, cz);
            if tier.loaded.contains_key(&key) || !tier.chunks.contains_key(&key) {
                continue;
            }
            let d2 = chunk_dist_sq(key);
            if d2 <= load_r2 {
                to_load.push((key, d2));
            }
        }
    }
    if to_load.is_empty() {
        return false;
    }
    to_load.sort_by(|a, b| a.1.total_cmp(&b.1));
    let cap = if initial { to_load.len() } else { 4 };
    let more_pending = to_load.len() > cap;
    for (key, _) in to_load.into_iter().take(cap) {
        let Some(blueprints) = tier.chunks.get(&key) else {
            continue;
        };
        let mut entities = Vec::with_capacity(blueprints.len());
        for bp in blueprints {
            let material = if defer_materials {
                grey.clone()
            } else if let (Some(name), Some(area)) = (&bp.material_name, area.as_deref_mut()) {
                area.library
                    .named(&area.install, name, materials, images)
                    .unwrap_or_else(|| grey.clone())
            } else {
                grey.clone()
            };
            let mut spawned = commands.spawn((
                Mesh3d(bp.mesh.clone()),
                MeshMaterial3d(material),
                bp.transform,
                Visibility::Hidden,
                AreaProp {
                    bounds: bp.bounds,
                    occluder: bp.occluder,
                },
            ));
            if let Some(aabb) = bp.aabb {
                spawned.insert((aabb, bevy::camera::visibility::NoAutoAabb));
            }
            if let Some(range) = &bp.lod_range {
                spawned.insert(range.clone());
            }
            let tiny_clutter = bp
                .aabb
                .is_some_and(|aabb| aabb.half_extents.length() < 0.30);
            if bp.no_shadow_caster || tiny_clutter {
                spawned.insert(bevy::light::NotShadowCaster);
            }
            if defer_materials && let Some(name) = &bp.material_name {
                spawned.insert(Reveal(name.clone()));
            }
            entities.push(spawned.id());
        }
        tier.loaded.insert(key, entities);
    }
    more_pending
}

/// Streams XZ chunks of static area props into and out of the ECS around the
/// camera so large hubs and outdoor planets keep only nearby props alive.
fn stream_prop_chunks(
    mut commands: Commands,
    camera: Query<&Transform, With<MainCamera>>,
    mut chunks: Option<ResMut<PropChunks>>,
    mut area: Option<ResMut<AreaMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let _slow = SlowSystem::new("stream_prop_chunks");
    let (Ok(cam), Some(chunks)) = (camera.single(), chunks.as_deref_mut()) else {
        return;
    };
    let eye = Vec2::new(cam.translation.x, cam.translation.z);
    let initial = chunks.last_eye.is_none();
    if !initial && chunks.last_eye.is_some_and(|prev| prev.distance_squared(eye) < 64.0) {
        return;
    }
    chunks.last_eye = Some(eye);
    let grey = chunks.grey.clone();
    let defer_materials = chunks.defer_materials;
    let more_regular = stream_prop_tier(
        &mut chunks.regular,
        eye,
        initial,
        &grey,
        defer_materials,
        &mut commands,
        &mut area,
        &mut materials,
        &mut images,
    );
    let more_large = stream_prop_tier(
        &mut chunks.large,
        eye,
        initial,
        &grey,
        defer_materials,
        &mut commands,
        &mut area,
        &mut materials,
        &mut images,
    );
    if more_regular || more_large {
        chunks.last_eye = None;
    }
}

trait ClampSubF32 {
    fn saturating_sub_f32(self, rhs: f32) -> f32;
}
impl ClampSubF32 for f32 {
    #[inline]
    fn saturating_sub_f32(self, rhs: f32) -> f32 {
        (self - rhs).max(0.0)
    }
}

fn occlude(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut area: Option<ResMut<AreaMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    camera: Query<(&Transform, &Projection), With<MainCamera>>,
    mut props: Query<(Entity, &AreaProp, &mut Visibility, Option<&Reveal>)>,
    mut keep: Local<Vec<bool>>,
    mut boxes: Local<Vec<Box3>>,
    mut occluder_boxes: Local<Vec<(Box3, Option<Occluder>)>>,
    mut to_reveal: Local<Vec<(Entity, f32)>>,
    mut last_view: Local<Option<([f32; 3], [f32; 4], f32, f32, usize)>>,
    mut had_pending_reveals: Local<bool>,
    mut last_occluder_count: Local<usize>,
    // What holds up each prop, for the props as they stand (keyed by which
    // entities are streamed in).
    mut held: Local<(u64, Vec<Vec<u32>>)>,
    mut grid_buf: Local<Option<Occlusion>>,
) {
    let _slow = SlowSystem::new("occlude");
    let started = std::time::Instant::now();
    let (Ok((transform, projection)), Some(area)) = (camera.single(), area.as_mut()) else {
        return;
    };
    // The options' prop detail, unless `OPENHERO_PROP_BUDGET` sets it. A
    // change chooses the props again at once.
    let budget = viewer::prop_budget_override().unwrap_or_else(|| game.menu.gameplay.prop_budget());
    if budget != area.prop_budget {
        area.prop_budget = budget;
        *last_view = None;
    }
    if !area.enabled && area.draw_distance <= 0.0 && area.prop_budget == 0 {
        return;
    }
    let Projection::Perspective(perspective) = projection else {
        return;
    };
    let eye = transform.translation.to_array();
    let rotation = transform.rotation;
    let prop_count = props.iter().len();
    let view_key = (
        eye,
        rotation.to_array(),
        perspective.fov,
        perspective.aspect_ratio,
        prop_count,
    );
    let camera_unchanged = last_view.is_some_and(|prev| {
        prev.4 == view_key.4
            && prev.2 == view_key.2
            && prev.3 == view_key.3
            && (Vec3::from_array(prev.0) - transform.translation).length_squared() < 0.25
            && Vec4::from_array(prev.1)
                .dot(Vec4::from_array(view_key.1))
                .abs()
                > 0.999
    });
    if camera_unchanged && !*had_pending_reveals {
        return;
    }
    *last_view = Some(view_key);

    let view = View {
        eye,
        right: (rotation * Vec3::X).to_array(),
        up: (rotation * Vec3::Y).to_array(),
        forward: (rotation * Vec3::NEG_Z).to_array(),
        fov_y: perspective.fov.to_degrees(),
        aspect: perspective.aspect_ratio,
    };

    to_reveal.clear();
    let (mut hidden, mut in_view, mut away) = (0, 0, 0);
    let occluder_count;

    if camera_unchanged {
        occluder_count = *last_occluder_count;
        for (entity, prop, visibility, reveal) in &props {
            match *visibility {
                Visibility::Hidden => hidden += 1,
                _ => {
                    in_view += 1;
                    if reveal.is_some() {
                        to_reveal.push((entity, prop.bounds.distance_sq(eye)));
                    }
                }
            }
        }
    } else {
        boxes.clear();
        boxes.extend(props.iter().map(|(_, prop, _, _)| prop.bounds));
        // Rebuilt only when props stream in or out.
        let key = props.iter().fold(boxes.len() as u64, |h, (entity, _, _, _)| {
            (h ^ entity.to_bits()).wrapping_mul(0x100_0000_01b3)
        });
        if held.0 != key || held.1.len() != boxes.len() {
            let started = std::time::Instant::now();
            *held = (key, swtor_world::occlusion::supports(&boxes));
            if viewer_bodies::hitch_log() {
                eprintln!(
                    "occlude: support links for {} props in {:.1} ms",
                    boxes.len(),
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
        }
        PropBudget {
            draw_distance: area.draw_distance,
            max_visible: area.prop_budget,
        }
        .select_supported(eye, &boxes, &held.1, &mut keep);

        let mut grid = if area.enabled {
            let g = match grid_buf.as_mut() {
                Some(g) => {
                    g.reset(view, swtor_world::occlusion::COLUMNS);
                    g
                }
                None => grid_buf.insert(Occlusion::new(view, swtor_world::occlusion::COLUMNS)),
            };
            // Only a prop covering a good part of the frame can hide anything worth
            // the work, and only the biggest of those are rastered. `tor occlusion`
            // chooses with the same function, so it names the same structures.
            occluder_boxes.clear();
            occluder_boxes.extend(
                props
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| keep[*i])
                    .map(|(_, (_, prop, _, _))| (prop.bounds, prop.occluder)),
            );
            for at in swtor_world::occlusion::occluders_in_frame(&view, &occluder_boxes) {
                if let Some(occluder) = occluder_boxes[at].1 {
                    g.add(&occluder);
                }
            }
            Some(g)
        } else {
            None
        };
        occluder_count = grid.as_ref().map_or(0, |g| g.occluders());
        *last_occluder_count = occluder_count;

        for (idx, (entity, prop, mut visibility, reveal)) in props.iter_mut().enumerate() {
            if !keep[idx] {
                hidden += 1;
                if *visibility != Visibility::Hidden {
                    *visibility = Visibility::Hidden;
                }
                continue;
            }
            let sight = grid
                .as_mut()
                .map_or(Sight::Visible, |g| g.sight(&prop.bounds));
            match sight {
                Sight::Hidden => {
                    hidden += 1;
                    if *visibility != Visibility::Hidden {
                        *visibility = Visibility::Hidden;
                    }
                }
                Sight::Visible => {
                    in_view += 1;
                    if *visibility != Visibility::Inherited {
                        *visibility = Visibility::Inherited;
                    }
                    if reveal.is_some() {
                        to_reveal.push((entity, prop.bounds.distance_sq(eye)));
                    }
                }
                Sight::OutOfFrame => {
                    away += 1;
                    if *visibility != Visibility::Inherited {
                        *visibility = Visibility::Inherited;
                    }
                }
            }
        }
    }

    let AreaMaterials {
        install,
        library,
        reported,
        enabled,
        decode_budget,
        counts,
        cost,
        last_report,
        decoding: decoding_tasks,
        decoded: decoded_names,
        ..
    } = &mut **area;
    // Materials the workers have finished: their maps join the library.
    let finished: Vec<String> = decoding_tasks
        .iter_mut()
        .filter_map(|(name, task)| {
            bevy::tasks::block_on(bevy::tasks::poll_once(task)).map(|mut made| {
                library.absorb(&mut made);
                name.clone()
            })
        })
        .collect();
    for name in finished {
        decoding_tasks.remove(&name);
        decoded_names.insert(name);
    }
    let remaining_after_budget = *decode_budget > 0 && to_reveal.len() > *decode_budget;
    if remaining_after_budget {
        to_reveal.select_nth_unstable_by(*decode_budget - 1, |a, b| a.1.total_cmp(&b.1));
        to_reveal.truncate(*decode_budget);
    }
    *had_pending_reveals = remaining_after_budget;
    let mut decoded = false;
    let mut decoding = std::time::Duration::ZERO;
    let mut decoded_maps = 0;
    const FRAME_DECODE_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);
    for idx in 0..to_reveal.len() {
        let entity = to_reveal[idx].0;
        let Ok((_, _, _, Some(Reveal(name)))) = props.get(entity) else {
            continue;
        };
        let name = name.clone();
        // Not decoded yet: a worker decodes its maps, and the prop stays as
        // it is until then (`OPENHERO_SYNC_MATERIALS=1` decodes here, as
        // before).
        if !decoded_names.contains(&name) && !sync_materials() {
            if !decoding_tasks.contains_key(&name) && decoding_tasks.len() < 24 {
                let (install, wanted) = (install.clone(), name.clone());
                decoding_tasks.insert(
                    name.clone(),
                    bevy::tasks::AsyncComputeTaskPool::get()
                        .spawn(async move { viewer::materials::decode_named_maps(&install, &wanted) }),
                );
            }
            *had_pending_reveals = true;
            continue;
        }
        let before = library.textures_read();
        let look = std::time::Instant::now();
        if let Some(material) = library.named(install, &name, &mut materials, &mut images) {
            if library.is_vegetation(&material) {
                commands
                    .entity(entity)
                    .insert(viewer::vegetation::VegetationMesh);
            }
            commands.entity(entity).insert(MeshMaterial3d(material));
        }
        decoding += look.elapsed();
        decoded_maps += library.textures_read() - before;
        commands.entity(entity).remove::<Reveal>();
        decoded = true;
        if decoding >= FRAME_DECODE_BUDGET && idx + 1 < to_reveal.len() {
            *had_pending_reveals = true;
            break;
        }
    }
    if decoded && library.textures_read() != *reported {
        *reported = library.textures_read();
        log_line(&mut game, "materials: ", library.report());
    }
    if *enabled {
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
                cost.line(hidden, in_view, away, occluder_count),
            );
        }
    }
}

/// Switches distant `.hms` terrain tiles to their coarser LOD mesh and hides
/// tiles beyond the outdoor terrain draw distance.
fn update_terrain_lod(
    camera: Query<&Transform, With<MainCamera>>,
    mut tiles: Query<(&mut TerrainTile, &mut Mesh3d, &mut Visibility)>,
    mut last_eye: Local<Option<Vec3>>,
) {
    let _slow = SlowSystem::new("update_terrain_lod");
    let Ok(cam) = camera.single() else {
        return;
    };
    if tiles.is_empty() {
        return;
    }
    let eye = cam.translation;
    if last_eye.is_some_and(|prev| prev.distance_squared(eye) < 16.0) {
        return;
    }
    *last_eye = Some(eye);
    let max_dist = terrain_draw_distance();
    let max_dist_sq = if max_dist > 0.0 {
        Some(max_dist * max_dist)
    } else {
        None
    };
    const COARSE_LOD_DIST_SQ: f32 = 100.0 * 100.0;
    let eye_arr = eye.to_array();
    for (mut tile, mut mesh, mut vis) in &mut tiles {
        let d2 = tile.bounds.distance_sq(eye_arr);
        let visible = max_dist_sq.is_none_or(|limit| d2 <= limit);
        let wanted_vis = if visible {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != wanted_vis {
            *vis = wanted_vis;
        }
        if !visible {
            continue;
        }
        let want_coarse = d2 > COARSE_LOD_DIST_SQ && tile.coarse.is_some();
        if want_coarse != tile.using_coarse {
            if let Some(coarse) = tile.coarse.as_ref().filter(|_| want_coarse) {
                mesh.0 = coarse.clone();
            } else {
                mesh.0 = tile.fine.clone();
            }
            tile.using_coarse = want_coarse;
        }
    }
}

/// Streams deferred creature spawners into the scene as the player approaches
/// them, dressing at most a small budget per frame so large hubs and planets
/// stay smooth while walking.
#[allow(clippy::too_many_arguments)]
fn stream_area_npcs(
    mut commands: Commands,
    mut game: ResMut<Game>,
    walk: Option<Res<Walk>>,
    camera: Query<&Transform, With<MainCamera>>,
    mut pending: Option<ResMut<PendingAreaNpcs>>,
    mut speaker_aliases: Option<ResMut<SpeakerAliases>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let _slow = SlowSystem::new("stream_area_npcs");
    let Some(pending) = pending.as_deref_mut() else {
        return;
    };
    if pending.pending.is_empty() {
        return;
    }
    let origin = if let Some(walk) = walk.as_deref() {
        viewer::area_to_bevy(walk.motion.feet)
    } else if let Ok(cam) = camera.single() {
        cam.translation
    } else {
        return;
    };
    let r2 = pending.stream_radius * pending.stream_radius;
    let mut ready_indices: Vec<(usize, f32)> = pending
        .pending
        .iter()
        .enumerate()
        .filter_map(|(idx, s)| {
            let d2 = Vec3::from(s.position).distance_squared(origin);
            (d2 <= r2).then_some((idx, d2))
        })
        .collect();
    if ready_indices.is_empty() {
        return;
    }
    ready_indices.sort_by(|a, b| a.1.total_cmp(&b.1));
    // One a frame: with its look read on a worker, dressing an NPC still
    // costs 30-50 ms (its meshes, images and handles), so two a frame
    // doubled the hitch.
    const MAX_PER_FRAME: usize = 1;
    const BUDGET: std::time::Duration = std::time::Duration::from_millis(6);
    let started = std::time::Instant::now();
    let mut to_remove: Vec<usize> = Vec::new();
    let mut fallback_aliases = std::collections::HashMap::new();
    let aliases_map = speaker_aliases
        .as_deref_mut()
        .map(|a| &mut a.0)
        .unwrap_or(&mut fallback_aliases);
    let PendingAreaNpcs {
        install,
        catalog,
        pending: list,
        looks_enabled,
        sets,
        clip_names,
        shared_clip_names,
        placed_looks,
        look_library,
        mesh_cache,
        reading,
        read,
        ..
    } = pending;
    // Finished reads: their materials join the library.
    let done: Vec<String> = reading
        .iter_mut()
        .filter_map(|(name, task)| {
            bevy::tasks::block_on(bevy::tasks::poll_once(task)).map(|made| {
                look_library.absorb_with_images(
                    made.libraries.into_iter().map(|(lib, _)| lib).collect(),
                    made.images,
                );
                look_library.add_prepared(made.skins);
                if let Some((body, set, names)) = made.body {
                    if clip_names.is_none() {
                        *clip_names = Some((*names).clone());
                        *shared_clip_names = Some(names);
                    }
                    match set {
                        Ok(set) => {
                            sets.entry(body).or_insert(Some(std::sync::Arc::new(set)));
                        }
                        // Left for `body_set`, which logs why.
                        Err(_) => {}
                    }
                }
                read.insert(name.clone(), made.look);
                name.clone()
            })
        })
        .collect();
    for name in done {
        reading.remove(&name);
    }
    // The nearest NPCs whose look is not read yet: start their reads.
    if *looks_enabled && !sync_materials() {
        for (idx, _) in ready_indices.iter().take(8) {
            let spawner = &list[*idx];
            if read.contains_key(&spawner.name) || reading.contains_key(&spawner.name) || reading.len() >= 3 {
                continue;
            }
            let (install, catalog, spawner) = (install.clone(), catalog.clone(), spawner.clone());
            let known: std::collections::HashSet<String> = sets.keys().cloned().collect();
            let names = shared_clip_names.clone();
            reading.insert(
                spawner.name.clone(),
                bevy::tasks::AsyncComputeTaskPool::get().spawn(async move {
                    let look = viewer_bodies::read_area_look(&install, &catalog, &spawner);
                    let jobs: Vec<_> = look.as_ref().map(|l| l.material_jobs()).unwrap_or_default();
                    let libraries = viewer_bodies::decode_look_materials(&install, &jobs);
                    let skins = look
                        .as_ref()
                        .map(|l| viewer_bodies::prepare_look_skins(&install, l))
                        .unwrap_or_default();
                    let maps: Vec<_> = libraries.iter().flat_map(|(lib, _)| lib.maps()).collect();
                    let images = viewer::materials::prebuild_images(&maps);
                    let body = look
                        .as_ref()
                        .ok()
                        .map(|l| l.outfit.body_type.clone())
                        .filter(|body| !known.contains(body))
                        .map(|body| {
                            let names = names.unwrap_or_else(|| {
                                std::sync::Arc::new(swtor_world::clips::game_clip_names(&install))
                            });
                            let set = viewer_bodies::body_type_set(&install, &names, &body);
                            (body, set, names)
                        });
                    NpcLookRead { look, libraries, skins, images, body }
                }),
            );
        }
    }
    for (idx, _) in ready_indices.into_iter().take(8) {
        if to_remove.len() >= MAX_PER_FRAME {
            break;
        }
        let spawner = &list[idx];
        // Its look is still being read: dressed in a later frame.
        let early = read.get(&spawner.name).and_then(|r| r.as_ref().ok());
        if *looks_enabled && !sync_materials() && !read.contains_key(&spawner.name) {
            continue;
        }
        let dressed = *looks_enabled
            && viewer_bodies::dress_area_npc_cached(
                &mut commands,
                &mut game,
                install,
                catalog,
                spawner,
                early,
                sets,
                clip_names,
                placed_looks,
                aliases_map,
                look_library,
                mesh_cache,
                &mut meshes,
                &mut materials,
                &mut images,
            );
        if !dressed && !catalog.spawns_nothing(install, spawner) {
            spawn_area_npc(
                &mut commands,
                &mut meshes,
                &mut materials,
                None,
                spawner,
                None,
            );
        }
        to_remove.push(idx);
        if started.elapsed() >= BUDGET {
            break;
        }
    }
    to_remove.sort_unstable_by(|a, b| b.cmp(a));
    for idx in to_remove {
        list.swap_remove(idx);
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
                    .with_rotation(viewer::model::npc_spawn_rotation(spawner.rotation)),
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

// The gesture timings (crossfade, hold, release and the pose snapshot's fade)
// are in `data/tuning/animation.txt` (`viewer::tune::Animation`).

// How far the chest turns to aim is `aim_limit_degrees` in
// `data/tuning/animation.txt`.

/// Builds what every run needs before an area is chosen: the main camera
/// with the settings that do not depend on the area, the HUD and the
/// crosshair. The area's own lighting is added to the camera by [`setup`].
fn setup_base(
    tune: Res<Tuned<Lighting>>,
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    mut images: ResMut<Assets<Image>>,
) {
    let started = std::time::Instant::now();
    commands.spawn((
        Camera3d::default(),
        bevy::camera::visibility::RenderLayers::from_layers(&[0, 2]),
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
        bevy::render::view::ColorGrading {
            global: bevy::render::view::ColorGradingGlobal {
                post_saturation: tune.saturation.clamp(0.0, 2.0),
                ..default()
            },
            ..default()
        },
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
        Transform::from_xyz(0.0, 3.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
        MainCamera,
    ));
    let install = open_or_shared_install(&mut commands, shared_install.as_deref());
    // The record catalog takes seconds to build and every area needs it:
    // start it now, on a worker, while the picker or the loading screen is
    // up (`CatalogBuild`).
    if let Some(install) = &install {
        start_catalog_build(&mut commands, install.clone());
    }
    // The run's clips and skeleton likewise (`viewer_bodies::prepare_clips`).
    commands.insert_resource(ClipsBuild(
        bevy::tasks::AsyncComputeTaskPool::get().spawn(async { viewer_bodies::prepare_clips() }),
    ));
    let art = hud::uiart::load_with_install(install.as_deref(), &mut images);
    info!(
        "perf: setup_base (uiart) took {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    if art.is_empty() {
        eprintln!("hud: the game's interface pictures were not read; drawing the flat panels");
    } else {
        eprintln!("hud: {} interface pictures from the game", art.len());
    }
    hud::spawn(&mut commands, &mut images, &art);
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

/// Builds a wider near-cascade configuration for directional lights so shadows
/// stay solid well past the player instead of thinning or vanishing a few metres
/// ahead of the third-person camera.
fn directional_shadow_cascades() -> bevy::light::CascadeShadowConfig {
    bevy::light::CascadeShadowConfigBuilder {
        num_cascades: 2,
        minimum_distance: 0.1,
        first_cascade_far_bound: 25.0,
        maximum_distance: 90.0,
        overlap_proportion: 0.2,
    }
    .build()
}

// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments)]
fn setup(
    tune: Res<Tuned<Lighting>>,
    mut commands: Commands,
    game: Res<Game>,
    area_play: Option<Res<AreaPlay>>,
    lighting: Option<Res<AreaLighting>>,
    animation: Option<Res<AnimationSet>>,
    camera: Single<Entity, With<MainCamera>>,
    mut clear_color: ResMut<ClearColor>,
    mut cluster_settings: Option<ResMut<GlobalClusterSettings>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Areas like player ships and stations place 100+ point lights, which can
    // overflow the default 1024 Z-slice cluster capacity on the first frames.
    if let Some(settings) = cluster_settings.as_deref_mut()
        && let Some(gpu) = settings.gpu_clustering.as_mut()
    {
        gpu.initial_z_slice_list_capacity = gpu.initial_z_slice_list_capacity.max(4096);
    }
    let area_mode = area_play.is_some();
    // The practice arena and outdoor areas stand under a daytime sky; indoor
    // rooms below turn it dark again.
    clear_color.0 = Color::srgb(0.52, 0.62, 0.72);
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
    let camera = camera.entity();
    commands.entity(camera).insert(ambient);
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
            let cascade_config = directional_shadow_cascades();
            for (slot, light) in room.lights.iter().enumerate() {
                commands.spawn((
                    DirectionalLight {
                        color: light.colour,
                        illuminance: light.illuminance,
                        // Cast soft shadows from the primary upper light so the
                        // player and companions ground cleanly on the deck.
                        shadow_maps_enabled: light.shadows || slot == 0,
                        shadow_depth_bias: 0.015,
                        shadow_normal_bias: 0.6,
                        ..default()
                    },
                    cascade_config.clone(),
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
            commands.spawn((
                DirectionalLight {
                    color: Color::srgb(1.0, 0.96, 0.91),
                    illuminance: 180.0 * light_scale(),
                    shadow_maps_enabled: false,
                    ..default()
                },
                light_transform(Vec3::new(0.45, 0.50, 0.72)),
                viewer_lighting::CharacterKeyLight,
            ));
        }
        None => {
            commands.spawn((
                DirectionalLight {
                    illuminance: tune.arena_sun * light_scale(),
                    shadow_maps_enabled: true,
                    shadow_depth_bias: 0.015,
                    shadow_normal_bias: 0.6,
                    ..default()
                },
                directional_shadow_cascades(),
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
            let falloff_scale = lamp
                .penumbra
                .unwrap_or_else(|| viewer_lighting::falloff_inner_scale(lamp.falloff.as_deref()));
            let outer_raw = lamp.cone_angle.unwrap_or(tune.lamp_outer_angle);
            let (inner_angle, outer_angle) = viewer_lighting::lamp_cone(
                (tune.lamp_inner_angle * falloff_scale).min(outer_raw),
                outer_raw,
            );
            commands.spawn((
                SpotLight {
                    color: Color::srgb(lamp.colour[0], lamp.colour[1], lamp.colour[2]),
                    intensity: 0.0,
                    range: lamp.range,
                    inner_angle,
                    outer_angle,
                    radius: 0.15,
                    shadow_maps_enabled: false,
                    shadow_depth_bias: 0.015,
                    shadow_normal_bias: 0.8,
                    ..default()
                },
                Transform::from_translation(Vec3::from(lamp.position)).with_rotation(turn),
                Visibility::Hidden,
                RoomLamp {
                    room: lamp.room.to_ascii_lowercase(),
                    strength: lamp.intensity * lamp.secondary_intensity * reach_scale,
                    falloff_inner_scale: falloff_scale,
                    authored_outer_angle: lamp.cone_angle,
                    fade: 0.0,
                    target_fade: 0.0,
                },
            ));
        }
        // Spawn dynamic `_fxLightList` point lights declared by area
        // `\engine\fxplaceable.fxp` nodes (torches, braziers, holo consoles).
        for fx_light in &lighting.fx_lights {
            let base_intensity =
                (fx_light.intensity * 180_000.0 * lamp_light()).clamp(5_000.0, 2_500_000.0);
            commands.spawn((
                PointLight {
                    color: Color::srgb(fx_light.colour[0], fx_light.colour[1], fx_light.colour[2]),
                    intensity: 0.0,
                    range: fx_light.range,
                    radius: 0.2,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(Vec3::from(fx_light.position)),
                Visibility::Hidden,
                viewer_lighting::FxAreaLamp {
                    room: fx_light.room.clone(),
                    base_intensity,
                    fade: 0.0,
                },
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
}

/// The light levels a room's profile is turned into are in
/// `data/tuning/lighting.txt` (`viewer::tune::Lighting`), so they can be
/// changed while the viewer runs.
use viewer::tune::{Lighting, Tunable, Tuned};

/// Pairs of 1x and 2x texture handles for the player and NPCs so conversations
/// can swap in 2x upscaled textures and restore 1x when the conversation ends.
#[derive(Resource, Default)]
struct CharacterUpscalePairs(Vec<viewer::materials::UpscalePair>);

/// Texture swaps for the current upscale mode, keyed by the texture to
/// replace.
type TextureSwaps = std::collections::HashMap<AssetId<Image>, Handle<Image>>;

fn wants_swap(mat: &StandardMaterial, swaps: &TextureSwaps) -> bool {
    [&mat.base_color_texture, &mat.normal_map_texture]
        .into_iter()
        .any(|tex| tex.as_ref().is_some_and(|h| swaps.contains_key(&h.id())))
}

fn swap_textures(mat: &mut StandardMaterial, swaps: &TextureSwaps) {
    for tex in [&mut mat.base_color_texture, &mut mat.normal_map_texture] {
        if let Some(h) = tex
            && let Some(to) = swaps.get(&h.id())
        {
            *h = to.clone();
        }
    }
}

/// Changes only the assets that `differs` picks and returns how many.
/// `Assets::iter_mut` would flag every asset as modified, so the render
/// world re-prepares all of them and the collection reads as changed again
/// next frame.
fn set_where<A: Asset>(
    assets: &mut ResMut<Assets<A>>,
    differs: impl Fn(&A) -> bool,
    mut apply: impl FnMut(&mut A),
) -> usize {
    let ids: Vec<AssetId<A>> = assets
        .iter()
        .filter(|(_, a)| differs(a))
        .map(|(id, _)| id)
        .collect();
    for &id in &ids {
        if let Some(mut a) = assets.get_mut(id) {
            apply(&mut a);
        }
    }
    ids.len()
}

/// Updates the opt-in conversation CAS sharpen uniform and 2x texture swaps
/// across player and NPC materials when entering or leaving conversations.
#[allow(clippy::too_many_arguments)]
fn sync_character_texture_options(
    game: Res<Game>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    mut creator: Option<ResMut<creator::CreatorScreen>>,
    mut pairs: Option<ResMut<CharacterUpscalePairs>>,
    mut images: ResMut<Assets<Image>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut skins: ResMut<Assets<viewer::skin::SkinMaterial>>,
    mut hairs: ResMut<Assets<viewer::hair::HairMaterial>>,
    mut garments: ResMut<Assets<viewer::garment::GarmentMaterial>>,
    mut upscaled_cache: Local<std::collections::HashMap<AssetId<Image>, Handle<Image>>>,
    mut last_sharpen: Local<Option<f32>>,
    mut last_upscale: Local<Option<bool>>,
) {
    if let Some(builder) = builder.as_deref_mut()
        && !builder.library.upscale_pairs.is_empty()
        && let Some(pairs) = pairs.as_deref_mut()
    {
        pairs.0.append(&mut builder.library.upscale_pairs);
        *last_upscale = None;
    }
    if let Some(creator) = creator.as_deref_mut()
        && !creator.library.upscale_pairs.is_empty()
        && let Some(pairs) = pairs.as_deref_mut()
    {
        pairs.0.append(&mut creator.library.upscale_pairs);
        *last_upscale = None;
    }

    let in_closeup = game.talk.is_some() || game.creating;
    let sharpen_on = (in_closeup && game.menu.subtitle.conversation_sharpen)
        || std::env::var_os("OPENHERO_CHAR_SHARPEN").is_some_and(|v| v == "1");
    let target = if sharpen_on { 0.65 } else { 0.0 };
    if *last_sharpen != Some(target)
        || skins.is_changed()
        || hairs.is_changed()
        || garments.is_changed()
    {
        *last_sharpen = Some(target);
        set_where(
            &mut skins,
            |m| m.extension.sharpen != target,
            |m| m.extension.sharpen = target,
        );
        set_where(
            &mut hairs,
            |m| m.extension.sharpen != target,
            |m| m.extension.sharpen = target,
        );
        set_where(
            &mut garments,
            |m| m.extension.sharpen != target,
            |m| m.extension.sharpen = target,
        );
    }

    let upscale_active = (in_closeup && game.menu.subtitle.character_upscale_2x)
        || std::env::var_os("OPENHERO_CHAR_UPSCALE").is_some_and(|v| v == "1");
    if let Some(pairs) = pairs.as_deref_mut()
        && (*last_upscale != Some(upscale_active)
            || skins.is_changed()
            || hairs.is_changed()
            || garments.is_changed())
    {
        if upscale_active {
            let mut ensure_2x = |h1: &Handle<Image>| -> Option<Handle<Image>> {
                if let Some(cached) = upscaled_cache.get(&h1.id()) {
                    return Some(cached.clone());
                }
                let src = images.get(h1)?;
                let up = viewer::materials::upscale_image_2x(src)?;
                let h2 = images.add(up);
                upscaled_cache.insert(h1.id(), h2.clone());
                Some(h2)
            };
            for pair in &mut pairs.0 {
                if pair.base_2x.is_none()
                    && let Some(h1) = &pair.base_1x
                {
                    pair.base_2x = ensure_2x(h1);
                }
                if pair.normal_2x.is_none()
                    && let Some(n1) = &pair.normal_1x
                {
                    pair.normal_2x = ensure_2x(n1);
                }
            }
        }
        let changed_mode = *last_upscale != Some(upscale_active);
        *last_upscale = Some(upscale_active);
        let swaps: TextureSwaps = pairs
            .0
            .iter()
            .flat_map(|p| [(&p.base_1x, &p.base_2x), (&p.normal_1x, &p.normal_2x)])
            .filter_map(|(one, two)| {
                let (one, two) = (one.as_ref()?, two.as_ref()?);
                Some(if upscale_active {
                    (one.id(), two.clone())
                } else {
                    (two.id(), one.clone())
                })
            })
            .collect();
        let mut swapped = 0usize;
        if !swaps.is_empty() {
            swapped += set_where(
                &mut standard,
                |m| wants_swap(m, &swaps),
                |m| swap_textures(m, &swaps),
            );
            swapped += set_where(
                &mut skins,
                |m| wants_swap(&m.base, &swaps),
                |m| swap_textures(&mut m.base, &swaps),
            );
            swapped += set_where(
                &mut hairs,
                |m| wants_swap(&m.base, &swaps),
                |m| swap_textures(&mut m.base, &swaps),
            );
            swapped += set_where(
                &mut garments,
                |m| wants_swap(&m.base, &swaps),
                |m| swap_textures(&mut m.base, &swaps),
            );
        }
        if changed_mode && swapped > 0 {
            println!(
                "character 2x upscale: swapped {swapped} material(s) to {}",
                if upscale_active { "2x" } else { "1x" }
            );
        }
    }
}

/// Tells the room lighting where to judge the room from this frame: always
/// the player's position (using the cutscene pose while a cutscene holds them,
/// and otherwise the player unit). Using the player rather than the cutscene
/// camera's `shot.eye` prevents tight reverse-angle shots from drifting across
/// room bounds and snapping the lighting to an adjacent room.
fn light_focus(
    game: Res<Game>,
    cutscene: Res<CutsceneState>,
    creating: Option<Res<creator::CreatorScreen>>,
    mut focus: ResMut<LightFocus>,
    mut studio: ResMut<viewer_lighting::StudioLighting>,
) {
    studio.active = creating.is_some();
    if let Some(screen) = creating.as_deref() {
        studio.facing = screen.yaw;
    }
    let in_cutscene = cutscene.player_pose.is_some()
        || game
            .talk
            .as_ref()
            .and_then(|t| t.director.as_ref())
            .and_then(|d| d.shot)
            .is_some();
    let player_pos = cutscene.player_pose.map(|pose| Vec3::from(pose.position)).or_else(|| {
        game.world
            .units
            .iter()
            .find(|u| u.id == PLAYER)
            .map(|player| viewer::to_bevy(player.position))
    });
    focus.0 = player_pos.map(|pos| (pos, in_cutscene));
}

/// Scrolls and rotates `uv_transform` on all `AnimatedUV` displays and holograms.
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
    for anim in &area.library.animated {
        if let Some(mut mat) = materials.get_mut(&anim.handle) {
            let offset = Vec2::new(
                (anim.scroll.x * elapsed).fract(),
                (anim.scroll.y * elapsed).fract(),
            );
            let scale = bevy::math::Affine2::from_scale(anim.scale);
            let translate = bevy::math::Affine2::from_translation(offset);
            mat.uv_transform = if anim.rotation_speed.abs() > 1e-5 {
                let to_origin = bevy::math::Affine2::from_translation(-anim.pivot);
                let rot = bevy::math::Affine2::from_angle(anim.rotation_speed * elapsed);
                let from_origin = bevy::math::Affine2::from_translation(anim.pivot);
                translate * from_origin * rot * to_origin * scale
            } else {
                translate * scale
            };
        }
    }
}

// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments)]
fn read_input(
    mut game: ResMut<Game>,
    (picker, main_menu): (
        Option<Res<viewer::chooser::Picker>>,
        Option<Res<main_menu::MainMenuState>>,
    ),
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
    (motion, scroll): (
        Res<AccumulatedMouseMotion>,
        Res<bevy::input::mouse::AccumulatedMouseScroll>,
    ),
    pads: Query<&Gamepad>,
    time: Res<Time>,
) {
    let g = &mut *game;
    if main_menu.as_deref().is_some_and(|m| m.open && !m.in_prefs) {
        return;
    }
    // The mouse wheel zooms the camera, as in SWTOR, unless the cursor is
    // over the HUD (which scrolls its own lists and the minimap's zoom).
    if scroll.delta.y != 0.0 && !g.hud_pointer && !g.menu.open && g.talk.is_none() {
        let tuned = viewer::tune::Movement::current();
        let notches = match scroll.unit {
            bevy::input::mouse::MouseScrollUnit::Line => scroll.delta.y,
            bevy::input::mouse::MouseScrollUnit::Pixel => scroll.delta.y / 100.0,
        };
        let step = (1.0 + tuned.camera_zoom_step.max(0.0)).powf(-notches);
        g.zoom_target = (g.zoom_target * step).clamp(
            tuned.camera_zoom_min.max(0.0),
            tuned.camera_zoom_max.max(tuned.camera_zoom_min),
        );
    }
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
    if g.flash_prefs_open {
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
        g.orbit = false;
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
        // A click on the SWTOR HUD is the HUD's, not an attack or a turn.
        if mouse.just_pressed(b) && !g.hud_pointer {
            g.mapper.press(Source::Mouse(i));
        }
        if mouse.just_released(b) {
            g.mapper.release(Source::Mouse(i));
        }
    }
    let axis =
        |a: KeyCode, b: KeyCode| keys.pressed(b) as i32 as f32 - keys.pressed(a) as i32 as f32;
    // In the classic camera the keys steer the way SWTOR's do (`play::steer`):
    // W and S move along the facing, A and D turn, and Q and E strafe. Q is
    // the block key in the action style, so it strafes only in the classic
    // style.
    if g.rig.mode == Mode::Classic {
        g.steer_keys = play::steer::Keys {
            forward: axis(KeyCode::KeyS, KeyCode::KeyW),
            turn: axis(KeyCode::KeyA, KeyCode::KeyD),
            strafe: if g.world.rules.action {
                0.0
            } else {
                axis(KeyCode::KeyQ, KeyCode::KeyE)
            },
        };
        // `OPENHERO_SHOT_KEYS="<forward> <turn> <strafe>"` holds the keys for
        // a test run without a keyboard, such as "-1 0 0" for a backpedal.
        static SHOT_KEYS: std::sync::OnceLock<Option<play::steer::Keys>> =
            std::sync::OnceLock::new();
        if let Some(held) = *SHOT_KEYS.get_or_init(|| {
            let text = std::env::var("OPENHERO_SHOT_KEYS").ok()?;
            let v: Vec<f32> = text
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect();
            if let [forward, turn, strafe] = v[..] {
                Some(play::steer::Keys {
                    forward,
                    turn,
                    strafe,
                })
            } else {
                None
            }
        }) {
            g.steer_keys = held;
        }
        g.mapper.key_movement(0.0, 0.0);
    } else {
        g.steer_keys = play::steer::Keys::default();
        g.mapper.key_movement(
            axis(KeyCode::KeyA, KeyCode::KeyD),
            axis(KeyCode::KeyS, KeyCode::KeyW),
        );
    }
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
    // SWTOR's mouse in the classic camera: the right button turns the
    // camera and the character with it (the turn keys strafe), the left
    // button turns only the camera, and both together run forward. A press
    // that began on the HUD stays the HUD's.
    let held = |b: MouseButton| mouse.pressed(b) && !g.hud_pointer;
    let (left, right) = (held(MouseButton::Left), held(MouseButton::Right));
    g.mouse_steer = right;
    if g.rig.mode == Mode::Classic {
        g.orbit = left || right;
        g.mouse_run = left && right;
    } else {
        g.orbit = right;
        g.mouse_run = false;
    }
    let frame = g.mapper.finish(time.delta_secs());
    act(g, &frame);
    // A slot clicked on the SWTOR HUD fires like its key. The HUD already
    // played the press, so it is not sent back as a key.
    for slot in std::mem::take(&mut g.hud_clicks) {
        if let Some(id) = g.bar.get(slot as usize).copied() {
            press(g, Press::Ability(id));
        }
    }
    steer(g, &frame, time.delta_secs());
    g.frame = frame;
    if g.menu.open || g.flash_prefs_open {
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
            Outcome::OpenSpawner => {
                close_menu(g);
                commands.insert_resource(spawner::OpenRequest);
                return;
            }
            Outcome::RemoveEnemies => {
                commands.insert_resource(spawner::RemoveRequest);
            }
            // The cloth step reads the setting from the menu every frame.
            Outcome::ClothChanged => {}
            // `occlude` reads the level from the menu.
            Outcome::PropDetailChanged => {}
            // The sim step reads the setting from the menu every tick.
            Outcome::AutoplayChanged => {
                if !g.menu.gameplay.autoplay {
                    g.movement = (0.0, 0.0);
                }
            }
            Outcome::GodModeChanged => {
                let god = g.menu.gameplay.god_mode;
                if let Some(me) = g.world.units.iter_mut().find(|u| u.id == PLAYER) {
                    me.god_mode = god;
                    if god {
                        me.hp = me.max_hp;
                    }
                }
            }
            Outcome::LoadoutChanged => {
                let loadout = g.menu.gameplay.loadout_key();
                g.log.push(format!("loadout: {loadout}"));
                commands.insert_resource(LoadoutRequest);
            }
            Outcome::HudLayoutChanged => {
                #[cfg(feature = "flash_hud")]
                commands.insert_resource(flash::LayoutRequest(g.menu.hud_profile));
            }
            Outcome::HudScaleChanged => {
                #[cfg(feature = "flash_hud")]
                commands.insert_resource(flash::ScaleRequest(g.menu.hud_scale_value()));
            }
            Outcome::Stay => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn swap_player_model(
    mut commands: Commands,
    mut players: Option<ResMut<TestPlayers>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    area: Option<Res<AreaMaterials>>,
    bodies: Query<(Entity, &Body)>,
    mut game: ResMut<Game>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    commands.remove_resource::<PlayerModelRequest>();
    switch_test_player(
        &mut commands,
        players.as_deref_mut(),
        builder.as_deref_mut(),
        area.as_deref(),
        &bodies,
        &mut game,
        &mut meshes,
        &mut materials,
        &mut images,
    );
}

/// The Preferences story button: a second viewer starts in the class's
/// story with the chosen body, and this one exits.
fn restart_into_story(
    mut commands: Commands,
    mut game: ResMut<Game>,
    request: Res<story::StoryTestRequest>,
    players: Option<Res<TestPlayers>>,
    mut exit: MessageWriter<AppExit>,
) {
    let class = request.0;
    commands.remove_resource::<story::StoryTestRequest>();
    // The class's own fighting kit, kept for later runs too.
    let loadout = story::loadout_of_class(class);
    if let Some(i) = input::options::LOADOUTS.iter().position(|(key, _)| *key == loadout) {
        game.menu.gameplay.loadout = i;
        game.menu.gameplay.discipline = 0;
        save_gameplay(&mut game);
    }
    let player = players.as_deref().and_then(TestPlayers::record);
    if story::restart_into(&mut game, class, player) {
        exit.write(AppExit::Success);
    }
}

fn handle_open_picker(
    mut commands: Commands,
    shared_install: Option<Res<viewer::SharedInstall>>,
    mut game: ResMut<Game>,
) {
    commands.remove_resource::<main_menu::OpenPickerRequest>();
    open_picker(&mut commands, shared_install.as_deref(), &mut game);
}

fn restart_test_area(
    mut commands: Commands,
    mut game: ResMut<Game>,
    players: Option<Res<TestPlayers>>,
    mut exit: MessageWriter<AppExit>,
) {
    commands.remove_resource::<TestAreaRequest>();
    if spawn_bounty_hunter(&mut game, players.as_deref()) {
        exit.write(AppExit::Success);
    }
}

/// Shows the options screen's chosen body at the player's feet and hides
/// whichever body carried `Body(PLAYER)` before, test model or placeholder.
// One body swap's job: the record, the two body resources, and the asset
// collections it fills.
#[allow(clippy::too_many_arguments)]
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
// Bevy system parameters are resources, not one argument list.
#[allow(clippy::too_many_arguments)]
fn picker(
    mut commands: Commands,
    picker: Option<ResMut<viewer::chooser::Picker>>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    drawn: Res<viewer::drawn::DrawnFrames>,
    mut exit: MessageWriter<AppExit>,
    mut frames: Local<u32>,
) {
    let Some(mut picker) = picker else { return };
    // `OPENHERO_PICKER_CHOOSE=<text>`: a test run types the text into the
    // filter on the picker's 30th frame and presses Enter on the first row.
    *frames += 1;
    let scripted = *frames == 30
        && match std::env::var("OPENHERO_PICKER_CHOOSE") {
            Ok(text) if !text.is_empty() => {
                picker.clear();
                picker.type_text(&text);
                true
            }
            _ => false,
        };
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
    if keys.just_pressed(KeyCode::Escape) && !picker.clear() && !picker.close_spawn_menu() {
        exit.write(AppExit::Success);
    }
    if scripted || keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
        if picker.in_spawn_menu() {
            if let Some((area, taxi)) = picker.chosen_spawn() {
                commands.remove_resource::<viewer::chooser::Picker>();
                commands.remove_resource::<Picking>();
                let line = match &taxi {
                    Some(t) => format!("Opening {} at {}", area.label(), t.name),
                    None => format!("Opening {}", area.label()),
                };
                game.log.push(line);
                begin_load(
                    &mut commands,
                    &drawn,
                    AreaChoice {
                        id: area.id,
                        spawn: taxi,
                    },
                    Some(&area.name),
                );
            }
        } else if let Some(area) = picker.chosen().cloned() {
            if !scripted {
                let taxis = shared_install
                    .as_deref()
                    .map(|install| swtor_world::areas::taxi_points(&install.0, &area.id))
                    .unwrap_or_default();
                if !taxis.is_empty() {
                    picker.open_spawn_menu(area, taxis);
                    return;
                }
            }
            // The pick loads in this window: the picker goes, and the loading
            // screen comes up in its place.
            commands.remove_resource::<viewer::chooser::Picker>();
            commands.remove_resource::<Picking>();
            let choice = AreaChoice {
                id: area.id.clone(),
                spawn: None,
            };
            game.log.push(format!("Opening {}", area.label()));
            begin_load(&mut commands, &drawn, choice, Some(&area.name));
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
    let within = |n: &Npc| {
        let d2: i64 = (0..3)
            .map(|i| (i64::from(n.position[i]) - i64::from(me.position[i])).pow(2))
            .sum();
        d2 <= reach * reach
    };
    // The one the player clicked goes first, when it is in reach.
    if let Some(n) = g.picked_npc.and_then(|i| g.npcs.get(i))
        && n.conversation.is_some()
        && within(n)
    {
        return Some(n);
    }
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

/// How far from the cursor's ray a click still picks something, in
/// radians (about 2.5 degrees). This is our choice.
const CLICK_PICK_ANGLE: f32 = 0.045;

/// A left click in the classic camera targets what is under the cursor, as
/// in SWTOR: an enemy or another unit becomes the target, and an NPC or an
/// interactable becomes the one Interact talks to. The action camera's
/// left button attacks, so it picks nothing there.
///
/// The left button also turns the camera while it is held, so a click is a
/// press and release with the mouse kept still: a drag turns the camera and
/// picks nothing, as in SWTOR.
fn click_target(
    mut game: ResMut<Game>,
    main_menu: Option<Res<main_menu::MainMenuState>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    mut press: Local<Option<f32>>,
    walk: Res<Walk>,
    windows: Query<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
) {
    /// How far the mouse may travel during a click, in pixels.
    const CLICK_SLOP: f32 = 6.0;
    let g = &mut *game;
    if mouse.just_pressed(MouseButton::Left) && !g.hud_pointer {
        *press = Some(0.0);
    } else if let Some(travel) = press.as_mut() {
        *travel += motion.delta.length();
    }
    let clicked = mouse.just_released(MouseButton::Left)
        && press.take().is_some_and(|travel| travel <= CLICK_SLOP);
    if !clicked
        || g.hud_pointer
        || g.rig.mode != Mode::Classic
        || g.menu.open
        || g.flash_prefs_open
        || g.talk.is_some()
        || g.creating
        || main_menu.as_deref().is_some_and(|m| m.open)
    {
        return;
    }
    let (Ok(window), Ok((camera, at))) = (windows.single(), camera.single()) else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Ok(ray) = camera.viewport_to_world(at, cursor) else {
        return;
    };
    let (origin, dir) = (ray.origin, Vec3::from(ray.direction));
    // How far off the ray a point is, as an angle, and how far along it.
    let score = |p: Vec3| {
        let to = p - origin;
        let along = to.dot(dir);
        (along > 0.0).then(|| (to.angle_between(dir), along))
    };
    let chest = Vec3::Y * 1.0;
    let mut best: Option<(f32, f32, Pick)> = None;
    let mut offer = |p: Vec3, pick: Pick| {
        if let Some((angle, along)) = score(p)
            && angle <= CLICK_PICK_ANGLE
            && best.as_ref().is_none_or(|(_, d, _)| along < *d)
        {
            best = Some((angle, along, pick));
        }
    };
    for u in g.world.units.iter().filter(|u| u.alive() && u.id != PLAYER) {
        let feet = walk
            .foes
            .get(&u.id)
            .map_or_else(|| to_bevy(u.position), |fw| area_to_bevy(fw.motion.feet));
        offer(feet + chest, Pick::Unit(u.id));
    }
    for (i, n) in g.npcs.iter().enumerate() {
        offer(to_bevy(n.position) + chest, Pick::Npc(i));
    }
    match best.map(|(_, _, pick)| pick) {
        Some(Pick::Unit(id)) => {
            g.soft.current = Some(id);
            g.queued.push(Intent::SetTarget(Some(id)));
        }
        Some(Pick::Npc(i)) => {
            g.picked_npc = Some(i);
            if let Some(n) = g.npcs.get(i) {
                let line = format!("targeted {}", n.name);
                g.log.push(line);
            }
        }
        None => {}
    }
}

/// What a click picked.
#[derive(Clone, Copy)]
enum Pick {
    Unit(EntityId),
    Npc(usize),
}

/// Every mission the install holds, read the first time a fight or an
/// interaction needs one. A session that never touches a quest pays
/// nothing for the data, and the read happens once.
#[derive(Resource, Default)]
pub(crate) struct QuestIndex {
    pub(crate) missions: Option<swtor_world::quests::Missions>,
    /// The install's missions being read on a worker thread, waited for the
    /// first time one is needed. The read is 2.2 s of the launch, and nothing
    /// needs it until a mission ticks or a conversation asks for its step.
    pending: Option<std::sync::Mutex<std::sync::mpsc::Receiver<swtor_world::quests::Missions>>>,
}

impl QuestIndex {
    /// The install's missions, waiting for the background read when it has not
    /// finished. `None` when none was ever started.
    fn missions(&mut self) -> Option<&swtor_world::quests::Missions> {
        if self.missions.is_none()
            && let Some(pending) = self.pending.take()
            && let Ok(waiting) = pending.into_inner()
        {
            self.missions = waiting.recv().ok();
        }
        self.missions.as_ref()
    }

    /// Starts reading the install's missions on a worker thread, once.
    fn start(
        &mut self,
        install: std::sync::Arc<tor_vfs::Install>,
        catalog: std::sync::Arc<swtor_world::catalog::PrototypeCatalog>,
    ) {
        if self.missions.is_some() || self.pending.is_some() {
            return;
        }
        let (send, waiting) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(swtor_world::quests::Missions::load(
                &install, &catalog, "en-us",
            ));
        });
        self.pending = Some(std::sync::Mutex::new(waiting));
    }
}

/// Read the install's missions while the area's loading screen is up, so a
/// fight's first kill does not pay for it. The world's own log is read here
/// too, because a mission's step is what a conversation's start asks for.
fn prepare_missions(
    mut index: ResMut<QuestIndex>,
    mut game: ResMut<Game>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
) {
    let (Some(install), Some(catalog)) = (install, catalog) else {
        return;
    };
    // The install's missions are read on a worker thread, so the area behind
    // the loading screen is not waiting on them.
    index.start(install.0.clone(), catalog.0.clone());
    if game.world.quests.is_empty()
        && let Some(text) =
            input::settings_dir().and_then(|d| std::fs::read_to_string(d.join("quests.txt")).ok())
    {
        let (log, bad) = sim::quests::Log::from_text(&text);
        game.world.quests = log;
        for line in bad {
            game.log.push(format!("quests.txt: can't read {line:?}"));
        }
    }
}

/// One death or interaction applied to the player's quest log, with a line
/// for each task finished, step reached or mission completed.
pub(crate) fn tick_missions(
    g: &mut Game,
    record: &str,
    interaction: bool,
    index: &mut QuestIndex,
    install: Option<&std::sync::Arc<tor_vfs::Install>>,
    catalog: Option<&std::sync::Arc<swtor_world::catalog::PrototypeCatalog>>,
) {
    let (Some(install), Some(catalog)) = (install, catalog) else {
        return;
    };
    if index.missions.is_none() {
        // The saved log lives beside the settings, as it does for a
        // conversation, and is read here when no conversation opened first.
        if g.world.quests.is_empty()
            && let Some(text) = input::settings_dir()
                .and_then(|d| std::fs::read_to_string(d.join("quests.txt")).ok())
        {
            let (log, bad) = sim::quests::Log::from_text(&text);
            g.world.quests = log;
            for line in bad {
                g.log.push(format!("quests.txt: can't read {line:?}"));
            }
        }
        index.start(install.clone(), catalog.clone());
    }
    let started = std::time::Instant::now();
    let Some(missions) = index.missions() else {
        return;
    };
    let waited = started.elapsed().as_secs_f64();
    if waited > 0.05 {
        info!("perf: missions waited for {:.1} ms", waited * 1000.0);
    }
    let changes = if interaction {
        missions.record_interact(&mut g.world.quests, record)
    } else {
        missions.record_kill(&mut g.world.quests, record)
    };
    for change in changes {
        let label = |mission| missions.by_index(mission).map_or("?", |m| m.label());
        let line = match change {
            swtor_world::quests::Change::Tick {
                mission,
                step,
                key,
                count,
                needed,
            } => {
                if count < needed {
                    continue;
                }
                let task = missions
                    .task_text(mission, step, key)
                    .unwrap_or("(no line)");
                format!("mission {}: {task}", label(mission))
            }
            swtor_world::quests::Change::Advanced { mission, from, to } => {
                format!(
                    "mission {}: step {from} done, now at step {to}",
                    label(mission)
                )
            }
            swtor_world::quests::Change::Completed { mission } => {
                format!("mission {}: complete", label(mission))
            }
        };
        g.log.push(line);
    }
}

/// The Interact action opens the nearest spawner's conversation when the
/// player is close enough. No name is assumed: the area load follows the
/// spawner -> NPC -> conversation fields and keeps the resulting spec.
fn interact(
    mut game: ResMut<Game>,
    mut index: ResMut<QuestIndex>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
) {
    if !std::mem::take(&mut game.interact) {
        return;
    }
    if game.menu.open || game.flash_prefs_open || game.talk.is_some() {
        return;
    }
    let Some(npc) = near_npc(&game).cloned() else {
        return;
    };
    // The conversation starts from the mission's step before the talk counts:
    // a "speak to" task ticks when it closes (`story::follow_conversations`),
    // or now when there is nothing to say.
    viewer_talk::open_npc_conversation_with(
        &mut game,
        &npc.name,
        npc.conversation.as_deref(),
        shared_install.as_deref().map(|s| &*s.0),
        shared_catalog.as_deref().map(|c| &*c.0),
    );
    if game.talk.is_none() {
        tick_missions(
            &mut game,
            &npc.record,
            true,
            &mut index,
            shared_install.as_deref().map(|s| &s.0),
            shared_catalog.as_deref().map(|c| &c.0),
        );
        story::save_quests(&mut game);
    }
}

/// A frame's actions, as intents and camera changes.
fn act(g: &mut Game, f: &Frame) {
    g.bar_keys.clear();
    for a in &f.pressed {
        match *a {
            // The action camera belongs to the action style.
            Action::ToggleActionCamera if g.world.rules.action => g.rig.toggle(),
            Action::Interact => g.interact = true,
            Action::Menu => {
                if g.flash_hud {
                    g.flash_prefs_open = !g.flash_prefs_open;
                } else {
                    g.menu.toggle();
                }
            }
            Action::Rotation => press(g, Press::Rotation),
            Action::Attack => g.repeat.press(),
            Action::Slot { bar, slot } => {
                // Keyboard bar 0 has 12 slots; the pad's bars have 4 each.
                let i = if bar == 0 {
                    slot as usize
                } else {
                    bar as usize * 4 + slot as usize
                };
                if bar == 0 {
                    g.bar_keys.push((slot + 1, true));
                }
                if let Some(id) = g.bar.get(i).copied() {
                    press(g, Press::Ability(id));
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
            Action::Walk => {
                g.walking = !g.walking;
                g.log
                    .push(if g.walking { "walk on" } else { "walk off" }.into());
            }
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
            Action::Slot { bar: 0, slot } => g.bar_keys.push((slot + 1, false)),
            _ => {}
        }
    }
    if g.rig.mode == Mode::Action {
        g.rig.cursor_free = f.held.contains(&Action::ShowCursor);
    }
    let from_pad = f.last_device == Device::Gamepad;
    g.rig.look(f.look.0, f.look.1, g.orbit, from_pad);
}

/// Turns this frame's movement input into the player's movement, facing and
/// camera yaw. A gamepad stick moves relative to the camera, and the body
/// turns to where it goes. The keys in the classic camera steer the way
/// SWTOR's do (`play::steer`). In the action camera the body faces the
/// camera, so a move toward the camera is a backpedal at its slower pace.
fn steer(g: &mut Game, f: &Frame, dt: f32) {
    use play::steer::{Rates, local_move, steer as steer_keys};
    // Autoplay moves and turns the player itself, in the sim step.
    if g.menu.gameplay.autoplay && g.talk.is_none() {
        return;
    }
    let tuned = viewer::tune::Movement::current();
    // The camera eases to the distance the wheel asked for.
    let k = if tuned.camera_zoom_rate > 0.0 {
        1.0 - (-tuned.camera_zoom_rate * dt).exp()
    } else {
        1.0
    };
    g.rig.distance += (g.zoom_target - g.rig.distance) * k;
    let rates = Rates {
        turn: tuned.keyboard_turn_degrees.to_radians(),
        backpedal: tuned.backpedal_share,
        // While a mouse button turns the camera, the player holds it where
        // they put it; it does not swing back behind the character.
        follow: if g.orbit { 0.0 } else { tuned.camera_follow_rate },
    };
    g.steered = false;
    g.turn_rate = 0.0;
    let from_pad = f.last_device == Device::Gamepad && f.movement != (0.0, 0.0);
    if g.rig.mode == Mode::Classic && !from_pad {
        let mut keys = g.steer_keys;
        // Both mouse buttons run forward.
        if g.mouse_run && keys.forward == 0.0 {
            keys.forward = 1.0;
        }
        let s = steer_keys(keys, g.mouse_steer, g.facing, g.rig.yaw, rates, dt);
        g.facing = s.facing;
        g.rig.yaw = s.camera_yaw;
        g.movement = s.movement;
        g.turn_rate = s.turn_rate;
        g.steered = true;
        static STEER_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *STEER_LOG
            .get_or_init(|| std::env::var("OPENHERO_STEER_LOG").is_ok_and(|v| v == "1"))
        {
            let at = g.world.unit(PLAYER).map(|u| u.position);
            info!(
                "steer: facing {:.2} camera {:.2} movement ({:.2}, {:.2}) turn {:.2} at {at:?}",
                g.facing, g.rig.yaw, g.movement.0, g.movement.1, g.turn_rate
            );
        }
    } else if g.rig.mode == Mode::Action {
        let (x, y) = local_move(f.movement.0, f.movement.1, rates.backpedal);
        g.movement = camera_relative(x, y, g.rig.yaw);
    } else {
        g.movement = camera_relative(f.movement.0, f.movement.1, g.rig.yaw);
    }
}

/// Turns the drawn body toward the way the player moves, as SWTOR's
/// classic controls do: a strafe or a forward diagonal runs that way, and a
/// backward diagonal backs away facing the opposite way. The steering
/// facing (`g.facing`) is left alone, so the keys keep steering as before.
/// The action camera, and `strafe_body_turn 0`, keep the body on the facing
/// and play the synthesized side-steps instead.
fn update_body_yaw(g: &mut Game, dt: f32) {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};
    let wrap = |a: f32| (a + PI).rem_euclid(TAU) - PI;
    let tuned = viewer::tune::Movement::current();
    let moving = g.movement != (0.0, 0.0);
    let turns = g.rig.mode == Mode::Classic && tuned.strafe_body_turn > 0.5 && g.talk.is_none();
    let target = if turns && moving {
        let way = g.movement.0.atan2(g.movement.1);
        if wrap(way - g.facing).abs() <= FRAC_PI_2 + 0.01 {
            way
        } else {
            way + PI
        }
    } else {
        g.facing
    };
    // Following the facing itself (standing, turning in place, running
    // straight) tracks it exactly, so those stay as they were; only turning
    // into and out of a strafe or a diagonal eases.
    let on_facing = wrap(target - g.facing).abs() < 1e-3;
    if !turns
        || tuned.body_turn_rate <= 0.0
        || (on_facing && wrap(target - g.body_yaw).abs() < 0.5)
    {
        g.body_yaw = target.rem_euclid(TAU);
        return;
    }
    let k = 1.0 - (-tuned.body_turn_rate * dt).exp();
    g.body_yaw = (g.body_yaw + wrap(target - g.body_yaw) * k).rem_euclid(TAU);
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

/// The Autoplay option's turn: the autopilot (`sim::autopilot`) picks the
/// player's target, walks the player into reach and uses the ability the
/// player's rotation suggests, through the same intents the keys make.
fn autoplay(g: &mut Game, locked: bool) {
    let suggested = g.rotation.next(&g.world.view(PLAYER));
    let plan = sim::autopilot::plan(&g.world, PLAYER, suggested, g.basic);
    let current = g.world.unit(PLAYER).and_then(|u| u.target);
    if plan.target != current {
        g.queued.push(Intent::SetTarget(plan.target));
    }
    g.movement = match plan.heading {
        Some(heading) if !locked => heading,
        _ => (0.0, 0.0),
    };
    if let (Some(me), Some(t)) = (
        g.world.unit(PLAYER),
        plan.target.and_then(|t| g.world.unit(t)),
    ) {
        let to = |p: [i32; 3]| p.map(|v| v as f32);
        g.facing = targeting::face_yaw(to(me.position), to(t.position));
        // The classic camera follows the body round.
        if g.rig.mode == Mode::Classic && !g.orbit {
            g.rig.yaw = g.facing;
        }
    }
    if let (Some(ability), Some(t)) = (plan.ability, plan.target) {
        g.queued.push(Intent::Use {
            ability,
            aim: Aim::Target(t),
        });
    }
}

/// One sim tick: queued intents, movement, hold-to-attack, respawns.
fn step(
    mut game: ResMut<Game>,
    mut walk: ResMut<Walk>,
    time: Res<Time<Fixed>>,
    keys: Res<ButtonInput<KeyCode>>,
    pending: Option<Res<PendingAreaBuild>>,
    mut asks: ResMut<driven::Asks>,
    mut fx_cues: ResMut<viewer_bodies::fx::FxCues>,
    mut fx_stops: ResMut<viewer_bodies::fx::FxStops>,
    locked: Res<driven::PlayerLocked>,
    mut index: ResMut<QuestIndex>,
    shared_install: Option<Res<viewer::SharedInstall>>,
    shared_catalog: Option<Res<viewer::SharedCatalog>>,
) {
    if pending.is_some() {
        return;
    }
    let g = &mut *game;
    if g.talk.is_some() {
        return;
    }
    // A defeated player is out of the fight until the way back opens.
    let defeated = g.defeat.is_some();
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
    if g.menu.gameplay.autoplay {
        autoplay(g, locked.0);
    }
    let mut intents: Vec<(EntityId, Intent)> = g.queued.drain(..).map(|i| (PLAYER, i)).collect();
    // A full-body attack, a hard landing or a death holds the player still.
    if g.movement != (0.0, 0.0) && !locked.0 && !defeated {
        intents.push((
            PLAYER,
            Intent::Move {
                x: g.movement.0,
                y: g.movement.1,
            },
        ));
    }
    if defeated {
        // Nothing the player holds reaches the sim while they are down.
        intents.clear();
        g.queued.clear();
    }
    let basic = g.basic;
    let attack_aim = aim_for(g, basic);
    let ready = g.world.check_aim(PLAYER, basic, attack_aim).is_ok();
    // A button press this tick goes first; the held attack waits for the next GCD.
    let pressed_use = intents.iter().any(|(_, i)| matches!(i, Intent::Use { .. }));
    if g.repeat.tick(ready && !pressed_use && !defeated) {
        intents.push((
            PLAYER,
            Intent::Use {
                ability: basic,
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
        me.god_mode = g.menu.gameplay.god_mode;
        if me.god_mode && me.hp < me.max_hp {
            me.hp = me.max_hp;
        }
        let sprint = viewer::tune::Movement::current().sprint_share;
        me.speed = if g.walking {
            sim::WALK_SPEED
        } else if g.sprinting && !in_combat {
            (sim::BASE_RUN_SPEED as f32 * sprint).round() as i32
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
                // The jump's speed and gravity are tuning values, set so the
                // time in the air matches the game's own jump clips.
                let tuned = viewer::tune::Movement::current();
                walk.body.jump = tuned.jump_speed.max(0.0);
                walk.body.gravity = tuned.gravity.max(0.1);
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
    for e in &g.world.events {
        match *e {
            Event::CastBroken { by, ability } => {
                fx_stops.0.push((by, Some(ability)));
            }
            Event::Interrupted { who, ability, .. } => {
                fx_stops.0.push((who, Some(ability)));
            }
            Event::Died { who } => {
                fx_stops.0.push((who, None));
            }
            _ => {}
        }
        let cue = match *e {
            Event::Used { by, ability, .. } => {
                let target = g.world.unit(by).and_then(|u| u.target);
                Some((by, target, ability, false))
            }
            Event::Hit {
                by, on, ability, ..
            } => Some((by, Some(on), ability, true)),
            Event::Healed {
                by, on, ability, ..
            } => Some((by, Some(on), ability, true)),
            _ => None,
        };
        if let Some((caster, target, ability, on_hit)) = cue {
            let ground_pos = if caster == PLAYER && target.is_none() {
                g.world.unit(PLAYER).map(|u| {
                    let p = to_bevy(u.position);
                    let dist = if g.rig.pitch < -0.08 {
                        (2.4 / (-g.rig.pitch).tan()).clamp(3.0, 22.0)
                    } else {
                        10.0
                    };
                    let dir = Vec3::new(-g.rig.yaw.sin(), 0.0, -g.rig.yaw.cos());
                    Vec3::new(p.x + dir.x * dist, p.y, p.z + dir.z * dist)
                })
            } else {
                None
            };
            fx_cues.0.push(viewer_bodies::fx::FxCue {
                caster,
                target,
                ability,
                on_hit,
                ground_pos,
            });
            let unit = if on_hit { target.unwrap_or(caster) } else { caster };
            if let Some(u) = g.world.unit(unit) {
                g.sound_cues.push(viewer::SoundCue {
                    ability,
                    on_hit,
                    at: u.position,
                });
            }
        }
    }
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
            Event::Stunned {
                who,
                ability,
                until,
                ..
            } => format!(
                "#{} STUNNED by {} for {:.1} s",
                who.0,
                name_of(ability),
                until.saturating_sub(now) as f32 / 1000.0
            ),
            Event::Guarded {
                who,
                ability,
                until,
            } => format!(
                "#{} raised {} for {:.1} s",
                who.0,
                name_of(ability),
                until.saturating_sub(now) as f32 / 1000.0
            ),
            Event::Slowed {
                who,
                ability,
                percent,
                until,
                ..
            } => format!(
                "#{} SLOWED to {percent}% by {} for {:.1} s",
                who.0,
                name_of(ability),
                until.saturating_sub(now) as f32 / 1000.0
            ),
            Event::Interrupted { who, ability, .. } => {
                format!("#{} INTERRUPTED: {} locked out", who.0, name_of(ability))
            }
            Event::Died { who } => {
                if who == PLAYER {
                    // The player's defeat is the fight ending: a countdown
                    // and the way in, rather than the practice respawn.
                    g.defeat = Some(sim::defeat::Defeat::start(PLAYER, now, g.return_to));
                } else {
                    g.respawn.push((who, now + 5_000));
                }
                if g.soft.current == Some(who) {
                    g.soft.current = None;
                    g.soft.locked = false;
                }
                // A foe that a mission names advances the player's log.
                if who != PLAYER
                    && let Some(record) = g.foe_records.get(&who).cloned()
                {
                    tick_missions(
                        g,
                        &record,
                        false,
                        &mut index,
                        shared_install.as_deref().map(|s| &s.0),
                        shared_catalog.as_deref().map(|c| &c.0),
                    );
                }
                if who == PLAYER {
                    "you were defeated".to_string()
                } else {
                    format!("#{} defeated", who.0)
                }
            }
        };
        g.log.push(line);
    }
    // A defeated player waits out the countdown, or takes the way back at
    // once with a key.
    {
        let pressed = keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::Enter);
        if sim::defeat::tick(&mut g.world, &mut g.defeat, pressed) {
            g.log.push("you came back at the way in".to_string());
            g.repeat.release();
            g.queued.clear();
        }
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
    if g.talk.is_none() && !g.steered {
        if g.rig.character_follows(moving) && g.rig.mode == Mode::Action {
            g.facing = g.rig.yaw;
        } else if moving {
            g.facing = g.movement.0.atan2(g.movement.1);
        }
    }
    update_body_yaw(g, time.delta_secs());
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
            if creating.is_some() {
                creator::STUDIO_ORIGIN
            } else {
                cutscene
                    .player_pose
                    .map_or(feet, |pose| Vec3::from(pose.position))
            }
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
                t.rotation = Quat::from_rotation_y(-g.body_yaw + std::f32::consts::PI);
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
        if materials
            .get(&tint.0)
            .is_some_and(|m| m.base_color != colour)
            && let Some(mut m) = materials.get_mut(&tint.0)
        {
            m.base_color = colour;
        }
        // In first person the player's own body is in the camera's way. A
        // dressed body stays on show while dead, so its death clip and pose
        // can be seen; the shapes vanish as before.
        let shown = u.alive() || skinned.is_some();
        let wanted_vis = if shown && !(u.id == PLAYER && first_person) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != wanted_vis {
            *vis = wanted_vis;
        }
    }
    let mut fov = 0.0;
    if let Some(screen) = creating.as_deref() {
        if let Ok(mut c) = camera.single_mut() {
            *c = screen.camera(creator::STUDIO_ORIGIN);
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
                if *vis != Visibility::Visible {
                    *vis = Visibility::Visible;
                }
            }
            None => {
                if *vis != Visibility::Hidden {
                    *vis = Visibility::Hidden;
                }
            }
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

/// The player's interrupt, which the danger warning names.
static PLAYER_INTERRUPT: std::sync::Mutex<Option<AbilityId>> = std::sync::Mutex::new(None);

/// Enemies about to land something on the player, and the answer to each.
fn threats(w: &World) -> Vec<String> {
    w.units
        .iter()
        .filter(|u| u.alive() && u.hostile && u.target == Some(PLAYER))
        .filter_map(|u| {
            let a = u.caster.activating?;
            let d = w.abilities.get(a.ability as usize)?;
            let answer = match (w.rules.action, d.defence) {
                (_, _) if d.interruptible => {
                    let kick = PLAYER_INTERRUPT
                        .lock()
                        .ok()
                        .and_then(|i| *i)
                        .map_or_else(|| "the interrupt".to_string(), name_of);
                    format!("INTERRUPT ({kick}) or get away")
                }
                (true, Defence::Staggers) => "BLOCK to stagger it".into(),
                (true, Defence::Blockable) => "block".into(),
                _ => "get out of reach".into(),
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
    let loadouts = &input::options::LOADOUTS;
    let loadout_key = loadouts[g.menu.gameplay.loadout.min(loadouts.len() - 1)].0;
    let player_resource = kit_of(loadout_key, g.menu.gameplay.discipline_key()).resource;
    let player_resource_style = match player_resource {
        swtor_world::arsenal::Resource::Force => 1.0,
        swtor_world::arsenal::Resource::Energy => 2.0,
        swtor_world::arsenal::Resource::Focus => 3.0,
    };
    let unit = |u: &sim::Unit, distance: Option<f64>| {
        let mut effects = Vec::new();
        for b in w.buffs.running.iter().filter(|b| b.target == u.id.0 && b.ends > w.now) {
            if let Some(a) = w.abilities.get(b.ability as usize) {
                let positive = !a.slow.is_some() && !u.hostile || (b.source == u.id.0 && a.slow.is_none());
                let length = a.slow.map(|(_, ms)| ms).unwrap_or(10_000) as i64;
                effects.push(flash::EffectSlot {
                    id: (a.id.0 as u32).max(1) ^ ((u.id.0 as u32).wrapping_mul(2654435761)),
                    name: name_of(a.id),
                    description: game_description(a.id),
                    icon: icon_of(a.id).unwrap_or_default(),
                    positive,
                    stacks: b.stacks,
                    ends: b.ends as i64,
                    length,
                    caster_is_player: b.source == PLAYER.0,
                });
            }
        }
        if let Some((guard, until)) = u.guarded
            && until > w.now
        {
            effects.push(flash::EffectSlot {
                id: 0x7000_0001 ^ (u.id.0 as u32),
                name: "Defensive Guard".into(),
                description: format!(
                    "Reduces incoming weapon damage by {}% and Force/Tech damage by {}%.",
                    guard.weapon_cut, guard.force_cut
                ),
                icon: "saberward".into(),
                positive: true,
                stacks: 1,
                ends: until as i64,
                length: guard.ms as i64,
                caster_is_player: u.id == PLAYER,
            });
        }
        if u.stunned_until > w.now {
            effects.push(flash::EffectSlot {
                id: 0x7000_0002 ^ (u.id.0 as u32),
                name: "Stunned".into(),
                description: "Incapacitated and unable to act.".into(),
                icon: "forcestasis".into(),
                positive: false,
                stacks: 1,
                ends: u.stunned_until as i64,
                length: 4000,
                caster_is_player: u.id != PLAYER,
            });
        }
        if u.staggered_until > w.now {
            effects.push(flash::EffectSlot {
                id: 0x7000_0003 ^ (u.id.0 as u32),
                name: "Staggered".into(),
                description: "Off balance and unable to act briefly.".into(),
                icon: "forcepush".into(),
                positive: false,
                stacks: 1,
                ends: u.staggered_until as i64,
                length: 1200,
                caster_is_player: u.id != PLAYER,
            });
        }
        let cast_end_outcome = w.events.iter().find_map(|e| match *e {
            Event::Interrupted { who, ability, .. } if who == u.id => {
                Some(((ability.0 as u32).max(1), flash::CAST_INTERRUPTED))
            }
            Event::CastBroken { by, ability } if by == u.id => {
                Some(((ability.0 as u32).max(1), flash::CAST_CANCELLED))
            }
            _ => None,
        });
        let level = if u.id == PLAYER {
            1
        } else {
            g.foe_levels.get(&u.id).copied().map(u32::from).unwrap_or(1)
        };
        flash::Unit {
            sim_id: u.id.0 as u64,
            name: unit_name(u, &g.foe_names),
            level,
            hp: (u.hp as f64 / 100.0).round(),
            max_hp: (u.max_hp as f64 / 100.0).round(),
            resource: (u.resource.current as f64 / 100.0).round(),
            max_resource: (u.resource.max as f64 / 100.0).round(),
            resource_style: if u.id == PLAYER {
                player_resource_style
            } else {
                2.0
            },
            npc: u.id != PLAYER,
            // The line under the name. The player's is the advanced class of
            // the discipline chosen in the play settings, as the game shows it.
            // An ally has none yet, and a blank string leaves the line empty.
            class: if u.id == PLAYER {
                g.menu.gameplay.chosen().advanced_name.into()
            } else if u.hostile {
                "Enemy".into()
            } else {
                String::new()
            },
            distance,
            cast: u.caster.activating.as_ref().and_then(|a| {
                let def = w.abilities.get(a.ability as usize)?;
                Some(flash::Cast {
                    ability: (def.id.0 as u32).max(1),
                    name: name_of(def.id),
                    icon: icon_of(def.id).unwrap_or_default(),
                    ends: a.ends as i64,
                    length: (a.ends - a.started) as i64,
                    channel: matches!(a.activation, swtor_prep::combat::Activation::Channel { .. }),
                })
            }),
            cast_end_outcome,
            effects,
        }
    };
    let target_unit = me.target.and_then(|t| w.unit(t)).filter(|t| t.alive());
    let target = target_unit
        .map(|t| unit(t, Some(f64::from(hud::distance(me.position, t.position)))));
    let target_of_target = target_unit
        .and_then(|t| t.target)
        .and_then(|tt| w.unit(tt))
        .filter(|tt| tt.alive())
        .map(|tt| unit(tt, None));
    let mut chat_lines = Vec::new();
    for e in &w.events {
        match *e {
            Event::Hit {
                by,
                on,
                ability,
                amount,
                critical,
                ..
            } => {
                let who = w
                    .unit(by)
                    .map(|u| unit_name(u, &g.foe_names))
                    .unwrap_or_else(|| format!("#{}", by.0));
                let whom = w
                    .unit(on)
                    .map(|u| unit_name(u, &g.foe_names))
                    .unwrap_or_else(|| format!("#{}", on.0));
                let crit = if critical { " (Critical!)" } else { "" };
                let color = if by == PLAYER { 0xFFD966 } else { 0xFF7070 };
                chat_lines.push((
                    color,
                    format!(
                        "{who}'s {} hits {whom} for {}{crit}.",
                        name_of(ability),
                        amount / 100
                    ),
                ));
            }
            Event::Healed {
                by,
                on,
                ability,
                amount,
                critical,
            } => {
                let who = w
                    .unit(by)
                    .map(|u| unit_name(u, &g.foe_names))
                    .unwrap_or_else(|| format!("#{}", by.0));
                let whom = w
                    .unit(on)
                    .map(|u| unit_name(u, &g.foe_names))
                    .unwrap_or_else(|| format!("#{}", on.0));
                let crit = if critical { " (Critical!)" } else { "" };
                chat_lines.push((
                    0x66FF88,
                    format!(
                        "{who}'s {} heals {whom} for {}{crit}.",
                        name_of(ability),
                        amount / 100
                    ),
                ));
            }
            Event::Interrupted { who, ability, .. } => {
                let whom = w
                    .unit(who)
                    .map(|u| unit_name(u, &g.foe_names))
                    .unwrap_or_else(|| format!("#{}", who.0));
                chat_lines.push((
                    0x66CCFF,
                    format!("{whom}'s {} was interrupted!", name_of(ability)),
                ));
            }
            Event::Died { who } => {
                let whom = w
                    .unit(who)
                    .map(|u| unit_name(u, &g.foe_names))
                    .unwrap_or_else(|| format!("#{}", who.0));
                chat_lines.push((0xFFAA44, format!("{whom} was defeated.")));
            }
            _ => {}
        }
    }
    // The HUD knows each ability by a small whole number. The low half of
    // its install id is whole, above 0 for any real ability, and stays the
    // same for the same ability. Static ability metadata (names, icons,
    // formatted descriptions, costs, cast times) is cached per `(bar, loadout,
    // discipline)` so per-frame HUD feeds avoid locking global ability tables
    // or reformatting descriptions every frame.
    let target_distance = target.as_ref().and_then(|t| t.distance);
    #[derive(Clone)]
    struct CachedBarSlot {
        id: u32,
        range_cm: i32,
        ability: flash_hud::game::Ability,
    }
    struct BarCache {
        key: (Vec<play::AbilityId>, usize, usize, u64),
        slots: Vec<CachedBarSlot>,
    }
    thread_local! {
        static BAR_CACHE: std::cell::RefCell<Option<BarCache>> = const { std::cell::RefCell::new(None) };
    }
    let bar_key = (
        g.bar.clone(),
        g.menu.gameplay.loadout,
        g.menu.gameplay.discipline,
        ABILITY_META_EPOCH.load(std::sync::atomic::Ordering::Acquire),
    );
    let bar = BAR_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        let needs_rebuild = cache.as_ref().is_none_or(|c| c.key != bar_key);
        if needs_rebuild {
            let slots = g
                .bar
                .iter()
                .map(|&a| {
                    let def = w.ability(a);
                    let (
                        gcd,
                        cooldown,
                        range_cm,
                        range_max,
                        energy_cost,
                        force_cost,
                        action_point_cost,
                        cast_time,
                        channel_time,
                        damage_type,
                    ) = match def {
                        Some(d) => {
                            let (cast, chan) = match d.activation {
                                Some(swtor_prep::combat::Activation::Cast { ms }) => {
                                    (ms as f64 / 1000.0, 0.0)
                                }
                                Some(swtor_prep::combat::Activation::Channel {
                                    interval,
                                    ticks,
                                }) => (0.0, (interval * u64::from(ticks)) as f64 / 1000.0),
                                None => (0.0, 0.0),
                            };
                            let dtype = match d.damage_type {
                                sim::resolve::DamageType::Kinetic => "Kinetic",
                                sim::resolve::DamageType::Energy => "Energy",
                                sim::resolve::DamageType::Internal => "Internal",
                                sim::resolve::DamageType::Elemental => "Elemental",
                            };
                            let cost = d.cost as f64 / 100.0;
                            let (energy_cost, force_cost, action_point_cost) = match player_resource
                            {
                                swtor_world::arsenal::Resource::Energy => (cost, 0.0, 0.0),
                                swtor_world::arsenal::Resource::Force => (0.0, cost, 0.0),
                                swtor_world::arsenal::Resource::Focus => (0.0, 0.0, cost),
                            };
                            (
                                if d.on_gcd {
                                    sim::GCD as f64 / 1000.0
                                } else {
                                    0.0
                                },
                                d.cooldown as f64 / 1000.0,
                                d.range,
                                // IconButtonIdAbility multiplies range by 10 to show metres.
                                d.range as f64 / 1000.0,
                                energy_cost,
                                force_cost,
                                action_point_cost,
                                cast,
                                chan,
                                dtype.to_string(),
                            )
                        }
                        None => (0.0, 0.0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, String::new()),
                    };
                    let resolved_desc = {
                        let raw = game_description(a);
                        let (dmg, heal, dur) = match def {
                            Some(d) => {
                                let dmg = (d.damage > 0).then_some(d.damage / 100);
                                let heal = d
                                    .heal
                                    .as_ref()
                                    .map(|h| (h.standard_health * 100.0).round() as i64);
                                let dur = d
                                    .guard
                                    .map(|g| g.ms as f64 / 1000.0)
                                    .or_else(|| (d.stun > 0).then(|| d.stun as f64 / 1000.0))
                                    .or_else(|| d.slow.map(|(_, ms)| ms as f64 / 1000.0));
                                (dmg, heal, dur)
                            }
                            None => (None, None, None),
                        };
                        let tokens = desc_tokens_of(a);
                        swtor_world::abilities::format_description(
                            &raw,
                            &tokens,
                            dmg,
                            heal,
                            dur,
                            (cooldown > 0.0).then_some(cooldown),
                        )
                    };
                    CachedBarSlot {
                        id: (a.0 as u32).max(1),
                        range_cm,
                        ability: flash_hud::game::Ability {
                            icon: icon_of(a).unwrap_or_default(),
                            name: name_of(a),
                            description: resolved_desc,
                            level: 0,
                            damage_type,
                            gcd,
                            cooldown,
                            cooldown_charge: 0.0,
                            range_min: 0.0,
                            range_max,
                            energy_cost,
                            force_cost,
                            action_point_cost,
                            is_passive: false,
                            cast_time,
                            channel_time,
                            is_modal: false,
                            is_auto_cast: false,
                            on_equip: String::new(),
                            has_effect_proc_visuals: false,
                        },
                    }
                })
                .collect();
            *cache = Some(BarCache {
                key: bar_key,
                slots,
            });
        }
        cache
            .as_ref()
            .unwrap()
            .slots
            .iter()
            .map(|slot| {
                let in_range = match target_distance {
                    Some(dist) if slot.range_cm > 0 => dist <= slot.range_cm as f64 / 100.0,
                    _ => true,
                };
                flash::Slot {
                    id: slot.id,
                    in_range,
                    ability: slot.ability.clone(),
                }
            })
            .collect()
    });
    flash::Feed {
        player: Some(unit(me, None)),
        target,
        target_of_target,
        chat_lines,
        bar,
        keys: g.bar_keys.clone(),
        cooldowns: g
            .bar
            .iter()
            .filter_map(|&a| {
                let (ends, length) = w.cooldown_of(PLAYER, a)?;
                Some(((a.0 as u32).max(1), ends as i64, length as i64))
            })
            .collect(),
        gcd: w
            .gcd_of(PLAYER)
            .map(|(ends, length)| (ends as i64, length as i64)),
        clock: flash::Clock(w.now as i64),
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
            "Keys: WASD move, left mouse hold attack, 1 to 0, minus and equals abilities (the last \
             one interrupts), R rotation, Q or right mouse block, Tab target, V action camera, \
             Shift dodge. Esc: options"
        }
        (false, true) => {
            "Pad: L stick move, R stick look, A/B/X/Y abilities (LT, RT, both: more bars), \
             D-pad up rotation, bumpers target. Menu: options (combat style)"
        }
        (false, false) => {
            "Keys: W and S move, A and D turn (strafe with right mouse held), Q and E strafe, \
             right mouse look, Shift sprint, Z walk, 1 to 0, minus and equals abilities (the last \
             one interrupts), Tab or left click target, R one-button rotation. Esc: options (loadout, combat style)"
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
    m.defeat = g.defeat.map(|d| hud::Defeat {
        title: "Defeated".to_string(),
        line: format!(
            "You fell in the fight. The way back opens in {:.0} seconds.",
            (d.remaining(w.now) as f32 / 1000.0).ceil()
        ),
        hint: "Space or Enter goes back now.".to_string(),
    });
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
        level: g.foe_levels.get(&t.id).copied(),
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
    for (i, id) in g.bar.iter().take(hud::SLOTS - 1).enumerate() {
        slots.push(slot_model(
            g,
            *id,
            Action::Slot {
                bar: 0,
                slot: i as u8,
            },
            suggestion,
        ));
    }
    slots.push(slot_model(g, g.basic, Action::Attack, suggestion));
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
    m.talk = if g.flash_hud {
        None
    } else {
        g.talk.as_ref().map(Talk::scene)
    };
    m.fade_alpha = g.talk.as_ref().map_or(0.0, Talk::fade_alpha);
    m.subtitle = g.menu.subtitle;
    m.menu = g.menu.open.then(|| hud::Menu {
        rows: g.menu.lines(&g.mapper.profiles),
    });
    m.picker = picker.map(|p| hud::PickList {
        title: p.title(),
        rows: p.lines(),
        hint: p.hint().into(),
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
    mut photos: Query<(&hud::Part, &mut ImageNode)>,
    mut fonts: Query<(&hud::Part, &mut TextFont)>,
    mut reticle: Query<&mut Visibility, (With<Reticle>, Without<hud::Part>)>,
    portraits: Res<portrait::Portraits>,
    creating: Option<Res<creator::CreatorScreen>>,
    enemy_picker: Option<Res<spawner::EnemyPicker>>,
    #[cfg(feature = "flash_hud")] feed: Option<ResMut<flash::Feed>>,
    #[cfg(feature = "flash_hud")] overlay: Option<Res<flash::Overlay>>,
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
    #[cfg(feature = "flash_hud")]
    {
        model.hide_combat = overlay.as_deref().is_some_and(|o| o.shown);
    }
    portrait::faces(&portraits, &mut model);
    if let Some(enemies) = enemy_picker.as_deref() {
        model.picker = Some(spawner::pick_list(enemies));
    }
    model.creator = creating.as_deref().map(creator::CreatorScreen::panel);
    hud::apply(
        &model,
        &mut text,
        &mut node,
        &mut background,
        &mut border,
        &mut visibility,
        &mut colour,
        &mut photos,
        &mut fonts,
    );
    if let Ok(mut v) = reticle.single_mut() {
        let target_vis = if g.rig.mode == Mode::Action
            && !g.menu.open
            && !g.flash_prefs_open
            && !g.creating
            && g.talk.is_none()
        {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *v != target_vis {
            *v = target_vis;
        }
    }
}

fn cursor(
    game: Res<Game>,
    main_menu: Option<Res<main_menu::MainMenuState>>,
    mut windows: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let Ok(mut c) = windows.single_mut() else {
        return;
    };
    // The action camera keeps the cursor; the classic camera hides and holds
    // it while a mouse button turns the camera, as SWTOR does.
    let grab = ((game.rig.mode == Mode::Action && !game.rig.cursor_free)
        || (game.rig.mode == Mode::Classic && game.orbit))
        && !game.menu.open
        && !game.flash_prefs_open
        && !game.creating
        && !main_menu.as_deref().is_some_and(|m| m.open)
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
///
/// With `OPENHERO_TALK_WAIT=1` as well, the run keeps the conversation's own
/// timing instead. Lines play to their end and move on by themselves, as they
/// do for a player, and a reply is picked only after the dialogue wheel has
/// been showing for 60 frames. A run like this can be compared frame by
/// frame with a recording of the game.
fn shot_talk(mut game: ResMut<Game>, mut step: Local<(u32, usize)>) {
    let Ok(text) = std::env::var("OPENHERO_TALK_PICKS") else {
        return;
    };
    let Some(t) = &mut game.talk else { return };
    if std::env::var_os("OPENHERO_TALK_WAIT").is_some() {
        if !t.wheel_visible() {
            step.0 = 0;
            return;
        }
        step.0 += 1;
        if step.0 < 60 {
            return;
        }
        step.0 = 0;
        let picks: Vec<usize> = text
            .split(',')
            .filter_map(|n| n.trim().parse::<usize>().ok())
            .collect();
        let pick = picks.get(step.1).copied().unwrap_or(1).saturating_sub(1);
        step.1 += 1;
        if t.walk.pick_for(&t.class, t.female, pick) {
            t.walk.skip_silent_routing(&t.class, t.female);
        }
        t.selected = 0;
        return;
    }
    step.0 += 1;
    if !step.0.is_multiple_of(90) || t.walk.ended() {
        return;
    }
    let picks: Vec<usize> = text
        .split(',')
        .filter_map(|n| n.trim().parse::<usize>().ok())
        .collect();
    if t.walk.is_choice_for(&t.class, t.female) {
        let pick = picks.get(step.1).copied().unwrap_or(1).saturating_sub(1);
        step.1 += 1;
        t.walk.pick_for(&t.class, t.female, pick);
        t.walk.skip_silent_routing(&t.class, t.female);
    } else {
        t.walk.pick_for(&t.class, t.female, 0);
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
    let tick = g.world.now / sim::TICK;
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
    let tick = g.world.now / sim::TICK;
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
            if g.world.rules.action && std::env::var("OPENHERO_SHOT_SLOT").is_err() {
                g.repeat.press();
            }
        }
        // Block a heavy blow aimed at us, to show the stagger.
        3..=400 if block_heavy_blows(g) => {}
        25 if std::env::var("OPENHERO_SHOT_SLOT").is_ok() => {
            act(
                g,
                &Frame {
                    pressed: vec![Action::TargetNearest],
                    ..default()
                },
            );
        }
        30 if std::env::var("OPENHERO_SHOT_SLOT").is_ok() => {
            if let Ok(slot) = std::env::var("OPENHERO_SHOT_SLOT")
                .unwrap_or_default()
                .trim()
                .parse::<usize>()
                && slot >= 1
            {
                act(
                    g,
                    &Frame {
                        pressed: vec![Action::Slot {
                            bar: 0,
                            slot: (slot - 1) as u8,
                        }],
                        ..default()
                    },
                );
            }
        }
        3..=400
            if std::env::var("OPENHERO_SHOT_SLOT").is_err() && shot.frame.is_multiple_of(20) =>
        {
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
    // `OPENHERO_SHOT_STEP=k` keeps only every k-th frame of the sequence, so
    // n stills cover n times k frames, such as every shot of a conversation.
    let step: u32 = std::env::var("OPENHERO_SHOT_STEP")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(1)
        .max(1);
    let span = sequence * step;
    if shot.frame >= shot.at
        && (sequence == 0
            || (shot.frame < shot.at + span && (shot.frame - shot.at).is_multiple_of(step)))
    {
        let path = if sequence == 0 {
            shot.path.clone()
        } else {
            numbered(&shot.path, (shot.frame - shot.at) / step)
        };
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
    }
    let last = if sequence == 0 { 40 } else { span + 2 };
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

    #[test]
    fn a_path_mover_passes_its_points_and_loops() {
        let points = [
            ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([10.0, 0.0, 0.0], [0.0, 90.0, 0.0]),
            ([10.0, 0.0, 10.0], [0.0, 180.0, 0.0]),
        ];
        let seg = PATH_SEGMENT_SECONDS;
        for (k, (at, _)) in points.iter().enumerate() {
            let (pos, _) = path_pose(&points, seg * k as f32);
            assert!(pos.distance(Vec3::from(*at)) < 1e-4, "point {k}: {pos}");
        }
        // After the last point it comes back round to the first.
        let (pos, _) = path_pose(&points, seg * 3.0);
        assert!(pos.distance(Vec3::ZERO) < 1e-4);
        // Halfway along a segment the turn is halfway between its ends.
        let (_, turn) = path_pose(&points, seg * 0.5);
        let want = viewer::model::placement_rotation([0.0, 45.0, 0.0]);
        assert!(turn.angle_between(want) < 1e-3);
    }
}
