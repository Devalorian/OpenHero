//! Post-process 3D colour-grading LUT pass for SWTOR's per-room
//! `color_lookup_table` (`/art/colorcubes/...`) 32×32×32 volume textures.
//!
//! Runs right after Bevy's tonemapping pass on the linear HDR `ViewTarget`:
//! converts linear `[0..1]` into sRGB, samples the active room's LUT (and
//! optionally blends toward a target room's LUT during a transition), and
//! converts back to linear for swapchain output.

use bevy::asset::{RenderAssetUsages, embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin,
    UniformComponentPlugin,
};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_3d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BufferId,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, Extent3d, FilterMode, FragmentState,
    LoadOp, Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    ShaderType, SpecializedRenderPipeline, SpecializedRenderPipelines, StoreOp, TextureDimension,
    TextureFormat, TextureSampleType, TextureUsages, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;
use bevy::ui_render::render_pass::ui_pass;

/// Active 3D LUT handles attached to a `Camera3d`.
#[derive(Component, Clone, Debug, ExtractComponent)]
pub struct ColorCube {
    pub lut_a: Handle<Image>,
    pub lut_b: Handle<Image>,
}

/// Post-process colorblind compensation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum ColorblindMode {
    #[default]
    Off = 0,
    Protanopia = 1,
    Deuteranopia = 2,
    Tritanopia = 3,
}

/// Global colorblind post-process settings synced into [`ColorCubeParams`].
#[derive(Resource, Debug, Clone, Copy)]
pub struct ColorblindSettings {
    pub mode: ColorblindMode,
    pub strength: f32,
}

impl Default for ColorblindSettings {
    fn default() -> Self {
        Self {
            mode: ColorblindMode::Off,
            strength: 1.0,
        }
    }
}

/// Uniform parameters for blending, strength, and colorblind post-processing,
/// attached beside [`ColorCube`].
#[derive(Component, Clone, Copy, Debug, Default, ShaderType, ExtractComponent)]
pub struct ColorCubeParams {
    pub blend: f32,
    pub strength: f32,
    pub colorblind_mode: u32,
    pub colorblind_strength: f32,
}

impl ColorCubeParams {
    pub fn new(blend: f32, strength: f32) -> Self {
        Self {
            blend,
            strength,
            colorblind_mode: 0,
            colorblind_strength: 0.0,
        }
    }
}

/// Builds a Bevy 3D texture image from a cubic `size × size × size` RGBA8 LUT.
pub fn cube_image(size: u32, rgba: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
        TextureDimension::D3,
        rgba,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// A 2×2×2 identity 3D LUT used as a no-op fallback when a room names no
/// `color_lookup_table`.
pub fn identity_cube() -> Image {
    let mut rgba = Vec::with_capacity(2 * 2 * 2 * 4);
    for z in 0..2u8 {
        for y in 0..2u8 {
            for x in 0..2u8 {
                rgba.extend_from_slice(&[x * 255, y * 255, z * 255, 255]);
            }
        }
    }
    cube_image(2, rgba)
}

/// Render-schedule set containing the 3D colour-grading LUT pass so other
/// post-process passes (such as SWTOR bloom) can order cleanly before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ColorCubePass;

/// Registers the post-tonemapping 3D LUT pass on the Bevy render app.
pub struct ColorCubePlugin;

impl Plugin for ColorCubePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "colorcube.wgsl");
        app.init_resource::<ColorblindSettings>()
            .add_plugins((
                ExtractComponentPlugin::<ColorCube>::default(),
                ExtractComponentPlugin::<ColorCubeParams>::default(),
                UniformComponentPlugin::<ColorCubeParams>::default(),
            ))
            .add_systems(PostUpdate, sync_colorblind_params);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<SpecializedRenderPipelines<ColorCubePipeline>>()
            .add_systems(RenderStartup, init_colorcube_pipeline)
            .add_systems(
                Render,
                prepare_colorcube_pipelines.in_set(RenderSystems::Prepare),
            )
            // After every post-process in the set, and before the interface is
            // drawn over it.
            //
            // Sitting inside `PostProcess` beside FXAA, with only
            // `after(tonemapping)` to go on, left the two passes unordered. Both
            // write the view target, so which one won varied from frame to
            // frame and the picture strobed between graded and ungraded. The
            // interface pass holds the same slot, so leaving it unordered too
            // has the same effect on the HUD.
            .add_systems(
                Core3d,
                apply_colorcube
                    .in_set(ColorCubePass)
                    .after(Core3dSystems::PostProcess)
                    .before(ui_pass),
            );
    }
}

fn sync_colorblind_params(
    settings: Res<ColorblindSettings>,
    mut params: Query<&mut ColorCubeParams>,
) {
    if !settings.is_changed() {
        return;
    }
    let mode = settings.mode as u32;
    let strength = settings.strength.clamp(0.0, 1.0);
    for mut p in &mut params {
        p.colorblind_mode = mode;
        p.colorblind_strength = strength;
    }
}

#[derive(Resource)]
struct ColorCubePipeline {
    layout: BindGroupLayoutDescriptor,
    screen_sampler: Sampler,
    lut_sampler: Sampler,
    fullscreen_shader: FullscreenShader,
    fragment_shader: Handle<Shader>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ColorCubePipelineKey {
    target_format: TextureFormat,
}

impl SpecializedRenderPipeline for ColorCubePipeline {
    type Key = ColorCubePipelineKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("openhero_colorcube_pipeline".into()),
            layout: vec![self.layout.clone()],
            vertex: self.fullscreen_shader.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.fragment_shader.clone(),
                targets: vec![Some(ColorTargetState {
                    format: key.target_format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

#[derive(Component)]
struct ViewColorCubePipeline(CachedRenderPipelineId);

fn init_colorcube_pipeline(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    fullscreen_shader: Res<FullscreenShader>,
    asset_server: Res<AssetServer>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "openhero_colorcube_bind_group_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                texture_3d(TextureSampleType::Float { filterable: true }),
                texture_3d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<ColorCubeParams>(true),
            ),
        ),
    );
    let screen_sampler = render_device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    let lut_sampler = render_device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(ColorCubePipeline {
        layout,
        screen_sampler,
        lut_sampler,
        fullscreen_shader: fullscreen_shader.clone(),
        fragment_shader: load_embedded_asset!(asset_server.as_ref(), "colorcube.wgsl"),
    });
}

fn prepare_colorcube_pipelines(
    mut commands: Commands,
    pipeline_cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<ColorCubePipeline>>,
    cc_pipeline: Res<ColorCubePipeline>,
    views: Query<(Entity, &ExtractedView, Option<&ColorCube>), With<ViewTarget>>,
) {
    for (entity, view, cube) in &views {
        if cube.is_none() {
            commands.entity(entity).remove::<ViewColorCubePipeline>();
            continue;
        }
        let id = pipelines.specialize(
            &pipeline_cache,
            &cc_pipeline,
            ColorCubePipelineKey {
                target_format: view.target_format,
            },
        );
        commands.entity(entity).insert(ViewColorCubePipeline(id));
    }
}

type ColorCubeBindKey = (TextureViewId, TextureViewId, TextureViewId, Option<BufferId>);

#[derive(Default)]
struct ColorCubeBindGroupCache {
    entries: [(Option<ColorCubeBindKey>, Option<BindGroup>); 2],
    next: usize,
}

fn no_grade() -> bool {
    static NO_GRADE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO_GRADE.get_or_init(|| std::env::var_os("OPENHERO_NO_GRADE").is_some())
}

fn lut_trace() -> bool {
    static LUT_TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LUT_TRACE.get_or_init(|| std::env::var_os("OPENHERO_LUT_TRACE").is_some())
}

fn apply_colorcube(
    view: ViewQuery<(
        &ViewTarget,
        &ViewColorCubePipeline,
        &ColorCube,
        &ColorCubeParams,
        &DynamicUniformIndex<ColorCubeParams>,
    )>,
    pipeline_cache: Res<PipelineCache>,
    cc_pipeline: Res<ColorCubePipeline>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    uniforms: Res<ComponentUniforms<ColorCubeParams>>,
    mut bg_cache: Local<ColorCubeBindGroupCache>,
    mut ctx: RenderContext,
) {
    let (target, view_pipeline, cube, params, uniform_index) = view.into_inner();
    if params.strength <= 0.001 || no_grade() {
        return;
    }
    let Some(pipeline) = pipeline_cache.get_render_pipeline(view_pipeline.0) else {
        return;
    };
    let Some(uniform_binding) = uniforms.uniforms().binding() else {
        return;
    };
    // A LUT that is not in the render assets yet leaves the frame ungraded. It
    // used to be bound as a 1×1 white texture, which is not a no-op: grading
    // toward white washes the whole frame out, so a single frame with the image
    // missing showed as a flash.
    let (Some(lut_a), Some(lut_b)) = (gpu_images.get(&cube.lut_a), gpu_images.get(&cube.lut_b))
    else {
        if lut_trace() {
            error!("colour grade skipped: a LUT image is not in the render assets");
        }
        return;
    };
    let (lut_a, lut_b) = (&lut_a.texture_view, &lut_b.texture_view);
    let post = target.post_process_write();
    let uniform_buf_id = uniforms.uniforms().buffer().map(|b| b.id());
    let key: ColorCubeBindKey = (post.source.id(), lut_a.id(), lut_b.id(), uniform_buf_id);
    let slot = if let Some(idx) = bg_cache
        .entries
        .iter()
        .position(|(k, _)| *k == Some(key))
    {
        idx
    } else {
        let idx = bg_cache.next;
        bg_cache.next = (idx + 1) & 1;
        let bg = ctx.render_device().create_bind_group(
            "openhero_colorcube_bind_group",
            &pipeline_cache.get_bind_group_layout(&cc_pipeline.layout),
            &BindGroupEntries::sequential((
                post.source,
                &cc_pipeline.screen_sampler,
                lut_a as &_,
                lut_b as &_,
                &cc_pipeline.lut_sampler,
                uniform_binding,
            )),
        );
        bg_cache.entries[idx] = (Some(key), Some(bg));
        idx
    };
    let bind_group = bg_cache.entries[slot].1.as_ref().unwrap();
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("openhero_colorcube"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: post.destination,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Default::default()),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[uniform_index.index()]);
    pass.draw(0..3, 0..1);
}
