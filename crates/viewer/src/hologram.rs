//! Custom Bevy PBR material extension for holocall actors and hologram props.
//!
//! Adding [`HologramActor`] to an actor root swaps all of its descendant meshes
//! to [`HologramMaterial`] while remembering each mesh's previous material
//! handle. Removing [`HologramActor`] restores every descendant's original
//! material.

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

use crate::eye::EyeMaterial;
use crate::garment::GarmentMaterial;
use crate::hair::HairMaterial;
use crate::skin::SkinMaterial;

/// A `StandardMaterial` extended with Star Wars holocall Fresnel and scanlines.
pub type HologramMaterial = ExtendedMaterial<StandardMaterial, HologramMaterialExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct HologramMaterialUniform {
    pub tint: Vec4,
    pub scanline_density: f32,
    pub scanline_speed: f32,
    pub rim_power: f32,
    pub intensity: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, HologramMaterialUniform)]
pub struct HologramMaterialExt {
    pub tint: Vec4,
    pub scanline_density: f32,
    pub scanline_speed: f32,
    pub rim_power: f32,
    pub intensity: f32,
}

impl Default for HologramMaterialExt {
    fn default() -> Self {
        let tint = Color::srgb(0.22, 0.76, 1.0).to_linear();
        Self {
            tint: Vec4::new(tint.red, tint.green, tint.blue, 1.0),
            scanline_density: 110.0,
            scanline_speed: 6.0,
            rim_power: 2.2,
            intensity: 2.4,
        }
    }
}

impl From<&HologramMaterialExt> for HologramMaterialUniform {
    fn from(ext: &HologramMaterialExt) -> Self {
        Self {
            tint: ext.tint,
            scanline_density: ext.scanline_density,
            scanline_speed: ext.scanline_speed,
            rim_power: ext.rim_power,
            intensity: ext.intensity,
        }
    }
}

impl MaterialExtension for HologramMaterialExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/hologram.wgsl".into()
    }
}

/// Marker placed on an actor root entity while `Change Hologram Mode` is active.
#[derive(Component, Default, Clone, Copy)]
pub struct HologramActor;

/// Original material handle saved on a descendant mesh while its actor is in
/// hologram mode.
#[derive(Component)]
enum SavedFromHologram {
    Standard(Handle<StandardMaterial>),
    Skin(Handle<SkinMaterial>),
    Hair(Handle<HairMaterial>),
    Eye(Handle<EyeMaterial>),
    Garment(Handle<GarmentMaterial>),
}

/// Cache of `HologramMaterial` handles keyed by source material `UntypedAssetId`
/// so repeated holocall actors reuse GPU materials instead of allocating new ones.
#[derive(Resource, Default)]
pub struct HologramCache(
    std::collections::HashMap<bevy::asset::UntypedAssetId, Handle<HologramMaterial>>,
);

impl crate::upgrades::ForgetMaterials for HologramCache {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|id, _| {
            id.try_typed::<StandardMaterial>()
                .map_or(true, |id| !gone.contains(&id))
        });
    }
}

/// Registers the hologram shader, `HologramMaterial` plugin, and the enter/exit
/// swap systems for [`HologramActor`].
pub struct HologramPlugin;

impl Plugin for HologramPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "hologram.wgsl");
        app.init_resource::<HologramCache>()
            .add_plugins(MaterialPlugin::<HologramMaterial>::default())
            .add_systems(PostUpdate, (apply_hologram_mode, restore_hologram_mode))
            .add_systems(PostUpdate, crate::upgrades::prune::<HologramCache>);
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_hologram_mode(
    mut commands: Commands,
    added: Query<Entity, Added<HologramActor>>,
    children: Query<&Children>,
    meshes: Query<
        (
            Option<&MeshMaterial3d<StandardMaterial>>,
            Option<&MeshMaterial3d<SkinMaterial>>,
            Option<&MeshMaterial3d<HairMaterial>>,
            Option<&MeshMaterial3d<EyeMaterial>>,
            Option<&MeshMaterial3d<GarmentMaterial>>,
        ),
        Without<SavedFromHologram>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    skins: Res<Assets<SkinMaterial>>,
    hairs: Res<Assets<HairMaterial>>,
    eyes: Res<Assets<EyeMaterial>>,
    garments: Res<Assets<GarmentMaterial>>,
    mut holograms: ResMut<Assets<HologramMaterial>>,
    mut cache: ResMut<HologramCache>,
) {
    for root in &added {
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((std_m, skin_m, hair_m, eye_m, garment_m)) = meshes.get(entity) else {
                continue;
            };
            let (source_id, saved, base_mat) = if let Some(m) = std_m
                && let Some(base) = standard.get(&m.0)
            {
                (
                    m.0.id().untyped(),
                    SavedFromHologram::Standard(m.0.clone()),
                    base.clone(),
                )
            } else if let Some(m) = skin_m
                && let Some(mat) = skins.get(&m.0)
            {
                (
                    m.0.id().untyped(),
                    SavedFromHologram::Skin(m.0.clone()),
                    mat.base.clone(),
                )
            } else if let Some(m) = hair_m
                && let Some(mat) = hairs.get(&m.0)
            {
                (
                    m.0.id().untyped(),
                    SavedFromHologram::Hair(m.0.clone()),
                    mat.base.clone(),
                )
            } else if let Some(m) = eye_m
                && let Some(mat) = eyes.get(&m.0)
            {
                (
                    m.0.id().untyped(),
                    SavedFromHologram::Eye(m.0.clone()),
                    mat.base.clone(),
                )
            } else if let Some(m) = garment_m
                && let Some(mat) = garments.get(&m.0)
            {
                (
                    m.0.id().untyped(),
                    SavedFromHologram::Garment(m.0.clone()),
                    mat.base.clone(),
                )
            } else {
                continue;
            };

            let holo_handle = cache
                .0
                .entry(source_id)
                .or_insert_with(|| {
                    let mut base = base_mat;
                    base.unlit = true;
                    base.alpha_mode = AlphaMode::Add;
                    holograms.add(HologramMaterial {
                        base,
                        extension: HologramMaterialExt::default(),
                    })
                })
                .clone();

            let mut ec = commands.entity(entity);
            match &saved {
                SavedFromHologram::Standard(_) => {
                    ec.remove::<MeshMaterial3d<StandardMaterial>>();
                }
                SavedFromHologram::Skin(_) => {
                    ec.remove::<MeshMaterial3d<SkinMaterial>>();
                }
                SavedFromHologram::Hair(_) => {
                    ec.remove::<MeshMaterial3d<HairMaterial>>();
                }
                SavedFromHologram::Eye(_) => {
                    ec.remove::<MeshMaterial3d<EyeMaterial>>();
                }
                SavedFromHologram::Garment(_) => {
                    ec.remove::<MeshMaterial3d<GarmentMaterial>>();
                }
            }
            ec.insert((saved, MeshMaterial3d(holo_handle)));
        }
    }
}

fn restore_hologram_mode(
    mut commands: Commands,
    mut removed: RemovedComponents<HologramActor>,
    children: Query<&Children>,
    saved_q: Query<&SavedFromHologram>,
) {
    for root in removed.read() {
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok(saved) = saved_q.get(entity) else {
                continue;
            };
            let mut ec = commands.entity(entity);
            ec.remove::<(MeshMaterial3d<HologramMaterial>, SavedFromHologram)>();
            match saved {
                SavedFromHologram::Standard(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromHologram::Skin(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromHologram::Hair(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromHologram::Eye(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
                SavedFromHologram::Garment(h) => {
                    ec.insert(MeshMaterial3d(h.clone()));
                }
            }
        }
    }
}
