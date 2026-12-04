//! SWTOR's own HUD over the viewer, drawn by the `flash_hud` crate.
//!
//! The HUD runs on a thread of its own. Each frame the viewer fills a [`Feed`]
//! with the player and the target, and this module sends the HUD only what
//! changed, as the game's own events. The newest frame the HUD drew is copied
//! into an image that covers the window, behind the viewer's own panels.
//!
//! The HUD is on by default when the `flash_hud` feature is built, and can be
//! disabled with `OPENHERO_FLASH_HUD=0`. While it is on and
//! ready, the viewer's own combat panels are hidden, so the two do not draw
//! over each other. Conversations, menus and the area picker stay the
//! viewer's own.

#[path = "menubar_ui.rs"]
mod menubar_ui;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::PrimaryWindow;
use flash_hud::{HudThread, Value};
use viewer_hud::TalkScene as _;

use crate::hud;

/// The HUD's id for the player. Any number works, as long as it stays put.
const PLAYER_ID: f64 = 1.0;
/// Targets are numbered from here, by their sim id.
const TARGET_BASE: f64 = 1000.0;

/// One character as the HUD shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Unit {
    pub sim_id: u64,
    pub name: String,
    pub level: u32,
    pub hp: f64,
    pub max_hp: f64,
    pub resource: f64,
    pub max_resource: f64,
    pub npc: bool,
    /// The line under the name: a class, or a kind of enemy.
    pub class: String,
    /// Metres from the player; only a target has one.
    pub distance: Option<f64>,
    /// The cast or channel under way, for the cast bar.
    pub cast: Option<Cast>,
}

/// A cast or channel under way.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cast {
    /// The ability's number on the HUD (see [`Slot::id`]).
    pub ability: u32,
    pub name: String,
    /// The icon's file name in `/resources/gfx/icons/`.
    pub icon: String,
    /// When it fills or its channel ends, in sim ms.
    pub ends: i64,
    /// Its whole length, in ms.
    pub length: i64,
    pub channel: bool,
}

/// The HUD's cast outcome for a cast that stopped (`CBT_OUTCOME_STOP_CAST`).
const CAST_STOPPED: f64 = 2.0;

/// What the viewer wants the HUD to show this frame.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct Feed {
    pub player: Option<Unit>,
    pub target: Option<Unit>,
    /// The player's main bar, slot 1 first.
    pub bar: Vec<Slot>,
    /// This frame's main-bar key changes, as (slot counted from 1, held
    /// down). They are sent every frame they appear, not only on change.
    pub keys: Vec<(u8, bool)>,
    /// The bar's running cooldowns: (timer id, ready again at, whole length),
    /// in sim ms.
    pub cooldowns: Vec<(u32, i64, i64)>,
    /// The player's global cooldown while it runs: (ends at, whole length),
    /// in sim ms.
    pub gcd: Option<(i64, i64)>,
    /// The sim's time this frame, in ms. It turns the times above into
    /// wall-clock ends. It never makes two feeds differ, so a feed that only
    /// moved on in time is not sent again.
    pub clock: Clock,
}

/// The sim's time, in ms, ignored when feeds are compared.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock(pub i64);

impl PartialEq for Clock {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The HUD's number for the main bar (`QUICKBAR_MAIN_INDEX`).
const MAIN_BAR: f64 = 1.0;

/// The HUD's timer type for an ability's cooldown
/// (`TMRTIMERTYPE_ABILITYCOOLDOWN`).
const TIMER_ABILITY_COOLDOWN: f64 = 2.0;

/// One ability on the player's bar.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Slot {
    /// The number the HUD knows the ability by. Any number works, as long
    /// as it is whole, above 0 and the same for the same ability.
    pub id: u32,
    /// The icon's file name in `/resources/gfx/icons/`, such as `forceleap`.
    pub icon: String,
    /// The name its tooltip shows.
    pub name: String,
    /// The global cooldown it triggers, in seconds, or 0 for an ability
    /// off the global cooldown.
    pub gcd: f64,
}

/// The HUD's type number for an ability slot (`ICONBUTTONID_TYPE_ABILITY`).
const SLOT_ABILITY: f64 = 1.0;

/// Orders the HUD's systems after the viewer fills the feed.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FlashSet;

#[derive(Resource)]
pub struct LayoutRequest(pub usize);

#[derive(Resource)]
pub struct ScaleRequest(pub f32);

#[derive(Resource, Default)]
struct SavedProfiles(Vec<flash_hud::game::SavedProfile>);

#[derive(Resource)]
struct Overlay {
    thread: HudThread,
    image: Handle<Image>,
    size: (u32, u32),
    sent: Feed,
    shown: bool,
    reported: bool,
    /// When the HUD's cost was last written to the log.
    logged: Option<std::time::Instant>,
    /// The cursor's last position sent to the HUD, in HUD pixels.
    cursor: Option<(f64, f64)>,
    /// A mouse button went down on the HUD and is still held, so the HUD
    /// keeps the mouse until it comes up, as when dragging.
    held: bool,
    /// Whether SWTOR's `PreferencesWindow` is currently open (toggled by F10).
    prefs_open: bool,
    /// Last `PrefsDockState::open` observed from `HudThread`.
    dock_open: bool,
    /// Last OpenHero options snapshot pushed to `HudThread`.
    last_options: Option<flash_hud::OpenHeroOptions>,
    /// Last conversation state pushed to `HudThread`.
    last_dialog: flash_hud::dialog::DialogState,
}

fn all_disciplines() -> Vec<String> {
    static CACHE: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut out = Vec::new();
            for (i, (_, class_name)) in input::options::LOADOUTS.iter().enumerate() {
                for d in input::options::DISCIPLINES[i] {
                    out.push(format!("{class_name}: {} ({})", d.name, d.advanced_name));
                }
            }
            out
        })
        .clone()
}

fn current_discipline_label(g: &crate::Game) -> String {
    format!(
        "{}: {}",
        g.menu.gameplay.loadout_name(),
        g.menu.gameplay.discipline_label()
    )
}

fn build_dialog(g: &crate::Game) -> flash_hud::dialog::DialogState {
    use flash_hud::dialog::{
        ConversationStatus, ConversationType, DialogChoice, DialogState, ForceRewardType,
    };
    let subtitle_color = match g.menu.subtitle.speaker_name() {
        "Gold" => "F2CC59",
        "White" => "FFFFFF",
        "Cyan" => "7AD8FF",
        _ => "96E3FF",
    }
    .to_string();
    let subtitle_bg_alpha = f64::from(g.menu.subtitle.background) * 100.0;
    let Some(t) = g.talk.as_ref() else {
        return DialogState {
            subtitle_color,
            subtitle_bg_alpha,
            ..DialogState::default()
        };
    };
    let cnv_type = match t.walk.conversation.cnv_type {
        fmt_swtor::cnv::ConversationType::Standard => ConversationType::Standard,
        fmt_swtor::cnv::ConversationType::Kotor => ConversationType::Expanded,
        fmt_swtor::cnv::ConversationType::Comlink => ConversationType::Comlink,
    };
    let Some(n) = t.walk.node() else {
        return DialogState {
            active: true,
            cnv_type,
            player_id: PLAYER_ID,
            status: ConversationStatus::Finished,
            subtitle_color,
            subtitle_bg_alpha,
            ..DialogState::default()
        };
    };
    let scene = t.scene();
    let choices: Vec<DialogChoice> = if t.wheel_visible() {
        t.walk
            .options_for(&t.class, t.female)
            .iter()
            .enumerate()
            .map(|(i, o)| DialogChoice {
                node_id: o.id,
                text: scene.choices.get(i).cloned().unwrap_or_default(),
                index: (i + 1) as i32,
                force_reward: match o.force_reward {
                    fmt_swtor::cnv::ForceReward::None => ForceRewardType::None,
                    fmt_swtor::cnv::ForceReward::LightSide => ForceRewardType::LightSide,
                    fmt_swtor::cnv::ForceReward::DarkSide => ForceRewardType::DarkSide,
                },
                disabled: false,
                transaction: o.has_transaction(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let status = if !choices.is_empty() {
        ConversationStatus::ShowingChoices
    } else if t.walk.ended() {
        ConversationStatus::Finished
    } else {
        ConversationStatus::PlayingNode
    };
    DialogState {
        active: true,
        cnv_type,
        player_id: PLAYER_ID,
        node_id: n.id,
        speaker: scene.speaker,
        subtitle: scene.line,
        choices,
        send_immediately: true,
        // onConversationChoicesStartTimer is the multiplayer group-roll countdown
        // (it hides the wheel when it reaches 0); solo conversations have no timer.
        timer_seconds: 0.0,
        status,
        subtitle_color,
        subtitle_bg_color: "000000".to_string(),
        subtitle_bg_alpha,
    }
}

fn build_options(g: &crate::Game) -> flash_hud::OpenHeroOptions {
    let kb = &g.mapper.profiles[input::options::KEYBOARD];
    let pad = &g.mapper.profiles[input::options::PAD];
    flash_hud::OpenHeroOptions {
        hud_layout: g.menu.hud_layout_name().to_string(),
        hud_scale: f64::from(g.menu.hud_scale_value()),
        combat_style: if g.menu.action_style {
            "Action".to_string()
        } else {
            "Classic".to_string()
        },
        loadout: g.menu.gameplay.loadout_name().to_string(),
        disciplines: all_disciplines(),
        discipline: current_discipline_label(g),
        player_models: g.menu.players.clone(),
        player_model: g
            .menu
            .players
            .get(g.menu.player)
            .cloned()
            .unwrap_or_default(),
        god_mode: g.menu.gameplay.god_mode,
        autoplay: g.menu.gameplay.autoplay,
        cloth_physics: g.menu.gameplay.cloth_physics,
        mouse_speed: f64::from(kb.mouse_speed),
        stick_speed: f64::from(pad.look_speed),
        dead_zone: f64::from(pad.dead_zone),
        invert_y: kb.invert_y,
        subtitles_above: g.menu.subtitle.above,
        subtitle_scale: f64::from(g.menu.subtitle.scale),
        subtitle_bg: f64::from(g.menu.subtitle.background),
        speaker_colour: g.menu.subtitle.speaker_name().to_string(),
        cnv_sharpen: g.menu.subtitle.conversation_sharpen,
        char_upscale: g.menu.subtitle.character_upscale_2x,
    }
}

#[derive(Component)]
struct OverlayNode;

#[derive(Resource, Default)]
struct GameUiFont(Option<Handle<Font>>);

#[derive(Resource, Default)]
struct FontLibrarySwf(Option<Vec<u8>>);

pub struct FlashHudPlugin;

impl Plugin for FlashHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameUiFont>()
            .init_resource::<FontLibrarySwf>()
            .add_systems(Startup, load_game_ui_font)
            .add_systems(PostUpdate, apply_game_ui_font);
        if std::env::var("OPENHERO_FLASH_HUD")
            .is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("false"))
        {
            return;
        }
        app.init_resource::<Feed>()
            .init_resource::<menubar_ui::MenubarState>()
            .add_systems(Startup, start.after(load_game_ui_font))
            .add_systems(
                PreUpdate,
                pointer
                    .after(bevy::input::InputSystems)
                    .run_if(resource_exists::<Overlay>),
            )
            .add_systems(
                Update,
                (resize, send, show, menubar_dock, hide_own_combat_panels, step_aside)
                    .chain()
                    .in_set(FlashSet),
            );
    }
}

/// Load `SWTOREuro` from `/resources/gfx/fonts/swtor_fonts.gfx` into Bevy's
/// font assets so the viewer's own panels match the game's typography.
fn load_game_ui_font(
    shared: Option<Res<viewer::SharedInstall>>,
    mut ui_font: ResMut<GameUiFont>,
    mut font_swf: ResMut<FontLibrarySwf>,
    mut fonts: ResMut<Assets<Font>>,
) {
    let owned;
    let install: &tor_vfs::Install = if let Some(shared) = shared.as_deref() {
        &shared.0
    } else {
        let Some(root) = tor_vfs::Install::find() else {
            return;
        };
        let Ok(opened) = tor_vfs::Install::open(&root) else {
            return;
        };
        owned = opened;
        &owned
    };
    match flash_hud::load_game_ttf_and_swf(install, "SWTOREuro", false, false) {
        Ok((bytes, swf)) => {
            ui_font.0 = Some(fonts.add(Font::from_bytes(bytes)));
            font_swf.0 = Some(swf);
            info!("loaded SWTOREuro from swtor_fonts.gfx for UI text");
        }
        Err(error) => warn!("could not extract SWTOREuro for UI text: {error}"),
    }
}

/// Apply the game's UI font to every newly spawned Bevy `TextFont` that uses
/// the default font source.
fn apply_game_ui_font(ui_font: Res<GameUiFont>, mut query: Query<&mut TextFont, Added<TextFont>>) {
    let Some(handle) = &ui_font.0 else {
        return;
    };
    for mut tf in &mut query {
        if tf.font == FontSource::default() {
            tf.font = FontSource::Handle(handle.clone());
        }
    }
}

fn window_size(windows: &Query<&Window, With<PrimaryWindow>>) -> (u32, u32) {
    windows
        .single()
        .map(|w| (w.physical_width().max(1), w.physical_height().max(1)))
        .unwrap_or((1920, 1080))
}

fn start(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut game: ResMut<crate::Game>,
    mut font_swf: ResMut<FontLibrarySwf>,
) {
    game.flash_hud = true;
    let size = window_size(&windows);
    let thread = HudThread::start_with_fonts(
        || {
            let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
            tor_vfs::Install::open(&root).map_err(|e| e.to_string())
        },
        size.0,
        size.1,
        font_swf.0.take(),
    );
    let saved_scale = game.menu.hud_scale_value();
    if (saved_scale - 1.0).abs() > 0.001 {
        thread.set_scale(f64::from(saved_scale));
    }
    let image = images.add(blank(1, 1));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        ImageNode::new(image.clone()),
        // Behind the viewer's own panels, which stay on top.
        GlobalZIndex(-1),
        Visibility::Hidden,
        OverlayNode,
    ));
    let saved = tor_vfs::Install::find()
        .map(|root| flash_hud::game::discover_profiles(&root))
        .unwrap_or_default();
    commands.insert_resource(SavedProfiles(saved.0));
    menubar_ui::setup_dock(&mut commands);
    commands.insert_resource(Overlay {
        thread,
        image,
        size,
        sent: Feed::default(),
        shown: false,
        reported: false,
        logged: None,
        cursor: None,
        held: false,
        prefs_open: false,
        dock_open: false,
        last_options: None,
        last_dialog: flash_hud::dialog::DialogState::default(),
    });
}

/// Below this alpha (of 255) a HUD pixel counts as see-through, so a click
/// there reaches the world.
const SOLID_ALPHA: u8 = 16;

/// Passes the mouse to the SWTOR HUD and takes back what the HUD sent.
///
/// The cursor counts as over the HUD where the HUD's last drawn frame is
/// not see-through. While it is, or while a button that went down there is
/// held, the HUD gets the clicks and the wheel, and `Game::hud_pointer`
/// tells the viewer's own mouse handling to leave them alone. The HUD
/// always gets the cursor's moves, so its buttons can light up and go dark.
/// While the cursor is hidden for mouse look, the HUD is told it left.
fn pointer(
    mut commands: Commands,
    mut overlay: ResMut<Overlay>,
    mut game: ResMut<crate::Game>,
    images: Res<Assets<Image>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    wheel: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    windows: Query<(&Window, &bevy::window::CursorOptions), With<PrimaryWindow>>,
    profiles: Option<Res<SavedProfiles>>,
) {
    let opts = build_options(&game);
    if overlay.last_options.as_ref() != Some(&opts) {
        overlay.thread.set_options(opts.clone());
        overlay.last_options = Some(opts);
    }
    let dialog = build_dialog(&game);
    if overlay.last_dialog != dialog {
        overlay.thread.set_dialog(dialog.clone());
        overlay.last_dialog = dialog;
    }
    if game.talk.is_some() && keys.just_pressed(KeyCode::Space) {
        overlay.thread.skip_dialog(true);
    }
    if keys.just_pressed(KeyCode::F10) {
        game.flash_prefs_open = !game.flash_prefs_open;
    }
    if overlay.prefs_open != game.flash_prefs_open {
        overlay.prefs_open = game.flash_prefs_open;
        overlay.thread.invoke(
            "onChangedPreferencesWindowEnabled",
            vec![Value::Bool(overlay.prefs_open)],
        );
    } else {
        let dock_open = overlay.thread.prefs_dock().open;
        if dock_open != overlay.dock_open {
            overlay.dock_open = dock_open;
            if dock_open != game.flash_prefs_open {
                game.flash_prefs_open = dock_open;
                overlay.prefs_open = dock_open;
            }
        }
    }
    let o = &mut *overlay;
    // Slot clicks and preference changes the HUD sent back.
    for (name, args) in o.thread.take_commands() {
        let first = args.first().and_then(|v| match v {
            Value::Number(n) => Some(*n),
            _ => None,
        });
        match (name.as_str(), first) {
            ("cmdUseQckLink", Some(n)) if (1.0..=12.0).contains(&n) => {
                game.hud_clicks.push(n as u8 - 1)
            }
            ("cmdSetOptionValue" | "cmdOptionPreChangeCallback", _) => {
                let id = match args.first() {
                    Some(Value::String(s)) => s.as_str(),
                    _ => "",
                };
                let val_buf: String;
                let val = match args.get(1) {
                    Some(Value::String(s)) => s.as_str(),
                    Some(Value::Number(n)) => {
                        val_buf = n.to_string();
                        val_buf.as_str()
                    }
                    Some(Value::Bool(b)) => {
                        if *b {
                            "true"
                        } else {
                            "false"
                        }
                    }
                    _ => "",
                };
                match id {
                    "openhero_hud_layout" => {
                        if let Some(idx) = game.menu.hud_profiles.iter().position(|n| n == val) {
                            game.menu.hud_profile = idx;
                        }
                        let xml = profiles
                            .as_deref()
                            .and_then(|p| p.0.iter().find(|item| item.name == val))
                            .and_then(|p| std::fs::read_to_string(&p.path).ok());
                        o.thread.set_profile(xml);
                    }
                    "openhero_hud_scale" => {
                        if let Ok(s) = val.parse::<f64>() {
                            game.menu.hud_scale = s as f32;
                            o.thread.set_scale(s);
                            crate::save_hud_scale(game.menu.hud_scale);
                        }
                    }
                    "openhero_god_mode" => {
                        let on = val == "true" || val == "1";
                        game.menu.gameplay.god_mode = on;
                        if let Some(me) =
                            game.world.units.iter_mut().find(|u| u.id == viewer::PLAYER)
                        {
                            me.god_mode = on;
                            if on {
                                me.hp = me.max_hp;
                            }
                        }
                    }
                    "openhero_autoplay" => {
                        let on = val == "true" || val == "1";
                        game.menu.gameplay.autoplay = on;
                        if !on {
                            game.movement = (0.0, 0.0);
                        }
                    }
                    "openhero_cloth_physics" => {
                        game.menu.gameplay.cloth_physics = val == "true" || val == "1";
                    }
                    "openhero_combat_style" => {
                        let action = val == "Action";
                        game.menu.action_style = action;
                        crate::set_style(&mut game, action, true);
                    }
                    "openhero_loadout" => {
                        if let Some(idx) = input::options::LOADOUTS
                            .iter()
                            .position(|(_, name)| *name == val)
                        {
                            game.menu.gameplay.loadout = idx;
                            game.menu.gameplay.discipline = 0;
                            commands.insert_resource(crate::LoadoutRequest);
                        }
                    }
                    "openhero_discipline" => {
                        'found: for (li, (_, class_name)) in
                            input::options::LOADOUTS.iter().enumerate()
                        {
                            for (di, d) in input::options::DISCIPLINES[li].iter().enumerate() {
                                if format!("{class_name}: {} ({})", d.name, d.advanced_name) == val
                                {
                                    game.menu.gameplay.loadout = li;
                                    game.menu.gameplay.discipline = di;
                                    commands.insert_resource(crate::LoadoutRequest);
                                    break 'found;
                                }
                            }
                        }
                    }
                    "openhero_player_model" => {
                        if let Some(idx) = game.menu.players.iter().position(|m| m == val) {
                            game.menu.player = idx;
                            commands.insert_resource(crate::PlayerModelRequest);
                        }
                    }
                    "openhero_char_creator" => {
                        o.prefs_open = false;
                        game.flash_prefs_open = false;
                        o.thread.invoke(
                            "onChangedPreferencesWindowEnabled",
                            vec![Value::Bool(false)],
                        );
                        commands.insert_resource(crate::creator::CreatorRequest);
                    }
                    "openhero_spawn_enemy" => {
                        o.prefs_open = false;
                        game.flash_prefs_open = false;
                        o.thread.invoke(
                            "onChangedPreferencesWindowEnabled",
                            vec![Value::Bool(false)],
                        );
                        commands.insert_resource(crate::spawner::OpenRequest);
                    }
                    "openhero_remove_enemies" => {
                        commands.insert_resource(crate::spawner::RemoveRequest);
                    }
                    "openhero_test_area" => {
                        o.prefs_open = false;
                        game.flash_prefs_open = false;
                        o.thread.invoke(
                            "onChangedPreferencesWindowEnabled",
                            vec![Value::Bool(false)],
                        );
                        commands.insert_resource(crate::TestAreaRequest);
                    }
                    "openhero_reset_controls" => {
                        let (kb, pad) = input::options::defaults(game.menu.action_style);
                        game.mapper.profiles[input::options::KEYBOARD] = kb;
                        game.mapper.profiles[input::options::PAD] = pad;
                        crate::save_profiles(&mut game);
                    }
                    "openhero_mouse_speed" => {
                        if let Ok(v) = val.parse::<f32>() {
                            game.mapper.profiles[input::options::KEYBOARD].mouse_speed =
                                v.clamp(0.1, 5.0);
                        }
                    }
                    "openhero_stick_speed" => {
                        if let Ok(v) = val.parse::<f32>() {
                            game.mapper.profiles[input::options::PAD].look_speed =
                                v.clamp(0.5, 8.0);
                        }
                    }
                    "openhero_dead_zone" => {
                        if let Ok(v) = val.parse::<f32>() {
                            game.mapper.profiles[input::options::PAD].dead_zone =
                                v.clamp(0.0, 0.5);
                        }
                    }
                    "openhero_invert_y" => {
                        let on = val == "true" || val == "1";
                        for p in &mut game.mapper.profiles {
                            p.invert_y = on;
                        }
                    }
                    "openhero_subtitles_above" => {
                        game.menu.subtitle.above = val == "true" || val == "1";
                    }
                    "openhero_subtitle_size" => {
                        if let Ok(v) = val.parse::<f32>() {
                            game.menu.subtitle.scale = v.clamp(0.8, 1.6);
                        }
                    }
                    "openhero_subtitle_bg" => {
                        if let Ok(v) = val.parse::<f32>() {
                            game.menu.subtitle.background = v.clamp(0.0, 0.8);
                        }
                    }
                    "openhero_speaker_colour" => {
                        if let Some(idx) = input::options::SPEAKER_COLOURS
                            .iter()
                            .position(|(name, _)| *name == val)
                        {
                            game.menu.subtitle.speaker = idx;
                        }
                    }
                    "openhero_cnv_sharpen" => {
                        game.menu.subtitle.conversation_sharpen = val == "true" || val == "1";
                    }
                    "openhero_char_upscale" => {
                        game.menu.subtitle.character_upscale_2x = val == "true" || val == "1";
                    }
                    _ => debug!("SWTOR HUD option {id} = {val}"),
                }
            }
            ("OnCancelChangeOptionValues", _) => {
                o.prefs_open = false;
                game.flash_prefs_open = false;
            }
            ("cmdConversationChoiceRequest" | "cmdCommitConversationRequest", _) => {
                let choice_idx = args.get(1).and_then(|v| match v {
                    Value::Number(n) => Some(*n as usize),
                    _ => None,
                });
                if let (Some(t), Some(idx)) = (game.talk.as_mut(), choice_idx)
                    && idx >= 1
                    && t.walk.pick_for(&t.class, t.female, idx - 1)
                {
                    t.walk.skip_silent_routing(&t.class, t.female);
                    t.selected = 0;
                    t.stop_voice = true;
                }
            }
            ("cmdConversationSkip", _) => {
                if let Some(t) = game.talk.as_mut()
                    && !t.wheel_visible()
                {
                    t.stop_voice = true;
                    if t.walk.pick_for(&t.class, t.female, 0) {
                        t.walk.skip_silent_routing(&t.class, t.female);
                    }
                }
            }
            ("cmdOpenHeroMenubarSelect", _) => {
                let id = match args.first() {
                    Some(Value::String(s)) => s.as_str(),
                    _ => "",
                };
                match id {
                    "openhero_creator" => {
                        commands.insert_resource(crate::creator::CreatorRequest);
                    }
                    "openhero_spawner" => {
                        commands.insert_resource(crate::spawner::OpenRequest);
                    }
                    "openhero_remove_enemies" => {
                        commands.insert_resource(crate::spawner::RemoveRequest);
                    }
                    "openhero_test_area" => {
                        commands.insert_resource(crate::TestAreaRequest);
                    }
                    _ => {}
                }
            }
            ("cmdPlaySound", _) => {
                if let Some(Value::String(sound)) = args.first()
                    && o.prefs_open
                    && sound.to_ascii_lowercase().contains("close")
                {
                    o.prefs_open = false;
                    game.flash_prefs_open = false;
                }
            }
            _ => debug!("SWTOR HUD sent {name} {args:?}, which nothing answers yet"),
        }
    }
    let Ok((window, cursor)) = windows.single() else {
        return;
    };
    let scale = f64::from(window.scale_factor());
    let at = window
        .cursor_position()
        .filter(|_| cursor.visible && o.shown)
        .map(|p| (f64::from(p.x) * scale, f64::from(p.y) * scale));
    let Some((x, y)) = at else {
        if o.cursor.take().is_some() {
            o.thread.mouse(flash_hud::Mouse::Leave);
        }
        o.held = false;
        game.hud_pointer = false;
        return;
    };
    let dock = o.thread.prefs_dock();
    let in_dock = dock.open
        && dock.menubar_page_active
        && dock.rect.is_some_and(|[x0, y0, x1, y1]| {
            x >= f64::from(x0) && x <= f64::from(x1) && y >= f64::from(y0) && y <= f64::from(y1)
        });
    if in_dock && !o.held {
        if o.cursor.take().is_some() {
            o.thread.mouse(flash_hud::Mouse::Leave);
        }
        game.hud_pointer = true;
        return;
    }
    if o.cursor != Some((x, y)) {
        o.thread.mouse(flash_hud::Mouse::Move { x, y });
        o.cursor = Some((x, y));
    }
    let solid = images.get(&o.image).is_some_and(|image| {
        let (w, h) = (image.width() as usize, image.height() as usize);
        let (px, py) = (x as usize, y as usize);
        px < w
            && py < h
            && image
                .data
                .as_ref()
                .and_then(|d| d.get((py * w + px) * 4 + 3))
                .is_some_and(|&a| a >= SOLID_ALPHA)
    });
    let over = solid || o.held;
    for (button, right) in [(MouseButton::Left, false), (MouseButton::Right, true)] {
        if over && mouse.just_pressed(button) {
            o.thread.mouse(flash_hud::Mouse::Down { x, y, right });
            o.held = true;
        }
        if o.held && mouse.just_released(button) {
            o.thread.mouse(flash_hud::Mouse::Up { x, y, right });
        }
    }
    if over && wheel.delta.y != 0.0 {
        o.thread
            .mouse(flash_hud::Mouse::Wheel(f64::from(wheel.delta.y)));
    }
    // The world gets the mouse back once every button is up.
    game.hud_pointer = over;
    if !mouse.pressed(MouseButton::Left) && !mouse.pressed(MouseButton::Right) {
        o.held = false;
    }
}

fn blank(width: u32, height: u32) -> Image {
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        vec![0; (width * height * 4) as usize],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

fn resize(mut overlay: ResMut<Overlay>, windows: Query<&Window, With<PrimaryWindow>>) {
    let size = window_size(&windows);
    if size != overlay.size {
        overlay.size = size;
        overlay.thread.resize(size.0, size.1);
    }
}

/// Send the HUD what changed since the last frame.
fn send(
    mut commands: Commands,
    mut overlay: ResMut<Overlay>,
    feed: Res<Feed>,
    mut game: Option<ResMut<viewer::Game>>,
    profiles: Option<Res<SavedProfiles>>,
    layout_req: Option<Res<LayoutRequest>>,
    scale_req: Option<Res<ScaleRequest>>,
) {
    if let (Some(g), Some(profiles)) = (game.as_deref_mut(), profiles.as_deref())
        && g.menu.hud_profiles.is_empty()
    {
        let mut names = vec!["Default".to_string()];
        names.extend(profiles.0.iter().map(|p| p.name.clone()));
        let active_idx = tor_vfs::Install::find()
            .and_then(|root| flash_hud::game::discover_profiles(&root).1)
            .and_then(|cur| names.iter().position(|n| n == &cur))
            .unwrap_or(0);
        g.menu.hud_profiles = names;
        g.menu.hud_profile = active_idx;
    }
    if let Some(req) = layout_req {
        commands.remove_resource::<LayoutRequest>();
        let xml = req
            .0
            .checked_sub(1)
            .and_then(|idx| profiles.as_deref().and_then(|p| p.0.get(idx)))
            .and_then(|p| std::fs::read_to_string(&p.path).ok());
        overlay.thread.set_profile(xml);
    }
    if let Some(req) = scale_req {
        commands.remove_resource::<ScaleRequest>();
        overlay.thread.set_scale(f64::from(req.0));
    }
    // A key press is an event, not a state: the same press on two frames
    // in a row is two presses, so keys skip the comparison below.
    if feed.is_changed() {
        for &(slot, down) in &feed.keys {
            overlay.thread.invoke(
                "onPlayerQuickslotInputEvent",
                vec![
                    Value::Number(MAIN_BAR),
                    Value::Number(f64::from(slot)),
                    Value::Bool(down),
                ],
            );
        }
    }
    if *feed == overlay.sent {
        return;
    }
    let before = overlay.sent.clone();
    let thread = &overlay.thread;
    if let Some(player) = &feed.player {
        if before.player.is_none() {
            thread.invoke("setPlayerId", vec![Value::Number(PLAYER_ID)]);
            thread.invoke("onChangedPlayerEnergyStyle", vec![Value::Number(2.0)]);
            thread.invoke(
                "setCharacterResourceStyle",
                vec![Value::Number(PLAYER_ID), Value::Number(2.0)],
            );
        }
        send_unit(
            thread,
            PLAYER_ID,
            player,
            before.player.as_ref(),
            feed.clock,
        );
    }
    let target_id = |u: &Unit| TARGET_BASE + u.sim_id as f64;
    match (&feed.target, &before.target) {
        (Some(target), old) => {
            let changed_target = old.as_ref().is_none_or(|o| o.sim_id != target.sim_id);
            if changed_target {
                thread.invoke("onChangedTargetId", vec![Value::Number(target_id(target))]);
            }
            let old = old.as_ref().filter(|_| !changed_target);
            send_unit(thread, target_id(target), target, old, feed.clock);
            if let Some(d) = target.distance
                && old
                    .and_then(|o| o.distance)
                    .is_none_or(|o| (o - d).abs() >= 0.01)
            {
                thread.invoke("onChangedTargetRange", vec![Value::Number(d)]);
            }
        }
        (None, Some(_)) => thread.invoke("onChangedTargetId", vec![Value::Number(0.0)]),
        (None, None) => {}
    }
    if feed.bar != before.bar {
        send_bar(thread, &feed.bar);
    }
    // A sim time in ms turns into a wall-clock end, the sim running at
    // real speed.
    let timer = |ends: i64, length: i64| flash_hud::game::Timer {
        ends: std::time::Instant::now()
            + std::time::Duration::from_millis((ends - feed.clock.0).max(0) as u64),
        duration: length as f64 / 1000.0,
    };
    if feed.cooldowns != before.cooldowns {
        for &(id, ends, length) in &feed.cooldowns {
            if !before.cooldowns.contains(&(id, ends, length)) {
                let t = timer(ends, length);
                thread.set_timer(id, Some(t));
                // The HUD's timers learn of a cooldown from the game, which
                // calls this with the time left and the whole length.
                thread.invoke_function(
                    "updatePlayerAbilityTimers",
                    vec![
                        Value::Number(f64::from(id)),
                        Value::Number(TIMER_ABILITY_COOLDOWN),
                        Value::Number(t.remaining()),
                        Value::Number(t.duration),
                    ],
                );
            }
        }
        for &(id, _, length) in &before.cooldowns {
            if !feed.cooldowns.iter().any(|c| c.0 == id) {
                thread.set_timer(id, None);
                thread.invoke_function(
                    "updatePlayerAbilityTimers",
                    vec![
                        Value::Number(f64::from(id)),
                        Value::Number(TIMER_ABILITY_COOLDOWN),
                        Value::Number(0.0),
                        Value::Number(length as f64 / 1000.0),
                    ],
                );
            }
        }
    }
    if feed.gcd != before.gcd {
        match feed.gcd {
            Some((ends, length)) => {
                thread.set_gcd(Some(timer(ends, length)));
                thread.invoke(
                    "setGlobalCooldownTime",
                    vec![Value::Number(length as f64 / 1000.0)],
                );
            }
            None => thread.set_gcd(None),
        }
    }
    overlay.sent = feed.clone();
}

/// Fill the main bar: empty every slot, then send each ability with the
/// fields `IconButtonIdAbility.update` takes, in its order. The HUD asks for
/// the icon and the name by the slot's id, so those go first.
fn send_bar(thread: &HudThread, bar: &[Slot]) {
    let n = Value::Number;
    // Slot 0, or no type, empties every slot of every bar.
    thread.invoke("onChangedQuickSlot", vec![n(0.0), Value::Null]);
    for (i, slot) in bar.iter().enumerate() {
        thread.set_ability(
            slot.id,
            flash_hud::game::Ability {
                icon: slot.icon.clone(),
                name: slot.name.clone(),
                gcd: slot.gcd,
            },
        );
        thread.invoke(
            "onChangedQuickSlot",
            vec![
                n(i as f64 + 1.0),
                n(SLOT_ABILITY),
                n(f64::from(slot.id)), // abilityID
                n(0.0),                // rangeEnum: in range
                Value::Bool(false),    // isInUse
                n(f64::from(slot.id)), // timerID: the ability's own
                n(0.0),                // timerChargeID
                n(0.0),                // quantity
                n(0.0),                // maxQuantity
                n(0.0),                // containerID
                n(1.0),                // rank
                Value::Bool(false),    // isQueued
                Value::Bool(false),    // isAutoCastOn
                n(PLAYER_ID),          // abilityOwner
            ],
        );
    }
}

/// One unit's fields, each sent only when it differs from `old`.
fn send_unit(thread: &HudThread, id: f64, unit: &Unit, old: Option<&Unit>, clock: Clock) {
    let n = Value::Number;
    let differs = |f: &dyn Fn(&Unit) -> f64| old.is_none_or(|o| f(o) != f(unit));
    if old.is_none_or(|o| o.name != unit.name) {
        thread.invoke(
            "setCharacterName",
            vec![n(id), Value::String(unit.name.clone())],
        );
    }
    if old.is_none_or(|o| o.class != unit.class) {
        thread.invoke(
            "setCharacterClass",
            vec![n(id), Value::String(unit.class.clone())],
        );
    }
    let old_cast = old.and_then(|o| o.cast.as_ref());
    if unit.cast.as_ref() != old_cast {
        if let Some(c) = old_cast {
            thread.invoke(
                "setCharacterCastState",
                vec![n(id), n(f64::from(c.ability)), n(CAST_STOPPED)],
            );
        }
        if let Some(c) = &unit.cast {
            thread.invoke(
                "setCharacterCast",
                vec![
                    n(id),
                    n(f64::from(c.ability)),
                    Value::String(c.name.clone()),
                    Value::String(c.icon.clone()),
                    n(c.length as f64 / 1000.0),
                    n((c.ends - clock.0).max(0) as f64 / 1000.0),
                    Value::Bool(c.channel),
                ],
            );
        }
    }
    if old.is_none_or(|o| o.npc != unit.npc) {
        thread.invoke("setCharacterIsNPC", vec![n(id), Value::Bool(unit.npc)]);
    }
    for (event, get) in [
        (
            "setCharacterLevel",
            (&|u: &Unit| f64::from(u.level)) as &dyn Fn(&Unit) -> f64,
        ),
        ("setCharacterMaxHealth", &|u: &Unit| u.max_hp),
        ("setCharacterHealth", &|u: &Unit| u.hp),
        ("setCharacterMaxResource", &|u: &Unit| u.max_resource),
        ("setCharacterResource", &|u: &Unit| u.resource),
    ] {
        if differs(get) {
            thread.invoke(event, vec![n(id), n(get(unit))]);
        }
    }
}

/// Copy the newest drawn frame into the overlay image.
fn show(
    mut overlay: ResMut<Overlay>,
    mut images: ResMut<Assets<Image>>,
    mut node: Query<&mut Visibility, With<OverlayNode>>,
) {
    let status = overlay.thread.status();
    if let Some(error) = status.failed.as_ref()
        && !overlay.reported
    {
        warn!("SWTOR HUD did not start: {error}");
        overlay.reported = true;
    }
    // The HUD's cost, every 15 seconds, so a slow HUD shows in the log.
    if overlay.shown && overlay.logged.is_none_or(|t| t.elapsed().as_secs() >= 15) {
        info!(
            "SWTOR HUD costs {:.1} ms a step and {:.1} ms a drawn frame, on its own thread",
            status.tick_ms, status.render_ms
        );
        overlay.logged = Some(std::time::Instant::now());
    }
    let Some(frame) = overlay.thread.take_frame() else {
        return;
    };
    let handle = overlay.image.clone();
    let fits = images
        .get(&handle)
        .is_some_and(|i| i.width() == frame.width && i.height() == frame.height);
    if fits {
        if let Some(mut image) = images.get_mut(&handle)
            && let Some(old) = image.data.replace(frame.rgba)
        {
            overlay.thread.recycle_buffer(old);
        }
    } else {
        let mut image = blank(frame.width, frame.height);
        image.data = Some(frame.rgba);
        let _ = images.insert(&handle, image);
    }
    if !overlay.shown {
        overlay.shown = true;
        info!("SWTOR HUD is drawing ({} by {})", frame.width, frame.height);
        for mut v in &mut node {
            *v = Visibility::Visible;
        }
    }
}

/// While the SWTOR HUD draws, the viewer's own combat panels stay hidden.
fn hide_own_combat_panels(overlay: Res<Overlay>, mut parts: Query<(&hud::Part, &mut Visibility)>) {
    if !overlay.shown {
        return;
    }
    for (part, mut v) in &mut parts {
        if part.0 == hud::Kind::Combat {
            *v = Visibility::Hidden;
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn menubar_dock(
    commands: Commands,
    overlay: Res<Overlay>,
    mut state: ResMut<menubar_ui::MenubarState>,
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    dock_q: Query<(Entity, &mut Node, &mut Visibility), With<menubar_ui::MenubarDockRoot>>,
    ghost_q: Query<
        (Entity, &mut Node, &mut Visibility),
        (
            With<menubar_ui::MenubarDragGhost>,
            Without<menubar_ui::MenubarDockRoot>,
        ),
    >,
    toggles: Query<(&Interaction, &menubar_ui::CategoryToggle), Changed<Interaction>>,
    hide_btns: Query<(&Interaction, &menubar_ui::ItemHideBtn), Changed<Interaction>>,
    resets: Query<&Interaction, (With<menubar_ui::ResetBtn>, Changed<Interaction>)>,
    rows: Query<(&Interaction, &menubar_ui::ItemRow)>,
    cols: Query<(&Interaction, &menubar_ui::CategoryColumn)>,
    ui_scale: Res<UiScale>,
    font: Option<Res<GameUiFont>>,
) {
    if overlay.shown && !state.applied_once {
        state.applied_once = true;
        overlay.thread.set_menubar(state.config.clone());
    }
    let dock = overlay.thread.prefs_dock();
    let active = overlay.shown && dock.open && dock.menubar_page_active;
    menubar_ui::update_dock(
        commands,
        &mut *state,
        mouse,
        windows,
        dock_q,
        ghost_q,
        toggles,
        hide_btns,
        resets,
        rows,
        cols,
        ui_scale.0,
        font,
        dock.rect,
        active,
        overlay.size,
    );
    if state.dirty {
        state.dirty = false;
        overlay.thread.set_menubar(state.config.clone());
    }
}

/// While the character creator is open, the SWTOR HUD is hidden, so the
/// panel and the character are all that is on screen.
fn step_aside(
    overlay: Res<Overlay>,
    creating: Option<Res<crate::creator::CreatorScreen>>,
    mut node: Query<&mut Visibility, With<OverlayNode>>,
) {
    if !overlay.shown {
        return;
    }
    let want = if creating.is_some() {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };
    for mut v in &mut node {
        if *v != want {
            *v = want;
        }
    }
}
