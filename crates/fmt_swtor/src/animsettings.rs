//! Animation export settings (`Version=2`, `[SETTINGS]`, `[PARTSMACROS]`).

use std::collections::BTreeMap;

use crate::mat::decode_text;

/// Export tool settings stored beside animation clip sets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AnimSettings {
    pub version: u32,
    pub settings: BTreeMap<String, String>,
    pub parts_macros: Vec<String>,
}

/// Reads animation export settings from raw bytes.
pub fn read(bytes: &[u8]) -> Result<AnimSettings, String> {
    let text = decode_text(bytes).map_err(|e| e.0)?;
    parse(&text)
}

/// Parses animation export settings from text.
pub fn parse(text: &str) -> Result<AnimSettings, String> {
    let mut version = None;
    let mut section = "";
    let mut settings = BTreeMap::new();
    let mut parts_macros = Vec::new();
    let mut saw_settings = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('!') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = &line[1..line.len() - 1];
            if section.eq_ignore_ascii_case("SETTINGS") {
                saw_settings = true;
            }
            continue;
        }
        if let Some(v) = line.strip_prefix("Version=") {
            version = v.trim().parse().ok();
            continue;
        }
        if section.eq_ignore_ascii_case("PARTSMACROS") {
            parts_macros.push(line.to_string());
        } else if let Some((k, v)) = line.split_once('=') {
            settings.insert(k.trim().to_string(), v.trim().to_string());
        } else if section.eq_ignore_ascii_case("SETTINGS") {
            settings.insert(line.to_string(), String::new());
        }
    }

    if !saw_settings {
        return Err("missing [SETTINGS] section".to_string());
    }
    Ok(AnimSettings {
        version: version.unwrap_or(2),
        settings,
        parts_macros,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
Version=2
[SETTINGS]
Skeleton=human_male_skeleton
[PARTSMACROS]
macro_a
";

    #[test]
    fn parses_anim_settings() {
        let a = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(a.version, 2);
        assert_eq!(
            a.settings.get("Skeleton").map(String::as_str),
            Some("human_male_skeleton")
        );
        assert_eq!(a.parts_macros, vec!["macro_a".to_string()]);
    }
}
