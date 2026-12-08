//! A texture's sampler state, from the `.tex` file beside its `.dds` pixels.
//!
//! Every texture has a small `<TextureObject>` XML beside it that names how it
//! is sampled: whether each axis repeats or clamps, the minification,
//! magnification and mipmap filters, and the level-of-detail bias. The viewer
//! sampled every texture as repeat and linear without it, which is right for a
//! tiling prop and wrong for a face, a UI pane or a clamped address mode.
//!
//! A material's XML names the `.tex` of each map it uses, and the pixels sit
//! beside it under the same name (`docs/SWTOR-DATA-NOTES-1202.md`). A texture
//! whose `.tex` is missing keeps the repeat and linear defaults, which is
//! what the viewer did for every texture before.

use fmt_swtor::tex::TextureObject;

/// How one axis is addressed outside 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Address {
    #[default]
    Repeat,
    Clamp,
    Mirror,
}

/// How a texel is picked from a texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    Nearest,
    #[default]
    Linear,
}

/// How a mip level is picked. `None` samples the top level alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mip {
    None,
    Nearest,
    #[default]
    Linear,
}

/// One texture's sampler state, as its `.tex` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SamplerSpec {
    pub u: Address,
    pub v: Address,
    pub w: Address,
    pub mag: Filter,
    pub min: Filter,
    pub mip: Mip,
}

/// The `.tex` beside `dds_path`, which names the sampler of the pixels
/// there: `…/all_env_wet_d.dds` has `…/all_env_wet_d.tex` beside it.
pub fn sampler_path(dds_path: &str) -> Option<String> {
    let lower = dds_path.to_ascii_lowercase();
    if !lower.ends_with(".dds") {
        return None;
    }
    let mut path = dds_path.to_string();
    path.truncate(path.len() - ".dds".len());
    path.push_str(".tex");
    Some(path)
}

/// The sampler a `<TextureObject>` names. An address or filter the file does
/// not name, or one this reader does not know, keeps the default the viewer
/// used for every texture before: repeat and linear.
pub fn sampler_of(texture: &TextureObject) -> SamplerSpec {
    SamplerSpec {
        u: address(texture.u_address.as_deref()),
        v: address(texture.v_address.as_deref()),
        w: address(texture.w_address.as_deref()),
        mag: filter(texture.mag_filter.as_deref()),
        min: filter(texture.min_filter.as_deref()),
        mip: mip_filter(texture.mip_map_filter.as_deref()),
    }
}

fn address(value: Option<&str>) -> Address {
    match value.map(str::trim) {
        Some(value) if value.eq_ignore_ascii_case("Clamp") => Address::Clamp,
        Some(value) if value.eq_ignore_ascii_case("Mirror") => Address::Mirror,
        _ => Address::Repeat,
    }
}

fn filter(value: Option<&str>) -> Filter {
    match value.map(str::trim) {
        Some(value)
            if value.eq_ignore_ascii_case("Point") || value.eq_ignore_ascii_case("Nearest") =>
        {
            Filter::Nearest
        }
        _ => Filter::Linear,
    }
}

fn mip_filter(value: Option<&str>) -> Mip {
    match value.map(str::trim) {
        Some(value) if value.eq_ignore_ascii_case("None") => Mip::None,
        Some(value)
            if value.eq_ignore_ascii_case("Point") || value.eq_ignore_ascii_case("Nearest") =>
        {
            Mip::Nearest
        }
        _ => Mip::Linear,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
<?xml version=\"1.0\" encoding=\"utf-8\"?>
<TextureObject>
  <MagFilter>Linear</MagFilter>
  <MinFilter>Point</MinFilter>
  <MipMapFilter>None</MipMapFilter>
  <Compression>ColorWithAlpha</Compression>
  <LODBias>-1</LODBias>
  <UAddress>Clamp</UAddress>
  <VAddress>Mirror</VAddress>
  <WAddress>Wrap</WAddress>
  <Type>Image</Type>
</TextureObject>";

    #[test]
    fn a_textures_sampler_comes_from_the_tex_beside_it() {
        assert_eq!(
            sampler_path(r"resources\art\static\area\str\str_env_wet_d.dds").as_deref(),
            Some(r"resources\art\static\area\str\str_env_wet_d.tex"),
            "the .tex has the same name as the pixels"
        );
        assert_eq!(
            sampler_path("resources/art/x_d.DDS").as_deref(),
            Some("resources/art/x_d.tex")
        );
        assert_eq!(sampler_path("resources/art/x_d.mat"), None);
    }

    #[test]
    fn clamp_mirror_and_point_are_read_from_the_file() {
        let texture = fmt_swtor::tex::read(SAMPLE.as_bytes()).unwrap();
        let spec = sampler_of(&texture);
        assert_eq!(spec.u, Address::Clamp);
        assert_eq!(spec.v, Address::Mirror);
        assert_eq!(spec.w, Address::Repeat, "Wrap is the repeat default");
        assert_eq!(spec.mag, Filter::Linear);
        assert_eq!(spec.min, Filter::Nearest);
        assert_eq!(spec.mip, Mip::None);
        assert_eq!(
            sampler_of(&TextureObject::default()),
            SamplerSpec::default(),
            "a file that names nothing samples as every texture did before"
        );
    }
}
