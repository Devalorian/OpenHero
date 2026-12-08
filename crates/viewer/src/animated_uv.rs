//! SWTOR's layered `AnimatedUV` effects: a light's fog, a god ray, a starry
//! sky. Such a material names more than its diffuse: `AnimatedTexture1`
//! and `AnimatedTexture2`, each scrolling at its own speed with its own
//! tint, and a `FresnelGradient` that fades the effect between two hues as
//! the surface turns from the camera. A `StandardMaterial` draws one map,
//! so such a fog was a flat white slab; this extension blends them all.
//!
//! `animated_uv.wgsl` combines the layers from the material's own
//! parameters (its tints, hues and bloom weights), matched against how the
//! effects look in game. A placement's own colour (`0x1aa15a81`) is its
//! `diffuseFlatColorProp`: it is what makes the front end's fogs blue on one
//! side and red on the other.
//!
//! [`crate::materials::Library`] registers each such material's layers by
//! its `StandardMaterial`; [`upgrade_animated_uv`] swaps every mesh drawn
//! with one to its [`AnimatedUvMaterial`].

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use bevy::asset::embedded_asset;
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexFormat};
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

/// A model's third UV set, where it has its own: an effect's second layer
/// tiles on it (a fog box's runs upside down to its first).
pub const ATTRIBUTE_UV_2: MeshVertexAttribute =
    MeshVertexAttribute::new("Vertex_Uv_2", 0x5357_7202, VertexFormat::Float32x2);

/// A `StandardMaterial` (its diffuse, blend and sides) with the layers.
pub type AnimatedUvMaterial = ExtendedMaterial<StandardMaterial, AnimatedUvExt>;

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct AnimatedUvUniform {
    pub tint0: Vec4,
    /// `animTexTint1`, a strength, in `x`.
    pub tint1: Vec4,
    pub tint2: Vec4,
    pub hue0: Vec4,
    pub hue1: Vec4,
    /// The placement's colour (`diffuseFlatColorProp`), white for none.
    pub flat: Vec4,
    /// Scroll of the diffuse (`xy`) and of layer 1 (`zw`), repeats a second.
    pub scroll01: Vec4,
    /// Scroll of layer 2 (`xy`); 1 when there is a fresnel gradient (`z`).
    pub scroll2: Vec4,
    /// `BloomMaterialParams`: on screen (`x`), into the bloom (`y`).
    pub bloom: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[uniform(100, AnimatedUvUniform)]
pub struct AnimatedUvExt {
    pub uniform: AnimatedUvUniform,
    #[texture(101)]
    #[sampler(102)]
    pub layer1: Option<Handle<Image>>,
    #[texture(103)]
    #[sampler(104)]
    pub layer2: Option<Handle<Image>>,
    #[texture(105)]
    #[sampler(106)]
    pub fresnel: Option<Handle<Image>>,
}

impl From<&AnimatedUvExt> for AnimatedUvUniform {
    fn from(ext: &AnimatedUvExt) -> Self {
        ext.uniform
    }
}

impl MaterialExtension for AnimatedUvExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://viewer/animated_uv.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://viewer/animated_uv.wgsl".into()
    }

    /// Reads each UV set the mesh has, so each layer tiles on its own; one
    /// it lacks falls back to the first.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let mut attributes = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
        let mut defs = Vec::new();
        for (attribute, location, def) in [
            (Mesh::ATTRIBUTE_NORMAL, 1, "AUV_NORMAL"),
            (Mesh::ATTRIBUTE_UV_0, 2, "AUV_UV0"),
            (Mesh::ATTRIBUTE_UV_1, 3, "AUV_UV1"),
            (ATTRIBUTE_UV_2, 4, "AUV_UV2"),
        ] {
            if layout.0.contains(attribute.clone()) {
                attributes.push(attribute.at_shader_location(location));
                defs.push(def);
            }
        }
        descriptor.vertex.buffers = vec![layout.0.get_layout(&attributes)?];
        for def in defs {
            descriptor.vertex.shader_defs.push(def.into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push(def.into());
            }
        }
        Ok(())
    }
}

/// One layered material's extension, waiting for a mesh drawn with it.
#[derive(Debug, Clone)]
pub struct Layered {
    pub ext: AnimatedUvExt,
}

/// The layered materials made so far, by the `StandardMaterial` a mesh is
/// spawned with. Shared by every [`crate::materials::Library`] in a run.
static LAYERED: LazyLock<Mutex<HashMap<AssetId<StandardMaterial>, Layered>>> =
    LazyLock::new(Default::default);

/// Says that meshes drawn with `material` draw `layered` instead.
pub fn register(material: AssetId<StandardMaterial>, layered: Layered) {
    if let Ok(mut map) = LAYERED.lock() {
        map.insert(material, layered);
    }
}

/// The layers registered for `material`.
pub fn layered(material: AssetId<StandardMaterial>) -> Option<Layered> {
    LAYERED.lock().ok()?.get(&material).cloned()
}

#[derive(Resource, Default)]
struct Upgraded(HashMap<AssetId<StandardMaterial>, Handle<AnimatedUvMaterial>>);

impl crate::upgrades::ForgetMaterials for Upgraded {
    fn forget(&mut self, gone: &std::collections::HashSet<AssetId<StandardMaterial>>) {
        self.0.retain(|id, _| !gone.contains(id));
        if let Ok(mut layered) = LAYERED.lock() {
            layered.retain(|id, _| !gone.contains(id));
        }
    }
}

/// Registers the shader, the material and the swap.
pub struct AnimatedUvPlugin;

impl Plugin for AnimatedUvPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "animated_uv.wgsl");
        app.add_plugins(MaterialPlugin::<AnimatedUvMaterial>::default())
            .init_resource::<Upgraded>()
            .add_systems(PostUpdate, upgrade_animated_uv)
            .add_systems(PostUpdate, crate::upgrades::prune::<Upgraded>);
    }
}

/// Swaps a mesh given a layered material (spawned, or given it later as
/// its textures arrive) to its [`AnimatedUvMaterial`].
#[allow(clippy::type_complexity)]
fn upgrade_animated_uv(
    mut commands: Commands,
    query: Query<
        (Entity, &MeshMaterial3d<StandardMaterial>),
        Changed<MeshMaterial3d<StandardMaterial>>,
    >,
    standard: Res<Assets<StandardMaterial>>,
    mut layered_materials: ResMut<Assets<AnimatedUvMaterial>>,
    mut cache: ResMut<Upgraded>,
) {
    for (entity, mat) in &query {
        let id = mat.0.id();
        let handle = if let Some(cached) = cache.0.get(&id) {
            cached.clone()
        } else {
            let Some(layers) = layered(id) else {
                continue;
            };
            let Some(base) = standard.get(id) else {
                continue;
            };
            let handle = layered_materials.add(AnimatedUvMaterial {
                base: base.clone(),
                extension: layers.ext,
            });
            cache.0.insert(id, handle.clone());
            handle
        };
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(handle));
    }
}
