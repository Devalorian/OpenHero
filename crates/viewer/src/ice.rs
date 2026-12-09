//! SWTOR `Ice` material plugin (`Ice#firstPass`).
//!
//! Evaluates SWTOR's tangent-space parallax-refracted mip-3 internal ice depth
//! sample combined with ramp lighting, Phong specular (`gloss.a * 63 + 1`),
//! stylized rim light, hemisphere sky reflection, and additive local lights.

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::{RoomLighting, SwtorRampTexture};

pub type IceMaterial = ExtendedMaterial<StandardMaterial, IceMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct IceMaterialUniform {
    pub parallax_depth: f32,
    pub mip_lod: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, IceMaterialUniform)]
pub struct IceMaterialExt {
    pub parallax_depth: f32,
    pub mip_lod: f32,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
}

impl From<&IceMaterialExt> for IceMaterialUniform {
    fn from(ext: &IceMaterialExt) -> Self {
        Self {
            parallax_depth: ext.parallax_depth,
            mip_lod: ext.mip_lod,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }
}

impl MaterialExtension for IceMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/ice.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/ice.wgsl".into()
    }
}

#[derive(Component, Clone, Copy, Default)]
pub struct IceMesh;

#[derive(Resource, Default)]
struct UpgradedIce(HashMap<(AssetId<StandardMaterial>, AssetId<Image>), Handle<IceMaterial>>);

pub struct IcePlugin;

impl Plugin for IcePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "ice.wgsl");
        app.add_plugins(MaterialPlugin::<IceMaterial>::default())
            .init_resource::<UpgradedIce>()
            .add_systems(PostUpdate, upgrade_ice_materials);
    }
}

fn upgrade_ice_materials(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &MeshMaterial3d<StandardMaterial>,
            Option<&RoomLighting>,
        ),
        Added<IceMesh>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut ices: ResMut<Assets<IceMaterial>>,
    mut cache: ResMut<UpgradedIce>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, room_light) in &query {
        let id = mat.0.id();
        let ramp_handle = room_light
            .map(|r| r.0.ramp.clone())
            .unwrap_or_else(|| ramp.handle.clone());
        let key = (id, ramp_handle.id());
        let handle = if let Some(cached) = cache.0.get(&key) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let h = ices.add(IceMaterial {
                base: base.clone(),
                extension: IceMaterialExt {
                    parallax_depth: 25.0 * 0.00195312,
                    mip_lod: 3.0,
                    ramp_texture: ramp_handle,
                },
            });
            cache.0.insert(key, h.clone());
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
