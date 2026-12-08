//! SWTOR `Skydome` material plugin (`Skydome#firstPass`).
//!
//! Renders skydome meshes unlit and applies SWTOR's skybox bloom lift on
//! bright stars and suns (`saturate(luma - threshold) * scale`).

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

pub type SkydomeMaterial = ExtendedMaterial<StandardMaterial, SkydomeMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SkydomeMaterialUniform {
    pub bloom_threshold: f32,
    pub bloom_scale: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, SkydomeMaterialUniform)]
pub struct SkydomeMaterialExt {
    pub bloom_threshold: f32,
    pub bloom_scale: f32,
}

impl Default for SkydomeMaterialExt {
    fn default() -> Self {
        Self {
            bloom_threshold: 0.65,
            bloom_scale: 0.85,
        }
    }
}

impl From<&SkydomeMaterialExt> for SkydomeMaterialUniform {
    fn from(ext: &SkydomeMaterialExt) -> Self {
        Self {
            bloom_threshold: ext.bloom_threshold,
            bloom_scale: ext.bloom_scale,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }
}

impl MaterialExtension for SkydomeMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/skydome.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/skydome.wgsl".into()
    }
}

#[derive(Component, Clone, Copy, Default)]
pub struct SkydomeMesh;

#[derive(Resource, Default)]
struct UpgradedSkydomes(HashMap<AssetId<StandardMaterial>, Handle<SkydomeMaterial>>);

pub struct SkydomePlugin;

impl Plugin for SkydomePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "skydome.wgsl");
        app.add_plugins(MaterialPlugin::<SkydomeMaterial>::default())
            .init_resource::<UpgradedSkydomes>()
            .add_systems(PostUpdate, upgrade_skydome_materials);
    }
}

fn upgrade_skydome_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>), Added<SkydomeMesh>>,
    standard: Res<Assets<StandardMaterial>>,
    mut skydomes: ResMut<Assets<SkydomeMaterial>>,
    mut cache: ResMut<UpgradedSkydomes>,
) {
    for (entity, mat) in &query {
        let id = mat.0.id();
        let handle = if let Some(cached) = cache.0.get(&id) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let mut b = base.clone();
            b.fog_enabled = false;
            let h = skydomes.add(SkydomeMaterial {
                base: b,
                extension: SkydomeMaterialExt::default(),
            });
            cache.0.insert(id, h.clone());
            h
        } else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(handle));
    }
}
