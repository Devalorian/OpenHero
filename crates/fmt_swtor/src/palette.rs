//! Palette definition XML files (`<Palette>`).
//!
//! These files carry the shader tuning parameters (`Brightness`, `Contrast`,
//! `Hue`, `Saturation`, `Specular`, `Metallicspecular`, `CarPaintColor`,
//! `MetallicAdjust`, `EnvMapAdjust`, `Precedence`, `ColorSortOrder`,
//! `Representativecolor`) for dye and garment recolouring.

use std::collections::BTreeMap;

use crate::mat::{MatError, read_xml_bytes};

/// A parsed `<Palette>` definition.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PaletteDef {
    pub name: Option<String>,
    pub brightness: Option<f32>,
    pub contrast: Option<f32>,
    pub hue: Option<f32>,
    pub saturation: Option<f32>,
    pub specular: Option<[f32; 4]>,
    pub metallic_specular: Option<[f32; 4]>,
    pub car_paint_color: Option<[f32; 4]>,
    pub metallic_adjust: Option<[f32; 4]>,
    pub env_map_adjust: Option<[f32; 4]>,
    pub precedence: Option<i32>,
    pub color_sort_order: Option<i32>,
    pub representative_color: Option<[f32; 4]>,
    /// All child element names and raw text values.
    pub fields: BTreeMap<String, String>,
}

fn parse_vec4(text: &str) -> Option<[f32; 4]> {
    let nums: Vec<f32> = text
        .split([',', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    match nums.as_slice() {
        [a, b, c, d] => Some([*a, *b, *c, *d]),
        [a, b, c] => Some([*a, *b, *c, 1.0]),
        _ => None,
    }
}

impl PaletteDef {
    /// Reads a `<Palette>` XML from UTF-8 or UTF-16LE bytes.
    pub fn read(bytes: &[u8]) -> Result<PaletteDef, MatError> {
        let root = read_xml_bytes(bytes)?;
        if !root.name.eq_ignore_ascii_case("Palette") {
            return Err(MatError(format!("`<{}>` is not a Palette", root.name)));
        }
        let mut p = PaletteDef {
            name: root
                .attribute("name")
                .or_else(|| root.child_text("Name"))
                .map(str::to_string),
            ..Default::default()
        };
        for child in &root.children {
            let val = child.text.trim();
            p.fields.insert(child.name.clone(), val.to_string());
            if child.name.eq_ignore_ascii_case("Brightness") {
                p.brightness = val.parse().ok();
            } else if child.name.eq_ignore_ascii_case("Contrast") {
                p.contrast = val.parse().ok();
            } else if child.name.eq_ignore_ascii_case("Hue") {
                p.hue = val.parse().ok();
            } else if child.name.eq_ignore_ascii_case("Saturation") {
                p.saturation = val.parse().ok();
            } else if child.name.eq_ignore_ascii_case("Specular") {
                p.specular = parse_vec4(val);
            } else if child.name.eq_ignore_ascii_case("Metallicspecular") {
                p.metallic_specular = parse_vec4(val);
            } else if child.name.eq_ignore_ascii_case("CarPaintColor") {
                p.car_paint_color = parse_vec4(val);
            } else if child.name.eq_ignore_ascii_case("MetallicAdjust") {
                p.metallic_adjust = parse_vec4(val);
            } else if child.name.eq_ignore_ascii_case("EnvMapAdjust") {
                p.env_map_adjust = parse_vec4(val);
            } else if child.name.eq_ignore_ascii_case("Precedence") {
                p.precedence = val.parse().ok();
            } else if child.name.eq_ignore_ascii_case("ColorSortOrder") {
                p.color_sort_order = val.parse().ok();
            } else if child.name.eq_ignore_ascii_case("Representativecolor") {
                p.representative_color = parse_vec4(val);
            }
        }
        Ok(p)
    }
}

/// Convenience wrapper for [`PaletteDef::read`].
pub fn read(bytes: &[u8]) -> Result<PaletteDef, MatError> {
    PaletteDef::read(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
<?xml version=\"1.0\" encoding=\"utf-8\"?>
<Palette name=\"garmenthue_bh_h01_p\">
  <Brightness>0.1</Brightness>
  <Contrast>1.2</Contrast>
  <Hue>0.5</Hue>
  <Saturation>0.8</Saturation>
  <Specular>0.2, 0.3, 0.4, 1.0</Specular>
  <Precedence>3</Precedence>
</Palette>";

    #[test]
    fn parses_palette_xml() {
        let p = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(p.name.as_deref(), Some("garmenthue_bh_h01_p"));
        assert_eq!(p.brightness, Some(0.1));
        assert_eq!(p.specular, Some([0.2, 0.3, 0.4, 1.0]));
        assert_eq!(p.precedence, Some(3));
    }
}
