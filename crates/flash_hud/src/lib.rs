//! SWTOR's own HUD, run in Ruffle and fed by OpenHero.
//!
//! The game's interface is a Scaleform program, `ui_hud`, written in
//! ActionScript 2. It loads 42 smaller movies (the menu bar, unit frames,
//! action bars and the rest), lays them out from a GUI profile and draws
//! whatever the game tells it. This crate plays the game's side:
//!
//! - it serves every movie straight from the install, converted to plain SWF
//!   with its texture cuts as bitmaps ([`convert`]);
//! - it answers the HUD's calls to the game (`getsGUIColorTable`,
//!   `cmdLocalizedString` and the number formats) and translates the
//!   `loc:<id>:<table>` keys in its text;
//! - once the movies are in, it replays the default GUI profile, which places
//!   every window, and then passes on the events the host sends
//!   ([`FlashHud::invoke`]), such as a unit's name, level and health.
//!
//! Ruffle draws on its own wgpu device into a texture. [`FlashHud::render`]
//! reads that texture back as RGBA for the host to show over its own frame.

pub mod convert;
pub mod dialog;
pub mod flytext;
pub mod game;
pub mod gpu_blit;
pub mod menubar;
pub mod nameplates;
pub mod panels;
pub mod quad;
pub mod space_overlay;
pub mod thread;
pub mod ttf;

pub use gpu_blit::{GpuFrame, SharedGpu};
pub use ruffle_core::events::{
    KeyDescriptor, KeyLocation, LogicalKey, NamedKey, PhysicalKey, TextControlCode,
};
pub use ruffle_core::external::{PrefsDockState, Value};
pub use ruffle_render_wgpu::wgpu;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ruffle_core::backend::log::LogBackend;
use ruffle_core::backend::navigator::{NullExecutor, NullNavigatorBackend};
use ruffle_core::backend::ui::FontDefinition;
use ruffle_core::context::UpdateContext;
use ruffle_core::external::{ExternalInterfaceProvider, FsCommandProvider};
use ruffle_core::font::DefaultFont;
use ruffle_core::{
    FloatDuration, Player, PlayerBuilder, StageAlign, StageScaleMode, ViewportDimensions, swf,
};
use ruffle_render_wgpu::backend::{
    WgpuRenderBackend, create_wgpu_instance, request_adapter_and_device,
};
use ruffle_render_wgpu::descriptors::Descriptors;
use ruffle_render_wgpu::target::TextureTarget;

pub use game::{FONT_LIBRARY, GameData, OptionValue, ProfileOption};
pub use thread::{Frame, HudThread, Status};

/// One visible element in the Flash HUD's Ruffle display tree.
#[derive(Debug, Clone, PartialEq)]
pub struct UiElement {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub text: Option<String>,
    pub clickable: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Read SWTOR's shared font library from `install` and encode the named face
/// (such as `"SWTOREuro"`) as TrueType (`.ttf`) bytes for Bevy's UI, returning
/// both the extracted `.ttf` bytes and the converted `swtor_fonts` SWF bytes.
pub fn load_game_ttf_and_swf(
    install: &tor_vfs::Install,
    family: &str,
    bold: bool,
    italic: bool,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let raw = install
        .read(FONT_LIBRARY)
        .ok_or_else(|| format!("{FONT_LIBRARY} is not in the install"))?
        .map_err(|e| format!("{FONT_LIBRARY} did not read: {e}"))?;
    let (swf, _) = convert::convert(&raw, |_| None)?;
    let ttf = ttf::extract_ttf(&swf, family, bold, italic)?;
    Ok((ttf, swf))
}

/// Read SWTOR's shared font library from `install` and encode the named face
/// (such as `"SWTOREuro"`) as TrueType (`.ttf`) bytes for Bevy's UI.
pub fn load_game_ttf(
    install: &tor_vfs::Install,
    family: &str,
    bold: bool,
    italic: bool,
) -> Result<Vec<u8>, String> {
    load_game_ttf_and_swf(install, family, bold, italic).map(|(ttf, _)| ttf)
}

/// Where the HUD's code keeps the profile manager whose
/// `handleGUIOptionChange` the game calls once per saved option.
const PROFILE_MANAGER: &str = "as.UI.Managers.GUIProfileManager.GUIProfileManager";
/// The HUD's event hub: `dispatchInvokeEvent(name, [args])`.
const INVOKES: &str = "api.invokes";
/// The HUD's `InvokeFunctions` object: the functions the game calls by name.
const INVOKE_FUNCTIONS: &str = "api.invokes.invokeFunctions";
/// Live OpenHero option values mirrored into SWTOR's `PreferencesWindow`
/// `OpenHero` tab.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenHeroOptions {
    pub hud_layout: String,
    pub hud_scale: f64,
    pub combat_style: String,
    pub loadouts: Vec<String>,
    pub loadout: String,
    pub disciplines: Vec<String>,
    pub discipline: String,
    pub player_models: Vec<String>,
    pub player_model: String,
    pub god_mode: bool,
    pub autoplay: bool,
    pub cloth_physics: bool,
    /// The prop detail level's name, such as "High".
    pub prop_detail: String,
    pub mouse_speed: f64,
    pub stick_speed: f64,
    pub dead_zone: f64,
    pub invert_y: bool,
    pub subtitles_above: bool,
    pub subtitle_scale: f64,
    pub subtitle_bg: f64,
    pub speaker_colour: String,
    pub cnv_sharpen: bool,
    pub char_upscale: bool,
}

impl Default for OpenHeroOptions {
    fn default() -> Self {
        Self {
            hud_layout: String::new(),
            hud_scale: 1.0,
            combat_style: "Classic".to_string(),
            loadouts: Vec::new(),
            loadout: "Jedi Knight".to_string(),
            disciplines: Vec::new(),
            discipline: String::new(),
            player_models: Vec::new(),
            player_model: String::new(),
            god_mode: false,
            autoplay: false,
            cloth_physics: true,
            prop_detail: "High".to_string(),
            mouse_speed: 1.0,
            stick_speed: 2.5,
            dead_zone: 0.15,
            invert_y: false,
            subtitles_above: true,
            subtitle_scale: 1.0,
            subtitle_bg: 0.0,
            speaker_colour: "gold".to_string(),
            cnv_sharpen: false,
            char_upscale: false,
        }
    }
}

/// Builds the flat option stream for `PreferencesWindow.parseOptionData`,
/// injecting an `OpenHero` tab with our testing controls.
fn option_description_data(game: &GameData, opts: &OpenHeroOptions) -> Value {
    let mut layouts = vec!["Default".to_string()];
    let mut active_layout = "Default".to_string();
    if let Some(root) = game.install_root() {
        let (profiles, current) = game::discover_profiles(&root);
        for p in &profiles {
            layouts.push(p.name.clone());
        }
        if !opts.hud_layout.is_empty() && layouts.iter().any(|n| n == &opts.hud_layout) {
            active_layout = opts.hud_layout.clone();
        } else if let Some(cur) = current
            && layouts.iter().any(|n| n == &cur)
        {
            active_layout = cur;
        }
    }

    let mut out: Vec<Value> = vec![Value::Number(0.0)];
    let mut count = 0usize;
    let push_common = |out: &mut Vec<Value>,
                       count: &mut usize,
                       kind: f64,
                       page: &str,
                       id: &str,
                       name: &str,
                       tip: &str| {
        *count += 1;
        out.push(Value::Number(kind));
        out.push(Value::String(id.to_string()));
        out.push(Value::String(name.to_string()));
        out.push(Value::String(page.to_string()));
        out.push(Value::String("OpenHero".to_string()));
        out.push(Value::String(tip.to_string()));
        out.push(Value::String(name.to_string()));
        out.push(Value::Null);
        out.push(Value::Null);
        out.push(Value::Bool(true));
        out.push(Value::Bool(true));
        out.push(Value::Number(0.0));
    };
    let push_bool = |out: &mut Vec<Value>,
                     count: &mut usize,
                     page: &str,
                     id: &str,
                     name: &str,
                     tip: &str,
                     default_val: bool,
                     current_val: bool| {
        push_common(out, count, 1.0, page, id, name, tip);
        out.push(Value::Bool(default_val));
        out.push(Value::Bool(current_val));
        out.push(Value::Bool(current_val));
    };
    let push_float = |out: &mut Vec<Value>,
                      count: &mut usize,
                      page: &str,
                      id: &str,
                      name: &str,
                      tip: &str,
                      default_val: f64,
                      current_val: f64,
                      min_val: f64,
                      max_val: f64,
                      step: f64| {
        push_common(out, count, 2.0, page, id, name, tip);
        out.push(Value::Number(default_val));
        out.push(Value::Number(current_val));
        out.push(Value::Number(current_val));
        out.push(Value::Number(min_val));
        out.push(Value::Number(max_val));
        out.push(Value::Number(step));
    };
    let push_enum = |out: &mut Vec<Value>,
                     count: &mut usize,
                     page: &str,
                     id: &str,
                     name: &str,
                     tip: &str,
                     default_val: &str,
                     current_val: &str,
                     items: &[&str]| {
        push_common(out, count, 4.0, page, id, name, tip);
        out.push(Value::String(default_val.to_string()));
        out.push(Value::String(current_val.to_string()));
        out.push(Value::String(current_val.to_string()));
        out.push(Value::Number(items.len() as f64));
        for item in items {
            out.push(Value::String((*item).to_string()));
        }
    };

    // Testing page
    let layout_refs: Vec<&str> = layouts.iter().map(String::as_str).collect();
    push_enum(
        &mut out,
        &mut count,
        "Testing",
        "openhero_hud_layout",
        "HUD Layout",
        "Switch between Default and your saved SWTOR GUIProfiles XMLs.",
        "Default",
        &active_layout,
        &layout_refs,
    );
    push_float(
        &mut out,
        &mut count,
        "Testing",
        "openhero_hud_scale",
        "HUD Scale",
        "GlobalScale for the SWTOR HUD (0.50 to 1.50).",
        1.0,
        opts.hud_scale.clamp(0.5, 1.5),
        0.5,
        1.5,
        0.05,
    );
    push_enum(
        &mut out,
        &mut count,
        "Testing",
        "openhero_combat_style",
        "Combat Style",
        "Classic SWTOR combat or opt-in Action style.",
        "Classic",
        &opts.combat_style,
        &["Classic", "Action"],
    );
    let default_loadouts = [
        "Jedi Knight",
        "Trooper",
        "Sith Warrior",
        "Bounty Hunter",
        "Jedi Consular",
        "Smuggler",
        "Sith Inquisitor",
        "Imperial Agent",
    ];
    let loadout_refs: Vec<&str> = if opts.loadouts.is_empty() {
        default_loadouts.to_vec()
    } else {
        opts.loadouts.iter().map(String::as_str).collect()
    };
    let default_loadout = loadout_refs.first().copied().unwrap_or("Jedi Knight");
    let cur_loadout = if loadout_refs.iter().any(|l| *l == opts.loadout) {
        opts.loadout.as_str()
    } else {
        default_loadout
    };
    push_enum(
        &mut out,
        &mut count,
        "Testing",
        "openhero_loadout",
        "Class Loadout",
        "Switch the player's class weapon and ability bar.",
        default_loadout,
        cur_loadout,
        &loadout_refs,
    );
    if !opts.disciplines.is_empty() {
        let disc_refs: Vec<&str> = opts.disciplines.iter().map(String::as_str).collect();
        let cur_disc = if opts.disciplines.iter().any(|d| d == &opts.discipline) {
            opts.discipline.as_str()
        } else {
            disc_refs[0]
        };
        push_enum(
            &mut out,
            &mut count,
            "Testing",
            "openhero_discipline",
            "Discipline",
            "Switch the player's discipline and advanced class.",
            disc_refs[0],
            cur_disc,
            &disc_refs,
        );
    }
    if !opts.player_models.is_empty() {
        let model_refs: Vec<&str> = opts.player_models.iter().map(String::as_str).collect();
        let cur_model = if opts.player_models.iter().any(|m| m == &opts.player_model) {
            opts.player_model.as_str()
        } else {
            model_refs[0]
        };
        push_enum(
            &mut out,
            &mut count,
            "Testing",
            "openhero_player_model",
            "Player Model",
            "Switch the player character body model.",
            model_refs[0],
            cur_model,
            &model_refs,
        );
    }
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_god_mode",
        "God Mode",
        "Player takes no damage in combat.",
        false,
        opts.god_mode,
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_autoplay",
        "Autoplay",
        "Simple AI fights on the player's behalf.",
        false,
        opts.autoplay,
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_cloth_physics",
        "Hair and Cloth Physics",
        "Move hair, skirts, and robes with physics.",
        true,
        opts.cloth_physics,
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_char_creator",
        "Open Character Creator",
        "Close preferences and open the character creator screen.",
        false,
        false,
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_spawn_enemy",
        "Spawn an Enemy",
        "Close preferences and open the enemy spawner list.",
        false,
        false,
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_remove_enemies",
        "Remove All Enemies",
        "Remove every spawned enemy from the area.",
        false,
        false,
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_test_area",
        "Bounty Hunter Ship (Restart)",
        "Restart in the Bounty Hunter ship interior test area.",
        false,
        false,
    );
    push_enum(
        &mut out,
        &mut count,
        "Testing",
        "openhero_story_class",
        "Class Story (Restart)",
        "Pick a class to restart as a new character of it and play its intro, as the game does: on its starting world, beside the character its intro script brings. The log then names each mission step and the mission the story hands on to next.",
        "-",
        "-",
        &["-", "Jedi Knight", "Jedi Consular", "Trooper", "Smuggler", "Sith Warrior", "Sith Inquisitor", "Bounty Hunter", "Imperial Agent"],
    );
    push_bool(
        &mut out,
        &mut count,
        "Testing",
        "openhero_reset_controls",
        "Reset Controls to Defaults",
        "Restore keyboard and gamepad bindings to defaults.",
        false,
        false,
    );

    // Graphics page
    push_enum(
        &mut out,
        &mut count,
        "Graphics",
        "openhero_prop_detail",
        "Prop Detail",
        "How many placed props an area draws at once: Low 3,000, Medium 6,000, High 10,000, Ultra every prop in draw distance. Lower it if busy areas run slowly.",
        "High",
        &opts.prop_detail,
        &["Low", "Medium", "High", "Ultra"],
    );

    // Camera & Controls page
    push_float(
        &mut out,
        &mut count,
        "Camera & Controls",
        "openhero_mouse_speed",
        "Mouse Sensitivity",
        "Mouse look sensitivity (0.1 to 5.0).",
        1.0,
        opts.mouse_speed.clamp(0.1, 5.0),
        0.1,
        5.0,
        0.1,
    );
    push_float(
        &mut out,
        &mut count,
        "Camera & Controls",
        "openhero_stick_speed",
        "Stick Look Speed",
        "Gamepad right-stick look speed (0.5 to 8.0).",
        2.5,
        opts.stick_speed.clamp(0.5, 8.0),
        0.5,
        8.0,
        0.25,
    );
    push_float(
        &mut out,
        &mut count,
        "Camera & Controls",
        "openhero_dead_zone",
        "Stick Dead Zone",
        "Gamepad stick dead zone (0.0 to 0.5).",
        0.15,
        opts.dead_zone.clamp(0.0, 0.5),
        0.0,
        0.5,
        0.01,
    );
    push_bool(
        &mut out,
        &mut count,
        "Camera & Controls",
        "openhero_invert_y",
        "Invert Look Y",
        "Invert vertical camera look.",
        false,
        opts.invert_y,
    );

    // Subtitles & Visuals page
    push_bool(
        &mut out,
        &mut count,
        "Subtitles & Visuals",
        "openhero_subtitles_above",
        "Subtitles Above Wheel",
        "Show conversation subtitles above the reply wheel.",
        true,
        opts.subtitles_above,
    );
    push_float(
        &mut out,
        &mut count,
        "Subtitles & Visuals",
        "openhero_subtitle_size",
        "Subtitle Size",
        "Conversation subtitle text scale (0.8 to 1.6).",
        1.0,
        opts.subtitle_scale.clamp(0.8, 1.6),
        0.8,
        1.6,
        0.1,
    );
    push_float(
        &mut out,
        &mut count,
        "Subtitles & Visuals",
        "openhero_subtitle_bg",
        "Subtitle Background",
        "Opacity of the subtitle backing (0.0 to 0.8).",
        0.0,
        opts.subtitle_bg.clamp(0.0, 0.8),
        0.0,
        0.8,
        0.05,
    );
    push_enum(
        &mut out,
        &mut count,
        "Subtitles & Visuals",
        "openhero_speaker_colour",
        "Speaker Colour",
        "Colour used for the speaker name in subtitles.",
        "gold",
        &opts.speaker_colour,
        &["gold", "white", "cyan", "amber"],
    );
    push_bool(
        &mut out,
        &mut count,
        "Subtitles & Visuals",
        "openhero_cnv_sharpen",
        "Conversation Sharpen",
        "Apply contrast adaptive sharpening during conversations.",
        false,
        opts.cnv_sharpen,
    );
    push_bool(
        &mut out,
        &mut count,
        "Subtitles & Visuals",
        "openhero_char_upscale",
        "Character 2x Upscale",
        "CPU-side 2x character texture upscaling.",
        false,
        opts.char_upscale,
    );

    // Menubar page (docked Bevy drag-and-drop panel covers this area)
    push_bool(
        &mut out,
        &mut count,
        "Menubar",
        "openhero_menubar_placeholder",
        "Menubar Customizer",
        "Customize top menubar icons and dropdown items.",
        false,
        false,
    );

    out[0] = Value::Number(count as f64);
    Value::List(out)
}

/// Reads `OPENHERO_PROFILE` if set, otherwise the active `GUI_Current_Profile`
/// from SWTOR's `GUIProfiles` folder.
fn initial_profile_xml(game: &GameData) -> Option<String> {
    if let Ok(path) = std::env::var("OPENHERO_PROFILE") {
        if let Ok(xml) = std::fs::read_to_string(&path) {
            return Some(xml);
        }
    }
    let root = game.install_root()?;
    let (profiles, current) = game::discover_profiles(&root);
    let current = current?;
    let found = profiles.into_iter().find(|p| p.name == current)?;
    std::fs::read_to_string(&found.path).ok()
}

/// Frames to wait after the last component loads before the profile is
/// replayed. The HUD builds its window layouts in the frame after the load
/// completes.
const SETTLE_FRAMES: u32 = 5;

/// What the HUD has done so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Its movies are still loading.
    Loading,
    /// All movies are in; waiting a few frames for the layouts.
    Settling(u32),
    /// The profile is applied and events go straight through.
    Ready,
}

/// The game's side of the HUD's calls, shared with the external interface.
struct Bridge {
    game: Arc<GameData>,
    options: OpenHeroOptions,
    colours: Option<Vec<String>>,
    in_conversation: bool,
    /// Pending GUI profile options edited via SWTOR's Interface Editor:
    /// `(bucket, option) -> serialized value`.
    profile_edits: std::collections::BTreeMap<(String, String), String>,
    /// GUI option changes queued by `_root.setGUIOption` to echo back via
    /// `GUIProfileManager.handleGUIOptionChange` (SWTOR's `setGUIOption` relies
    /// on the C++ host echoing every change back into Flash).
    pending_gui_options: Vec<(String, String, Value)>,
    /// Profile name saved via `_root.saveGUIProfile` to notify Flash.
    pending_profile_saved: Option<String>,
    /// Profile name requested by `_root.loadGUIProfile(name)` to replay.
    pending_profile_load: Option<String>,
    /// Active UI localization language set via `fscommand("setLanguage", ...)`.
    language: String,
    /// Global screen-space scale factor set via `_root.setNameplatesScreenScale`.
    nameplates_screen_scale: f64,
    /// Movie variables cached by `fscommand("setVarAndCache", ...)`.
    cached_vars: HashMap<String, Value>,
    /// Pending `(var_path, value)` writes queued by `fscommand("setVarAndCache", ...)`.
    pending_var_sets: Vec<(String, Value)>,
    /// General `fscommand(command, args)` calls forwarded to the host.
    fs_commands: Vec<(String, String)>,
    to_load: Option<u32>,
    loaded: u32,
    /// How often the HUD has made each call, by name, for checks.
    calls: HashMap<String, u32>,
    /// Commands for the host to act on, oldest first (see [`FORWARDED`]).
    commands: Vec<(String, Vec<Value>)>,
}

/// The commands the HUD sends that the host acts on. The HUD makes many
/// more, such as `cmdPlaySound`, which nothing answers yet.
///
/// A bar slot sends `cmdUseAbility` (`abilityID`, `containerID`) when populated
/// as `ICONBUTTONID_TYPE_ABILITY`, or `cmdUseQckLink` (`slot`) when populated
/// as a quick-link. `cmdAbilityActivate` (`ability`, `caster`, `target`) comes
/// from other windows, such as the ability list.
pub const FORWARDED: &[&str] = &[
    "cmdUseQckLink",
    "cmdUseAbility",
    "cmdAbilityActivate",
    "cmdDragIconBegin",
    "cmdDragIconEnd",
    "cmdDragIconClear",
    "cmdUseItem",
    "cmdActivateEquipment",
    "cmdSocialHideHelmet",
    "cmdUnifyAppearanceToChest",
    "cmdSetPlayerDarkSideCorruptionVisibility",
    "cmdSendChat",
    "cmdAbandonQuest",
    "cmdResetQuest",
    "cmdTrackQuest",
    "cmdSelectDiscipline",
    "cmdCommitDiscipline",
    "cmdSetOptionValue",
    "cmdOptionPreChangeCallback",
    "OnCancelChangeOptionValues",
    "cmdOpenHeroMenubarSelect",
    "cmdOpenHeroPanelClosed",
    "cmdConversationChoiceRequest",
    "cmdCommitConversationRequest",
    "cmdConversationSkip",
    "cmdToggleCharacterSheetWindow",
    "cmdToggleDisciplinesWindow",
    "cmdToggleAbilitiesWindow",
    "cmdToggleShipSheet",
    "cmdToggleCrewSkillWindow",
    "cmdToggleCrewSkillsWindow",
    "cmdToggleGalaxyMapWindow",
    "cmdInventoryWindowOpened",
    "cmdInventoryWindowClosed",
    "cmdOnWorldMapOpened",
    "cmdOnWorldMapClosed",
    "cmdToggleLayoutWindow",
    "cmdEditWindowClosed",
    "cmdWindowStatusCallback",
    "cmdSetCrewSkillsWindowEnabled",
    "cmdPlaySound",
    "cmdSetMiniMapZoom",
];

/// Keyboard, text, clipboard, and focus input for the HUD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyInput {
    Down(KeyDescriptor),
    Up(KeyDescriptor),
    Text(char),
    Control(TextControlCode),
    Focus(bool),
}

/// Mouse input for the HUD, in pixels from the HUD's top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mouse {
    Move {
        x: f64,
        y: f64,
    },
    Down {
        x: f64,
        y: f64,
        right: bool,
    },
    Up {
        x: f64,
        y: f64,
        right: bool,
    },
    MiddleDown {
        x: f64,
        y: f64,
    },
    MiddleUp {
        x: f64,
        y: f64,
    },
    /// Wheel lines, up positive.
    Wheel(f64),
    /// The cursor left the HUD's window, or was hidden for mouse look.
    Leave,
}

impl Bridge {
    fn answer(&mut self, name: &str, args: &[Value]) -> Value {
        let count = self.calls.entry(name.to_string()).or_default();
        *count += 1;
        // `OPENHERO_FLASH_CALLS=<text>`: each HUD call whose name holds the
        // text, with its arguments, the first few times it comes.
        if *count <= 3
            && let Ok(want) = std::env::var("OPENHERO_FLASH_CALLS")
            && name.to_ascii_lowercase().contains(&want.to_ascii_lowercase())
        {
            eprintln!("flash call: {name} {args:?}");
        }
        if FORWARDED.contains(&name) {
            self.commands.push((name.to_string(), args.to_vec()));
        }
        let number = |i: usize| match args.get(i) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        };
        match name {
            "getsGUIColorTable" => {
                let colours = self.colours.get_or_insert_with(|| self.game.colour_table());
                Value::List(colours.iter().cloned().map(Value::String).collect())
            }
            "guiIsPreferencesWindowEnabled" => Value::Bool(true),
            "cmdUseAbility" | "cmdUseQckLink" => Value::Bool(true),
            "getsInConversation" => Value::Bool(self.in_conversation),
            "getsOptionDescriptionData" => option_description_data(&self.game, &self.options),
            "cmdGuiNumberOfComponentsToLoad" => {
                self.to_load = number(0).map(|n| n as u32);
                Value::Undefined
            }
            "cmdGuiNumberOfComponentsLoaded" => {
                self.loaded += 1;
                Value::Undefined
            }
            // An ability on a bar, by the id the host gave it in
            // `onChangedQuickSlot`. Its icon is a file name in
            // /resources/gfx/icons/.
            "getsAbilityIcon" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Undefined, |a| Value::String(a.icon)),
            "getsAbilityName" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Undefined, |a| Value::String(a.name)),
            "getsAbilityLevel" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(f64::from(a.level))),
            "getsAbilityDamageType" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::String(String::new()), |a| Value::String(a.damage_type)),
            "getsAbilityPackageTab" | "getsAbilityPackageName" => Value::String(String::new()),
            "getsAbilityDescription" | "getsAbilityDescriptionByRank" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::String(String::new()), |a| Value::String(a.description)),
            "getsAbilityGlobalCooldownDuration" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.gcd)),
            "getsAbilityCooldownDuration" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.cooldown)),
            "getsAbilityCooldownChargeDuration" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.cooldown_charge)),
            "getsAbilityRangeMin" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.range_min)),
            "getsAbilityRangeMax" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.range_max)),
            "getsAbilityEnergyCost" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.energy_cost)),
            "getsAbilityForceCost" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.force_cost)),
            "getsAbilityActionPointCost" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.action_point_cost)),
            "getsAbilityIsPassive" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Bool(false), |a| Value::Bool(a.is_passive)),
            "getsAbilityCastTime" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.cast_time)),
            "getsAbilityChannelingTime" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Number(0.0), |a| Value::Number(a.channel_time)),
            "getsAbilityIsModal" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Bool(false), |a| Value::Bool(a.is_modal)),
            "getsAbilityIsAutoCast" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Bool(false), |a| Value::Bool(a.is_auto_cast)),
            "getsAbilityOnEquip" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::String(String::new()), |a| Value::String(a.on_equip)),
            "getsAbilityHasEffectProcVisuals" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or(Value::Bool(false), |a| Value::Bool(a.has_effect_proc_visuals)),
            "getsMountCanFavorite" => Value::Bool(false),
            // Cooldowns, in seconds, by the timer id a slot was given. The
            // HUD draws the sweep from time left over the whole length.
            "getsCooldownTimeRemaining" => Value::Number(
                number(0)
                    .and_then(|id| self.game.timer(id as u32))
                    .map_or(0.0, |t| t.remaining()),
            ),
            "getsCooldownDuration" => Value::Number(
                number(0)
                    .and_then(|id| self.game.timer(id as u32))
                    .map_or(0.0, |t| t.duration),
            ),
            "getsGCDTimeRemaining" => Value::Number(self.game.gcd().map_or(0.0, |t| t.remaining())),
            // Buff and debuff trays (`as.GetsEffect`).
            "getsEffectIcon" => number(0)
                .and_then(|id| self.game.effect(id as u32))
                .map_or(Value::String(String::new()), |e| Value::String(e.icon)),
            "getsEffectName" => number(0)
                .and_then(|id| self.game.effect(id as u32))
                .map_or(Value::String(String::new()), |e| Value::String(e.name)),
            "getsEffectDescription" => number(0)
                .and_then(|id| self.game.effect(id as u32))
                .map_or(Value::String(String::new()), |e| {
                    Value::String(e.description)
                }),
            "getsEffectTimeRemaining" => Value::Number(
                number(0)
                    .and_then(|id| self.game.effect(id as u32))
                    .map_or(0.0, |e| e.timer.remaining()),
            ),
            "cmdLocalizedString" => match (args.first(), number(1)) {
                (Some(Value::String(table)), Some(id)) => self
                    .game
                    .string(table, id as u32)
                    .map_or(Value::Undefined, Value::String),
                _ => Value::Undefined,
            },
            "cmdLocalizedFormatFloat" | "cmdLocalizedFormatFloatWithPlacement" => match number(0) {
                Some(n) if n.is_finite() => {
                    let places = number(1).unwrap_or(2.0).clamp(0.0, 6.0) as usize;
                    Value::String(format!("{n:.places$}"))
                }
                _ => Value::Undefined,
            },
            "cmdLocalizedFormatIntegerWithPlacement" => match number(0) {
                Some(n) if n.is_finite() => Value::String(group_thousands(n)),
                _ => match args.first() {
                    Some(Value::String(s)) => Value::String(s.clone()),
                    _ => Value::String(String::new()),
                },
            },
            "cmdLocalizedStringWithClock" => {
                let hours = number(0).unwrap_or(0.0).clamp(0.0, 23.0) as u32;
                let mins = number(1).unwrap_or(0.0).clamp(0.0, 59.0) as u32;
                let fmt = number(2).unwrap_or(1.0) as i32;
                if fmt == 1 {
                    let (h12, ampm) = match hours {
                        0 => (12, "AM"),
                        1..=11 => (hours, "AM"),
                        12 => (12, "PM"),
                        _ => (hours - 12, "PM"),
                    };
                    Value::String(format!("{h12}:{mins:02} {ampm}"))
                } else {
                    Value::String(format!("{hours:02}:{mins:02}"))
                }
            }
            "getsKeyCodeLocalizedName" => match number(0).map(|n| n as u32) {
                Some(0) | None => Value::String(String::new()),
                Some(code) => Value::String(key_code_name(code)),
            },
            // Mission Tracker & Mission Log (`as.GetsGeneral` / `MissionsDataProvider`).
            "getsQuestUpdatedCount" => Value::List(vec![
                Value::Number(self.game.missions().len() as f64),
                Value::Number(25.0),
            ]),
            "getsQuestTracked" => number(0)
                .and_then(|id| self.game.mission(id as u32))
                .map_or(Value::Bool(false), |m| Value::Bool(m.is_tracked)),
            "getsQuestJournalDetails" => number(0)
                .and_then(|id| self.game.mission(id as u32))
                .map_or(Value::Undefined, |m| m.journal_details_value()),
            "getsQuestCanAbandon" => Value::Bool(true),
            "getsQuestCanReset" => Value::Bool(false),
            "getsQuestRelativeDifficulty" => Value::Number(0.0),
            "getsQuestTimer" => Value::Number(0.0),
            // World Map (`HudWorldMap.getMapInfoText` / `getMapPageName`).
            "getsDebugCurrentMapInfo" => {
                let info = self.game.map_info();
                Value::List(vec![
                    Value::String(info.area_name),
                    Value::String(info.area_id),
                    Value::String(info.map_name),
                ])
            }
            "getsWorldMapPageNameWithInstance" | "getsAreaDisplayName" => {
                Value::String(self.game.map_info().area_name)
            }
            // Character Sheet & Portrait level tooltips.
            "getsCharacterPortraitLevelTooltip" => {
                Value::String(self.game.char_sheet().level_tooltip)
            }
            "getsCharacterSheetDamageTooltip" => {
                Value::String(self.game.char_sheet().damage_tooltip)
            }
            "getsCharacterSheetSurvivabilityTooltip" => {
                Value::String(self.game.char_sheet().survivability_tooltip)
            }
            "getsCharacterSheetSupportTooltip" => {
                Value::String(self.game.char_sheet().support_tooltip)
            }
            "getsCharacterSheetItemRatingTooltip" => {
                Value::String(self.game.char_sheet().item_rating_tooltip)
            }
            "getsPlayerActiveLoadoutName" => Value::String("Loadout 1".to_string()),
            "getsOriginClassName" => Value::String(self.options.loadout.clone()),
            "getsPlayerDamageStat" => Value::List(vec![
                Value::String("DAMAGE".into()),
                Value::String(self.game.char_sheet().damage_stat),
            ]),
            "getsPlayerSurvivabilityStat" => Value::List(vec![
                Value::String("SURVIVABILITY".into()),
                Value::String(self.game.char_sheet().survivability_stat),
            ]),
            "getsPlayerSupportStat" => Value::List(vec![
                Value::String("SUPPORT".into()),
                Value::String(self.game.char_sheet().support_stat),
            ]),
            "getsPlayerItemRankStat" => Value::List(vec![
                Value::String("ITEM RATING".into()),
                Value::String(self.game.char_sheet().item_rating_stat),
            ]),
            "getsCanMakeOutfitModifications" => Value::Bool(true),
            "getsIsCompanionActive" => Value::Bool(false),
            "getsPlayerEquipmentSlotInfo" => {
                // Flat 5-tuples `(slotNum, slotType, tooltip, icon, appearanceType)`
                // matching `GearPanel.setChildVars` (`nSlotOffset = 1`, `nNumEquipment = 15`):
                // WEAPON: 7, 8; ARMOR: 14, 4, 13, 12, 9, 11, 10; ACCESSORY: 1, 2, 3, 15, 5, 6.
                let slots: [(f64, &str, &str); 15] = [
                    (1.0, "Ear", "slot_ear"),
                    (2.0, "Implant", "slot_implant"),
                    (3.0, "Implant", "slot_implant"),
                    (4.0, "Wrists", "slot_wrists"),
                    (5.0, "Relic", "slot_relic"),
                    (6.0, "Relic", "slot_relic"),
                    (7.0, "Main Hand", "slot_weapon_main"),
                    (8.0, "Offhand", "slot_focus"),
                    (9.0, "Feet", "slot_feet"),
                    (10.0, "Legs", "slot_legs"),
                    (11.0, "Waist", "slot_waist"),
                    (12.0, "Hands", "slot_hands"),
                    (13.0, "Chest", "slot_chest"),
                    (14.0, "Head", "slot_head"),
                    (15.0, "Tactical", "slot_tactical"),
                ];
                let mut out = Vec::with_capacity(slots.len() * 5);
                for (num, tip, icon) in slots {
                    out.push(Value::Number(num));
                    out.push(Value::Number(num));
                    out.push(Value::String(tip.to_string()));
                    out.push(Value::String(icon.to_string()));
                    out.push(Value::Number(0.0));
                }
                Value::List(out)
            }
            "getsPlayerEquipmentSlots" => {
                // `SlotPanel.setupSlotValues` reads flat 10-element tuples:
                // `[slotNum, 6, itemID, name, icon, qty, quality, containerID, timerID, rangeEnum]`.
                let slots = self.game.equipped_slots();
                let mut out = Vec::with_capacity(slots.len() * 10);
                for (slot_num, item) in &slots {
                    out.extend(panels::item_slot_tuple(*slot_num, item));
                }
                Value::List(out)
            }
            "getsVanityHiddenHelmet" => Value::Bool(self.game.char_sheet().hide_helmet),
            "getsCompanionVanityHiddenHelmet" => Value::Bool(false),
            "GetPlayerCanUseHideHelmet"
            | "GetCompanionCanUseHideHelmet"
            | "getsVanityHideHelmetPaidPermission"
            | "getsColorMatchPaidPermission" => Value::Bool(true),
            "getsHasArmorProficiency" => Value::Bool(true),
            "getsHexColorFromInt" => match number(0) {
                Some(n) => Value::String(format!("{:06X}", (n as u32) & 0x00FF_FFFF)),
                None => Value::String("FFFFFF".into()),
            },
            "getsGuiCurrency" => Value::List(Vec::new()),
            "getsCreditEscrowAmount" => Value::Number(0.0),
            "getsAllCraftingStashItems"
            | "getsAuctionSubcategories"
            | "getsBaseLegacyInventoryOverflowData" => Value::List(Vec::new()),
            "getsHasPerk" | "getsHasLegacyUnlock" | "getsIsLegacyPerk" | "getsIsLegacyUnlock" => {
                Value::Bool(false)
            }
            "getsAbilityRechargeTimeRemaining" => Value::Number(0.0),
            "getsQuickTravelMapNoteData" | "getsPlanetaryEventData" => Value::List(Vec::new()),
            "getsRequestMapBounds" => Value::List(vec![
                Value::Number(-25.0),
                Value::Number(0.0),
                Value::Number(-25.0),
                Value::Number(25.0),
                Value::Number(0.0),
                Value::Number(25.0),
            ]),
            "getsInstanceAvailability" => Value::Number(1.0),
            "getsInstanceFriends" | "getsInstanceGuildMembers" => Value::Number(0.0),
            "getsInstanceIsPvp" => Value::Bool(false),
            "getsGroupMode" => Value::Number(0.0),
            "getsCanReset" => Value::Bool(true),
            "getsMailCount" => Value::List(vec![
                Value::Number(0.0),
                Value::Number(0.0),
                Value::Number(0.0),
            ]),
            "getsOnlineFriendCount" => Value::Number(0.0),
            "getsGroupMemberCount" => Value::Number(0.0),
            "getsInstanceGroupMembers" => Value::List(Vec::new()),
            "getsIsEligibleForWelcomeWindow" => Value::Bool(false),
            "getsGuildMemberCounts" => Value::List(vec![Value::Number(0.0), Value::Number(0.0)]),
            // Inventory & Equipment items (`as.GetsItem`).
            "getsItemOwner" => number(0)
                .and_then(|id| self.game.item(id as u32))
                .map_or(Value::Number(0.0), |it| Value::Number(f64::from(it.owner_id))),
            "getsItemRating" => number(0)
                .and_then(|id| self.game.item(id as u32))
                .map_or(Value::Number(0.0), |it| {
                    Value::Number(f64::from(it.item_rating))
                }),
            "getsItemArmorRating" => number(0)
                .and_then(|id| self.game.item(id as u32))
                .map_or(Value::Number(0.0), |it| {
                    Value::Number(f64::from(it.armor_rating))
                }),
            "getsItemIsCartel"
            | "getsItemIsBindToLegacy"
            | "getsItemIsUpgrade"
            | "getsItemIsBuyBack"
            | "getsItemIsReputation"
            | "getsItemCanPreview"
            | "getsDelayedForSellback"
            | "getsItemResearchAvailable"
            | "getsHasDuelWieldProficiency"
            | "getsHasShipCompanions"
            | "getsPlayerHasShip"
            | "getsPlayerIsMountColorMatchEnabled"
            | "getsIsContributingToGuildConquestPoints" => Value::Bool(false),
            "getsPlayerIsDarksideCorruptionShown" => {
                Value::Bool(self.game.char_sheet().dark_side_corruption)
            }
            "getsVanityLegacyNamePaidPermission" | "getsVanitySelectTitlePaidPermission" => {
                Value::Bool(true)
            }
            // Abilities and Disciplines active-panel queries.
            "getsAbilityContainerCount" => Value::Number(1.0),
            "getsAbilityIconData" => number(0)
                .and_then(|id| self.game.ability(id as u32))
                .map_or_else(
                    || Value::List(Vec::new()),
                    |a| Value::List(vec![Value::String(a.icon), Value::String(a.name)]),
                ),
            // `getsDisciplineChoices(disciplineId)` expects flat 5-tuples
            // `[level, selectedChoice, choice1, choice2, choice3]` for
            // `AbilityTreeView.ARGS_SELECTS` (verified in `ui_hud.swf` sprite 20670).
            "getsDisciplineChoices"
            | "getsDisciplineProgressionTreeInfo"
            | "getsDisciplineTreeLevels"
            | "getsDisciplineUtilityInfo" => Value::List(Vec::new()),
            // Character Sheet, Companions, and Inspect active-panel queries.
            "getsCharacterRenameState" => Value::Number(0.0),
            "getsInspectCharacterLevel" => Value::Number(1.0),
            "getsCompanionDamageStat" | "getsInspectDamageStat" => Value::List(vec![
                Value::String("DAMAGE".into()),
                Value::String("0".into()),
            ]),
            "getsCompanionSurvivabilityStat" | "getsInspectSurvivabilityStat" => Value::List(vec![
                Value::String("SURVIVABILITY".into()),
                Value::String("0".into()),
            ]),
            "getsCompanionSupportStat" | "getsInspectSupportStat" => Value::List(vec![
                Value::String("SUPPORT".into()),
                Value::String("0".into()),
            ]),
            "getsInspectItemRankStat" => Value::List(vec![
                Value::String("ITEM RATING".into()),
                Value::String("0".into()),
            ]),
            "getsCompanionDamageTooltip"
            | "getsCompanionSupportTooltip"
            | "getsCompanionSurvivabilityTooltip"
            | "getsDeeplinkForSystemWithFQN"
            | "getsInspectCharacterName"
            | "getsInspectOriginClassName"
            | "getsEnhancementItemSlotName"
            | "getsItemAuctionSubcategory"
            | "getsLgcPerkTooltipAwardReq"
            | "getsLgcPerkTooltipGeneral"
            | "getsLgcPerkTooltipPurchaseReq"
            | "getsLgcUnlockTooltipAwardReq"
            | "getsLgcUnlockTooltipGeneral"
            | "getsLgcUnlockTooltipPurchaseReq"
            | "getsStoryEraSummary"
            | "getsSpaceCombatVehiclePortrait" => Value::String(String::new()),
            "getsActiveEraDetails"
            | "getsCompanionEquipmentSlotInfo"
            | "getsCompanionEquipmentSlots"
            | "getsCompanionUnifyColorInfo"
            | "getsInspectEquipmentSlotInfo"
            | "getsInspectEquipmentSlots"
            | "getsInspectOutfitStamps"
            | "getsLegacyTitlesData"
            | "getsPlayerOutfitDetails"
            | "getsPlayerTitlesData"
            | "getsUnlockedFlairs"
            | "getsWardrobeInfo"
            | "getsGUIPlayerOptions"
            | "getsCollectionAssociatedItemBindingsDataByItem"
            | "getsEnhancementItemColors"
            | "getsEnhancementPipData"
            | "getsGalacticCommandDisintegrateCurrencyTooltipData"
            | "getsGalacticCommandDisintegrateItemTooltipData"
            | "getsItemAmplifiers"
            | "getsItemReputationInfo"
            | "getsItemRestrictions"
            | "getsItemSetBonusInfo"
            | "getsLegacyUnlockIconData"
            | "getsPerkIconData"
            | "getsPerkUnockLocIDsWithPassFail"
            | "getsAchievementTrackerDetails"
            | "getsCodexPlanetaryCompletion"
            | "getsConqueredPlanets"
            | "getsConquestAchievementData"
            | "getsConquestPlanetScoreboard"
            | "getsConquestPlanets"
            | "getsDeepLinksForAssetWithTag"
            | "getsGuildConquestStatus"
            | "getsGuildConquestTopMemberList"
            | "getsMissionRewardParams"
            | "getsPersonalStatusAndRewards"
            | "getsStoryEras" => Value::List(Vec::new()),
            // Codex categories, entries, details, totals, and unify-color state.
            "getsPlayerUnifyColorInfo" => {
                let unified = self.game.char_sheet().unify_colors;
                let mut out = Vec::with_capacity(15);
                for _ in 0..15 {
                    out.push(Value::Bool(unified));
                }
                Value::List(out)
            }
            "getsCodexCategories" => {
                let (cats, _) = self.game.codex();
                let mut out = Vec::with_capacity(cats.len() * 4);
                for c in cats {
                    out.push(Value::String(c.fqn));
                    out.push(Value::String(c.name));
                    out.push(Value::Number(f64::from(c.unlocked)));
                    out.push(Value::Number(f64::from(c.total)));
                }
                Value::List(out)
            }
            "getsCodexCategoryCodices" => {
                let want = match args.first() {
                    Some(Value::String(s)) => s.as_str(),
                    _ => "",
                };
                let (_, entries) = self.game.codex();
                let mut out = Vec::new();
                for e in entries {
                    if e.category_fqn == want {
                        out.push(Value::Number(f64::from(e.id)));
                        out.push(Value::String(e.title));
                    }
                }
                Value::List(out)
            }
            "getsCodexDetails" => {
                let want_id = number(0).map(|n| n as u32).unwrap_or(0);
                let (_, entries) = self.game.codex();
                if let Some(e) = entries.into_iter().find(|e| e.id == want_id) {
                    Value::List(vec![
                        Value::String(e.category_fqn),
                        Value::String(e.title),
                        Value::String(e.body),
                        Value::String(e.image),
                    ])
                } else {
                    Value::List(Vec::new())
                }
            }
            "getsCodexCrossTotals" | "getsCodexTotals" => {
                let (cats, _) = self.game.codex();
                let unlocked: u32 = cats.iter().map(|c| c.unlocked).sum();
                let total: u32 = cats.iter().map(|c| c.total).sum();
                Value::List(vec![
                    Value::Number(f64::from(unlocked)),
                    Value::Number(f64::from(total)),
                ])
            }
            "getsSpaceCombatVehicleHealth" | "getsSpaceCombatVehicleShieldEnergy" => {
                Value::List(vec![Value::Number(100.0), Value::Number(100.0)])
            }
            "getsBOETime"
            | "getsItemCartelRarity"
            | "getsPermanentBindTime"
            | "getsConquestEventStatus"
            | "getsStrongholdBonus"
            | "getsTweakableFloat"
            | "getsTweakableInteger"
            | "getsWorldEventBonus"
            | "getsScaledQuestDifficultyForMember" => Value::Number(0.0),
            "openhero_enumerateProfiles" => {
                // GUIProfileManager.getProfileList expects:
                // [num_builtin, display0, file0, ..., num_player, pdisplay0, pfile0, ...]
                let builtin = self.game.default_profiles();
                let mut player: Vec<String> = Vec::new();
                let mut add_dir = |dir: std::path::PathBuf| {
                    if let Ok(entries) = std::fs::read_dir(dir) {
                        for e in entries.flatten() {
                            let p = e.path();
                            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml"))
                                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
                                && !builtin.iter().any(|(_, f)| f.eq_ignore_ascii_case(stem))
                                && !player.iter().any(|n| n.eq_ignore_ascii_case(stem))
                            {
                                player.push(stem.to_string());
                            }
                        }
                    }
                };
                add_dir(user_profiles_dir());
                if let Some(root) = self.game.install_root()
                    && let Some(settings) = game::find_swtor_settings_dir(&root)
                {
                    add_dir(settings.join("GUIProfiles"));
                }
                player.sort_by_key(|s| s.to_ascii_lowercase());
                let mut out: Vec<Value> = Vec::with_capacity(2 + builtin.len() * 2 + player.len() * 2);
                out.push(Value::Number(builtin.len() as f64));
                for (display, file) in builtin {
                    out.push(Value::String(display));
                    out.push(Value::String(file));
                }
                out.push(Value::Number(player.len() as f64));
                for stem in player {
                    out.push(Value::String(stem.clone()));
                    out.push(Value::String(stem));
                }
                Value::List(out)
            }
            "openhero_profileExist" => {
                let exists = match args.first() {
                    Some(Value::String(name)) => {
                        self.game
                            .default_profiles()
                            .iter()
                            .any(|(d, f)| f.eq_ignore_ascii_case(name) || d.eq_ignore_ascii_case(name))
                            || find_user_profile_path(&self.game, name).is_some()
                    }
                    _ => false,
                };
                Value::Bool(exists)
            }
            "openhero_setGUIOption" => {
                if let (Some(Value::String(bucket)), Some(Value::String(opt)), Some(val)) =
                    (args.first(), args.get(1), args.get(2))
                {
                    let s = match val {
                        Value::Bool(b) => if *b { "true".into() } else { "false".into() },
                        Value::Number(n) => format!("{n}"),
                        Value::String(t) => t.clone(),
                        _ => String::new(),
                    };
                    self.profile_edits
                        .insert((bucket.clone(), opt.clone()), s);
                    self.pending_gui_options
                        .push((bucket.clone(), opt.clone(), val.clone()));
                }
                Value::Number(0.0)
            }
            "openhero_saveGUIProfile" => {
                let Some(Value::String(name)) = args.first() else {
                    return Value::Number(3.0);
                };
                let dir = user_profiles_dir();
                let _ = std::fs::create_dir_all(&dir);
                let xml = serialize_profile_xml(&self.profile_edits, self.game.latest_profile_version());
                match std::fs::write(dir.join(format!("{name}.xml")), xml) {
                    Ok(()) => {
                        self.pending_profile_saved = Some(name.clone());
                        Value::Number(0.0) // GUI_PROFILE_OK
                    }
                    Err(_) => Value::Number(3.0), // GUI_PROFILE_FILE_ERROR
                }
            }
            "openhero_loadGUIProfile" => {
                let Some(Value::String(name)) = args.first() else {
                    return Value::Number(3.0);
                };
                let exists = self
                    .game
                    .default_profiles()
                    .iter()
                    .any(|(d, f)| f.eq_ignore_ascii_case(name) || d.eq_ignore_ascii_case(name))
                    || self.game.profile_raw(name).is_some()
                    || find_user_profile_path(&self.game, name).is_some();
                if !exists {
                    return Value::Number(3.0);
                }
                self.pending_profile_load = Some(name.clone());
                Value::Number(0.0)
            }
            "openhero_deleteGUIProfile" => {
                let Some(Value::String(name)) = args.first() else {
                    return Value::Number(3.0);
                };
                let path = user_profiles_dir().join(format!("{name}.xml"));
                if !path.exists() {
                    return Value::Number(3.0);
                }
                match std::fs::remove_file(path) {
                    Ok(()) => Value::Number(0.0),
                    Err(_) => Value::Number(3.0),
                }
            }
            "openhero_decodeHyperlink" => match args.first() {
                Some(Value::String(encoded)) => Value::String(decode_hyperlink_payload(encoded)),
                _ => Value::String(String::new()),
            },
            "openhero_decodeHyperlinkAux" => match args.first() {
                Some(Value::String(encoded)) => Value::String(decode_hyperlink_aux(encoded)),
                _ => Value::String(String::new()),
            },
            "openhero_decodeHyperlinkFormat" => match args.first() {
                Some(Value::String(encoded)) => Value::String(decode_hyperlink_format(encoded)),
                _ => Value::String(String::new()),
            },
            "openhero_setNameplatesScreenScale" => {
                if let Some(Value::Number(scale)) = args.first()
                    && scale.is_finite()
                    && *scale > 0.0
                {
                    self.nameplates_screen_scale = *scale;
                }
                Value::Undefined
            }
            _ => Value::Undefined,
        }
    }

    fn all_loaded(&self) -> bool {
        self.to_load.is_some_and(|n| self.loaded >= n)
    }
}

/// 1610 as "1,610", the way the game shows counts.
fn group_thousands(n: f64) -> String {
    let digits = format!("{}", n.trunc().abs() as u64);
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0.0 { format!("-{out}") } else { out }
}

/// Directory where OpenHero stores saved SWTOR GUI profile XMLs.
fn user_profiles_dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("openhero").join("GUIProfiles")
}

/// Locate a user-saved GUI profile XML in OpenHero's config folder or SWTOR's
/// discovered `\settings\GUIProfiles\` directory.
fn find_user_profile_path(game: &GameData, name: &str) -> Option<std::path::PathBuf> {
    let stem = name
        .trim()
        .strip_suffix(".xml")
        .or_else(|| name.trim().strip_suffix(".XML"))
        .unwrap_or(name.trim());
    let own = user_profiles_dir().join(format!("{stem}.xml"));
    if own.exists() {
        return Some(own);
    }
    if let Some(root) = game.install_root()
        && let Some(settings) = game::find_swtor_settings_dir(&root)
    {
        let swtor = settings.join("GUIProfiles").join(format!("{stem}.xml"));
        if swtor.exists() {
            return Some(swtor);
        }
    }
    None
}

fn xml_escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

/// Decode standard Base64 (`A-Z`, `a-z`, `0-9`, `+`, `/`, `=` padding) into bytes.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() || cleaned.len() % 4 != 0 {
        return None;
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for chunk in cleaned.chunks_exact(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

/// Decode a Base64 or plain SWTOR hyperlink payload into readable text.
pub fn decode_hyperlink_payload(encoded: &str) -> String {
    let trimmed = encoded.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(bytes) = decode_base64(trimmed) {
        if let Ok(s) = std::str::from_utf8(&bytes)
            && s.chars().all(|c| !c.is_control() || c == '\t' || c == '\n')
        {
            return s.to_string();
        }
        if bytes.len() >= 2 && bytes.len() % 2 == 0 {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            if let Ok(s) = String::from_utf16(&units)
                && !s.is_empty()
                && s.chars().all(|c| !c.is_control() || c == '\t' || c == '\n')
            {
                return s;
            }
        }
    }
    trimmed.to_string()
}

/// Extract auxiliary metadata from a SWTOR hyperlink payload (after `|` or `;`).
pub fn decode_hyperlink_aux(encoded: &str) -> String {
    let decoded = decode_hyperlink_payload(encoded);
    if let Some((_, aux)) = decoded.split_once('|') {
        return aux.to_string();
    }
    if let Some((_, aux)) = decoded.split_once(';') {
        return aux.to_string();
    }
    String::new()
}

/// Decode formatted display text for a SWTOR hyperlink.
pub fn decode_hyperlink_format(encoded: &str) -> String {
    let decoded = decode_hyperlink_payload(encoded);
    if let Some((head, _)) = decoded.split_once('|') {
        return head.to_string();
    }
    decoded
}

/// Serialize modified `(bucket, option) -> value` pairs into SWTOR's GUIProfile XML format.
fn serialize_profile_xml(
    edits: &std::collections::BTreeMap<(String, String), String>,
    version: u32,
) -> String {
    let mut by_bucket: std::collections::BTreeMap<&str, Vec<(&str, &str)>> =
        std::collections::BTreeMap::new();
    for ((bucket, opt), val) in edits {
        by_bucket
            .entry(bucket.as_str())
            .or_default()
            .push((opt.as_str(), val.as_str()));
    }
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\" ?>\n<GUIProfile Version=\"{version}\">\n"
    );
    for (bucket, opts) in by_bucket {
        out.push_str(&format!("  <{bucket}>\n"));
        for (opt, val) in opts {
            let (ty, serialized) = if val == "true" {
                ("2", "1".to_string())
            } else if val == "false" {
                ("2", "0".to_string())
            } else if val.parse::<f64>().is_ok() {
                ("3", val.to_string())
            } else {
                ("4", xml_escape_attr(val))
            };
            out.push_str(&format!(
                "    <{opt} Type=\"{ty}\" Value=\"{serialized}\" />\n"
            ));
        }
        out.push_str(&format!("  </{bucket}>\n"));
    }
    out.push_str("</GUIProfile>\n");
    out
}

/// Display label for a non-zero SWTOR key code (returns empty when unbound or
/// unrecognized so quickslots never render `"UNDEFINED"`).
fn key_code_name(code: u32) -> String {
    match code {
        0x08 => "BKSP".to_string(),
        0x09 => "TAB".to_string(),
        0x0D => "RET".to_string(),
        0x20 => "SPC".to_string(),
        0x30..=0x39 | 0x41..=0x5A => (code as u8 as char).to_string(),
        0x60..=0x69 => format!("N{}", code - 0x60),
        0x70..=0x7B => format!("F{}", code - 0x6F),
        0xBA => ";".to_string(),
        0xBB => "=".to_string(),
        0xBC => ",".to_string(),
        0xBD => "-".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0xC0 => "`".to_string(),
        0xDB => "[".to_string(),
        0xDC => "\\".to_string(),
        0xDD => "]".to_string(),
        0xDE => "'".to_string(),
        _ => String::new(),
    }
}

struct Game(Rc<RefCell<Bridge>>);

impl ExternalInterfaceProvider for Game {
    fn call_method(&self, _context: &mut UpdateContext<'_>, name: &str, args: &[Value]) -> Value {
        self.0.borrow_mut().answer(name, args)
    }

    fn on_callback_available(&self, _name: &str) {}

    fn get_id(&self) -> Option<String> {
        None
    }
}

/// Parses `fscommand("setVarAndCache", "<varPath>;;<type>;;<value>")`.
fn parse_set_var_and_cache(args: &str) -> Option<(String, Value)> {
    let (var_path, rest) = args.split_once(";;")?;
    let (type_tag, raw_val) = rest.split_once(";;")?;
    let var_path = var_path.trim();
    if var_path.is_empty() {
        return None;
    }
    let val = if type_tag.trim().eq_ignore_ascii_case("number") {
        let n = raw_val.trim().parse::<f64>().unwrap_or(0.0);
        Value::Number(n)
    } else if type_tag.trim().eq_ignore_ascii_case("boolean") {
        Value::Bool(raw_val.trim().eq_ignore_ascii_case("true") || raw_val.trim() == "1")
    } else {
        Value::String(raw_val.to_string())
    };
    Some((var_path.to_string(), val))
}

struct SwtorFsCommands {
    bridge: Rc<RefCell<Bridge>>,
    trace: bool,
}

impl FsCommandProvider for SwtorFsCommands {
    fn on_fs_command(&self, command: &str, args: &str) -> bool {
        let mut bridge = self.bridge.borrow_mut();
        if command.eq_ignore_ascii_case("setLanguage") {
            let lang = args.trim();
            if !lang.is_empty() && !bridge.language.eq_ignore_ascii_case(lang) {
                bridge.language = lang.to_string();
                bridge.game.set_language(lang);
            }
        } else if command.eq_ignore_ascii_case("setVarAndCache") {
            if let Some((var_path, val)) = parse_set_var_and_cache(args) {
                bridge.cached_vars.insert(var_path.clone(), val.clone());
                bridge.pending_var_sets.push((var_path, val));
            }
        } else {
            if self.trace {
                eprintln!("[GFX] [Action] fscommand: {command}({args})");
            }
            bridge
                .fs_commands
                .push((command.to_string(), args.to_string()));
        }
        true
    }
}

/// Scaleform `SF_GFx_TextClipboard` bridge via Ruffle's `UiBackend`.
struct SwtorUiBackend {
    inner: ruffle_core::backend::ui::NullUiBackend,
    clipboard: String,
}

impl SwtorUiBackend {
    fn new() -> Self {
        Self {
            inner: ruffle_core::backend::ui::NullUiBackend::new(),
            clipboard: String::new(),
        }
    }
}

impl ruffle_core::backend::ui::UiBackend for SwtorUiBackend {
    fn mouse_visible(&self) -> bool {
        self.inner.mouse_visible()
    }
    fn set_mouse_visible(&mut self, visible: bool) {
        self.inner.set_mouse_visible(visible);
    }
    fn set_mouse_cursor(&mut self, cursor: ruffle_core::backend::ui::MouseCursor) {
        self.inner.set_mouse_cursor(cursor);
    }
    fn clipboard_content(&mut self) -> String {
        if let Ok(out) = std::process::Command::new("wl-paste")
            .arg("--no-newline")
            .output()
            && out.status.success()
            && let Ok(text) = String::from_utf8(out.stdout)
        {
            self.clipboard = text;
        }
        self.clipboard.clone()
    }
    fn set_clipboard_content(&mut self, content: String) {
        self.clipboard = content.clone();
        if let Ok(mut child) = std::process::Command::new("wl-copy")
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            use std::io::Write as _;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(content.as_bytes());
            }
            let _ = child.wait();
        }
    }
    fn set_fullscreen(
        &mut self,
        is_full: bool,
    ) -> Result<(), ruffle_core::backend::ui::FullscreenError> {
        self.inner.set_fullscreen(is_full)
    }
    fn display_root_movie_download_failed_message(&self, invalid_swf: bool, fetch_error: String) {
        self.inner
            .display_root_movie_download_failed_message(invalid_swf, fetch_error);
    }
    fn message(&self, message: &str) {
        self.inner.message(message);
    }
    fn display_unsupported_video(&self, url: ruffle_core::backend::ui::Url) {
        self.inner.display_unsupported_video(url);
    }
    fn load_device_font(
        &self,
        query: &ruffle_core::font::FontQuery,
        register: &mut dyn FnMut(FontDefinition),
    ) {
        self.inner.load_device_font(query, register);
    }
    fn sort_device_fonts(
        &self,
        query: &ruffle_core::font::FontQuery,
        register: &mut dyn FnMut(FontDefinition),
    ) -> Vec<ruffle_core::font::FontQuery> {
        self.inner.sort_device_fonts(query, register)
    }
    fn open_virtual_keyboard(&self) {
        self.inner.open_virtual_keyboard();
    }
    fn close_virtual_keyboard(&self) {
        self.inner.close_virtual_keyboard();
    }
    fn language(&self) -> ruffle_core::backend::ui::LanguageIdentifier {
        self.inner.language()
    }
    fn display_file_open_dialog(
        &mut self,
        filters: Vec<ruffle_core::backend::ui::FileFilter>,
    ) -> Option<ruffle_core::backend::ui::DialogResultFuture> {
        self.inner.display_file_open_dialog(filters)
    }
    fn display_file_open_dialog_multiple(
        &mut self,
        filters: Vec<ruffle_core::backend::ui::FileFilter>,
    ) -> Option<ruffle_core::backend::ui::MultiDialogResultFuture> {
        self.inner.display_file_open_dialog_multiple(filters)
    }
    fn close_file_dialog(&mut self) {
        self.inner.close_file_dialog();
    }
    fn display_file_save_dialog(
        &mut self,
        file_name: String,
        domain: String,
    ) -> Option<ruffle_core::backend::ui::DialogResultFuture> {
        self.inner.display_file_save_dialog(file_name, domain)
    }
}

/// ActionScript `trace` output and warnings formatted with Scaleform's
/// `[GFX] [<category>] ` prefixes when `OPENHERO_FLASH_TRACE` is set.
struct Log(bool);

impl LogBackend for Log {
    fn avm_trace(&self, message: &str) {
        if self.0 {
            eprintln!("[GFX] [Action] {message}");
        }
    }

    fn avm_warning(&self, message: &str) {
        if self.0 {
            let category = if message.contains("parse") || message.contains("Parse") {
                "Parse"
            } else {
                "Script"
            };
            eprintln!("[GFX] [{category}] {message}");
        }
    }
}

/// SWTOR's HUD, playing.
pub struct FlashHud {
    player: Arc<Mutex<Player>>,
    executor: NullExecutor,
    bridge: Rc<RefCell<Bridge>>,
    game: Arc<GameData>,
    stage: Stage,
    /// Game calls made before the HUD was ready: (is a direct function
    /// call, name, arguments). They run in order once it is.
    queued: VecDeque<(bool, String, Vec<Value>)>,
    pending_dialog: Option<(dialog::DialogState, u8)>,
    gpu_blitter: Option<gpu_blit::GpuBlitter>,
    width: u32,
    height: u32,
    /// Remaining ticks to run panel-window reveal and stretched-text fixups
    /// after entering `Stage::Ready`, opening a panel, or resizing.
    panel_fixup_ticks: u8,
    /// Whether `_root.onCustomFunctionsReady()` has already been invoked.
    custom_functions_ready: bool,
}

impl FlashHud {
    /// Start the HUD on its own GPU device, `width` by `height` pixels.
    pub fn new(install: tor_vfs::Install, width: u32, height: u32) -> Result<Self, String> {
        Self::new_with_fonts(install, width, height, None)
    }

    pub fn new_with_fonts(
        install: tor_vfs::Install,
        width: u32,
        height: u32,
        font_swf: Option<Vec<u8>>,
    ) -> Result<Self, String> {
        Self::new_internal(install, width, height, font_swf, None)
    }

    /// Start the HUD on a host-provided shared `wgpu` device so rendered
    /// frames stay on the GPU with zero CPU readback.
    pub fn new_with_shared_gpu(
        install: tor_vfs::Install,
        width: u32,
        height: u32,
        font_swf: Option<Vec<u8>>,
        gpu: SharedGpu,
    ) -> Result<Self, String> {
        Self::new_internal(install, width, height, font_swf, Some(gpu))
    }

    fn new_internal(
        install: tor_vfs::Install,
        width: u32,
        height: u32,
        font_swf: Option<Vec<u8>>,
        shared_gpu: Option<SharedGpu>,
    ) -> Result<Self, String> {
        let game = GameData::new(install);
        install_hooks(&game)?;

        let (width, height) = (width.max(1), height.max(1));
        let (descriptors, target, gpu_blitter) = if let Some(gpu) = shared_gpu {
            let blitter = gpu_blit::GpuBlitter::new(gpu.device.clone(), gpu.queue.clone());
            let descriptors = Arc::new(Descriptors::new(
                gpu.instance,
                gpu.adapter,
                gpu.device,
                gpu.queue,
            ));
            let target = TextureTarget::new_gpu_only(&descriptors.device, (width, height))
                .map_err(|e| e.to_string())?;
            (descriptors, target, Some(blitter))
        } else {
            let instance = create_wgpu_instance(
                wgpu::Backends::PRIMARY,
                wgpu::BackendOptions::default(),
                None,
            );
            let (adapter, device, queue) = futures::executor::block_on(request_adapter_and_device(
                wgpu::Backends::PRIMARY,
                &instance,
                None,
                wgpu::PowerPreference::HighPerformance,
            ))
            .map_err(|e| format!("no GPU device for the HUD: {e}"))?;
            let descriptors = Arc::new(Descriptors::new(instance, adapter, device, queue));
            let target = TextureTarget::new(&descriptors.device, (width, height))
                .map_err(|e| e.to_string())?;
            (descriptors, target, None)
        };
        let renderer = WgpuRenderBackend::new(descriptors, target).map_err(|e| e.to_string())?;

        let base = movie_folder()?;
        let executor = NullExecutor::new();
        let navigator =
            NullNavigatorBackend::with_base_path(&base, &executor).map_err(|e| e.to_string())?;
        let root = game.movie("ui_hud").ok_or("ui_hud is not in the install")?;
        let url = format!("file://{}/ui_hud.swf", base.display());
        let movie = ruffle_core::tag_utils::SwfMovieData::from_data(&root, url, None, None)
            .map_err(|e| format!("ui_hud did not read: {e}"))?;

        let bridge = Rc::new(RefCell::new(Bridge {
            game: game.clone(),
            options: OpenHeroOptions::default(),
            colours: None,
            in_conversation: false,
            profile_edits: std::collections::BTreeMap::new(),
            pending_gui_options: Vec::new(),
            pending_profile_saved: None,
            pending_profile_load: None,
            language: "en-us".to_string(),
            nameplates_screen_scale: 1.0,
            cached_vars: HashMap::new(),
            pending_var_sets: Vec::new(),
            fs_commands: Vec::new(),
            to_load: None,
            loaded: 0,
            calls: HashMap::new(),
            commands: Vec::new(),
        }));
        let trace_enabled = std::env::var_os("OPENHERO_FLASH_TRACE").is_some();
        let player = PlayerBuilder::new()
            .with_renderer(renderer)
            .with_navigator(navigator)
            .with_ui(SwtorUiBackend::new())
            .with_log(Log(trace_enabled))
            .with_external_interface(Box::new(Game(bridge.clone())))
            .with_fs_commands(Box::new(SwtorFsCommands {
                bridge: bridge.clone(),
                trace: trace_enabled,
            }))
            .with_movie(movie)
            .with_viewport_dimensions(width, height, 1.0)
            .with_scale_mode(StageScaleMode::NoScale, true)
            .with_align(StageAlign::TOP | StageAlign::LEFT, true)
            .with_autoplay(true)
            .build();
        let mut custom_functions_ready = false;
        {
            let mut guard = player.lock().map_err(|_| "the HUD player is poisoned")?;
            guard.set_window_mode("transparent");
            if let Some(swf_bytes) = font_swf.or_else(|| game.font_library()) {
                match register_font_library(&mut guard, &swf_bytes) {
                    Ok(count) => eprintln!("flash hud: registered {count} fonts from swtor_fonts"),
                    Err(error) => eprintln!("flash hud: swtor_fonts did not load: {error}"),
                }
            }
            guard.mutate_with_update_context(|ctx| {
                ruffle_core::external::install_localize_with_tokens(ctx);
                if ruffle_core::external::bind_root_host_functions(ctx) {
                    custom_functions_ready =
                        ruffle_core::external::invoke_custom_functions_ready(ctx);
                }
            });
        }

        Ok(Self {
            player,
            executor,
            bridge,
            game,
            stage: Stage::Loading,
            queued: VecDeque::new(),
            pending_dialog: None,
            gpu_blitter,
            width,
            height,
            panel_fixup_ticks: 0,
            custom_functions_ready,
        })
    }

    /// Whether the current mouse position hits a visible Flash HUD element.
    pub fn mouse_hits_stage(&mut self) -> bool {
        self.player
            .lock()
            .map(|mut p| p.mouse_hits_stage())
            .unwrap_or(false)
    }

    /// Whether this HUD renders directly on a shared host GPU device.
    pub fn uses_shared_gpu(&self) -> bool {
        self.gpu_blitter.is_some()
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn game(&self) -> &Arc<GameData> {
        &self.game
    }

    /// Run the HUD forward by `dt`.
    pub fn tick(&mut self, dt: Duration) {
        self.executor.run();
        if let Ok(mut player) = self.player.lock() {
            player.tick(FloatDuration::from_std(dt));
        }
        self.executor.run();
        self.advance();
    }

    fn advance(&mut self) {
        let pending_vars: Vec<_> = self
            .bridge
            .borrow_mut()
            .pending_var_sets
            .drain(..)
            .collect();
        if !pending_vars.is_empty()
            && let Ok(mut player) = self.player.lock()
        {
            player.mutate_with_update_context(|ctx| {
                for (path, val) in pending_vars {
                    ruffle_core::external::set_avm1_variable_path(ctx, &path, val);
                }
            });
        }
        if !self.custom_functions_ready
            && let Ok(mut player) = self.player.lock()
        {
            let mut ready_now = false;
            player.mutate_with_update_context(|ctx| {
                ruffle_core::external::install_localize_with_tokens(ctx);
                if ruffle_core::external::bind_root_host_functions(ctx) {
                    ready_now = ruffle_core::external::invoke_custom_functions_ready(ctx);
                }
            });
            if ready_now {
                self.custom_functions_ready = true;
            }
        }
        self.stage = match self.stage {
            Stage::Loading if self.bridge.borrow().all_loaded() => Stage::Settling(0),
            Stage::Settling(n) if n >= SETTLE_FRAMES * 4 => {
                if let Ok(mut player) = self.player.lock() {
                    let already_ready = self.custom_functions_ready;
                    let mut ready_now = already_ready;
                    player.mutate_with_update_context(|ctx| {
                        ruffle_core::external::install_localize_with_tokens(ctx);
                        if ruffle_core::external::bind_root_host_functions(ctx) && !already_ready {
                            ready_now = ruffle_core::external::invoke_custom_functions_ready(ctx);
                        }
                    });
                    self.custom_functions_ready = ready_now;
                }
                self.apply_profile("default");
                if let Some(xml) = initial_profile_xml(&self.game) {
                    self.apply_profile_xml(&xml);
                }
                self.enable_movable_windows();
                self.hide_empty_party_frames();
                while let Some((direct, name, args)) = self.queued.pop_front() {
                    if direct {
                        self.call(INVOKE_FUNCTIONS, &name, args);
                    } else {
                        self.dispatch(&name, args);
                    }
                }
                self.game.clear_startup_caches();
                self.panel_fixup_ticks = 4;
                Stage::Ready
            }
            Stage::Settling(n) => Stage::Settling(n + 1),
            other => other,
        };
        if self.stage == Stage::Ready {
            if self.panel_fixup_ticks > 0 {
                self.panel_fixup_ticks -= 1;
                if let Ok(mut player) = self.player.lock() {
                    player.mutate_with_update_context(|context| {
                        ruffle_core::external::reveal_loaded_panel_windows(context);
                        ruffle_core::external::fix_stretched_edit_texts(context);
                    });
                }
            }
            let pending_opts: Vec<_> = self
                .bridge
                .borrow_mut()
                .pending_gui_options
                .drain(..)
                .collect();
            for (bucket, opt, val) in pending_opts {
                self.call(
                    PROFILE_MANAGER,
                    "handleGUIOptionChange",
                    vec![
                        Value::String(bucket),
                        Value::String(opt),
                        val,
                        Value::Bool(false),
                    ],
                );
            }
            let pending_saved = self.bridge.borrow_mut().pending_profile_saved.take();
            if let Some(name) = pending_saved {
                self.invoke("onChangedGUIProfileName", vec![Value::String(name)]);
            }
            let pending_load = self.bridge.borrow_mut().pending_profile_load.take();
            if let Some(name) = pending_load {
                let builtin_stem = self
                    .game
                    .default_profiles()
                    .into_iter()
                    .find(|(d, f)| f.eq_ignore_ascii_case(&name) || d.eq_ignore_ascii_case(&name))
                    .map(|(_, f)| f);
                if let Some(stem) = builtin_stem {
                    self.apply_profile(&stem);
                } else if let Some(xml) = self.game.profile_raw(&name) {
                    self.apply_profile("default");
                    self.apply_profile_xml(&xml);
                    self.invoke("onChangedGUIProfileName", vec![Value::String(name)]);
                } else if let Some(path) = find_user_profile_path(&self.game, &name)
                    && let Ok(xml) = std::fs::read_to_string(path)
                {
                    self.apply_profile("default");
                    self.apply_profile_xml(&xml);
                    self.invoke("onChangedGUIProfileName", vec![Value::String(name)]);
                }
            }
        }
        if let Some((state, wait)) = self.pending_dialog.take() {
            if wait == 0 {
                let empty = dialog::DialogState {
                    active: true,
                    cnv_type: state.cnv_type,
                    ..dialog::DialogState::default()
                };
                self.apply_dialog(&empty, &state);
            } else {
                self.pending_dialog = Some((state, wait - 1));
            }
        }
    }

    /// Replay a shipped GUI profile (with version migrations), as the game's
    /// `loadGUIProfile` does.
    pub fn apply_profile(&mut self, name: &str) {
        self.bridge.borrow_mut().profile_edits.clear();
        if let Some(xml) = self.game.profile_raw(name) {
            self.apply_profile_xml(&xml);
        } else {
            self.apply_profile_options(self.game.profile(name));
        }
        if let Ok(mut player) = self.player.lock() {
            player.mutate_with_update_context(|ctx| {
                ruffle_core::external::set_current_gui_profile_name(ctx, name);
            });
        }
        self.invoke(
            "onChangedGUIProfileName",
            vec![Value::String(name.to_string())],
        );
    }

    /// Push conversation state changes into SWTOR's `ConversationState`,
    /// `ConversationSubtitles`, and `ConversationResponse` movies.
    pub fn apply_dialog(&mut self, prev: &dialog::DialogState, next: &dialog::DialogState) {
        self.bridge.borrow_mut().in_conversation = next.active;
        if next.active && (!prev.active || prev.cnv_type != next.cnv_type) {
            self.invoke(
                "onConversationStart",
                vec![Value::Number(f64::from(next.cnv_type as u8))],
            );
            // ConversationSubtitles / ConversationResponse load their SWFs on
            // ConversationState.onEnterState; replay once they are awake.
            self.pending_dialog = Some((next.clone(), 4));
            return;
        } else if !next.active && prev.active {
            self.pending_dialog = None;
            if let Ok(mut player) = self.player.lock() {
                player.mutate_with_update_context(|ctx| {
                    ruffle_core::external::set_conversation_response_visible(ctx, false);
                });
            }
            self.invoke("onConversationSubtitleHide", vec![]);
            self.invoke("onConversationEnd", vec![]);
            return;
        }
        if self.pending_dialog.is_some() {
            self.pending_dialog = Some((next.clone(), 1));
            return;
        }
        if !next.active {
            return;
        }

        if prev.subtitle_color != next.subtitle_color || !prev.active {
            self.invoke_function(
                "onConversationSubtitleColorChange",
                vec![Value::String(next.subtitle_color.clone())],
            );
        }
        if prev.subtitle_bg_color != next.subtitle_bg_color || !prev.active {
            self.invoke_function(
                "onConversationSubtitleBackgroundColorChange",
                vec![Value::String(next.subtitle_bg_color.clone())],
            );
        }
        if (prev.subtitle_bg_alpha - next.subtitle_bg_alpha).abs() > 0.001 || !prev.active {
            self.invoke_function(
                "onConversationAlphaBackgroundChange",
                vec![Value::Number(next.subtitle_bg_alpha)],
            );
        }

        if !prev.active || prev.speaker != next.speaker || prev.subtitle != next.subtitle {
            if next.subtitle.is_empty() && next.speaker.is_empty() {
                self.invoke("onConversationSubtitleHide", vec![]);
            } else {
                self.invoke(
                    "onConversationSubtitleShow",
                    vec![
                        Value::String(next.speaker.clone()),
                        Value::String(next.subtitle.clone()),
                    ],
                );
            }
        }

        if !prev.active || prev.status != next.status || prev.player_id != next.player_id {
            self.invoke(
                "onConversationUpdateMemberPortraits",
                vec![
                    Value::Number(next.player_id),
                    Value::Number(f64::from(next.status as u8)),
                ],
            );
        }

        if !prev.active
            || prev.node_id != next.node_id
            || prev.choices != next.choices
            || prev.send_immediately != next.send_immediately
        {
            if let Some(args) =
                dialog::build_choices_args(next.node_id, &next.choices, next.send_immediately)
            {
                if let Ok(mut player) = self.player.lock() {
                    player.mutate_with_update_context(|ctx| {
                        ruffle_core::external::set_conversation_response_visible(ctx, true);
                    });
                }
                self.invoke("onConversationChoicesShow", args);
                if next.timer_seconds > 0.0 {
                    self.invoke(
                        "onConversationChoicesStartTimer",
                        vec![
                            Value::Number(next.node_id as f64),
                            Value::Number(next.timer_seconds),
                        ],
                    );
                }
            } else if let Ok(mut player) = self.player.lock() {
                player.mutate_with_update_context(|ctx| {
                    ruffle_core::external::set_conversation_response_visible(ctx, false);
                });
            }
        }
    }

    /// Replay a saved GUI profile XML string, applying any version migrations
    /// from `/resources/gfx/profiles/gui_profile_versions.xml`.
    pub fn apply_profile_xml(&mut self, xml: &str) {
        let version = game::parse_profile_version_number(xml);
        let mut options = game::parse_profile(xml);
        let migrations = self.game.profile_versions();
        if !migrations.is_empty() {
            game::migrate_profile_options(version, &mut options, &migrations);
        }
        self.apply_profile_options(options);
    }

    /// Update the HUD's `GlobalScale` option (`1.0` = 100%).
    pub fn set_global_scale(&mut self, scale: f64) {
        self.call(
            PROFILE_MANAGER,
            "handleGUIOptionChange",
            vec![
                Value::String("Global".to_string()),
                Value::String("GlobalScale".to_string()),
                Value::Number(scale),
                Value::Bool(false),
            ],
        );
    }

    /// Update the OpenHero option values shown in `PreferencesWindow`.
    pub fn set_options(&mut self, options: OpenHeroOptions) {
        self.bridge.borrow_mut().options = options;
    }

    /// Read `PreferencesWindow` tab/page and `mc_scrollListMask` bounds.
    pub fn prefs_dock_state(&mut self) -> PrefsDockState {
        let Ok(mut player) = self.player.lock() else {
            return PrefsDockState::default();
        };
        player.mutate_with_update_context(ruffle_core::external::prefs_dock_state)
    }

    /// Walk the visible Flash display tree and return interactive buttons,
    /// text fields, and top-level window containers with their screen bounds.
    pub fn inspect_ui(&mut self, filter: Option<&str>) -> Vec<UiElement> {
        use ruffle_core::display_object::{
            BoundsMode, DisplayObject, TDisplayObject, TDisplayObjectContainer,
        };
        let Ok(mut player) = self.player.lock() else {
            return Vec::new();
        };
        let needle = filter
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let mut out = Vec::new();
        player.mutate_with_update_context(|ctx| {
            fn walk<'gc>(
                ctx: &mut ruffle_core::context::UpdateContext<'gc>,
                d: DisplayObject<'gc>,
                depth: usize,
                prefix: &str,
                needle: Option<&str>,
                out: &mut Vec<UiElement>,
            ) {
                if out.len() >= 200 || depth > 14 || !d.visible() {
                    return;
                }
                let name = d
                    .name()
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                let path = if prefix.is_empty() {
                    name.clone()
                } else if name.is_empty() {
                    prefix.to_string()
                } else {
                    format!("{prefix}.{name}")
                };
                let b = d.world_bounds(BoundsMode::Engine);
                let x = b.x_min.to_pixels();
                let y = b.y_min.to_pixels();
                let width = (b.x_max - b.x_min).to_pixels().max(0.0);
                let height = (b.y_max - b.y_min).to_pixels().max(0.0);

                let text = d.as_edit_text().map(|et| et.text().to_string()).filter(|t| !t.trim().is_empty());
                let clickable = d.as_movie_clip().is_some_and(|m| {
                    m.is_button_mode(ctx) || m.has_press_handler(ctx) || m.forced_button_mode()
                }) || d.as_avm1_button().is_some();

                let keep_kind = if clickable {
                    Some("button")
                } else if text.is_some() {
                    Some("text")
                } else if depth <= 3 && !name.is_empty() && width >= 20.0 && height >= 20.0 {
                    Some("window")
                } else {
                    None
                };

                if let Some(kind) = keep_kind
                    && width > 0.0
                    && height > 0.0
                {
                    let matches = match needle {
                        None => true,
                        Some(q) => {
                            path.to_ascii_lowercase().contains(q)
                                || name.to_ascii_lowercase().contains(q)
                                || text
                                    .as_deref()
                                    .is_some_and(|t| t.to_ascii_lowercase().contains(q))
                        }
                    };
                    if matches {
                        out.push(UiElement {
                            path: path.clone(),
                            name,
                            kind: kind.to_string(),
                            text,
                            clickable,
                            x,
                            y,
                            width,
                            height,
                        });
                    }
                }
                if let Some(c) = d.as_container() {
                    for ch in c.iter_render_list() {
                        walk(ctx, ch, depth + 1, &path, needle, out);
                        if out.len() >= 200 {
                            break;
                        }
                    }
                }
            }
            walk(ctx, ctx.stage.into(), 0, "", needle.as_deref(), &mut out);
        });
        out
    }

    /// Apply `config` to `as.Menubar` (hiding disabled icons and rebuilding
    /// dropdown entries). Returns `false` if `as.Menubar` is not loaded yet.
    pub fn apply_menubar(&mut self, config: &menubar::MenubarConfig) -> bool {
        let specs: Vec<ruffle_core::external::MenubarCategorySpec> = menubar::MenubarCategory::ALL
            .iter()
            .map(|cat| {
                let i = *cat as usize;
                let entries = config.items[i]
                    .iter()
                    .filter_map(|id| menubar::find_item(id))
                    .map(|def| ruffle_core::external::MenubarEntrySpec {
                        id: def.id.to_string(),
                        label: def.label.to_string(),
                        is_custom: def.is_custom,
                        const_name: def.const_name.map(str::to_string),
                    })
                    .collect();
                ruffle_core::external::MenubarCategorySpec {
                    field: cat.as2_field().to_string(),
                    handler: cat.as2_select_handler().to_string(),
                    enabled: config.enabled[i],
                    entries,
                }
            })
            .collect();
        let Ok(mut player) = self.player.lock() else {
            return false;
        };
        player.mutate_with_update_context(|ctx| {
            ruffle_core::external::apply_avm1_menubar(ctx, &specs)
        })
    }

    fn apply_profile_options(&mut self, options: Vec<game::ProfileOption>) {
        for option in options {
            let (value, serialized) = match option.value {
                OptionValue::Bool(b) => (
                    Value::Bool(b),
                    if b { "true".to_string() } else { "false".to_string() },
                ),
                OptionValue::Number(n) => (Value::Number(n), format!("{n}")),
                OptionValue::Text(t) => (Value::String(t.clone()), t),
            };
            self.bridge
                .borrow_mut()
                .profile_edits
                .insert((option.bucket.clone(), option.option.clone()), serialized);
            self.call(
                PROFILE_MANAGER,
                "handleGUIOptionChange",
                vec![
                    Value::String(option.bucket),
                    Value::String(option.option),
                    value,
                    Value::Bool(false),
                ],
            );
        }
        self.enable_movable_windows();
    }

    /// Enable SWTOR's "Enable Movable Secondary Windows" option so secondary
    /// windows (Character Sheet, Inventory, Abilities, Mission Log, etc.) can
    /// be dragged by their title bars like PreferencesWindow.
    fn enable_movable_windows(&mut self) {
        self.bridge.borrow_mut().profile_edits.insert(
            ("Global".to_string(), "EnableMovableWindows".to_string()),
            "true".to_string(),
        );
        self.call(
            PROFILE_MANAGER,
            "handleGUIOptionChange",
            vec![
                Value::String("Global".into()),
                Value::String("EnableMovableWindows".into()),
                Value::Bool(true),
                Value::Bool(false),
            ],
        );
        if let Ok(mut player) = self.player.lock() {
            player.mutate_with_update_context(|ctx| {
                ruffle_core::external::set_avm1_windows_movable(ctx, true);
            });
        }
    }

    /// Hide empty party member frames (`PartyMember28..30`, `PartyTarget3`)
    /// when the player is solo so they do not stack in the top-left corner.
    fn hide_empty_party_frames(&mut self) {
        if let Ok(mut player) = self.player.lock() {
            player.mutate_with_update_context(
                ruffle_core::external::hide_avm1_empty_party_frames,
            );
        }
        self.dispatch("onGroupCompositionChanged", vec![Value::List(Vec::new())]);
    }

    /// Put an ability on the HUD under `id`, so its icon and name can be
    /// asked for when a slot shows it.
    pub fn set_ability(&self, id: u32, ability: game::Ability) {
        self.game.set_ability(id, ability);
    }

    /// Replace the active mission list and push `onAddQuests` / `onUpdateQuests`
    /// into `MissionsDataProvider` and `MissionTracker`.
    pub fn set_missions(&mut self, owner_id: f64, missions: Vec<panels::MissionEntry>) {
        let prev = self.game.missions();
        let removed: Vec<Value> = prev
            .iter()
            .filter(|old| !missions.iter().any(|m| m.id == old.id))
            .flat_map(|old| [Value::Number(f64::from(old.id)), Value::Number(owner_id)])
            .collect();
        if !removed.is_empty() {
            self.invoke("onRemoveQuests", removed);
        }
        let added: Vec<panels::MissionEntry> = missions
            .iter()
            .filter(|m| !prev.iter().any(|old| old.id == m.id))
            .cloned()
            .collect();
        self.game.set_missions(missions.clone());
        if !added.is_empty() {
            self.invoke(
                "onAddQuests",
                panels::build_add_quests_args(owner_id, &added),
            );
        }
        let updated: Vec<Value> = missions
            .iter()
            .flat_map(|m| [Value::Number(f64::from(m.id)), Value::Number(owner_id)])
            .collect();
        if !updated.is_empty() {
            self.invoke("onUpdateQuests", updated);
        }
    }

    /// Replay all currently active missions via `onAddQuests` so a newly
    /// opened `LogWindow` receives the full list.
    pub fn replay_missions(&mut self, owner_id: f64) {
        let missions = self.game.missions();
        if !missions.is_empty() {
            self.invoke(
                "onAddQuests",
                panels::build_add_quests_args(owner_id, &missions),
            );
        }
    }

    pub fn set_map_info(&self, info: panels::MapInfo) {
        self.game.set_map_info(info);
    }

    pub fn set_char_sheet(&self, info: panels::CharacterSheetInfo) {
        self.game.set_char_sheet(info);
    }

    pub fn set_item(&self, item: panels::ItemEntry) {
        self.game.set_item(item);
    }

    pub fn set_equipped_slots(&self, slots: Vec<(u8, panels::ItemEntry)>) {
        self.game.set_equipped_slots(slots);
    }

    pub fn set_codex(
        &self,
        categories: Vec<panels::CodexCategoryEntry>,
        entries: Vec<panels::CodexEntry>,
    ) {
        self.game.set_codex(categories, entries);
    }

    pub fn set_disciplines(&self, list: Vec<panels::DisciplineEntry>) {
        self.game.set_disciplines(list);
    }

    /// Update a live `img://rtt_*` render target (portraits, minimap, world map)
    /// both for future `loadBitmap` calls and in-place on already-loaded bitmaps.
    pub fn set_dynamic_image(&mut self, address: &str, image: game::Image) {
        let key = game::normalize_image_key(address);
        if let Ok(mut player) = self.player.lock() {
            player.mutate_with_update_context(|ctx| {
                ctx.external_interface.update_rtt_bitmap(
                    ctx.gc_context,
                    &key,
                    image.width,
                    image.height,
                    &image.rgba,
                );
            });
        }
        self.game.set_dynamic_image(&key, image);
    }

    /// Pass mouse input to the HUD, so its buttons hover, press and click.
    pub fn mouse(&mut self, input: Mouse) {
        use ruffle_core::events::{MouseButton, MouseWheelDelta, PlayerEvent};
        let button = |right: bool| {
            if right {
                MouseButton::Right
            } else {
                MouseButton::Left
            }
        };
        let event = match input {
            Mouse::Move { x, y } => PlayerEvent::MouseMove { x, y },
            Mouse::Down { x, y, right } => PlayerEvent::MouseDown {
                x,
                y,
                button: button(right),
                index: None,
            },
            Mouse::Up { x, y, right } => PlayerEvent::MouseUp {
                x,
                y,
                button: button(right),
            },
            Mouse::MiddleDown { x, y } => PlayerEvent::MouseDown {
                x,
                y,
                button: MouseButton::Middle,
                index: None,
            },
            Mouse::MiddleUp { x, y } => PlayerEvent::MouseUp {
                x,
                y,
                button: MouseButton::Middle,
            },
            Mouse::Wheel(lines) => PlayerEvent::MouseWheel {
                delta: MouseWheelDelta::Lines(lines),
            },
            Mouse::Leave => PlayerEvent::MouseLeave,
        };
        if let Ok(mut player) = self.player.lock() {
            player.handle_event(event);
        }
    }

    /// Pass keyboard, character, clipboard, or focus input to the HUD.
    pub fn key(&mut self, input: KeyInput) {
        use ruffle_core::events::PlayerEvent;
        let event = match input {
            KeyInput::Down(key) => PlayerEvent::KeyDown { key },
            KeyInput::Up(key) => PlayerEvent::KeyUp { key },
            KeyInput::Text(codepoint) => PlayerEvent::TextInput { codepoint },
            KeyInput::Control(code) => PlayerEvent::TextControl { code },
            KeyInput::Focus(true) => PlayerEvent::FocusGained,
            KeyInput::Focus(false) => PlayerEvent::FocusLost,
        };
        if let Ok(mut player) = self.player.lock() {
            player.handle_event(event);
        }
    }

    /// Read a variable cached by `fscommand("setVarAndCache", ...)`.
    pub fn cached_var(&self, path: &str) -> Option<Value> {
        self.bridge.borrow().cached_vars.get(path).cloned()
    }

    /// Drain unhandled `fscommand` calls (`_SF_GFx_OnFsCommand`).
    pub fn take_fs_commands(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.bridge.borrow_mut().fs_commands)
    }

    /// Whether the movie currently reports `_isDragging == true`.
    pub fn is_dragging(&mut self) -> bool {
        self.player
            .lock()
            .map(|mut p| p.mutate_with_update_context(ruffle_core::external::movie_is_dragging))
            .unwrap_or(false)
    }

    /// The commands the HUD sent since the last call that the host acts
    /// on, such as `cmdAbilityActivate` when a slot is clicked.
    pub fn take_commands(&mut self) -> Vec<(String, Vec<Value>)> {
        std::mem::take(&mut self.bridge.borrow_mut().commands)
    }

    /// Every call the HUD has made to the game so far, with how often, most
    /// frequent first. For checks and logs.
    pub fn calls(&self) -> Vec<(String, u32)> {
        let mut out: Vec<_> = self
            .bridge
            .borrow()
            .calls
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }

    /// Send the HUD one game event, such as `setCharacterHealth` with a unit
    /// id and a number. Events sent before the HUD is ready wait for it.
    pub fn invoke(&mut self, name: &str, args: Vec<Value>) {
        if self.stage == Stage::Ready {
            self.dispatch(name, args);
        } else {
            self.queued.push_back((false, name.to_string(), args));
        }
    }

    /// Call one of the HUD's own game functions directly, such as
    /// `updatePlayerAbilityTimers`. Most of them only pass their arguments
    /// on as an event, which [`FlashHud::invoke`] does, but a few act
    /// themselves. Calls made before the HUD is ready wait for it.
    pub fn invoke_function(&mut self, name: &str, args: Vec<Value>) {
        if self.stage == Stage::Ready {
            self.call(INVOKE_FUNCTIONS, name, args);
        } else {
            self.queued.push_back((true, name.to_string(), args));
        }
    }

    fn dispatch(&mut self, name: &str, args: Vec<Value>) {
        static FLASH_CALLS_FILTER: std::sync::OnceLock<Option<String>> =
            std::sync::OnceLock::new();
        if let Some(want) = FLASH_CALLS_FILTER
            .get_or_init(|| {
                std::env::var("OPENHERO_FLASH_CALLS")
                    .ok()
                    .map(|s| s.to_ascii_lowercase())
            })
            .as_deref()
            && name.to_ascii_lowercase().contains(want)
        {
            eprintln!("flash invoke: {name} {args:?}");
        }
        if name.ends_with("Enabled")
            || name.contains("Window")
            || name.contains("Panel")
            || name.contains("Dialog")
        {
            self.panel_fixup_ticks = self.panel_fixup_ticks.max(4);
        }
        self.call(
            INVOKES,
            "dispatchInvokeEvent",
            vec![Value::String(name.into()), Value::List(args)],
        );
    }

    /// Call `method` on the ActionScript object at `path`.
    pub fn call(&mut self, path: &str, method: &str, args: Vec<Value>) -> Option<Value> {
        let mut player = self.player.lock().ok()?;
        player.mutate_with_update_context(|ctx| {
            ruffle_core::external::call_avm1_path(ctx, path, method, args)
        })
    }

    /// Set a variable the HUD watches, such as one of `api.vars`.
    pub fn set(&mut self, path: &str, name: &str, value: Value) -> bool {
        let Ok(mut player) = self.player.lock() else {
            return false;
        };
        player.mutate_with_update_context(|ctx| {
            ruffle_core::external::set_avm1_path(ctx, path, name, value)
        })
    }

    /// Read `name` on the object at `path` as text, for checks. A movie
    /// clip comes back as its target path. `None` when the object is not
    /// there.
    pub fn get(&mut self, path: &str, name: &str) -> Option<String> {
        let mut player = self.player.lock().ok()?;
        player
            .mutate_with_update_context(|ctx| ruffle_core::external::get_avm1_path(ctx, path, name))
    }

    /// How long until the movie's next frame is due.
    pub fn time_til_next_frame(&self) -> Duration {
        self.player
            .lock()
            .map(|p| p.time_til_next_frame())
            .unwrap_or(Duration::from_millis(16))
    }

    /// Change the size the HUD lays itself out for.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) == (self.width, self.height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.panel_fixup_ticks = self.panel_fixup_ticks.max(4);
        if let Ok(mut player) = self.player.lock() {
            player.set_viewport_dimensions(ViewportDimensions {
                width,
                height,
                scale_factor: 1.0,
            });
        }
    }

    /// Draw the HUD directly onto the shared GPU device and blit it into a
    /// straight-alpha `Rgba8UnormSrgb` texture ready for the host UI.
    /// Returns `None` when Ruffle's stage has not changed since the last draw.
    pub fn render_to_gpu(
        &mut self,
    ) -> Option<(u32, u32, wgpu::Texture, wgpu::TextureView)> {
        let blitter = self.gpu_blitter.as_mut()?;
        let mut player = self.player.lock().ok()?;
        if !player.needs_render() {
            return None;
        }
        player.mutate_with_update_context(ruffle_core::external::fix_stretched_edit_texts);
        player.render();
        let renderer = <dyn std::any::Any>::downcast_mut::<WgpuRenderBackend<TextureTarget>>(
            player.renderer_mut(),
        )?;
        let target = renderer.target();
        let (w, h) = (target.size.width, target.size.height);
        let (texture, view) = blitter.blit(&target.texture, w, h);
        Some((w, h, texture, view))
    }

    /// Draw the HUD and read it back into `out`, returning `(width, height)`.
    /// Returns `None` when Ruffle's stage has not changed since the last draw.
    pub fn render_into(&mut self, out: &mut Vec<u8>, premultiplied: bool) -> Option<(u32, u32)> {
        let mut player = self.player.lock().ok()?;
        if !player.needs_render() {
            return None;
        }
        player.mutate_with_update_context(ruffle_core::external::fix_stretched_edit_texts);
        player.render();
        let renderer = <dyn std::any::Any>::downcast_mut::<WgpuRenderBackend<TextureTarget>>(
            player.renderer_mut(),
        )?;
        renderer.capture_frame_into(out, premultiplied)
    }

    /// Draw the HUD and read it back: width, height and straight RGBA rows.
    /// Returns `None` when Ruffle's stage has not changed since the last draw.
    pub fn render(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let mut out = Vec::new();
        let (w, h) = self.render_into(&mut out, false)?;
        Some((w, h, out))
    }
}

/// Register every `DefineFont2`/`DefineFont3` tag in a converted font library
/// SWF as a Ruffle device font. SWTOR's interface movies hold empty 0-glyph
/// font stubs and expect Scaleform's `FontLib` (`swtor_fonts.gfx`) to supply
/// the outlines; Ruffle resolves those stubs through its device-font table.
pub(crate) fn register_font_library(player: &mut Player, swf_bytes: &[u8]) -> Result<usize, String> {
    let buf = swf::decompress_swf(swf_bytes).map_err(|e| e.to_string())?;
    let parsed = swf::parse_swf(&buf).map_err(|e| e.to_string())?;
    let encoding = swf::SwfStr::encoding_for_version(parsed.header.version());
    let mut count = 0usize;
    let mut has_euro = false;
    for tag in parsed.tags {
        let swf::Tag::DefineFont2(font) = tag else {
            continue;
        };
        if font.glyphs.is_empty() {
            continue;
        }
        if font
            .name
            .to_string_lossy(encoding)
            .eq_ignore_ascii_case("SWTOREuro")
        {
            has_euro = true;
        }
        player.register_device_font(FontDefinition::SwfTag(*font, encoding));
        count += 1;
    }
    if has_euro {
        player.set_default_font(
            DefaultFont::Sans,
            vec!["SWTOREuro".to_string(), "Noto Sans".to_string()],
        );
        player.set_default_font(DefaultFont::Serif, vec!["SWTOREuro".to_string()]);
        player.set_default_font(DefaultFont::Typewriter, vec!["SWTOREuro".to_string()]);
    }
    Ok(count)
}

/// The folder local movie URLs resolve in. Nothing is read from it: the
/// file hook serves every movie from the install by its file name. It must
/// exist, because Ruffle resolves the base path on disk.
pub(crate) fn movie_folder() -> Result<std::path::PathBuf, String> {
    let dir = std::env::temp_dir().join("openhero-flash-hud");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    dir.canonicalize().map_err(|e| e.to_string())
}

/// Ruffle's process-wide hooks: movies served from the install, the `loc:`
/// text translator, and `img://` pictures. They can be set once per process.
fn install_hooks(game: &Arc<GameData>) -> Result<(), String> {
    ruffle_core::loader::SCALEFORM_LOAD_ORDER.store(true, std::sync::atomic::Ordering::Relaxed);
    let files = game.clone();
    let translator = game.clone();
    let served = ruffle_core::backend::navigator::LOCAL_FILES.set(Box::new(move |path| {
        let full = path.to_string_lossy();
        if let Some(idx) = full.find("/gfx/")
            && let Some(bytes) = files.movie(&full[idx..])
        {
            return Some(bytes.as_ref().clone());
        }
        let name = path.file_name()?.to_str()?;
        files.movie(name).map(|bytes| bytes.as_ref().clone())
    }));
    let translated = ruffle_core::external::TEXT_TRANSLATOR
        .set(Box::new(move |text| translator.translate(text)));
    let pictures = game.clone();
    let pictured = ruffle_core::external::IMAGE_PROVIDER.set(Box::new(move |address| {
        pictures
            .image(address)
            .map(|image| ruffle_core::external::HostImage {
                width: image.width,
                height: image.height,
                rgba: image.rgba.clone(),
            })
    }));
    if served.is_err() || translated.is_err() || pictured.is_err() {
        return Err("a flash HUD already runs in this process".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_are_grouped_by_thousands() {
        assert_eq!(group_thousands(1610.0), "1,610");
        assert_eq!(group_thousands(999.0), "999");
        assert_eq!(group_thousands(-1234567.0), "-1,234,567");
    }

    #[test]
    #[ignore]
    fn dump_prefs_tree() {
        use ruffle_core::display_object::{
            BoundsMode, DisplayObject, TDisplayObject, TDisplayObjectContainer,
        };
        let root = tor_vfs::Install::find().expect("no SWTOR install found");
        let install = tor_vfs::Install::open(&root).unwrap();
        let mut hud = FlashHud::new(install, 2240, 1260).unwrap();
        let dt = std::time::Duration::from_secs_f64(1.0 / 30.0);
        for _ in 0..150 {
            hud.tick(dt);
            if matches!(hud.stage(), Stage::Ready) {
                break;
            }
        }
        hud.invoke("onChangedPreferencesWindowEnabled", vec![Value::Bool(true)]);
        for _ in 0..15 {
            hud.tick(dt);
        }
        let dock = hud.prefs_dock_state();
        println!("DOCK: {dock:?}");
        hud.tick(dt);
        let mut targets: Vec<(String, f64, f64)> = Vec::new();
        {
            let mut p = hud.player.lock().unwrap();
            p.mutate_with_update_context(|ctx| {
                fn find_scroll<'gc>(d: DisplayObject<'gc>) -> Option<DisplayObject<'gc>> {
                    if d.name().is_some_and(|n| *n == *b"mc_pageScrollArea") {
                        return Some(d);
                    }
                    if let Some(c) = d.as_container() {
                        for ch in c.iter_render_list() {
                            if let Some(found) = find_scroll(ch) {
                                return Some(found);
                            }
                        }
                    }
                    None
                }
                fn dump<'gc>(
                    ctx: &mut ruffle_core::context::UpdateContext<'gc>,
                    d: DisplayObject<'gc>,
                    depth: usize,
                    prefix: &str,
                    targets: &mut Vec<(String, f64, f64)>,
                ) {
                    let b = d.world_bounds(BoundsMode::Engine);
                    let name = d.name().map(|n| n.to_string()).unwrap_or_else(|| "?".into());
                    let path = format!("{prefix}.{name}");
                    let (bm, hp, fbm) = d.as_movie_clip().map_or((false, false, false), |m| {
                        (m.is_button_mode(ctx), m.has_press_handler(ctx), m.forced_button_mode())
                    });
                    println!(
                        "{}{} vis={} bm={} hp={} fbm={} bounds=({:.0},{:.0})..({:.0},{:.0})",
                        "  ".repeat(depth),
                        name,
                        d.visible(),
                        bm,
                        hp,
                        fbm,
                        b.x_min.to_pixels(),
                        b.y_min.to_pixels(),
                        b.x_max.to_pixels(),
                        b.y_max.to_pixels()
                    );
                    if depth == 2 && d.visible() {
                        targets.push((
                            path.clone(),
                            (b.x_min.to_pixels() + b.x_max.to_pixels()) * 0.5,
                            (b.y_min.to_pixels() + b.y_max.to_pixels()) * 0.5,
                        ));
                    }
                    if depth < 2
                        && let Some(c) = d.as_container()
                    {
                        for ch in c.iter_render_list() {
                            dump(ctx, ch, depth + 1, &path, targets);
                        }
                    }
                }
                if let Some(scroll) = find_scroll(ctx.stage.into()) {
                    let mut chain = Vec::new();
                    let mut cur = Some(scroll);
                    while let Some(c) = cur {
                        chain.push(c.name().map(|n| n.to_string()).unwrap_or_else(|| "?".into()));
                        cur = c.parent();
                    }
                    chain.reverse();
                    println!("SCROLL CHAIN: {}", chain.join("."));
                    println!(
                        "SCROLL masker={:?}",
                        scroll.masker().map(|m| (
                            m.name().map(|n| n.to_string()),
                            m.visible(),
                            m.world_bounds(BoundsMode::Engine)
                        ))
                    );
                    let mut post_targets: Vec<(String, f64, f64)> = Vec::new();
                    if let Some(parent) = scroll.parent() {
                        println!("PARENT: {:?}", parent.name());
                        if let Some(pc) = parent.as_container() {
                            for ch in pc.iter_render_list() {
                                let b = ch.world_bounds(BoundsMode::Engine);
                                let name = ch.name().map(|n| n.to_string()).unwrap_or_else(|| "?".into());
                                let (bm, hp) = ch.as_movie_clip().map_or((false, false), |m| {
                                    (m.is_button_mode(ctx), m.has_press_handler(ctx))
                                });
                                println!(
                                    "  SIBLING {name} vis={} bm={bm} hp={hp} bounds=({:.0},{:.0})..({:.0},{:.0})",
                                    ch.visible(),
                                    b.x_min.to_pixels(),
                                    b.y_min.to_pixels(),
                                    b.x_max.to_pixels(),
                                    b.y_max.to_pixels()
                                );
                                if name == "mc_categories" {
                                    dump(ctx, ch, 0, "CAT", &mut targets);
                                }
                                if name == "mc_applyButton" || name == "mc_okButton" {
                                    post_targets.push((
                                        format!("PARENT.{name}"),
                                        (b.x_min.to_pixels() + b.x_max.to_pixels()) * 0.5,
                                        (b.y_min.to_pixels() + b.y_max.to_pixels()) * 0.5,
                                    ));
                                }
                            }
                        }
                    }
                    dump(ctx, scroll, 0, "", &mut targets);
                    targets.extend(post_targets);
                } else {
                    println!("mc_pageScrollArea NOT FOUND");
                }
            });
        }
        let _ = hud.take_commands();
        for (path, x, y) in targets {
            hud.mouse(Mouse::Move { x, y });
            hud.tick(dt);
            hud.mouse(Mouse::Down { x, y, right: false });
            hud.tick(dt);
            hud.mouse(Mouse::Up { x, y, right: false });
            hud.tick(dt);
            for (name, args) in hud.take_commands() {
                println!("CLICK {path} ({x:.0},{y:.0}) -> {name} {args:?}");
            }
        }
        for (k, v) in hud.calls() {
            if k.contains("Option") || k.contains("option") {
                println!("CALL {k}: {v}");
            }
        }
    }

    #[test]
    #[ignore]
    fn dump_dialog_tree() {
        use ruffle_core::display_object::{
            BoundsMode, DisplayObject, TDisplayObject, TDisplayObjectContainer,
        };
        let root = tor_vfs::Install::find().expect("no SWTOR install found");
        let install = tor_vfs::Install::open(&root).unwrap();
        let mut hud = FlashHud::new(install, 2240, 1260).unwrap();
        let dt = std::time::Duration::from_secs_f64(1.0 / 30.0);
        for _ in 0..150 {
            hud.tick(dt);
            if matches!(hud.stage(), Stage::Ready) {
                break;
            }
        }
        let prev = dialog::DialogState::default();
        let next = dialog::DialogState {
            active: true,
            cnv_type: dialog::ConversationType::Standard,
            player_id: 1.0,
            node_id: 10,
            speaker: "C2-N2".into(),
            subtitle: "Master! Welcome back to the ship!".into(),
            choices: vec![
                dialog::DialogChoice {
                    node_id: 11,
                    text: "Good to be back.".into(),
                    index: 1,
                    force_reward: dialog::ForceRewardType::LightSide,
                    disabled: false,
                    transaction: false,
                },
                dialog::DialogChoice {
                    node_id: 12,
                    text: "Quiet, droid.".into(),
                    index: 2,
                    force_reward: dialog::ForceRewardType::DarkSide,
                    disabled: false,
                    transaction: false,
                },
            ],
            send_immediately: true,
            timer_seconds: 0.0,
            status: dialog::ConversationStatus::ShowingChoices,
            ..dialog::DialogState::default()
        };
        hud.apply_dialog(&prev, &next);
        for _ in 0..15 {
            hud.tick(dt);
        }
        let mut p = hud.player.lock().unwrap();
        p.mutate_with_update_context(|ctx| {
            fn walk<'gc>(d: DisplayObject<'gc>, depth: usize, inside: bool) {
                let name = d.name().map(|n| n.to_string()).unwrap_or_else(|| "?".into());
                let interesting = inside
                    || name == "ConversationSubtitles"
                    || name == "ConversationResponse";
                if interesting {
                    let b = d.world_bounds(BoundsMode::Engine);
                    let txt = d
                        .as_edit_text()
                        .map(|et| format!(" text={:?} autosize={:?}", et.text(), et.autosize()))
                        .unwrap_or_default();
                    println!(
                        "{}{} vis={} alpha={:.2} bounds=({:.0},{:.0})..({:.0},{:.0}){}",
                        "  ".repeat(depth),
                        name,
                        d.visible(),
                        d.alpha(),
                        b.x_min.to_pixels(),
                        b.y_min.to_pixels(),
                        b.x_max.to_pixels(),
                        b.y_max.to_pixels(),
                        txt,
                    );
                }
                if depth < 8
                    && let Some(c) = d.as_container()
                {
                    for ch in c.iter_render_list() {
                        walk(ch, depth + 1, interesting);
                    }
                }
            }
            walk(ctx.stage.into(), 0, false);
        });
        drop(p);
        if let Some((w, h, rgba)) = hud.render() {
            let _ = image::save_buffer(
                "/tmp/dialog_check.png",
                &rgba,
                w,
                h,
                image::ColorType::Rgba8,
            );
            println!("SAVED /tmp/dialog_check.png ({w}x{h})");
        }
    }

    #[test]
    fn key_code_names_cover_unbound_and_basic_keys() {
        assert_eq!(key_code_name(0), "");
        assert_eq!(key_code_name(0x31), "1");
        assert_eq!(key_code_name(0x41), "A");
        assert_eq!(key_code_name(0x70), "F1");
        assert_eq!(key_code_name(0xBD), "-");
        assert_eq!(key_code_name(0xBB), "=");
    }

    #[test]
    fn parse_set_var_and_cache_handles_number_boolean_and_string() {
        assert_eq!(
            parse_set_var_and_cache("_root.foo.bar;;number;;42.5"),
            Some(("_root.foo.bar".into(), Value::Number(42.5)))
        );
        assert_eq!(
            parse_set_var_and_cache("as.Vars.flag;;boolean;;true"),
            Some(("as.Vars.flag".into(), Value::Bool(true)))
        );
        assert_eq!(
            parse_set_var_and_cache("_root.lang;;string;;en-us"),
            Some(("_root.lang".into(), Value::String("en-us".into())))
        );
        assert_eq!(parse_set_var_and_cache("missing_delimiters"), None);
        assert_eq!(parse_set_var_and_cache(";;number;;1"), None);
    }
}
