//! GPU-side un-premultiply blit for shared-device Ruffle rendering.
//!
//! Ruffle renders premultiplied sRGB bytes into its `Rgba8Unorm`
//! `TextureTarget`, while Bevy's UI (`ImageNode`) expects straight-alpha
//! `Rgba8UnormSrgb`. This blitter converts premultiplied alpha to straight
//! alpha in a single fullscreen-triangle pass on the shared `wgpu::Device`
//! and ping-pongs between two output textures so Bevy never samples a texture
//! while Ruffle is writing to it.

use std::time::Instant;

use ruffle_render_wgpu::wgpu;

/// Shared `wgpu` handles provided by the host (Bevy's `RenderApp`) so Ruffle
/// renders directly on the host's GPU device without CPU readback.
#[derive(Clone)]
pub struct SharedGpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// One rendered HUD frame residing directly on the shared GPU device.
pub struct GpuFrame {
    pub width: u32,
    pub height: u32,
    pub texture: wgpu::Texture,
    /// `Rgba8UnormSrgb` view ready for Bevy's UI sampler.
    pub view: wgpu::TextureView,
    /// Docked-panel bounds snapshotted at the exact moment this frame was drawn.
    pub dock: crate::PrefsDockState,
    /// When the HUD finished drawing it, so the host can report its age.
    pub drawn_at: Instant,
    /// Counts up by one for each frame drawn.
    pub number: u64,
}

struct OutputSlot {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    render_view: wgpu::TextureView,
    sample_view: wgpu::TextureView,
}

impl OutputSlot {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("flash_hud_shared_display"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            view_formats: &[
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ],
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        });
        let render_view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let sample_view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            ..Default::default()
        });
        Self {
            width,
            height,
            texture,
            render_view,
            sample_view,
        }
    }
}

const BLIT_SHADER: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = f32((idx & 1u) << 2u) - 1.0;
    let y = 1.0 - f32((idx & 2u) << 1u);
    return vec4<f32>(x, y, 0.0, 1.0);
}

@group(0) @binding(0)
var src_tex: texture_2d<f32>;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(src_tex, vec2<i32>(pos.xy), 0);
    // Light an additive shape added (the front end's glow lines: Ruffle
    // keeps their alpha at what is beneath, so their colour outruns it)
    // would be lost dividing by that alpha. Covering as much as its
    // brightest channel keeps all of it, dimming what is behind a little.
    let a = max(c.a, max(c.r, max(c.g, c.b)));
    let rgb = select(
        vec3<f32>(0.0),
        clamp(c.rgb / a, vec3<f32>(0.0), vec3<f32>(1.0)),
        a > 0.001,
    );
    return vec4<f32>(rgb, a);
}
"#;

pub struct GpuBlitter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    outputs: Option<[OutputSlot; 2]>,
    next_slot: usize,
}

impl GpuBlitter {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("flash_hud_unpremultiply_shader"),
            source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("flash_hud_unpremultiply_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("flash_hud_unpremultiply_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("flash_hud_unpremultiply_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            device,
            queue,
            bind_group_layout,
            pipeline,
            outputs: None,
            next_slot: 0,
        }
    }

    /// Un-premultiplies `src` into the next ping-pong display texture on the
    /// shared GPU queue and returns `(texture, srgb_view)` for Bevy's UI.
    pub fn blit(
        &mut self,
        src: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let needs_alloc = self
            .outputs
            .as_ref()
            .is_none_or(|pair| pair[0].width != width || pair[0].height != height);
        if needs_alloc {
            // Release previous render targets before allocating the new pair
            // so rapid window resizes do not spike VRAM into Out of Memory.
            self.outputs = None;
            self.outputs = Some([
                OutputSlot::new(&self.device, width, height),
                OutputSlot::new(&self.device, width, height),
            ]);
            self.next_slot = 0;
        }
        let slot_idx = self.next_slot;
        self.next_slot ^= 1;
        let slot = &self.outputs.as_ref().unwrap()[slot_idx];

        let src_view = src.create_view(&wgpu::TextureViewDescriptor {
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            ..Default::default()
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("flash_hud_unpremultiply_bg"),
            layout: &self.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&src_view),
            }],
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("flash_hud_unpremultiply_encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("flash_hud_unpremultiply_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &slot.render_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));

        (slot.texture.clone(), slot.sample_view.clone())
    }
}
