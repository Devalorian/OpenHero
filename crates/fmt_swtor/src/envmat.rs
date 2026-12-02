//! The environment blends: 20,760 `EnvironmentMaterial` files, 183 MB, that
//! say how a second surface image lies over the world's own materials.
//!
//! One, read whole:
//!
//! ```text
//! <?xml version="1.0" encoding="utf-8"?>
//! <EnvironmentMaterial enableCreviceMap="False">
//!   <BlendDiffuse refType="weak_relativePath[.tex]" type="texture">art\static\area\all_all\env\texture\all_env_underwater_barnacles_01_d.tex</BlendDiffuse>
//!   <BlendNormal refType="weak_relativePath[.tex]" type="texture">art\static\area\all_all\env\texture\all_env_underwater_barnacles_01_n.tex</BlendNormal>
//!   <EnvBlendParams1 type="vector4">0.540000021457672,4,0.5,-0.100000001490116</EnvBlendParams1>
//!   <EnvBlendParams2 type="vector4">3,4.5,0,1</EnvBlendParams2>
//! </EnvironmentMaterial>
//! ```
//!
//! The files are UTF-16LE with a byte order mark; the two blend maps are
//! named as `.tex` sampler objects, and the pixels of the same name sit
//! beside each as `.dds`.
//!
//! The two parameter pairs are four numbers each and differ between
//! materials that share the same two textures, so they tune one surface
//! rather than describe the texture. What each number means is not known:
//! no name in the file says, and nothing in the install we have read
//! explains it [not known].
//!
//! The archive tables carry no name for these files, so an install reaches
//! one by hash. Whether a material names its own blend is not settled yet
//! [not known].

use crate::mat::{MatError, read_xml};

/// One surface's environment blend.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Environment {
    /// Whether the material also reads a crevice map.
    pub crevice_map: bool,
    /// The colour image laid over the surface, as an archive path.
    pub blend_diffuse: Option<String>,
    /// The normal image that goes with it, as an archive path.
    pub blend_normal: Option<String>,
    /// The first four tuning numbers, as written. The file calls them
    /// `EnvBlendParams1`.
    pub params1: Option<[String; 4]>,
    /// The second four, `EnvBlendParams2`.
    pub params2: Option<[String; 4]>,
}

impl Environment {
    /// Reads the file, whichever of the two encodings it uses.
    pub fn read(bytes: &[u8]) -> Result<Environment, MatError> {
        Environment::parse(&decode(bytes)?)
    }

    /// Reads the document once it is text.
    pub fn parse(source: &str) -> Result<Environment, MatError> {
        let root = read_xml(source)?;
        if !root.name.eq_ignore_ascii_case("EnvironmentMaterial") {
            return Err(MatError(format!(
                "`<{}>` is not an environment material",
                root.name
            )));
        }
        Ok(Environment {
            crevice_map: root
                .attribute("enableCreviceMap")
                .is_some_and(|v| v.eq_ignore_ascii_case("true")),
            blend_diffuse: root.child_text("BlendDiffuse").and_then(archive_path),
            blend_normal: root.child_text("BlendNormal").and_then(archive_path),
            params1: root
                .child_text("EnvBlendParams1")
                .and_then(read_four)
                .map(|v| v.map(|n| n.to_string())),
            params2: root
                .child_text("EnvBlendParams2")
                .and_then(read_four)
                .map(|v| v.map(|n| n.to_string())),
        })
    }
}

/// A `.tex` path as written, turned into the install's own spelling: forward
/// slashes, and under `/resources`.
fn archive_path(written: &str) -> Option<String> {
    let slashed = written.trim().replace('\\', "/");
    let trimmed = slashed.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let under = if trimmed.starts_with("resources/") {
        trimmed.to_string()
    } else {
        format!("resources/{trimmed}")
    };
    Some(format!("/{under}"))
}

/// The four numbers of a parameter pair, as written.
fn read_four(text: &str) -> Option<[String; 4]> {
    let parts: Vec<&str> = text
        .split([',', ' '])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    match parts.len() {
        4 => Some([
            parts[0].to_string(),
            parts[1].to_string(),
            parts[2].to_string(),
            parts[3].to_string(),
        ]),
        _ => None,
    }
}

/// The bytes as text: UTF-16LE with a byte order mark, or UTF-8.
fn decode(bytes: &[u8]) -> Result<String, MatError> {
    if bytes.starts_with(&[0xff, 0xfe]) {
        let body = &bytes[2..];
        if body.len() % 2 != 0 {
            return Err(MatError("a UTF-16 file has an odd length".into()));
        }
        let units: Vec<u16> = body
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| MatError("a UTF-16 file is not valid text".into()));
    }
    String::from_utf8(bytes.to_vec())
        .map_err(|_| MatError("a file is neither UTF-16 nor UTF-8".into()))
}

/// The pixels of a blend map: the `.tex` sampler's name with `.dds`.
pub fn texture_of(sampler: &str) -> String {
    match sampler.strip_suffix(".tex") {
        Some(stem) => format!("{stem}.dds"),
        None => sampler.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<EnvironmentMaterial enableCreviceMap=\"False\">\r\n  <BlendDiffuse refType=\"weak_relativePath[.tex]\" type=\"texture\">art\\static\\area\\all_all\\env\\texture\\all_env_underwater_barnacles_01_d.tex</BlendDiffuse>\r\n  <BlendNormal refType=\"weak_relativePath[.tex]\" type=\"texture\">art\\static\\area\\all_all\\env\\texture\\all_env_underwater_barnacles_01_n.tex</BlendNormal>\r\n  <EnvBlendParams1 type=\"vector4\">0.540000021457672,4,0.5,-0.100000001490116</EnvBlendParams1>\r\n  <EnvBlendParams2 type=\"vector4\">3,4.5,0,1</EnvBlendParams2>\r\n</EnvironmentMaterial>";

    fn utf16le(text: &str) -> Vec<u8> {
        let mut out = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            out.extend(unit.to_le_bytes());
        }
        out
    }

    #[test]
    fn a_blend_names_its_two_images_and_its_numbers() {
        let got = Environment::read(&utf16le(SAMPLE)).unwrap();
        assert_eq!(
            got.blend_diffuse.as_deref(),
            Some(
                "/resources/art/static/area/all_all/env/texture/all_env_underwater_barnacles_01_d.tex"
            )
        );
        assert_eq!(
            got.blend_normal.as_deref(),
            Some(
                "/resources/art/static/area/all_all/env/texture/all_env_underwater_barnacles_01_n.tex"
            )
        );
        assert_eq!(
            got.params1.as_ref().map(|p| p[0].as_str()),
            Some("0.540000021457672")
        );
        assert_eq!(got.params2.as_ref().map(|p| p[3].as_str()), Some("1"));
        assert!(!got.crevice_map);
    }

    #[test]
    fn the_pixels_of_a_blend_map_sit_beside_its_sampler() {
        assert_eq!(
            texture_of("/resources/art/static/area/all_all/env/texture/x_d.tex"),
            "/resources/art/static/area/all_all/env/texture/x_d.dds"
        );
        assert_eq!(texture_of("/resources/a.dds"), "/resources/a.dds");
    }

    #[test]
    fn a_crevice_map_is_read_from_the_root() {
        let text = SAMPLE.replace("False", "True");
        assert!(Environment::read(&utf16le(&text)).unwrap().crevice_map);
    }

    #[test]
    fn a_material_file_is_refused() {
        let text = "<?xml version=\"1.0\"?><Material><Derived>SkinB</Derived></Material>";
        assert!(Environment::parse(text).is_err());
    }

    #[test]
    fn a_parameter_pair_needs_four_numbers() {
        let text = SAMPLE.replace("3,4.5,0,1", "3,4.5,0");
        assert_eq!(Environment::parse(&text).unwrap().params2, None);
    }

    #[test]
    fn a_texture_is_found_however_the_path_is_written() {
        let text = SAMPLE.replace(
            "art\\static\\area\\all_all\\env\\texture\\all_env_underwater_barnacles_01_d.tex",
            "/resources/art/x_d.tex",
        );
        assert_eq!(
            Environment::parse(&text).unwrap().blend_diffuse.as_deref(),
            Some("/resources/art/x_d.tex")
        );
    }
}
