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
}

impl GameData {
    pub fn new(install: tor_vfs::Install) -> Arc<Self> {
        Arc::new(Self {
            install: Mutex::new(install),
            language: "en-us".into(),
            pictures: Mutex::default(),
            movies: Mutex::default(),
            strings: Mutex::default(),
        })
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let install = self.install.lock().ok()?;
        install.read(path)?.ok().map(|bytes| bytes.into_owned())
    }

    /// A movie as SWF bytes, by the name a movie or the HUD's code asks for
    /// (`bwaui_menubar`, `bwaui_textBox.swf`, `ui_hud.gfx`). Converted once.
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
            match convert::convert(&bytes, |p| self.picture(p)) {
                Ok((swf, report)) => {
                    if !report.missing.is_empty() {
                        eprintln!("flash hud: {stem} lacks pictures {:?}", report.missing);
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
                    out.push_str(&found);
                    rest = &after[1 + name_len..];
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
