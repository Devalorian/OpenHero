//! SWTOR `Water` material plugin (`Water#firstPass`).
//!
//! Evaluates dual-scrolling domain-warped normal maps, SWTOR's Fresnel
//! reflection and alpha formula, shallow-to-deep water color blending,
//! ramp-mapped lighting, and specular highlights.

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::uber::{RoomLighting, SwtorRampTexture};

pub type WaterMaterial = ExtendedMaterial<StandardMaterial, WaterMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct WaterMaterialUniform {
    pub shallow_color: Vec4,
    pub deep_color: Vec4,
    /// `(nm_scroll_x1, nm_scroll_y1, nm_scroll_x2, nm_scroll_y2)`.
    pub nm_offsets: Vec4,
    /// `(uv_scale, normal_strength, spec_power, fresnel_scale)`.
    pub water_params: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, WaterMaterialUniform)]
pub struct WaterMaterialExt {
    pub shallow_color: Vec4,
    pub deep_color: Vec4,
    pub nm_offsets: Vec4,
    pub water_params: Vec4,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
}

impl From<&WaterMaterialExt> for WaterMaterialUniform {
    fn from(ext: &WaterMaterialExt) -> Self {
        Self {
            shallow_color: ext.shallow_color,
            deep_color: ext.deep_color,
            nm_offsets: ext.nm_offsets,
            water_params: ext.water_params,
        }
    }
}

impl MaterialExtension for WaterMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/water.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/water.wgsl".into()
    }
}

/// Marker attached to area water body meshes so [`WaterPlugin`] upgrades their
/// `StandardMaterial` into [`WaterMaterial`] and animates their dual normal
/// scroll offsets each frame.
#[derive(Component, Clone, Copy)]
pub struct WaterMesh {
    pub shallow: [f32; 4],
    pub deep: [f32; 4],
}

pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "water.wgsl");
        app.add_plugins(MaterialPlugin::<WaterMaterial>::default())
            .add_systems(PostUpdate, upgrade_water_materials)
            .add_systems(Update, animate_water_uniforms);
    }
}

fn upgrade_water_materials(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &MeshMaterial3d<StandardMaterial>,
            &WaterMesh,
            Option<&RoomLighting>,
        ),
        Added<WaterMesh>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut waters: ResMut<Assets<WaterMaterial>>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, water, room_light) in &query {
        let Some(base) = standard.get(mat.0.id()) else {
            continue;
        };
        let ramp_handle = room_light
            .map(|r| r.0.ramp.clone())
            .unwrap_or_else(|| ramp.handle.clone());
        let handle = waters.add(WaterMaterial {
            base: base.clone(),
            extension: WaterMaterialExt {
                shallow_color: Vec4::from_array(water.shallow),
                deep_color: Vec4::from_array(water.deep),
                nm_offsets: Vec4::ZERO,
                water_params: Vec4::new(0.125, 0.45, 48.0, 0.9),
                ramp_texture: ramp_handle,
            },
        });
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(handle));
    }
}

fn animate_water_uniforms(time: Res<Time>, mut waters: ResMut<Assets<WaterMaterial>>) {
    let t = time.elapsed_secs();
    for (_, mat) in waters.iter_mut() {
        mat.extension.nm_offsets = Vec4::new(
            (t * 0.018).fract(),
            (t * 0.011).fract(),
            (-t * 0.014).fract(),
            (t * 0.016).fract(),
        );
    }
}
