use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use fmt_swtor::fxspec::Curve;
use viewer::state::SharedInstall;

/// Cached `.dds` effect textures (including hue-baked and masked variants) and `.gr2` meshes.
#[derive(Resource, Default)]
pub struct FxTextureCache {
    pub(super) by_key: HashMap<(String, u64), Option<Handle<Image>>>,
    #[allow(clippy::type_complexity)]
    pub(super) models: HashMap<String, Option<Vec<(String, Handle<Mesh>)>>>,
    pub(super) quad: Option<Handle<Mesh>>,
}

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

pub(super) fn flipbook_uv(
    grid: [u32; 2],
    texture_number: u32,
    start_frame: f32,
    frame_move_dir: i8,
    anim_speed: f32,
    elapsed: f32,
    t: f32,
) -> bevy::math::Affine2 {
    let cols = grid[0].max(1);
    let rows = grid[1].max(1);
    if cols == 1 && rows == 1 {
        return bevy::math::Affine2::IDENTITY;
    }
    let total = cols * rows;
    let dir = if frame_move_dir < 0 { -1.0 } else { 1.0 };
    let frame = if texture_number > 0 {
        // HeroEngine `TextureNumber` is a cell bitmask on 2x2/4x4 sheets (e.g. 15 = 0b1111).
        if total <= 16 && texture_number >= total && (texture_number & ((1u32 << total) - 1)) != 0 {
            let mask = texture_number & ((1u32 << total) - 1);
            let mut choices = [0u32; 16];
            let mut count = 0usize;
            for bit in 0..total {
                if (mask & (1u32 << bit)) != 0 {
                    choices[count] = bit;
                    count += 1;
                }
            }
            let pick = (start_frame.max(0.0) as usize) % count.max(1);
            choices[pick]
        } else {
            (texture_number - 1) % total
        }
    } else if anim_speed > 0.0 {
        let raw = (start_frame + dir * elapsed * anim_speed).floor() as i64;
        raw.rem_euclid(total as i64) as u32
    } else {
        let frac = ((start_frame / total as f32) + dir * t.clamp(0.0, 0.9999)).rem_euclid(1.0);
        (frac * total as f32).floor() as u32 % total
    };
    let col = frame % cols;
    let row = frame / cols;
    let sx = 1.0 / cols as f32;
    let sy = 1.0 / rows as f32;
    bevy::math::Affine2::from_scale_angle_translation(
        Vec2::new(sx, sy),
        0.0,
        Vec2::new(col as f32 * sx, row as f32 * sy),
    )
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

/// Maps D3D9 particle blend states (`SourceBlend`, `DestBlend`) to a Bevy
/// `AlphaMode` and compact batch key tag (`0=Blend, 1=Add, 2=Premultiplied, 3=Multiply`).
#[inline]
pub(super) fn particle_alpha_mode(
    source_blend: u32,
    dest_blend: u32,
    additive: bool,
    src_one: bool,
) -> (AlphaMode, u8) {
    if (source_blend == 9 && dest_blend == 1) || (source_blend == 1 && dest_blend == 3) {
        (AlphaMode::Multiply, 3)
    } else if additive {
        (AlphaMode::Add, 1)
    } else if src_one {
        (AlphaMode::Premultiplied, 2)
    } else {
        (AlphaMode::Blend, 0)
    }
}

/// Samples a four-component colour curve into up to four GPU hue-ramp stops
/// (`xyz` = RGB colour, `w` = authored luminance stop position).
/// When the curve has fewer than four keys, `hue3` is `Vec4::ZERO` so the
/// shader evaluates the three-stop path.
pub(super) fn curve_to_four_hue_stops(ramp: &Curve<[f32; 4]>) -> (Vec4, Vec4, Vec4, Vec4) {
    if ramp.keys.len() >= 4 {
        let k0 = ramp.keys[0];
        let k1 = ramp.keys[ramp.keys.len() / 3];
        let k2 = ramp.keys[(ramp.keys.len() * 2) / 3];
        let k3 = ramp.keys[ramp.keys.len() - 1];
        return (
            Vec4::new(k0.value[0], k0.value[1], k0.value[2], k0.t),
            Vec4::new(k1.value[0], k1.value[1], k1.value[2], k1.t),
            Vec4::new(k2.value[0], k2.value[1], k2.value[2], k2.t),
            Vec4::new(k3.value[0], k3.value[1], k3.value[2], k3.t),
        );
    }
    let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
    (h0, h1, h2, Vec4::ZERO)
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
        }
    }
}

impl MaterialExtension for ProjectorDecalExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/projector_decal.wgsl".into()
    }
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

pub(super) enum BillboardMat {
    Standard(Handle<StandardMaterial>),
    Soft(Handle<SoftParticleMaterial>),
}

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
