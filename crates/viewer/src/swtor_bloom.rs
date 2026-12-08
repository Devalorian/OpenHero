//! SWTOR 3-tier `BloomBlurPass` + `BloomComposite` post-processing pass.
//!
//! Replaces Bevy's default HDR `Bloom` with SWTOR's exact 3-tier pyramid:
//! - Tier 1 (1/4 res): bright-pass extract + 7-tap separable blur, 4-tap composite
//! - Tier 2 (1/8 res): downsample + 7-tap separable blur, 7-tap composite
//! - Tier 3 (1/16 res): downsample + 7-tap separable blur, 12-tap composite
//!
//! Runs in `Core3d` after `Core3dSystems::PostProcess` and immediately before
//! [`crate::colorcube::apply_colorcube`] so the 3D colour LUT grades the final
//! bloomed image just as SWTOR's `bloom_clut` pass does.

use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::schedule::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::{
    AddressMode, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, Extent3d, FilterMode, FragmentState,
    LoadOp, Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    ShaderType, SpecializedRenderPipeline, SpecializedRenderPipelines, StoreOp, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, UniformBuffer,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::TextureCache;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::Shader;

/// Per-camera SWTOR 3-tier bloom settings, updated smoothly per room by
/// `viewer_lighting::update_room_lighting`.
#[derive(Component, Clone, Copy, Debug, ExtractComponent)]
pub struct SwtorBloomParams {
    /// Overall bloom intensity multiplier (0 disables the pass).
    pub intensity: f32,
    /// Luminance threshold above which LDR highlights contribute to bloom.
    pub cutoff: f32,
    /// Per-tier composite weights (`bloom_layer0/1/2_intensity`, defaults `0.4, 0.7, 1.0`).
    pub layers: [f32; 3],
}

impl Default for SwtorBloomParams {
    fn default() -> Self {
        Self {
            intensity: 0.25,
            cutoff: 0.75,
            layers: [0.4, 0.7, 1.0],
        }
    }
}

#[derive(Clone, Copy, Default, ShaderType)]
struct BloomPassUniform {
    step_and_cutoff: Vec4,
    layer_weights: Vec4,
    tier12_inv: Vec4,
    tier3_inv: Vec4,
}

/// Registers the 3-tier SWTOR bloom composite post-processing pass.
pub struct SwtorBloomPlugin;

impl Plugin for SwtorBloomPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "swtor_bloom.wgsl");
        app.add_plugins(ExtractComponentPlugin::<SwtorBloomParams>::default());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<SpecializedRenderPipelines<SwtorBloomPipeline>>()
            .add_systems(RenderStartup, init_swtor_bloom_pipeline)
            .add_systems(
                Render,
                prepare_swtor_bloom_pipelines.in_set(RenderSystems::Prepare),
            )
            .add_systems(
                Core3d,
                apply_swtor_bloom
                    .after(Core3dSystems::PostProcess)
                    .before(crate::colorcube::ColorCubePass),
            );
    }
}

#[derive(Resource)]
struct SwtorBloomPipeline {
    single_layout: BindGroupLayoutDescriptor,
    composite_layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen_shader: FullscreenShader,
    shader: Handle<Shader>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum BloomPassKind {
    Extract,
    Blur,
    Composite,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SwtorBloomPipelineKey {
    kind: BloomPassKind,
    target_format: TextureFormat,
}

impl SpecializedRenderPipeline for SwtorBloomPipeline {
    type Key = SwtorBloomPipelineKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let (label, entry_point, layout) = match key.kind {
            BloomPassKind::Extract => (
                "swtor_bloom_extract_pipeline",
                "fs_extract",
                self.single_layout.clone(),
            ),
            BloomPassKind::Blur => (
                "swtor_bloom_blur_pipeline",
                "fs_blur",
                self.single_layout.clone(),
            ),
            BloomPassKind::Composite => (
                "swtor_bloom_composite_pipeline",
                "fs_composite",
                self.composite_layout.clone(),
            ),
        };
        RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout],
            vertex: self.fullscreen_shader.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                entry_point: Some(entry_point.into()),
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
struct ViewSwtorBloomPipelines {
    extract: CachedRenderPipelineId,
    blur: CachedRenderPipelineId,
    composite: CachedRenderPipelineId,
}

fn init_swtor_bloom_pipeline(
    mut commands: Commands,
    render_device: Res<RenderDevice>,
    fullscreen_shader: Res<FullscreenShader>,
    asset_server: Res<AssetServer>,
) {
    let single_layout = BindGroupLayoutDescriptor::new(
        "swtor_bloom_single_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<BloomPassUniform>(false),
            ),
        ),
    );
    let composite_layout = BindGroupLayoutDescriptor::new(
        "swtor_bloom_composite_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<BloomPassUniform>(false),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
            ),
        ),
    );
    let sampler = render_device.create_sampler(&SamplerDescriptor {
        address_mode_u: AddressMode::ClampToEdge,
        address_mode_v: AddressMode::ClampToEdge,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(SwtorBloomPipeline {
        single_layout,
        composite_layout,
        sampler,
        fullscreen_shader: fullscreen_shader.clone(),
        shader: load_embedded_asset!(asset_server.as_ref(), "swtor_bloom.wgsl"),
    });
}

fn prepare_swtor_bloom_pipelines(
    mut commands: Commands,
    pipeline_cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<SwtorBloomPipeline>>,
    bloom_pipeline: Res<SwtorBloomPipeline>,
    views: Query<(Entity, &ExtractedView, Option<&SwtorBloomParams>), With<ViewTarget>>,
) {
    let tier_format = TextureFormat::Rgba16Float;
    for (entity, view, params) in &views {
        if params.is_none() {
            commands.entity(entity).remove::<ViewSwtorBloomPipelines>();
            continue;
        }
        let extract = pipelines.specialize(
            &pipeline_cache,
            &bloom_pipeline,
            SwtorBloomPipelineKey {
                kind: BloomPassKind::Extract,
                target_format: tier_format,
            },
        );
        let blur = pipelines.specialize(
            &pipeline_cache,
            &bloom_pipeline,
            SwtorBloomPipelineKey {
                kind: BloomPassKind::Blur,
                target_format: tier_format,
            },
        );
        let composite = pipelines.specialize(
            &pipeline_cache,
            &bloom_pipeline,
            SwtorBloomPipelineKey {
                kind: BloomPassKind::Composite,
                target_format: view.target_format,
            },
        );
        commands.entity(entity).insert(ViewSwtorBloomPipelines {
            extract,
            blur,
            composite,
        });
    }
}

fn tier_descriptor(label: &'static str, width: u32, height: u32) -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    }
}

#[allow(clippy::too_many_arguments)]
fn run_single_pass(
    ctx: &mut RenderContext,
    pipeline_cache: &PipelineCache,
    bloom_pipeline: &SwtorBloomPipeline,
    pipeline_id: CachedRenderPipelineId,
    src_view: &bevy::render::render_resource::TextureView,
    dst_view: &bevy::render::render_resource::TextureView,
    uniform: BloomPassUniform,
    render_queue: &RenderQueue,
    label: &'static str,
) {
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipeline_id) else {
        return;
    };
    let mut ub = UniformBuffer::from(uniform);
    ub.write_buffer(ctx.render_device(), render_queue);
    let Some(binding) = ub.binding() else {
        return;
    };
    let bg = ctx.render_device().create_bind_group(
        label,
        &pipeline_cache.get_bind_group_layout(&bloom_pipeline.single_layout),
        &BindGroupEntries::sequential((src_view, &bloom_pipeline.sampler, binding)),
    );
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: dst_view,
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
    pass.set_bind_group(0, &bg, &[]);
    pass.draw(0..3, 0..1);
}

#[allow(clippy::too_many_arguments)]
fn apply_swtor_bloom(
    view: ViewQuery<(&ViewTarget, &ViewSwtorBloomPipelines, &SwtorBloomParams)>,
    pipeline_cache: Res<PipelineCache>,
    bloom_pipeline: Res<SwtorBloomPipeline>,
    mut texture_cache: ResMut<TextureCache>,
    render_queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let (target, view_pipelines, params) = view.into_inner();
    if params.intensity <= 0.001 {
        return;
    }
    let Some(composite_pipeline) = pipeline_cache.get_render_pipeline(view_pipelines.composite)
    else {
        return;
    };
    if pipeline_cache
        .get_render_pipeline(view_pipelines.extract)
        .is_none()
        || pipeline_cache
            .get_render_pipeline(view_pipelines.blur)
            .is_none()
    {
        return;
    }

    let size = target.main_texture().size();
    let w1 = (size.width / 4).max(1);
    let h1 = (size.height / 4).max(1);
    let w2 = (w1 / 2).max(1);
    let h2 = (h1 / 2).max(1);
    let w3 = (w2 / 2).max(1);
    let h3 = (h2 / 2).max(1);

    let device = ctx.render_device();
    let t1_a = texture_cache.get(device, tier_descriptor("swtor_bloom_t1_a", w1, h1));
    let t1_b = texture_cache.get(device, tier_descriptor("swtor_bloom_t1_b", w1, h1));
    let t2_a = texture_cache.get(device, tier_descriptor("swtor_bloom_t2_a", w2, h2));
    let t2_b = texture_cache.get(device, tier_descriptor("swtor_bloom_t2_b", w2, h2));
    let t3_a = texture_cache.get(device, tier_descriptor("swtor_bloom_t3_a", w3, h3));
    let t3_b = texture_cache.get(device, tier_descriptor("swtor_bloom_t3_b", w3, h3));

    let post = target.post_process_write();

    // 1. Extract bright specular + HDR emissive energy into tier 1 (1/4 res).
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.extract,
        post.source,
        &t1_a.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(
                1.0 / size.width.max(1) as f32,
                1.0 / size.height.max(1) as f32,
                params.cutoff,
                params.intensity,
            ),
            ..default()
        },
        &render_queue,
        "swtor_bloom_extract",
    );

    // 2. Tier 1 separable 7-tap blur (H -> t1_b, V -> t1_a).
    let inv1 = Vec2::new(1.0 / w1 as f32, 1.0 / h1 as f32);
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.blur,
        &t1_a.default_view,
        &t1_b.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(inv1.x, 0.0, 0.0, 0.0),
            ..default()
        },
        &render_queue,
        "swtor_bloom_t1_blur_h",
    );
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.blur,
        &t1_b.default_view,
        &t1_a.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(0.0, inv1.y, 0.0, 0.0),
            ..default()
        },
        &render_queue,
        "swtor_bloom_t1_blur_v",
    );

    // 3. Tier 2 (1/8 res) downsample + separable 7-tap blur (H -> t2_b, V -> t2_a).
    let inv2 = Vec2::new(1.0 / w2 as f32, 1.0 / h2 as f32);
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.blur,
        &t1_a.default_view,
        &t2_b.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(inv2.x, 0.0, 0.0, 0.0),
            ..default()
        },
        &render_queue,
        "swtor_bloom_t2_blur_h",
    );
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.blur,
        &t2_b.default_view,
        &t2_a.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(0.0, inv2.y, 0.0, 0.0),
            ..default()
        },
        &render_queue,
        "swtor_bloom_t2_blur_v",
    );

    // 4. Tier 3 (1/16 res) downsample + separable 7-tap blur (H -> t3_b, V -> t3_a).
    let inv3 = Vec2::new(1.0 / w3 as f32, 1.0 / h3 as f32);
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.blur,
        &t2_a.default_view,
        &t3_b.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(inv3.x, 0.0, 0.0, 0.0),
            ..default()
        },
        &render_queue,
        "swtor_bloom_t3_blur_h",
    );
    run_single_pass(
        &mut ctx,
        &pipeline_cache,
        &bloom_pipeline,
        view_pipelines.blur,
        &t3_b.default_view,
        &t3_a.default_view,
        BloomPassUniform {
            step_and_cutoff: Vec4::new(0.0, inv3.y, 0.0, 0.0),
            ..default()
        },
        &render_queue,
        "swtor_bloom_t3_blur_v",
    );

    // 5. Final 3-tier `BloomComposite` pass onto the main ViewTarget.
    let mut comp_ub = UniformBuffer::from(BloomPassUniform {
        step_and_cutoff: Vec4::new(0.0, 0.0, params.cutoff, params.intensity),
        layer_weights: Vec4::new(params.layers[0], params.layers[1], params.layers[2], 0.0),
        tier12_inv: Vec4::new(inv1.x, inv1.y, inv2.x, inv2.y),
        tier3_inv: Vec4::new(inv3.x, inv3.y, 0.0, 0.0),
    });
    comp_ub.write_buffer(ctx.render_device(), &render_queue);
    let Some(comp_binding) = comp_ub.binding() else {
        return;
    };
    let comp_bg = ctx.render_device().create_bind_group(
        "swtor_bloom_composite_bg",
        &pipeline_cache.get_bind_group_layout(&bloom_pipeline.composite_layout),
        &BindGroupEntries::sequential((
            post.source,
            &bloom_pipeline.sampler,
            comp_binding,
            &t1_a.default_view,
            &t2_a.default_view,
            &t3_a.default_view,
        )),
    );
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("swtor_bloom_composite"),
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
    pass.set_pipeline(composite_pipeline);
    pass.set_bind_group(0, &comp_bg, &[]);
    pass.draw(0..3, 0..1);
}
