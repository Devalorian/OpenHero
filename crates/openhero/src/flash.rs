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

#[path = "bevy_char_sheet.rs"]
mod bevy_char_sheet;
#[path = "flytext_ui.rs"]
mod flytext_ui;
#[path = "inventory_ui.rs"]
mod inventory_ui;
#[path = "menubar_ui.rs"]
mod menubar_ui;
#[path = "panel_data.rs"]
mod panel_data;
#[path = "portraits.rs"]
mod portraits;

use std::sync::{Arc, Mutex};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::window::PrimaryWindow;
use flash_hud::{HudThread, Value};
use viewer_hud::TalkScene as _;

use crate::hud;

/// The HUD's id for the player. Any number works, as long as it stays put.
pub(crate) const PLAYER_ID: f64 = 1.0;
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
    /// SWTOR `HSLEnums` resource bar style (1 = Force, 2 = Energy, 3 = Focus).
    pub resource_style: f64,
    pub npc: bool,
    /// The line under the name: a class, or a kind of enemy.
    pub class: String,
    /// Metres from the player; only a target has one.
    pub distance: Option<f64>,
    /// The cast or channel under way, for the cast bar.
    pub cast: Option<Cast>,
    /// When a cast ended this frame due to an interrupt or cancel, `(ability_id, outcome)`
    /// where `outcome` is `CAST_INTERRUPTED` (5) or `CAST_CANCELLED` (4).
    pub cast_end_outcome: Option<(u32, f64)>,
    /// Active buffs (positive) and debuffs (negative) on this unit.
    pub effects: Vec<EffectSlot>,
}

/// One active buff or debuff on a unit frame's effect tray.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EffectSlot {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub positive: bool,
    pub stacks: u32,
    /// When the effect expires, in sim ms.
    pub ends: i64,
    /// Total duration of the effect, in ms.
    pub length: i64,
    pub caster_is_player: bool,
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
/// The HUD's cast outcome for a cancelled cast (`CBT_OUTCOME_CANCELLED`).
pub const CAST_CANCELLED: f64 = 4.0;
/// The HUD's cast outcome for an interrupted cast (`CBT_OUTCOME_INTERUPPTED`).
pub const CAST_INTERRUPTED: f64 = 5.0;
/// The HUD's icon button type for an active buff or debuff (`ICONBUTTONID_TYPE_EFFECT`).
const SLOT_EFFECT: f64 = 5.0;

/// What the viewer wants the HUD to show this frame.
#[derive(Resource, Debug, Clone, PartialEq, Default)]
pub struct Feed {
    pub player: Option<Unit>,
    pub target: Option<Unit>,
    /// The target's current target, for the Target of Target frame.
    pub target_of_target: Option<Unit>,
    /// New combat log lines emitted this frame: `(rgb_color, text)`.
    pub chat_lines: Vec<(u32, String)>,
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
    /// Whether the current target is within this ability's range.
    pub in_range: bool,
    /// Full tooltip and slot metadata answered via `as.GetsAbility`.
    pub ability: flash_hud::game::Ability,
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
pub(crate) struct Overlay {
    pub(crate) thread: HudThread,
    image: Handle<Image>,
    nameplates_image: Handle<Image>,
    pub(crate) size: (u32, u32),
    /// Debounced pending window resize `(new_size, last_changed_at)`.
    pending_resize: Option<((u32, u32), std::time::Instant)>,
    sent: Feed,
    pub(crate) shown: bool,
    nameplates_shown: bool,
    reported: bool,
    /// When the HUD's cost was last written to the log.
    logged: Option<std::time::Instant>,
    /// The cursor's last position sent to the HUD, in HUD pixels.
    cursor: Option<(f64, f64)>,
    /// A mouse button went down on the HUD and is still held, so the HUD
    /// keeps the mouse until it comes up, as when dragging.
    held: bool,
    /// Whether SWTOR's `PreferencesWindow` is currently open (toggled by F10).
    pub(crate) prefs_open: bool,
    /// Last `PrefsDockState::open` observed from `HudThread`.
    dock_open: bool,
    /// Dock state and HUD dimensions locked to the exact frame being presented
    /// on screen, so docked Bevy panels never lag or drift behind Flash windows.
    frame_dock: flash_hud::PrefsDockState,
    frame_size: (u32, u32),
    /// Whether the optional native Bevy Character Sheet replacement is enabled.
    pub(crate) bevy_char_sheet_enabled: bool,
    /// Last OpenHero options snapshot pushed to `HudThread`.
    last_options: Option<flash_hud::OpenHeroOptions>,
    /// Zero-alloc fingerprint of `build_options` inputs.
    last_options_hash: Option<u64>,
    /// Last conversation state pushed to `HudThread`.
    last_dialog: flash_hud::dialog::DialogState,
    /// Whether the last synced dialog state had an active conversation.
    last_dialog_active: bool,
    /// Last quickbar hotkey hashes sent to `Quickslot1`..`Quickslot24`.
    last_hotkeys: [String; 24],
    /// Whether `last_hotkeys` still needs an initial sync.
    hotkeys_dirty: bool,
    /// Zero-alloc fingerprint of active missions / untracked set / quest index.
    last_missions_hash: Option<u64>,
    /// Zero-alloc scalar key for `CharacterSheetInfo` formatting.
    last_char_sheet_key: Option<(u32, String, String, i64, i64, i64, i64, i64, i64)>,
    /// Active icon drag state `(source_id, source_target_enum)` for quickslot swaps.
    drag_source: Option<(u32, u32)>,
    /// Quests the user explicitly untracked via `cmdTrackQuest`.
    untracked_quests: std::collections::HashSet<u32>,
    /// Accumulated player XP from defeated enemies.
    player_xp: u32,
    /// Player level derived from accumulated XP.
    player_level: u32,
    /// Last active missions pushed to `MissionTracker` / `LogWindow`.
    last_missions: Vec<flash_hud::panels::MissionEntry>,
    /// Last area metadata pushed to `HudWorldMap`.
    last_map_info: flash_hud::panels::MapInfo,
    /// Last integer player `(x, y)` sent to `setPlayerPosition`.
    last_pos: Option<(i32, i32)>,
    /// Last CharacterSheet summary tooltips pushed.
    last_char_sheet: flash_hud::panels::CharacterSheetInfo,
    /// Window open flags for keyboard and menubar toggles.
    char_sheet_open: bool,
    inventory_open: bool,
    mission_log_open: bool,
    abilities_open: bool,
    map_open: bool,
    layout_editor_open: bool,
    ship_open: bool,
    crew_skills_open: bool,
    inventory_init_sent: bool,
    /// Cached real SWTOR area map texture + world-space bounds for the active area.
    area_map: Option<AreaMapCache>,
    /// Background loader channel for the active area's SWTOR map `.dds`.
    area_map_rx: Option<std::sync::Mutex<std::sync::mpsc::Receiver<Option<AreaMapCache>>>>,
    /// The map page the player is on (an index into the cache's pages).
    map_page: Option<usize>,
    /// The minimap zoom the HUD last asked for (`cmdSetMiniMapZoom`).
    minimap_zoom: f32,
    /// What the minimap was last drawn for: feet, facing, page and zoom.
    last_minimap: Option<(Vec3, f32, Option<usize>, f32)>,
    /// Scheduled panel-data replay timestamps after a lazy panel SWF opens.
    panel_sync_due: Option<std::time::Instant>,
    panel_sync_follow_up: Option<std::time::Instant>,
    /// Last Codex area pushed to `GameData`.
    last_codex_area: Option<String>,
    /// Last loadout index whose disciplines were pushed to `GameData`.
    last_discipline_loadout: Option<usize>,
    /// Parsed `mapnotes.not` POIs for the active area.
    area_map_notes: Vec<fmt_swtor::mapnotes::MapNote>,
    /// Quantized hash of last pushed map markers so stationary units do not spam Ruffle.
    last_map_notes_hash: u64,
    /// While set and in the future, `pointer()` skips forwarding the OS cursor
    /// so control-socket `ui_click`/`ui_hover`/`ui_drag` events are not overwritten.
    pub(crate) synthetic_mouse_until: Option<std::time::Instant>,
}

impl Overlay {
    pub(crate) fn clear_missions_cache(&mut self) {
        self.untracked_quests.clear();
        self.last_missions_hash = None;
        self.last_missions.clear();
        self.thread.set_missions(PLAYER_ID, Vec::new());
    }
}

/// The active area's map pages (`swtor_world::minimap`) with each page's
/// texture decoded, in page order.
struct AreaMapCache {
    maps: swtor_world::minimap::AreaMaps,
    images: Vec<Option<flash_hud::game::Image>>,
}

impl AreaMapCache {
    /// The page's texture and its world bounds (metres, x and z).
    fn page(&self, page: usize) -> Option<MapPageView<'_>> {
        let p = self.maps.pages.get(page)?;
        Some(MapPageView {
            image: self.images.get(page)?.as_ref()?,
            min_xz: p.min_xz,
            max_xz: p.max_xz,
        })
    }
}

/// One page's texture and where it lies.
struct MapPageView<'a> {
    image: &'a flash_hud::game::Image,
    min_xz: [f32; 2],
    max_xz: [f32; 2],
}

/// The minimap's zoom as SWTOR's HUD keeps it (`Map.ZOOM_MIN` 0.843 to
/// `Map.ZOOM_MAX` 2.2; buttons step 0.152, the wheel 0.1).
const MINIMAP_ZOOM_DEFAULT: f32 = 0.843;
/// Metres from the minimap's centre to its edge at zoom 1; the range is this
/// over the zoom. The engine's own figure is not in the game's data, so this
/// is set by eye: [verify] against the game's minimap.
const MINIMAP_RANGE_AT_ZOOM_1: f32 = 40.0;
/// The size of the `img://rtt_minimap` render, in pixels.
const MINIMAP_SIZE: u32 = 256;
/// The whole current page, for the overlay map and the World Map
/// (`img://rtt_worldmap`), and for the World Map's small panel
/// (`img://rtt_smallmap`).
const WORLDMAP_SIZE: u32 = 1024;
const SMALLMAP_SIZE: u32 = 256;

impl Overlay {
    pub(crate) fn schedule_panel_sync(&mut self) {
        let now = std::time::Instant::now();
        self.panel_sync_due = Some(now + std::time::Duration::from_millis(80));
        self.panel_sync_follow_up = Some(now + std::time::Duration::from_millis(350));
    }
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

/// Encode a human-readable keybinding label (from `input::options::bound`,
/// such as `"1"`, `"-"`, `"="`, `"Shift+E"`) into SWTOR's `keyHash` token
/// string (`(vk_code << 3) | mod_flags`, where Shift=1, Alt=2, Ctrl=4).
fn encode_swtor_key_hash(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut flags: u32 = 0;
    let mut key_part = trimmed;
    while let Some((prefix, rest)) = key_part.split_once('+') {
        if rest.is_empty() {
            break;
        }
        match prefix.trim().to_ascii_lowercase().as_str() {
            "shift" | "s" => flags |= 1,
            "alt" | "a" => flags |= 2,
            "ctrl" | "control" | "c" => flags |= 4,
            _ => break,
        }
        key_part = rest.trim();
    }
    let upper = key_part.to_ascii_uppercase();
    let vk: Option<u32> = if upper.len() == 1 {
        let b = upper.as_bytes()[0];
        match b {
            b'0'..=b'9' | b'A'..=b'Z' => Some(u32::from(b)),
            b'-' => Some(0xBD),
            b'=' => Some(0xBB),
            b'[' => Some(0xDB),
            b']' => Some(0xDD),
            b';' => Some(0xBA),
            b'\'' => Some(0xDE),
            b',' => Some(0xBC),
            b'.' => Some(0xBE),
            b'/' => Some(0xBF),
            b'`' => Some(0xC0),
            b'\\' => Some(0xDC),
            _ => None,
        }
    } else {
        match upper.as_str() {
            "MINUS" => Some(0xBD),
            "EQUAL" | "EQUALS" => Some(0xBB),
            "SPACE" => Some(0x20),
            "TAB" => Some(0x09),
            "ENTER" | "RETURN" => Some(0x0D),
            "BACKSPACE" => Some(0x08),
            s if s.starts_with('F') => s[1..]
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=12).contains(n))
                .map(|n| 0x6F + n),
            s if s.starts_with("NUMPAD") => s[6..]
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= 9)
                .map(|n| 0x60 + n),
            _ => None,
        }
    };
    match vk {
        Some(code) => ((code << 3) | flags).to_string(),
        None => String::new(),
    }
}

fn build_hotkeys(g: &crate::Game) -> [String; 24] {
    let kb = &g.mapper.profiles[input::options::KEYBOARD];
    std::array::from_fn(|i| {
        let label = input::options::bound(
            kb,
            input::Action::Slot {
                bar: (i / 12) as u8,
                slot: (i % 12) as u8,
            },
        );
        encode_swtor_key_hash(&label)
    })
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

fn options_fingerprint(g: &crate::Game, bevy_char_sheet: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let kb = &g.mapper.profiles[input::options::KEYBOARD];
    let pad = &g.mapper.profiles[input::options::PAD];
    g.menu.hud_layout_name().hash(&mut h);
    g.menu.hud_scale_value().to_bits().hash(&mut h);
    g.menu.action_style.hash(&mut h);
    g.menu.gameplay.loadout_name().hash(&mut h);
    g.menu.gameplay.discipline_label().hash(&mut h);
    g.menu.player.hash(&mut h);
    g.menu.players.len().hash(&mut h);
    g.menu.gameplay.god_mode.hash(&mut h);
    g.menu.gameplay.autoplay.hash(&mut h);
    g.menu.gameplay.cloth_physics.hash(&mut h);
    bevy_char_sheet.hash(&mut h);
    g.menu.gameplay.prop_detail_name().hash(&mut h);
    kb.mouse_speed.to_bits().hash(&mut h);
    pad.look_speed.to_bits().hash(&mut h);
    pad.dead_zone.to_bits().hash(&mut h);
    kb.invert_y.hash(&mut h);
    g.menu.subtitle.above.hash(&mut h);
    g.menu.subtitle.scale.to_bits().hash(&mut h);
    g.menu.subtitle.background.to_bits().hash(&mut h);
    g.menu.subtitle.speaker_name().hash(&mut h);
    g.menu.subtitle.conversation_sharpen.hash(&mut h);
    g.menu.subtitle.character_upscale_2x.hash(&mut h);
    h.finish()
}

fn build_options(g: &crate::Game, bevy_char_sheet: bool) -> flash_hud::OpenHeroOptions {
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
        loadouts: input::options::LOADOUTS
            .iter()
            .map(|(_, name)| (*name).to_string())
            .collect(),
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
        bevy_char_sheet,
        prop_detail: g.menu.gameplay.prop_detail_name().to_string(),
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

#[derive(Component)]
struct NameplateOverlayNode;

#[derive(Resource, Default)]
struct GameUiFont(Option<Handle<Font>>);

#[derive(Resource, Default)]
struct FontLibrarySwf(Option<Vec<u8>>);

/// Shared `wgpu` handles borrowed from Bevy's `RenderApp` during `Plugin::finish`
/// so Ruffle renders directly on Bevy's GPU device without CPU readback.
#[derive(Resource, Default)]
struct SharedRenderGpu(Option<flash_hud::SharedGpu>);

#[derive(Default)]
struct SharedHudGpuState {
    active: bool,
    image_id: Option<AssetId<Image>>,
    nameplates_image_id: Option<AssetId<Image>>,
    /// The exact `GpuFrame` promoted by `show()` during this frame's `Update`,
    /// waiting for `swap_hud_gpu_texture` to copy it in `RenderSystems::Prepare`.
    pending_frame: Option<flash_hud::GpuFrame>,
    pending_nameplates_frame: Option<flash_hud::GpuFrame>,
}

/// Shared bridge between `HudThread`, Bevy's main world (`start`/`show`), and
/// Bevy's `RenderApp` (`swap_hud_gpu_texture`).
#[derive(Resource, Clone, Default)]
struct SharedHudGpuBridge(Arc<Mutex<SharedHudGpuState>>);

fn flash_hud_disabled() -> bool {
    std::env::var("OPENHERO_FLASH_HUD")
        .is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("false"))
}

fn force_cpu_readback() -> bool {
    std::env::var("OPENHERO_FLASH_CPU_READBACK")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub struct FlashHudPlugin;

impl Plugin for FlashHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameUiFont>()
            .init_resource::<FontLibrarySwf>()
            .init_resource::<SharedRenderGpu>()
            .init_resource::<SharedHudGpuBridge>()
            .init_resource::<flytext_ui::FlytextState>()
            .add_systems(
                Startup,
                (
                    load_game_ui_font,
                    flytext_ui::setup_flytext.after(load_game_ui_font),
                ),
            )
            .add_systems(Update, flytext_ui::update_flytext.in_set(FlashSet))
            .add_systems(PostUpdate, apply_game_ui_font);
        if flash_hud_disabled() {
            return;
        }
        app.init_resource::<Feed>()
            .init_resource::<inventory_ui::PlayerInventory>()
            .init_resource::<menubar_ui::MenubarState>()
            .init_resource::<bevy_char_sheet::BevyCharSheetState>()
            .init_resource::<portraits::PortraitState>()
            .add_systems(
                Startup,
                (start.after(load_game_ui_font), portraits::setup_portraits),
            )
            .add_systems(
                PreUpdate,
                (pointer, forward_keyboard)
                    .after(bevy::input::InputSystems)
                    .run_if(resource_exists::<Overlay>),
            )
            .add_systems(
                Update,
                (
                    resize,
                    send,
                    sync_panels,
                    sync_nameplates,
                    portraits::update_portraits,
                    show,
                    menubar_dock,
                    issue_dock,
                    bevy_char_sheet::update_dock,
                    hide_own_combat_panels,
                    step_aside,
                )
                    .chain()
                    .in_set(FlashSet),
            );
    }

    fn finish(&self, app: &mut App) {
        if flash_hud_disabled() || force_cpu_readback() {
            return;
        }
        let bridge = app.world().resource::<SharedHudGpuBridge>().clone();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let shared_gpu = {
            let rw = render_app.world();
            let (Some(instance), Some(adapter), Some(device), Some(queue)) = (
                rw.get_resource::<RenderInstance>(),
                rw.get_resource::<RenderAdapter>(),
                rw.get_resource::<RenderDevice>(),
                rw.get_resource::<RenderQueue>(),
            ) else {
                return;
            };
            flash_hud::SharedGpu {
                instance: (**instance.0).clone(),
                adapter: (**adapter.0).clone(),
                device: device.wgpu_device().clone(),
                queue: (**queue.0).clone(),
            }
        };
        render_app
            .insert_resource(bridge)
            .add_systems(Render, swap_hud_gpu_texture.in_set(RenderSystems::Prepare));
        app.world_mut().resource_mut::<SharedRenderGpu>().0 = Some(shared_gpu);
    }
}

/// Copies the exact GPU-resident frame promoted by `show()` during this
/// frame's `Update` into Bevy's HUD `GpuImage` texture on the GPU, keeping
/// Bevy UI's cached bind groups valid and locking docked Bevy panels to the
/// same VSync frame as the Flash window.
fn swap_hud_gpu_texture(
    bridge: Res<SharedHudGpuBridge>,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    gpu_images: Res<RenderAssets<GpuImage>>,
) {
    let (image_id, np_image_id) = {
        let Ok(guard) = bridge.0.lock() else {
            return;
        };
        (guard.image_id, guard.nameplates_image_id)
    };
    let hud_copy = image_id.and_then(|id| {
        let gpu_image = gpu_images.get(id)?;
        let mut guard = bridge.0.lock().ok()?;
        let peek = guard.pending_frame.as_ref()?;
        let sz = gpu_image.texture_descriptor.size;
        if sz.width != peek.width || sz.height != peek.height {
            return None;
        }
        Some((gpu_image, guard.pending_frame.take()?))
    });
    let np_copy = np_image_id.and_then(|id| {
        let gpu_image = gpu_images.get(id)?;
        let mut guard = bridge.0.lock().ok()?;
        let peek = guard.pending_nameplates_frame.as_ref()?;
        let sz = gpu_image.texture_descriptor.size;
        if sz.width != peek.width || sz.height != peek.height {
            return None;
        }
        Some((gpu_image, guard.pending_nameplates_frame.take()?))
    });
    if hud_copy.is_none() && np_copy.is_none() {
        return;
    }
    let mut encoder = render_device.create_command_encoder(
        &bevy::render::render_resource::CommandEncoderDescriptor {
            label: Some("flash_hud_gpu_copy"),
        },
    );
    if let Some((gpu_image, frame)) = hud_copy {
        encoder.copy_texture_to_texture(
            frame.texture.as_image_copy(),
            gpu_image.texture.as_image_copy(),
            Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
        );
    }
    if let Some((gpu_image, frame)) = np_copy {
        encoder.copy_texture_to_texture(
            frame.texture.as_image_copy(),
            gpu_image.texture.as_image_copy(),
            Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
        );
    }
    render_queue.submit(Some(encoder.finish()));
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
    mut shared_gpu: ResMut<SharedRenderGpu>,
    gpu_bridge: Res<SharedHudGpuBridge>,
) {
    game.flash_hud = true;
    let size = window_size(&windows);
    let shared = shared_gpu.0.take();
    let using_shared_gpu = shared.is_some();
    let thread = HudThread::start_with_shared_gpu(
        || {
            let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
            tor_vfs::Install::open(&root).map_err(|e| e.to_string())
        },
        size.0,
        size.1,
        font_swf.0.take(),
        shared,
    );
    let saved_scale = game.menu.hud_scale_value();
    if (saved_scale - 1.0).abs() > 0.001 {
        thread.set_scale(f64::from(saved_scale));
    }
    // Ruffle keeps a render target at the size it first had, and one the
    // HUD asks for before the host has drawn it is reserved at 64 by 64, so
    // every later picture would be squeezed into that. The map targets are
    // registered at their full sizes before the HUD's map windows load them:
    // the minimap (`Map`), the overlay map (`HudWorldMap`) and the World
    // Map's views (`WorldMap`, `ZoomMapContainer`, `WorldMapLeftPanel`).
    for (address, width, height) in [
        ("img://rtt_minimap", MINIMAP_SIZE, MINIMAP_SIZE),
        ("img://rtt_worldmap", WORLDMAP_SIZE, WORLDMAP_SIZE),
        ("img://rtt_smallmap", SMALLMAP_SIZE, SMALLMAP_SIZE),
        (
            "img://rtt_csheet_pc",
            crate::portrait::VIRTUAL_ROOM_WIDTH,
            crate::portrait::VIRTUAL_ROOM_HEIGHT,
        ),
        (
            "img://rtt_legacydressingroom",
            crate::portrait::VIRTUAL_ROOM_WIDTH,
            crate::portrait::VIRTUAL_ROOM_HEIGHT,
        ),
    ] {
        thread.set_dynamic_image(
            address,
            flash_hud::game::Image {
                width,
                height,
                rgba: vec![0; (width * height * 4) as usize],
            },
        );
    }
    let image = images.add(blank(size.0, size.1));
    let nameplates_image = images.add(blank(size.0, size.1));
    if using_shared_gpu
        && let Ok(mut guard) = gpu_bridge.0.lock()
    {
        guard.active = true;
        guard.image_id = Some(image.id());
        guard.nameplates_image_id = Some(nameplates_image.id());
    }
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        ImageNode::new(nameplates_image.clone()),
        // Behind floating combat text (-2) and the main Flash HUD (-1) so
        // damage numbers and HUD windows stay on top of floating nameplates.
        GlobalZIndex(-3),
        Visibility::Hidden,
        NameplateOverlayNode,
    ));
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
    bevy_char_sheet::setup_dock(&mut commands);
    commands.insert_resource(Overlay {
        thread,
        image,
        nameplates_image,
        size,
        pending_resize: None,
        sent: Feed::default(),
        shown: false,
        nameplates_shown: false,
        reported: false,
        logged: None,
        cursor: None,
        held: false,
        prefs_open: false,
        dock_open: false,
        frame_dock: flash_hud::PrefsDockState::default(),
        frame_size: size,
        bevy_char_sheet_enabled: false,
        last_options: None,
        last_options_hash: None,
        last_dialog: flash_hud::dialog::DialogState::default(),
        last_dialog_active: false,
        last_hotkeys: std::array::from_fn(|_| String::new()),
        hotkeys_dirty: true,
        last_missions_hash: None,
        last_char_sheet_key: None,
        drag_source: None,
        untracked_quests: std::collections::HashSet::new(),
        player_xp: 0,
        player_level: 1,
        last_missions: Vec::new(),
        last_map_info: flash_hud::panels::MapInfo::default(),
        last_pos: None,
        last_char_sheet: flash_hud::panels::CharacterSheetInfo::default(),
        char_sheet_open: false,
        inventory_open: false,
        mission_log_open: false,
        abilities_open: false,
        map_open: false,
        layout_editor_open: false,
        ship_open: false,
        crew_skills_open: false,
        inventory_init_sent: false,
        area_map: None,
        area_map_rx: None,
        map_page: None,
        minimap_zoom: MINIMAP_ZOOM_DEFAULT,
        last_minimap: None,
        panel_sync_due: None,
        panel_sync_follow_up: None,
        last_codex_area: None,
        last_discipline_loadout: None,
        area_map_notes: Vec::new(),
        last_map_notes_hash: 0,
        synthetic_mouse_until: None,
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
    picker: Option<Res<viewer::chooser::Picker>>,
    enemy_list: Option<Res<crate::spawner::EnemyList>>,
    main_menu: Option<Res<crate::main_menu::MainMenuState>>,
    gpu_bridge: Res<SharedHudGpuBridge>,
    mut flytext: ResMut<flytext_ui::FlytextState>,
    mut inventory: ResMut<inventory_ui::PlayerInventory>,
    mut virtual_room: Option<ResMut<crate::portrait::VirtualRoomState>>,
) {
    let main_menu_blocking = main_menu.as_deref().is_some_and(|m| m.open && !m.in_prefs);
    if main_menu_blocking {
        game.hud_pointer = false;
        return;
    }
    let opts_hash = options_fingerprint(&game, overlay.bevy_char_sheet_enabled);
    if overlay.last_options_hash != Some(opts_hash) {
        overlay.last_options_hash = Some(opts_hash);
        let opts = build_options(&game, overlay.bevy_char_sheet_enabled);
        if overlay.last_options.as_ref() != Some(&opts) {
            overlay.thread.set_options(opts.clone());
            overlay.last_options = Some(opts);
        }
    }
    let talk_active = game.talk.is_some();
    if talk_active || overlay.last_dialog_active {
        let dialog = build_dialog(&game);
        if overlay.last_dialog != dialog {
            overlay.thread.set_dialog(dialog.clone());
            overlay.last_dialog = dialog;
        }
        overlay.last_dialog_active = talk_active;
    }
    if overlay.hotkeys_dirty || game.flash_prefs_open || game.menu.open {
        overlay.hotkeys_dirty = false;
        let hotkeys = build_hotkeys(&game);
        for (i, hash) in hotkeys.iter().enumerate() {
            if overlay.last_hotkeys[i] != *hash {
                let key_name = format!("Quickslot{}", i + 1);
                overlay.thread.invoke(
                    &key_name,
                    vec![Value::String(hash.clone()), Value::String(key_name.clone())],
                );
                overlay.last_hotkeys[i] = hash.clone();
            }
        }
    }
    if game.talk.is_some() && keys.just_pressed(KeyCode::Space) {
        overlay.thread.skip_dialog(true);
    }
    let free_keys = game.talk.is_none()
        && !game.creating
        && !game.flash_prefs_open
        && !game.menu.open
        && picker.is_none()
        && enemy_list.is_none();
    let kb_profile = &game.mapper.profiles[input::options::KEYBOARD];
    let action_just_pressed = |action: input::Action| -> bool {
        kb_profile.binds.iter().any(|(binding, &act)| {
            if act != action {
                return false;
            }
            let input::Source::Key(ref name) = binding.source else {
                return false;
            };
            keys.get_just_pressed()
                .any(|k| format!("{k:?}") == *name)
        })
    };
    if free_keys {
        let schedule_sync = |overlay: &mut Overlay| {
            overlay.schedule_panel_sync();
        };
        if keys.just_pressed(KeyCode::KeyC) {
            overlay.char_sheet_open = !overlay.char_sheet_open;
            overlay.thread.invoke(
                "onChangedCharacterSheetEnabled",
                vec![Value::Bool(overlay.char_sheet_open)],
            );
            if let Some(ref mut vr) = virtual_room {
                if overlay.char_sheet_open {
                    vr.activate("rtt_csheet_pc", None);
                } else {
                    vr.deactivate();
                }
            }
            if overlay.char_sheet_open {
                schedule_sync(&mut overlay);
            }
        }
        if action_just_pressed(input::Action::Inventory) || keys.just_pressed(KeyCode::KeyB) {
            overlay.inventory_open = !overlay.inventory_open;
            overlay.thread.invoke(
                "onChangedGuiInventoryEnabled",
                vec![Value::Bool(overlay.inventory_open)],
            );
            if overlay.inventory_open {
                schedule_sync(&mut overlay);
            }
        }
        if keys.just_pressed(KeyCode::KeyL) {
            overlay.mission_log_open = !overlay.mission_log_open;
            overlay.thread.invoke(
                "onChangedMissionLogEnabled",
                vec![Value::Bool(overlay.mission_log_open)],
            );
            if overlay.mission_log_open {
                schedule_sync(&mut overlay);
            }
        }
        if action_just_pressed(input::Action::Map) || keys.just_pressed(KeyCode::KeyM) {
            overlay.map_open = !overlay.map_open;
            overlay
                .thread
                .invoke("showWorldMap", vec![Value::Bool(overlay.map_open)]);
            if overlay.map_open {
                schedule_sync(&mut overlay);
            }
        }
        if keys.just_pressed(KeyCode::KeyP) {
            overlay.abilities_open = !overlay.abilities_open;
            overlay.thread.invoke(
                "onChangedAbilityPageEnabled",
                vec![Value::Bool(overlay.abilities_open)],
            );
            if overlay.abilities_open {
                schedule_sync(&mut overlay);
            }
        }
        if keys.just_pressed(KeyCode::F9) {
            overlay.layout_editor_open = !overlay.layout_editor_open;
            overlay.thread.invoke(
                "asInvokeOnToggleEditMode",
                vec![Value::Bool(overlay.layout_editor_open)],
            );
        }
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
            Value::String(s) => s.parse::<f64>().ok(),
            _ => None,
        });
        match (name.as_str(), first) {
            ("cmdUseQckLink", Some(n)) if (1.0..=72.0).contains(&n) => {
                let idx = (n as usize) - 1;
                if idx < game.bar.len() {
                    game.hud_clicks.push(idx as u8);
                }
            }
            ("cmdUseAbility" | "cmdAbilityActivate", Some(n)) => {
                let want = n as u32;
                if let Some(idx) = game
                    .bar
                    .iter()
                    .position(|a| ((a.0 as u32).max(1)) == want)
                {
                    game.hud_clicks.push(idx as u8);
                }
            }
            ("cmdActivateVirtualRoom", _) => {
                if let Some(ref mut vr) = virtual_room {
                    let rtt = match args.first() {
                        Some(Value::String(s)) => s.as_str(),
                        _ => "rtt_csheet_pc",
                    };
                    let size = match (args.get(1), args.get(2)) {
                        (Some(Value::Number(w)), Some(Value::Number(h)))
                            if w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0 =>
                        {
                            Some((w.round() as u32, h.round() as u32))
                        }
                        _ => None,
                    };
                    vr.activate(rtt, size);
                }
            }
            ("cmdDeactivateVirtualRoom", _) => {
                o.char_sheet_open = false;
                if let Some(ref mut vr) = virtual_room {
                    vr.deactivate();
                }
            }
            ("cmdRotateVirtualCamera", _) => {
                if let Some(ref mut vr) = virtual_room
                    && let Some(Value::Number(delta)) = args.get(1)
                {
                    vr.rotate(*delta as f32);
                }
            }
            ("cmdPreviewerLeftMouseDrag", _) => {
                if let Some(ref mut vr) = virtual_room {
                    let dx = match args.get(1) {
                        Some(Value::Number(n)) => *n as f32,
                        _ => 0.0,
                    };
                    let dy = match args.get(2) {
                        Some(Value::Number(n)) => *n as f32,
                        _ => 0.0,
                    };
                    vr.drag(dx, dy);
                }
            }
            ("cmdPreviewerMouseScroll", _) => {
                if let Some(ref mut vr) = virtual_room
                    && let Some(Value::Number(delta)) = args.get(1)
                {
                    vr.scroll_zoom(*delta as f32);
                }
            }
            ("cmdPreviewerResetTransforms", _) => {
                if let Some(ref mut vr) = virtual_room {
                    vr.reset();
                }
            }
            ("cmdPreviewerToggleWeapon", _) => {
                if let Some(ref mut vr) = virtual_room {
                    vr.request_refresh();
                }
            }
            ("cmdDragIconBegin", Some(src)) => {
                let target_enum = args
                    .get(1)
                    .and_then(|v| match v {
                        Value::Number(n) => Some(*n as u32),
                        _ => None,
                    })
                    .unwrap_or(0);
                let src_id = src as u32;
                o.drag_source = Some((src_id, target_enum));
                // `Dragger.startDrag` (sprite 20646) waits for the host to invoke
                // `setDragger(iconType, ...updateArgs)` before setting `m_isDragging = true`.
                if target_enum == inventory_ui::CON_DRAGGER_INVENTORY {
                    if let Some(item) = inventory.find_bag(src_id) {
                        o.thread.invoke(
                            "setDragger",
                            inventory_ui::PlayerInventory::dragger_args_for_item(item),
                        );
                    }
                } else if target_enum == inventory_ui::CON_DRAGGER_PLAYER_EQUIPMENT {
                    if let Some(item) = inventory.find_equipped(src_id) {
                        o.thread.invoke(
                            "setDragger",
                            inventory_ui::PlayerInventory::dragger_args_for_item(item),
                        );
                    }
                } else if target_enum == inventory_ui::CON_DRAGGER_QUICKBAR
                    || target_enum == inventory_ui::CON_DRAGGER_ABILITY_PANEL
                {
                    let ability_id = if target_enum == inventory_ui::CON_DRAGGER_QUICKBAR {
                        game.bar
                            .get((src_id as usize).saturating_sub(1))
                            .map(|a| (a.0 as u32).max(1))
                    } else {
                        Some(src_id)
                    };
                    if let Some(ab_id) = ability_id {
                        o.thread.invoke(
                            "setDragger",
                            vec![
                                Value::Number(SLOT_ABILITY),
                                Value::Number(f64::from(ab_id)),
                                Value::Number(0.0),
                                Value::Bool(false),
                                Value::Number(f64::from(ab_id)),
                                Value::Number(0.0),
                                Value::Number(0.0),
                                Value::Number(0.0),
                                Value::Number(0.0),
                                Value::Number(1.0),
                                Value::Bool(false),
                                Value::Bool(false),
                                Value::Number(PLAYER_ID),
                            ],
                        );
                    }
                }
            }
            ("cmdDragIconEnd", Some(dst)) => {
                let dst_target = args
                    .get(1)
                    .and_then(|v| match v {
                        Value::Number(n) => Some(*n as u32),
                        _ => None,
                    })
                    .unwrap_or(0);
                let dst_id = dst as u32;
                let dst_slot = (dst as usize).saturating_sub(1);
                if let Some((src, src_target)) = o.drag_source.take() {
                    if src_target == inventory_ui::CON_DRAGGER_INVENTORY
                        && dst_target == inventory_ui::CON_DRAGGER_INVENTORY
                    {
                        inventory.move_bag_to_bag(src, dst_id);
                    } else if src_target == inventory_ui::CON_DRAGGER_INVENTORY
                        && dst_target == inventory_ui::CON_DRAGGER_PLAYER_EQUIPMENT
                    {
                        inventory.equip_from_bag(src, dst_id);
                    } else if src_target == inventory_ui::CON_DRAGGER_PLAYER_EQUIPMENT
                        && dst_target == inventory_ui::CON_DRAGGER_INVENTORY
                    {
                        inventory.unequip_to_bag(src, dst_id);
                    } else if src_target == inventory_ui::CON_DRAGGER_INVENTORY
                        && dst_target == inventory_ui::CON_DRAGGER_DESTROY
                    {
                        inventory.destroy_bag_slot(src);
                    } else if src_target == inventory_ui::CON_DRAGGER_ABILITY_PANEL {
                        if let Some(idx) = game
                            .bar
                            .iter()
                            .position(|a| ((a.0 as u32).max(1)) == src)
                            && dst_slot < game.bar.len()
                        {
                            game.bar[dst_slot] = game.bar[idx];
                        }
                    } else if src_target == inventory_ui::CON_DRAGGER_QUICKBAR || src_target == 0 {
                        let src_slot = (src as usize).saturating_sub(1);
                        if src_slot < game.bar.len()
                            && dst_slot < game.bar.len()
                            && src_slot != dst_slot
                        {
                            game.bar.swap(src_slot, dst_slot);
                        } else if let Some(idx) = game
                            .bar
                            .iter()
                            .position(|a| ((a.0 as u32).max(1)) == src)
                            && dst_slot < game.bar.len()
                        {
                            game.bar[dst_slot] = game.bar[idx];
                        }
                    }
                }
                o.thread.invoke("setDragger", vec![Value::Null]);
            }
            ("cmdDragIconClear", _) => {
                o.drag_source = None;
                o.thread.invoke("setDragger", vec![Value::Null]);
            }
            ("cmdUseItem", Some(id)) => {
                match inventory.use_item_by_id(id as u32) {
                    inventory_ui::UseItemOutcome::ConsumedHeal {
                        item_name,
                        heal_percent,
                    } => {
                        if let Some(me) = game
                            .world
                            .units
                            .iter_mut()
                            .find(|u| u.id == viewer::PLAYER)
                        {
                            let gain = (me.max_hp * i64::from(heal_percent)) / 100;
                            let healed = gain.min((me.max_hp - me.hp).max(0));
                            me.hp = (me.hp + gain).min(me.max_hp);
                            if healed > 0 {
                                let pos = crate::to_bevy(me.position) + Vec3::Y * 1.9;
                                flytext.queue.spawn(
                                    format!("+{}", (healed / 100).max(1)),
                                    flash_hud::flytext::FlytextKind::Heal,
                                    [pos.x, pos.y, pos.z],
                                );
                            }
                            o.thread.invoke(
                                "addChatMessage",
                                vec![
                                    Value::Number(0.0),
                                    Value::Number(f64::from(0x66FF88u32)),
                                    Value::String(format!("Used {item_name}.")),
                                ],
                            );
                        }
                    }
                    inventory_ui::UseItemOutcome::Equipped { item_name, .. } => {
                        o.thread.invoke(
                            "addChatMessage",
                            vec![
                                Value::Number(0.0),
                                Value::Number(f64::from(0x66CCFFu32)),
                                Value::String(format!("Equipped {item_name}.")),
                            ],
                        );
                    }
                    inventory_ui::UseItemOutcome::Unequipped { item_name, .. } => {
                        o.thread.invoke(
                            "addChatMessage",
                            vec![
                                Value::Number(0.0),
                                Value::Number(f64::from(0x66CCFFu32)),
                                Value::String(format!("Unequipped {item_name}.")),
                            ],
                        );
                    }
                    inventory_ui::UseItemOutcome::None => {}
                }
            }
            ("cmdSocialHideHelmet", _) => {
                let is_player = match args.first() {
                    Some(Value::Bool(b)) => *b,
                    _ => true,
                };
                if is_player {
                    let hide = match args.get(1) {
                        Some(Value::Bool(b)) => *b,
                        Some(Value::Number(n)) => *n != 0.0,
                        _ => !inventory.hide_helmet,
                    };
                    inventory.hide_helmet = hide;
                    inventory.dirty = true;
                }
            }
            ("cmdUnifyAppearanceToChest", _) => {
                let is_player = match args.first() {
                    Some(Value::Bool(b)) => *b,
                    _ => true,
                };
                if is_player {
                    inventory.unify_colors = !inventory.unify_colors;
                    inventory.dirty = true;
                }
            }
            ("cmdSetPlayerDarkSideCorruptionVisibility", _) => {
                let show = match args.first() {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Number(n)) => *n != 0.0,
                    _ => !inventory.dark_side_corruption,
                };
                inventory.dark_side_corruption = show;
                inventory.dirty = true;
            }
            ("cmdActivateEquipment", _) => {
                inventory.dirty = true;
            }
            ("cmdSelectDiscipline" | "cmdCommitDiscipline", Some(n)) => {
                let idx = (n as usize).saturating_sub(1);
                if idx < input::options::DISCIPLINES[game.menu.gameplay.loadout].len() {
                    game.menu.gameplay.discipline = idx;
                    commands.insert_resource(crate::LoadoutRequest);
                }
            }
            ("cmdSendChat", _) => {
                if let Some(Value::String(msg)) = args.first()
                    && !msg.trim().is_empty()
                {
                    o.thread.invoke(
                        "addChatMessage",
                        vec![
                            Value::Number(0.0),
                            Value::Number(f64::from(0xFFFFFFu32)),
                            Value::String(format!("You: {}", msg.trim())),
                        ],
                    );
                }
            }
            ("cmdAbandonQuest", Some(qid)) => {
                let target_id = qid as u32;
                let full_id = game
                    .world
                    .quests
                    .iter()
                    .find(|(id, _)| (*id as u32).max(1) == target_id)
                    .map(|(id, _)| id);
                if let Some(id) = full_id {
                    game.world.quests.abandon(id);
                    o.untracked_quests.remove(&target_id);
                }
            }
            ("cmdResetQuest", Some(qid)) => {
                let target_id = qid as u32;
                let full_id = game
                    .world
                    .quests
                    .iter()
                    .find(|(id, _)| (*id as u32).max(1) == target_id)
                    .map(|(id, _)| id);
                if let Some(id) = full_id {
                    game.world.quests.set_step(id, 1);
                }
            }
            ("cmdTrackQuest", Some(qid)) => {
                let target_id = qid as u32;
                let tracked = args
                    .get(1)
                    .and_then(|v| match v {
                        Value::Bool(b) => Some(*b),
                        _ => None,
                    })
                    .unwrap_or(true);
                if tracked {
                    o.untracked_quests.remove(&target_id);
                } else {
                    o.untracked_quests.insert(target_id);
                }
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
                    "openhero_bevy_char_sheet" => {
                        o.bevy_char_sheet_enabled = val == "true" || val == "1";
                    }
                    // `occlude` reads the level from the menu.
                    "openhero_prop_detail" => {
                        if let Some(i) = input::options::PROP_DETAIL
                            .iter()
                            .position(|(_, name, _)| *name == val)
                        {
                            game.menu.gameplay.prop_detail = i;
                        }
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
                    "openhero_story_class" => {
                        if let Some(class) = crate::story::class_of_label(val) {
                            o.prefs_open = false;
                            game.flash_prefs_open = false;
                            o.thread.invoke(
                                "onChangedPreferencesWindowEnabled",
                                vec![Value::Bool(false)],
                            );
                            commands.insert_resource(crate::story::StoryTestRequest(class));
                        }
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
                    "FlyText_Enabled" => {
                        flytext.enabled = val == "true" || val == "1";
                    }
                    "FlyText_Scale" => {
                        if let Ok(v) = val.parse::<f32>() {
                            flytext.scale = v.clamp(0.5, 2.0);
                        }
                    }
                    _ => debug!("SWTOR HUD option {id} = {val}"),
                }
            }
            ("OnCancelChangeOptionValues", _) => {
                o.prefs_open = false;
                game.flash_prefs_open = false;
            }
            ("cmdToggleLayoutWindow", _) => {
                o.layout_editor_open = !o.layout_editor_open;
                o.thread.invoke(
                    "asInvokeOnToggleEditMode",
                    vec![Value::Bool(o.layout_editor_open)],
                );
            }
            ("cmdEditWindowClosed", _) => {
                o.layout_editor_open = false;
            }
            ("cmdOpenHeroPanelClosed", _) => {
                let key = match args.first() {
                    Some(Value::String(s)) => s.to_ascii_lowercase(),
                    _ => String::new(),
                };
                if key.contains("character") || key.contains("discipline") {
                    o.char_sheet_open = false;
                } else if key.contains("inventory") {
                    o.inventory_open = false;
                } else if key.contains("abilit") {
                    o.abilities_open = false;
                } else if key.contains("log") || key.contains("mission") {
                    o.mission_log_open = false;
                } else if key.contains("ship") {
                    o.ship_open = false;
                } else if key.contains("crew") {
                    o.crew_skills_open = false;
                }
            }
            ("cmdOnWorldMapOpened", _) => {
                o.map_open = true;
            }
            ("cmdOnWorldMapClosed", _) => {
                o.map_open = false;
            }
            ("cmdSetCrewSkillsWindowEnabled", _) => {
                if let Some(Value::Bool(b)) = args.first() {
                    o.crew_skills_open = *b;
                }
            }
            ("cmdToggleCharacterSheetWindow" | "cmdToggleDisciplinesWindow", _) => {
                o.char_sheet_open = !o.char_sheet_open;
                o.thread.invoke(
                    "onChangedCharacterSheetEnabled",
                    vec![Value::Bool(o.char_sheet_open)],
                );
                if o.char_sheet_open {
                    o.schedule_panel_sync();
                }
            }
            ("cmdToggleAbilitiesWindow", _) => {
                o.abilities_open = !o.abilities_open;
                o.thread.invoke(
                    "onChangedAbilityPageEnabled",
                    vec![Value::Bool(o.abilities_open)],
                );
                if o.abilities_open {
                    o.schedule_panel_sync();
                }
            }
            ("cmdInventoryWindowOpened", _) => {
                o.inventory_open = true;
                o.schedule_panel_sync();
            }
            ("cmdInventoryWindowClosed", _) => o.inventory_open = false,
            ("cmdToggleShipSheet", _) => {
                o.ship_open = !o.ship_open;
                o.thread
                    .invoke("onChangedShipSheetEnabled", vec![Value::Bool(o.ship_open)]);
            }
            ("cmdToggleCrewSkillWindow", _) => {
                o.crew_skills_open = !o.crew_skills_open;
                o.thread.invoke(
                    "onChangedGuiCrewSkillsEnabled",
                    vec![Value::Bool(o.crew_skills_open)],
                );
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
                    "openhero_reset_quests" => {
                        game.world.quests = sim::quests::Log::default();
                        crate::story::save_quests(&mut game);
                        o.clear_missions_cache();
                        let msg = "quests: reset all quest states".to_string();
                        println!("{msg}");
                        game.log.push(msg);
                    }
                    "character_sheet" | "disciplines" => {
                        o.char_sheet_open = !o.char_sheet_open;
                        o.thread.invoke(
                            "onChangedCharacterSheetEnabled",
                            vec![Value::Bool(o.char_sheet_open)],
                        );
                        if o.char_sheet_open {
                            o.schedule_panel_sync();
                        }
                    }
                    "inventory" => {
                        o.inventory_open = !o.inventory_open;
                        o.thread.invoke(
                            "onChangedGuiInventoryEnabled",
                            vec![Value::Bool(o.inventory_open)],
                        );
                        if o.inventory_open {
                            o.schedule_panel_sync();
                        }
                    }
                    "abilities" => {
                        o.abilities_open = !o.abilities_open;
                        o.thread.invoke(
                            "onChangedAbilityPageEnabled",
                            vec![Value::Bool(o.abilities_open)],
                        );
                        if o.abilities_open {
                            o.schedule_panel_sync();
                        }
                    }
                    "mission_log" => {
                        o.mission_log_open = !o.mission_log_open;
                        o.thread.invoke(
                            "onChangedMissionLogEnabled",
                            vec![Value::Bool(o.mission_log_open)],
                        );
                        if o.mission_log_open {
                            o.schedule_panel_sync();
                        }
                    }
                    "world_map" => {
                        o.map_open = !o.map_open;
                        o.thread
                            .invoke("showWorldMap", vec![Value::Bool(o.map_open)]);
                        if o.map_open {
                            o.schedule_panel_sync();
                        }
                    }
                    "interface_editor" => {
                        o.layout_editor_open = !o.layout_editor_open;
                        o.thread.invoke(
                            "asInvokeOnToggleEditMode",
                            vec![Value::Bool(o.layout_editor_open)],
                        );
                    }
                    "preferences" => {
                        o.prefs_open = !o.prefs_open;
                        game.flash_prefs_open = o.prefs_open;
                        o.thread.invoke(
                            "onChangedPreferencesWindowEnabled",
                            vec![Value::Bool(o.prefs_open)],
                        );
                    }
                    "ship" => {
                        o.ship_open = !o.ship_open;
                        o.thread.invoke(
                            "onChangedShipSheetEnabled",
                            vec![Value::Bool(o.ship_open)],
                        );
                    }
                    "crew_skills" => {
                        o.crew_skills_open = !o.crew_skills_open;
                        o.thread.invoke(
                            "onChangedGuiCrewSkillsEnabled",
                            vec![Value::Bool(o.crew_skills_open)],
                        );
                    }
                    _ => {}
                }
            }
            // The minimap's zoom buttons and wheel (`Map.onMiniMapZoomChanged`).
            ("cmdSetMiniMapZoom", _) => {
                if let Some(Value::Number(z)) = args.first()
                    && z.is_finite()
                {
                    o.minimap_zoom = (*z as f32).clamp(0.25, 4.0);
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
    if o.synthetic_mouse_until.is_some_and(|t| std::time::Instant::now() < t) {
        return;
    }
    let Ok((window, cursor)) = windows.single() else {
        return;
    };
    let sx = f64::from(o.size.0) / f64::from(window.width().max(1.0));
    let sy = f64::from(o.size.1) / f64::from(window.height().max(1.0));
    let at = window
        .cursor_position()
        .filter(|_| cursor.visible && o.shown)
        .map(|p| (f64::from(p.x) * sx, f64::from(p.y) * sy));
    let Some((x, y)) = at else {
        if o.cursor.take().is_some() {
            o.thread.mouse(flash_hud::Mouse::Leave);
        }
        o.held = false;
        game.hud_pointer = false;
        return;
    };
    let dock = o.thread.prefs_dock();
    let in_menubar_dock = dock.open
        && dock.menubar_page_active
        && dock.rect.is_some_and(|[x0, y0, x1, y1]| {
            x >= f64::from(x0) && x <= f64::from(x1) && y >= f64::from(y0) && y <= f64::from(y1)
        });
    let in_issue_dock = dock.open
        && dock.testing_page_active
        && dock.rect.is_some_and(|rect| {
            let [x0, y0, x1, y1] = menubar_ui::issue_button_rect(rect, o.size);
            x >= f64::from(x0) && x <= f64::from(x1) && y >= f64::from(y0) && y <= f64::from(y1)
        });
    let in_bevy_char_sheet = o.bevy_char_sheet_enabled
        && dock.char_sheet_open
        && dock.char_sheet_rect.is_some_and(|rect| {
            let [x0, y0, x1, y1] = bevy_char_sheet::inset_char_sheet_rect(rect);
            x >= f64::from(x0) && x <= f64::from(x1) && y >= f64::from(y0) && y <= f64::from(y1)
        });
    let in_dock = in_menubar_dock || in_issue_dock || in_bevy_char_sheet;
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
    let using_shared_gpu = gpu_bridge.0.lock().is_ok_and(|g| g.active);
    let solid = if using_shared_gpu {
        o.thread.cursor_over()
    } else {
        images.get(&o.image).is_some_and(|image| {
            let (w, h) = (image.width() as usize, image.height() as usize);
            let (px, py) = (x as usize, y as usize);
            px < w
                && py < h
                && image
                    .data
                    .as_ref()
                    .and_then(|d| d.get((py * w + px) * 4 + 3))
                    .is_some_and(|&a| a >= SOLID_ALPHA)
        })
    };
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
    if over && mouse.just_pressed(MouseButton::Middle) {
        o.thread.mouse(flash_hud::Mouse::MiddleDown { x, y });
        o.held = true;
    }
    if o.held && mouse.just_released(MouseButton::Middle) {
        o.thread.mouse(flash_hud::Mouse::MiddleUp { x, y });
    }
    if over && wheel.delta.y != 0.0 {
        o.thread
            .mouse(flash_hud::Mouse::Wheel(f64::from(wheel.delta.y)));
    }
    // The world gets the mouse back once every button is up.
    game.hud_pointer = over;
    if !mouse.pressed(MouseButton::Left)
        && !mouse.pressed(MouseButton::Right)
        && !mouse.pressed(MouseButton::Middle)
    {
        o.held = false;
    }
}

/// Forward keyboard, character (`CharEvent`), and clipboard (`Ctrl+V`/`C`/`X`/`A`)
/// input to the Scaleform HUD movie (`SF_GFx_GUIControl` key/char slots).
fn forward_keyboard(
    overlay: Res<Overlay>,
    game: Res<crate::Game>,
    keys: Res<ButtonInput<KeyCode>>,
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    picker: Option<Res<viewer::chooser::Picker>>,
    enemy_list: Option<Res<crate::spawner::EnemyList>>,
    main_menu: Option<Res<crate::main_menu::MainMenuState>>,
) {
    if !overlay.shown
        || game.creating
        || game.menu.open
        || picker.is_some()
        || enemy_list.is_some()
        || main_menu.as_deref().is_some_and(|m| m.open && !m.in_prefs)
    {
        events.clear();
        return;
    }
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    for ev in events.read() {
        let pressed = ev.state == bevy::input::ButtonState::Pressed;
        if pressed && ctrl {
            match ev.key_code {
                KeyCode::KeyV => {
                    overlay
                        .thread
                        .key(flash_hud::KeyInput::Control(flash_hud::TextControlCode::Paste));
                    continue;
                }
                KeyCode::KeyC => {
                    overlay
                        .thread
                        .key(flash_hud::KeyInput::Control(flash_hud::TextControlCode::Copy));
                    continue;
                }
                KeyCode::KeyX => {
                    overlay
                        .thread
                        .key(flash_hud::KeyInput::Control(flash_hud::TextControlCode::Cut));
                    continue;
                }
                KeyCode::KeyA => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::SelectAll,
                    ));
                    continue;
                }
                _ => {}
            }
        }
        if pressed {
            match ev.key_code {
                KeyCode::Backspace => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::Backspace,
                    ));
                }
                KeyCode::Delete => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::Delete,
                    ));
                }
                KeyCode::ArrowLeft => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::MoveLeft,
                    ));
                }
                KeyCode::ArrowRight => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::MoveRight,
                    ));
                }
                KeyCode::Home => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::MoveLeftLine,
                    ));
                }
                KeyCode::End => {
                    overlay.thread.key(flash_hud::KeyInput::Control(
                        flash_hud::TextControlCode::MoveRightLine,
                    ));
                }
                _ => {}
            }
            if !ctrl
                && let Some(ref text) = ev.text
            {
                for ch in text.chars() {
                    if !ch.is_control() {
                        overlay.thread.key(flash_hud::KeyInput::Text(ch));
                    }
                }
            }
        }
        let desc = match ev.key_code {
            KeyCode::Enter | KeyCode::NumpadEnter => Some(flash_hud::KeyDescriptor {
                physical_key: flash_hud::PhysicalKey::Enter,
                logical_key: flash_hud::LogicalKey::Named(flash_hud::NamedKey::Enter),
                key_location: flash_hud::KeyLocation::Standard,
            }),
            KeyCode::Escape => Some(flash_hud::KeyDescriptor {
                physical_key: flash_hud::PhysicalKey::Escape,
                logical_key: flash_hud::LogicalKey::Named(flash_hud::NamedKey::Escape),
                key_location: flash_hud::KeyLocation::Standard,
            }),
            KeyCode::Tab => Some(flash_hud::KeyDescriptor {
                physical_key: flash_hud::PhysicalKey::Tab,
                logical_key: flash_hud::LogicalKey::Named(flash_hud::NamedKey::Tab),
                key_location: flash_hud::KeyLocation::Standard,
            }),
            _ => None,
        };
        if let Some(d) = desc {
            overlay.thread.key(if pressed {
                flash_hud::KeyInput::Down(d)
            } else {
                flash_hud::KeyInput::Up(d)
            });
        }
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

fn resize(
    mut overlay: ResMut<Overlay>,
    windows: Query<&Window, With<PrimaryWindow>>,
    gpu_bridge: Res<SharedHudGpuBridge>,
) {
    let size = window_size(&windows);
    if size != overlay.size {
        let now = std::time::Instant::now();
        match overlay.pending_resize {
            Some((pending, since)) if pending == size => {
                // Wait 120 ms for windowed -> fullscreen transitions to settle
                // before reallocating Ruffle and nameplate GPU render targets.
                if now.duration_since(since) >= std::time::Duration::from_millis(120) {
                    overlay.pending_resize = None;
                    overlay.size = size;
                    if let Ok(mut guard) = gpu_bridge.0.lock() {
                        guard.pending_frame = None;
                        guard.pending_nameplates_frame = None;
                    }
                    overlay.thread.resize(size.0, size.1);
                }
            }
            _ => {
                overlay.pending_resize = Some((size, now));
            }
        }
    } else {
        overlay.pending_resize = None;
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
        for (color, text) in &feed.chat_lines {
            overlay.thread.invoke(
                "addChatMessage",
                vec![
                    Value::Number(0.0),
                    Value::Number(f64::from(*color)),
                    Value::String(text.clone()),
                ],
            );
            if text.ends_with(" was defeated.") && !text.starts_with("You ") {
                overlay.player_xp += 150;
                let needed = overlay.player_level * 1000;
                if overlay.player_xp >= needed {
                    overlay.player_xp -= needed;
                    overlay.player_level += 1;
                    overlay.thread.invoke_function(
                        "setPlayerLevel",
                        vec![Value::Number(f64::from(overlay.player_level))],
                    );
                    overlay.thread.invoke(
                        "setCharacterLevel",
                        vec![
                            Value::Number(PLAYER_ID),
                            Value::Number(f64::from(overlay.player_level)),
                        ],
                    );
                }
                overlay.thread.invoke_function(
                    "setPlayerXp",
                    vec![Value::Number(f64::from(overlay.player_xp))],
                );
                overlay.thread.invoke_function(
                    "setPlayerXpNeeded",
                    vec![Value::Number(f64::from(overlay.player_level * 1000))],
                );
            }
        }
    }
    if *feed == overlay.sent {
        return;
    }
    let before = overlay.sent.clone();
    let thread = &overlay.thread;
    if let Some(player) = &feed.player {
        let style_changed = before
            .player
            .as_ref()
            .is_none_or(|old| (old.resource_style - player.resource_style).abs() > 0.01);
        if before.player.is_none() {
            thread.invoke_function("setPlayerId", vec![Value::Number(PLAYER_ID)]);
        }
        if style_changed {
            let style = if player.resource_style > 0.0 {
                player.resource_style
            } else {
                2.0
            };
            thread.invoke("onChangedPlayerEnergyStyle", vec![Value::Number(style)]);
            thread.invoke(
                "setCharacterResourceStyle",
                vec![Value::Number(PLAYER_ID), Value::Number(style)],
            );
        }
        send_unit(
            thread,
            PLAYER_ID,
            player,
            before.player.as_ref(),
            feed.clock,
        );
        if before.player.is_none() {
            thread.invoke_function(
                "setPlayerLevel",
                vec![Value::Number(f64::from(overlay.player_level))],
            );
            thread.invoke_function(
                "setPlayerXp",
                vec![Value::Number(f64::from(overlay.player_xp))],
            );
            thread.invoke_function(
                "setPlayerXpNeeded",
                vec![Value::Number(f64::from(overlay.player_level * 1000))],
            );
            thread.invoke_function("setPlayerRestXp", vec![Value::Number(0.0)]);
        }
    }
    let target_id = |u: &Unit| {
        if u.sim_id == viewer::PLAYER.0 as u64 {
            PLAYER_ID
        } else {
            TARGET_BASE + u.sim_id as f64
        }
    };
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
    match (&feed.target_of_target, &before.target_of_target) {
        (Some(tot), old) => {
            let changed = old.as_ref().is_none_or(|o| o.sim_id != tot.sim_id);
            let tid = target_id(tot);
            if changed {
                thread.invoke("onChangedTargetOfTargetId", vec![Value::Number(tid)]);
                thread.invoke(
                    "onChangedTargetOfTargetLevel",
                    vec![Value::Number(f64::from(tot.level))],
                );
            }
            if tid != PLAYER_ID && feed.target.as_ref().is_none_or(|t| t.sim_id != tot.sim_id) {
                let old = old.as_ref().filter(|_| !changed);
                send_unit(thread, tid, tot, old, feed.clock);
            }
        }
        (None, Some(_)) => {
            thread.invoke("onChangedTargetOfTargetId", vec![Value::Number(0.0)]);
        }
        (None, None) => {}
    }
    if feed.bar != before.bar {
        send_bar(thread, &feed.bar, &before.bar);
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

/// Sync Mission Tracker / Log, World Map / Minimap, Character Sheet tooltips,
/// and Inventory capacity from live OpenHero state into `HudThread`.
fn sync_panels(
    overlay: Option<ResMut<Overlay>>,
    feed: Res<Feed>,
    game: Res<crate::Game>,
    walk: Res<crate::Walk>,
    area: Option<Res<viewer::AreaPlay>>,
    quest_index: Option<Res<crate::QuestIndex>>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    mut inventory: ResMut<inventory_ui::PlayerInventory>,
) {
    let _slow = crate::SlowSystem::new("flash::sync_panels");
    let Some(mut overlay) = overlay else { return };
    if !overlay.shown {
        return;
    }

    // 1. Inventory capacity, wallet currencies, and quickbar unlock (once after HUD is ready).
    if !overlay.inventory_init_sent {
        overlay
            .thread
            .invoke("setInventoryCapacity", vec![Value::Number(80.0)]);
        overlay
            .thread
            .invoke("setInventoryMaxCapacity", vec![Value::Number(80.0)]);
        overlay.thread.invoke(
            "setPlayerMoney",
            vec![Value::String("10,000".into()), Value::Number(10_000.0)],
        );
        overlay.thread.set_currencies(vec![
            flash_hud::panels::CurrencyEntry {
                id: 9501,
                name: "Tech Fragments".to_string(),
                icon: String::new(),
                amount: 1_500,
                quality: 3,
                max_allowed: 11_000,
                max_weekly: 0,
                current_weekly: 0,
                order: 1,
            },
            flash_hud::panels::CurrencyEntry {
                id: 9502,
                name: "Conquest Commendations".to_string(),
                icon: String::new(),
                amount: 500,
                quality: 2,
                max_allowed: 2_500,
                max_weekly: 0,
                current_weekly: 0,
                order: 2,
            },
        ]);
        overlay
            .thread
            .invoke("setMaxPermittedQuickslotIndex", vec![Value::Number(72.0)]);
        overlay.inventory_init_sent = true;
    }

    // 2. Mission Tracker & Mission Log from real `g.world.quests` + `QuestIndex`.
    let missions_hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        quest_index
            .as_deref()
            .and_then(|qi| qi.missions.as_ref())
            .map_or(0usize, |ms| ms.len())
            .hash(&mut h);
        area.as_deref()
            .map_or("", |a| a.area.name.as_str())
            .hash(&mut h);
        overlay.untracked_quests.len().hash(&mut h);
        let mut untracked_xor = 0u32;
        for &id in &overlay.untracked_quests {
            untracked_xor ^= id.wrapping_mul(2654435761);
        }
        untracked_xor.hash(&mut h);
        for (qid, progress) in game.world.quests.iter() {
            let sim::quests::Progress::At(step_num) = progress else {
                continue;
            };
            qid.hash(&mut h);
            step_num.hash(&mut h);
            if let Some(m) = quest_index
                .as_deref()
                .and_then(|qi| qi.missions.as_ref())
                .and_then(|ms| ms.get(qid))
            {
                for t in m.tasks_at(step_num) {
                    game.world.quests.task_count(qid, t.key).hash(&mut h);
                }
            }
        }
        h.finish()
    };
    if overlay.last_missions_hash != Some(missions_hash) {
        overlay.last_missions_hash = Some(missions_hash);
        let mut missions = Vec::new();
        for (qid, progress) in game.world.quests.iter() {
            let sim::quests::Progress::At(step_num) = progress else {
                continue;
            };
            let meta = quest_index
                .as_deref()
                .and_then(|qi| qi.missions.as_ref())
                .and_then(|ms| ms.get(qid));
            // A hidden quest, or one with no task line anywhere (a class's story
            // variables, `JK Global Variables`), is the game's own bookkeeping,
            // not a mission the journal lists.
            if meta.is_some_and(|m| {
                m.hidden || !m.steps.iter().flat_map(|s| &s.tasks).any(|t| t.text.is_some())
            }) {
                continue;
            }
            let (title, category, level, is_class_quest, is_repeatable, journal_entry, tasks) =
                match meta {
                    Some(m) => {
                        let tasks = m
                            .tasks_at(step_num)
                            .iter()
                            .map(|t| {
                                let cur = game.world.quests.task_count(qid, t.key);
                                let done = t.count > 0 && cur >= t.count;
                                let base = t
                                    .text
                                    .clone()
                                    .unwrap_or_else(|| format!("Objective {}", t.number));
                                let label = if t.count > 1 {
                                    format!("{base}: {cur}/{}", t.count)
                                } else {
                                    base
                                };
                                (label, done)
                            })
                            .collect();
                        let journal = m
                            .step(step_num)
                            .and_then(|s| s.journal_text.clone())
                            .unwrap_or_default();
                        (
                            m.label().to_string(),
                            if m.class_quest {
                                "Class".to_string()
                            } else {
                                area.as_deref()
                                    .map(|a| a.area.name.clone())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| "Mission".to_string())
                            },
                            m.level.unwrap_or(1).max(1) as u32,
                            m.class_quest,
                            m.repeatable,
                            journal,
                            tasks,
                        )
                    }
                    None => (
                        format!("Quest {qid:016x}"),
                        "Mission".to_string(),
                        1,
                        false,
                        false,
                        String::new(),
                        vec![(format!("Step {step_num}"), false)],
                    ),
                };
            let short_id = (qid as u32).max(1);
            missions.push(flash_hud::panels::MissionEntry {
                id: short_id,
                title,
                category,
                level,
                is_tracked: !overlay.untracked_quests.contains(&short_id),
                is_repeatable,
                is_class_quest,
                journal_entry,
                tasks,
            });
        }
        if overlay.last_missions != missions {
            overlay.thread.set_missions(PLAYER_ID, missions.clone());
            overlay.last_missions = missions;
        }
    }

    // 3. World Map & Minimap: area metadata, player coordinates, and radar bitmap.
    let (wanted_area_name, wanted_area_id) = match area.as_deref() {
        Some(a) => (a.area.name.as_str(), a.id.as_str()),
        None => ("Practice Arena", "0"),
    };
    let area_changed = overlay.last_map_info.area_name != wanted_area_name
        || overlay.last_map_info.area_id != wanted_area_id;
    if area_changed {
        let map_info = flash_hud::panels::MapInfo {
            area_name: wanted_area_name.to_string(),
            area_id: wanted_area_id.to_string(),
            map_name: wanted_area_name.to_string(),
            bounds: None,
        };
        let zone_name = map_info.area_name.clone();
        let area_id = map_info.area_id.clone();
        overlay.thread.set_map_info(map_info.clone());
        overlay.last_map_info = map_info;
        overlay.area_map_notes = install
            .as_deref()
            .and_then(|inst| {
                let path = format!("/resources/world/areas/{wanted_area_id}/mapnotes.not");
                inst.0.read(&path)?.ok()
            })
            .and_then(|bytes| fmt_swtor::mapnotes::read(&bytes).ok())
            .unwrap_or_default();
        overlay.last_map_notes_hash = 0;
        overlay.thread.invoke(
            "setZoneName",
            vec![Value::String(zone_name), Value::Bool(false)],
        );
        overlay.thread.invoke(
            "setCurrentMapID",
            vec![Value::String(area_id.clone())],
        );
        overlay.thread.invoke("setLocalMapID", vec![Value::String(area_id.clone())]);
        overlay.area_map = None;
        overlay.map_page = None;
        overlay.last_minimap = None;
        overlay.area_map_rx = if area_id.bytes().all(|b| b.is_ascii_digit()) {
            let (tx, rx) = std::sync::mpsc::channel();
            let area_name_hint = area.as_deref().map(|a| a.area.name.clone());
            let shared_install = install.as_deref().map(|i| i.0.clone());
            let shared_catalog = catalog.as_deref().map(|c| c.0.clone());
            std::thread::Builder::new()
                .name("area map loader".into())
                .spawn(move || {
                    let loaded = shared_install
                        .or_else(|| {
                            tor_vfs::Install::find()
                                .and_then(|root| tor_vfs::Install::open(&root).ok())
                                .map(std::sync::Arc::new)
                        })
                        .and_then(|inst| {
                            load_area_map_cache(
                                &inst,
                                shared_catalog.as_deref(),
                                &area_id,
                                area_name_hint.as_deref(),
                            )
                        });
                    let _ = tx.send(loaded);
                })
                .ok()
                .map(|_| std::sync::Mutex::new(rx))
        } else {
            None
        };
    }

    let mut map_loaded = false;
    let received_map = overlay
        .area_map_rx
        .as_ref()
        .and_then(|rx| rx.lock().ok()?.try_recv().ok());
    if let Some(loaded) = received_map {
        if let Some(page) = loaded.as_ref().and_then(|c| c.maps.pages.first()) {
            let mut info = overlay.last_map_info.clone();
            info.bounds = Some([
                f64::from(page.min_xz[0]),
                0.0,
                f64::from(page.min_xz[1]),
                f64::from(page.max_xz[0]),
                0.0,
                f64::from(page.max_xz[1]),
            ]);
            overlay.thread.set_map_info(info.clone());
            overlay.last_map_info = info;
        }
        overlay.area_map = loaded;
        overlay.area_map_rx = None;
        map_loaded = true;
    }

    let player_feet = walk
        .feet(&game.world)
        .unwrap_or_else(|| {
            game.world
                .unit(viewer::PLAYER)
                .map_or(Vec3::ZERO, |u| viewer::to_bevy(u.position))
        });
    // The page the player is on: the game's own trigger boxes decide it
    // (`swtor_world::minimap`), so each floor shows its own map.
    let mut page_changed = false;
    if let Some(cached) = overlay.area_map.as_ref() {
        let at = fmt_swtor::math::V3::new(player_feet.x, player_feet.y, player_feet.z);
        let page = cached.maps.page_at(at, overlay.map_page);
        if page != overlay.map_page {
            if let Some(p) = page.and_then(|i| cached.maps.pages.get(i)) {
                info!("minimap: page {}", p.name);
            }
            overlay.map_page = page;
            page_changed = true;
        }
    }
    // The map's own axes are the area's: x, then z (the HUD's
    // `MapContainer.getLocalPoint` places icons by x and z, no flip).
    let pos = (player_feet.x.round() as i32, player_feet.z.round() as i32);
    let pos_y = player_feet.y.round() as i32;
    if area_changed || map_loaded || page_changed || overlay.last_pos != Some(pos) {
        overlay.last_pos = Some(pos);
        overlay.thread.invoke_function(
            "setPlayerPosition",
            vec![
                Value::Number(f64::from(player_feet.x)),
                Value::Number(f64::from(player_feet.y)),
                Value::Number(f64::from(player_feet.z)),
            ],
        );
    }
    // The overlay map (`HudWorldMap`) and the World Map show the whole page
    // the player is on, and place the player's arrow on it themselves from
    // the page's bounds, so the pictures change only with the page.
    if area_changed || map_loaded || page_changed {
        let page = overlay
            .area_map
            .as_ref()
            .zip(overlay.map_page)
            .and_then(|(cached, i)| cached.page(i));
        let (smallmap, worldmap) = match &page {
            Some(view) => (
                render_area_worldmap(view, &game, &walk, SMALLMAP_SIZE),
                render_area_worldmap(view, &game, &walk, WORLDMAP_SIZE),
            ),
            None => (
                render_radar(&game, &walk, player_feet, SMALLMAP_SIZE),
                render_radar(&game, &walk, player_feet, WORLDMAP_SIZE),
            ),
        };
        overlay
            .thread
            .set_dynamic_image("img://rtt_smallmap", smallmap);
        overlay
            .thread
            .set_dynamic_image("img://rtt_worldmap", worldmap);
        // The HUD's map data keeps one rectangle for every map but the
        // minimap (`MapDataProvider.setWorldMapBounds(minX, minY, maxX,
        // maxY)`, where its "y" is the world's z).
        if let Some(view) = &page {
            overlay.thread.invoke(
                "onSetWorldMapBounds",
                vec![
                    Value::Number(f64::from(view.min_xz[0])),
                    Value::Number(f64::from(view.min_xz[1])),
                    Value::Number(f64::from(view.max_xz[0])),
                    Value::Number(f64::from(view.max_xz[1])),
                ],
            );
        }
    }

    // The HUD's minimap (`Map`, `img://rtt_minimap`): the engine draws the
    // map around the player at the HUD's zoom, north up, and tells the HUD
    // the world rectangle it drew, so the HUD's arrow and icons sit on it.
    let facing = game.facing;
    let state = (player_feet, facing, overlay.map_page, overlay.minimap_zoom);
    let redraw = match overlay.last_minimap {
        None => true,
        Some((feet, f, page, zoom)) => {
            feet.distance(player_feet) > 0.05
                || (f - facing).abs() > 0.5_f32.to_radians()
                || page != overlay.map_page
                || zoom != overlay.minimap_zoom
                || area_changed
                || map_loaded
        }
    };
    if redraw {
        overlay.last_minimap = Some(state);
        let range = MINIMAP_RANGE_AT_ZOOM_1 / overlay.minimap_zoom.max(0.1);
        let page = overlay
            .area_map
            .as_ref()
            .zip(overlay.map_page)
            .and_then(|(cached, i)| cached.page(i));
        let image = render_minimap(page.as_ref(), &game, &walk, player_feet, range);
        overlay.thread.set_dynamic_image("img://rtt_minimap", image);
        // The minimap's own rectangle (`MapDataProvider.setMiniMapBounds`).
        overlay.thread.invoke(
            "onSetMiniMapBounds",
            vec![
                Value::Number(f64::from(player_feet.x - range)),
                Value::Number(f64::from(player_feet.z - range)),
                Value::Number(f64::from(player_feet.x + range)),
                Value::Number(f64::from(player_feet.z + range)),
            ],
        );
        // The arrow's turn. The HUD's `MapContainer.setPlayerRotationY`
        // turns the arrow by minus the angle it is given (the game's yaw
        // turns the other way from screen clockwise), so the facing yaw (0
        // along -z, growing toward +x, which is clockwise on the north-up
        // map) goes negated.
        overlay.thread.invoke_function(
            "setPlayerRotationY",
            vec![Value::Number(f64::from(-facing.to_degrees()))],
        );
    }

    // 4. Character Sheet summary tooltips from live sim stats & equipped gear.
    if let Some(me) = game.world.unit(viewer::PLAYER) {
        let discipline = game.menu.gameplay.discipline_label();
        let loadout = game.menu.gameplay.loadout_name();
        let level = overlay.player_level.max(1);
        inventory.ensure_seeded(
            loadout,
            level,
            install.as_deref().map(|i| &*i.0),
            catalog.as_deref().map(|c| &*c.0),
        );
        let avg_rating = inventory.average_item_rating();
        let total_armor = inventory.total_armor_rating();
        let cs_changed = inventory.dirty
            || match overlay.last_char_sheet_key.as_ref() {
                Some(k) => {
                    k.0 != level
                        || k.1 != loadout
                        || k.2 != discipline
                        || k.3 != me.hp / 100
                        || k.4 != me.max_hp / 100
                        || k.5 != me.resource.current / 100
                        || k.6 != me.resource.max / 100
                        || k.7 != me.stats.bonus_damage
                        || k.8 != me.stats.bonus_healing
                }
                None => true,
            };
        if cs_changed {
            overlay.last_char_sheet_key = Some((
                level,
                loadout.to_string(),
                discipline.to_string(),
                me.hp / 100,
                me.max_hp / 100,
                me.resource.current / 100,
                me.resource.max / 100,
                me.stats.bonus_damage,
                me.stats.bonus_healing,
            ));
            let char_sheet = flash_hud::panels::CharacterSheetInfo {
                level_tooltip: format!("Level {level} {loadout} ({discipline})"),
                damage_tooltip: format!("Discipline: {discipline}"),
                survivability_tooltip: format!(
                    "Health: {} / {}  Armor: {}",
                    me.hp / 100,
                    me.max_hp / 100,
                    total_armor
                ),
                support_tooltip: format!(
                    "Resource: {} / {}",
                    me.resource.current / 100,
                    me.resource.max / 100
                ),
                item_rating_tooltip: format!("Class: {loadout}  Avg Item Rating: {avg_rating}"),
                damage_stat: format!("{:.0}", me.stats.bonus_damage as f64 / 100.0 + 100.0),
                survivability_stat: format!("{}", me.max_hp / 100),
                support_stat: format!("{:.0}", me.stats.bonus_healing as f64 / 100.0 + 50.0),
                item_rating_stat: format!("{avg_rating}"),
                hide_helmet: inventory.hide_helmet,
                unify_colors: inventory.unify_colors,
                dark_side_corruption: inventory.dark_side_corruption,
            };
            if overlay.last_char_sheet != char_sheet {
                overlay.thread.set_char_sheet(char_sheet.clone());
                overlay.last_char_sheet = char_sheet;
            }
        }

        if inventory.dirty {
            inventory.sync_character_sheet(
                &overlay.thread,
                "Hero",
                loadout,
                level,
                &overlay.last_char_sheet,
            );
            inventory.dirty = false;
        }

        // 5. Delayed panel-data replay after a lazy panel SWF loads and
        //    registers its invoke listeners (two pulses so nested child panels
        //    such as CharacterSheet -> Inventory also receive data).
        let now = std::time::Instant::now();
        let mut due = false;
        if overlay.panel_sync_due.is_some_and(|t| now >= t) {
            overlay.panel_sync_due = None;
            due = true;
        }
        if overlay.panel_sync_follow_up.is_some_and(|t| now >= t) {
            overlay.panel_sync_follow_up = None;
            due = true;
        }
        if due {
            overlay.thread.invoke(
                "setZoneName",
                vec![
                    Value::String(overlay.last_map_info.area_name.clone()),
                    Value::Bool(false),
                ],
            );
            overlay.thread.invoke(
                "setCurrentMapID",
                vec![Value::String(overlay.last_map_info.area_id.clone())],
            );
            overlay.thread.invoke(
                "setLocalMapID",
                vec![Value::String(overlay.last_map_info.area_id.clone())],
            );
            overlay.thread.invoke_function(
                "setPlayerPosition",
                vec![
                    Value::Number(f64::from(pos.0)),
                    Value::Number(f64::from(pos_y)),
                    Value::Number(f64::from(pos.1)),
                ],
            );
            overlay
                .thread
                .invoke("setInventoryCapacity", vec![Value::Number(80.0)]);
            overlay
                .thread
                .invoke("setInventoryMaxCapacity", vec![Value::Number(80.0)]);
            overlay.thread.invoke(
                "setQuestCapacity",
                vec![Value::Number(overlay.last_missions.len() as f64)],
            );
            overlay
                .thread
                .invoke("setQuestMaxCapacity", vec![Value::Number(25.0)]);
            inventory.sync_character_sheet(
                &overlay.thread,
                "Hero",
                loadout,
                level,
                &overlay.last_char_sheet,
            );
            // Replay live map markers when panels finish lazy-loading.
            overlay.last_map_notes_hash = 0;
            overlay.thread.invoke_function(
                "setAbilityTabNames",
                vec![
                    Value::Number(1.0),
                    Value::String(loadout.to_string()),
                    Value::Number(0.0),
                    Value::Null,
                    Value::Null,
                    Value::Null,
                ],
            );
            let mut ability_args = Vec::with_capacity(feed.bar.len() * 14);
            for (idx, slot) in feed.bar.iter().enumerate() {
                ability_args.push(Value::Number(idx as f64));
                ability_args.push(Value::Number(SLOT_ABILITY));
                ability_args.push(Value::Number(f64::from(slot.id)));
                ability_args.push(Value::Number(if slot.in_range { 0.0 } else { 1.0 }));
                ability_args.push(Value::Bool(false));
                ability_args.push(Value::Number(f64::from(slot.id)));
                ability_args.push(Value::Number(0.0));
                ability_args.push(Value::Number(0.0));
                ability_args.push(Value::Number(0.0));
                ability_args.push(Value::Number(0.0));
                ability_args.push(Value::Number(1.0));
                ability_args.push(Value::Bool(false));
                ability_args.push(Value::Bool(false));
                ability_args.push(Value::Number(PLAYER_ID));
            }
            if !ability_args.is_empty() {
                overlay
                    .thread
                    .invoke_function("onChangedPlayerAbilities", ability_args);
            }
            overlay.thread.replay_missions(PLAYER_ID);
        }
    }

    // 6. Disciplines, Abilities tab data, and Codex data backed by the install's records.
    if overlay.last_discipline_loadout != Some(game.menu.gameplay.loadout) {
        overlay.last_discipline_loadout = Some(game.menu.gameplay.loadout);
        let list = panel_data::build_discipline_entries(game.menu.gameplay.loadout);
        overlay.thread.set_disciplines(list);
        let loadout_name = game.menu.gameplay.loadout_name().to_string();
        let ability_ids: Vec<u32> = feed.bar.iter().map(|s| s.id).collect();
        overlay
            .thread
            .set_ability_tabs(vec![flash_hud::panels::AbilityTabEntry {
                id: 1,
                label: loadout_name,
                ability_ids,
            }]);
    }
    if overlay.last_codex_area.as_deref() != Some(wanted_area_name)
        && let Some(cat) = catalog.as_deref()
    {
        overlay.last_codex_area = Some(wanted_area_name.to_string());
        let names = cat.0.names_starting_with("cdx.");
        let (cats, entries) = panel_data::build_codex_from_names(&names, wanted_area_name);
        overlay.thread.set_codex(cats, entries);
        overlay.thread.invoke("onCodexLoaded", Vec::new());
    }

    // 7. Live Minimap and World Map markers (area mapnotes, quest NPCs, live units).
    {
        use std::hash::{Hash, Hasher};
        let markers = panel_data::collect_live_map_markers(
            &overlay.area_map_notes,
            &game.npcs,
            &game.world.units,
            viewer::PLAYER,
        );
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        markers.len().hash(&mut hasher);
        for m in &markers {
            m.id.hash(&mut hasher);
            // Quantize to 2m grid so subtle movement does not flood Ruffle.
            ((m.pos.x * 0.5).round() as i32).hash(&mut hasher);
            ((m.pos.z * 0.5).round() as i32).hash(&mut hasher);
        }
        let hash = hasher.finish();
        if area_changed || map_loaded || page_changed || hash != overlay.last_map_notes_hash {
            overlay.last_map_notes_hash = hash;
            let args = panel_data::build_map_notes_args(&markers);
            overlay.thread.invoke("onClearMiniMapNotes", Vec::new());
            overlay.thread.invoke("onClearMapNotes", Vec::new());
            if !args.is_empty() {
                overlay.thread.invoke("onSetMiniMapNotes", args.clone());
                overlay.thread.invoke("onSetMapNotes", args);
            }
        }
    }
}

/// Try to load SWTOR's real area map `.dds` texture and bounds for `area_id`.
fn load_area_map_cache(
    install: &tor_vfs::Install,
    catalog: Option<&swtor_world::catalog::PrototypeCatalog>,
    area_id: &str,
    area_name_hint: Option<&str>,
) -> Option<AreaMapCache> {
    if !area_id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let area_num: u64 = area_id.parse().ok()?;
    // The run's shared catalog when there is one (building one here walked
    // the whole install again on this thread).
    let owned_gom;
    let gom = match catalog {
        Some(c) => c,
        None => {
            owned_gom = swtor_world::catalog::PrototypeCatalog::new(install);
            &owned_gom
        }
    };
    // The area's own map pages, textures and floor triggers.
    if let Some(maps) = swtor_world::minimap::AreaMaps::load(install, gom, area_num) {
        // Large open areas carry dozens of pages; keep their memory in check.
        let side = if maps.pages.len() > 8 { 512 } else { 1024 };
        let images: Vec<Option<flash_hud::game::Image>> = maps
            .pages
            .iter()
            .map(|p| {
                let bytes = install.read(&p.texture)?.ok()?;
                let d = fmt_swtor::dds::read_capped(&bytes, side).ok()?;
                Some(flash_hud::game::Image {
                    width: d.width,
                    height: d.height,
                    rgba: d.rgba,
                })
            })
            .collect();
        if images.iter().any(Option::is_some) {
            info!(
                "minimap: {} map pages, {} floor triggers",
                maps.pages.len(),
                maps.triggers.len()
            );
            return Some(AreaMapCache { maps, images });
        }
    }
    // No map pages: the older guesses at a texture name, as one page.
    let mut candidates: Vec<(String, Option<[f32; 3]>, Option<[f32; 3]>)> = Vec::new();
    for (_, _, fields) in gom.records_starting_with(install, "world.") {
        let meta = fmt_swtor::gom::known::WorldAreaMeta::from_fields(&fields);
        if meta.area_id == Some(area_num) {
            for page in meta.pages {
                candidates.push((page.map_name, page.min_coord, page.max_coord));
            }
            if let Some(name) = meta.map_name {
                candidates.push((name, meta.min_coord, meta.max_coord));
            }
            break;
        }
    }
    if let Some(name) = area_name_hint
        && !name.is_empty()
    {
        candidates.push((name.to_ascii_lowercase(), None, None));
    }
    candidates.push(("main".to_string(), None, None));

    for (name, min_c, max_c) in candidates {
        let lower = name.to_ascii_lowercase();
        let paths = [
            format!("/resources/world/areas/{area_id}/{lower}_r.dds"),
            format!("/resources/world/areas/{area_id}/minimaps/{lower}_r.dds"),
            format!("/resources/world/areas/{area_id}/map_{lower}_r.dds"),
        ];
        for path in paths {
            if let Some(Ok(bytes)) = install.read(&path)
                && let Ok(decoded) = fmt_swtor::dds::read(&bytes)
            {
                let (min_xz, max_xz) = match (min_c, max_c) {
                    (Some(mn), Some(mx))
                        if (mx[0] - mn[0]).abs() > 1.0 && (mx[2] - mn[2]).abs() > 1.0 =>
                    {
                        ([mn[0] * 10.0, mn[2] * 10.0], [mx[0] * 10.0, mx[2] * 10.0])
                    }
                    _ => ([-250.0, -250.0], [250.0, 250.0]),
                };
                return Some(AreaMapCache {
                    maps: swtor_world::minimap::AreaMaps {
                        pages: vec![swtor_world::minimap::Page {
                            name: lower.clone(),
                            min_xz,
                            max_xz,
                            texture: path.clone(),
                            trigger_names: vec![],
                            has_parent: false,
                        }],
                        triggers: vec![],
                    },
                    images: vec![Some(flash_hud::game::Image {
                        width: decoded.width,
                        height: decoded.height,
                        rgba: decoded.rgba,
                    })],
                });
            }
        }
    }
    None
}

fn draw_map_dot(rgba: &mut [u8], w: u32, h: u32, cx: i32, cy: i32, radius: i32, color: [u8; 4]) {
    for oy in -radius..=radius {
        for ox in -radius..=radius {
            if ox * ox + oy * oy > radius * radius {
                continue;
            }
            let x = cx + ox;
            let y = cy + oy;
            if x >= 0 && x < w as i32 && y >= 0 && y < h as i32 {
                let idx = ((y as u32 * w + x as u32) * 4) as usize;
                rgba[idx..idx + 4].copy_from_slice(&color);
            }
        }
    }
}

fn sample_bilinear(img: &flash_hud::game::Image, fx: f32, fy: f32) -> [u8; 4] {
    let w = img.width.max(1) as i32;
    let h = img.height.max(1) as i32;
    let x0 = (fx.floor() as i32).clamp(0, w - 1);
    let y0 = (fy.floor() as i32).clamp(0, h - 1);
    let x1 = (x0 + 1).clamp(0, w - 1);
    let y1 = (y0 + 1).clamp(0, h - 1);
    let tx = (fx - fx.floor()).clamp(0.0, 1.0);
    let ty = (fy - fy.floor()).clamp(0.0, 1.0);
    let px = |x: i32, y: i32| -> &[u8] {
        let idx = ((y as u32 * img.width + x as u32) * 4) as usize;
        &img.rgba[idx..idx + 4]
    };
    let p00 = px(x0, y0);
    let p10 = px(x1, y0);
    let p01 = px(x0, y1);
    let p11 = px(x1, y1);
    let mut out = [0u8; 4];
    for c in 0..4 {
        let top = f32::from(p00[c]) * (1.0 - tx) + f32::from(p10[c]) * tx;
        let bot = f32::from(p01[c]) * (1.0 - tx) + f32::from(p11[c]) * tx;
        out[c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Render a whole map page at `out` x `out` with its area NPCs (gold) and
/// living foes (red). The HUD draws the player's arrow itself, from the
/// page's bounds. A page larger than `out` is averaged down, so it stays
/// clean rather than aliased.
fn render_area_worldmap(
    cached: &MapPageView<'_>,
    game: &crate::Game,
    walk: &crate::Walk,
    out: u32,
) -> flash_hud::game::Image {
    const OUT_MAX: u32 = 4096;
    let out = out.clamp(1, OUT_MAX);
    #[allow(non_snake_case)]
    let OUT = out;
    let mut rgba = vec![0u8; (OUT * OUT * 4) as usize];
    let img = cached.image;
    let (sw, sh) = (img.width.max(1), img.height.max(1));
    if sw >= OUT * 2 && sh >= OUT * 2 {
        // Box filter: each output pixel is the mean of its source block.
        let (kx, ky) = (sw / OUT, sh / OUT);
        for y in 0..OUT {
            for x in 0..OUT {
                let mut acc = [0u32; 4];
                for sy in y * ky..(y + 1) * ky {
                    for sx in x * kx..(x + 1) * kx {
                        let i = ((sy * sw + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += u32::from(img.rgba[i + c]);
                        }
                    }
                }
                let n = kx * ky;
                let d = ((y * OUT + x) * 4) as usize;
                for c in 0..4 {
                    rgba[d + c] = (acc[c] / n) as u8;
                }
            }
        }
    } else {
        let scale_x = (sw as f32 - 1.0) / (OUT - 1).max(1) as f32;
        let scale_y = (sh as f32 - 1.0) / (OUT - 1).max(1) as f32;
        for y in 0..OUT {
            let fy = y as f32 * scale_y;
            for x in 0..OUT {
                let fx = x as f32 * scale_x;
                let d_idx = ((y * OUT + x) * 4) as usize;
                rgba[d_idx..d_idx + 4].copy_from_slice(&sample_bilinear(img, fx, fy));
            }
        }
    }
    let dot_r = (OUT as i32 / 170).max(2);
    let span_x = (cached.max_xz[0] - cached.min_xz[0]).max(1.0);
    let span_z = (cached.max_xz[1] - cached.min_xz[1]).max(1.0);
    let to_px = |wx: f32, wz: f32| -> (i32, i32) {
        let u = ((wx - cached.min_xz[0]) / span_x).clamp(0.0, 1.0);
        let v = ((wz - cached.min_xz[1]) / span_z).clamp(0.0, 1.0);
        (
            (u * (OUT - 1) as f32).round() as i32,
            (v * (OUT - 1) as f32).round() as i32,
        )
    };
    for npc in &game.npcs {
        let p = viewer::to_bevy(npc.position);
        let (cx, cy) = to_px(p.x, p.z);
        draw_map_dot(&mut rgba, OUT, OUT, cx, cy, dot_r, [242, 204, 89, 255]);
    }
    for (id, _) in &game.foe_names {
        if let Some(u) = game.world.unit(*id)
            && u.alive()
        {
            let p = walk
                .foes
                .get(id)
                .map(|f| viewer::area_to_bevy(f.motion.feet))
                .unwrap_or_else(|| viewer::to_bevy(u.position));
            let (cx, cy) = to_px(p.x, p.z);
            draw_map_dot(&mut rgba, OUT, OUT, cx, cy, dot_r, [235, 72, 72, 255]);
        }
    }
    flash_hud::game::Image {
        width: OUT,
        height: OUT,
        rgba,
    }
}

/// The HUD minimap's picture (`img://rtt_minimap`): the page's map around
/// the player, `range` metres to each edge, north (-z) up, with area NPCs
/// (gold) and living foes (red). The HUD draws the player's arrow on top,
/// at the centre, from `setMinimapBounds` and `setPlayerPosition`. Off the
/// page, or with no page, the ground is the HUD's dark blue.
fn render_minimap(
    page: Option<&MapPageView<'_>>,
    game: &crate::Game,
    walk: &crate::Walk,
    player_feet: Vec3,
    range: f32,
) -> flash_hud::game::Image {
    const OFF_MAP: [u8; 4] = [10, 22, 36, 220];
    let size = MINIMAP_SIZE;
    let half = size as f32 * 0.5;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        let wz = player_feet.z + ((y as f32 + 0.5 - half) / half) * range;
        for x in 0..size {
            let wx = player_feet.x + ((x as f32 + 0.5 - half) / half) * range;
            let i = ((y * size + x) * 4) as usize;
            let colour = page.and_then(|p| {
                let u = (wx - p.min_xz[0]) / (p.max_xz[0] - p.min_xz[0]).max(1e-3);
                let v = (wz - p.min_xz[1]) / (p.max_xz[1] - p.min_xz[1]).max(1e-3);
                ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then(|| {
                    let w = p.image.width.max(1) as f32;
                    let h = p.image.height.max(1) as f32;
                    sample_bilinear(p.image, u * (w - 1.0), v * (h - 1.0))
                })
            });
            // The map's see-through parts (outside its rooms) show the
            // HUD's ground, as off the page does.
            let colour = match colour {
                Some(c) if c[3] > 8 => {
                    let a = u32::from(c[3]);
                    let mix = |m: u8, g: u8| ((u32::from(m) * a + u32::from(g) * (255 - a)) / 255) as u8;
                    [mix(c[0], OFF_MAP[0]), mix(c[1], OFF_MAP[1]), mix(c[2], OFF_MAP[2]), 240]
                }
                _ => OFF_MAP,
            };
            rgba[i..i + 4].copy_from_slice(&colour);
        }
    }
    let mut dot = |wx: f32, wz: f32, colour: [u8; 4]| {
        let cx = (half + ((wx - player_feet.x) / range) * half).round() as i32;
        let cy = (half + ((wz - player_feet.z) / range) * half).round() as i32;
        draw_map_dot(&mut rgba, size, size, cx, cy, 3, colour);
    };
    for npc in &game.npcs {
        let p = viewer::to_bevy(npc.position);
        dot(p.x, p.z, [242, 204, 89, 255]);
    }
    for (id, _) in &game.foe_names {
        if let Some(u) = game.world.unit(*id)
            && u.alive()
        {
            let p = walk
                .foes
                .get(id)
                .map(|f| viewer::area_to_bevy(f.motion.feet))
                .unwrap_or_else(|| viewer::to_bevy(u.position));
            dot(p.x, p.z, [235, 72, 72, 255]);
        }
    }
    flash_hud::game::Image {
        width: size,
        height: size,
        rgba,
    }
}

/// Render a clean top-down radar bitmap at `size` x `size` centered on the player,
/// marking nearby NPCs (gold), hostile units (red), and the player (cyan).
fn render_radar(
    game: &crate::Game,
    walk: &crate::Walk,
    player_feet: Vec3,
    size: u32,
) -> flash_hud::game::Image {
    let half = (size as f32) * 0.5;
    const RANGE_M: f32 = 45.0;
    let step = (size / 8).max(1);
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - half;
            let dy = y as f32 - half;
            let r2 = dx * dx + dy * dy;
            let idx = ((y * size + x) * 4) as usize;
            let grid = (x % step == 0 || y % step == 0) && r2 < half * half;
            if grid {
                rgba[idx] = 22;
                rgba[idx + 1] = 44;
                rgba[idx + 2] = 68;
                rgba[idx + 3] = 220;
            } else {
                rgba[idx] = 10;
                rgba[idx + 1] = 22;
                rgba[idx + 2] = 36;
                rgba[idx + 3] = 220;
            }
        }
    }
    let dot_r = ((size / 48) as i32).max(3);
    let mut dot = |wx: f32, wz: f32, radius: i32, color: [u8; 4]| {
        let cx = (half + ((wx - player_feet.x) / RANGE_M) * half).round() as i32;
        let cy = (half + ((wz - player_feet.z) / RANGE_M) * half).round() as i32;
        draw_map_dot(&mut rgba, size, size, cx, cy, radius, color);
    };
    for npc in &game.npcs {
        let p = viewer::to_bevy(npc.position);
        dot(p.x, p.z, dot_r, [242, 204, 89, 255]);
    }
    for (id, _) in &game.foe_names {
        if let Some(u) = game.world.unit(*id)
            && u.alive()
        {
            let p = walk
                .foes
                .get(id)
                .map(|f| viewer::area_to_bevy(f.motion.feet))
                .unwrap_or_else(|| viewer::to_bevy(u.position));
            dot(p.x, p.z, dot_r, [235, 72, 72, 255]);
        }
    }
    dot(player_feet.x, player_feet.z, dot_r + 1, [110, 225, 255, 255]);
    flash_hud::game::Image {
        width: size,
        height: size,
        rgba,
    }
}

/// Diff the main bar against `old`: only clear all slots when the bar shrinks
/// or starts fresh; otherwise send targeted per-slot updates (avoiding full
/// 72-slot wipes and icon re-lookups whenever `in_range` flips).
fn send_bar(thread: &HudThread, bar: &[Slot], old: &[Slot]) {
    let n = Value::Number;
    let full_reset = old.is_empty() || bar.len() < old.len();
    if full_reset {
        // Slot 0, or no type, empties every slot of every bar.
        thread.invoke("onChangedQuickSlot", vec![n(0.0), Value::Null]);
    }
    for (i, slot) in bar.iter().enumerate() {
        let prev = if full_reset { None } else { old.get(i) };
        if prev == Some(slot) {
            continue;
        }
        if prev.is_none_or(|p| p.id != slot.id || p.ability != slot.ability) {
            thread.set_ability(slot.id, slot.ability.clone());
        }
        thread.invoke(
            "onChangedQuickSlot",
            vec![
                n(i as f64 + 1.0),
                n(SLOT_ABILITY),
                n(f64::from(slot.id)), // abilityID
                n(if slot.in_range { 0.0 } else { 1.0 }), // rangeEnum: 0 in range, 1 out of range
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
            let outcome = match unit.cast_end_outcome {
                Some((ab, code)) if ab == c.ability => code,
                _ => CAST_STOPPED,
            };
            thread.set_cast_timer(id as u32, None);
            thread.invoke(
                "setCharacterCastState",
                vec![n(id), n(f64::from(c.ability)), n(outcome)],
            );
        }
        if let Some(c) = &unit.cast {
            let left_ms = (c.ends - clock.0).max(0) as u64;
            thread.set_cast_timer(
                id as u32,
                Some(flash_hud::game::Timer {
                    ends: std::time::Instant::now() + std::time::Duration::from_millis(left_ms),
                    duration: c.length as f64 / 1000.0,
                }),
            );
            thread.invoke(
                "setCharacterCast",
                vec![
                    n(id),
                    n(f64::from(c.ability)),
                    Value::String(c.name.clone()),
                    Value::String(c.icon.clone()),
                    n(c.length as f64 / 1000.0),
                    n(left_ms as f64 / 1000.0),
                    Value::Bool(c.channel),
                ],
            );
        }
    }
    if old.is_none_or(|o| o.effects != unit.effects) {
        send_effects(thread, id, &unit.effects, clock);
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

/// Populate the positive (buff) and negative (debuff) effect trays for `id`.
fn send_effects(thread: &HudThread, id: f64, effects: &[EffectSlot], clock: Clock) {
    let n = Value::Number;
    let is_player = (id - PLAYER_ID).abs() < 0.5;
    let pos_event = if is_player {
        "onChangedPlayerEffectPositiveSlot"
    } else {
        "onChangedTargetEffectPositiveSlot"
    };
    let neg_event = if is_player {
        "onChangedPlayerEffectNegativeSlot"
    } else {
        "onChangedTargetEffectNegativeSlot"
    };
    // Clear both trays first: slot 0 with type=null and ownerID at arg 3.
    thread.invoke(pos_event, vec![n(0.0), Value::Null, Value::Null, n(id)]);
    thread.invoke(neg_event, vec![n(0.0), Value::Null, Value::Null, n(id)]);
    let mut pos_slot = 0u32;
    let mut neg_slot = 0u32;
    for eff in effects {
        let remaining_ms = (eff.ends - clock.0).max(0) as u64;
        let duration_s = (eff.length.max(1) as f64) / 1000.0;
        let timer = flash_hud::game::Timer {
            ends: std::time::Instant::now() + std::time::Duration::from_millis(remaining_ms),
            duration: duration_s,
        };
        thread.set_effect(
            eff.id,
            Some(flash_hud::game::Effect {
                icon: eff.icon.clone(),
                name: eff.name.clone(),
                description: eff.description.clone(),
                timer,
            }),
        );
        let (event, slot_idx) = if eff.positive {
            let s = pos_slot;
            pos_slot += 1;
            (pos_event, s)
        } else {
            let s = neg_slot;
            neg_slot += 1;
            (neg_event, s)
        };
        let caster_id = if eff.caster_is_player { PLAYER_ID } else { id };
        thread.invoke(
            event,
            vec![
                n(f64::from(slot_idx)),
                n(SLOT_EFFECT),
                n(f64::from(eff.id)),
                n(duration_s),
                n(f64::from(eff.stacks.max(1))),
                Value::Bool(false),
                n(id),
                n(caster_id),
                Value::Bool(!eff.positive),
                Value::Bool(eff.positive),
                Value::Bool(false),
            ],
        );
    }
}

/// Project live actors onto the screen and feed SWTOR's `bwaui_nameplates.gfx`
/// movie on `HudThread`.
fn sync_nameplates(
    overlay: Res<Overlay>,
    game: Res<crate::Game>,
    creating: Option<Res<crate::creator::CreatorScreen>>,
    main_menu: Option<Res<crate::main_menu::MainMenuState>>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    if !overlay.shown {
        return;
    }
    let suppressed = creating.is_some()
        || main_menu.is_some_and(|m| m.open)
        || overlay.last_dialog_active;
    if suppressed {
        overlay.thread.set_nameplates(Vec::new());
        return;
    }
    let Ok((camera, cam_gt)) = cameras.single() else {
        return;
    };
    let (sx, sy) = windows
        .single()
        .map(|w| {
            (
                overlay.size.0 as f32 / w.width().max(1.0),
                overlay.size.1 as f32 / w.height().max(1.0),
            )
        })
        .unwrap_or((1.0, 1.0));
    let cam_pos = cam_gt.translation();
    let selected_id = game.world.unit(crate::PLAYER).and_then(|me| me.target);
    let max_dist = overlay.thread.nameplate_max_distance();
    let mut entries = Vec::new();
    for u in &game.world.units {
        if u.id == crate::PLAYER || !u.alive() {
            continue;
        }
        let head = crate::to_bevy(u.position) + Vec3::Y * 2.15;
        let distance = cam_pos.distance(head);
        if distance > max_dist {
            continue;
        }
        let Ok(viewport_pos) = camera.world_to_viewport(cam_gt, head) else {
            continue;
        };
        let health_ratio = if u.max_hp > 0 {
            (u.hp as f32 / u.max_hp as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        entries.push(flash_hud::nameplates::NameplateEntry {
            id: u.id.0 as u64,
            name: crate::unit_name(u, &game.foe_names),
            title: String::new(),
            health_ratio,
            screen_x: viewport_pos.x * sx,
            screen_y: viewport_pos.y * sy,
            distance,
            hostile: u.hostile,
            selected: Some(u.id) == selected_id,
            visible: true,
        });
    }
    overlay.thread.set_nameplates(entries);
}

/// Copy the newest drawn frame into the overlay image.
fn show(
    mut overlay: ResMut<Overlay>,
    mut images: ResMut<Assets<Image>>,
    gpu_bridge: Res<SharedHudGpuBridge>,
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
    let using_shared_gpu = gpu_bridge.0.lock().is_ok_and(|g| g.active);
    if using_shared_gpu {
        if let Some(frame) = overlay.thread.take_gpu_frame() {
            let (w, h) = (frame.width, frame.height);
            overlay.frame_dock = frame.dock.clone();
            overlay.frame_size = (w, h);
            let handle = overlay.image.clone();
            let fits = images
                .get(&handle)
                .is_some_and(|i| i.width() == w && i.height() == h);
            if !fits {
                let _ = images.insert(&handle, blank(w, h));
            }
            if let Ok(mut guard) = gpu_bridge.0.lock() {
                guard.pending_frame = Some(frame);
            }
            if !overlay.shown {
                overlay.shown = true;
                info!("SWTOR HUD is drawing ({w} by {h}, shared GPU)");
            }
        }
        if let Some(np_frame) = overlay.thread.take_nameplates_gpu_frame() {
            let (w, h) = (np_frame.width, np_frame.height);
            let handle = overlay.nameplates_image.clone();
            let fits = images
                .get(&handle)
                .is_some_and(|i| i.width() == w && i.height() == h);
            if !fits {
                let _ = images.insert(&handle, blank(w, h));
            }
            if let Ok(mut guard) = gpu_bridge.0.lock() {
                guard.pending_nameplates_frame = Some(np_frame);
            }
            overlay.nameplates_shown = true;
        }
        return;
    }
    if let Some(np_frame) = overlay.thread.take_nameplates_frame() {
        let handle = overlay.nameplates_image.clone();
        let mut image = blank(np_frame.width, np_frame.height);
        image.data = Some(np_frame.rgba);
        let _ = images.insert(&handle, image);
        overlay.nameplates_shown = true;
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
    }
}

/// While the SWTOR HUD draws, the viewer's own combat panels stay hidden.
fn hide_own_combat_panels(overlay: Res<Overlay>, mut parts: Query<(&hud::Part, &mut Visibility)>) {
    if !overlay.shown {
        return;
    }
    for (part, mut v) in &mut parts {
        if part.0 == hud::Kind::Combat && *v != Visibility::Hidden {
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
    gpu_bridge: Res<SharedHudGpuBridge>,
) {
    if overlay.shown && !state.applied_once {
        state.applied_once = true;
        overlay.thread.set_menubar(state.config.clone());
    }
    let dock = if gpu_bridge.0.lock().is_ok_and(|g| g.active) {
        overlay.frame_dock.clone()
    } else {
        overlay.thread.prefs_dock()
    };
    let hud_size = if gpu_bridge.0.lock().is_ok_and(|g| g.active) {
        overlay.frame_size
    } else {
        overlay.size
    };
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
        hud_size,
    );
    if state.dirty {
        state.dirty = false;
        overlay.thread.set_menubar(state.config.clone());
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn issue_dock(
    overlay: Res<Overlay>,
    windows: Query<&Window, With<PrimaryWindow>>,
    btn_q: Query<
        (
            &Interaction,
            &mut Node,
            &mut Visibility,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        With<menubar_ui::IssueReportBtn>,
    >,
    label_q: Query<&mut TextFont, With<menubar_ui::IssueReportLabel>>,
    pressed_q: Query<&Interaction, (With<menubar_ui::IssueReportBtn>, Changed<Interaction>)>,
    ui_scale: Res<UiScale>,
    font: Option<Res<GameUiFont>>,
    gpu_bridge: Res<SharedHudGpuBridge>,
) {
    let using_shared_gpu = gpu_bridge.0.lock().is_ok_and(|g| g.active);
    let dock = if using_shared_gpu {
        overlay.frame_dock.clone()
    } else {
        overlay.thread.prefs_dock()
    };
    let hud_size = if using_shared_gpu {
        overlay.frame_size
    } else {
        overlay.size
    };
    let active = overlay.shown && dock.open && dock.testing_page_active;
    menubar_ui::update_issue_dock(
        windows,
        btn_q,
        label_q,
        pressed_q,
        ui_scale.0,
        font,
        dock.rect,
        active,
        hud_size,
    );
}

/// While the character creator, area picker, or loading screen is open, the
/// SWTOR HUD stays hidden so it never draws over menus or loading art.
#[allow(clippy::too_many_arguments)]
fn step_aside(
    overlay: Res<Overlay>,
    game: Res<crate::Game>,
    creating: Option<Res<crate::creator::CreatorScreen>>,
    picker: Option<Res<viewer::chooser::Picker>>,
    picking: Option<Res<crate::Picking>>,
    main_menu: Option<Res<crate::main_menu::MainMenuState>>,
    loading: Query<(), With<crate::LoadingScreen>>,
    mut node: Query<&mut Visibility, (With<OverlayNode>, Without<NameplateOverlayNode>)>,
    mut np_node: Query<&mut Visibility, (With<NameplateOverlayNode>, Without<OverlayNode>)>,
) {
    if !overlay.shown {
        return;
    }
    let want = if !game.flash_prefs_open
        && (creating.is_some()
            || picker.is_some()
            || picking.is_some()
            || main_menu.is_some_and(|m| m.open && !m.in_prefs)
            || !loading.is_empty())
    {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };
    for mut v in &mut node {
        if *v != want {
            *v = want;
        }
    }
    let np_want = if want == Visibility::Hidden
        || !overlay.nameplates_shown
        || overlay.last_dialog_active
    {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };
    for mut v in &mut np_node {
        if *v != np_want {
            *v = np_want;
        }
    }
}

#[cfg(test)]
mod live_trace_tests {
    use super::*;

    #[test]
    fn trace_live_ui_flows_end_to_end() {
        let Some(root) = tor_vfs::Install::find() else {
            eprintln!("skipping live trace: no SWTOR install found");
            return;
        };
        let install = tor_vfs::Install::open(&root).expect("open SWTOR install");
        let game = flash_hud::game::GameData::new(install);

        // 1. Trace 5 real abilities from the live SWTOR .tor archives.
        let catalog_install = tor_vfs::Install::open(&root).expect("open SWTOR install");
        let catalog = swtor_world::catalog::PrototypeCatalog::with_abilities(&catalog_install);
        let raw_abilities = catalog.records_starting_with(&catalog_install, "abl.jedi_knight.");
        let sample_abilities: Vec<_> = raw_abilities
            .iter()
            .filter_map(|(_id, name, fields)| {
                let ab = swtor_world::abilities::Ability::from_record(name, fields);
                let icon = ab
                    .numbers
                    .animation
                    .as_deref()
                    .filter(|s| !s.is_empty())?
                    .to_string();
                Some((name.clone(), ab, icon))
            })
            .take(5)
            .collect();
        assert_eq!(
            sample_abilities.len(),
            5,
            "expected at least 5 real Jedi Knight abilities with icons in live .tor archives"
        );
        eprintln!("=== TRACE 1: 5 LIVE ABILITIES FROM .TOR ARCHIVES ===");
        for (i, (fqn, ab, icon)) in sample_abilities.iter().enumerate() {
            let ab_id = (i as u32) + 1;
            let icon_url = format!("img://gfx/icons/{icon}.dds:62,62");
            let img = game
                .image(&icon_url)
                .unwrap_or_else(|| panic!("ability {fqn} icon {icon_url} failed to decode from .tor"));
            assert!(
                img.rgba.chunks_exact(4).any(|p| p[3] > 0),
                "ability {fqn} icon {icon_url} had all-zero alpha"
            );
            let cd_s = ab.cooldown_ms().unwrap_or(0) as f64 / 1000.0;
            let range_m = ab.numbers.max_range_metres.unwrap_or(0.0) as f64;
            let range_ui = range_m / 10.0; // IconButtonIdAbility multiplies getsAbilityRangeMax by 10
            game.set_ability(
                ab_id,
                flash_hud::game::Ability {
                    icon: icon.clone(),
                    name: fqn.clone(),
                    description: String::new(),
                    level: 1,
                    damage_type: "Energy".into(),
                    gcd: 1.5,
                    cooldown: cd_s,
                    cooldown_charge: 0.0,
                    range_min: 0.0,
                    range_max: range_ui,
                    energy_cost: 0.0,
                    force_cost: ab.cost().map_or(0.0, |(_, c)| f64::from(c)),
                    action_point_cost: 0.0,
                    is_passive: false,
                    cast_time: ab.numbers.casting_seconds.unwrap_or(0.0) as f64,
                    channel_time: ab.numbers.channeling_seconds.unwrap_or(0.0) as f64,
                    is_modal: false,
                    is_auto_cast: false,
                    on_equip: String::new(),
                    has_effect_proc_visuals: false,
                },
            );
            let id_arg = [Value::Number(f64::from(ab_id))];
            let q_name = flash_hud::ext::dispatch_query(&game, "getsAbilityName", &id_arg);
            let q_icon = flash_hud::ext::dispatch_query(&game, "getsAbilityIcon", &id_arg);
            let q_range = flash_hud::ext::dispatch_query(&game, "getsAbilityRangeMax", &id_arg);
            let q_cd = flash_hud::ext::dispatch_query(&game, "getsAbilityCooldownDuration", &id_arg);
            assert_eq!(q_name, Some(Value::String(fqn.clone())));
            assert_eq!(q_icon, Some(Value::String(icon.clone())));
            eprintln!(
                "  [{ab_id}] {fqn} | icon={icon} ({}x{}) | authored_range={range_m:.1}m -> getsAbilityRangeMax={q_range:?} | cd={q_cd:?}s",
                img.width,
                img.height,
            );
        }

        // 2. Trace 6 real inventory items from PrototypeCatalog + .tor icons.
        let mut inv = inventory_ui::PlayerInventory::default();
        inv.ensure_seeded("Jedi Consular", 1, Some(&catalog_install), Some(&catalog));
        eprintln!("=== TRACE 2: 6 LIVE INVENTORY ITEMS FROM .TOR ARCHIVES ===");
        for slot in 1..=6u32 {
            let item = inv.find_bag(slot).expect("seeded test item in bag");
            let icon_url = format!("img://gfx/icons/{}.dds:62,62", item.icon);
            let img = game
                .image(&icon_url)
                .unwrap_or_else(|| panic!("item {} icon {} failed to decode", item.name, icon_url));
            assert!(img.rgba.chunks_exact(4).any(|p| p[3] > 0));
            let dragger = inventory_ui::PlayerInventory::dragger_args_for_item(item);
            assert_eq!(dragger.len(), 9);
            eprintln!(
                "  bag[{slot}] id={} {} | icon={} ({}x{}) | slot={:?} | dragger_args={}",
                item.id,
                item.name,
                item.icon,
                img.width,
                img.height,
                item.equip_slot,
                dragger.len(),
            );
        }

        // 3. Trace SWTORVirtualRoom floating-point img:// URL & camera math.
        let vr_url = "img://rtt_csheet_pc:473.95,558.05";
        let parsed = flash_hud::game::resolve_image_address(vr_url).expect("parse float rtt url");
        assert_eq!(parsed.target_size, (474, 558));
        game.set_dynamic_image(
            "img://rtt_csheet_pc",
            flash_hud::game::Image {
                width: 474,
                height: 558,
                rgba: vec![255; 474 * 558 * 4],
            },
        );
        let vr_img = game.image(vr_url).expect("fetch rtt_csheet_pc");
        assert_eq!((vr_img.width, vr_img.height), (474, 558));
        let mut vr = crate::portrait::VirtualRoomState::default();
        vr.activate("rtt_csheet_pc", Some((474, 558)));
        vr.rotate(0.3);
        vr.scroll_zoom(1.0);
        assert!(vr.active);
        assert!((vr.yaw - 0.3).abs() < 1e-5);
        assert!((vr.zoom - 2.75).abs() < 1e-5);
        eprintln!(
            "=== TRACE 3: VIRTUAL ROOM === url={} -> {}x{}, yaw={:.2}rad, zoom={:.2}m",
            vr_url, vr_img.width, vr_img.height, vr.yaw, vr.zoom
        );

        // 4. Trace live loc:* string tables and Character Sheet Story Era deeplink.
        let loc_details = game
            .translate("loc:2289:charactersheet")
            .expect("translate loc:2289:charactersheet");
        let loc_title = game
            .translate("loc:2290:CharacterSheet")
            .expect("translate mixed-case loc:2290:CharacterSheet");
        let loc_upper = game
            .translate("loc:2289:charactersheet:u")
            .expect("translate uppercase");
        let loc_lower = game
            .translate("loc:2289:charactersheet:l")
            .expect("translate lowercase");
        assert!(!loc_details.contains("loc:"));
        assert!(!loc_title.contains("loc:"));
        assert_eq!(loc_upper, loc_details.to_uppercase());
        assert_eq!(loc_lower, loc_details.to_lowercase());
        let era = flash_hud::ext::dispatch_query(&game, "getsActiveEraDetails", &[]);
        let Some(Value::List(era_items)) = era else {
            panic!("expected 12-element getsActiveEraDetails list");
        };
        assert_eq!(era_items.len(), 12);
        eprintln!(
            "=== TRACE 4: LIVE LOC & ERA === 2289={loc_details:?} 2290={loc_title:?} era_len={}",
            era_items.len()
        );

        // 5. Trace live GUIProfiles discovery and XML parsing.
        let profiles = game.default_profiles();
        assert!(!profiles.is_empty(), "expected default GUI profiles in .tor");
        let default_opts = game.profile("default");
        assert!(
            !default_opts.is_empty(),
            "expected parsed options in default GUI profile"
        );
        eprintln!(
            "=== TRACE 5: GUI PROFILES === {} default profiles, default.xml has {} options",
            profiles.len(),
            default_opts.len()
        );

        // 6. Trace live swtor_fonts.gfx DefineFont3 -> TTF extraction.
        let font_install = tor_vfs::Install::open(&root).expect("open SWTOR install");
        let (ttf_bytes, _swf) =
            flash_hud::load_game_ttf_and_swf(&font_install, "SWTOREuro", false, false)
                .expect("extract SWTOREuro TTF from live swtor_fonts.gfx");
        assert!(ttf_bytes.len() > 10_000, "expected valid SWTOREuro TTF bytes");
        eprintln!(
            "=== TRACE 6: LIVE FONT === SWTOREuro extracted {} bytes",
            ttf_bytes.len()
        );
    }
}
