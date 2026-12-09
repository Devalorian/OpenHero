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

mod bevy_char_sheet;
mod commands;
mod death_window;
mod docks;
mod flytext_ui;
pub(crate) mod input;
mod inventory_ui;
#[cfg(test)]
mod live_trace_tests;
mod maps;
mod menubar_ui;
mod panel_data;
mod panels_sync;
mod portraits;
mod render;
mod sync;

use bevy::prelude::*;
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::{Render, RenderApp, RenderSystems};
use flash_hud::HudThread;

use maps::AreaMapCache;
pub(crate) use maps::{redraw_maps, show_taxi_map};
pub(crate) use render::change_root;
use render::{
    FontLibrarySwf, GameUiFont, SharedHudGpuBridge, SharedRenderGpu, apply_game_ui_font,
    force_cpu_readback,
};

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
    /// Whether this ability is currently held in the ability queue.
    pub is_queued: bool,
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
pub(super) struct SavedProfiles(pub(super) Vec<flash_hud::game::SavedProfile>);

#[derive(Resource)]
pub(crate) struct Overlay {
    pub(crate) thread: HudThread,
    pub(super) image: Handle<Image>,
    pub(super) nameplates_image: Handle<Image>,
    pub(crate) size: (u32, u32),
    /// Debounced pending window resize `(new_size, last_changed_at)`.
    pub(super) pending_resize: Option<((u32, u32), std::time::Instant)>,
    pub(super) sent: Feed,
    pub(crate) shown: bool,
    pub(super) nameplates_shown: bool,
    pub(super) reported: bool,
    /// When the HUD's cost was last written to the log.
    pub(super) logged: Option<std::time::Instant>,
    /// The cursor's last position sent to the HUD, in HUD pixels.
    pub(crate) cursor: Option<(f64, f64)>,
    /// A mouse button went down on the HUD and is still held, so the HUD
    /// keeps the mouse until it comes up, as when dragging.
    pub(super) held: bool,
    /// Whether SWTOR's `PreferencesWindow` is currently open (toggled by F10).
    pub(crate) prefs_open: bool,
    /// Last `PrefsDockState::open` observed from `HudThread`.
    pub(super) dock_open: bool,
    /// Dock state and HUD dimensions locked to the exact frame being presented
    /// on screen, so docked Bevy panels never lag or drift behind Flash windows.
    pub(super) frame_dock: flash_hud::PrefsDockState,
    pub(super) frame_size: (u32, u32),
    /// Whether the optional native Bevy Character Sheet replacement is enabled.
    pub(crate) bevy_char_sheet_enabled: bool,
    /// Last OpenHero options snapshot pushed to `HudThread`.
    pub(super) last_options: Option<flash_hud::OpenHeroOptions>,
    /// Zero-alloc fingerprint of `build_options` inputs.
    pub(super) last_options_hash: Option<u64>,
    /// Last conversation state pushed to `HudThread`.
    pub(super) last_dialog: flash_hud::dialog::DialogState,
    /// Whether the last synced dialog state had an active conversation.
    pub(super) last_dialog_active: bool,
    /// Last quickbar hotkey hashes sent to `Quickslot1`..`Quickslot24`.
    pub(super) last_hotkeys: [String; 24],
    /// Whether `last_hotkeys` still needs an initial sync.
    pub(super) hotkeys_dirty: bool,
    /// Zero-alloc fingerprint of active missions / untracked set / quest index.
    pub(super) last_missions_hash: Option<u64>,
    /// Zero-alloc scalar key for `CharacterSheetInfo` formatting.
    pub(super) last_char_sheet_key: Option<(u32, String, String, i64, i64, i64, i64, i64, i64)>,
    /// Active icon drag state `(source_id, source_target_enum)` for quickslot swaps.
    pub(super) drag_source: Option<(u32, u32)>,
    /// Quests the user explicitly untracked via `cmdTrackQuest`.
    pub(super) untracked_quests: std::collections::HashSet<u32>,
    /// Accumulated player XP from defeated enemies.
    pub(super) player_xp: u32,
    /// Player level derived from accumulated XP.
    pub(super) player_level: u32,
    /// Last active missions pushed to `MissionTracker` / `LogWindow`.
    pub(super) last_missions: Vec<flash_hud::panels::MissionEntry>,
    /// What the mission log has shown of each reward item, read once.
    pub(super) reward_looks: panels_sync::RewardLooks,
    /// Last area metadata pushed to `HudWorldMap`.
    pub(crate) last_map_info: flash_hud::panels::MapInfo,
    /// Last integer player `(x, y)` sent to `setPlayerPosition`.
    pub(super) last_pos: Option<(i32, i32)>,
    /// Last CharacterSheet summary tooltips pushed.
    pub(super) last_char_sheet: flash_hud::panels::CharacterSheetInfo,
    /// Window open flags for keyboard and menubar toggles.
    pub(super) char_sheet_open: bool,
    pub(super) inventory_open: bool,
    pub(super) mission_log_open: bool,
    /// SWTOR's revive window, shown while the player is defeated.
    pub(super) death_window_open: bool,
    /// SWTOR's game options (the Escape menu: Quit Game, Logout, ...).
    pub(super) game_options_open: bool,
    pub(super) abilities_open: bool,
    pub(super) map_open: bool,
    pub(super) layout_editor_open: bool,
    pub(super) ship_open: bool,
    pub(super) crew_skills_open: bool,
    pub(crate) inventory_init_sent: bool,
    /// Cached real SWTOR area map texture + world-space bounds for the active area.
    pub(super) area_map: Option<AreaMapCache>,
    /// Background loader channel for the active area's SWTOR map `.dds`.
    pub(super) area_map_rx:
        Option<std::sync::Mutex<std::sync::mpsc::Receiver<Option<AreaMapCache>>>>,
    /// The map page the player is on (an index into the cache's pages).
    pub(super) map_page: Option<usize>,
    /// The minimap zoom the HUD last asked for (`cmdSetMiniMapZoom`).
    pub(super) minimap_zoom: f32,
    /// What the minimap was last drawn for: feet, facing, page and zoom.
    pub(super) last_minimap: Option<(Vec3, f32, Option<usize>, f32)>,
    /// Scheduled panel-data replay timestamps after a lazy panel SWF opens.
    pub(super) panel_sync_due: Option<std::time::Instant>,
    pub(super) panel_sync_follow_up: Option<std::time::Instant>,
    /// Last Codex area pushed to `GameData`.
    pub(super) last_codex_area: Option<String>,
    /// Last loadout index whose disciplines were pushed to `GameData`.
    pub(super) last_discipline_loadout: Option<usize>,
    /// Parsed `mapnotes.not` POIs for the active area.
    pub(super) area_map_notes: Vec<fmt_swtor::mapnotes::MapNote>,
    /// Quantized hash of last pushed map markers so stationary units do not spam Ruffle.
    pub(super) last_map_notes_hash: u64,
    /// While set and in the future, `pointer()` skips forwarding the OS cursor
    /// so control-socket `ui_click`/`ui_hover`/`ui_drag` events are not overwritten.
    pub(crate) synthetic_mouse_until: Option<std::time::Instant>,
}

impl Overlay {
    /// The id of the map page the player is on (`minimap::Page::id`), and
    /// whether it is a page inside another (an interior), once the area's
    /// maps are read.
    pub(crate) fn map_page_id(&self) -> Option<(u64, bool)> {
        let maps = &self.area_map.as_ref()?.maps;
        let page = maps.pages.get(self.map_page?)?;
        Some((page.id(), page.has_parent))
    }

    pub(crate) fn clear_missions_cache(&mut self) {
        self.untracked_quests.clear();
        self.last_missions_hash = None;
        self.last_missions.clear();
        self.thread.set_missions(PLAYER_ID, Vec::new());
    }
}

impl Overlay {
    pub(crate) fn schedule_panel_sync(&mut self) {
        let now = std::time::Instant::now();
        self.panel_sync_due = Some(now + std::time::Duration::from_millis(80));
        self.panel_sync_follow_up = Some(now + std::time::Duration::from_millis(350));
    }
}

pub struct FlashHudPlugin;

impl Plugin for FlashHudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameUiFont>()
            .init_resource::<render::GameUiFontBold>()
            .init_resource::<FontLibrarySwf>()
            .init_resource::<SharedRenderGpu>()
            .init_resource::<SharedHudGpuBridge>()
            .init_resource::<flytext_ui::FlytextState>()
            .add_systems(
                Startup,
                (
                    render::load_game_ui_font,
                    flytext_ui::setup_flytext.after(render::load_game_ui_font),
                ),
            )
            .add_systems(Update, flytext_ui::update_flytext.in_set(FlashSet))
            .add_systems(PostUpdate, apply_game_ui_font);
        if render::flash_hud_disabled() {
            return;
        }
        app.init_resource::<Feed>()
            .init_resource::<inventory_ui::PlayerInventory>()
            .init_resource::<menubar_ui::MenubarState>()
            .init_resource::<bevy_char_sheet::BevyCharSheetState>()
            .init_resource::<portraits::PortraitState>()
            .add_systems(
                Startup,
                (
                    render::start.after(render::load_game_ui_font),
                    portraits::setup_portraits,
                ),
            )
            // Escape acts in the frame it is pressed, before the movie can
            // report closing a window of its own on the same key.
            .add_systems(
                Update,
                input::escape
                    .after(crate::read_input)
                    .run_if(resource_exists::<Overlay>),
            )
            .add_systems(
                PreUpdate,
                (input::pointer, input::forward_keyboard)
                    .after(bevy::input::InputSystems)
                    .run_if(resource_exists::<Overlay>),
            )
            .add_systems(
                Update,
                (
                    render::resize,
                    sync::send,
                    panels_sync::sync_panels,
                    death_window::sync,
                    portraits::update_portraits,
                    render::show,
                    docks::menubar_dock,
                    docks::issue_dock,
                    bevy_char_sheet::update_dock,
                    docks::hide_own_combat_panels,
                    docks::step_aside,
                )
                    .chain()
                    .in_set(FlashSet),
            )
            // Nameplates are placed with this frame's camera, once its
            // transforms are final, and shown in the same frame.
            .add_systems(
                PostUpdate,
                (sync::sync_nameplates, render::show_nameplates)
                    .chain()
                    .after(bevy::transform::TransformSystems::Propagate)
                    .run_if(resource_exists::<Overlay>),
            );
    }

    fn finish(&self, app: &mut App) {
        if render::flash_hud_disabled() || force_cpu_readback() {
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
        render_app.insert_resource(bridge).add_systems(
            Render,
            render::swap_hud_gpu_texture.in_set(RenderSystems::Prepare),
        );
        app.world_mut().resource_mut::<render::SharedRenderGpu>().0 = Some(shared_gpu);
    }
}
