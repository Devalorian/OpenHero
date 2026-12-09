//! Custom Bevy PBR material extension for outdoor foliage and grass
//! (`Vegetation` and `Grass` `.mat` shaders).

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::{RoomLighting, SwtorRampTexture};

/// A `StandardMaterial` extended with SWTOR ramp lighting and backlit foliage translucency.
pub type VegetationMaterial = ExtendedMaterial<StandardMaterial, VegetationMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct VegetationMaterialUniform {
    pub translucency: f32,
    pub wrap_strength: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, VegetationMaterialUniform)]
pub struct VegetationMaterialExt {
    pub translucency: f32,
    pub wrap_strength: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
}

impl Default for VegetationMaterialExt {
    fn default() -> Self {
        Self {
            translucency: 0.28,
            wrap_strength: 0.08,
            _pad0: 0.0,
            _pad1: 0.0,
            ramp_texture: Handle::default(),
        }
    }
}

impl From<&VegetationMaterialExt> for VegetationMaterialUniform {
    fn from(ext: &VegetationMaterialExt) -> Self {
        Self {
            translucency: ext.translucency,
            wrap_strength: ext.wrap_strength,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }
}

impl MaterialExtension for VegetationMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/vegetation.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/vegetation.wgsl".into()
    }
}

/// Marker attached to foliage and grass mesh entities so `VegetationPlugin`
/// upgrades their `StandardMaterial` into a `VegetationMaterial`.
#[derive(Component, Clone, Copy, Default)]
pub struct VegetationMesh;

#[derive(Resource, Default)]
struct UpgradedVegetation(
    HashMap<(AssetId<StandardMaterial>, AssetId<Image>), Handle<VegetationMaterial>>,
);

impl crate::upgrades::ForgetMaterials for UpgradedVegetation {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|(id, _), _| !gone.contains(id));
    }
}

/// Registers the embedded vegetation fragment shader, `VegetationMaterial`
/// plugin, and the automatic upgrade system for tagged foliage meshes.
pub struct VegetationPlugin;

impl Plugin for VegetationPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "vegetation.wgsl");
        app.add_plugins(MaterialPlugin::<VegetationMaterial>::default())
            .init_resource::<UpgradedVegetation>()
            .add_systems(PostUpdate, upgrade_vegetation_materials)
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedVegetation>);
    }
}

fn upgrade_vegetation_materials(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &MeshMaterial3d<StandardMaterial>,
            Option<&RoomLighting>,
        ),
        Added<VegetationMesh>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut vegs: ResMut<Assets<VegetationMaterial>>,
    mut cache: ResMut<UpgradedVegetation>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, room_light) in &query {
        let id = mat.0.id();
        let ramp_handle = room_light
            .map(|r| r.0.ramp.clone())
            .unwrap_or_else(|| ramp.handle.clone());
        let key = (id, ramp_handle.id());
        let veg_handle = if let Some(cached) = cache.0.get(&key) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let handle = vegs.add(VegetationMaterial {
                base: base.clone(),
                extension: VegetationMaterialExt {
                    ramp_texture: ramp_handle,
                    ..default()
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
            .remove::<MeshMaterial3d<crate::uber::UberMaterial>>()
            .insert(MeshMaterial3d(veg_handle));
    }
}
