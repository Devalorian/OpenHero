//! Custom Bevy PBR material extension and tapered mesh for lightsaber blades.
//!
//! Matches the `Plasma` node group from the reference Blender shader
//! (`Lightsaber Blades - Plasma Bolts.blend`): evaluates the three eased
//! colour ramps (white core, crystal plasma peaking at `0.1955`, and outer
//! halo fading out at `0.3045`) over a radial glow profile on a single
//! additive, gently tapered blade mesh.

use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

/// Default HDR emission multiplier for the lightsaber blade shader.
pub const DEFAULT_EMISSION_STRENGTH: f32 = 4.5;

/// Outer halo envelope radius at the emitter base, in metres. The solid white
/// core occupies the inner ~24% of this radius (~1.0 cm), with the saturated
/// plasma sheath and soft outer corona filling the rest of the silhouette.
pub const BLADE_BASE_RADIUS: f32 = 0.042;

/// Total blade length in metres (`y` from `-0.5` at the emitter to `+0.5` at
/// the tip), matching `SaberBlade::step`.
pub const BLADE_LENGTH: f32 = 1.0;

/// Evaluates the lightsaber blade's outer envelope radius at normalized
/// length `t` in `[0.0, 1.0]` (`0.0` at the emitter, `1.0` at the tip).
///
/// Forms a straight cylinder with smooth hemispherical caps at both ends.
pub fn blade_radius_at(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    const CAP: f32 = BLADE_BASE_RADIUS / BLADE_LENGTH;

    let scale = if t < CAP {
        let u = t / CAP;
        (1.0 - (1.0 - u) * (1.0 - u)).max(0.0).sqrt()
    } else if t > 1.0 - CAP {
        let u = (1.0 - t) / CAP;
        (1.0 - (1.0 - u) * (1.0 - u)).max(0.0).sqrt()
    } else {
        1.0
    };
    BLADE_BASE_RADIUS * scale
}

/// Builds a 1-metre straight rounded-capsule lightsaber blade mesh centered on
/// the origin (`y` from `-0.5` at the emitter to `+0.5` at the tip) with smooth
/// analytical normals and the local `+Y` blade axis stored in
/// `ATTRIBUTE_TANGENT` so the fragment shader stays bright at steep viewing
/// angles.
pub fn blade_mesh() -> Mesh {
    const SEGMENTS: usize = 24;
    // Dense rings at both rounded caps and even spacing along the straight shaft.
    const RINGS_T: &[f32] = &[
        0.000, 0.005, 0.012, 0.022, 0.032, 0.042, 0.200, 0.400, 0.600, 0.800, 0.958, 0.968, 0.978,
        0.988, 0.995, 1.000,
    ];

    let ring_count = RINGS_T.len();
    let stride = SEGMENTS + 1;
    let mut positions = Vec::with_capacity(ring_count * stride);
    let mut normals = Vec::with_capacity(ring_count * stride);
    let mut tangents = Vec::with_capacity(ring_count * stride);
    let mut uvs = Vec::with_capacity(ring_count * stride);
    let mut indices = Vec::with_capacity((ring_count - 1) * SEGMENTS * 6);

    let eps = 0.0005;
    for (ring_idx, &t) in RINGS_T.iter().enumerate() {
        let y = (t - 0.5) * BLADE_LENGTH;
        let r = blade_radius_at(t);

        let (nr_base, ny_base) = if ring_idx == 0 {
            (0.0, -1.0)
        } else if ring_idx + 1 == ring_count {
            (0.0, 1.0)
        } else {
            let t0 = (t - eps).max(0.0);
            let t1 = (t + eps).min(1.0);
            let dr_dy = (blade_radius_at(t1) - blade_radius_at(t0)) / ((t1 - t0) * BLADE_LENGTH);
            let len = (1.0 + dr_dy * dr_dy).sqrt();
            (1.0 / len, -dr_dy / len)
        };

        for seg in 0..=SEGMENTS {
            let u = seg as f32 / SEGMENTS as f32;
            let phi = u * TAU;
            let (sin_p, cos_p) = phi.sin_cos();
            positions.push([r * cos_p, y, r * sin_p]);
            normals.push([nr_base * cos_p, ny_base, nr_base * sin_p]);
            // Store the blade's local +Y axis so Bevy transforms it into
            // `world_tangent.xyz` for angle-independent radial evaluation.
            tangents.push([0.0, 1.0, 0.0, 1.0]);
            uvs.push([u, t]);
        }
    }

    for ring in 0..(ring_count - 1) {
        let row0 = (ring * stride) as u32;
        let row1 = ((ring + 1) * stride) as u32;
        for seg in 0..SEGMENTS as u32 {
            let a = row0 + seg;
            let b = row0 + seg + 1;
            let c = row1 + seg;
            let d = row1 + seg + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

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

impl crate::upgrades::ForgetMaterials for UpgradedSabers {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|(id, _), _| !gone.contains(id));
    }
}

/// Registers the embedded lightsaber fragment shader, `SaberMaterial` plugin,
/// and the automatic upgrade system for tagged blade meshes.
pub struct SaberPlugin;

impl Plugin for SaberPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "saber.wgsl");
        app.add_plugins(MaterialPlugin::<SaberMaterial>::default())
            .init_resource::<UpgradedSabers>()
            .add_systems(PostUpdate, upgrade_saber_materials)
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedSabers>);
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

    #[test]
    fn blade_mesh_is_untapered_with_rounded_caps_and_axis_tangents() {
        assert!((blade_radius_at(0.0)).abs() < 1e-6);
        assert!((blade_radius_at(1.0)).abs() < 1e-6);
        assert!((blade_radius_at(0.10) - BLADE_BASE_RADIUS).abs() < 1e-6);
        assert!((blade_radius_at(0.50) - BLADE_BASE_RADIUS).abs() < 1e-6);
        assert!((blade_radius_at(0.90) - BLADE_BASE_RADIUS).abs() < 1e-6);
        assert!(blade_radius_at(0.98) > BLADE_BASE_RADIUS * 0.5);

        let mesh = blade_mesh();
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(|a| a.as_float3())
            .expect("blade mesh has positions");
        let normals = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .and_then(|a| a.as_float3())
            .expect("blade mesh has normals");
        assert!(
            mesh.attribute(Mesh::ATTRIBUTE_TANGENT).is_some(),
            "blade mesh stores axis tangents for angle-independent glow"
        );
        assert_eq!(positions.len(), normals.len());

        let min_y = positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_y = positions
            .iter()
            .map(|p| p[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!((min_y + 0.5).abs() < 1e-5);
        assert!((max_y - 0.5).abs() < 1e-5);

        for n in normals {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-4, "non-unit normal length {len}");
        }
    }
}
