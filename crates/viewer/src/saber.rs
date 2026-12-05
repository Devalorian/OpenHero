//! Custom Bevy PBR material extension for lightsaber blades.
//!
//! Replaces stacked unlit aura cylinders with a single additive shader that
//! evaluates the three eased colour ramps (white core, crystal plasma, and
//! outer halo) from the community HeroEngine Plasma shader graph over the
//! blade's silhouette profile `|N · V|`.

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

/// Default HDR emission multiplier for the lightsaber blade shader.
pub const DEFAULT_EMISSION_STRENGTH: f32 = 3.0;

/// A `StandardMaterial` extended with the three-ramp lightsaber blade shader.
pub type SaberMaterial = ExtendedMaterial<StandardMaterial, SaberMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SaberMaterialUniform {
    pub core: Vec4,
    pub plasma: Vec4,
    pub halo: Vec4,
    pub strength: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, SaberMaterialUniform)]
pub struct SaberMaterialExt {
    pub core: Vec4,
    pub plasma: Vec4,
    pub halo: Vec4,
    pub strength: f32,
    pub _pad0: f32,
    pub _pad1: f32,
    pub _pad2: f32,
}

impl SaberMaterialExt {
    /// Builds an extension with a white core and the given sRGB crystal colour
    /// converted to linear RGB for both the plasma and halo ramps.
    pub fn from_srgb_crystal(color: [f32; 3]) -> Self {
        let linear = Color::srgb(color[0], color[1], color[2]).to_linear();
        let tint = Vec4::new(linear.red, linear.green, linear.blue, 1.0);
        Self {
            core: Vec4::ONE,
            plasma: tint,
            halo: tint,
            strength: DEFAULT_EMISSION_STRENGTH,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        }
    }
}

impl From<&SaberMaterialExt> for SaberMaterialUniform {
    fn from(ext: &SaberMaterialExt) -> Self {
        Self {
            core: ext.core,
            plasma: ext.plasma,
            halo: ext.halo,
            strength: ext.strength,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
        }
    }
}

impl MaterialExtension for SaberMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/saber.wgsl".into()
    }
}

/// Marker attached to lightsaber blade entities so `SaberPlugin` upgrades their
/// `StandardMaterial` into a `SaberMaterial`.
#[derive(Component, Clone, Copy)]
pub struct SaberMesh {
    /// Crystal colour in sRGB `[0..=1]`.
    pub color: [f32; 3],
}

impl SaberMesh {
    pub fn new(color: [f32; 3]) -> Self {
        Self { color }
    }
}

#[derive(Resource, Default)]
struct UpgradedSabers(HashMap<(AssetId<StandardMaterial>, [u32; 3]), Handle<SaberMaterial>>);

/// Registers the embedded lightsaber fragment shader, `SaberMaterial` plugin,
/// and the automatic upgrade system for tagged blade meshes.
pub struct SaberPlugin;

impl Plugin for SaberPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "saber.wgsl");
        app.add_plugins(MaterialPlugin::<SaberMaterial>::default())
            .init_resource::<UpgradedSabers>()
            .add_systems(PostUpdate, upgrade_saber_materials);
    }
}

fn upgrade_saber_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>, &SaberMesh), Added<SaberMesh>>,
    standard: Res<Assets<StandardMaterial>>,
    mut sabers: ResMut<Assets<SaberMaterial>>,
    mut cache: ResMut<UpgradedSabers>,
) {
    for (entity, mat, saber) in &query {
        let id = mat.0.id();
        let key = (
            id,
            [
                saber.color[0].to_bits(),
                saber.color[1].to_bits(),
                saber.color[2].to_bits(),
            ],
        );
        let saber_handle = if let Some(cached) = cache.0.get(&key) {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let mut base = base.clone();
            base.unlit = true;
            base.alpha_mode = AlphaMode::Add;
            let handle = sabers.add(SaberMaterial {
                base,
                extension: SaberMaterialExt::from_srgb_crystal(saber.color),
            });
            cache.0.insert(key, handle.clone());
            handle
        } else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(saber_handle));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saber_extension_keeps_white_core_and_linear_crystal_tint() {
        let ext = SaberMaterialExt::from_srgb_crystal([0.25, 0.45, 1.0]);
        assert_eq!(ext.core, Vec4::ONE);
        assert_eq!(ext.plasma, ext.halo);
        assert!((ext.strength - DEFAULT_EMISSION_STRENGTH).abs() < 1e-6);
        // sRGB 0.25 and 0.45 convert below their sRGB numbers in linear space,
        // while 1.0 stays 1.0.
        assert!(ext.plasma.x > 0.0 && ext.plasma.x < 0.25);
        assert!(ext.plasma.y > ext.plasma.x && ext.plasma.y < 0.45);
        assert!((ext.plasma.z - 1.0).abs() < 1e-5);
    }
}
