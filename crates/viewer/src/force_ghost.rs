//! Force Ghost character overlay material and swap system.
//!
//! Adding [`ForceGhostActor`] to an actor root swaps all descendant meshes to
//! [`ForceGhostMaterial`] using the live parameters stored in
//! [`ForceGhostSettings`] (`hue`, `blend_control`, `transparency`,
//! `gaussian_sigma`, and `gaussian_kernel_sample_count`). Removing
//! [`ForceGhostActor`] restores each mesh's original material handle.

use std::collections::HashMap;

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::eye::EyeMaterial;
use crate::garment::GarmentMaterial;
use crate::hair::HairMaterial;
use crate::skin::SkinMaterial;

/// A `StandardMaterial` extended with the Force Ghost spectral shader.
pub type ForceGhostMaterial = ExtendedMaterial<StandardMaterial, ForceGhostMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct ForceGhostUniform {
    pub hue: Vec4,
    pub blend_control: f32,
    pub transparency: f32,
    pub gaussian_sigma: f32,
    pub sample_count: u32,
    pub has_gloss_map: u32,
    pub _pad0: u32,
    pub _pad1: u32,
    pub _pad2: u32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, ForceGhostUniform)]
pub struct ForceGhostMaterialExt {
    pub hue: Vec4,
    pub blend_control: f32,
    pub transparency: f32,
    pub gaussian_sigma: f32,
    pub sample_count: u32,
    pub has_gloss_map: u32,
    #[texture(101)]
    #[sampler(102)]
    pub gloss_map: Option<Handle<Image>>,
}

impl Default for ForceGhostMaterialExt {
    fn default() -> Self {
        Self {
            hue: Vec4::new(0.42, 0.78, 1.0, 1.35),
            blend_control: 0.85,
            transparency: 0.65,
            gaussian_sigma: 2.0,
            sample_count: 8,
            has_gloss_map: 0,
            gloss_map: None,
        }
    }
}

impl From<&ForceGhostMaterialExt> for ForceGhostUniform {
    fn from(ext: &ForceGhostMaterialExt) -> Self {
        Self {
            hue: ext.hue,
            blend_control: ext.blend_control,
            transparency: ext.transparency,
            gaussian_sigma: ext.gaussian_sigma,
            sample_count: ext.sample_count,
            has_gloss_map: ext.has_gloss_map,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        }
    }
}

impl MaterialExtension for ForceGhostMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/force_ghost.wgsl".into()
    }
}

/// Global Force Ghost overlay parameters applied to active [`ForceGhostActor`]s.
#[derive(Resource, Debug, Clone)]
pub struct ForceGhostSettings {
    pub hue: Vec4,
    pub blend_control: f32,
    pub transparency: f32,
    pub gaussian_sigma: f32,
    pub gaussian_kernel_sample_count: u32,
}

impl Default for ForceGhostSettings {
    fn default() -> Self {
        let d = ForceGhostMaterialExt::default();
        Self {
            hue: d.hue,
            blend_control: d.blend_control,
            transparency: d.transparency,
            gaussian_sigma: d.gaussian_sigma,
            gaussian_kernel_sample_count: d.sample_count,
        }
    }
}

/// Marker placed on an actor root entity while Force Ghost rendering is active.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ForceGhostActor;

/// Marker placed on an actor root entity while combat stealth translucency is active.
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct StealthActor;

#[derive(Component, Clone)]
enum SavedFromForceGhost {
    Standard(Handle<StandardMaterial>),
    Skin(Handle<SkinMaterial>),
    Hair(Handle<HairMaterial>),
    Eye(Handle<EyeMaterial>),
    Garment(Handle<GarmentMaterial>),
}

#[derive(Resource, Default)]
pub struct ForceGhostCache(HashMap<bevy::asset::UntypedAssetId, Handle<ForceGhostMaterial>>);

#[derive(Resource, Default)]
pub struct StealthCache(HashMap<bevy::asset::UntypedAssetId, Handle<ForceGhostMaterial>>);

/// Registers the Force Ghost and Stealth shaders, material plugin, and actor swap systems.
pub struct ForceGhostPlugin;

impl Plugin for ForceGhostPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "force_ghost.wgsl");
        app.init_resource::<ForceGhostSettings>()
            .init_resource::<ForceGhostCache>()
            .init_resource::<StealthCache>()
            .add_plugins(MaterialPlugin::<ForceGhostMaterial>::default())
            .add_systems(
                PostUpdate,
                (
                    apply_force_ghost,
                    apply_stealth,
                    remove_force_ghost,
                    remove_stealth,
                    sync_force_ghost_settings,
                ),
            );
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_force_ghost(
    mut commands: Commands,
    added: Query<Entity, Added<ForceGhostActor>>,
    children_q: Query<&Children>,
    meshes_q: Query<
        (
            Option<&MeshMaterial3d<StandardMaterial>>,
            Option<&MeshMaterial3d<SkinMaterial>>,
            Option<&MeshMaterial3d<HairMaterial>>,
            Option<&MeshMaterial3d<EyeMaterial>>,
            Option<&MeshMaterial3d<GarmentMaterial>>,
        ),
        Without<SavedFromForceGhost>,
    >,
    std_mats: Res<Assets<StandardMaterial>>,
    skin_mats: Res<Assets<SkinMaterial>>,
    hair_mats: Res<Assets<HairMaterial>>,
    eye_mats: Res<Assets<EyeMaterial>>,
    garment_mats: Res<Assets<GarmentMaterial>>,
    settings: Res<ForceGhostSettings>,
    mut ghosts: ResMut<Assets<ForceGhostMaterial>>,
    mut cache: ResMut<ForceGhostCache>,
) {
    for root in &added {
        for ent in children_q.iter_descendants(root) {
            let Ok((std_m, skin_m, hair_m, eye_m, gar_m)) = meshes_q.get(ent) else {
                continue;
            };
            let (saved, src_id, base_tex, gloss_tex) = if let Some(m) = std_m {
                let s = std_mats.get(&m.0);
                let tex = s.and_then(|s| s.base_color_texture.clone());
                let gloss = s.and_then(|s| s.metallic_roughness_texture.clone());
                (
                    SavedFromForceGhost::Standard(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                    gloss,
                )
            } else if let Some(m) = skin_m {
                let s = skin_mats.get(&m.0);
                let tex = s.and_then(|s| s.base.base_color_texture.clone());
                let gloss = s.and_then(|s| s.base.metallic_roughness_texture.clone());
                (
                    SavedFromForceGhost::Skin(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                    gloss,
                )
            } else if let Some(m) = hair_m {
                let s = hair_mats.get(&m.0);
                let tex = s.and_then(|s| s.base.base_color_texture.clone());
                let gloss = s.and_then(|s| s.base.metallic_roughness_texture.clone());
                (
                    SavedFromForceGhost::Hair(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                    gloss,
                )
            } else if let Some(m) = eye_m {
                let s = eye_mats.get(&m.0);
                let tex = s.and_then(|s| s.base.base_color_texture.clone());
                let gloss = s.and_then(|s| s.base.metallic_roughness_texture.clone());
                (
                    SavedFromForceGhost::Eye(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                    gloss,
                )
            } else if let Some(m) = gar_m {
                let s = garment_mats.get(&m.0);
                let tex = s.and_then(|s| s.base.base_color_texture.clone());
                let gloss = s.and_then(|s| s.base.metallic_roughness_texture.clone());
                (
                    SavedFromForceGhost::Garment(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                    gloss,
                )
            } else {
                continue;
            };

            let ghost_handle = cache
                .0
                .entry(src_id)
                .or_insert_with(|| {
                    let has_gloss = u32::from(gloss_tex.is_some());
                    ghosts.add(ForceGhostMaterial {
                        base: StandardMaterial {
                            base_color: Color::WHITE,
                            base_color_texture: base_tex,
                            unlit: true,
                            alpha_mode: AlphaMode::Blend,
                            cull_mode: None,
                            ..default()
                        },
                        extension: ForceGhostMaterialExt {
                            hue: settings.hue,
                            blend_control: settings.blend_control,
                            transparency: settings.transparency,
                            gaussian_sigma: settings.gaussian_sigma,
                            sample_count: settings.gaussian_kernel_sample_count,
                            has_gloss_map: has_gloss,
                            gloss_map: gloss_tex,
                        },
                    })
                })
                .clone();

            let mut ec = commands.entity(ent);
            match &saved {
                SavedFromForceGhost::Standard(_) => {
                    ec.remove::<MeshMaterial3d<StandardMaterial>>();
                }
                SavedFromForceGhost::Skin(_) => {
                    ec.remove::<MeshMaterial3d<SkinMaterial>>();
                }
                SavedFromForceGhost::Hair(_) => {
                    ec.remove::<MeshMaterial3d<HairMaterial>>();
                }
                SavedFromForceGhost::Eye(_) => {
                    ec.remove::<MeshMaterial3d<EyeMaterial>>();
                }
                SavedFromForceGhost::Garment(_) => {
                    ec.remove::<MeshMaterial3d<GarmentMaterial>>();
                }
            }
            ec.insert((MeshMaterial3d(ghost_handle), saved));
        }
    }
}

fn sync_force_ghost_settings(
    settings: Res<ForceGhostSettings>,
    cache: Res<ForceGhostCache>,
    mut ghosts: ResMut<Assets<ForceGhostMaterial>>,
) {
    if !settings.is_changed() {
        return;
    }
    for handle in cache.0.values() {
        if let Some(mut mat) = ghosts.get_mut(handle) {
            mat.extension.hue = settings.hue;
            mat.extension.blend_control = settings.blend_control;
            mat.extension.transparency = settings.transparency;
            mat.extension.gaussian_sigma = settings.gaussian_sigma;
            mat.extension.sample_count = settings.gaussian_kernel_sample_count;
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_stealth(
    mut commands: Commands,
    added: Query<Entity, (Added<StealthActor>, Without<ForceGhostActor>)>,
    children_q: Query<&Children>,
    meshes_q: Query<
        (
            Option<&MeshMaterial3d<StandardMaterial>>,
            Option<&MeshMaterial3d<SkinMaterial>>,
            Option<&MeshMaterial3d<HairMaterial>>,
            Option<&MeshMaterial3d<EyeMaterial>>,
            Option<&MeshMaterial3d<GarmentMaterial>>,
        ),
        Without<SavedFromForceGhost>,
    >,
    std_mats: Res<Assets<StandardMaterial>>,
    skin_mats: Res<Assets<SkinMaterial>>,
    hair_mats: Res<Assets<HairMaterial>>,
    eye_mats: Res<Assets<EyeMaterial>>,
    garment_mats: Res<Assets<GarmentMaterial>>,
    mut ghosts: ResMut<Assets<ForceGhostMaterial>>,
    mut cache: ResMut<StealthCache>,
) {
    for root in &added {
        for ent in children_q.iter_descendants(root) {
            let Ok((std_m, skin_m, hair_m, eye_m, gar_m)) = meshes_q.get(ent) else {
                continue;
            };
            let (saved, src_id, base_tex) = if let Some(m) = std_m {
                let tex = std_mats
                    .get(&m.0)
                    .and_then(|s| s.base_color_texture.clone());
                (
                    SavedFromForceGhost::Standard(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                )
            } else if let Some(m) = skin_m {
                let tex = skin_mats
                    .get(&m.0)
                    .and_then(|s| s.base.base_color_texture.clone());
                (
                    SavedFromForceGhost::Skin(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                )
            } else if let Some(m) = hair_m {
                let tex = hair_mats
                    .get(&m.0)
                    .and_then(|s| s.base.base_color_texture.clone());
                (
                    SavedFromForceGhost::Hair(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                )
            } else if let Some(m) = eye_m {
                let tex = eye_mats
                    .get(&m.0)
                    .and_then(|s| s.base.base_color_texture.clone());
                (
                    SavedFromForceGhost::Eye(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                )
            } else if let Some(m) = gar_m {
                let tex = garment_mats
                    .get(&m.0)
                    .and_then(|s| s.base.base_color_texture.clone());
                (
                    SavedFromForceGhost::Garment(m.0.clone()),
                    m.0.id().untyped(),
                    tex,
                )
            } else {
                continue;
            };

            let stealth_handle = cache
                .0
                .entry(src_id)
                .or_insert_with(|| {
                    ghosts.add(ForceGhostMaterial {
                        base: StandardMaterial {
                            base_color: Color::WHITE,
                            base_color_texture: base_tex,
                            unlit: true,
                            alpha_mode: AlphaMode::Blend,
                            cull_mode: None,
                            ..default()
                        },
                        extension: ForceGhostMaterialExt {
                            hue: Vec4::new(0.68, 0.78, 0.94, 0.55),
                            blend_control: 0.45,
                            transparency: 0.26,
                            gaussian_sigma: 1.5,
                            sample_count: 6,
                            has_gloss_map: 0,
                            gloss_map: None,
                        },
                    })
                })
                .clone();

            let mut ec = commands.entity(ent);
            match &saved {
                SavedFromForceGhost::Standard(_) => {
                    ec.remove::<MeshMaterial3d<StandardMaterial>>();
                }
                SavedFromForceGhost::Skin(_) => {
                    ec.remove::<MeshMaterial3d<SkinMaterial>>();
                }
                SavedFromForceGhost::Hair(_) => {
                    ec.remove::<MeshMaterial3d<HairMaterial>>();
                }
                SavedFromForceGhost::Eye(_) => {
                    ec.remove::<MeshMaterial3d<EyeMaterial>>();
                }
                SavedFromForceGhost::Garment(_) => {
                    ec.remove::<MeshMaterial3d<GarmentMaterial>>();
                }
            }
            ec.insert((MeshMaterial3d(stealth_handle), saved));
        }
    }
}

fn remove_stealth(
    mut commands: Commands,
    mut removed: RemovedComponents<StealthActor>,
    ghost_actors: Query<(), With<ForceGhostActor>>,
    children_q: Query<&Children>,
    saved_q: Query<&SavedFromForceGhost>,
) {
    for root in removed.read() {
        if ghost_actors.contains(root) {
            continue;
        }
        for ent in children_q.iter_descendants(root) {
            let Ok(saved) = saved_q.get(ent) else {
                continue;
            };
            let mut ec = commands.entity(ent);
            ec.remove::<(MeshMaterial3d<ForceGhostMaterial>, SavedFromForceGhost)>();
            match saved {
                SavedFromForceGhost::Standard(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Skin(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Hair(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Eye(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Garment(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
            }
        }
    }
}

fn remove_force_ghost(
    mut commands: Commands,
    mut removed: RemovedComponents<ForceGhostActor>,
    children_q: Query<&Children>,
    saved_q: Query<&SavedFromForceGhost>,
) {
    for root in removed.read() {
        for ent in children_q.iter_descendants(root) {
            let Ok(saved) = saved_q.get(ent) else {
                continue;
            };
            let mut ec = commands.entity(ent);
            ec.remove::<(MeshMaterial3d<ForceGhostMaterial>, SavedFromForceGhost)>();
            match saved {
                SavedFromForceGhost::Standard(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Skin(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Hair(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Eye(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromForceGhost::Garment(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
            }
        }
    }
}
