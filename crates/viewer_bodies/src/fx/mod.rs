//! Combat FX runtime: executes resolved `_FxSpec` node graphs (`.fxspec` + `.prt`).
//!
//! Each cast spawns an [`FxInstance`] running the node-graph event state machine
//! (groups, dummies, particle emitters, models, ground and character projectors,
//! point/spot lights, lightning beams, trails, and 3D-attenuated sound events).

mod appearance;
mod attach;
mod graph;
mod lightning;
mod materials;
mod particles;
mod projectors_lights;
mod registry;
mod script;
mod spawn_nodes;
mod step;

pub use attach::NAMEPLATE_HEIGHT;
pub use graph::{
    FxId, FxInstance, FxStopNow, actor_fx_id, mirror_body_ids, spawn_actor_fx, spawn_actor_fx_at,
    spawn_fx, spawn_world_fx, step_fx_instances, stop_world_fx,
};
pub use appearance::{
    FxAppearances, caster_action_finished, caster_action_playing, caster_action_started,
    end_appearances,
};
pub use lightning::sync_stealth_and_interact_vfx;
pub use materials::{
    FxDecalOverlay, FxDecalShell, FxProjectorLayer1Scroll, FxTextureCache,
    IgnoreExternalProjectors, ProjectorDecalExt, ProjectorDecalMaterial, ProjectorDecalUniform,
    ProjectorSurfaceMask, SoftParticleExt, SoftParticleMaterial, SoftParticleUniform,
    bloom_hdr_weight, pack_bloom_material_params, step_decal_shells,
};
pub use particles::{
    FxBeam, FxBillboard, FxContinuousEmitter, FxNode, FxParticleBatches, FxPointLight,
    FxSubSpawner, FxTimedMesh, FxTrail,
};
pub use registry::{
    ActiveShake, AttenuatedSoundEvent, FxAreaWind, FxCameraShake, FxCue, FxCues, FxSoundQueue,
    FxStops, apply_camera_shake, push_body_notes, set_ability_buff_duration, set_ability_cast,
    set_ability_channel, set_ability_fx, set_ability_scripts,
};
pub use script::{FxScripts, step_scripts};
pub use step::step_fx;

/// The camera the scene is drawn for: the one marked [`viewer::MainCamera`]
/// when there is one (portraits and previews film with 3D cameras of their
/// own, and the first of them is not the player's view), else the first.
pub(crate) fn view_camera<T>(cameras: impl IntoIterator<Item = (T, bool)>) -> Option<T> {
    let mut first = None;
    for (camera, main) in cameras {
        if main {
            return Some(camera);
        }
        first.get_or_insert(camera);
    }
    first
}

// Internal cross-submodule re-exports (not part of the public crate API).
use attach::*;
use graph::{ActiveMover, ActiveTransformer, FxEvent, spawn_cue_effect, spawn_sub_fx_instance};
use lightning::{spawn_lightning_node, step_lightning_node};
use materials::{
    BillboardMat, curve_to_four_hue_stops, curve_to_three_hue_stops, flipbook_uv,
    particle_alpha_mode,
};
use particles::{
    BatchedParticle, BatchedParticleStyle, DeathBurst, LightningCPoint, spawn_death_burst_at,
    step_particle_batches,
};
use projectors_lights::{spawn_light_node, spawn_projector_node};
use registry::{
    CAST_COUNTER, ability_buff, ability_cast, ability_channel, ability_fx, ability_scripts,
    take_body_notes,
};
use spawn_nodes::{spawn_dummy_node, spawn_emitter_node, spawn_model_node, spawn_sub_fx_spawner};

#[cfg(test)]
mod view_camera_tests {
    use super::view_camera;

    #[test]
    fn the_players_camera_wins_over_portrait_cameras() {
        assert_eq!(
            view_camera([("portrait", false), ("main", true), ("other", false)]),
            Some("main")
        );
        // An app with no camera marked as the player's still has one.
        assert_eq!(
            view_camera([("only", false), ("second", false)]),
            Some("only")
        );
        assert_eq!(view_camera(Vec::<(&str, bool)>::new()), None);
    }
}
