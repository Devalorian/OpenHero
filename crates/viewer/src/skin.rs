//! Custom Bevy PBR material extension for character skin (`SkinB`).
//!
//! Implements SWTOR's `SkinB#firstPass` shader: age normal map and 4-channel
//! masked animated wrinkle normal composition, 3-tap RGB-split subsurface ramp
//! lighting, `+0.1125` shadow lift, `0.625` specular scale, `FlushTone` and
//! `FleshBrightness` velvet sheen, stylized rim, hemisphere sky reflection,
//! and additive local lights.

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::SwtorRampTexture;

/// A `StandardMaterial` extended with SWTOR's `SkinB` subsurface shading.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SkinMaterialUniform {
    pub flush_tone: Vec4,
    pub flesh_brightness: f32,
    pub sharpen: f32,
    pub wrinkle_intensity: f32,
    pub flags: u32,
    pub wrinkle_mult1: Vec4,
    pub wrinkle_mult2: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, SkinMaterialUniform)]
pub struct SkinMaterialExt {
    pub flush_tone: Vec4,
    pub flesh_brightness: f32,
    pub sharpen: f32,
    pub wrinkle_intensity: f32,
    /// Bit 0 = has `age_map`, bit 1 = has `wrinkle_map` + `wrinkle_mask`.
    pub flags: u32,
    pub wrinkle_mult1: Vec4,
    pub wrinkle_mult2: Vec4,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
    #[texture(103)]
    #[sampler(104)]
    pub age_map: Option<Handle<Image>>,
    #[texture(105)]
    #[sampler(106)]
    pub wrinkle_map: Option<Handle<Image>>,
    #[texture(107)]
    #[sampler(108)]
    pub wrinkle_mask: Option<Handle<Image>>,
}

impl From<&SkinMaterialExt> for SkinMaterialUniform {
    fn from(ext: &SkinMaterialExt) -> Self {
        Self {
            flush_tone: ext.flush_tone,
            flesh_brightness: ext.flesh_brightness,
            sharpen: ext.sharpen,
            wrinkle_intensity: ext.wrinkle_intensity,
            flags: ext.flags,
            wrinkle_mult1: ext.wrinkle_mult1,
            wrinkle_mult2: ext.wrinkle_mult2,
        }
    }
}

impl MaterialExtension for SkinMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/skin.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/skin.wgsl".into()
    }
}

/// Marker attached to skin mesh entities so `SkinPlugin` upgrades their
/// `StandardMaterial` into a `SkinMaterial`.
#[derive(Component, Clone)]
pub struct SkinMesh {
    pub flush_tone: Vec3,
    pub flesh_brightness: f32,
    pub age_map: Option<Handle<Image>>,
    pub wrinkle_map: Option<Handle<Image>>,
    pub wrinkle_mask: Option<Handle<Image>>,
    pub wrinkle_intensity: f32,
    pub wrinkle_mult1: [f32; 4],
    pub wrinkle_mult2: [f32; 4],
}

#[derive(Resource, Default)]
struct UpgradedSkins(HashMap<(AssetId<StandardMaterial>, [u32; 4]), Handle<SkinMaterial>>);

impl crate::upgrades::ForgetMaterials for UpgradedSkins {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|(id, _), _| !gone.contains(id));
    }
}

/// Registers the embedded skin fragment shader, `SkinMaterial` plugin, and the
/// automatic upgrade system for tagged skin meshes.
pub struct SkinPlugin;

impl Plugin for SkinPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "skin.wgsl");
        app.add_plugins(MaterialPlugin::<SkinMaterial>::default())
            .init_resource::<UpgradedSkins>()
            .add_systems(PostUpdate, upgrade_skin_materials)
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedSkins>);
    }
}

fn upgrade_skin_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>, &SkinMesh), Added<SkinMesh>>,
    standard: Res<Assets<StandardMaterial>>,
    mut skins: ResMut<Assets<SkinMaterial>>,
    mut cache: ResMut<UpgradedSkins>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, skin) in &query {
        let id = mat.0.id();
        let key = (
            id,
            [
                skin.flush_tone.x.to_bits(),
                skin.flush_tone.y.to_bits(),
                skin.flush_tone.z.to_bits(),
                skin.flesh_brightness.to_bits(),
            ],
        );
        let skin_handle = if let Some(cached) = cache.0.get(&key) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let mut flags = 0u32;
            if skin.age_map.is_some() {
                flags |= 1;
            }
            if skin.wrinkle_map.is_some() && skin.wrinkle_mask.is_some() {
                flags |= 2;
            }
            let handle = skins.add(SkinMaterial {
                base: base.clone(),
                extension: SkinMaterialExt {
                    flush_tone: skin.flush_tone.extend(1.0),
                    flesh_brightness: skin.flesh_brightness,
                    sharpen: 0.0,
                    wrinkle_intensity: skin.wrinkle_intensity,
                    flags,
                    wrinkle_mult1: Vec4::from_array(skin.wrinkle_mult1),
                    wrinkle_mult2: Vec4::from_array(skin.wrinkle_mult2),
                    ramp_texture: ramp.handle.clone(),
                    age_map: skin.age_map.clone(),
                    wrinkle_map: skin.wrinkle_map.clone(),
                    wrinkle_mask: skin.wrinkle_mask.clone(),
                },
            });
            cache.0.insert(key, handle.clone());
            handle
        } else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(skin_handle));
    }
}
