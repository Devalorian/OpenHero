//! SWTOR `Uber` world material plugin and shared 2D lighting ramp resource.
//!
//! Upgrades standard world meshes (`StandardMaterial` without a specialized
//! character or vegetation marker) to [`UberMaterial`], which evaluates SWTOR's
//! decompiled `Uber` Shader Model 3.0 lighting math via `swtor_lighting.wgsl`.

use std::collections::HashMap;

use bevy::asset::{RenderAssetUsages, embedded_asset, load_internal_asset, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;

use crate::eye::EyeMesh;
use crate::garment::GarmentMesh;
use crate::glass::GlassMesh;
use crate::hair::HairMesh;
use crate::ice::IceMesh;
use crate::skin::SkinMesh;
use crate::skydome::SkydomeMesh;
use crate::terrain_hms::HmsTerrainMesh;
use crate::vegetation::VegetationMesh;
use crate::water::WaterMesh;

pub const RAMP_WIDTH: usize = 64;
pub const RAMP_HEIGHT: usize = 4;

/// Marker placed on props that are still showing a temporary grey placeholder
/// material waiting for `reveal_materials` to decode their real `.mat`.
/// `UberPlugin` skips entities carrying this marker so they are never stuck
/// with a stale opaque grey `UberMaterial`.
#[derive(Component, Clone, Copy, Default)]
pub struct PendingReveal;

/// Per-entity lighting ramp + fog texture handle assigned from the entity's
/// owning room (`SwtorRoomRamps`). Mirrors SWTOR's per-room `EnviroScheme`
/// binding (`RenderingByRoomPhase`) so indoor rooms and outdoor areas visible
/// through doorways each keep their own lighting and fog.
#[derive(Component, Clone)]
pub struct RoomLighting(pub Handle<Image>);

/// Per-room 64x4 RGBA8 lighting ramp and fog textures for the loaded area.
#[derive(Resource, Default, Clone)]
pub struct SwtorRoomRamps {
    /// Outdoor / area-wide fallback ramp + fog texture (used by terrain,
    /// billboard grass, water, and outdoor props).
    pub outdoor: Handle<Image>,
    /// Per-room ramp + fog textures, keyed by lowercase room name.
    pub by_room: HashMap<String, Handle<Image>>,
}

impl SwtorRoomRamps {
    /// Returns the ramp + fog texture for `room` (case-insensitive), falling
    /// back to `self.outdoor`.
    pub fn for_room(&self, room: &str) -> Handle<Image> {
        if !room.is_empty()
            && let Some(h) = self.by_room.get(&room.to_ascii_lowercase())
        {
            return h.clone();
        }
        self.outdoor.clone()
    }
}

/// Shared 64x4 RGBA8 lighting ramp image referenced by every SWTOR shader
/// material (`Uber`, `SkinB`, `HairC`, `Eye`, `Garment`, and terrain).
///
/// - Row 0 (`y = 0`): shadowed ramp (`v = 0.25` in SWTOR's ramp lookup).
/// - Row 1 (`y = 1`): mid-shadow ramp (`v = 0.50`).
/// - Row 2 (`y = 2`): fully lit ramp (`v = 0.75`).
/// - Row 3 (`y = 3`): packed room uniforms:
///   - texel `(0, 3)`: `(rim_strength / 2, sky_refl / 2, diffuse_mult / 2, custom_flag)`
///   - texel `(1, 3)`: `(diffuse_tint.r, diffuse_tint.g, diffuse_tint.b, 1.0)`
#[derive(Resource, Clone)]
pub struct SwtorRampTexture {
    pub handle: Handle<Image>,
}

/// Packed two-color sky-elevation distance fog parameters stored in row 3 of
/// [`SwtorRampTexture`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SwtorFogParams {
    pub enabled: bool,
    pub is_two_color: bool,
    pub near: [f32; 3],
    pub far: [f32; 3],
    pub sky: [f32; 3],
    pub sky_boost: f32,
    pub start_m: f32,
    pub ramp_m: f32,
    pub min: f32,
    pub max: f32,
    pub colors_start_m: f32,
    pub colors_end_m: f32,
}

/// Builds the 64x4 RGBA8 pixel buffer for [`SwtorRampTexture`].
#[allow(clippy::too_many_arguments)]
pub fn build_ramp_pixels(
    shadow_samples: Option<&[[f32; 3]]>,
    lit_samples: Option<&[[f32; 3]]>,
    front: [f32; 3],
    side: [f32; 3],
    back: [f32; 3],
    diffuse_tint: [f32; 3],
    diffuse_mult: f32,
    rim_strength: f32,
    sky_refl_strength: f32,
    fog: SwtorFogParams,
    is_custom: bool,
) -> Vec<u8> {
    let mut pixels = vec![0u8; RAMP_WIDTH * RAMP_HEIGHT * 4];
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let sample_row = |samples: &[[f32; 3]], u: f32| -> [f32; 3] {
        let pos = u.clamp(0.0, 1.0) * (samples.len() - 1) as f32;
        let lo = (pos.floor() as usize).min(samples.len() - 1);
        let hi = (lo + 1).min(samples.len() - 1);
        lerp3(samples[lo], samples[hi], pos - lo as f32)
    };
    // Prevent pure-black back light in three_point profiles from crushing shadows.
    let eff_back = [
        back[0].max(side[0] * 0.45),
        back[1].max(side[1] * 0.45),
        back[2].max(side[2] * 0.45),
    ];

    for x in 0..RAMP_WIDTH {
        // Map texel center to NdotL in [-1.0, +1.0].
        let u = (x as f32 + 0.5) / RAMP_WIDTH as f32;
        let ndotl = (u - 0.5) * 2.0;

        let lit_col = if let Some(samples) = lit_samples
            && !samples.is_empty()
        {
            sample_row(samples, u)
        } else if ndotl >= 0.0 {
            lerp3(side, front, ndotl)
        } else {
            lerp3(side, eff_back, -ndotl)
        };

        // Shadowed row (`v = 0.25`): use the real shadowed row from SWTOR's 2D
        // ramp DDS when available.
        let shadow_col = if let Some(samples) = shadow_samples
            && !samples.is_empty()
        {
            sample_row(samples, u)
        } else if let Some(samples) = lit_samples
            && !samples.is_empty()
        {
            sample_row(samples, u * 0.65)
        } else {
            lerp3(eff_back, side, u * 0.75)
        };

        let mid_col = lerp3(shadow_col, lit_col, 0.5);

        for (row, col) in [(0usize, shadow_col), (1usize, mid_col), (2usize, lit_col)] {
            let idx = (row * RAMP_WIDTH + x) * 4;
            pixels[idx] = to_u8(col[0]);
            pixels[idx + 1] = to_u8(col[1]);
            pixels[idx + 2] = to_u8(col[2]);
            pixels[idx + 3] = 255;
        }
    }

    // Row 3: packed room lighting parameters (scaled by 0.25 so values up to
    // 4.0 such as `skyspec_intensity = 4.0` and `rimlight_intensity = 3.0` fit).
    let p0 = 3 * RAMP_WIDTH * 4;
    pixels[p0] = to_u8(rim_strength * 0.25);
    pixels[p0 + 1] = to_u8(sky_refl_strength * 0.25);
    pixels[p0 + 2] = to_u8(diffuse_mult * 0.25);
    pixels[p0 + 3] = if is_custom { 255 } else { 0 };

    let p1 = (3 * RAMP_WIDTH + 1) * 4;
    pixels[p1] = to_u8(diffuse_tint[0]);
    pixels[p1 + 1] = to_u8(diffuse_tint[1]);
    pixels[p1 + 2] = to_u8(diffuse_tint[2]);
    pixels[p1 + 3] = 255;

    // Texels (2..=6, 3): SWTOR two-color sky-elevation fog parameters.
    let p2 = (3 * RAMP_WIDTH + 2) * 4;
    pixels[p2] = to_u8(fog.near[0]);
    pixels[p2 + 1] = to_u8(fog.near[1]);
    pixels[p2 + 2] = to_u8(fog.near[2]);
    pixels[p2 + 3] = if fog.is_two_color { 255 } else { 0 };

    let p3 = (3 * RAMP_WIDTH + 3) * 4;
    pixels[p3] = to_u8(fog.far[0]);
    pixels[p3 + 1] = to_u8(fog.far[1]);
    pixels[p3 + 2] = to_u8(fog.far[2]);
    pixels[p3 + 3] = to_u8(fog.min);

    let p4 = (3 * RAMP_WIDTH + 4) * 4;
    pixels[p4] = to_u8(fog.sky[0]);
    pixels[p4 + 1] = to_u8(fog.sky[1]);
    pixels[p4 + 2] = to_u8(fog.sky[2]);
    pixels[p4 + 3] = to_u8(fog.max);

    let p5 = (3 * RAMP_WIDTH + 5) * 4;
    pixels[p5] = to_u8(fog.start_m / 512.0);
    pixels[p5 + 1] = to_u8(fog.ramp_m / 1024.0);
    pixels[p5 + 2] = to_u8(fog.colors_start_m / 512.0);
    pixels[p5 + 3] = to_u8(fog.colors_end_m / 1024.0);

    let p6 = (3 * RAMP_WIDTH + 6) * 4;
    pixels[p6] = to_u8(fog.sky_boost * 0.5);
    pixels[p6 + 1] = if fog.enabled { 255 } else { 0 };
    pixels[p6 + 2] = 0;
    pixels[p6 + 3] = 255;

    pixels
}

/// Builds a 64x4 RGBA8 [`Image`] with linear clamp-to-edge sampling from packed
/// ramp + fog pixels produced by [`build_ramp_pixels`].
pub fn make_ramp_image(pixels: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: RAMP_WIDTH as u32,
            height: RAMP_HEIGHT as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Creates the default 64x4 [`Image`] for [`SwtorRampTexture`].
pub fn default_ramp_image() -> Image {
    let pixels = build_ramp_pixels(
        None,
        None,
        [1.0, 0.98, 0.95],
        [0.42, 0.44, 0.48],
        [0.22, 0.24, 0.28],
        [1.0, 1.0, 1.0],
        1.0,
        0.55,
        0.30,
        SwtorFogParams::default(),
        false,
    );
    make_ramp_image(pixels)
}

/// Updates the shared [`SwtorRampTexture`] in place so every material in the
/// scene immediately adopts the new room's lighting ramp and parameters.
#[allow(clippy::too_many_arguments)]
pub fn update_swtor_ramp(
    images: &mut Assets<Image>,
    ramp: &SwtorRampTexture,
    shadow_samples: Option<&[[f32; 3]]>,
    lit_samples: Option<&[[f32; 3]]>,
    front: [f32; 3],
    side: [f32; 3],
    back: [f32; 3],
    diffuse_tint: [f32; 3],
    diffuse_mult: f32,
    rim_strength: f32,
    sky_refl_strength: f32,
    fog: SwtorFogParams,
) {
    if let Some(mut image) = images.get_mut(&ramp.handle) {
        image.data = Some(build_ramp_pixels(
            shadow_samples,
            lit_samples,
            front,
            side,
            back,
            diffuse_tint,
            diffuse_mult,
            rim_strength,
            sky_refl_strength,
            fog,
            true,
        ));
    }
}

/// A `StandardMaterial` extended with SWTOR's `Uber` lighting shader.
pub type UberMaterial = ExtendedMaterial<StandardMaterial, UberMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct UberMaterialUniform {
    pub spec_power_scale: f32,
    pub apply_contrast_gamma: u32,
    pub _pad0: u32,
    pub _pad1: u32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, UberMaterialUniform)]
pub struct UberMaterialExt {
    pub spec_power_scale: f32,
    pub apply_contrast_gamma: u32,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
}

impl From<&UberMaterialExt> for UberMaterialUniform {
    fn from(ext: &UberMaterialExt) -> Self {
        Self {
            spec_power_scale: ext.spec_power_scale,
            apply_contrast_gamma: ext.apply_contrast_gamma,
            _pad0: 0,
            _pad1: 0,
        }
    }
}

impl MaterialExtension for UberMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/uber.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/uber.wgsl".into()
    }
}

#[derive(Resource, Default)]
struct UpgradedUbers(HashMap<(AssetId<StandardMaterial>, AssetId<Image>), Handle<UberMaterial>>);

/// Registers the shared `swtor_lighting.wgsl` library, the `Uber` world shader,
/// the shared [`SwtorRampTexture`], and automatic upgrading of standard world
/// meshes to [`UberMaterial`].
pub struct UberPlugin;

const SWTOR_LIGHTING_SHADER_HANDLE: Handle<Shader> =
    uuid_handle!("8c3f7f82-4e4e-4b3a-9c52-2d8a0f9d1e01");

impl Plugin for UberPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            SWTOR_LIGHTING_SHADER_HANDLE,
            "swtor_lighting.wgsl",
            Shader::from_wgsl
        );
        embedded_asset!(app, "uber.wgsl");

        let ramp_handle = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(default_ramp_image());

        app.insert_resource(SwtorRampTexture {
            handle: ramp_handle.clone(),
        })
        .insert_resource(SwtorRoomRamps {
            outdoor: ramp_handle,
            by_room: HashMap::new(),
        })
        .add_plugins(MaterialPlugin::<UberMaterial>::default())
        .init_resource::<UpgradedUbers>()
        .add_systems(PostUpdate, upgrade_uber_materials);
    }
}

#[allow(clippy::type_complexity)]
fn upgrade_uber_materials(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &MeshMaterial3d<StandardMaterial>,
            Option<&RoomLighting>,
        ),
        (
            Changed<MeshMaterial3d<StandardMaterial>>,
            Without<PendingReveal>,
            Without<SkinMesh>,
            Without<HairMesh>,
            Without<EyeMesh>,
            Without<GarmentMesh>,
            Without<GlassMesh>,
            Without<IceMesh>,
            Without<SkydomeMesh>,
            Without<WaterMesh>,
            Without<HmsTerrainMesh>,
            Without<VegetationMesh>,
        ),
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut ubers: ResMut<Assets<UberMaterial>>,
    mut cache: ResMut<UpgradedUbers>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, room_light) in &query {
        let id = mat.0.id();
        let ramp_handle = room_light
            .map(|r| r.0.clone())
            .unwrap_or_else(|| ramp.handle.clone());
        let key = (id, ramp_handle.id());
        let uber_handle = if let Some(cached) = cache.0.get(&key) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            if base.unlit {
                continue;
            }
            let handle = ubers.add(UberMaterial {
                base: base.clone(),
                extension: UberMaterialExt {
                    spec_power_scale: 63.0,
                    apply_contrast_gamma: 1,
                    ramp_texture: ramp_handle,
                },
            });
            cache.0.insert(key, handle.clone());
            handle
        } else {
            continue;
        };
        if let Ok(mut ec) = commands.get_entity(entity) {
            ec.try_remove::<MeshMaterial3d<StandardMaterial>>()
                .try_insert(MeshMaterial3d(uber_handle));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_pixels_encode_rows_and_params() {
        let pixels = build_ramp_pixels(
            None,
            None,
            [1.0, 0.5, 0.0],
            [0.4, 0.4, 0.4],
            [0.1, 0.2, 0.3],
            [0.9, 0.8, 0.7],
            1.2,
            1.0,
            0.5,
            SwtorFogParams::default(),
            true,
        );
        assert_eq!(pixels.len(), RAMP_WIDTH * RAMP_HEIGHT * 4);
        // Row 2 right-most texel approaches front color (1.0, 0.5, 0.0).
        let lit_end = (2 * RAMP_WIDTH + (RAMP_WIDTH - 1)) * 4;
        assert!(pixels[lit_end] > 240);
        assert!(pixels[lit_end + 1] > 115 && pixels[lit_end + 1] < 140);
        assert!(pixels[lit_end + 2] < 15);
        // Row 3 texel 0 has custom flag = 255.
        let p0 = 3 * RAMP_WIDTH * 4;
        assert_eq!(pixels[p0 + 3], 255);
    }
}
