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
//! They are named after all, in the folder the client's own string table
//! carries: `/art/shaders/environmentmaterials/<name>.emt`. The names are
//! the ones an area's data lists, and every one checked resolves to its
//! blend: `str_dro_wet_env_blend` to `98a77fb24d81adbd`,
//! `str_yavin_moss_01_envblend` to `bd698329793ef41b`,
//! `ter_khar_rock01_snow_blend_01` to `9dd20f5e9e4e79ac`,
//! `elo_env_snow` to `9a8a99cb55bce5e4`, and four more.
//!
//! Those names also settle what `envmaterial_index` counts. An area's data
//! holds a list of them, and the number is a zero-based index into it. The
//! housing gallery lists five, a blank first:
//! `str_strongholds_blank_envblend`, `str_dro_wet_env_blend`,
//! `str_yavin_moss_01_envblend`, `str_env_tat_sand_envblend`,
//! `str_env_nar_grime_envblend`. Its rooms read 1 for Dromund Kaas, 2 for
//! Yavin, 3 for Tatooine and 4 for Nar Shaddaa, which is that order, and
//! its interiors read 0, which is the blank.

use crate::mat::{MatError, decode_text, read_xml};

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
        Environment::parse(&decode_text(bytes)?)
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

    /// `EnvBlendParams1` parsed as four floats.
    pub fn params1_f32(&self) -> Option<[f32; 4]> {
        parse_four_f32(self.params1.as_ref()?)
    }

    /// `EnvBlendParams2` parsed as four floats.
    pub fn params2_f32(&self) -> Option<[f32; 4]> {
        parse_four_f32(self.params2.as_ref()?)
    }

    /// Archive path to the blend diffuse `.dds` beside `blend_diffuse` (`.tex`).
    pub fn blend_diffuse_dds(&self) -> Option<String> {
        self.blend_diffuse.as_deref().map(tex_to_dds)
    }

    /// Archive path to the blend normal `.dds` beside `blend_normal` (`.tex`).
    pub fn blend_normal_dds(&self) -> Option<String> {
        self.blend_normal.as_deref().map(tex_to_dds)
    }
}

fn parse_four_f32(raw: &[String; 4]) -> Option<[f32; 4]> {
    Some([
        raw[0].parse().ok()?,
        raw[1].parse().ok()?,
        raw[2].parse().ok()?,
        raw[3].parse().ok()?,
    ])
}

fn tex_to_dds(path: &str) -> String {
    if let Some(stem) = path.strip_suffix(".tex") {
        format!("{stem}.dds")
    } else {
        path.to_string()
    }
}

/// Every `envmaterial_index` value stored in an `area.dat` settings block, in
/// appearance order. Each index selects an entry from [`names`].
pub fn indices(dat: &[u8]) -> Vec<usize> {
    const KEY: &[u8] = b"envmaterial_index";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = dat[at..].windows(KEY.len()).position(|w| w == KEY) {
        let start = at + i + KEY.len();
        if dat.get(start) == Some(&b'|') {
            let after_type = start
                + 1
                + dat[start + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count()
                + 1;
            let digits: String = dat
                .get(after_type..)
                .unwrap_or_default()
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .map(|b| *b as char)
                .collect();
            if let Ok(idx) = digits.parse::<usize>() {
                out.push(idx);
            }
        }
        at = start;
    }
    out
}

/// The folder the client names for these files. Its string table carries the
/// path with a trailing slash, and `emt` sits right after it.
pub const FOLDER: &str = "/resources/art/shaders/environmentmaterials";

/// Where a blend named `name` sits.
pub fn path(name: &str) -> String {
    format!("{FOLDER}/{name}.emt")
}

/// The blends an area names, in the order `envmaterial_index` counts them.
///
/// An area's data carries the names among its strings, and a blend name is
/// one whose `.emt` file the install holds; `exists` answers that question.
/// Checked against the housing gallery, whose five names come back in the
/// order its rooms read, and Khar Shian, which names two.
pub fn names(dat: &[u8], exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut at = 0;
    while at < dat.len() {
        if !is_name_byte(dat[at]) {
            at += 1;
            continue;
        }
        let start = at;
        while at < dat.len() && is_name_byte(dat[at]) && at - start < 80 {
            at += 1;
        }
        if at - start < 6 {
            continue;
        }
        let Ok(run) = std::str::from_utf8(&dat[start..at]) else {
            continue;
        };
        if exists(run) && !out.iter().any(|n| n == run) {
            out.push(run.to_string());
        }
    }
    out
}

/// What a blend's name is made of, as the area data spells it.
fn is_name_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.'
}

/// A `.tex` path as written, turned into the install's own spelling: forward
/// slashes, and under `/resources`.
pub(crate) fn archive_path(written: &str) -> Option<String> {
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
    fn a_blend_sits_in_the_folder_the_client_names() {
        assert_eq!(
            path("str_dro_wet_env_blend"),
            "/resources/art/shaders/environmentmaterials/str_dro_wet_env_blend.emt"
        );
    }

    #[test]
    fn an_areas_blends_come_back_in_the_order_it_lists_them() {
        let mut dat = Vec::new();
        dat.extend(b"\x0c|13|light_azimuth|3|128|");
        for name in [
            "str_strongholds_blank_envblend",
            "str_dro_wet_env_blend",
            "str_yavin_moss_01_envblend",
        ] {
            dat.push(0);
            dat.extend(name.as_bytes());
        }
        // A name the install does not hold is not a blend.
        dat.extend(b"\x00str_not_a_blend_here");
        let held = |n: &str| {
            matches!(
                n,
                "str_strongholds_blank_envblend"
                    | "str_dro_wet_env_blend"
                    | "str_yavin_moss_01_envblend"
            )
        };
        assert_eq!(
            names(&dat, held),
            vec![
                "str_strongholds_blank_envblend",
                "str_dro_wet_env_blend",
                "str_yavin_moss_01_envblend",
            ]
        );
    }

    #[test]
    fn a_name_held_twice_is_listed_once() {
        let dat = b"\x00str_dro_wet_env_blend\x00str_dro_wet_env_blend";
        assert_eq!(names(dat, |_| true).len(), 1);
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

    #[test]
    fn parses_float_params_dds_paths_and_area_indices() {
        let env = Environment::parse(SAMPLE).unwrap();
        assert_eq!(env.params2_f32(), Some([3.0, 4.5, 0.0, 1.0]));
        assert_eq!(
            env.blend_diffuse_dds().as_deref(),
            Some(
                "/resources/art/static/area/all_all/env/texture/all_env_underwater_barnacles_01_d.dds"
            )
        );
        let fake_dat = b"foo\0envmaterial_index|3|2|\0bar\0envmaterial_index|3|0|\0";
        assert_eq!(indices(fake_dat), vec![2, 0]);
    }
}
