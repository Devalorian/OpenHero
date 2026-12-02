//! Counts the frames the renderer has drawn completely.
//!
//! Bevy compiles its shaders in the background. Until a shader is ready,
//! whatever needs it is left out of the frame, so the first frames of a run
//! can come out empty. [`DrawnFrames`] counts the frames that were drawn
//! while no shader was still waiting. The loading screen uses it to start a
//! long piece of work only after the screen has really been drawn.

use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::{Render, RenderApp, RenderSystems};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// How many frames have been drawn with every shader they needed ready.
#[derive(Resource, Clone, Default)]
pub struct DrawnFrames(Arc<AtomicU32>);

impl DrawnFrames {
    /// The count so far.
    pub fn count(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Adds [`DrawnFrames`] and the render system that counts them.
pub struct DrawnFramesPlugin;

impl Plugin for DrawnFramesPlugin {
    fn build(&self, app: &mut App) {
        let drawn = DrawnFrames::default();
        app.insert_resource(drawn.clone());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(drawn)
                .add_systems(Render, count_drawn.in_set(RenderSystems::Cleanup));
        }
    }
}

/// Runs after the frame has been drawn. A frame drawn while no shader was
/// still waiting held everything that was asked for.
fn count_drawn(cache: Res<PipelineCache>, drawn: Res<DrawnFrames>) {
    if cache.waiting_pipelines().next().is_none() {
        drawn.0.fetch_add(1, Ordering::Relaxed);
    }
}
