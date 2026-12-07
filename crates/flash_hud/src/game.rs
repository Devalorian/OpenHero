//! What the HUD asks the game for, read from the install: the interface
//! movies and their pictures, the interface strings, the colour table and the
//! default window layout.
//!
//! Every interface movie is stored as `/resources/gfx/gfx_production/<name>.gfx`
//! and every picture as `/resources/gfx/gfx_production/bwa_uitexture_<n>.dds`.
//! The archives hash a lower-cased path, so a movie asked for as
//! `bwaui_textBox` is found the same as `bwaui_textbox`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::convert::{self, Picture};

/// The folder that holds the interface movies and their pictures.
const GFX: &str = "/resources/gfx/gfx_production";
/// Scaleform's shared font library, holding all 16 of SWTOR's vector fonts
/// (`SWTOREuro`, `Trajan Pro 3`, `Franklin Gothic`, `Atkinson Hyperlegible`,
/// `R6D8 Mod` and `Aurek-Besh`) as `DefineFont3` tags.
pub const FONT_LIBRARY: &str = "/resources/gfx/fonts/swtor_fonts.gfx";

/// The GUI colour table, a game object named `guiColorTablePrototype`. The
/// 2026 install keeps it in bucket 699; another patch may move it, so the
/// other buckets are searched when it is not there.
const COLOUR_TABLE: &str = "guiColorTablePrototype";
const COLOUR_BUCKET: &str = "/resources/systemgenerated/buckets/699.bkt";
/// Its two maps share keys: one holds each colour's name, the other its hex.
const COLOUR_NAMES: u64 = 0x4000_000c_060d_4ffe;
const COLOUR_VALUES: u64 = 0x4000_000c_075d_0177;

/// One value of a GUI profile, typed the way the profile file types it.
#[derive(Debug, Clone, PartialEq)]
pub enum OptionValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

/// One saved window setting: the window's bucket, the option and its value.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileOption {
    pub bucket: String,
    pub option: String,
    pub value: OptionValue,
}

pub struct GameData {
    install: Mutex<tor_vfs::Install>,
    language: Mutex<String>,
    pictures: Mutex<HashMap<String, Option<Arc<Picture>>>>,
    movies: Mutex<HashMap<String, Option<Arc<Vec<u8>>>>>,
    strings: Mutex<HashMap<String, Option<HashMap<u32, String>>>>,
    /// Pictures served to `BitmapData.loadBitmap`, by their `img://` address.
    images: Mutex<HashMap<String, Option<Arc<Image>>>>,
    /// Live host-supplied render targets (`img://rtt_*`), keyed by lowercase
    /// base address (before `:w,h`).
    dynamic_images: Mutex<HashMap<String, Arc<Image>>>,
    /// The abilities the host has put on the HUD, by the id it gave each.
    abilities: Mutex<HashMap<u32, Ability>>,
    /// Active buffs and debuffs shown in effect trays, by effect id.
    effects: Mutex<HashMap<u32, Effect>>,
    /// Active player and target cast bars, by HUD unit id, used to keep idle
    /// frame skipping at 60 fps while any cast bar is animating.
    casts: Mutex<HashMap<u32, Timer>>,
    /// Running cooldowns by timer id: when each ends, and its whole length.
    timers: Mutex<HashMap<u32, Timer>>,
    /// The player's global cooldown while it runs.
    gcd: Mutex<Option<Timer>>,
    /// Active missions shown in `MissionTracker` and `LogWindow`.
    missions: Mutex<Vec<crate::panels::MissionEntry>>,
    /// Active area metadata for `HudWorldMap`.
    map_info: Mutex<crate::panels::MapInfo>,
    /// Player summary tooltips for `CharacterSheet` and portrait level.
    char_sheet: Mutex<crate::panels::CharacterSheetInfo>,
    /// Items indexed by slot/item id for `as.GetsItem`.
    items: Mutex<HashMap<u32, crate::panels::ItemEntry>>,
    /// Currently equipped player gear (1-based slots `1..=15`) for `getsPlayerEquipmentSlots`.
    equipped_slots: Mutex<Vec<(u8, crate::panels::ItemEntry)>>,
    /// Codex categories and entries for `LogWindow` -> Codex tab.
    codex: Mutex<(
        Vec<crate::panels::CodexCategoryEntry>,
        Vec<crate::panels::CodexEntry>,
    )>,
    /// Available disciplines for the player's current class.
    disciplines: Mutex<Vec<crate::panels::DisciplineEntry>>,
    /// Currency tab entries for `getsGuiCurrency`.
    currencies: Mutex<Vec<crate::panels::CurrencyEntry>>,
    /// Ability window tabs for `getsAbilityTabNames` and `getsAbilityListByTab`.
    ability_tabs: Mutex<Vec<crate::panels::AbilityTabEntry>>,
}

/// Disk cache path for a converted `.swf`, keyed by converter version (`v1`),
/// movie stem, raw `.gfx` byte length, and 64-bit FNV-1a hash of the raw `.gfx`.
fn swf_cache_path(stem: &str, raw_gfx: &[u8]) -> Option<std::path::PathBuf> {
    if std::env::var("OPENHERO_NO_SWF_CACHE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")) {
        return None;
    }
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in raw_gfx {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Some(
        base.join("openhero")
            .join("swf-v1")
            .join(format!("{stem}_{}_{hash:016x}.swf", raw_gfx.len())),
    )
}

/// A running timer: when it ends, and its whole length in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timer {
    pub ends: std::time::Instant,
    pub duration: f64,
}

impl Timer {
    /// Seconds left, never below 0.
    pub fn remaining(&self) -> f64 {
        self.ends
            .saturating_duration_since(std::time::Instant::now())
            .as_secs_f64()
    }
}

/// One ability as the HUD asks about it via `as.GetsAbility`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ability {
    /// The icon's file name in `/resources/gfx/icons/`, without `.dds`,
    /// such as `forceleap`. It is the ability record's `ablIconSpec`.
    pub icon: String,
    /// The name shown in its tooltip.
    pub name: String,
    /// The tooltip body text from `str.abl` (variant 1).
    pub description: String,
    /// Required character level (`0` omits the level line).
    pub level: u32,
    /// Damage type label (for example `"Energy"` or `"Kinetic"`).
    pub damage_type: String,
    /// The global cooldown it triggers, in seconds; 0 when it is off the
    /// global cooldown. A slot shows the global cooldown's sweep only when
    /// this is above 0.
    pub gcd: f64,
    /// Cooldown duration in seconds (`0.0` when no cooldown).
    pub cooldown: f64,
    /// Charge recharge duration in seconds (`0.0` when not charged).
    pub cooldown_charge: f64,
    /// Minimum range in decameters (`10 m` units, matching `IconButtonIdAbility`).
    pub range_min: f64,
    /// Maximum range in decameters (`0.4` = `4 m`, `3.0` = `30 m`).
    pub range_max: f64,
    /// Energy cost (`0.0` when none).
    pub energy_cost: f64,
    /// Force / Focus cost (`0.0` when none).
    pub force_cost: f64,
    /// Action point cost (`0.0` when none).
    pub action_point_cost: f64,
    /// Whether this ability is passive.
    pub is_passive: bool,
    /// Cast activation time in seconds (`0.0` = instant).
    pub cast_time: f64,
    /// Channeled activation time in seconds (`0.0` = not channeled).
    pub channel_time: f64,
    /// Whether this ability is modal (stance / toggle).
    pub is_modal: bool,
    /// Whether this ability auto-casts.
    pub is_auto_cast: bool,
    /// Optional on-equip description line.
    pub on_equip: String,
    /// Whether this ability has proc glow visuals.
    pub has_effect_proc_visuals: bool,
}

/// One active buff or debuff as the HUD asks about it via `as.GetsEffect`.
#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    /// Icon file name in `/resources/gfx/icons/`, without `.dds`.
    pub icon: String,
    /// Display name shown in the effect tooltip title.
    pub name: String,
    /// Tooltip body text for the effect.
    pub description: String,
    /// Remaining duration timer for the effect's sweep and text.
    pub timer: Timer,
}

/// A picture for the HUD, in straight-alpha RGBA8.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl GameData {
    pub fn new(install: tor_vfs::Install) -> Arc<Self> {
        Arc::new(Self {
            install: Mutex::new(install),
            language: Mutex::new("en-us".into()),
            pictures: Mutex::default(),
            movies: Mutex::default(),
            strings: Mutex::default(),
            images: Mutex::default(),
            dynamic_images: Mutex::default(),
            abilities: Mutex::default(),
            effects: Mutex::default(),
            casts: Mutex::default(),
            timers: Mutex::default(),
            gcd: Mutex::default(),
            missions: Mutex::default(),
            map_info: Mutex::default(),
            char_sheet: Mutex::default(),
            items: Mutex::default(),
            equipped_slots: Mutex::default(),
            codex: Mutex::default(),
            disciplines: Mutex::default(),
            currencies: Mutex::default(),
            ability_tabs: Mutex::default(),
        })
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let install = self.install.lock().ok()?;
        install.read(path)?.ok().map(|bytes| bytes.into_owned())
    }

    /// A movie as SWF bytes, by the name or archive path a movie or the HUD's
    /// code asks for (`bwaui_menubar`, `bwaui_textBox.swf`, `ui_hud.gfx`,
    /// `gfxfontlib.swf`, `/gfx/gfx_production/bwaui_space_overlay.gfx`).
    /// Converted once and cached on disk keyed by raw `.gfx` length and hash.
    pub fn movie(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        let norm = name.replace('\\', "/");
        let file_name = norm.rsplit('/').next().unwrap_or(&norm);
        if file_name.eq_ignore_ascii_case("gfxfontlib.swf")
            || file_name.eq_ignore_ascii_case("swtor_fonts.gfx")
            || file_name.eq_ignore_ascii_case("swtor_fonts.swf")
        {
            if let Some(found) = self.movies.lock().ok()?.get("swtor_fonts") {
                return found.clone();
            }
            let font_swf = self.font_library().map(Arc::new);
            self.movies
                .lock()
                .ok()?
                .insert("swtor_fonts".to_string(), font_swf.clone());
            return font_swf;
        }
        let stem = file_name
            .trim_end_matches(".gfx")
            .trim_end_matches(".swf")
            .to_ascii_lowercase();
        if let Some(found) = self.movies.lock().ok()?.get(&stem) {
            return found.clone();
        }
        let full_candidate = if norm.starts_with("/resources/") {
            Some(norm.to_ascii_lowercase())
        } else if norm.starts_with("/gfx/") {
            Some(format!("/resources{}", norm.to_ascii_lowercase()))
        } else {
            None
        };
        let raw_bytes = full_candidate
            .as_deref()
            .and_then(|p| {
                let gfx_p = if let Some(s) = p.strip_suffix(".swf") {
                    format!("{s}.gfx")
                } else {
                    p.to_string()
                };
                self.read(&gfx_p)
            })
            .or_else(|| self.read(&format!("{GFX}/{stem}.gfx")));
        let converted = raw_bytes.and_then(|bytes| {
            let cache_path = swf_cache_path(&stem, &bytes);
            if let Some(path) = cache_path.as_ref()
                && let Ok(cached) = std::fs::read(path)
                && cached.len() >= 8
                && (&cached[..3] == b"FWS" || &cached[..3] == b"CWS")
            {
                return Some(Arc::new(cached));
            }
            match convert::convert(&bytes, |p| self.picture(p)) {
                Ok((swf, report)) => {
                    if !report.missing.is_empty() {
                        eprintln!("flash hud: {stem} lacks pictures {:?}", report.missing);
                    }
                    if let Some(path) = cache_path.as_ref() {
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        let tmp = path.with_extension("swf.tmp");
                        if std::fs::write(&tmp, &swf).is_ok() {
                            let _ = std::fs::rename(&tmp, path);
                        }
                    }
                    Some(Arc::new(swf))
                }
                Err(error) => {
                    eprintln!("flash hud: {stem} did not convert: {error}");
                    None
                }
            }
        });
        self.movies.lock().ok()?.insert(stem, converted.clone());
        converted
    }

    /// SWTOR's shared font library (`/resources/gfx/fonts/swtor_fonts.gfx`),
    /// converted to a plain SWF so Ruffle can register its `DefineFont3` tags.
    pub fn font_library(&self) -> Option<Vec<u8>> {
        let bytes = self.read(FONT_LIBRARY)?;
        match convert::convert(&bytes, |_| None) {
            Ok((swf, _)) => Some(swf),
            Err(error) => {
                eprintln!("flash hud: swtor_fonts did not convert: {error}");
                None
            }
        }
    }

    /// A texture sheet's pixels, by the file name a movie asks for.
    fn picture(&self, name: &str) -> Option<Arc<Picture>> {
        let name = name.to_ascii_lowercase();
        if let Some(found) = self.pictures.lock().ok()?.get(&name) {
            return found.clone();
        }
        let decoded = self
            .read(&format!("{GFX}/{name}"))
            .and_then(|bytes| decode_texture_rgba(&bytes, &name))
            .map(|d| {
                Arc::new(Picture {
                    width: d.width,
                    height: d.height,
                    rgba: d.rgba,
                })
            });
        self.pictures.lock().ok()?.insert(name, decoded.clone());
        decoded
    }

    /// Release decoded texture atlases and converted movie buffers once the
    /// initial HUD movies are loaded. Ability icons stay cached in `images`.
    pub fn clear_startup_caches(&self) {
        if let Ok(mut pictures) = self.pictures.lock() {
            pictures.clear();
            pictures.shrink_to_fit();
        }
        if let Ok(mut movies) = self.movies.lock() {
            movies.clear();
            movies.shrink_to_fit();
        }
    }

    /// Register or update a live host-rendered image for an `img://rtt_*`
    /// address (such as `"img://rtt_1001"`, `"img://rtt_uitarget"`,
    /// `"img://rtt_smallmap"`, or `"img://rtt_worldmap"`).
    pub fn set_dynamic_image(&self, address: &str, image: Image) {
        let normalized = normalize_image_key(address);
        if let Ok(mut dyn_imgs) = self.dynamic_images.lock() {
            dyn_imgs.insert(normalized, Arc::new(image));
        }
    }

    /// The picture for a Scaleform image address. The address
    /// `img://gfx/icons/forceleap.dds:62,62` is the file
    /// `/resources/gfx/icons/forceleap.dds`, scaled to 62 by 62 pixels. Live
    /// render targets (`img://rtt_...`) are served from `dynamic_images`, with
    /// built-in default dimensions for `rtt_worldmap` (1024x1024),
    /// `rtt_smallmap` (256x256), and `rtt_minimap` (256x256) when `:w,h` is
    /// omitted.
    pub fn image(&self, address: &str) -> Option<Arc<Image>> {
        let parsed = resolve_image_address(address)?;
        if parsed.is_render_target {
            let key = format!("img://{}", parsed.path);
            if let Some(img) = self.dynamic_images.lock().ok()?.get(&key).cloned() {
                let target_size = parsed
                    .explicit_size
                    .or_else(|| builtin_rtt_default_size(&parsed.path));
                if let Some((w, h)) = target_size
                    && w > 0
                    && h > 0
                    && (img.width != w || img.height != h)
                {
                    return Some(Arc::new(resize(&img, w, h)));
                }
                return Some(img);
            }
            return None;
        }
        if let Some(found) = self.images.lock().ok()?.get(address) {
            return found.clone();
        }
        let made = self.load_image_parsed(&parsed).map(Arc::new);
        self.images
            .lock()
            .ok()?
            .insert(address.to_string(), made.clone());
        made
    }

    /// Every `img://` address the HUD has asked for so far, with the size
    /// served, or `None` when nothing could be served. For checks and logs.
    pub fn asked_images(&self) -> Vec<(String, Option<(u32, u32)>)> {
        let Ok(images) = self.images.lock() else {
            return vec![];
        };
        let mut out: Vec<_> = images
            .iter()
            .map(|(k, v)| (k.clone(), v.as_ref().map(|i| (i.width, i.height))))
            .collect();
        out.sort();
        out
    }

    fn load_image_parsed(&self, parsed: &ParsedImageAddress) -> Option<Image> {
        if parsed.is_render_target {
            return None;
        }
        let bytes = self.read(&format!("/resources/{}", parsed.path))?;
        let image = decode_texture_rgba(&bytes, &parsed.path)?;
        let (w, h) = parsed.target_size;
        Some(if w > 0 && h > 0 && (w, h) != (image.width, image.height) {
            resize(&image, w, h)
        } else {
            image
        })
    }

    /// Put an ability on the HUD under `id`, the number the host sends in
    /// `onChangedQuickSlot`. The HUD then asks for its icon and name by it.
    pub fn set_ability(&self, id: u32, ability: Ability) {
        if let Ok(mut abilities) = self.abilities.lock() {
            abilities.insert(id, ability);
        }
    }

    /// Start, restart or end (`None`) the cooldown timer `id`. The HUD asks
    /// for its time left every frame while a slot shows it.
    pub fn set_timer(&self, id: u32, timer: Option<Timer>) {
        if let Ok(mut timers) = self.timers.lock() {
            match timer {
                Some(t) => {
                    timers.insert(id, t);
                }
                None => {
                    timers.remove(&id);
                }
            }
        }
    }

    /// The cooldown timer `id`, while it runs.
    pub fn timer(&self, id: u32) -> Option<Timer> {
        let t = *self.timers.lock().ok()?.get(&id)?;
        (t.remaining() > 0.0).then_some(t)
    }

    /// Start or end the player's global cooldown.
    pub fn set_gcd(&self, timer: Option<Timer>) {
        if let Ok(mut gcd) = self.gcd.lock() {
            *gcd = timer;
        }
    }

    /// The player's global cooldown, while it runs.
    pub fn gcd(&self) -> Option<Timer> {
        let t = (*self.gcd.lock().ok()?)?;
        (t.remaining() > 0.0).then_some(t)
    }

    pub fn set_missions(&self, missions: Vec<crate::panels::MissionEntry>) {
        if let Ok(mut guard) = self.missions.lock() {
            *guard = missions;
        }
    }

    pub fn missions(&self) -> Vec<crate::panels::MissionEntry> {
        self.missions
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn mission(&self, id: u32) -> Option<crate::panels::MissionEntry> {
        self.missions
            .lock()
            .ok()?
            .iter()
            .find(|m| m.id == id)
            .cloned()
    }

    pub fn set_map_info(&self, info: crate::panels::MapInfo) {
        if let Ok(mut guard) = self.map_info.lock() {
            *guard = info;
        }
    }

    pub fn map_info(&self) -> crate::panels::MapInfo {
        self.map_info
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_char_sheet(&self, info: crate::panels::CharacterSheetInfo) {
        if let Ok(mut guard) = self.char_sheet.lock() {
            *guard = info;
        }
    }

    pub fn char_sheet(&self) -> crate::panels::CharacterSheetInfo {
        self.char_sheet
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_item(&self, item: crate::panels::ItemEntry) {
        if let Ok(mut guard) = self.items.lock() {
            guard.insert(item.id, item);
        }
    }

    pub fn item(&self, id: u32) -> Option<crate::panels::ItemEntry> {
        self.items.lock().ok()?.get(&id).cloned()
    }

    pub fn set_equipped_slots(&self, slots: Vec<(u8, crate::panels::ItemEntry)>) {
        if let Ok(mut items) = self.items.lock() {
            for (_, it) in &slots {
                items.insert(it.id, it.clone());
            }
        }
        if let Ok(mut guard) = self.equipped_slots.lock() {
            *guard = slots;
        }
    }

    pub fn equipped_slots(&self) -> Vec<(u8, crate::panels::ItemEntry)> {
        self.equipped_slots
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_codex(
        &self,
        categories: Vec<crate::panels::CodexCategoryEntry>,
        entries: Vec<crate::panels::CodexEntry>,
    ) {
        if let Ok(mut guard) = self.codex.lock() {
            *guard = (categories, entries);
        }
    }

    pub fn codex(
        &self,
    ) -> (
        Vec<crate::panels::CodexCategoryEntry>,
        Vec<crate::panels::CodexEntry>,
    ) {
        self.codex.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_disciplines(&self, list: Vec<crate::panels::DisciplineEntry>) {
        if let Ok(mut guard) = self.disciplines.lock() {
            *guard = list;
        }
    }

    pub fn disciplines(&self) -> Vec<crate::panels::DisciplineEntry> {
        self.disciplines
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_currencies(&self, list: Vec<crate::panels::CurrencyEntry>) {
        if let Ok(mut guard) = self.currencies.lock() {
            *guard = list;
        }
    }

    pub fn currencies(&self) -> Vec<crate::panels::CurrencyEntry> {
        self.currencies
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_ability_tabs(&self, tabs: Vec<crate::panels::AbilityTabEntry>) {
        if let Ok(mut guard) = self.ability_tabs.lock() {
            *guard = tabs;
        }
    }

    pub fn ability_tabs(&self) -> Vec<crate::panels::AbilityTabEntry> {
        self.ability_tabs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// The ability the host put on the HUD under `id`.
    pub fn ability(&self, id: u32) -> Option<Ability> {
        self.abilities.lock().ok()?.get(&id).cloned()
    }

    /// Record or remove (`None`) an active effect for `as.GetsEffect`.
    pub fn set_effect(&self, id: u32, effect: Option<Effect>) {
        if let Ok(mut guard) = self.effects.lock() {
            match effect {
                Some(e) => {
                    guard.insert(id, e);
                }
                None => {
                    guard.remove(&id);
                }
            }
        }
    }

    /// Look up an active effect by `id`.
    pub fn effect(&self, id: u32) -> Option<Effect> {
        self.effects.lock().ok()?.get(&id).cloned()
    }

    /// Record or clear (`None`) an active cast timer for a HUD unit id.
    pub fn set_cast_timer(&self, unit_id: u32, timer: Option<Timer>) {
        if let Ok(mut guard) = self.casts.lock() {
            match timer {
                Some(t) => {
                    guard.insert(unit_id, t);
                }
                None => {
                    guard.remove(&unit_id);
                }
            }
        }
    }

    /// True when any cooldown, global cooldown, cast bar, or buff/debuff timer is actively counting down.
    pub fn has_active_timers(&self) -> bool {
        if self
            .gcd
            .lock()
            .ok()
            .and_then(|g| *g)
            .is_some_and(|t| t.remaining() > 0.0)
        {
            return true;
        }
        if self
            .timers
            .lock()
            .ok()
            .is_some_and(|m| m.values().any(|t| t.remaining() > 0.0))
        {
            return true;
        }
        if self
            .casts
            .lock()
            .ok()
            .is_some_and(|m| m.values().any(|t| t.remaining() > 0.0))
        {
            return true;
        }
        self.effects
            .lock()
            .ok()
            .is_some_and(|m| m.values().any(|e| e.timer.remaining() > 0.0))
    }

    /// Update the active UI localization language and clear cached string tables
    /// when the language changes.
    pub fn set_language(&self, lang: &str) {
        let lang = lang.trim();
        if lang.is_empty() {
            return;
        }
        let changed = if let Ok(mut cur) = self.language.lock() {
            if cur.eq_ignore_ascii_case(lang) {
                false
            } else {
                *cur = lang.to_string();
                true
            }
        } else {
            false
        };
        if changed && let Ok(mut strings) = self.strings.lock() {
            strings.clear();
        }
    }

    /// The active UI localization language code (such as `"en-us"`).
    pub fn language(&self) -> String {
        self.language
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "en-us".to_string())
    }

    /// An interface string: entry `id` of `str/gui/<table>.stb`. The GUI
    /// tables number their strings in the low half of each entry's id.
    pub fn string(&self, table: &str, id: u32) -> Option<String> {
        let table = table
            .strip_prefix("str.gui.")
            .unwrap_or(table)
            .to_ascii_lowercase();
        let lang = self.language().to_ascii_lowercase();
        let mut strings = self.strings.lock().ok()?;
        if !strings.contains_key(&table) {
            let path = format!(
                "/resources/{}/str/gui/{}.stb",
                lang,
                table.replace('.', "/")
            );
            let loaded = self.read(&path).and_then(|bytes| {
                let entries = fmt_swtor::stb::read(&bytes).ok()?;
                Some(
                    entries
                        .iter()
                        .map(|e| (e.id as u32, e.text.to_string()))
                        .collect::<HashMap<_, _>>(),
                )
            });
            strings.insert(table.clone(), loaded);
        }
        strings.get(&table)?.as_ref()?.get(&id).cloned()
    }

    /// Replace every `loc:<id>[:<table>][:u]` key in `text` with its string, as
    /// SWTOR's Scaleform translator does. Bare `loc:<id>` keys without a table
    /// name default to the `"scaleform"` string table. Returns `None` when
    /// there is no `loc:` prefix in `text`.
    pub fn translate(&self, text: &str) -> Option<String> {
        translate_with(text, |table, id| self.string(table, id))
    }

    /// The colour table as the HUD wants it: name, hex, name, hex.
    pub fn colour_table(&self) -> Vec<String> {
        let Some(fields) = self.colour_object() else {
            return Vec::new();
        };
        let map = |id: u64| -> HashMap<u64, String> {
            use fmt_swtor::gom::fields::Value;
            let Some(field) = fields.fields.iter().find(|f| f.id == id) else {
                return HashMap::new();
            };
            let Value::Map(entries) = &field.value else {
                return HashMap::new();
            };
            entries
                .iter()
                .filter_map(|(k, v)| match (k, v) {
                    (Value::Ref(k) | Value::Ref2(k), Value::Str(s)) => Some((*k, s.clone())),
                    _ => None,
                })
                .collect()
        };
        let names = map(COLOUR_NAMES);
        let values = map(COLOUR_VALUES);
        let mut pairs: Vec<(&String, &String)> = names
            .iter()
            .filter_map(|(k, name)| values.get(k).map(|v| (name, v)))
            .collect();
        pairs.sort();
        pairs
            .into_iter()
            .flat_map(|(n, v)| [n.clone(), v.clone()])
            .collect()
    }

    /// The colour table object's fields: bucket 699 first, then every bucket.
    fn colour_object(&self) -> Option<fmt_swtor::gom::fields::Fields> {
        let find = |bytes: &[u8]| {
            let nodes = fmt_swtor::gom::bucket::read(bytes).ok()?;
            nodes.iter().find(|n| n.name == COLOUR_TABLE)?.decode().ok()
        };
        if let Some(fields) = self.read(COLOUR_BUCKET).and_then(|b| find(&b)) {
            return Some(fields);
        }
        let install = self.install.lock().ok()?;
        for h in install.sweep_order() {
            if install
                .read_hash_prefix(h, 4)
                .and_then(Result::ok)
                .as_deref()
                != Some(b"PBUK")
            {
                continue;
            }
            if let Some(Ok(bytes)) = install.read_hash(h)
                && let Some(fields) = find(&bytes)
            {
                return Some(fields);
            }
        }
        None
    }

    /// Raw XML text for a shipped GUI profile from `/resources/gfx/profiles/<name>.xml`.
    pub fn profile_raw(&self, name: &str) -> Option<String> {
        let stem = name
            .trim()
            .strip_suffix(".xml")
            .or_else(|| name.trim().strip_suffix(".XML"))
            .unwrap_or(name.trim());
        self.read(&format!("/resources/gfx/profiles/{stem}.xml"))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// A GUI profile from `/resources/gfx/profiles/<name>.xml`, such as
    /// `default`: every window's anchor, offsets, scale and switches.
    pub fn profile(&self, name: &str) -> Vec<ProfileOption> {
        self.profile_raw(name)
            .map(|xml| parse_profile(&xml))
            .unwrap_or_default()
    }

    /// Read SWTOR's six nameplate configuration values from discovered
    /// `client_settings.ini` when present, falling back to defaults.
    pub fn nameplate_config(&self) -> crate::nameplates::NameplateConfig {
        let mut cfg = crate::nameplates::NameplateConfig::default();
        let Some(root) = self.install_root() else {
            return cfg;
        };
        if let Some(settings_dir) = find_swtor_settings_dir(&root)
            && let Ok(text) = std::fs::read_to_string(settings_dir.join("client_settings.ini"))
        {
            for line in text.lines() {
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                let Ok(val) = v.trim().parse::<f32>() else {
                    continue;
                };
                if !val.is_finite() {
                    continue;
                }
                match k.trim() {
                    "NameplateMinimumDistance" => cfg.minimum_distance = val.max(0.0),
                    "NameplateMaximumDistance" => cfg.maximum_distance = val.max(1.0),
                    "NameplateMinimumScale" => cfg.minimum_scale = val.clamp(0.1, 3.0),
                    "NameplateMaximumScale" => cfg.maximum_scale = val.clamp(0.1, 3.0),
                    "NameplateScaleModifier" => cfg.scale_modifier = val.clamp(0.1, 3.0),
                    "NameplateDepth" => cfg.depth = val,
                    _ => {}
                }
            }
        }
        cfg
    }

    /// Shipped GUI profiles listed in `/resources/gfx/profiles/defaultProfiles.xml`
    /// as `(display_name, file_stem)` pairs, falling back to `[("Default", "default")]`.
    pub fn default_profiles(&self) -> Vec<(String, String)> {
        if let Some(bytes) = self.read("/resources/gfx/profiles/defaultProfiles.xml")
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            let parsed = parse_default_profiles_xml(text);
            if !parsed.is_empty() {
                return parsed;
            }
        }
        vec![("Default".to_string(), "default".to_string())]
    }

    /// Shipped GUI profile version migrations from
    /// `/resources/gfx/profiles/gui_profile_versions.xml`.
    pub fn profile_versions(&self) -> Vec<ProfileVersionMigration> {
        if let Some(bytes) = self.read("/resources/gfx/profiles/gui_profile_versions.xml")
            && let Ok(text) = std::str::from_utf8(&bytes)
        {
            return parse_profile_versions_xml(text);
        }
        Vec::new()
    }

    /// Highest GUI profile version declared in `gui_profile_versions.xml`,
    /// defaulting to `5`.
    pub fn latest_profile_version(&self) -> u32 {
        self.profile_versions()
            .iter()
            .map(|m| m.version)
            .max()
            .unwrap_or(5)
    }

    pub fn install_root(&self) -> Option<std::path::PathBuf> {
        self.install.lock().ok().map(|i| i.root.clone())
    }
}

/// One saved SWTOR GUI profile XML found in the user's SWTOR settings folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedProfile {
    pub name: String,
    pub path: std::path::PathBuf,
}

/// Locate SWTOR's `settings` directory (containing `GUIProfiles/` and
/// `client_settings.ini`) on this machine.
pub fn find_swtor_settings_dir(install_root: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Some(steamapps) = install_root.parent().and_then(|p| p.parent()) {
        candidates.push(steamapps.join(
            "compatdata/1286830/pfx/drive_c/users/steamuser/AppData/Local/SWTOR/swtor/settings",
        ));
    }
    if let Ok(home) = std::env::var("HOME") {
        let h = std::path::PathBuf::from(home);
        candidates.push(h.join(
            ".local/share/Steam/steamapps/compatdata/1286830/pfx/drive_c/users/steamuser/AppData/Local/SWTOR/swtor/settings",
        ));
        candidates.push(h.join(
            ".steam/steam/steamapps/compatdata/1286830/pfx/drive_c/users/steamuser/AppData/Local/SWTOR/swtor/settings",
        ));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(std::path::PathBuf::from(local).join("SWTOR/swtor/settings"));
    }
    candidates.into_iter().find(|p| p.join("GUIProfiles").is_dir())
}

/// Finds SWTOR's `GUIProfiles` XMLs and the active `GUI_Current_Profile` from
/// `he3000_*_PlayerGUIState.ini` on this machine.
pub fn discover_profiles(install_root: &std::path::Path) -> (Vec<SavedProfile>, Option<String>) {
    let Some(settings) = find_swtor_settings_dir(install_root) else {
        return (Vec::new(), None);
    };

    let mut profiles = Vec::new();
    if let Ok(entries) = std::fs::read_dir(settings.join("GUIProfiles")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("xml")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            {
                profiles.push(SavedProfile {
                    name: stem.to_string(),
                    path,
                });
            }
        }
    }
    profiles.sort_by(|a, b| a.name.cmp(&b.name));

    let mut current: Option<(std::time::SystemTime, String)> = None;
    if let Ok(entries) = std::fs::read_dir(&settings) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !fname.ends_with("_PlayerGUIState.ini") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(val) = text.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim() == "GUI_Current_Profile").then(|| v.trim().to_string())
            }) else {
                continue;
            };
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            if current.as_ref().is_none_or(|(t, _)| mtime > *t) {
                current = Some((mtime, val));
            }
        }
    }

    (profiles, current.map(|(_, name)| name))
}

/// Read a profile file. It is two levels deep: a bucket element per window,
/// holding one element per option with `Type` (2 a switch, 3 a number) and
/// `Value` attributes.
pub fn parse_profile(xml: &str) -> Vec<ProfileOption> {
    let mut out = Vec::new();
    let mut bucket: Option<String> = None;
    let mut depth = 0usize;
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let element = &rest[..close];
        rest = &rest[close + 1..];
        if element.starts_with('?') || element.starts_with('!') {
            continue;
        }
        if let Some(_end) = element.strip_prefix('/') {
            depth = depth.saturating_sub(1);
            if depth == 1 {
                bucket = None;
            }
            continue;
        }
        let self_closing = element.ends_with('/');
        let element = element.trim_end_matches('/').trim();
        let tag = element.split_whitespace().next().unwrap_or("");
        if depth == 1 && !self_closing {
            bucket = Some(tag.to_string());
        }
        if depth == 2
            && let Some(bucket) = &bucket
        {
            let attribute = |name: &str| {
                let key = format!("{name}=\"");
                let at = element.find(&key)? + key.len();
                let end = element[at..].find('"')?;
                Some(element[at..at + end].to_string())
            };
            if let (Some(kind), Some(value)) = (attribute("Type"), attribute("Value")) {
                let value = match kind.as_str() {
                    "1" | "3" => OptionValue::Number(value.parse().unwrap_or(0.0)),
                    "2" => OptionValue::Bool(
                        value != "0"
                            && !value.eq_ignore_ascii_case("false")
                            && !value.is_empty(),
                    ),
                    _ => OptionValue::Text(value),
                };
                out.push(ProfileOption {
                    bucket: bucket.clone(),
                    option: tag.to_string(),
                    value,
                });
            }
        }
        if !self_closing {
            depth += 1;
        }
    }
    out
}

/// Kind of change inside a `<GUIProfileVersion>` block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationKind {
    Add,
    Modify,
}

/// One option-level migration entry from `/gfx/profiles/gui_profile_versions.xml`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileMigrationOp {
    pub kind: MigrationKind,
    pub option: ProfileOption,
    pub required_change_value: Option<String>,
}

/// All migration entries for one `<GUIProfileVersion Version="N">`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileVersionMigration {
    pub version: u32,
    pub ops: Vec<ProfileMigrationOp>,
}

fn xml_attr(element: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let at = element.find(&key)? + key.len();
    let end = element[at..].find('"')?;
    Some(element[at..at + end].to_string())
}

/// Parse the `Version` attribute from `<GUIProfile Version="N">`, defaulting to `1`.
pub fn parse_profile_version_number(xml: &str) -> u32 {
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let element = rest[..close].trim();
        rest = &rest[close + 1..];
        if element.starts_with("GUIProfile")
            && !element.starts_with("GUIProfileVersions")
            && !element.starts_with("GUIProfiles")
        {
            return xml_attr(element, "Version")
                .and_then(|v| v.trim().parse::<u32>().ok())
                .unwrap_or(1);
        }
    }
    1
}

/// Parse `/gfx/profiles/gui_profile_versions.xml` into versioned migration steps
/// sorted ascending by version number.
pub fn parse_profile_versions_xml(xml: &str) -> Vec<ProfileVersionMigration> {
    let mut out: Vec<ProfileVersionMigration> = Vec::new();
    let mut current_version: Option<u32> = None;
    let mut current_ops: Vec<ProfileMigrationOp> = Vec::new();
    let mut current_kind: Option<MigrationKind> = None;
    let mut current_bucket: Option<String> = None;
    let mut depth = 0usize;
    let mut rest = xml;

    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let raw = &rest[..close];
        rest = &rest[close + 1..];
        if raw.starts_with('?') || raw.starts_with('!') {
            continue;
        }
        if raw.starts_with('/') {
            depth = depth.saturating_sub(1);
            match depth {
                1 => {
                    if let Some(ver) = current_version.take() {
                        out.push(ProfileVersionMigration {
                            version: ver,
                            ops: std::mem::take(&mut current_ops),
                        });
                    }
                    current_kind = None;
                    current_bucket = None;
                }
                2 => {
                    current_kind = None;
                    current_bucket = None;
                }
                3 => {
                    current_bucket = None;
                }
                _ => {}
            }
            continue;
        }
        let self_closing = raw.trim_end().ends_with('/');
        let element = raw.trim_end_matches('/').trim();
        let tag = element.split_whitespace().next().unwrap_or("");
        match depth {
            1 if !self_closing && (tag == "GUIProfileVersion" || tag == "Version") => {
                current_version = xml_attr(element, "Version")
                    .and_then(|v| v.trim().parse::<u32>().ok());
                current_ops.clear();
            }
            2 if !self_closing && current_version.is_some() => {
                let kind = xml_attr(element, "Type");
                current_kind = match (tag, kind.as_deref()) {
                    ("Add", _) | (_, Some("1")) => Some(MigrationKind::Add),
                    ("Modify", _) | (_, Some("2")) => Some(MigrationKind::Modify),
                    _ => None,
                };
            }
            3 if !self_closing && current_kind.is_some() => {
                current_bucket = Some(tag.to_string());
            }
            4 if current_kind.is_some() => {
                if let (Some(kind), Some(bucket), Some(ty), Some(value)) = (
                    current_kind,
                    current_bucket.as_ref(),
                    xml_attr(element, "Type"),
                    xml_attr(element, "Value"),
                ) {
                    let parsed_val = match ty.as_str() {
                        "1" | "3" => OptionValue::Number(value.parse().unwrap_or(0.0)),
                        "2" => OptionValue::Bool(
                            value != "0"
                                && !value.eq_ignore_ascii_case("false")
                                && !value.is_empty(),
                        ),
                        _ => OptionValue::Text(value),
                    };
                    current_ops.push(ProfileMigrationOp {
                        kind,
                        option: ProfileOption {
                            bucket: bucket.clone(),
                            option: tag.to_string(),
                            value: parsed_val,
                        },
                        required_change_value: xml_attr(element, "RequiredChangeValue"),
                    });
                }
            }
            _ => {}
        }
        if !self_closing {
            depth += 1;
        }
    }
    out.sort_by_key(|m| m.version);
    out
}

fn option_matches_required(value: &OptionValue, required: &str) -> bool {
    match value {
        OptionValue::Bool(b) => {
            let req_bool =
                required != "0" && !required.eq_ignore_ascii_case("false") && !required.is_empty();
            *b == req_bool
        }
        OptionValue::Number(n) => required
            .trim()
            .parse::<f64>()
            .is_ok_and(|r| (*n - r).abs() < 1e-4),
        OptionValue::Text(t) => t.eq_ignore_ascii_case(required.trim()),
    }
}

/// Apply all profile migrations with `migration.version > profile_version`
/// in ascending order, returning the resulting profile version.
pub fn migrate_profile_options(
    profile_version: u32,
    options: &mut Vec<ProfileOption>,
    migrations: &[ProfileVersionMigration],
) -> u32 {
    let mut version = profile_version;
    for migration in migrations {
        if migration.version <= profile_version {
            continue;
        }
        for op in &migration.ops {
            let existing = options.iter_mut().find(|o| {
                o.bucket.eq_ignore_ascii_case(&op.option.bucket)
                    && o.option.eq_ignore_ascii_case(&op.option.option)
            });
            match op.kind {
                MigrationKind::Add => {
                    if existing.is_none() {
                        options.push(op.option.clone());
                    }
                }
                MigrationKind::Modify => match existing {
                    Some(slot) => {
                        let allowed = op
                            .required_change_value
                            .as_deref()
                            .is_none_or(|req| option_matches_required(&slot.value, req));
                        if allowed {
                            slot.value = op.option.value.clone();
                        }
                    }
                    None => {
                        if op.required_change_value.is_none() {
                            options.push(op.option.clone());
                        }
                    }
                },
            }
        }
        version = version.max(migration.version);
    }
    version
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_gives_each_window_option_with_its_type() {
        let xml = r#"<GUIProfile Version="5">
	<PlayerPortrait>
		<anchorXOffset Type="3" Value="-245.000000" />
		<enabled Type="2" Value="1" />
	</PlayerPortrait>
	<MiniMap>
		<enabled Type="2" Value="0" />
	</MiniMap>
</GUIProfile>"#;
        let options = parse_profile(xml);
        assert_eq!(
            options,
            vec![
                ProfileOption {
                    bucket: "PlayerPortrait".into(),
                    option: "anchorXOffset".into(),
                    value: OptionValue::Number(-245.0),
                },
                ProfileOption {
                    bucket: "PlayerPortrait".into(),
                    option: "enabled".into(),
                    value: OptionValue::Bool(true),
                },
                ProfileOption {
                    bucket: "MiniMap".into(),
                    option: "enabled".into(),
                    value: OptionValue::Bool(false),
                },
            ]
        );
    }

    #[test]
    fn migrates_older_profile_versions_without_clobbering_existing_adds() {
        let versions_xml = r#"
<GUIProfileVersions>
  <GUIProfileVersion Version="2">
    <Add Type="1">
      <MiniMap>
        <mapzoom Type="3" Value="1.0" />
        <newFlag Type="2" Value="1" />
      </MiniMap>
    </Add>
    <Modify Type="2">
      <Global>
        <EnableMovableWindows Type="2" Value="1" />
      </Global>
      <MissionTracker>
        <FontSize Type="3" Value="16.0" RequiredChangeValue="12.0" />
      </MissionTracker>
    </Modify>
  </GUIProfileVersion>
</GUIProfileVersions>"#;
        let profile_xml = r#"<GUIProfile Version="1">
  <MiniMap>
    <mapzoom Type="3" Value="2.5" />
  </MiniMap>
  <Global>
    <EnableMovableWindows Type="2" Value="0" />
  </Global>
  <MissionTracker>
    <FontSize Type="3" Value="18.0" />
  </MissionTracker>
</GUIProfile>"#;
        assert_eq!(parse_profile_version_number(profile_xml), 1);
        let migrations = parse_profile_versions_xml(versions_xml);
        let mut opts = parse_profile(profile_xml);
        let new_ver = migrate_profile_options(1, &mut opts, &migrations);
        assert_eq!(new_ver, 2);
        // Existing `mapzoom` is preserved by `<Add>`, while missing `newFlag` is added.
        assert!(opts.contains(&ProfileOption {
            bucket: "MiniMap".into(),
            option: "mapzoom".into(),
            value: OptionValue::Number(2.5),
        }));
        assert!(opts.contains(&ProfileOption {
            bucket: "MiniMap".into(),
            option: "newFlag".into(),
            value: OptionValue::Bool(true),
        }));
        // Unconditional `<Modify>` updates `EnableMovableWindows`.
        assert!(opts.contains(&ProfileOption {
            bucket: "Global".into(),
            option: "EnableMovableWindows".into(),
            value: OptionValue::Bool(true),
        }));
        // `RequiredChangeValue="12.0"` did not match `18.0`, so `FontSize` stays `18.0`.
        assert!(opts.contains(&ProfileOption {
            bucket: "MissionTracker".into(),
            option: "FontSize".into(),
            value: OptionValue::Number(18.0),
        }));
    }
}

/// Default dimensions (in pixels) for `img://` URLs that omit `:<w>,<h>`.
pub const DEFAULT_IMAGE_SIZE: (u32, u32) = (52, 52);

/// Built-in Scaleform render target default dimensions when `:<w>,<h>` is
/// omitted from the `img://` URL.
pub fn builtin_rtt_default_size(normalized_path: &str) -> Option<(u32, u32)> {
    match normalized_path {
        "rtt_worldmap" => Some((1024, 1024)),
        "rtt_smallmap" | "rtt_minimap" => Some((256, 256)),
        _ => None,
    }
}

/// Parsed `img://<path>[:<width>,<height>]` address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedImageAddress {
    /// Normalized lowercase path with forward slashes and no leading `/`.
    pub path: String,
    /// Explicit dimensions supplied by `:<width>,<height>`, when valid.
    pub explicit_size: Option<(u32, u32)>,
    /// Effective Scaleform target dimensions (explicit size, built-in RTT
    /// default size, or [`DEFAULT_IMAGE_SIZE`]).
    pub target_size: (u32, u32),
    /// Whether the path resolves as a dynamic engine render target (`rtt_*`).
    pub is_render_target: bool,
}

pub(crate) fn normalize_image_key(address: &str) -> String {
    let rest = address.strip_prefix("img://").unwrap_or(address);
    let base = match rest.rsplit_once(':') {
        Some((path, size)) if size.contains(',') => path,
        _ => rest,
    };
    let trimmed = base
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase();
    format!("img://{trimmed}")
}

/// Parse an `img://<path>[:<width>,<height>]` URL into its normalized path,
/// optional explicit size, Scaleform target size, and render-target flag.
pub fn resolve_image_address(address: &str) -> Option<ParsedImageAddress> {
    let rest = address.strip_prefix("img://")?;
    let (raw_path, explicit_size) = match rest.rsplit_once(':') {
        Some((path, size)) if size.contains(',') => {
            let (w, h) = size.split_once(',')?;
            let w = w
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)?
                .round() as u32;
            let h = h
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)?
                .round() as u32;
            (
                path,
                (w > 0 && h > 0 && w <= 4096 && h <= 4096).then_some((w, h)),
            )
        }
        _ => (rest, None),
    };
    let path = raw_path
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_ascii_lowercase();
    if path.is_empty() {
        return None;
    }
    let builtin_size = builtin_rtt_default_size(&path);
    let is_render_target = builtin_size.is_some() || path.starts_with("rtt_");
    let target_size = explicit_size
        .or(builtin_size)
        .unwrap_or(DEFAULT_IMAGE_SIZE);
    Some(ParsedImageAddress {
        path,
        explicit_size,
        target_size,
        is_render_target,
    })
}

/// Split a Scaleform image address into its path under `/resources/` and
/// its size: `img://gfx/icons/a.dds:62,62` is `gfx/icons/a.dds` at 62 by 62.
/// The path is lower-cased, as the archives hash it.
pub fn parse_image_address(address: &str) -> Option<(String, Option<(u32, u32)>)> {
    let parsed = resolve_image_address(address)?;
    Some((parsed.path, parsed.explicit_size))
}

/// Scale a picture to `width` by `height` with bilinear filtering. Colour
/// is weighted by alpha, so a transparent edge does not bleed dark.
pub fn resize(image: &Image, width: u32, height: u32) -> Image {
    let (sw, sh) = (image.width as usize, image.height as usize);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    if sw == 0 || sh == 0 {
        return Image {
            width,
            height,
            rgba,
        };
    }
    let texel = |x: usize, y: usize| -> [f32; 4] {
        let i = (y * sw + x) * 4;
        let a = f32::from(image.rgba[i + 3]) / 255.0;
        [
            f32::from(image.rgba[i]) * a,
            f32::from(image.rgba[i + 1]) * a,
            f32::from(image.rgba[i + 2]) * a,
            a,
        ]
    };
    for y in 0..height as usize {
        let fy = ((y as f32 + 0.5) * sh as f32 / height as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..width as usize {
            let fx =
                ((x as f32 + 0.5) * sw as f32 / width as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(sw - 1);
            let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
            let mut out = [0f32; 4];
            for k in 0..4 {
                let top = a[k] + (b[k] - a[k]) * tx;
                let bottom = c[k] + (d[k] - c[k]) * tx;
                out[k] = top + (bottom - top) * ty;
            }
            let o = (y * width as usize + x) * 4;
            let alpha = out[3];
            for k in 0..3 {
                rgba[o + k] = if alpha > 0.0 {
                    (out[k] / alpha).round().clamp(0.0, 255.0) as u8
                } else {
                    0
                };
            }
            rgba[o + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    Image {
        width,
        height,
        rgba,
    }
}

/// Replace every `loc:<id>[:<table>][:u]` key in `text` using `lookup`.
/// Keys that omit `:<table>` default to the `"scaleform"` string table.
fn translate_with(
    text: &str,
    mut lookup: impl FnMut(&str, u32) -> Option<String>,
) -> Option<String> {
    if !text.contains("loc:") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("loc:") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 4..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        let after = &tail[digits..];
        if digits > 0
            && let Ok(id) = tail[..digits].parse::<u32>()
        {
            let (table, consumed_table) = if after.starts_with(':') {
                let name_len = after[1..]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.')
                    .count();
                let candidate = &after[1..1 + name_len];
                if candidate.is_empty() || candidate == "u" || candidate == "l" {
                    ("scaleform", 0)
                } else {
                    (candidate, 1 + name_len)
                }
            } else {
                ("scaleform", 0)
            };
            if let Some(found) = lookup(table, id) {
                let mut consumed = consumed_table;
                if after[consumed..].starts_with(":u") {
                    out.push_str(&found.to_uppercase());
                    consumed += 2;
                } else if after[consumed..].starts_with(":l") {
                    out.push_str(&found.to_lowercase());
                    consumed += 2;
                } else {
                    out.push_str(&found);
                }
                rest = &after[consumed..];
                continue;
            }
        }
        out.push_str("loc:");
        rest = tail;
    }
    out.push_str(rest);
    Some(out)
}

/// Decode a `.dds`, `.tga`, or `.pvr` texture into RGBA8 [`Image`] pixels.
fn decode_texture_rgba(bytes: &[u8], path: &str) -> Option<Image> {
    if path.ends_with(".tga") {
        if let Some(img) = decode_tga(bytes) {
            return Some(img);
        }
    }
    if path.ends_with(".pvr") {
        if let Some(img) = decode_pvr(bytes) {
            return Some(img);
        }
    }
    if let Ok(decoded) = fmt_swtor::dds::read(bytes) {
        return Some(Image {
            width: decoded.width,
            height: decoded.height,
            rgba: decoded.rgba,
        });
    }
    decode_tga(bytes).or_else(|| decode_pvr(bytes))
}

/// Decode an uncompressed PowerVR (`.pvr`) v2 or v3 texture (RGBA8888,
/// BGRA8888, RGB888, or L8) into RGBA8 pixels.
pub fn decode_pvr(bytes: &[u8]) -> Option<Image> {
    if bytes.len() < 52 {
        return None;
    }
    // PVR v3 magic: `0x03525650` ("PVR\x03" little-endian).
    let version = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if version == 0x0352_5650 {
        let pixel_format = u64::from_le_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        let height = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
        let width = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
        let meta_size = u32::from_le_bytes([bytes[48], bytes[49], bytes[50], bytes[51]]) as usize;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return None;
        }
        let data_start = 52usize.checked_add(meta_size)?;
        let pixel_count = (width as usize).checked_mul(height as usize)?;
        let mut rgba = vec![0u8; pixel_count.checked_mul(4)?];
        // PVR v3 uncompressed channel encoding: low 32 bits = 4 channel ASCII bytes,
        // high 32 bits = 4 channel bit depths.
        let ch = pixel_format.to_le_bytes();
        let channels = &ch[0..4];
        let bits = &ch[4..8];
        if channels == b"rgba" && bits == [8, 8, 8, 8] {
            let end = data_start.checked_add(pixel_count * 4)?;
            if end > bytes.len() {
                return None;
            }
            rgba.copy_from_slice(&bytes[data_start..end]);
            return Some(Image { width, height, rgba });
        }
        if channels == b"bgra" && bits == [8, 8, 8, 8] {
            let end = data_start.checked_add(pixel_count * 4)?;
            if end > bytes.len() {
                return None;
            }
            for (i, p) in bytes[data_start..end].chunks_exact(4).enumerate() {
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
            return Some(Image { width, height, rgba });
        }
        if channels == b"rgb\0" && bits == [8, 8, 8, 0] {
            let end = data_start.checked_add(pixel_count * 3)?;
            if end > bytes.len() {
                return None;
            }
            for (i, p) in bytes[data_start..end].chunks_exact(3).enumerate() {
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[p[0], p[1], p[2], 255]);
            }
            return Some(Image { width, height, rgba });
        }
        if channels == b"l\0\0\0" && bits == [8, 0, 0, 0] {
            let end = data_start.checked_add(pixel_count)?;
            if end > bytes.len() {
                return None;
            }
            for (i, &l) in bytes[data_start..end].iter().enumerate() {
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[l, l, l, 255]);
            }
            return Some(Image { width, height, rgba });
        }
        return None;
    }
    // PVR v2 header: 52 bytes, magic "PVR!" at offset 44.
    if version == 52 && &bytes[44..48] == b"PVR!" {
        let height = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let width = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let flags = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let pixel_type = flags & 0xff;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return None;
        }
        let pixel_count = (width as usize).checked_mul(height as usize)?;
        let mut rgba = vec![0u8; pixel_count.checked_mul(4)?];
        let data = &bytes[52..];
        match pixel_type {
            // OGL_RGBA_8888 (0x12)
            0x12 => {
                if data.len() < pixel_count * 4 {
                    return None;
                }
                rgba.copy_from_slice(&data[..pixel_count * 4]);
                return Some(Image { width, height, rgba });
            }
            // OGL_RGB_888 (0x15)
            0x15 => {
                if data.len() < pixel_count * 3 {
                    return None;
                }
                for (i, p) in data[..pixel_count * 3].chunks_exact(3).enumerate() {
                    rgba[i * 4..i * 4 + 4].copy_from_slice(&[p[0], p[1], p[2], 255]);
                }
                return Some(Image { width, height, rgba });
            }
            // OGL_I_8 (0x16)
            0x16 => {
                if data.len() < pixel_count {
                    return None;
                }
                for (i, &l) in data[..pixel_count].iter().enumerate() {
                    rgba[i * 4..i * 4 + 4].copy_from_slice(&[l, l, l, 255]);
                }
                return Some(Image { width, height, rgba });
            }
            // OGL_BGRA_8888 (0x1A)
            0x1A => {
                if data.len() < pixel_count * 4 {
                    return None;
                }
                for (i, p) in data[..pixel_count * 4].chunks_exact(4).enumerate() {
                    rgba[i * 4..i * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
                return Some(Image { width, height, rgba });
            }
            _ => return None,
        }
    }
    None
}

/// Decode an uncompressed or RLE true-color (24/32-bit) or grayscale (8-bit)
/// TGA image into top-down RGBA8 pixels.
pub fn decode_tga(bytes: &[u8]) -> Option<Image> {
    if bytes.len() < 18 {
        return None;
    }
    let id_len = bytes[0] as usize;
    let color_map_type = bytes[1];
    let image_type = bytes[2];
    if color_map_type != 0 {
        return None;
    }
    let width = u16::from_le_bytes([bytes[12], bytes[13]]) as u32;
    let height = u16::from_le_bytes([bytes[14], bytes[15]]) as u32;
    let bpp = bytes[16];
    let descriptor = bytes[17];
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let is_rle = matches!(image_type, 10 | 11);
    let is_gray = matches!(image_type, 3 | 11);
    let is_rgb = matches!(image_type, 2 | 10);
    if !is_gray && !is_rgb {
        return None;
    }
    let bytes_per_pixel = match (is_gray, bpp) {
        (true, 8) => 1usize,
        (false, 24) => 3usize,
        (false, 32) => 4usize,
        _ => return None,
    };
    let mut cur = 18usize.checked_add(id_len)?;
    if cur > bytes.len() {
        return None;
    }
    let total_pixels = (width as usize).checked_mul(height as usize)?;
    let mut raw = vec![0u8; total_pixels.checked_mul(4)?];

    let read_pixel = |slice: &[u8]| -> [u8; 4] {
        match bytes_per_pixel {
            1 => [slice[0], slice[0], slice[0], 255],
            3 => [slice[2], slice[1], slice[0], 255],
            _ => [slice[2], slice[1], slice[0], slice[3]],
        }
    };

    let mut px = 0usize;
    if !is_rle {
        let needed = total_pixels.checked_mul(bytes_per_pixel)?;
        if cur.checked_add(needed)? > bytes.len() {
            return None;
        }
        while px < total_pixels {
            let p = read_pixel(&bytes[cur..cur + bytes_per_pixel]);
            raw[px * 4..px * 4 + 4].copy_from_slice(&p);
            cur += bytes_per_pixel;
            px += 1;
        }
    } else {
        while px < total_pixels {
            if cur >= bytes.len() {
                return None;
            }
            let header = bytes[cur];
            cur += 1;
            let count = ((header & 0x7f) as usize) + 1;
            if px + count > total_pixels {
                return None;
            }
            if header & 0x80 != 0 {
                if cur + bytes_per_pixel > bytes.len() {
                    return None;
                }
                let p = read_pixel(&bytes[cur..cur + bytes_per_pixel]);
                cur += bytes_per_pixel;
                for _ in 0..count {
                    raw[px * 4..px * 4 + 4].copy_from_slice(&p);
                    px += 1;
                }
            } else {
                let needed = count * bytes_per_pixel;
                if cur + needed > bytes.len() {
                    return None;
                }
                for _ in 0..count {
                    let p = read_pixel(&bytes[cur..cur + bytes_per_pixel]);
                    raw[px * 4..px * 4 + 4].copy_from_slice(&p);
                    cur += bytes_per_pixel;
                    px += 1;
                }
            }
        }
    }

    let top_origin = (descriptor & 0x20) != 0;
    let rgba = if top_origin {
        raw
    } else {
        let row_bytes = width as usize * 4;
        let mut flipped = vec![0u8; raw.len()];
        for y in 0..height as usize {
            let src_y = height as usize - 1 - y;
            flipped[y * row_bytes..(y + 1) * row_bytes]
                .copy_from_slice(&raw[src_y * row_bytes..(src_y + 1) * row_bytes]);
        }
        flipped
    };

    Some(Image {
        width,
        height,
        rgba,
    })
}

/// Parse `/gfx/profiles/defaultProfiles.xml` `<Profile Filename="..." DisplayName="..."/>`
/// entries into `(display_name, file_stem)` pairs.
pub fn parse_default_profiles_xml(xml: &str) -> Vec<(String, String)> {
    fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
        let needle = format!("{key}=\"");
        let start = tag.find(&needle)? + needle.len();
        let end = tag[start..].find('"')? + start;
        Some(&tag[start..end])
    }
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<Profile") {
        rest = &rest[pos + "<Profile".len()..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        let Some(filename) = attr(tag, "Filename") else {
            continue;
        };
        let stem = filename
            .trim()
            .strip_suffix(".xml")
            .or_else(|| filename.trim().strip_suffix(".XML"))
            .unwrap_or(filename.trim());
        if stem.is_empty() {
            continue;
        }
        let display = attr(tag, "DisplayName")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(stem);
        out.push((display.to_string(), stem.to_string()));
    }
    out
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn image_address_splits_into_path_and_size() {
        assert_eq!(
            parse_image_address("img://gfx/icons/ForceLeap.dds:62,62"),
            Some(("gfx/icons/forceleap.dds".into(), Some((62, 62))))
        );
        assert_eq!(
            parse_image_address("img://rtt_uitarget"),
            Some(("rtt_uitarget".into(), None))
        );
        assert_eq!(parse_image_address("gfx/icons/a.dds"), None);
        assert_eq!(parse_image_address("img://"), None);
    }

    #[test]
    fn resolve_image_address_applies_default_and_builtin_rtt_sizes() {
        let icon = resolve_image_address("img://gfx\\icons\\ForceLeap.dds").unwrap();
        assert_eq!(icon.path, "gfx/icons/forceleap.dds");
        assert_eq!(icon.explicit_size, None);
        assert_eq!(icon.target_size, (52, 52));
        assert!(!icon.is_render_target);

        let world = resolve_image_address("img://RTT_WorldMap").unwrap();
        assert_eq!(world.path, "rtt_worldmap");
        assert_eq!(world.target_size, (1024, 1024));
        assert!(world.is_render_target);

        let small = resolve_image_address("img://rtt_smallmap").unwrap();
        assert_eq!(small.target_size, (256, 256));
        assert!(small.is_render_target);

        let mini = resolve_image_address("img://rtt_minimap").unwrap();
        assert_eq!(mini.target_size, (256, 256));
        assert!(mini.is_render_target);

        let override_mini = resolve_image_address("img://rtt_minimap:128,128").unwrap();
        assert_eq!(override_mini.explicit_size, Some((128, 128)));
        assert_eq!(override_mini.target_size, (128, 128));
        assert!(override_mini.is_render_target);

        let float_vr = resolve_image_address("img://rtt_csheet_pc:473.95,558.05").unwrap();
        assert_eq!(float_vr.explicit_size, Some((474, 558)));
        assert_eq!(float_vr.target_size, (474, 558));
        assert!(float_vr.is_render_target);
    }

    #[test]
    fn parses_default_profiles_manifest() {
        let xml = r#"
<GUIProfiles>
  <Profile Filename="default.xml" DisplayName="Default"/>
  <Profile Filename="extended.xml" DisplayName="Extended Quickbars"/>
</GUIProfiles>"#;
        assert_eq!(
            parse_default_profiles_xml(xml),
            vec![
                ("Default".into(), "default".into()),
                ("Extended Quickbars".into(), "extended".into()),
            ]
        );
    }

    #[test]
    fn translate_with_defaults_bare_loc_keys_to_scaleform_table() {
        let lookup = |table: &str, id: u32| -> Option<String> {
            match (table, id) {
                ("scaleform", 42) => Some("Confirm".into()),
                ("hud", 7) => Some("Health".into()),
                _ => None,
            }
        };
        assert_eq!(translate_with("plain text", lookup), None);
        assert_eq!(
            translate_with("loc:42", lookup).as_deref(),
            Some("Confirm")
        );
        assert_eq!(
            translate_with("loc:42:u", lookup).as_deref(),
            Some("CONFIRM")
        );
        assert_eq!(
            translate_with("loc:42: ready", lookup).as_deref(),
            Some("Confirm: ready")
        );
        assert_eq!(
            translate_with("loc:7:hud and loc:7:hud:u", lookup).as_deref(),
            Some("Health and HEALTH")
        );
    }

    #[test]
    fn decode_tga_handles_uncompressed_bottom_up_and_rle_top_down() {
        // 2x2 uncompressed 32-bit BGRA, bottom-up origin (descriptor = 0x08).
        let mut tga = vec![0u8; 18];
        tga[2] = 2;
        tga[12..14].copy_from_slice(&2u16.to_le_bytes());
        tga[14..16].copy_from_slice(&2u16.to_le_bytes());
        tga[16] = 32;
        tga[17] = 0x08;
        // Bottom row: red, green; Top row: blue, white.
        tga.extend_from_slice(&[0, 0, 255, 255, 0, 255, 0, 255]);
        tga.extend_from_slice(&[255, 0, 0, 255, 255, 255, 255, 255]);
        let img = decode_tga(&tga).expect("uncompressed TGA should decode");
        assert_eq!((img.width, img.height), (2, 2));
        // Top row should now be blue then white; bottom row red then green.
        assert_eq!(
            &img.rgba,
            &[
                0, 0, 255, 255, 255, 255, 255, 255, // top row
                255, 0, 0, 255, 0, 255, 0, 255, // bottom row
            ]
        );

        // 2x1 RLE 24-bit BGR, top-down origin (descriptor = 0x20).
        let mut rle = vec![0u8; 18];
        rle[2] = 10;
        rle[12..14].copy_from_slice(&2u16.to_le_bytes());
        rle[14..16].copy_from_slice(&1u16.to_le_bytes());
        rle[16] = 24;
        rle[17] = 0x20;
        rle.extend_from_slice(&[0x81, 10, 20, 30]); // repeat 2x BGR(10, 20, 30) -> RGB(30, 20, 10)
        let img2 = decode_tga(&rle).expect("RLE TGA should decode");
        assert_eq!((img2.width, img2.height), (2, 1));
        assert_eq!(&img2.rgba, &[30, 20, 10, 255, 30, 20, 10, 255]);
    }

    #[test]
    fn resize_keeps_a_flat_colour_and_its_size() {
        let image = Image {
            width: 2,
            height: 2,
            rgba: [10, 20, 30, 255].repeat(4),
        };
        let out = resize(&image, 5, 3);
        assert_eq!((out.width, out.height, out.rgba.len()), (5, 3, 60));
        assert!(out.rgba.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    }
}
