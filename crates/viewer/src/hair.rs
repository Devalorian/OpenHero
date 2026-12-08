//! Custom Bevy PBR material extension for character hair (`HairC`).
//!
//! Adds strand-aligned anisotropic sheen and Fresnel rim lighting driven by
//! the `.mat` `RimWidth` and `RimStrength` parameters.

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::SwtorRampTexture;

/// A `StandardMaterial` extended with SWTOR's `HairC` shading.
pub type HairMaterial = ExtendedMaterial<StandardMaterial, HairMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct HairMaterialUniform {
    pub rim_width: f32,
    pub rim_strength: f32,
    pub sharpen: f32,
    pub has_direction_map: u32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, HairMaterialUniform)]
pub struct HairMaterialExt {
    pub rim_width: f32,
    pub rim_strength: f32,
    pub sharpen: f32,
    pub has_direction_map: u32,
    #[texture(101)]
    #[sampler(102)]
    pub direction_map: Option<Handle<Image>>,
    #[texture(103)]
    #[sampler(104)]
    pub ramp_texture: Handle<Image>,
}

impl From<&HairMaterialExt> for HairMaterialUniform {
    fn from(ext: &HairMaterialExt) -> Self {
        Self {
            rim_width: ext.rim_width,
            rim_strength: ext.rim_strength,
            sharpen: ext.sharpen,
            has_direction_map: ext.has_direction_map,
        }
    }
}

impl MaterialExtension for HairMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/hair.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/hair.wgsl".into()
    }
}

/// Marker attached to hair mesh entities so `HairPlugin` upgrades their
/// `StandardMaterial` into a `HairMaterial`.
#[derive(Component, Clone)]
pub struct HairMesh {
    pub rim_width: f32,
    pub rim_strength: f32,
    pub direction_map: Option<Handle<Image>>,
}

#[derive(Resource, Default)]
struct UpgradedHair(HashMap<(AssetId<StandardMaterial>, [u32; 2]), Handle<HairMaterial>>);

impl crate::upgrades::ForgetMaterials for UpgradedHair {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|(id, _), _| !gone.contains(id));
    }
}

/// Registers the embedded hair fragment shader, `HairMaterial` plugin, and the
/// automatic upgrade system for tagged hair meshes.
pub struct HairPlugin;

impl Plugin for HairPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "hair.wgsl");
        app.add_plugins(MaterialPlugin::<HairMaterial>::default())
            .init_resource::<UpgradedHair>()
            .add_systems(PostUpdate, upgrade_hair_materials)
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedHair>);
    }
}

fn upgrade_hair_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>, &HairMesh), Added<HairMesh>>,
    standard: Res<Assets<StandardMaterial>>,
    mut hairs: ResMut<Assets<HairMaterial>>,
    mut cache: ResMut<UpgradedHair>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, hair) in &query {
        let id = mat.0.id();
        let key = (id, [hair.rim_width.to_bits(), hair.rim_strength.to_bits()]);
        let hair_handle = if let Some(cached) = cache.0.get(&key) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let handle = hairs.add(HairMaterial {
                base: base.clone(),
                extension: HairMaterialExt {
                    rim_width: hair.rim_width,
                    rim_strength: hair.rim_strength,
                    sharpen: 0.0,
                    has_direction_map: u32::from(hair.direction_map.is_some()),
                    direction_map: hair.direction_map.clone(),
                    ramp_texture: ramp.handle.clone(),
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
            .insert(MeshMaterial3d(hair_handle));
    }
}
