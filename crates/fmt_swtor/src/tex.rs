//! Texture sampler state files (`.tex`, `<TextureObject>` XML).
//!
//! Every `.dds` texture has a companion `.tex` XML describing its sampler
//! filtering, address wrap/clamp modes, LOD bias, mipmap count, and whether
//! the texture carries an alpha channel (`ColorWithAlpha` vs `Color`).

use crate::mat::{MatError, read_xml_bytes};

/// Parsed `<TextureObject>` sampler state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextureObject {
    pub mag_filter: Option<String>,
    pub min_filter: Option<String>,
    pub mip_map_filter: Option<String>,
    pub u_address: Option<String>,
    pub v_address: Option<String>,
    pub w_address: Option<String>,
    pub lod_bias: Option<i32>,
    pub max_mip_map: Option<i32>,
    pub compression: Option<String>,
    pub tex_type: Option<String>,
}

impl TextureObject {
    /// Reads a `<TextureObject>` from UTF-8 or UTF-16LE XML bytes.
    pub fn read(bytes: &[u8]) -> Result<TextureObject, MatError> {
        let root = read_xml_bytes(bytes)?;
        if !root.name.eq_ignore_ascii_case("TextureObject") {
            return Err(MatError(format!(
                "`<{}>` is not a TextureObject",
                root.name
            )));
        }
        let mip_map_filter = root
            .child_text("MipMapFilter")
            .or_else(|| root.child_text("MipFilter"))
            .map(str::to_string);
        Ok(TextureObject {
            mag_filter: root.child_text("MagFilter").map(str::to_string),
            min_filter: root.child_text("MinFilter").map(str::to_string),
            mip_map_filter,
            u_address: root.child_text("UAddress").map(str::to_string),
            v_address: root.child_text("VAddress").map(str::to_string),
            w_address: root.child_text("WAddress").map(str::to_string),
            lod_bias: root
                .child_text("LODBias")
                .and_then(|s| s.trim().parse().ok()),
            max_mip_map: root
                .child_text("MaxMipMap")
                .and_then(|s| s.trim().parse().ok()),
            compression: root.child_text("Compression").map(str::to_string),
            tex_type: root.child_text("Type").map(str::to_string),
        })
    }

    /// Whether `Compression` indicates an alpha channel (`ColorWithAlpha`).
    pub fn has_alpha(&self) -> bool {
        self.compression
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("ColorWithAlpha"))
    }

    /// Whether `UAddress` or `VAddress` requests clamping instead of wrapping.
    pub fn is_clamped(&self) -> bool {
        self.u_address
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case("Clamp"))
            || self
                .v_address
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case("Clamp"))
    }
}

/// Convenience wrapper for [`TextureObject::read`].
pub fn read(bytes: &[u8]) -> Result<TextureObject, MatError> {
    TextureObject::read(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
<?xml version=\"1.0\" encoding=\"utf-8\"?>
<TextureObject>
  <MagFilter>Linear</MagFilter>
  <MinFilter>Linear</MinFilter>
  <MipMapFilter>Linear</MipMapFilter>
  <Compression>ColorWithAlpha</Compression>
  <LODBias>-1</LODBias>
  <MaxMipMap>0</MaxMipMap>
  <UAddress>Clamp</UAddress>
  <VAddress>Clamp</VAddress>
  <WAddress>Wrap</WAddress>
  <Type>Image</Type>
</TextureObject>";

    #[test]
    fn parses_texture_object() {
        let t = read(SAMPLE.as_bytes()).unwrap();
        assert!(t.has_alpha());
        assert!(t.is_clamped());
        assert_eq!(t.lod_bias, Some(-1));
        assert_eq!(t.mip_map_filter.as_deref(), Some("Linear"));
    }
}
