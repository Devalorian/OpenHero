use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
    MeshPipelineKey,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, Extent3d,
    RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension,
    TextureFormat,
};
use bevy::shader::{ShaderDefVal, ShaderRef};
use fmt_swtor::fxspec::Curve;
use viewer::state::SharedInstall;

/// Cached `.dds` effect textures (including hue-baked and masked variants) and `.gr2` meshes.
#[derive(Resource, Default)]
pub struct FxTextureCache {
    pub(super) by_key: HashMap<(String, u64), Option<Handle<Image>>>,
    #[allow(clippy::type_complexity)]
    pub(super) models: HashMap<String, Option<Vec<(String, Handle<Mesh>)>>>,
    pub(super) quad: Option<Handle<Mesh>>,
    /// The six faces an attached `*CUBE*` projector draws its volume with.
    pub(super) volume: Option<Handle<Mesh>>,
}

/// How far inside the projection volume's boundary the box's faces sit.
///
/// The client feathers the last quarter of the volume to nothing, so a face
/// drawn on the boundary would fade out along its whole width. The inset puts
/// the faces inside that band, which leaves a visible face with a soft rim.
const PROJECTOR_VOLUME_INSET: f32 = 0.92;

pub(super) fn hash_ramp(ramp: Option<&Curve<[f32; 4]>>) -> u64 {
    let Some(ramp) = ramp else {
        return 0;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for k in &ramp.keys {
        k.t.to_bits().hash(&mut h);
        for c in k.value {
            c.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

pub(super) fn hash_str_opt(s: Option<&str>) -> u64 {
    let Some(s) = s else {
        return 0;
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    0x4d41_534bu64.hash(&mut h);
    s.hash(&mut h);
    h.finish()
}

impl FxTextureCache {
    pub(super) fn quad_mesh(&mut self, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.quad
            .get_or_insert_with(|| meshes.add(Mesh::from(Rectangle::new(1.0, 1.0))))
            .clone()
    }

    /// A unit box for an attached `*CUBE*` projector's volume, with half
    /// extents of `PROJECTOR_VOLUME_INSET` and one texture repeat per face.
    /// The box carries its own normals and winding, so the near faces survive
    /// back-face culling and the shader's angle term sees the face normal the
    /// client would see on a surface lying in the same plane.
    pub(super) fn volume_mesh(&mut self, meshes: &mut Assets<Mesh>) -> Handle<Mesh> {
        self.volume
            .get_or_insert_with(|| {
                let side = 2.0 * PROJECTOR_VOLUME_INSET;
                meshes.add(Mesh::from(Cuboid::new(side, side, side)))
            })
            .clone()
    }

    pub(super) fn texture_opt(
        &mut self,
        path: Option<&str>,
        hue_ramp: Option<&Curve<[f32; 4]>>,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let path = path?;
        let key = (path.to_string(), hash_ramp(hue_ramp));
        if let Some(cached) = self.by_key.get(&key) {
            return cached.clone();
        }
        let decoded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
            .map(|mut dds| {
                if let Some(ramp) = hue_ramp {
                    let has_alpha = dds.rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 250);
                    for px in dds.rgba.as_chunks_mut::<4>().0 {
                        let lum = crate::fx_eval::eval_hue_luminance(
                            px[0] as f32 / 255.0,
                            px[1] as f32 / 255.0,
                            px[2] as f32 / 255.0,
                        );
                        let c = ramp.sample(lum);
                        px[0] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                        px[1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                        px[2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
                        let dark_fade = (lum * 4.0).clamp(0.0, 1.0);
                        let src_a = if has_alpha {
                            (px[3] as f32 / 255.0) * dark_fade
                        } else {
                            lum
                        };
                        px[3] = (src_a * c[3].clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                }
                images.add(Image::new(
                    Extent3d {
                        width: dds.width,
                        height: dds.height,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    dds.rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    bevy::asset::RenderAssetUsages::RENDER_WORLD,
                ))
            });
        self.by_key.insert(key, decoded.clone());
        decoded
    }

    /// Loads an effect texture with no baked hue and the given address mode.
    /// A lightning node's texture repeats when the node tiles its texture,
    /// and clamps at its edges otherwise.
    pub(super) fn texture_addressed(
        &mut self,
        path: Option<&str>,
        repeat: bool,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let path = path?;
        let key = (path.to_string(), if repeat { 0x5245_5045_4154u64 } else { 0x434c_414d_50u64 });
        if let Some(cached) = self.by_key.get(&key) {
            return cached.clone();
        }
        let mode = if repeat {
            bevy::image::ImageAddressMode::Repeat
        } else {
            bevy::image::ImageAddressMode::ClampToEdge
        };
        let decoded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
            .map(|dds| {
                let mut image = Image::new(
                    Extent3d {
                        width: dds.width,
                        height: dds.height,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    dds.rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    bevy::asset::RenderAssetUsages::RENDER_WORLD,
                );
                image.sampler = bevy::image::ImageSampler::Descriptor(bevy::image::ImageSamplerDescriptor {
                    address_mode_u: mode,
                    address_mode_v: mode,
                    mag_filter: bevy::image::ImageFilterMode::Linear,
                    min_filter: bevy::image::ImageFilterMode::Linear,
                    mipmap_filter: bevy::image::ImageFilterMode::Linear,
                    ..default()
                });
                images.add(image)
            });
        self.by_key.insert(key, decoded.clone());
        decoded
    }

    /// Loads a ground projector texture and bakes an optional hue ramp using
    /// the `(0.33, 0.34, 0.33)` luminance weights. Edge falloff is executed
    /// in `projector_decal.wgsl` rather than baked on the CPU.
    pub(super) fn texture_projector(
        &mut self,
        path: Option<&str>,
        hue_ramp: Option<&Curve<[f32; 4]>>,
        _scrolling: bool,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        self.texture_opt(path, hue_ramp, install, images)
    }

    pub(super) fn texture_masked(
        &mut self,
        path: Option<&str>,
        mask_path: Option<&str>,
        install: Option<&SharedInstall>,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let Some(mask_path) = mask_path else {
            return self.texture_opt(path, None, install, images);
        };
        let path = path?;
        let key = (path.to_string(), hash_str_opt(Some(mask_path)));
        if let Some(cached) = self.by_key.get(&key) {
            return cached.clone();
        }
        let mask_dds = install
            .and_then(|s| s.0.read(mask_path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok());
        let decoded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::dds::read(&bytes).ok())
            .map(|mut dds| {
                if let Some(mask) = &mask_dds
                    && mask.width > 0
                    && mask.height > 0
                    && dds.width > 0
                    && dds.height > 0
                {
                    let dw = dds.width as usize;
                    let dh = dds.height as usize;
                    let mw = mask.width as usize;
                    let mh = mask.height as usize;
                    for y in 0..dh {
                        let my = (y * mh) / dh;
                        for x in 0..dw {
                            let mx = (x * mw) / dw;
                            let mi = (my * mw + mx) * 4;
                            let m_lum = (0.299 * mask.rgba[mi] as f32
                                + 0.587 * mask.rgba[mi + 1] as f32
                                + 0.114 * mask.rgba[mi + 2] as f32)
                                / 255.0;
                            let m_alpha = mask.rgba[mi + 3] as f32 / 255.0;
                            let m_factor = m_lum * m_alpha;
                            let di = (y * dw + x) * 4;
                            dds.rgba[di] = (dds.rgba[di] as f32 * m_factor).round() as u8;
                            dds.rgba[di + 1] = (dds.rgba[di + 1] as f32 * m_factor).round() as u8;
                            dds.rgba[di + 2] = (dds.rgba[di + 2] as f32 * m_factor).round() as u8;
                            dds.rgba[di + 3] = (dds.rgba[di + 3] as f32 * m_factor).round() as u8;
                        }
                    }
                }
                images.add(Image::new(
                    Extent3d {
                        width: dds.width,
                        height: dds.height,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    dds.rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    bevy::asset::RenderAssetUsages::RENDER_WORLD,
                ))
            });
        self.by_key.insert(key, decoded.clone());
        decoded
    }

    pub(super) fn model_meshes(
        &mut self,
        path: &str,
        install: Option<&SharedInstall>,
        meshes: &mut Assets<Mesh>,
    ) -> Option<Vec<(String, Handle<Mesh>)>> {
        if let Some(cached) = self.models.get(path) {
            return cached.clone();
        }
        let loaded = install
            .and_then(|s| s.0.read(path))
            .and_then(Result::ok)
            .and_then(|bytes| fmt_swtor::gr2::read(&bytes).ok())
            .map(|model| {
                viewer::model::meshes(&model)
                    .into_iter()
                    .map(|(mat_name, m)| (mat_name, meshes.add(m)))
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty());
        self.models.insert(path.to_string(), loaded.clone());
        loaded
    }
}

/// Packs HeroEngine's `bloomMaterialParams` (`GetBloomMaterialParams`) for all
/// six `BloomMode` values (`0=NONE, 1=LOW, 2=MEDIUM, 3=HIGH, 4=GLOWONLY, 5=FULLBASE_MEDIUM`).
/// When `bloom_enabled` is false, folds `0.25 * out.y` into `out.x` and zeroes `out.y`.
#[inline]
pub fn pack_bloom_material_params(bloom_mode: u8, bloom_enabled: bool) -> (f32, f32) {
    let (base, bloom) = match bloom_mode {
        0 => (1.0, 0.0),
        1 => (0.8, 0.2),
        2 => (0.65, 0.5),
        3 => (0.5, 1.0),
        4 => (0.1, 1.5),
        5 => (1.0, 1.0),
        _ => (0.65, 0.5),
    };
    if bloom_enabled {
        (base, bloom)
    } else {
        (base + 0.25 * bloom, 0.0)
    }
}

/// Converts `bloomMaterialParams` `(base, bloom)` into a calibrated HDR emissive
/// weight for Bevy's single-target HDR bloom pipeline.
#[inline]
pub fn bloom_hdr_weight(bloom_mode: u8, bloom_enabled: bool) -> f32 {
    let (base, bloom) = pack_bloom_material_params(bloom_mode, bloom_enabled);
    (base + bloom * 1.25).max(0.05)
}

/// Packs a hue ramp into the four `ParticleHue` shader stops the way the
/// client does for a lightning node. Each stop is an RGB colour with its
/// position along the brightness scale in `w`.
///
/// The client reads the ramp's first four keys, or keys two to five when the
/// ramp has more than four. The first stop's position must be above -1, or it
/// becomes -0.999. Each later position must be above the one before it, or it
/// becomes the one before it plus 0.001. A missing key repeats the last colour.
/// A ramp that is not a keyed colour curve gives the stops 0, 0.25, 0.5 and
/// 0.75 in grey, each placed at its own value.
pub(super) fn client_hue_stops(ramp: Option<&fmt_swtor::fxparam::ColorParam>) -> [Vec4; 4] {
    let Some(fmt_swtor::fxparam::ColorParam::Tv(tv)) = ramp else {
        return [Vec4::ZERO, Vec4::splat(0.25), Vec4::splat(0.5), Vec4::splat(0.75)];
    };
    let skip = usize::from(tv.keys.len() > 4);
    let mut keys = tv.keys.iter().skip(skip);
    let mut rgb = [1.0f32; 3];
    let mut out = [Vec4::ZERO; 4];
    let mut w = match keys.next() {
        Some(k) => {
            rgb = [k.value[0], k.value[1], k.value[2]];
            if -1.0 < k.t { k.t } else { -0.999 }
        }
        None => -0.999,
    };
    out[0] = Vec4::new(rgb[0], rgb[1], rgb[2], w);
    for stop in out.iter_mut().skip(1) {
        let mut t = w;
        if let Some(k) = keys.next() {
            rgb = [k.value[0], k.value[1], k.value[2]];
            t = k.t;
        }
        if w >= t {
            t = (f64::from(w) + 0.001) as f32;
        }
        *stop = Vec4::new(rgb[0], rgb[1], rgb[2], t);
        w = t;
    }
    out
}

/// Samples a four-component colour curve into three GPU hue-ramp stops
/// (`xyz` = RGB colour, `w` = authored luminance stop position).
pub(super) fn curve_to_three_hue_stops(ramp: &Curve<[f32; 4]>) -> (Vec4, Vec4, Vec4) {
    if ramp.keys.len() >= 3 {
        let first = ramp.keys[0];
        let mid = ramp.keys[ramp.keys.len() / 2];
        let last = ramp.keys[ramp.keys.len() - 1];
        return (
            Vec4::new(first.value[0], first.value[1], first.value[2], first.t),
            Vec4::new(mid.value[0], mid.value[1], mid.value[2], mid.t),
            Vec4::new(last.value[0], last.value[1], last.value[2], last.t),
        );
    }
    let s0 = ramp.sample(0.0);
    let s1 = ramp.sample(0.5);
    let s2 = ramp.sample(1.0);
    (
        Vec4::new(s0[0], s0[1], s0[2], 0.0),
        Vec4::new(s1[0], s1[1], s1[2], 0.5),
        Vec4::new(s2[0], s2[1], s2[2], 1.0),
    )
}

/// A `StandardMaterial` extended with per-pixel depth-buffer soft particle fading,
/// optional GPU three-stop hue ramp, bloom gain, and second-texture masking/erosion.
pub type SoftParticleMaterial = ExtendedMaterial<StandardMaterial, SoftParticleExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SoftParticleUniform {
    pub max_depth: f32,
    pub is_additive: u32,
    pub sharpness: f32,
    pub blur_factor: f32,
    pub normal_curvature: f32,
    pub reflect_strength: f32,
    pub has_mask: u32,
    pub tex2_atlassed: u32,
    pub mask_uv_scale: Vec2,
    pub mask_uv_offset: Vec2,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub hue3: Vec4,
    pub use_hue_ramp: u32,
    pub bloom_gain: f32,
    pub erode_threshold: f32,
    pub lit_intensity: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, SoftParticleUniform)]
pub struct SoftParticleExt {
    pub max_depth: f32,
    pub is_additive: u32,
    pub sharpness: f32,
    pub blur_factor: f32,
    pub normal_curvature: f32,
    pub reflect_strength: f32,
    pub has_mask: u32,
    pub tex2_atlassed: u32,
    pub mask_uv_scale: Vec2,
    pub mask_uv_offset: Vec2,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub hue3: Vec4,
    pub use_hue_ramp: u32,
    pub bloom_gain: f32,
    pub erode_threshold: f32,
    pub lit_intensity: f32,
    #[texture(101)]
    #[sampler(102)]
    pub mask_texture: Option<Handle<Image>>,
}

impl From<&SoftParticleExt> for SoftParticleUniform {
    fn from(ext: &SoftParticleExt) -> Self {
        Self {
            max_depth: ext.max_depth,
            is_additive: ext.is_additive,
            sharpness: ext.sharpness,
            blur_factor: ext.blur_factor,
            normal_curvature: ext.normal_curvature,
            reflect_strength: ext.reflect_strength,
            has_mask: ext.has_mask,
            tex2_atlassed: ext.tex2_atlassed,
            mask_uv_scale: ext.mask_uv_scale,
            mask_uv_offset: ext.mask_uv_offset,
            hue0: ext.hue0,
            hue1: ext.hue1,
            hue2: ext.hue2,
            hue3: ext.hue3,
            use_hue_ramp: ext.use_hue_ramp,
            bloom_gain: ext.bloom_gain,
            erode_threshold: ext.erode_threshold,
            lit_intensity: ext.lit_intensity,
        }
    }
}

impl MaterialExtension for SoftParticleExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/soft_particle.wgsl".into()
    }
}

/// Fresnel-modulated character/UVSPACE, planar, and 3D volume projector decal material.
pub type ProjectorDecalMaterial = ExtendedMaterial<StandardMaterial, ProjectorDecalExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct ProjectorDecalUniform {
    pub fresnel_edge: f32,
    pub fresnel_facing: f32,
    pub is_additive: u32,
    pub intensity: f32,
    pub project_two_sided: u32,
    pub box_falloff: u32,
    pub use_hue_ramp: u32,
    pub has_layer1: u32,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub world_to_proj: Mat4,
    pub layer1_blend_mode: u32,
    pub layer1_use_hue_ramp: u32,
    pub layer1_intensity: f32,
    pub _pad1: u32,
    pub layer1_uv_scale_offset: Vec4,
    pub layer1_color: Vec4,
    pub layer1_hue0: Vec4,
    pub layer1_hue1: Vec4,
    pub layer1_hue2: Vec4,
    /// Layer 1 `(fresnel_edge, fresnel_facing, cos(start angle), cos(stop angle))`.
    pub fresnel1: Vec4,
    /// Layer 0 `(angle term on, cos(start), cos(stop), 0)`.
    pub angle0: Vec4,
    /// Layer 1 `(angle term on, cos(start), cos(stop), 0)`.
    pub angle1: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(101, ProjectorDecalUniform)]
pub struct ProjectorDecalExt {
    pub fresnel_edge: f32,
    pub fresnel_facing: f32,
    pub is_additive: u32,
    pub intensity: f32,
    pub project_two_sided: u32,
    pub box_falloff: u32,
    pub use_hue_ramp: u32,
    pub has_layer1: u32,
    pub hue0: Vec4,
    pub hue1: Vec4,
    pub hue2: Vec4,
    pub world_to_proj: Mat4,
    pub layer1_blend_mode: u32,
    pub layer1_use_hue_ramp: u32,
    pub layer1_intensity: f32,
    pub layer1_uv_scale_offset: Vec4,
    pub layer1_color: Vec4,
    pub layer1_hue0: Vec4,
    pub layer1_hue1: Vec4,
    pub layer1_hue2: Vec4,
    pub fresnel1: Vec4,
    pub angle0: Vec4,
    pub angle1: Vec4,
    #[texture(102)]
    #[sampler(103)]
    pub layer1_texture: Option<Handle<Image>>,
}

impl From<&ProjectorDecalExt> for ProjectorDecalUniform {
    fn from(ext: &ProjectorDecalExt) -> Self {
        Self {
            fresnel_edge: ext.fresnel_edge,
            fresnel_facing: ext.fresnel_facing,
            is_additive: ext.is_additive,
            intensity: ext.intensity,
            project_two_sided: ext.project_two_sided,
            box_falloff: ext.box_falloff,
            use_hue_ramp: ext.use_hue_ramp,
            has_layer1: ext.has_layer1,
            hue0: ext.hue0,
            hue1: ext.hue1,
            hue2: ext.hue2,
            world_to_proj: ext.world_to_proj,
            layer1_blend_mode: ext.layer1_blend_mode,
            layer1_use_hue_ramp: ext.layer1_use_hue_ramp,
            layer1_intensity: ext.layer1_intensity,
            _pad1: 0,
            layer1_uv_scale_offset: ext.layer1_uv_scale_offset,
            layer1_color: ext.layer1_color,
            layer1_hue0: ext.layer1_hue0,
            layer1_hue1: ext.layer1_hue1,
            layer1_hue2: ext.layer1_hue2,
            fresnel1: ext.fresnel1,
            angle0: ext.angle0,
            angle1: ext.angle1,
        }
    }
}

impl MaterialExtension for ProjectorDecalExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/projector_decal.wgsl".into()
    }

    /// Replaces Bevy's additive blend state with the one the client uses.
    ///
    /// The client draws an additive projector with a source factor of one and
    /// a destination factor of one, so the projection adds its colour to the
    /// scene. Bevy has no alpha mode for that pair: `AlphaMode::Add` draws with
    /// a source factor of one and a destination factor of one minus source
    /// alpha, and multiplies the colour by the shader alpha first. The
    /// projector material still asks for `AlphaMode::Add` so that Bevy sorts
    /// and draws it in the transparent pass, and the blend state and the
    /// premultiply are replaced here.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if !key
            .mesh_key
            .contains(MeshPipelineKey::BLEND_PREMULTIPLIED_ALPHA)
        {
            return Ok(());
        }
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        descriptor.vertex.shader_defs.retain(|def| !is_premultiply_def(def));
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.shader_defs.retain(|def| !is_premultiply_def(def));
            if let Some(Some(target)) = fragment.targets.first_mut() {
                target.blend = Some(BlendState {
                    color: add,
                    alpha: add,
                });
            }
        }
        Ok(())
    }
}

/// Whether a shader definition belongs to Bevy's premultiplied-alpha path.
///
/// `BLEND_PREMULTIPLIED_ALPHA` makes the post-lighting step multiply the
/// colour by the alpha and then write an alpha of zero. A source factor of
/// one must not carry that, so both definitions are dropped for the projector.
fn is_premultiply_def(def: &ShaderDefVal) -> bool {
    matches!(
        def,
        ShaderDefVal::Bool(name, true)
            if name == "PREMULTIPLY_ALPHA" || name == "BLEND_PREMULTIPLIED_ALPHA"
    )
}

/// Active Fresnel character-decal shell controller from a `UVSPACE` or character-only projector.
#[derive(Component)]
pub struct FxDecalShell {
    pub(super) age: f32,
    pub(super) duration: f32,
    pub(super) u_scroll: f32,
    pub(super) v_scroll: f32,
    pub(super) u_tile: f32,
    pub(super) v_tile: f32,
    pub(super) base_intensity: f32,
    pub(super) fade_in: Option<Curve<f32>>,
    pub(super) fade_out: Option<Curve<f32>>,
    pub(super) material: Handle<ProjectorDecalMaterial>,
    pub(super) overlays: Vec<Entity>,
}

/// Tag placed on skinned decal overlay entities pointing back to their [`FxDecalShell`] controller.
#[derive(Component)]
pub struct FxDecalOverlay(pub(super) Entity);

/// Marker component for FX models that opt out of external surface projectors.
#[derive(Component)]
pub struct IgnoreExternalProjectors;

/// Surface inclusion flags for an active world projector.
#[derive(Component)]
pub struct ProjectorSurfaceMask {
    pub speed_tree: bool,
    pub water: bool,
}

/// Per-frame UV scroll/tile parameters for a single-pass projector `_layer1`.
#[derive(Component, Clone, Copy)]
pub struct FxProjectorLayer1Scroll {
    pub u_scroll: f32,
    pub v_scroll: f32,
    pub u_tile: f32,
    pub v_tile: f32,
}

/// Advances active Fresnel character-decal shells (`UVSPACE` / character projectors).
pub fn step_decal_shells(
    mut commands: Commands,
    time: Res<Time>,
    mut decal_materials: ResMut<Assets<ProjectorDecalMaterial>>,
    mut decal_shells: Query<(Entity, &mut FxDecalShell)>,
    decal_overlays: Query<(Entity, &FxDecalOverlay)>,
) {
    let dt = time.delta_secs();
    for (ov_ent, ov) in &decal_overlays {
        if decal_shells.get(ov.0).is_err() {
            commands.entity(ov_ent).try_despawn();
        }
    }
    for (entity, mut shell) in &mut decal_shells {
        shell.age += dt;
        if shell.age >= shell.duration {
            for ov in shell.overlays.drain(..) {
                commands.entity(ov).try_despawn();
            }
            commands.entity(entity).try_despawn();
            continue;
        }
        let t = (shell.age / shell.duration.max(0.05)).clamp(0.0, 1.0);
        let mut fade = (1.0 - t).powf(0.7);
        if let Some(fi) = &shell.fade_in {
            fade *= fi.sample_at(shell.age, shell.duration).clamp(0.0, 2.0);
        }
        if let Some(fo) = &shell.fade_out {
            fade *= fo.sample_at(shell.age, shell.duration).clamp(0.0, 2.0);
        }
        if let Some(mut mat) = decal_materials.get_mut(&shell.material) {
            mat.extension.intensity = (shell.base_intensity * fade).clamp(0.0, 4.0);
            if shell.u_scroll != 0.0
                || shell.v_scroll != 0.0
                || shell.u_tile != 1.0
                || shell.v_tile != 1.0
            {
                mat.base.uv_transform = bevy::math::Affine2::from_scale_angle_translation(
                    Vec2::new(shell.u_tile, shell.v_tile),
                    0.0,
                    Vec2::new(shell.u_scroll * shell.age, shell.v_scroll * shell.age),
                );
            }
        }
    }
}

/// The fresnel curves of a live projector, sampled every frame at its age.
///
/// The client evaluates `_fxFresnelFacing` and `_fxFresnelEdge` per frame with
/// the same clock as every other curve, so a shield whose curves ramp up gets
/// brighter over its life instead of keeping its first value.
#[derive(Component)]
pub struct FxProjectorFresnel {
    pub(super) age: f32,
    pub(super) duration: f32,
    pub(super) edge0: Option<Curve<f32>>,
    pub(super) facing0: Option<Curve<f32>>,
    pub(super) edge1: Option<Curve<f32>>,
    pub(super) facing1: Option<Curve<f32>>,
    pub(super) material: Handle<ProjectorDecalMaterial>,
}

fn fresnel_at(c: Option<&Curve<f32>>, age: f32, duration: f32) -> f32 {
    c.map(|c| c.sample_at(age, duration)).unwrap_or(1.0)
}

/// Advances every projector's fresnel curves and writes them into its material.
pub fn step_projector_fresnel(
    time: Res<Time>,
    mut decal_materials: ResMut<Assets<ProjectorDecalMaterial>>,
    mut fresnels: Query<&mut FxProjectorFresnel>,
) {
    let dt = time.delta_secs();
    for mut f in &mut fresnels {
        f.age += dt;
        let edge0 = fresnel_at(f.edge0.as_ref(), f.age, f.duration);
        let face0 = fresnel_at(f.facing0.as_ref(), f.age, f.duration);
        let edge1 = fresnel_at(f.edge1.as_ref(), f.age, f.duration);
        let face1 = fresnel_at(f.facing1.as_ref(), f.age, f.duration);
        if let Some(mut mat) = decal_materials.get_mut(&f.material) {
            mat.extension.fresnel_edge = edge0;
            mat.extension.fresnel_facing = face0;
            mat.extension.fresnel1.x = edge1;
            mat.extension.fresnel1.y = face1;
        }
    }
}
