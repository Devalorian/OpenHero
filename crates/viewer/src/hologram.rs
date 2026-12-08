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
    /// Three-stop projector hue ramp (`xyz` = linear RGB, `w` = luminance stop position).
    pub projector_hue0: Vec4,
    pub projector_hue1: Vec4,
    pub projector_hue3: Vec4,
    pub scanline_density: f32,
    pub scanline_speed: f32,
    pub rim_power: f32,
    pub intensity: f32,
    pub core_intensity: f32,
    pub flicker_amount: f32,
    pub _pad0: f32,
    pub _pad1: f32,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, HologramMaterialUniform)]
pub struct HologramMaterialExt {
    pub tint: Vec4,
    pub projector_hue0: Vec4,
    pub projector_hue1: Vec4,
    pub projector_hue3: Vec4,
    pub scanline_density: f32,
    pub scanline_speed: f32,
    pub rim_power: f32,
    pub intensity: f32,
    pub core_intensity: f32,
    pub flicker_amount: f32,
}

impl Default for HologramMaterialExt {
    fn default() -> Self {
        let tint = Color::srgb(0.22, 0.76, 1.0).to_linear();
        let h0 = Color::srgb(0.05, 0.28, 0.58).to_linear();
        let h1 = Color::srgb(0.22, 0.76, 1.0).to_linear();
        let h3 = Color::srgb(0.75, 0.96, 1.0).to_linear();
        Self {
            tint: Vec4::new(tint.red, tint.green, tint.blue, 1.0),
            projector_hue0: Vec4::new(h0.red, h0.green, h0.blue, 0.0),
            projector_hue1: Vec4::new(h1.red, h1.green, h1.blue, 0.5),
            projector_hue3: Vec4::new(h3.red, h3.green, h3.blue, 1.0),
            scanline_density: 110.0,
            scanline_speed: 6.0,
            rim_power: 2.2,
            intensity: 2.4,
            core_intensity: 0.55,
            flicker_amount: 0.08,
        }
    }
}

impl From<&HologramMaterialExt> for HologramMaterialUniform {
    fn from(ext: &HologramMaterialExt) -> Self {
        Self {
            tint: ext.tint,
            projector_hue0: ext.projector_hue0,
            projector_hue1: ext.projector_hue1,
            projector_hue3: ext.projector_hue3,
            scanline_density: ext.scanline_density,
            scanline_speed: ext.scanline_speed,
            rim_power: ext.rim_power,
            intensity: ext.intensity,
            core_intensity: ext.core_intensity,
            flicker_amount: ext.flicker_amount,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }
}

/// Global hologram settings synced to all active [`HologramMaterial`] assets.
#[derive(Resource, Debug, Clone)]
pub struct HologramSettings {
    pub tint: Vec4,
    pub projector_hue0: Vec4,
    pub projector_hue1: Vec4,
    pub projector_hue3: Vec4,
    pub scanline_density: f32,
    pub scanline_speed: f32,
    pub rim_power: f32,
    pub intensity: f32,
    pub core_intensity: f32,
    pub flicker_amount: f32,
}

impl Default for HologramSettings {
    fn default() -> Self {
        let d = HologramMaterialExt::default();
        Self {
            tint: d.tint,
            projector_hue0: d.projector_hue0,
            projector_hue1: d.projector_hue1,
            projector_hue3: d.projector_hue3,
            scanline_density: d.scanline_density,
            scanline_speed: d.scanline_speed,
            rim_power: d.rim_power,
            intensity: d.intensity,
            core_intensity: d.core_intensity,
            flicker_amount: d.flicker_amount,
        }
    }
}

impl HologramSettings {
    /// Sets a single hologram color and derives the three projector hue stops.
    pub fn set_color(&mut self, color: Color) {
        let lin = color.to_linear();
        self.tint = Vec4::new(lin.red, lin.green, lin.blue, 1.0);
        self.projector_hue0 = Vec4::new(lin.red * 0.3, lin.green * 0.35, lin.blue * 0.55, 0.0);
        self.projector_hue1 = Vec4::new(lin.red, lin.green, lin.blue, 0.5);
        self.projector_hue3 = Vec4::new(
            (lin.red + 0.55).min(1.0),
            (lin.green + 0.55).min(1.0),
            (lin.blue + 0.55).min(1.0),
            1.0,
        );
    }

    /// Sets explicit three-stop `projectorHue0`, `projectorHue1`, and `projectorHue3`.
    pub fn set_projector_hues(&mut self, hue0: Vec4, hue1: Vec4, hue3: Vec4) {
        self.projector_hue0 = hue0;
        self.projector_hue1 = hue1;
        self.projector_hue3 = hue3;
    }

    /// Sets core luminance fill and overall glow intensity.
    pub fn set_core_intensity(&mut self, core_intensity: f32, intensity: f32) {
        self.core_intensity = core_intensity.max(0.0);
        self.intensity = intensity.max(0.0);
    }

    /// Sets scanline density, vertical drift speed, and signal flicker amount.
    pub fn set_scanlines(&mut self, density: f32, speed: f32, flicker_amount: f32) {
        self.scanline_density = density.max(1.0);
        self.scanline_speed = speed;
        self.flicker_amount = flicker_amount.clamp(0.0, 0.5);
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
        app.init_resource::<HologramSettings>()
            .init_resource::<HologramCache>()
            .add_plugins(MaterialPlugin::<HologramMaterial>::default())
            .add_systems(
                PostUpdate,
                (
                    apply_hologram_mode,
                    restore_hologram_mode,
                    sync_hologram_settings,
                ),
            )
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
    settings: Res<HologramSettings>,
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
                        extension: HologramMaterialExt {
                            tint: settings.tint,
                            projector_hue0: settings.projector_hue0,
                            projector_hue1: settings.projector_hue1,
                            projector_hue3: settings.projector_hue3,
                            scanline_density: settings.scanline_density,
                            scanline_speed: settings.scanline_speed,
                            rim_power: settings.rim_power,
                            intensity: settings.intensity,
                            core_intensity: settings.core_intensity,
                            flicker_amount: settings.flicker_amount,
                        },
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

fn sync_hologram_settings(
    settings: Res<HologramSettings>,
    cache: Res<HologramCache>,
    mut holograms: ResMut<Assets<HologramMaterial>>,
) {
    if !settings.is_changed() {
        return;
    }
    for handle in cache.0.values() {
        if let Some(mut mat) = holograms.get_mut(handle) {
            mat.extension.tint = settings.tint;
            mat.extension.projector_hue0 = settings.projector_hue0;
            mat.extension.projector_hue1 = settings.projector_hue1;
            mat.extension.projector_hue3 = settings.projector_hue3;
            mat.extension.scanline_density = settings.scanline_density;
            mat.extension.scanline_speed = settings.scanline_speed;
            mat.extension.rim_power = settings.rim_power;
            mat.extension.intensity = settings.intensity;
            mat.extension.core_intensity = settings.core_intensity;
            mat.extension.flicker_amount = settings.flicker_amount;
        }
    }
}
