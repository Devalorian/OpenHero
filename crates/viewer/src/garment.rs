//! Custom Bevy PBR material extension for character clothing and armor.
//!
//! Adds an opt-in 5-tap Contrast Adaptive Sharpening (CAS) pass that can be
//! enabled during conversations without extra texture memory.

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

/// A `StandardMaterial` extended with opt-in conversation texture sharpening.
pub type GarmentMaterial = ExtendedMaterial<StandardMaterial, GarmentMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct GarmentMaterialUniform {
    pub sharpen: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
#[uniform(100, GarmentMaterialUniform)]
pub struct GarmentMaterialExt {
    pub sharpen: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

impl From<&GarmentMaterialExt> for GarmentMaterialUniform {
    fn from(ext: &GarmentMaterialExt) -> Self {
        Self {
            sharpen: ext.sharpen,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        }
    }
}

impl MaterialExtension for GarmentMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/garment.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/garment.wgsl".into()
    }
}

/// Marker attached to character garment/armor mesh entities so `GarmentPlugin`
/// upgrades their `StandardMaterial` into a `GarmentMaterial`.
#[derive(Component, Clone, Copy, Default)]
pub struct GarmentMesh;

#[derive(Resource, Default)]
struct UpgradedGarments(HashMap<AssetId<StandardMaterial>, Handle<GarmentMaterial>>);

impl crate::upgrades::ForgetMaterials for UpgradedGarments {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|id, _| !gone.contains(id));
    }
}

/// Registers the embedded garment fragment shader, `GarmentMaterial` plugin,
/// and the automatic upgrade system for tagged character armor/clothing meshes.
pub struct GarmentPlugin;

impl Plugin for GarmentPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "garment.wgsl");
        app.add_plugins(MaterialPlugin::<GarmentMaterial>::default())
            .init_resource::<UpgradedGarments>()
            .add_systems(PostUpdate, upgrade_garment_materials)
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedGarments>);
    }
}

fn upgrade_garment_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>), Added<GarmentMesh>>,
    standard: Res<Assets<StandardMaterial>>,
    mut garments: ResMut<Assets<GarmentMaterial>>,
    mut cache: ResMut<UpgradedGarments>,
) {
    for (entity, mat) in &query {
        let id = mat.0.id();
        let garment_handle = if let Some(cached) = cache.0.get(&id) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let handle = garments.add(GarmentMaterial {
                base: base.clone(),
                extension: GarmentMaterialExt::default(),
            });
            cache.0.insert(id, handle.clone());
            handle
        } else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(garment_handle));
    }
}
