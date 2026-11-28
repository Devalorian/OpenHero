//! DDS textures from the install as Bevy images. The decoding is
//! [`fmt_swtor::dds`], which needs no rendering and is tested there; this
//! only wraps its pixels in an sRGB image.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// The pixels of a `.dds` file as an sRGB image.
pub fn image(bytes: &[u8]) -> Result<Image, String> {
    let decoded = fmt_swtor::dds::read(bytes)?;
    Ok(Image::new(
        Extent3d {
            width: decoded.width,
            height: decoded.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        decoded.rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ))
}
