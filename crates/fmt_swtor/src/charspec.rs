//! Character specification files (`! Character Specification for <name>`).
//!
//! These text files name a body's `.dyc` model, animation folder, animation
//! metadata XMLs, Morpheme library (`.mph`), cue list (`.amx`), and the four
//! movement speeds.

use std::collections::BTreeMap;

use crate::mat::decode_text;

/// A parsed character specification.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CharacterSpec {
    /// Skeleton or spec name from the `! Character Specification for ...` header.
    pub skeleton: String,
    pub model: Option<String>,
    pub behavior: Option<String>,
    pub gender: Option<String>,
    pub anim_network_folder: Option<String>,
    pub anim_metadata_fqn: Vec<String>,
    pub anim_body_type: Option<String>,
    pub anim_network_prefix: Option<String>,
    pub anim_network_type: Option<String>,
    pub anim_inputs: Vec<(String, String)>,
    pub anim_move_speed_slow: Option<f32>,
    pub anim_move_speed_normal: Option<f32>,
    pub anim_move_speed_fast: Option<f32>,
    pub anim_move_speed_run: Option<f32>,
    pub anim_library_fqn: Option<String>,
    pub anim_share_metadata_fqn: Option<String>,
    /// All `key=value` entries under `[PARTS]` (and any other section).
    pub parts: BTreeMap<String, String>,
}

/// Reads a character specification from raw bytes (UTF-8 or UTF-16LE).
pub fn read(bytes: &[u8]) -> Result<CharacterSpec, String> {
    let text = decode_text(bytes).map_err(|e| e.0)?;
    parse(&text)
}

/// Parses a character specification from text.
pub fn parse(text: &str) -> Result<CharacterSpec, String> {
    let mut lines = text.lines();
    let first = lines
        .find(|l| !l.trim().is_empty())
        .ok_or_else(|| "empty character specification".to_string())?;
    let skeleton = first
        .trim()
        .strip_prefix('!')
        .and_then(|rest| rest.trim().strip_prefix("Character Specification for"))
        .map(|s| s.trim().to_string())
        .ok_or_else(|| "not a character specification".to_string())?;

    let mut spec = CharacterSpec {
        skeleton,
        ..Default::default()
    };

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        spec.parts.insert(key.to_string(), val.to_string());
        match key {
            "Model" => spec.model = Some(val.to_string()),
            "Behavior" => spec.behavior = Some(val.to_string()),
            "Gender" => spec.gender = Some(val.to_string()),
            "AnimNetworkFolder" => spec.anim_network_folder = Some(val.to_string()),
            "AnimMetadataFqn" => {
                spec.anim_metadata_fqn = val
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "AnimBodyType" => spec.anim_body_type = Some(val.to_string()),
            "AnimNetworkPrefix" => spec.anim_network_prefix = Some(val.to_string()),
            "AnimNetworkType" => spec.anim_network_type = Some(val.to_string()),
            "AnimInputs" => {
                for pair in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some((ik, iv)) = pair.split_once(':') {
                        spec.anim_inputs
                            .push((ik.trim().to_string(), iv.trim().to_string()));
                    }
                }
            }
            "AnimMoveSpeedSlow" => spec.anim_move_speed_slow = val.parse().ok(),
            "AnimMoveSpeedNormal" => spec.anim_move_speed_normal = val.parse().ok(),
            "AnimMoveSpeedFast" => spec.anim_move_speed_fast = val.parse().ok(),
            "AnimMoveSpeedRun" => spec.anim_move_speed_run = val.parse().ok(),
            "AnimLibraryFqn" => spec.anim_library_fqn = Some(val.to_string()),
            "AnimShareMetadataFqn" => spec.anim_share_metadata_fqn = Some(val.to_string()),
            _ => {}
        }
    }

    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
! Character Specification for acklay_skeleton
!
Version=2
[PARTS]
    Model=acklay.dyc
    Behavior=PlayerCharacterBWA
    Gender=Unisex
    AnimNetworkFolder=anim\\creature\\acklay\\
    AnimMetadataFqn=anim\\creature\\am_creature.xml,anim\\creature\\am_acklay.xml
    AnimBodyType=Acklay
    AnimNetworkPrefix=creature
    AnimNetworkType=CreatureCombatant
    AnimInputs=LocomotionStrafes:Yes
    AnimMoveSpeedFast=0.84
    AnimLibraryFqn=anim\\creature\\acklay\\anim_library.mph
    AnimShareMetadataFqn=anim\\creature\\acklay\\anim_sharing.mph.amx
";

    #[test]
    fn parses_acklay_character_spec() {
        let s = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(s.skeleton, "acklay_skeleton");
        assert_eq!(s.model.as_deref(), Some("acklay.dyc"));
        assert_eq!(s.anim_body_type.as_deref(), Some("Acklay"));
        assert_eq!(s.anim_metadata_fqn.len(), 2);
        assert_eq!(
            s.anim_inputs,
            vec![("LocomotionStrafes".to_string(), "Yes".to_string())]
        );
        assert_eq!(s.anim_move_speed_fast, Some(0.84));
        assert_eq!(
            s.anim_library_fqn.as_deref(),
            Some("anim\\creature\\acklay\\anim_library.mph")
        );
    }
}
