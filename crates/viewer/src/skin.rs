//! Custom Bevy PBR material extension for character skin (`SkinB`).
//!
//! Replaces flat emissive skin lift with normal-aware wrapped diffuse lighting
//! and subsurface terminator tinting using the `.mat` `FlushTone` and
//! `FleshBrightness` parameters.

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

/// A `StandardMaterial` extended with wrapped subsurface skin shading.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SkinMaterialUniform {
    pub flush_tone: Vec4,
    pub flesh_brightness: f32,
    pub sharpen: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, SkinMaterialUniform)]
pub struct SkinMaterialExt {
    pub flush_tone: Vec4,
    pub flesh_brightness: f32,
    pub sharpen: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

impl From<&SkinMaterialExt> for SkinMaterialUniform {
    fn from(ext: &SkinMaterialExt) -> Self {
        Self {
            flush_tone: ext.flush_tone,
            flesh_brightness: ext.flesh_brightness,
            sharpen: ext.sharpen,
            _pad1: 0.0,
            _pad2: 0.0,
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
#[derive(Component, Clone, Copy)]
pub struct SkinMesh {
    pub flush_tone: Vec3,
    pub flesh_brightness: f32,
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
            let handle = skins.add(SkinMaterial {
                base: base.clone(),
                extension: SkinMaterialExt {
                    flush_tone: skin.flush_tone.extend(1.0),
                    flesh_brightness: skin.flesh_brightness,
                    sharpen: 0.0,
                    _pad1: 0.0,
                    _pad2: 0.0,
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
