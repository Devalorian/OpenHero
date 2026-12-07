//! Full-screen motion trail accumulation shader material (`PostAccumBlend`)
//! and camera overlay quad synced with [`crate::fx_batches::FxAccumTrailState`].

use bevy::light::NotShadowCaster;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::fx_batches::FxAccumTrailState;

/// Material implementing the `PostAccumBlend` screen-space accumulation blend.
pub type PostAccumBlendMaterial = ExtendedMaterial<StandardMaterial, PostAccumBlendExt>;

/// Marker component for the camera-attached full-screen `PostAccumBlend` overlay quad.
#[derive(Component)]
pub struct PostAccumBlendOverlay;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct PostAccumBlendUniform {
    pub decay_rate: f32,
    pub enabled: u32,
    pub _pad0: u32,
    pub _pad1: u32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, PostAccumBlendUniform)]
pub struct PostAccumBlendExt {
    pub decay_rate: f32,
    pub enabled: u32,
}

impl From<&PostAccumBlendExt> for PostAccumBlendUniform {
    fn from(ext: &PostAccumBlendExt) -> Self {
        Self {
            decay_rate: ext.decay_rate,
            enabled: ext.enabled,
            _pad0: 0,
            _pad1: 0,
        }
    }
}

impl MaterialExtension for PostAccumBlendExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer_bodies/post_accum_blend.wgsl".into()
    }
}

/// Ensures a camera-attached [`PostAccumBlendOverlay`] quad exists and syncs
/// [`FxAccumTrailState`] into its visibility and [`PostAccumBlendMaterial`] uniforms.
pub fn sync_post_accum_blend(
    mut commands: Commands,
    state: Res<FxAccumTrailState>,
    cameras: Query<Entity, With<Camera3d>>,
    mut overlays: Query<&mut Visibility, With<PostAccumBlendOverlay>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<PostAccumBlendMaterial>>,
) {
    if overlays.is_empty()
        && let Some(cam) = cameras.iter().next()
    {
        let quad = meshes.add(Rectangle::new(4.0, 4.0));
        let mat = mats.add(PostAccumBlendMaterial {
            base: StandardMaterial {
                base_color: Color::srgba(1.0, 1.0, 1.0, 0.0),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                depth_bias: -1.0,
                ..default()
            },
            extension: PostAccumBlendExt {
                decay_rate: state.decay_rate,
                enabled: u32::from(state.enabled),
            },
        });
        let overlay = commands
            .spawn((
                Mesh3d(quad),
                MeshMaterial3d(mat),
                Transform::from_xyz(0.0, 0.0, -0.25),
                if state.enabled {
                    Visibility::Visible
                } else {
                    Visibility::Hidden
                },
                NotShadowCaster,
                PostAccumBlendOverlay,
            ))
            .id();
        commands.entity(cam).add_child(overlay);
        return;
    }
    if !state.is_changed() {
        return;
    }
    for mut vis in &mut overlays {
        *vis = if state.enabled {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
    for (_, mat) in mats.iter_mut() {
        mat.extension.enabled = u32::from(state.enabled);
        mat.extension.decay_rate = state.decay_rate;
    }
}
