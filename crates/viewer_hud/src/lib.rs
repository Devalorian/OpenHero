//! The HUD for the OpenHero program: one model built from the game each
//! frame, and the Bevy UI that draws it.
//!
//! Formatting and the model live here so they can be tested without a
//! window, as `options` and `talk` are. The viewer builds a [`Model`] from
//! its `Game` and calls [`apply`]; [`spawn`] creates the panels once.
//!
//! The HUD shows only what the game already knows: the sim's health,
//! resource, cooldowns and refusals, the rotation's suggestion, the buffs
//! and the enemies' casts. It never changes a rule.
//!
//! [`HudPlugin`] puts the UI scaling and the conversation-choice clicks in
//! the HUD stage, in [`HudSet`], before the program's own HUD system.
//!
//! The program still builds the [`Model`] from its game state, because that
//! gathers abilities, threats and names from many parts of the program.
//! This crate also scales the UI to the window and turns mouse clicks on
//! the conversation choices into a picked reply.

use bevy::asset::RenderAssetUsages;
use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::image::Image;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::{Overflow, RelativeCursorPosition, UiScale};
use bevy::window::PrimaryWindow;
use viewer::options::{ROWS, SubtitleStyle};

pub mod uiart;

/// Twelve bar abilities and the basic attack.
pub const SLOTS: usize = 13;

/// Room for options' header, rows and note.
pub const MENU_ROWS: usize = ROWS.len() + 4;

/// The rows the options window shows at once. The list is paged rather than
/// scrolled, so every row can be reached on any screen: at the HUD's scale a
/// 4K screen shows a little over two thirds of the window's rows, and the
/// header keeps its place above the page.
pub const MENU_PAGE: usize = 16;

/// SWTOR's wheel has three wedges. OpenHero mirrors another three on the far
/// side, Mass Effect style, for conversations with more replies.
pub const WHEEL_SIDE: usize = 3;
pub const WHEEL_CHOICES: usize = WHEEL_SIDE * 2;
/// The wheel's on-screen box and the hub's place in it.
pub const WHEEL_BOX: [f32; 2] = [620.0, 148.0];
pub const WHEEL_HUB: [f32; 2] = [310.0, 74.0];

/// The reply under a point from the wheel's hub: one of the six bearings,
/// if the point is far enough out and close enough to one.
pub fn wheel_reply(offset: [f32; 2], count: usize) -> Option<usize> {
    // Right top-to-bottom, then left top-to-bottom (the label order).
    const BEARINGS: [f32; WHEEL_CHOICES] = [45.0, 90.0, 135.0, 315.0, 270.0, 225.0];
    if (offset[0] * offset[0] + offset[1] * offset[1]).sqrt() < 24.0 {
        return None;
    }
    let bearing = offset[0].atan2(-offset[1]).to_degrees().rem_euclid(360.0);
    (0..count.min(WHEEL_CHOICES))
        .map(|i| (i, (bearing - BEARINGS[i] + 180.0).rem_euclid(360.0) - 180.0))
        .filter(|(_, apart)| apart.abs() <= 40.0)
        .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .map(|(i, _)| i)
}

/// The HUD is laid out for 1280×720. Scale it with the window, within
/// limits, so panels keep their proportions on a Steam Deck or a 4K screen.
pub fn hud_scale(width: f32, height: f32) -> f32 {
    (width / 1280.0).min(height / 720.0).clamp(0.5, 4.0)
}

/// The screen the GUI profile places its elements on, and the screen the HUD
/// lays itself out on. Both are 16:9, so an offset or a size the profile gives
/// is two thirds of its number in the layout, and the HUD's own scaling takes
/// it the rest of the way to the window.
pub const PROFILE_SCREEN: (f32, f32) = (1920.0, 1080.0);
pub const LAYOUT_SCREEN: (f32, f32) = (1280.0, 720.0);

/// A length in the profile's pixels, in the HUD's own layout pixels.
pub fn profile_scale() -> f32 {
    LAYOUT_SCREEN.0 / PROFILE_SCREEN.0
}

/// Where an element the profile places sits in the HUD's layout: its left edge
/// and the gap under its bottom edge, in layout pixels. The element is centred
/// on the anchor's x and stands on the anchor's y, so anchor 8 at -245, -41
/// puts a 342 wide frame half of that to the left of the screen's middle, with
/// its bottom edge 41 profile pixels above the bottom of the screen.
pub fn placed(element: &swtor_world::ui::Element, width: f32) -> (f32, f32) {
    let (x, y) = element.place(PROFILE_SCREEN);
    let scale = profile_scale();
    (x * scale - width / 2.0, (PROFILE_SCREEN.1 - y) * scale)
}

/// What a slot is doing, in the order the HUD colours it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    Ready,
    /// The global cooldown or a cast is running.
    Gcd,
    /// The player's own cooldown or an interrupt's lockout.
    Cooling,
    /// Not enough resource.
    Unaffordable,
    /// The target is out of the ability's reach.
    OutOfRange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// What the keyboard profile binds it to, short.
    pub key: String,
    pub name: String,
    /// The ability's cost in the resource's own units (0: free).
    pub cost: i64,
    /// (left, total) in milliseconds.
    pub cooldown: Option<(u64, u64)>,
    pub state: SlotState,
    /// The one-button rotation's next ability.
    pub suggested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastKind {
    Player,
    Gcd,
    /// An enemy cast an interrupt stops (purple).
    Interruptible,
    /// An enemy cast only moving avoids (orange).
    Unavoidable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cast {
    pub name: String,
    /// 0 to 100.
    pub percent: u32,
    pub left: String,
    pub kind: CastKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    /// The level the enemy fights at, from its own record.
    pub level: Option<u8>,
    /// 0 to 100.
    pub hp_percent: u32,
    pub hp_text: String,
    pub locked: bool,
    pub distance: String,
    pub cast: Option<Cast>,
    /// Debuffs on it, one short line.
    pub debuffs: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Talk {
    pub speaker: String,
    pub line: String,
    /// What the wheel offers, one paraphrase per wedge (not numbered).
    pub choices: Vec<String>,
    /// The focused reply, picked with Enter/Space, a click or the pad.
    pub selected: usize,
    /// The keys that move the conversation on.
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Menu {
    pub rows: Vec<String>,
}

/// The area picker's panel: a title, one marked line per visible area, and
/// the keys under them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickList {
    pub title: String,
    pub rows: Vec<String>,
    pub hint: String,
}

/// The player's defeat, while it lasts: a title, what happens next and the
/// keys that take the way back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defeat {
    pub title: String,
    pub line: String,
    pub hint: String,
}

/// The character creator's panel: a title, one marked line per row, a note
/// about the last change and the keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatorPanel {
    pub title: String,
    pub rows: Vec<String>,
    pub note: String,
    pub hint: String,
}

/// How many rows the creator's panel has room for.
pub const CREATOR_ROWS: usize = swtor_world::creator::ROWS.len();

/// Everything the HUD draws for one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub hp_percent: u32,
    pub hp_text: String,
    pub resource_percent: u32,
    pub resource_text: String,
    pub player_buffs: String,
    /// The player's face, rendered by the program. The disc stays rounded and
    /// empty until the program has drawn one.
    pub player_portrait: Option<Handle<Image>>,
    /// The target's face, likewise.
    pub target_portrait: Option<Handle<Image>>,
    pub target: Option<Target>,
    pub cast: Option<Cast>,
    pub state: String,
    pub slots: Vec<Slot>,
    pub threats: Vec<String>,
    pub log: Vec<String>,
    pub status: Vec<String>,
    pub help: String,
    /// A close-range interaction prompt, when one is available.
    pub interact: Option<String>,
    pub talk: Option<Talk>,
    /// Cutscene fade-to-black opacity (0.0 transparent to 1.0 solid black).
    pub fade_alpha: f32,
    pub subtitle: SubtitleStyle,
    pub menu: Option<Menu>,
    /// The area list, while the viewer waits for a map to be chosen.
    pub picker: Option<PickList>,
    /// The character creator, while it is open.
    pub creator: Option<CreatorPanel>,
    /// The player's defeat, while the way back is still closed.
    pub defeat: Option<Defeat>,
    /// True when the Scaleform Flash HUD is drawing the combat panels,
    /// so `viewer_hud` keeps `Kind::Combat` hidden without ping-ponging.
    pub hide_combat: bool,
}

/// A panel or a piece inside one, so one query can update everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Combat,
    CutsceneFade,
    /// The defeat panel, over whichever HUD is drawing.
    Defeat,
    DefeatTitle,
    DefeatLine,
    DefeatHint,
    Talk,
    Menu,
    Picker,
    PickerTitle,
    PickerRow(usize),
    PickerHint,
    /// The character creator's panel, down the left side so the character
    /// stays in view.
    Creator,
    CreatorTitle,
    CreatorRow(usize),
    CreatorNote,
    CreatorHint,
    PlayerHpFill,
    PlayerHpText,
    PlayerResFill,
    PlayerResText,
    PlayerBuffs,
    /// The player's face, rendered by the program into the disc.
    PlayerPortrait,
    /// The target's face, likewise.
    TargetPortrait,
    TargetPanel,
    TargetName,
    TargetHpFill,
    TargetHpText,
    TargetCastPanel,
    TargetCastFill,
    TargetCastText,
    TargetDebuffs,
    CastPanel,
    CastFill,
    CastText,
    Slot(usize),
    /// The game's own frame behind one ability slot, tinted by its state.
    SlotArt(usize),
    SlotKey(usize),
    SlotName(usize),
    SlotCool(usize),
    SlotCost(usize),
    ThreatPanel,
    ThreatText,
    LogPanel,
    LogText,
    StatusText,
    HelpPanel,
    HelpText,
    InteractPrompt,
    TalkSpeaker,
    TalkLine,
    TalkWheel,
    TalkSubtitle,
    TalkWheelArt,
    TalkWheelArtSix,
    TalkFallback,
    TalkOption(usize),
    TalkNumber(usize),
    TalkOptions,
    TalkHint,
    MenuRow(usize),
    /// The game's cell behind a settings row.
    MenuRowPlate(usize),
    /// The game's button plate, drawn behind the row the cursor is on.
    MenuRowButton(usize),
    /// The tab's point at the left of the cursor's row.
    MenuRowMark(usize),
    /// A row's own node, shown only while it is on the current page.
    MenuRowFrame(usize),
    /// The line under the rows saying which of them are on this page.
    MenuPage,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct Part(pub Kind);

/// A clickable wheel reply; its index matches the conversation's order.
#[derive(Component, Clone, Copy, Debug)]
pub struct TalkChoice(pub usize);

/// The wheel's box, used to turn a pointer position into a wedge.
#[derive(Component)]
pub struct WheelArea;

/// Milliseconds as seconds, one decimal.
pub fn seconds(ms: u64) -> String {
    format!("{:.1}", ms as f32 / 1000.0)
}

/// A fraction (0 to 1) as a bar width, clamped.
pub fn fill(fraction: f32) -> f32 {
    fraction.clamp(0.0, 1.0) * 100.0
}

/// Metres between two sim positions (the sim keeps centimetres).
pub fn distance(a: [i32; 3], b: [i32; 3]) -> f32 {
    let d: i64 = (0..3).map(|i| (a[i] as i64 - b[i] as i64).pow(2)).sum();
    (d as f32).sqrt() / 100.0
}

fn panel() -> BackgroundColor {
    BackgroundColor(Color::srgba(0.02, 0.035, 0.06, 0.84))
}

fn edge() -> Color {
    Color::srgba(0.55, 0.65, 0.8, 0.45)
}

fn gold() -> Color {
    Color::srgb(0.95, 0.8, 0.35)
}

fn dim() -> Color {
    Color::srgb(0.62, 0.68, 0.76)
}

fn white() -> Color {
    Color::srgb(0.93, 0.95, 0.98)
}

/// The subtitle and wheel labels: SWTOR's pale blue.
fn talk_blue() -> Color {
    Color::srgb(0.68, 0.86, 0.96)
}

/// Text on the gold wedges.
fn wedge_ink() -> Color {
    Color::srgb(0.22, 0.15, 0.04)
}

fn hp_color(fraction: f32) -> Color {
    if fraction > 0.5 {
        Color::srgb(0.3, 0.72, 0.36)
    } else if fraction > 0.25 {
        Color::srgb(0.86, 0.7, 0.22)
    } else {
        Color::srgb(0.82, 0.25, 0.22)
    }
}

fn slot_background(state: SlotState, suggested: bool) -> Color {
    if suggested {
        return Color::srgba(0.5, 0.4, 0.12, 0.95);
    }
    match state {
        SlotState::Ready => Color::srgba(0.1, 0.14, 0.2, 0.95),
        SlotState::Gcd => Color::srgba(0.08, 0.1, 0.14, 0.95),
        SlotState::Cooling => Color::srgba(0.05, 0.06, 0.09, 0.95),
        SlotState::Unaffordable => Color::srgba(0.28, 0.08, 0.08, 0.95),
        SlotState::OutOfRange => Color::srgba(0.14, 0.12, 0.08, 0.95),
    }
}

fn slot_border(state: SlotState, suggested: bool) -> Color {
    if suggested {
        return gold();
    }
    match state {
        SlotState::Ready => Color::srgba(0.65, 0.75, 0.9, 0.8),
        SlotState::Gcd | SlotState::OutOfRange => Color::srgba(0.4, 0.45, 0.55, 0.5),
        SlotState::Cooling => Color::srgba(0.3, 0.35, 0.42, 0.5),
        SlotState::Unaffordable => Color::srgba(0.8, 0.3, 0.3, 0.8),
    }
}

fn slot_text(state: SlotState, suggested: bool) -> Color {
    if suggested {
        return Color::srgb(1.0, 0.94, 0.7);
    }
    match state {
        SlotState::Ready => white(),
        SlotState::Cooling | SlotState::Gcd => dim(),
        SlotState::Unaffordable => Color::srgb(0.95, 0.6, 0.55),
        SlotState::OutOfRange => Color::srgb(0.8, 0.75, 0.6),
    }
}

/// The tint a slot's own art takes. The picture is the game's blue frame, so
/// the tint is a multiplier: white leaves it as drawn, and each state pulls
/// it towards the colour the flat slot used to be.
fn slot_tint(state: SlotState, suggested: bool) -> Color {
    if suggested {
        return Color::srgb(1.0, 0.92, 0.62);
    }
    match state {
        SlotState::Ready => Color::WHITE,
        SlotState::Gcd => Color::srgb(0.72, 0.74, 0.76),
        SlotState::Cooling => Color::srgb(0.48, 0.51, 0.55),
        SlotState::Unaffordable => Color::srgb(1.0, 0.45, 0.42),
        SlotState::OutOfRange => Color::srgb(0.9, 0.84, 0.66),
    }
}

/// A menu row without the `>` the text panel puts in front of the cursor:
/// the window draws the game's own point there instead. The mark stays on the
/// row the model built, because that is how the rest of the HUD tells which
/// row is the cursor's.
fn unmark(row: &str) -> String {
    row.strip_prefix('>')
        .map_or_else(|| row.to_string(), |rest| rest.trim_start().to_string())
}

fn text(
    parent: &mut ChildSpawnerCommands,
    kind: Kind,
    value: &str,
    size: f32,
    color: Color,
    node: Node,
) {
    parent.spawn((
        Text::new(value),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        node,
        Part(kind),
    ));
}

/// Text with the dark offset shadow SWTOR's subtitles use.
fn shadowed(
    parent: &mut ChildSpawnerCommands,
    kind: Kind,
    value: &str,
    size: f32,
    color: Color,
    justify: Justify,
    node: Node,
) {
    parent.spawn((
        Text::new(value),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        TextLayout::justify(justify),
        TextShadow {
            offset: Vec2::new(1.0, 2.0),
            color: Color::srgba(0.0, 0.0, 0.0, 0.85),
        },
        node,
        Part(kind),
    ));
}

/// A bar with the game's own fill. `fill_art` is the strip a movie draws the
/// bar from, and the tint multiplies it: white leaves the art as drawn, and a
/// colour is the class resource the bar component paints on at run time. The
/// strip is drawn at the bar's full width and the fill clips it, so a bar that
/// is half full shows the strip's left half rather than a squashed whole. A
/// bar with no art keeps the flat colour it had.
fn bar(
    parent: &mut ChildSpawnerCommands,
    fill_kind: Kind,
    width: f32,
    height: f32,
    fill_art: Option<(Handle<Image>, Color)>,
) {
    parent
        .spawn((
            Node {
                width: Val::Px(width),
                height: Val::Px(height),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.95)),
            BorderColor::all(Color::srgba(0.55, 0.62, 0.72, 0.4)),
        ))
        .with_children(|b| {
            b.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.3, 0.72, 0.36)),
                Part(fill_kind),
            ))
            .with_children(|fill| {
                let Some((image, tint)) = fill_art else {
                    return;
                };
                fill.spawn((
                    ImageNode {
                        image,
                        color: tint,
                        image_mode: NodeImageMode::Stretch,
                        ..default()
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(0.0),
                        width: Val::Px(width),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                ));
            });
        });
}

/// A picture across the whole of its parent, drawn before the text that
/// follows it, nine-sliced when the table gives it insets. A panel with no
/// art keeps the flat colour it had.
fn backdrop(parent: &mut ChildSpawnerCommands, art: &uiart::Art, name: &str, tint: Color) {
    let Some(image) = art.get(name) else {
        return;
    };
    parent.spawn((
        ImageNode {
            image,
            color: tint,
            image_mode: art.mode(name),
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
    ));
}

/// A frame docked to the bottom of the screen, as SWTOR keeps the player's
/// and the target's: `left` is a percentage of the window, `margin_left`
/// shifts it by pixels from there, and `bottom` is the gap below it.
fn docked(width: f32, left: Val, margin_left: f32, bottom: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left,
        bottom: Val::Px(bottom),
        width: Val::Px(width),
        margin: UiRect {
            left: Val::Px(margin_left),
            ..default()
        },
        padding: UiRect::all(Val::Px(9.0)),
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(3.0),
        border: UiRect::all(Val::Px(1.0)),
        ..default()
    }
}

/// The round disc the game puts the player's and the target's face in, and
/// the face the program renders into it. The disc is clipped to a circle, so
/// a square render shows as the game's round portrait.
fn portrait(parent: &mut ChildSpawnerCommands, kind: Kind) {
    parent
        .spawn((
            Node {
                width: Val::Px(72.0),
                height: Val::Px(72.0),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(36.0)),
                overflow: Overflow::clip(),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.08, 0.95)),
            BorderColor::all(Color::srgb(0.72, 0.62, 0.32)),
        ))
        .with_children(|disc| {
            // Hidden until the program has a face to put in it.
            disc.spawn((
                ImageNode {
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                Part(kind),
                Visibility::Hidden,
            ));
        });
}

/// Put a rendered face into its disc. A frame with no face hides the image
/// through its `Visibility`, so the disc keeps its dark background.
fn set_portrait(photo: &mut ImageNode, face: &Option<Handle<Image>>) {
    let Some(face) = face else {
        return;
    };
    if photo.image != *face {
        photo.image = face.clone();
    }
}

const WHEEL_SIZE: u32 = 256;

/// The response wheel as pixels: three gold wedges on the right half, a pale
/// blue crescent on the left and the alignment hub in the middle. With `six`,
/// the crescent gives way to three mirrored wedges on the far side. Drawn
/// once at start-up, so the HUD needs no image file.
fn wheel_rgba(six: bool) -> Vec<u8> {
    let n = WHEEL_SIZE as usize;
    let mut data = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 - 127.5;
            let dy = y as f32 - 127.5;
            let r = (dx * dx + dy * dy).sqrt();
            let a = dy.atan2(dx).to_degrees();
            let aa = if a < 0.0 { a + 360.0 } else { a };
            let mut c = [0u8, 0, 0, 0];
            if r > 126.0 {
                let i = (y * n + x) * 4;
                data[i..i + 4].copy_from_slice(&c);
                continue;
            }

            // The blue crescent on the left, then the thin outer ring.
            if !six && r > 60.0 && r < 118.0 && a.abs() > 92.0 {
                c = [30, 120, 190, 70];
            }
            if (118.5..124.0).contains(&r) {
                c = [70, 190, 245, 220];
            }

            // Three wedges on the right: top, middle, bottom. A six-choice
            // wheel adds the mirrored three on the far side.
            let right = (-62.0..=-22.0).contains(&a)
                || (-18.0..=18.0).contains(&a)
                || (22.0..=62.0).contains(&a);
            let left = six
                && ((118.0..=158.0).contains(&aa)
                    || (162.0..=198.0).contains(&aa)
                    || (202.0..=242.0).contains(&aa));
            if (60.0..118.0).contains(&r) && (right || left) {
                let edge_angle = [-62.0, -22.0, -18.0, 18.0, 22.0, 62.0]
                    .iter()
                    .any(|e| (a - e).abs() < 1.2)
                    || (six
                        && [118.0, 158.0, 162.0, 198.0, 202.0, 242.0]
                            .iter()
                            .any(|e| (aa - e).abs() < 1.2));
                let edge_radius = (r - 60.0).abs() < 1.5 || (r - 118.0).abs() < 1.5;
                if edge_angle || edge_radius {
                    c = [120, 80, 25, 255];
                } else {
                    let t = (r - 60.0) / 58.0;
                    c = [
                        (230.0 - 30.0 * t) as u8,
                        (178.0 - 40.0 * t) as u8,
                        (70.0 - 30.0 * t) as u8,
                        255,
                    ];
                }
            }

            // The hub: dark disc, blue ring, blue core and four short rays.
            if r < 60.0 {
                c = [8, 20, 34, 255];
            }
            if (46.0..52.0).contains(&r) {
                c = [60, 180, 235, 255];
            }
            if r < 26.0 {
                c = [20, 70, 110, 255];
            }
            if r > 26.0
                && r < 42.0
                && (a.abs() < 6.0 || (a.abs() - 90.0).abs() < 6.0 || (a.abs() - 180.0).abs() < 6.0)
            {
                c = [90, 200, 245, 255];
            }
            if r < 13.0 {
                c = [140, 225, 255, 255];
            }

            let i = (y * n + x) * 4;
            data[i..i + 4].copy_from_slice(&c);
        }
    }
    data
}

fn wheel_texture(images: &mut Assets<Image>, six: bool) -> Handle<Image> {
    images.add(Image::new(
        Extent3d {
            width: WHEEL_SIZE,
            height: WHEEL_SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        wheel_rgba(six),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ))
}

/// Creates the HUD once, at start-up. `art` is the game's own pictures when
/// the install gave them, and empty when it did not.
pub fn spawn(commands: &mut Commands, images: &mut Assets<Image>, art: &uiart::Art) {
    let wheel = wheel_texture(images, false);
    let wheel_six = wheel_texture(images, true);
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        })
        .with_children(|root| {
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                Part(Kind::Combat),
                Visibility::Hidden,
            ))
            .with_children(|c| {
                player_frame(c, art);
                target_frame(c, art);
                status_frame(c);
                help_frame(c);
                threat_frame(c);
                log_frame(c);
                cast_frame(c);
                interact_frame(c);
                ability_bar(c, art);
            });
            // Fullscreen cutscene fade-to-black overlay sits behind the
            // dialogue wheel and subtitles so text stays readable.
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.0)),
                Part(Kind::CutsceneFade),
                Visibility::Hidden,
            ));
            talk_frame(root, wheel, wheel_six);
            menu_frame(root, art);
            picker_frame(root);
            creator_frame(root);
            defeat_frame(root);
        });
}

/// The player frame's own size in the profile's pixels. The portrait ring the
/// game draws is 151 by 144, and the bars take 185 more beside it with a 6
/// pixel gap, so the whole frame is 342 by 144 where the game draws it.
const FRAME_PROFILE_SIZE: [f32; 2] = [342.0, 144.0];
const RING_PROFILE_SIZE: [f32; 2] = [151.0, 144.0];
/// The portrait disc inside that ring, and where the ring leaves it: the
/// portrait movie draws a 128 by 127 disc 5 pixels in and 7 down from the
/// ring's own corner.
const DISC_PROFILE_SIZE: f32 = 128.0;
const DISC_PROFILE_LEFT: f32 = 5.0;
const DISC_PROFILE_TOP: f32 = 7.0;
/// The bars' column, which starts after the ring and the gap and is as wide
/// as the health fill the bars movie draws.
const BARS_PROFILE_LEFT: f32 = 157.0;
const BARS_PROFILE_WIDTH: f32 = 185.0;

/// The player's frame where the GUI profile puts it: the game's portrait ring
/// with the face the program rendered inside it, and the health and resource
/// bars beside it, filled with the bars movie's own art.
///
/// Anchor 8 is the bottom centre of the screen, so the frame's middle stands
/// -245 profile pixels left of the screen's middle and its bottom edge 41
/// above the bottom. The profile places the element whether or not it is
/// enabled, and this HUD draws it either way, because the saved layout on this
/// machine hides the frame and reads the player's health from the operations
/// frame instead.
fn player_frame(p: &mut ChildSpawnerCommands, art: &uiart::Art) {
    // The shipped profile's own place, for a machine with no profile to read.
    let fallback = swtor_world::ui::Element {
        name: "PlayerPortrait".to_string(),
        alignment: 8,
        x: -245.0,
        y: -41.0,
        width: 0.0,
        height: 0.0,
        scale: 1.0,
        alpha: 100.0,
        enabled: true,
        numbers: Vec::new(),
    };
    let element = art.player_frame().unwrap_or(&fallback);
    let k = profile_scale();
    let width = FRAME_PROFILE_SIZE[0] * k;
    let (left, bottom) = placed(element, width);
    p.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Percent(50.0),
        bottom: Val::Px(bottom),
        width: Val::Px(width),
        height: Val::Px(FRAME_PROFILE_SIZE[1] * k),
        // `placed` counts its left edge from the screen's left edge, and this
        // node counts from the screen's middle.
        margin: UiRect {
            left: Val::Px(left - LAYOUT_SCREEN.0 / 2.0),
            ..default()
        },
        ..default()
    })
    .with_children(|f| {
        // The face first, then the ring over its edge, so the game's own metal
        // frame covers where the square render was clipped to a disc.
        frame_portrait(
            f,
            DISC_PROFILE_SIZE * k,
            DISC_PROFILE_LEFT * k,
            DISC_PROFILE_TOP * k,
        );
        if let Some(ring) = art.get("frame.portrait") {
            f.spawn((
                ImageNode {
                    image: ring,
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Px(RING_PROFILE_SIZE[0] * k),
                    height: Val::Px(RING_PROFILE_SIZE[1] * k),
                    ..default()
                },
            ));
        }
        f.spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(BARS_PROFILE_LEFT * k),
            top: Val::Px(0.0),
            width: Val::Px(BARS_PROFILE_WIDTH * k),
            height: Val::Px(RING_PROFILE_SIZE[1] * k),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            row_gap: Val::Px(2.0 * k),
            ..default()
        })
        .with_children(|c| {
            text(
                c,
                Kind::PlayerHpText,
                "You",
                13.0 * k,
                white(),
                Node::default(),
            );
            bar(
                c,
                Kind::PlayerHpFill,
                BARS_PROFILE_WIDTH * k,
                16.0 * k,
                art.get("bar.health").map(|image| (image, Color::WHITE)),
            );
            text(
                c,
                Kind::PlayerResText,
                "Resource",
                11.0 * k,
                dim(),
                Node::default(),
            );
            bar(
                c,
                Kind::PlayerResFill,
                BARS_PROFILE_WIDTH * k,
                10.0 * k,
                art.get("bar.hueable")
                    .map(|image| (image, Color::srgb(0.35, 0.55, 0.9))),
            );
            text(
                c,
                Kind::PlayerBuffs,
                "",
                10.0 * k,
                Color::srgb(0.75, 0.85, 0.95),
                Node {
                    max_width: Val::Px(BARS_PROFILE_WIDTH * k),
                    ..default()
                },
            );
        });
    });
}

/// The round portrait inside the player's frame: the face the program drawn
/// into it, clipped to a circle so a square render shows as the game's round
/// portrait. The disc is empty, and dark, until there is a face to put in it.
fn frame_portrait(parent: &mut ChildSpawnerCommands, size: f32, left: f32, top: f32) {
    parent
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(left),
                top: Val::Px(top),
                width: Val::Px(size),
                height: Val::Px(size),
                border_radius: BorderRadius::all(Val::Px(size / 2.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.05, 0.08, 0.95)),
        ))
        .with_children(|disc| {
            disc.spawn((
                ImageNode {
                    image_mode: NodeImageMode::Stretch,
                    ..default()
                },
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                Part(Kind::PlayerPortrait),
                Visibility::Hidden,
            ));
        });
}

fn target_frame(p: &mut ChildSpawnerCommands, art: &uiart::Art) {
    p.spawn((
        docked(330.0, Val::Percent(50.0), 120.0, 80.0),
        panel(),
        BorderColor::all(edge()),
        Part(Kind::TargetPanel),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        backdrop(f, art, "frame.slots", Color::WHITE);
        f.spawn(Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Row,
            column_gap: Val::Px(8.0),
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|row| {
            row.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                ..default()
            })
            .with_children(|c| {
                text(
                    c,
                    Kind::TargetName,
                    "No target",
                    15.0,
                    white(),
                    Node::default(),
                );
                bar(c, Kind::TargetHpFill, 226.0, 14.0, None);
                text(c, Kind::TargetHpText, "", 11.0, dim(), Node::default());
                c.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(2.0),
                        ..default()
                    },
                    Part(Kind::TargetCastPanel),
                    Visibility::Hidden,
                ))
                .with_children(|cast| {
                    text(
                        cast,
                        Kind::TargetCastText,
                        "",
                        11.0,
                        white(),
                        Node::default(),
                    );
                    bar(cast, Kind::TargetCastFill, 226.0, 8.0, None);
                });
                text(
                    c,
                    Kind::TargetDebuffs,
                    "",
                    10.0,
                    Color::srgb(0.9, 0.7, 0.55),
                    Node {
                        max_width: Val::Px(226.0),
                        ..default()
                    },
                );
            });
            portrait(row, Kind::TargetPortrait);
        });
    });
}

fn status_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(16.0),
            top: Val::Px(14.0),
            width: Val::Px(320.0),
            padding: UiRect::all(Val::Px(9.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(3.0),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(edge()),
    ))
    .with_children(|f| {
        text(
            f,
            Kind::StatusText,
            "",
            12.0,
            Color::srgb(0.82, 0.88, 0.95),
            Node {
                max_width: Val::Px(300.0),
                ..default()
            },
        );
    });
}

fn help_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(16.0),
            top: Val::Px(168.0),
            width: Val::Px(320.0),
            padding: UiRect::all(Val::Px(7.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(Color::srgba(0.55, 0.65, 0.8, 0.25)),
        Part(Kind::HelpPanel),
    ))
    .with_children(|f| {
        text(
            f,
            Kind::HelpText,
            "",
            10.0,
            Color::srgb(0.7, 0.76, 0.84),
            Node {
                max_width: Val::Px(306.0),
                ..default()
            },
        );
    });
}

fn threat_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(16.0),
            bottom: Val::Px(186.0),
            width: Val::Px(380.0),
            padding: UiRect::all(Val::Px(7.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(Color::srgba(0.85, 0.45, 0.3, 0.55)),
        Part(Kind::ThreatPanel),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        text(
            f,
            Kind::ThreatText,
            "",
            12.0,
            Color::srgb(1.0, 0.72, 0.45),
            Node {
                max_width: Val::Px(366.0),
                ..default()
            },
        );
    });
}

fn log_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(16.0),
            bottom: Val::Px(186.0),
            width: Val::Px(380.0),
            padding: UiRect::all(Val::Px(7.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(Color::srgba(0.55, 0.65, 0.8, 0.25)),
        Part(Kind::LogPanel),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        text(
            f,
            Kind::LogText,
            "",
            11.0,
            Color::srgb(0.78, 0.84, 0.9),
            Node {
                max_width: Val::Px(366.0),
                ..default()
            },
        );
    });
}

fn cast_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            bottom: Val::Px(186.0),
            width: Val::Px(430.0),
            margin: UiRect {
                left: Val::Px(-215.0),
                ..default()
            },
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            align_items: AlignItems::Center,
            ..default()
        },
        Part(Kind::CastPanel),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        text(f, Kind::CastText, "", 13.0, white(), Node::default());
        bar(f, Kind::CastFill, 430.0, 12.0, None);
    });
}

fn interact_frame(p: &mut ChildSpawnerCommands) {
    p.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Percent(50.0),
        bottom: Val::Px(206.0),
        width: Val::Px(360.0),
        margin: UiRect {
            left: Val::Px(-180.0),
            ..default()
        },
        justify_content: JustifyContent::Center,
        ..default()
    })
    .with_children(|f| {
        text(f, Kind::InteractPrompt, "", 16.0, gold(), Node::default());
    });
}

/// The game's frame behind one ability slot. Its tint is set every frame,
/// so the slot still says ready, cooling, unaffordable or suggested.
fn slot_art(parent: &mut ChildSpawnerCommands, art: Option<Handle<Image>>, index: usize) {
    let Some(image) = art else {
        return;
    };
    parent.spawn((
        ImageNode {
            image,
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        Part(Kind::SlotArt(index)),
    ));
}

fn ability_bar(p: &mut ChildSpawnerCommands, art: &uiart::Art) {
    p.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Percent(50.0),
        bottom: Val::Px(10.0),
        margin: UiRect {
            left: Val::Px(-(SLOTS as f32 * 70.0) / 2.0),
            ..default()
        },
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(6.0),
        ..default()
    })
    .with_children(|bar_row| {
        for i in 0..SLOTS {
            bar_row
                .spawn((
                    Node {
                        width: Val::Px(64.0),
                        height: Val::Px(60.0),
                        padding: UiRect::all(Val::Px(3.0)),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        row_gap: Val::Px(1.0),
                        border: UiRect::all(Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.1, 0.14, 0.2, 0.95)),
                    BorderColor::all(Color::srgba(0.65, 0.75, 0.9, 0.8)),
                    Part(Kind::Slot(i)),
                ))
                .with_children(|s| {
                    // The game's own slot frame, cut at the rectangle a movie
                    // draws; a whole picture stands in when no cut was read.
                    slot_art(
                        s,
                        art.get("slot.frame").or_else(|| art.get("frame.rounded")),
                        i,
                    );
                    s.spawn((
                        Text::new(""),
                        TextFont {
                            font_size: FontSize::Px(10.0),
                            ..default()
                        },
                        TextColor(dim()),
                        Node {
                            position_type: PositionType::Absolute,
                            right: Val::Px(4.0),
                            bottom: Val::Px(1.0),
                            ..default()
                        },
                        Part(Kind::SlotKey(i)),
                    ));
                    text(
                        s,
                        Kind::SlotName(i),
                        "",
                        11.0,
                        white(),
                        Node {
                            max_width: Val::Px(58.0),
                            ..default()
                        },
                    );
                    text(s, Kind::SlotCool(i), "", 15.0, white(), Node::default());
                    s.spawn((
                        Text::new(""),
                        TextFont {
                            font_size: FontSize::Px(9.0),
                            ..default()
                        },
                        TextColor(gold()),
                        Node {
                            position_type: PositionType::Absolute,
                            right: Val::Px(4.0),
                            top: Val::Px(1.0),
                            ..default()
                        },
                        Part(Kind::SlotCost(i)),
                    ));
                });
        }
    });
}

/// A reply label is a button: hover it to focus, click it to pick.
fn wheel_option(parent: &mut ChildSpawnerCommands, i: usize, far: bool) {
    parent.spawn((
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(14.0),
            ..default()
        },
        TextColor(talk_blue()),
        TextLayout::justify(if far { Justify::Right } else { Justify::Left }),
        TextShadow {
            offset: Vec2::new(1.0, 2.0),
            color: Color::srgba(0.0, 0.0, 0.0, 0.85),
        },
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(if far { 10.0 } else { 382.0 }),
            top: Val::Px(26.0 + (i % WHEEL_SIDE) as f32 * 38.0),
            width: Val::Px(228.0),
            padding: UiRect::axes(Val::Px(4.0), Val::Px(1.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.0)),
        BorderColor::all(Color::srgba(0.0, 0.0, 0.0, 0.0)),
        Button,
        TalkChoice(i),
        Part(Kind::TalkOption(i)),
    ));
}

fn talk_frame(p: &mut ChildSpawnerCommands, wheel: Handle<Image>, wheel_six: Handle<Image>) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        Part(Kind::Talk),
        Visibility::Hidden,
    ))
    .with_children(|root| {
        // The compact SWTOR wheel sits bottom-centre; its hub is on the screen's midline.
        root.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.0),
                bottom: Val::Px(10.0),
                width: Val::Px(WHEEL_BOX[0]),
                height: Val::Px(WHEEL_BOX[1]),
                margin: UiRect {
                    left: Val::Px(-WHEEL_HUB[0]),
                    ..default()
                },
                ..default()
            },
            Part(Kind::TalkWheel),
            WheelArea,
            RelativeCursorPosition::default(),
            Visibility::Hidden,
        ))
        .with_children(|w| {
            for (art, six) in [(wheel, false), (wheel_six, true)] {
                w.spawn((
                    ImageNode::new(art),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(247.0),
                        top: Val::Px(11.0),
                        width: Val::Px(126.0),
                        height: Val::Px(126.0),
                        ..default()
                    },
                    Part(if six {
                        Kind::TalkWheelArtSix
                    } else {
                        Kind::TalkWheelArt
                    }),
                ));
            }
            // Numbers sit inside the wedges; labels fan right, or left on the
            // far side for a four-to-six-choice (Mass Effect style) wheel.
            for (i, (x, y)) in [
                (98.0, 36.0),
                (105.0, 63.0),
                (98.0, 90.0),
                (28.0, 36.0),
                (21.0, 63.0),
                (28.0, 90.0),
            ]
            .iter()
            .enumerate()
            {
                text(
                    w,
                    Kind::TalkNumber(i),
                    "",
                    13.0,
                    wedge_ink(),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(247.0 + x - 6.0),
                        top: Val::Px(11.0 + y - 8.0),
                        width: Val::Px(14.0),
                        ..default()
                    },
                );
            }
            for i in 0..WHEEL_CHOICES {
                wheel_option(w, i, i >= WHEEL_SIDE);
            }
        });

        // More than six choices: a numbered list instead of the wheel.
        root.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.0),
                bottom: Val::Px(150.0),
                width: Val::Px(780.0),
                margin: UiRect {
                    left: Val::Px(-390.0),
                    ..default()
                },
                padding: UiRect::all(Val::Px(12.0)),
                flex_direction: FlexDirection::Column,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            panel(),
            BorderColor::all(Color::srgba(0.85, 0.72, 0.4, 0.6)),
            Part(Kind::TalkFallback),
            Visibility::Hidden,
        ))
        .with_children(|f| {
            text(
                f,
                Kind::TalkOptions,
                "",
                14.0,
                talk_blue(),
                Node {
                    max_width: Val::Px(756.0),
                    ..default()
                },
            );
        });

        // The speaker and subtitle; the player can put them above the wheel
        // or at the bottom, and add a dark backing.
        root.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.0),
                bottom: Val::Px(22.0),
                width: Val::Px(900.0),
                margin: UiRect {
                    left: Val::Px(-450.0),
                    ..default()
                },
                padding: UiRect::all(Val::Px(8.0)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(2.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.0)),
            Part(Kind::TalkSubtitle),
        ))
        .with_children(|f| {
            shadowed(
                f,
                Kind::TalkSpeaker,
                "",
                15.0,
                gold(),
                Justify::Center,
                Node::default(),
            );
            shadowed(
                f,
                Kind::TalkLine,
                "",
                21.0,
                talk_blue(),
                Justify::Center,
                Node {
                    max_width: Val::Px(900.0),
                    ..default()
                },
            );
            text(
                f,
                Kind::TalkHint,
                "",
                11.0,
                Color::srgb(0.78, 0.84, 0.92),
                Node::default(),
            );
        });
    });
}

fn menu_frame(p: &mut ChildSpawnerCommands, art: &uiart::Art) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            width: Val::Px(660.0),
            margin: UiRect {
                left: Val::Px(-330.0),
                top: Val::Px(-310.0),
                ..default()
            },
            padding: UiRect::all(Val::Px(18.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            // The window is as tall as its rows and never taller than the
            // screen; what does not fit is on the next page, not off the
            // bottom edge.
            max_height: Val::Percent(90.0),
            overflow: Overflow::clip(),
            ..default()
        },
        panel(),
        Part(Kind::Menu),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        // The window's body is the plate the game stretches across a whole
        // window: nine-sliced, so the corners keep their curve at any size.
        backdrop(f, art, "window.body", Color::srgba(1.0, 1.0, 1.0, 0.6));
        // The header stays where it is; the rows under it page with the
        // cursor, so the keys that move the cursor are never paged away.
        menu_row(f, art, 0);
        for i in 1..MENU_ROWS {
            menu_row(f, art, i);
        }
        text(f, Kind::MenuPage, "", 11.0, dim(), Node::default());
    });
}

/// One row of the settings window: the game's own cell behind it, its button
/// plate behind the row the cursor is on, and the tab's point at the left of
/// that row. The text keeps the middle, so a row with nothing to say draws
/// nothing at all.
fn menu_row(p: &mut ChildSpawnerCommands, art: &uiart::Art, i: usize) {
    p.spawn((
        Node {
            width: Val::Percent(100.0),
            min_height: Val::Px(20.0),
            align_items: AlignItems::Center,
            padding: UiRect {
                left: Val::Px(18.0),
                right: Val::Px(6.0),
                ..default()
            },
            ..default()
        },
        Part(Kind::MenuRowFrame(i)),
    ))
    .with_children(|row| {
        let plates = [
            (
                "row.grid",
                Kind::MenuRowPlate(i),
                Color::srgba(0.82, 0.88, 1.0, 0.10),
            ),
            (
                "btn.frame",
                Kind::MenuRowButton(i),
                Color::srgba(0.62, 0.52, 0.26, 0.38),
            ),
        ];
        for (name, kind, tint) in plates {
            let Some(image) = art.get(name) else {
                continue;
            };
            row.spawn((
                ImageNode {
                    image,
                    color: tint,
                    image_mode: art.mode(name),
                    ..default()
                },
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                Part(kind),
                Visibility::Hidden,
            ));
        }
        if let Some(image) = art.get("tab.point") {
            row.spawn((
                ImageNode {
                    image,
                    color: gold(),
                    ..default()
                },
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(2.0),
                    top: Val::Px(4.0),
                    width: Val::Px(12.0),
                    height: Val::Px(12.0),
                    ..default()
                },
                Part(Kind::MenuRowMark(i)),
                Visibility::Hidden,
            ));
        }
        text(row, Kind::MenuRow(i), "", 13.0, white(), Node::default());
    });
}

/// The area picker: a wide panel of rows, the cursor's in gold, and the keys
/// under them. It is drawn over the practice arena, which is why the arena
/// is still there behind it.
fn picker_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            width: Val::Px(720.0),
            margin: UiRect {
                left: Val::Px(-360.0),
                top: Val::Px(-300.0),
                ..default()
            },
            padding: UiRect::all(Val::Px(18.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(Color::srgba(0.7, 0.8, 0.95, 0.6)),
        Part(Kind::Picker),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        text(f, Kind::PickerTitle, "", 18.0, white(), Node::default());
        for i in 0..viewer::chooser::ROWS {
            text(f, Kind::PickerRow(i), "", 13.0, white(), Node::default());
        }
        text(f, Kind::PickerHint, "", 12.0, dim(), Node::default());
    });
}

/// The character creator: a narrow panel down the left side, so the
/// character stands clear of it on the right.
fn creator_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(24.0),
            top: Val::Percent(50.0),
            width: Val::Px(520.0),
            margin: UiRect {
                top: Val::Px(-260.0),
                ..default()
            },
            padding: UiRect::all(Val::Px(16.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(3.0),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(Color::srgba(0.7, 0.8, 0.95, 0.6)),
        Part(Kind::Creator),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        text(f, Kind::CreatorTitle, "", 18.0, white(), Node::default());
        for i in 0..CREATOR_ROWS {
            text(f, Kind::CreatorRow(i), "", 13.0, white(), Node::default());
        }
        text(f, Kind::CreatorNote, "", 12.0, white(), Node::default());
        text(f, Kind::CreatorHint, "", 11.0, dim(), Node::default());
    });
}

/// The player's defeat: a small panel in the middle of the screen, over
/// whichever HUD is drawing, with the way back's countdown.
fn defeat_frame(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.0),
            top: Val::Percent(50.0),
            width: Val::Px(460.0),
            margin: UiRect {
                left: Val::Px(-230.0),
                top: Val::Px(-84.0),
                ..default()
            },
            padding: UiRect::all(Val::Px(18.0)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(6.0),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        panel(),
        BorderColor::all(gold()),
        Part(Kind::Defeat),
        Visibility::Hidden,
    ))
    .with_children(|f| {
        text(f, Kind::DefeatTitle, "", 26.0, gold(), Node::default());
        text(f, Kind::DefeatLine, "", 14.0, white(), Node::default());
        text(f, Kind::DefeatHint, "", 11.0, dim(), Node::default());
    });
}

/// Draws one frame's model into the entities `spawn` created.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    model: &Model,
    text: &mut Query<(&Part, &mut Text)>,
    node: &mut Query<(&Part, &mut Node)>,
    background: &mut Query<(&Part, &mut BackgroundColor)>,
    border: &mut Query<(&Part, &mut BorderColor)>,
    visibility: &mut Query<(&Part, &mut Visibility)>,
    colour: &mut Query<(&Part, &mut TextColor)>,
    photos: &mut Query<(&Part, &mut ImageNode)>,
    fonts: &mut Query<(&Part, &mut TextFont)>,
) {
    let combat = !model.hide_combat
        && model.talk.is_none()
        && model.menu.is_none()
        && model.picker.is_none()
        && model.creator.is_none();
    let talk = model.talk.as_ref().filter(|_| model.menu.is_none());
    let wheel_choices = talk.map_or(0, |t| t.choices.len());
    let wheel = (1..=WHEEL_CHOICES).contains(&wheel_choices);
    let selected = talk.map_or(usize::MAX, |t| t.selected);
    // The options window's page. The cursor's row decides which rows are on
    // it, and the header above them keeps its place on every page.
    let menu_rows: &[String] = model.menu.as_ref().map_or(&[], |m| m.rows.as_slice());
    let menu_cursor = menu_rows
        .iter()
        .position(|row| row.starts_with('>'))
        .unwrap_or(usize::MAX);
    let page_top = if menu_cursor >= 1 {
        1 + ((menu_cursor - 1) / MENU_PAGE) * MENU_PAGE
    } else {
        1
    };
    for (part, mut v) in visibility.iter_mut() {
        let show = match part.0 {
            Kind::Combat => combat,
            Kind::CutsceneFade => model.fade_alpha > 0.005,
            Kind::Talk => talk.is_some(),
            Kind::TalkSubtitle => talk.is_some_and(|t| !t.line.is_empty() || !t.speaker.is_empty()),
            Kind::TalkWheel => wheel,
            Kind::TalkWheelArt => wheel && wheel_choices <= WHEEL_SIDE,
            Kind::TalkWheelArtSix => wheel && wheel_choices > WHEEL_SIDE,
            Kind::TalkFallback => talk.is_some() && wheel_choices > WHEEL_CHOICES,
            Kind::TalkOption(i) | Kind::TalkNumber(i) => wheel && i < wheel_choices,
            Kind::Defeat => model.defeat.is_some(),
            Kind::Menu => model.menu.is_some(),
            Kind::MenuRowPlate(i) => model
                .menu
                .as_ref()
                .and_then(|m| m.rows.get(i))
                .is_some_and(|row| !unmark(row).trim().is_empty()),
            Kind::MenuRowButton(i) | Kind::MenuRowMark(i) => model
                .menu
                .as_ref()
                .and_then(|m| m.rows.get(i))
                .is_some_and(|row| row.starts_with('>')),
            Kind::MenuRowFrame(i) => i == 0 || (i >= page_top && i < page_top + MENU_PAGE),
            Kind::Picker => model.picker.is_some(),
            Kind::Creator => model.creator.is_some(),
            Kind::PlayerPortrait => combat && model.player_portrait.is_some(),
            Kind::TargetPortrait => model.target.is_some() && model.target_portrait.is_some(),
            Kind::TargetPanel => model.target.is_some(),
            Kind::CastPanel => model.cast.is_some(),
            Kind::TargetCastPanel => model.target.as_ref().is_some_and(|t| t.cast.is_some()),
            Kind::ThreatPanel => !model.threats.is_empty(),
            Kind::LogPanel => !model.log.is_empty(),
            Kind::HelpPanel => combat,
            Kind::InteractPrompt => combat && model.interact.is_some(),
            _ => continue,
        };
        let target_vis = if show {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *v != target_vis {
            *v = target_vis;
        }
    }

    for (part, mut t) in text.iter_mut() {
        let value = match part.0 {
            Kind::PlayerHpText => format!("You   {}", model.hp_text),
            Kind::PlayerResText => model.resource_text.clone(),
            Kind::PlayerBuffs => model.player_buffs.clone(),
            Kind::TargetName => model.target.as_ref().map_or_else(
                || "No target".to_string(),
                |t| {
                    format!(
                        "{}{}{}",
                        t.level
                            .map_or_else(String::new, |level| format!("Lv {level}   ")),
                        t.name,
                        if t.locked { "   LOCKED" } else { "" }
                    )
                },
            ),
            Kind::TargetHpText => model
                .target
                .as_ref()
                .map_or_else(String::new, |t| format!("{}   {}", t.hp_text, t.distance)),
            Kind::TargetCastText => model
                .target
                .as_ref()
                .and_then(|t| t.cast.as_ref())
                .map_or_else(String::new, |c| format!("{}   {}", c.name, c.left)),
            Kind::TargetDebuffs => model
                .target
                .as_ref()
                .map_or_else(String::new, |t| t.debuffs.clone()),
            Kind::CastText => model
                .cast
                .as_ref()
                .map_or_else(String::new, |c| format!("{}   {}", c.name, c.left)),
            Kind::SlotKey(i) => model
                .slots
                .get(i)
                .map_or_else(String::new, |s| s.key.clone()),
            Kind::SlotName(i) => model
                .slots
                .get(i)
                .map_or_else(String::new, |s| s.name.clone()),
            Kind::SlotCool(i) => model
                .slots
                .get(i)
                .and_then(|s| s.cooldown)
                .map_or_else(String::new, |(left, _)| seconds(left)),
            Kind::SlotCost(i) => model
                .slots
                .get(i)
                .filter(|s| s.cost > 0)
                .map_or_else(String::new, |s| s.cost.to_string()),
            Kind::StatusText => model.status.join("\n"),
            Kind::HelpText => model.help.clone(),
            Kind::InteractPrompt => model.interact.clone().unwrap_or_default(),
            Kind::ThreatText => model.threats.join("\n"),
            Kind::LogText => model.log.join("\n"),
            Kind::TalkSpeaker => model
                .talk
                .as_ref()
                .map_or_else(String::new, |t| t.speaker.clone()),
            Kind::TalkLine => model
                .talk
                .as_ref()
                .map_or_else(String::new, |t| t.line.clone()),
            Kind::TalkOption(i) => model
                .talk
                .as_ref()
                .and_then(|t| t.choices.get(i))
                .cloned()
                .unwrap_or_default(),
            Kind::TalkNumber(i) => format!("{}", i + 1),
            Kind::TalkOptions => model.talk.as_ref().map_or_else(String::new, |t| {
                t.choices
                    .iter()
                    .enumerate()
                    .map(|(i, c)| format!("{}. {c}", i + 1))
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
            Kind::TalkHint => model
                .talk
                .as_ref()
                .map_or_else(String::new, |t| t.hint.clone()),
            Kind::MenuRow(i) => model
                .menu
                .as_ref()
                .and_then(|m| m.rows.get(i))
                .map_or_else(String::new, |row| unmark(row)),
            Kind::MenuPage => {
                let total = menu_rows.len().saturating_sub(1);
                if total <= MENU_PAGE {
                    String::new()
                } else {
                    let first = page_top.min(total);
                    let last = (page_top + MENU_PAGE - 1).min(total);
                    format!("rows {first} to {last} of {total}")
                }
            }
            Kind::PickerTitle => model
                .picker
                .as_ref()
                .map_or_else(String::new, |p| p.title.clone()),
            Kind::PickerRow(i) => model
                .picker
                .as_ref()
                .and_then(|p| p.rows.get(i))
                .cloned()
                .unwrap_or_default(),
            Kind::PickerHint => model
                .picker
                .as_ref()
                .map_or_else(String::new, |p| p.hint.clone()),
            Kind::CreatorTitle => model
                .creator
                .as_ref()
                .map_or_else(String::new, |c| c.title.clone()),
            Kind::CreatorRow(i) => model
                .creator
                .as_ref()
                .and_then(|c| c.rows.get(i))
                .cloned()
                .unwrap_or_default(),
            Kind::CreatorNote => model
                .creator
                .as_ref()
                .map_or_else(String::new, |c| c.note.clone()),
            Kind::CreatorHint => model
                .creator
                .as_ref()
                .map_or_else(String::new, |c| c.hint.clone()),
            Kind::DefeatTitle => model
                .defeat
                .as_ref()
                .map_or_else(String::new, |d| d.title.clone()),
            Kind::DefeatLine => model
                .defeat
                .as_ref()
                .map_or_else(String::new, |d| d.line.clone()),
            Kind::DefeatHint => model
                .defeat
                .as_ref()
                .map_or_else(String::new, |d| d.hint.clone()),
            _ => continue,
        };
        if t.0 != value {
            t.0 = value;
        }
    }

    for (part, mut n) in node.iter_mut() {
        // A row that is not on the current page takes no room at all, so the
        // rows under it move up rather than being clipped.
        if let Kind::MenuRowFrame(i) = part.0 {
            let on_page = i == 0 || (i >= page_top && i < page_top + MENU_PAGE);
            let display = if on_page {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != display {
                n.display = display;
            }
            continue;
        }
        // Keep the dialogue wheel low at the bottom of the screen like SWTOR
        // when subtitles sit above it, and lift it above the subtitle strip
        // when the player places subtitles at the bottom.
        if part.0 == Kind::TalkWheel || part.0 == Kind::TalkFallback {
            let target = Val::Px(if model.subtitle.above { 10.0 } else { 96.0 });
            if n.bottom != target {
                n.bottom = target;
            }
            continue;
        }
        // Subtitles sit above the wheel when the player asked for that and
        // there are choices; otherwise cleanly at the bottom.
        if part.0 == Kind::TalkSubtitle {
            let target = Val::Px(if wheel && model.subtitle.above {
                162.0
            } else {
                20.0
            });
            if n.bottom != target {
                n.bottom = target;
            }
            continue;
        }
        let percent = match part.0 {
            Kind::PlayerHpFill => fill(model.hp_percent as f32 / 100.0),
            Kind::PlayerResFill => fill(model.resource_percent as f32 / 100.0),
            Kind::TargetHpFill => {
                fill(model.target.as_ref().map_or(0, |t| t.hp_percent) as f32 / 100.0)
            }
            Kind::CastFill => fill(model.cast.as_ref().map_or(0, |c| c.percent) as f32 / 100.0),
            Kind::TargetCastFill => fill(
                model
                    .target
                    .as_ref()
                    .and_then(|t| t.cast.as_ref())
                    .map_or(0, |c| c.percent) as f32
                    / 100.0,
            ),
            _ => continue,
        };
        let target_w = Val::Percent(percent);
        if n.width != target_w {
            n.width = target_w;
        }
    }

    for (part, mut b) in background.iter_mut() {
        let colour = match part.0 {
            Kind::PlayerHpFill => hp_color(model.hp_percent as f32 / 100.0),
            Kind::PlayerResFill => Color::srgb(0.35, 0.55, 0.9),
            Kind::TargetHpFill => {
                hp_color(model.target.as_ref().map_or(0, |t| t.hp_percent) as f32 / 100.0)
            }
            Kind::CastFill => match model.cast.as_ref().map_or(CastKind::Player, |c| c.kind) {
                CastKind::Player => Color::srgb(0.35, 0.6, 0.95),
                CastKind::Gcd => Color::srgb(0.5, 0.55, 0.62),
                CastKind::Interruptible => Color::srgb(0.68, 0.35, 0.95),
                CastKind::Unavoidable => Color::srgb(0.95, 0.55, 0.2),
            },
            Kind::TargetCastFill => match model
                .target
                .as_ref()
                .and_then(|t| t.cast.as_ref())
                .map_or(CastKind::Unavoidable, |c| c.kind)
            {
                CastKind::Interruptible => Color::srgb(0.68, 0.35, 0.95),
                _ => Color::srgb(0.95, 0.55, 0.2),
            },
            Kind::Slot(i) => model
                .slots
                .get(i)
                .map_or(Color::srgba(0.1, 0.14, 0.2, 0.95), |s| {
                    slot_background(s.state, s.suggested)
                }),
            Kind::CutsceneFade => Color::srgba(0.0, 0.0, 0.0, model.fade_alpha.clamp(0.0, 1.0)),
            Kind::TalkSubtitle => Color::srgba(0.005, 0.01, 0.02, model.subtitle.background),
            Kind::TalkOption(i) => {
                if i == selected {
                    Color::srgba(0.95, 0.8, 0.35, 0.16)
                } else {
                    Color::srgba(0.0, 0.0, 0.0, 0.0)
                }
            }
            _ => continue,
        };
        if b.0 != colour {
            b.0 = colour;
        }
    }

    for (part, mut c) in border.iter_mut() {
        let colour = match part.0 {
            Kind::Slot(i) => model
                .slots
                .get(i)
                .map_or(edge(), |s| slot_border(s.state, s.suggested)),
            Kind::TalkOption(i) if i == selected => gold(),
            Kind::TalkOption(_) => Color::srgba(0.0, 0.0, 0.0, 0.0),
            _ => continue,
        };
        if c.top != colour {
            *c = BorderColor::all(colour);
        }
    }

    for (part, mut photo) in photos.iter_mut() {
        match part.0 {
            Kind::SlotArt(i) => {
                let tint = model
                    .slots
                    .get(i)
                    .map_or(Color::WHITE, |s| slot_tint(s.state, s.suggested));
                if photo.color != tint {
                    photo.color = tint;
                }
            }
            Kind::PlayerPortrait => set_portrait(&mut photo, &model.player_portrait),
            Kind::TargetPortrait => set_portrait(&mut photo, &model.target_portrait),
            _ => {}
        }
    }

    for (part, mut c) in colour.iter_mut() {
        let value = match part.0 {
            Kind::SlotName(i) => model
                .slots
                .get(i)
                .map_or_else(white, |s| slot_text(s.state, s.suggested)),
            Kind::SlotCool(i) => model
                .slots
                .get(i)
                .map_or_else(white, |s| slot_text(s.state, s.suggested)),
            Kind::TalkSpeaker => {
                let [r, g, b] = model.subtitle.speaker_rgb();
                Color::srgb(r, g, b)
            }
            Kind::TalkOption(i) => {
                if i == selected {
                    white()
                } else {
                    talk_blue()
                }
            }
            Kind::TalkNumber(i) => {
                if i == selected {
                    Color::srgb(1.0, 0.94, 0.7)
                } else {
                    wedge_ink()
                }
            }
            Kind::MenuRow(i) => {
                if model
                    .menu
                    .as_ref()
                    .and_then(|m| m.rows.get(i))
                    .is_some_and(|row| row.starts_with('>'))
                {
                    gold()
                } else {
                    white()
                }
            }
            Kind::PickerTitle | Kind::CreatorTitle => gold(),
            Kind::CreatorRow(i) => {
                if model
                    .creator
                    .as_ref()
                    .and_then(|c| c.rows.get(i))
                    .is_some_and(|row| row.starts_with('>'))
                {
                    gold()
                } else {
                    white()
                }
            }
            Kind::PickerRow(i) => {
                if model
                    .picker
                    .as_ref()
                    .and_then(|p| p.rows.get(i))
                    .is_some_and(|row| row.starts_with('>'))
                {
                    gold()
                } else {
                    white()
                }
            }
            _ => continue,
        };
        if c.0 != value {
            c.0 = value;
        }
    }

    for (part, mut font) in fonts.iter_mut() {
        let size = match part.0 {
            Kind::TalkSpeaker => 13.0 * model.subtitle.scale,
            Kind::TalkLine => 17.5 * model.subtitle.scale,
            _ => continue,
        };
        let size = FontSize::Px(size);
        if font.font_size != size {
            font.font_size = size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_show_one_decimal() {
        assert_eq!(seconds(0), "0.0");
        assert_eq!(seconds(1_500), "1.5");
        assert_eq!(seconds(60), "0.1");
    }

    #[test]
    fn a_point_maps_to_the_nearest_wedge() {
        assert_eq!(wheel_reply([100.0, -100.0], 6), Some(0));
        assert_eq!(wheel_reply([100.0, 0.0], 6), Some(1));
        assert_eq!(wheel_reply([100.0, 100.0], 6), Some(2));
        assert_eq!(wheel_reply([-100.0, -100.0], 6), Some(3));
        assert_eq!(wheel_reply([-100.0, 0.0], 6), Some(4));
        assert_eq!(wheel_reply([-100.0, 100.0], 6), Some(5));
        assert_eq!(wheel_reply([0.0, 0.0], 6), None);
        assert_eq!(wheel_reply([-100.0, 0.0], 3), None);
    }

    #[test]
    fn the_hud_scales_with_the_window() {
        assert_eq!(hud_scale(1280.0, 720.0), 1.0);
        assert_eq!(hud_scale(1920.0, 1080.0), 1.5);
        assert_eq!(hud_scale(3840.0, 2160.0), 3.0);
        assert_eq!(hud_scale(1280.0, 800.0), 1.0);
        assert_eq!(hud_scale(640.0, 360.0), 0.5);
    }

    #[test]
    fn a_profile_offset_scales_to_the_layout() {
        // 1920 by 1080 in the profile is 1280 by 720 on the HUD's own grid.
        assert!((profile_scale() - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn the_player_frame_lands_where_the_profile_says() {
        let element = swtor_world::ui::Element {
            name: "PlayerPortrait".to_string(),
            alignment: 8,
            x: -245.0,
            y: -41.0,
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            alpha: 100.0,
            enabled: true,
            numbers: Vec::new(),
        };
        // 342 profile pixels wide, so 228 on the layout's grid.
        let (left, bottom) = placed(&element, 228.0);
        // The anchor point is 715 across and 1039 down at 1920 by 1080; the
        // frame is centred on it and stands on the bottom edge.
        assert!((left - 362.667).abs() < 0.01, "{left}");
        assert!((bottom - 27.333).abs() < 0.01, "{bottom}");
    }

    #[test]
    fn bars_clamp() {
        assert_eq!(fill(-1.0), 0.0);
        assert_eq!(fill(0.5), 50.0);
        assert_eq!(fill(2.0), 100.0);
    }

    #[test]
    fn distance_is_metres() {
        assert_eq!(distance([0, 0, 0], [300, 400, 0]), 5.0);
        assert_eq!(distance([0, 0, 0], [0, 0, 0]), 0.0);
    }

    #[test]
    fn the_wheel_has_gold_wedges_a_blue_hub_and_clear_corners() {
        let sample = |six: bool, x: usize, y: usize| {
            let data = wheel_rgba(six);
            let i = (y * WHEEL_SIZE as usize + x) * 4;
            [data[i], data[i + 1], data[i + 2], data[i + 3]]
        };
        let gold = sample(false, 218, 128);
        assert!(gold[0] > 150 && gold[1] > 100 && gold[2] < 120, "{gold:?}");
        let hub = sample(false, 128, 128);
        assert!(hub[2] > hub[0], "{hub:?}");
        let crescent = sample(false, 30, 128);
        assert_eq!(crescent[3], 70, "{crescent:?}");
        assert_eq!(sample(false, 2, 2)[3], 0);
        // The far side is blue on a three-choice wheel, gold on a six.
        let far_short = sample(false, 38, 128);
        let far_six = sample(true, 38, 128);
        assert_eq!(far_short[3], 70, "{far_short:?}");
        assert!(far_six[0] > 150 && far_six[3] == 255, "{far_six:?}");
    }

    #[test]
    fn a_slot_reads_key_name_cost_and_time() {
        let slot = Slot {
            key: "1".into(),
            name: "strike".into(),
            cost: 3,
            cooldown: Some((1_500, 15_000)),
            state: SlotState::Cooling,
            suggested: false,
        };
        assert_eq!(seconds(slot.cooldown.unwrap().0), "1.5");
        assert_eq!(slot.cost, 3);
    }
}

/// The HUD's view of a conversation. `Talk` lives in the viewer library and
/// the HUD's types live here, so this is a trait the HUD crate adds to it.
pub trait TalkScene {
    fn scene(&self) -> Talk;
}

impl TalkScene for viewer::Talk {
    /// What the HUD's conversation panel needs, in the same shape.
    fn scene(&self) -> Talk {
        let line = |n: &fmt_swtor::cnv::Node| {
            self.lines
                .get(&n.id)
                .cloned()
                .unwrap_or_else(|| "(no line)".into())
        };
        let Some(n) = self.walk.node() else {
            return Talk {
                speaker: String::new(),
                line: "(the conversation has ended: Esc to close)".into(),
                choices: Vec::new(),
                selected: 0,
                hint: "Esc close".into(),
            };
        };
        let options = self.walk.options_for(&self.class, self.female);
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
        Talk {
            speaker,
            line: shown_line,
            selected: self.selected.min(choices.len().saturating_sub(1)),
            choices,
            hint,
        }
    }
}

/// The wheel labels are real buttons: hovering moves the focus and a click
/// picks the reply.
pub fn talk_pointer(
    mut game: ResMut<viewer::Game>,
    choices: Query<(&Interaction, &TalkChoice), Changed<Interaction>>,
    labels: Query<(&Interaction, &TalkChoice)>,
    wheel: Query<&RelativeCursorPosition, With<WheelArea>>,
    mouse: Res<ButtonInput<MouseButton>>,
) {
    let Some(t) = &mut game.talk else { return };
    if !t.wheel_visible() {
        return;
    }
    let count = t.walk.options_for(&t.class, t.female).len();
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
        if *interaction == Interaction::Pressed && t.walk.pick_for(&t.class, t.female, choice.0) {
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
        normalized.x * WHEEL_BOX[0] - WHEEL_HUB[0],
        normalized.y * WHEEL_BOX[1] - WHEEL_HUB[1],
    ];
    if let Some(i) = wheel_reply(offset, count) {
        t.selected = i;
        if mouse.just_pressed(MouseButton::Left) && t.walk.pick_for(&t.class, t.female, i) {
            t.walk.skip_silent_routing(&t.class, t.female);
            t.selected = 0;
        }
    }
}

/// Keep the HUD's proportions on any window shape. The layout is drawn for
/// 1280×720; `UiScale` scales its pixels without touching its anchors.
pub fn fit_ui(window: Query<&Window, With<PrimaryWindow>>, mut scale: ResMut<UiScale>) {
    let Ok(window) = window.single() else { return };
    let target = hud_scale(window.width(), window.height());
    if (scale.0 - target).abs() > 0.001 {
        scale.0 = target;
    }
}

/// The HUD crate's own systems. The program runs its HUD system after them.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct HudSet;

/// Puts the UI scaling and the conversation-choice clicks in the HUD stage.
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (fit_ui, talk_pointer)
                .chain()
                .in_set(viewer::Stage::Hud)
                .in_set(HudSet),
        );
    }
}
