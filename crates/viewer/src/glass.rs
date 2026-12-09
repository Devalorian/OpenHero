//! SWTOR `Glass` material plugin (`Glass#firstPass`).
//!
//! Evaluates Fresnel-driven reflective transparency, ramp lighting, Phong
//! specular (`gloss.a * 63 + 1`), hemisphere sky reflection, and SWTOR's
//! dynamic glass alpha (`opacity * glassParams.x + spec + luma(refl)`).

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::{RoomLighting, SwtorRampTexture};

pub type GlassMaterial = ExtendedMaterial<StandardMaterial, GlassMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct GlassMaterialUniform {
    pub glass_opacity_scale: f32,
    pub reflection_intensity: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, GlassMaterialUniform)]
pub struct GlassMaterialExt {
    pub glass_opacity_scale: f32,
    pub reflection_intensity: f32,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
}

impl From<&GlassMaterialExt> for GlassMaterialUniform {
    fn from(ext: &GlassMaterialExt) -> Self {
        Self {
            glass_opacity_scale: ext.glass_opacity_scale,
            reflection_intensity: ext.reflection_intensity,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }
}

impl MaterialExtension for GlassMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/glass.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/glass.wgsl".into()
    }
}

#[derive(Component, Clone, Copy, Default)]
pub struct GlassMesh;

#[derive(Resource, Default)]
struct UpgradedGlass(HashMap<(AssetId<StandardMaterial>, AssetId<Image>), Handle<GlassMaterial>>);

pub struct GlassPlugin;

impl Plugin for GlassPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "glass.wgsl");
        app.add_plugins(MaterialPlugin::<GlassMaterial>::default())
            .init_resource::<UpgradedGlass>()
            .add_systems(PostUpdate, upgrade_glass_materials);
    }
}

fn upgrade_glass_materials(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &MeshMaterial3d<StandardMaterial>,
            Option<&RoomLighting>,
        ),
        Added<GlassMesh>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut glasses: ResMut<Assets<GlassMaterial>>,
    mut cache: ResMut<UpgradedGlass>,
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
            let mut b = base.clone();
            if b.alpha_mode == AlphaMode::Opaque {
                b.alpha_mode = AlphaMode::Blend;
            }
            let h = glasses.add(GlassMaterial {
                base: b,
                extension: GlassMaterialExt {
                    glass_opacity_scale: 0.45,
                    reflection_intensity: 1.0,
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
