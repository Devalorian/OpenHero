//! Custom Bevy PBR material extension for character eyes, adapted from
//! MatMADNESS's MIT-licensed `HumanShaders/eye_shader.gdshader`.
//!
//! Adds corneal parallax refraction for the iris and splits lighting between a
//! concave iris diffuse normal (caustic focus) and a smooth convex corneal
//! specular dome (sharp catchlights).

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::SwtorRampTexture;

/// A `StandardMaterial` extended with SWTOR's `Eye` dual-specular shading and
/// corneal parallax refraction.
pub type EyeMaterial = ExtendedMaterial<StandardMaterial, EyeMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct EyeMaterialUniform {
    pub parallax_scale: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, EyeMaterialUniform)]
pub struct EyeMaterialExt {
    pub parallax_scale: f32,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
}

impl From<&EyeMaterialExt> for EyeMaterialUniform {
    fn from(ext: &EyeMaterialExt) -> Self {
        Self {
            parallax_scale: ext.parallax_scale,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        }
    }
}

impl MaterialExtension for EyeMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/eye.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/eye.wgsl".into()
    }
}

/// Marker attached to eyeball mesh entities so `EyePlugin` upgrades their
/// `StandardMaterial` into an `EyeMaterial`.
#[derive(Component)]
pub struct EyeMesh;

#[derive(Resource, Default)]
struct UpgradedEyes(HashMap<AssetId<StandardMaterial>, Handle<EyeMaterial>>);

impl crate::upgrades::ForgetMaterials for UpgradedEyes {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|id, _| !gone.contains(id));
    }
}

/// Registers the embedded eye fragment shader, `EyeMaterial` plugin, and the
/// automatic upgrade system for tagged eyeball meshes.
pub struct EyePlugin;

impl Plugin for EyePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "eye.wgsl");
        app.add_plugins(MaterialPlugin::<EyeMaterial>::default())
            .init_resource::<UpgradedEyes>()
            .add_systems(PostUpdate, upgrade_eye_materials)
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedEyes>);
    }
}

fn upgrade_eye_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>), Added<EyeMesh>>,
    standard: Res<Assets<StandardMaterial>>,
    mut eyes: ResMut<Assets<EyeMaterial>>,
    mut cache: ResMut<UpgradedEyes>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat) in &query {
        let id = mat.0.id();
        let eye_handle = if let Some(cached) = cache.0.get(&id) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let handle = eyes.add(EyeMaterial {
                base: base.clone(),
                extension: EyeMaterialExt {
                    parallax_scale: 0.04,
                    ramp_texture: ramp.handle.clone(),
                },
            });
            cache.0.insert(id, handle.clone());
            handle
        } else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(eye_handle));
    }
}
