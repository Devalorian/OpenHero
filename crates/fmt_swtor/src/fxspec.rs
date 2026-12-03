//! Particle and FX specification files (`.prt`, `.fxspec`).
//!
//! Text files starting with `!` comment lines (excluding character
//! specifications) that list dotted `.Property=Value` settings and nested
//! `EmitSpec` / `EmitFXSpec` references.

use std::collections::BTreeMap;

use crate::mat::decode_text;

/// A parsed particle or FX specification.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FxSpec {
    pub header: Vec<String>,
    pub properties: BTreeMap<String, String>,
    pub nested_specs: Vec<String>,
}

/// Reads a particle or FX specification from raw bytes.
pub fn read(bytes: &[u8]) -> Result<FxSpec, String> {
    let text = decode_text(bytes).map_err(|e| e.0)?;
    parse(&text)
}

/// Parses a particle or FX specification from text.
pub fn parse(text: &str) -> Result<FxSpec, String> {
    let mut lines = text.lines().peekable();
    let first = lines
        .peek()
        .map(|l| l.trim())
        .ok_or_else(|| "empty fxspec".to_string())?;
    if !first.starts_with('!') || first.contains("Character Specification for") {
        return Err("not a particle/fx specification".to_string());
    }

    let mut spec = FxSpec::default();
    let mut saw_dot_prop = false;

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('!') {
            spec.header.push(comment.trim().to_string());
            continue;
        }
        if line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key.starts_with('.') {
                saw_dot_prop = true;
            }
            if (key.eq_ignore_ascii_case("EmitSpec")
                || key.eq_ignore_ascii_case("EmitFXSpec")
                || key.eq_ignore_ascii_case(".EmitAtDeathSpec"))
                && !val.is_empty()
                && !spec.nested_specs.iter().any(|s| s == val)
            {
                spec.nested_specs.push(val.to_string());
            }
            spec.properties.insert(key.to_string(), val.to_string());
        }
    }

    if !saw_dot_prop && spec.properties.is_empty() {
        return Err("fxspec has no properties".to_string());
    }
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
! Particle Specification
!
Version=2
.EmitterRadius=0.5
.EmitFrequency=12.0
.BloomMode=Additive
.EmitAtDeathSpec=fx_sparks_death.prt
EmitSpec=fx_smoke.prt
";

    #[test]
    fn parses_fxspec_properties_and_nested_refs() {
        let s = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(s.properties.get(".BloomMode").map(String::as_str), Some("Additive"));
        assert_eq!(
            s.nested_specs,
            vec!["fx_sparks_death.prt".to_string(), "fx_smoke.prt".to_string()]
        );
    }
}
