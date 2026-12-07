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
    language: String,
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
            language: "en-us".into(),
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
        })
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let install = self.install.lock().ok()?;
        install.read(path)?.ok().map(|bytes| bytes.into_owned())
    }

    /// A movie as SWF bytes, by the name a movie or the HUD's code asks for
    /// (`bwaui_menubar`, `bwaui_textBox.swf`, `ui_hud.gfx`). Converted once
    /// and cached on disk keyed by raw `.gfx` length and hash.
    pub fn movie(&self, name: &str) -> Option<Arc<Vec<u8>>> {
        let stem = name
            .rsplit('/')
            .next()
            .unwrap_or(name)
            .trim_end_matches(".gfx")
            .trim_end_matches(".swf")
            .to_ascii_lowercase();
        if let Some(found) = self.movies.lock().ok()?.get(&stem) {
            return found.clone();
        }
        let converted = self.read(&format!("{GFX}/{stem}.gfx")).and_then(|bytes| {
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
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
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
        let base = address
            .strip_prefix("img://")
            .unwrap_or(address)
            .split(':')
            .next()
            .unwrap_or(address);
        let key = format!("img://{}", base.to_ascii_lowercase());
        if let Ok(mut dyn_imgs) = self.dynamic_images.lock() {
            dyn_imgs.insert(key, Arc::new(image));
        }
    }

    /// The picture for a Scaleform image address. The address
    /// `img://gfx/icons/forceleap.dds:62,62` is the file
    /// `/resources/gfx/icons/forceleap.dds`, scaled to 62 by 62 pixels. With
    /// no size, the picture keeps its own. Live render targets (`img://rtt_...`)
    /// are served from `dynamic_images`.
    pub fn image(&self, address: &str) -> Option<Arc<Image>> {
        if address.starts_with("img://rtt_") {
            let rest = &address["img://".len()..];
            let (base, size) = match rest.split_once(':') {
                Some((b, sz)) => {
                    let dims = sz.split_once(',').and_then(|(w, h)| {
                        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
                    });
                    (b, dims)
                }
                None => (rest, None),
            };
            let key = format!("img://{}", base.to_ascii_lowercase());
            if let Some(img) = self.dynamic_images.lock().ok()?.get(&key).cloned() {
                if let Some((w, h)) = size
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
        let made = self.load_image(address).map(Arc::new);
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

    fn load_image(&self, address: &str) -> Option<Image> {
        let (path, size) = parse_image_address(address)?;
        if path.starts_with("rtt_") {
            return None;
        }
        let bytes = self.read(&format!("/resources/{path}"))?;
        let decoded = fmt_swtor::dds::read(&bytes).ok()?;
        let image = Image {
            width: decoded.width,
            height: decoded.height,
            rgba: decoded.rgba,
        };
        Some(match size {
            Some((w, h)) if (w, h) != (image.width, image.height) => resize(&image, w, h),
            _ => image,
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

    /// An interface string: entry `id` of `str/gui/<table>.stb`. The GUI
    /// tables number their strings in the low half of each entry's id.
    pub fn string(&self, table: &str, id: u32) -> Option<String> {
        let table = table.strip_prefix("str.gui.").unwrap_or(table).to_string();
        let mut strings = self.strings.lock().ok()?;
        if !strings.contains_key(&table) {
            let path = format!(
                "/resources/{}/str/gui/{}.stb",
                self.language,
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

    /// Replace every `loc:<id>:<table>` key in `text` with its string, as
    /// SWTOR's Scaleform translator does. `None` when there is no key.
    pub fn translate(&self, text: &str) -> Option<String> {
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
            if digits > 0 && after.starts_with(':') {
                let name_len = after[1..]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.')
                    .count();
                let table = &after[1..1 + name_len];
                if let Ok(id) = tail[..digits].parse::<u32>()
                    && let Some(found) = self.string(table, id)
                {
                    let mut consumed = 1 + name_len;
                    if after[consumed..].starts_with(":u") {
                        out.push_str(&found.to_uppercase());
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

    /// A GUI profile from `/resources/gfx/profiles/<name>.xml`, such as
    /// `default`: every window's anchor, offsets, scale and switches.
    pub fn profile(&self, name: &str) -> Vec<ProfileOption> {
        self.read(&format!("/resources/gfx/profiles/{name}.xml"))
            .map(|bytes| parse_profile(&String::from_utf8_lossy(&bytes)))
            .unwrap_or_default()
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

/// Finds SWTOR's `GUIProfiles` XMLs and the active `GUI_Current_Profile` from
/// `he3000_*_PlayerGUIState.ini` on this machine.
pub fn discover_profiles(install_root: &std::path::Path) -> (Vec<SavedProfile>, Option<String>) {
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

    let Some(settings) = candidates
        .into_iter()
        .find(|p| p.join("GUIProfiles").is_dir())
    else {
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
                    "2" => OptionValue::Bool(value != "0" && !value.is_empty()),
                    "3" => OptionValue::Number(value.parse().unwrap_or(0.0)),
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
}

/// Split a Scaleform image address into its path under `/resources/` and
/// its size: `img://gfx/icons/a.dds:62,62` is `gfx/icons/a.dds` at 62 by 62.
/// The path is lower-cased, as the archives hash it.
pub fn parse_image_address(address: &str) -> Option<(String, Option<(u32, u32)>)> {
    let rest = address.strip_prefix("img://")?;
    let (path, size) = match rest.rsplit_once(':') {
        Some((path, size)) => {
            let (w, h) = size.split_once(',')?;
            // A loader sized by layout asks for fractions (`98.75,98.7`);
            // the picture is made at the nearest whole size.
            let whole = |v: &str| -> Option<u32> {
                let v: f64 = v.trim().parse().ok()?;
                (v.is_finite() && v >= 0.0).then(|| v.round() as u32)
            };
            let (w, h) = (whole(w)?, whole(h)?);
            (
                path,
                (w > 0 && h > 0 && w <= 4096 && h <= 4096).then_some((w, h)),
            )
        }
        None => (rest, None),
    };
    let path = path
        .trim_start_matches('/')
        .replace('\\', "/")
        .to_ascii_lowercase();
    (!path.is_empty()).then_some((path, size))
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
        assert_eq!(
            parse_image_address("img://gfx/icons/larger/species_human.dds:98.75,98.7"),
            Some(("gfx/icons/larger/species_human.dds".into(), Some((99, 99))))
        );
        assert_eq!(parse_image_address("gfx/icons/a.dds"), None);
        assert_eq!(parse_image_address("img://"), None);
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
