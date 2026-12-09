//! Custom Bevy PBR material extension for `AtlasBody`, `AtlasHead`, and
//! `HighQualityCharacter` character shaders, including their Z-prepass and
//! shadow-map alpha-test and player-dissolve variants (`ZPrepass_AtlasBody`,
//! `ZPrepass_AtlasHead`, `ShadowMap_AtlasBody`).

use std::collections::HashMap;

use bevy::asset::embedded_asset;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use crate::uber::{
    DisableSelfShadowing, RoomLighting, ShadowId, SwtorRampTexture, find_room_lighting,
    find_shadow_mask,
};

/// A `StandardMaterial` extended with `AtlasBody`, `AtlasHead`, or
/// `HighQualityCharacter` character shading plus prepass/shadow alpha-test.
pub type AtlasCharMaterial = ExtendedMaterial<StandardMaterial, AtlasCharMaterialExt>;

/// Selects which character atlas shader path runs in `atlas_char.wgsl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Reflect)]
#[repr(u32)]
pub enum AtlasCharMode {
    #[default]
    AtlasBody = 0,
    AtlasHead = 1,
    HighQualityCharacter = 2,
}

/// Bitmask flags packed into [`AtlasCharUniform::flags`].
pub const ATLAS_FLAG_ROTATION_MAP: u32 = 1 << 0;
pub const ATLAS_FLAG_GLOSS_MAP: u32 = 1 << 1;
pub const ATLAS_FLAG_DIRECTION_MAP: u32 = 1 << 2;
pub const ATLAS_FLAG_PALETTE_MASK: u32 = 1 << 3;
pub const ATLAS_FLAG_WRINKLES: u32 = 1 << 4;
pub const ATLAS_FLAG_ANIMATED_TEX: u32 = 1 << 5;
pub const ATLAS_FLAG_USES_FUR: u32 = 1 << 6;

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct AtlasCharUniform {
    pub mode: u32,
    pub flags: u32,
    pub region_param: f32,
    pub skin_detail_smoothing: f32,
    /// `.rgb` = `FlushTone` in gamma space, `.w` = `FleshBrightness`.
    pub flush_tone: Vec4,
    /// `.x` = wrinkle intensity, `.y` = rim light fade, `.z` = alpha ref,
    /// `.w` = player dissolve fade (`0.0` = visible, `1.0` = dissolved).
    pub wrinkle_params: Vec4,
    pub wrinkle_mult1: Vec4,
    pub wrinkle_mult2: Vec4,
    /// `.xy` = animatedTexture1 UV scroll speed, `.z` = clock random offset,
    /// `.w` = unused padding.
    pub scroll_params: Vec4,
    /// Clamped `[0, 1]` `(intensity, blur, contrast, spec_influence)` for `#envmap`.
    pub reflection_params: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, AtlasCharUniform)]
pub struct AtlasCharMaterialExt {
    pub mode: AtlasCharMode,
    pub flags: u32,
    pub region_param: f32,
    pub skin_detail_smoothing: f32,
    pub flush_tone: Vec4,
    pub wrinkle_params: Vec4,
    pub wrinkle_mult1: Vec4,
    pub wrinkle_mult2: Vec4,
    pub scroll_params: Vec4,
    pub reflection_params: Vec4,
    #[texture(101)]
    #[sampler(102)]
    pub ramp_texture: Handle<Image>,
    #[texture(103)]
    #[sampler(104)]
    pub rotation_map: Option<Handle<Image>>,
    #[texture(105)]
    #[sampler(106)]
    pub gloss_map: Option<Handle<Image>>,
    #[texture(107)]
    #[sampler(108)]
    pub direction_map: Option<Handle<Image>>,
    #[texture(109)]
    #[sampler(110)]
    pub palette_mask: Option<Handle<Image>>,
    #[texture(111)]
    #[sampler(112)]
    pub wrinkle_map: Option<Handle<Image>>,
    #[texture(113)]
    #[sampler(114)]
    pub wrinkle_mask: Option<Handle<Image>>,
    #[texture(115)]
    #[sampler(116)]
    pub animated_tex: Option<Handle<Image>>,
    #[storage(120, read_only)]
    pub lighting_buffer: Handle<ShaderBuffer>,
    #[texture(121)]
    #[sampler(122)]
    pub cloud_texture: Handle<Image>,
    #[texture(123)]
    pub cloud_mask_texture: Handle<Image>,
    #[storage(125, read_only)]
    pub local_lights_buffer: Handle<ShaderBuffer>,
    #[texture(126)]
    pub gobo_atlas_texture: Handle<Image>,
    #[texture(127)]
    pub falloff_ramp_texture: Handle<Image>,
}

impl From<&AtlasCharMaterialExt> for AtlasCharUniform {
    fn from(ext: &AtlasCharMaterialExt) -> Self {
        Self {
            mode: ext.mode as u32,
            flags: ext.flags,
            region_param: ext.region_param,
            skin_detail_smoothing: ext.skin_detail_smoothing,
            flush_tone: ext.flush_tone,
            wrinkle_params: ext.wrinkle_params,
            wrinkle_mult1: ext.wrinkle_mult1,
            wrinkle_mult2: ext.wrinkle_mult2,
            scroll_params: ext.scroll_params,
            reflection_params: ext.reflection_params,
        }
    }
}

impl MaterialExtension for AtlasCharMaterialExt {
    /// Blended passes write alpha the way the game does; see
    /// [`crate::upgrades::game_alpha_channel_blend`].
    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        _layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        _key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        crate::upgrades::game_alpha_channel_blend(descriptor);
        Ok(())
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/atlas_char.wgsl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        "embedded://viewer/atlas_char.wgsl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://viewer/atlas_char_prepass.wgsl".into()
    }
}

/// Marker attached to `AtlasBody`, `AtlasHead`, or `HighQualityCharacter`
/// meshes so [`AtlasCharPlugin`] upgrades their `StandardMaterial`.
#[derive(Component, Clone)]
pub struct AtlasCharMesh {
    pub mode: AtlasCharMode,
    pub flush_tone: Vec3,
    pub flesh_brightness: f32,
    pub skin_detail_smoothing: f32,
    pub region_param: f32,
    pub alpha_ref: f32,
    pub uses_fur: bool,
    pub rotation_map: Option<Handle<Image>>,
    pub gloss_map: Option<Handle<Image>>,
    pub direction_map: Option<Handle<Image>>,
    pub palette_mask: Option<Handle<Image>>,
    pub wrinkle_map: Option<Handle<Image>>,
    pub wrinkle_mask: Option<Handle<Image>>,
    pub wrinkle_intensity: f32,
    pub wrinkle_mult1: [f32; 4],
    pub wrinkle_mult2: [f32; 4],
    pub animated_tex: Option<Handle<Image>>,
    pub scroll_speed: Vec2,
    pub reflection_params: Vec4,
}

impl Default for AtlasCharMesh {
    fn default() -> Self {
        Self {
            mode: AtlasCharMode::AtlasBody,
            flush_tone: Vec3::new(0.85, 0.35, 0.25),
            flesh_brightness: 0.1,
            skin_detail_smoothing: 0.0,
            region_param: 0.0,
            alpha_ref: 0.5,
            uses_fur: false,
            rotation_map: None,
            gloss_map: None,
            direction_map: None,
            palette_mask: None,
            wrinkle_map: None,
            wrinkle_mask: None,
            wrinkle_intensity: 0.0,
            wrinkle_mult1: [0.0; 4],
            wrinkle_mult2: [0.0; 4],
            animated_tex: None,
            scroll_speed: Vec2::ZERO,
            reflection_params: Vec4::ZERO,
        }
    }
}

#[derive(Resource, Default)]
struct UpgradedAtlasChars(
    HashMap<
        (AssetId<StandardMaterial>, u32, AssetId<Image>, AssetId<ShaderBuffer>),
        Handle<AtlasCharMaterial>,
    >,
);

impl crate::upgrades::ForgetMaterials for UpgradedAtlasChars {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|(id, _, _, _), _| !gone.contains(id));
    }
}

/// Per-actor screen-space dither dissolve factor (`*_fade` / `oneMinusDissolveFadeFactor`).
/// `0.0` is fully visible and `1.0` is completely dissolved.
#[derive(Component, Debug, Clone, Copy, Default, Reflect)]
pub struct CharacterDissolve {
    pub fade: f32,
}

/// Registers the embedded `AtlasBody`, `AtlasHead`, and `HighQualityCharacter`
/// shaders (including Z-prepass and shadow-map variants) and the upgrade system.
pub struct AtlasCharPlugin;

impl Plugin for AtlasCharPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "atlas_char.wgsl");
        embedded_asset!(app, "atlas_char_prepass.wgsl");
        app.add_plugins(MaterialPlugin::<AtlasCharMaterial>::default())
            .init_resource::<UpgradedAtlasChars>()
            .add_systems(
                PostUpdate,
                (upgrade_atlas_char_materials, sync_character_dissolve),
            )
            .add_systems(PostUpdate, crate::upgrades::prune::<UpgradedAtlasChars>);
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn sync_character_dissolve(
    actors: Query<(Entity, &CharacterDissolve), Changed<CharacterDissolve>>,
    children: Query<&Children>,
    char_meshes: Query<(
        Option<&MeshMaterial3d<crate::skin::SkinMaterial>>,
        Option<&MeshMaterial3d<crate::hair::HairMaterial>>,
        Option<&MeshMaterial3d<crate::eye::EyeMaterial>>,
        Option<&MeshMaterial3d<crate::garment::GarmentMaterial>>,
        Option<&MeshMaterial3d<crate::garment_scrolling::GarmentScrollingMaterial>>,
        Option<&MeshMaterial3d<crate::creature::CreatureMaterial>>,
        Option<&MeshMaterial3d<crate::uber_hueable::UberHueableMaterial>>,
        Option<&MeshMaterial3d<AtlasCharMaterial>>,
    )>,
    mut skins: ResMut<Assets<crate::skin::SkinMaterial>>,
    mut hairs: ResMut<Assets<crate::hair::HairMaterial>>,
    mut eyes: ResMut<Assets<crate::eye::EyeMaterial>>,
    mut garments: ResMut<Assets<crate::garment::GarmentMaterial>>,
    mut gs_mats: ResMut<Assets<crate::garment_scrolling::GarmentScrollingMaterial>>,
    mut creatures: ResMut<Assets<crate::creature::CreatureMaterial>>,
    mut hueables: ResMut<Assets<crate::uber_hueable::UberHueableMaterial>>,
    mut atlas_mats: ResMut<Assets<AtlasCharMaterial>>,
) {
    for (root, dissolve) in &actors {
        let fade = dissolve.fade.clamp(0.0, 1.0);
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((skin, hair, eye, gar, gs, creature, uh, atlas)) = char_meshes.get(entity) else {
                continue;
            };
            if let Some(m) = skin
                && let Some(mut mat) = skins.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = hair
                && let Some(mut mat) = hairs.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = eye
                && let Some(mut mat) = eyes.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = gar
                && let Some(mut mat) = garments.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = gs
                && let Some(mut mat) = gs_mats.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = creature
                && let Some(mut mat) = creatures.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = uh
                && let Some(mut mat) = hueables.get_mut(&m.0)
            {
                mat.extension.dissolve_factor = fade;
            }
            if let Some(m) = atlas
                && let Some(mut mat) = atlas_mats.get_mut(&m.0)
            {
                mat.extension.wrinkle_params.w = fade;
            }
        }
    }
}

fn upgrade_atlas_char_materials(
    mut commands: Commands,
    query: Query<(Entity, &MeshMaterial3d<StandardMaterial>, &AtlasCharMesh), crate::upgrades::Rebuild<AtlasCharMesh>>,
    room_lights: Query<&RoomLighting>,
    disable_self: Query<&DisableSelfShadowing>,
    shadow_ids: Query<&ShadowId>,
    parents: Query<&ChildOf>,
    standard: Res<Assets<StandardMaterial>>,
    mut atlas_mats: ResMut<Assets<AtlasCharMaterial>>,
    mut cache: ResMut<UpgradedAtlasChars>,
    ramp: Res<SwtorRampTexture>,
) {
    for (entity, mat, atlas) in &query {
        let id = mat.0.id();
        let (ramp_handle, lighting_handle, cloud_texture, cloud_mask_texture) =
            find_room_lighting(entity, &room_lights, &parents)
                .map(|r| {
                    (
                        r.0.ramp.clone(),
                        r.0.lighting.clone(),
                        r.0.cloud_texture.clone(),
                        r.0.cloud_mask_texture.clone(),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        ramp.handle.clone(),
                        ramp.lighting.clone(),
                        ramp.cloud_texture.clone(),
                        ramp.cloud_mask_texture.clone(),
                    )
                });
        let (no_self_shadow, shadow_id) =
            find_shadow_mask(entity, &disable_self, &shadow_ids, &parents);
        let key = (id, atlas.mode as u32, ramp_handle.id(), lighting_handle.id());
        let handle = if !no_self_shadow && shadow_id == 0
            && let Some(cached) = cache.0.get(&key)
        {
            cached.clone()
        } else if let Some(base) = standard.get(id) {
            let mut flags = 0u32;
            if atlas.rotation_map.is_some() {
                flags |= ATLAS_FLAG_ROTATION_MAP;
            }
            if atlas.gloss_map.is_some() {
                flags |= ATLAS_FLAG_GLOSS_MAP;
            }
            if atlas.direction_map.is_some() {
                flags |= ATLAS_FLAG_DIRECTION_MAP;
            }
            if atlas.palette_mask.is_some() {
                flags |= ATLAS_FLAG_PALETTE_MASK;
            }
            if atlas.wrinkle_map.is_some() && atlas.wrinkle_mask.is_some() {
                flags |= ATLAS_FLAG_WRINKLES;
            }
            if atlas.animated_tex.is_some() {
                flags |= ATLAS_FLAG_ANIMATED_TEX;
            }
            if atlas.uses_fur {
                flags |= ATLAS_FLAG_USES_FUR;
            }
            if no_self_shadow {
                flags |= 1 << 16;
            }
            flags |= (shadow_id & 0x7fff) << 17;
            let handle = atlas_mats.add(AtlasCharMaterial {
                base: base.clone(),
                extension: AtlasCharMaterialExt {
                    mode: atlas.mode,
                    flags,
                    region_param: atlas.region_param,
                    skin_detail_smoothing: atlas.skin_detail_smoothing,
                    flush_tone: atlas.flush_tone.extend(atlas.flesh_brightness),
                    wrinkle_params: Vec4::new(atlas.wrinkle_intensity, 0.0, atlas.alpha_ref, 0.0),
                    wrinkle_mult1: Vec4::from_array(atlas.wrinkle_mult1),
                    wrinkle_mult2: Vec4::from_array(atlas.wrinkle_mult2),
                    scroll_params: Vec4::new(
                        atlas.scroll_speed.x,
                        atlas.scroll_speed.y,
                        0.0,
                        0.0,
                    ),
                    reflection_params: atlas.reflection_params,
                    ramp_texture: ramp_handle,
                    rotation_map: atlas.rotation_map.clone(),
                    gloss_map: atlas.gloss_map.clone(),
                    direction_map: atlas.direction_map.clone(),
                    palette_mask: atlas.palette_mask.clone(),
                    wrinkle_map: atlas.wrinkle_map.clone(),
                    wrinkle_mask: atlas.wrinkle_mask.clone(),
                    animated_tex: atlas.animated_tex.clone(),
                    lighting_buffer: lighting_handle,
                    cloud_texture,
                    cloud_mask_texture,
                    local_lights_buffer: ramp.local_lights.clone(),
                    gobo_atlas_texture: ramp.gobo_atlas.clone(),
                    falloff_ramp_texture: ramp.falloff_ramp_atlas.clone(),
                },
            });
            if !no_self_shadow && shadow_id == 0 {
                cache.0.insert(key, handle.clone());
            }
            handle
        } else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(crate::upgrades::SourceMaterial(mat.0.clone()))
            .insert(MeshMaterial3d(handle));
    }
}
