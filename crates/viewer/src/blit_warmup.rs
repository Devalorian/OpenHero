//! The output blit's pipelines, made while the game starts.
//!
//! Every camera's picture reaches its target through Bevy's blit pipeline,
//! specialised by the target's format, the camera's blend and the colour
//! space it composites in. Bevy waits for that pipeline on the frame a new
//! combination first appears. On an area's arrival that wait sat behind the
//! area's whole burst of material shaders, up to 2.9 s in one frame, for a
//! pipeline that compiles in milliseconds. Asking for the combinations the
//! viewer's cameras use while the game starts (window, portraits, render
//! targets; first camera or blended over another) has them compiled before
//! any area loads, so the arrival frame finds them ready.

use bevy::core_pipeline::blit::{BlitPipeline, BlitPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    BlendState, PipelineCache, SpecializedRenderPipelines, TextureFormat,
};
use bevy::render::{Render, RenderApp, RenderSystems};

/// Asks for the blit pipelines once, without waiting for them.
pub struct BlitWarmupPlugin;

impl Plugin for BlitWarmupPlugin {
    fn build(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(Render, warm.in_set(RenderSystems::Prepare));
        }
    }
}

/// The target formats a camera of the viewer draws into: the window's
/// swapchain and the images portraits and render-to-texture rooms use.
const FORMATS: [TextureFormat; 4] = [
    TextureFormat::Bgra8UnormSrgb,
    TextureFormat::Rgba8UnormSrgb,
    TextureFormat::Bgra8Unorm,
    TextureFormat::Rgba8Unorm,
];

fn warm(
    mut done: Local<bool>,
    pipeline_cache: Res<PipelineCache>,
    blit: Option<Res<BlitPipeline>>,
    mut pipelines: ResMut<SpecializedRenderPipelines<BlitPipeline>>,
) {
    if *done {
        return;
    }
    let Some(blit) = blit else { return };
    *done = true;
    let spaces = [
        None,
        Some(bevy::camera::CompositingSpace::Srgb),
        Some(bevy::camera::CompositingSpace::Linear),
    ];
    let mut asked = 0;
    for target_format in FORMATS {
        for blend_state in [None, Some(BlendState::ALPHA_BLENDING)] {
            for source_space in spaces {
                pipelines.specialize(
                    &pipeline_cache,
                    &blit,
                    BlitPipelineKey {
                        target_format,
                        blend_state,
                        samples: 1,
                        source_space,
                    },
                );
                asked += 1;
            }
        }
    }
    debug!("blit warm-up: {asked} output pipelines asked for at start");
}
