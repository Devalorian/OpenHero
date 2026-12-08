use std::collections::HashMap;
use std::sync::Arc;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use fmt_swtor::fxspec::Curve;
use play::{AbilityId, EntityId};
use swtor_world::fx::{CollisionResponse, OrientationAxis, ResolvedEmitter, ResolvedFx};

use super::*;

/// Marker for scene-graph node entities owned by an [`FxInstance`].
#[derive(Component)]
pub struct FxNode;

#[derive(Clone, Debug)]

pub(super) struct DeathBurst {
    pub(super) texture: Handle<Image>,
    pub(super) quad: Handle<Mesh>,
    pub(super) additive: bool,
    pub(super) lifespan: f32,
    pub(super) scale: [f32; 2],
    pub(super) color: [f32; 4],
}

/// An active billboard particle driven by `.prt` size and colour curves.
#[derive(Component)]
pub struct FxBillboard {
    pub(super) age: f32,
    pub(super) delay: f32,
    pub(super) lifespan: f32,
    pub(super) velocity: Vec3,
    pub(super) buoyancy_vel: f32,
    pub(super) buoyancy_curve: Curve<f32>,
    pub(super) drag_curve: Curve<f32>,
    pub(super) attractor_pos: Vec3,
    pub(super) attractor_strength: f32,
    pub(super) collide_with_attractor: bool,
    pub(super) chase_target: Option<Entity>,
    pub(super) death_burst: Option<DeathBurst>,
    pub(super) follow: Option<Entity>,
    pub(super) follow_offset: Vec3,
    pub(super) follow_disp: Vec3,
    pub(super) base_rot: Quat,
    pub(super) lie_flat: bool,
    pub(super) lock_rotation: bool,
    pub(super) link_to_camera: bool,
    pub(super) resize_each_update: bool,
    pub(super) scale_each_update: bool,
    pub(super) distance_scale_adj: f32,
    pub(super) scale_clamp_distance: f32,
    pub(super) alpha_test_ref: Option<Curve<f32>>,
    pub(super) alpha_threshold_range: f32,
    pub(super) alpha_ref_uses_emitter_lifespan: bool,
    pub(super) emitter_age: f32,
    pub(super) emitter_duration: f32,
    pub(super) wind_multiplier: f32,
    pub(super) orientation: OrientationAxis,
    pub(super) align_to_trajectory: bool,
    pub(super) rot_2d: f32,
    pub(super) delta_rot_2d: f32,
    pub(super) u_pivot: f32,
    pub(super) v_pivot: f32,
    pub(super) u_pivot_curve: Curve<f32>,
    pub(super) v_pivot_curve: Curve<f32>,
    pub(super) pivot_applied: Vec3,
    pub(super) size: Curve<f32>,
    pub(super) x_scale: Curve<f32>,
    pub(super) y_scale: Curve<f32>,
    pub(super) init_size: f32,
    pub(super) init_x_scale: f32,
    pub(super) init_y_scale: f32,
    pub(super) emitter_scale: [f32; 2],
    pub(super) color: Curve<[f32; 4]>,
    pub(super) animated_tint: Option<Curve<[f32; 4]>>,
    pub(super) tint: [f32; 3],
    pub(super) bloom_boost: f32,
    pub(super) motion: Option<Curve<[f32; 3]>>,
    pub(super) grid: [u32; 2],
    pub(super) texture_number: u32,
    pub(super) start_frame: f32,
    pub(super) frame_move_dir: i8,
    pub(super) anim_speed: f32,
    pub(super) additive: bool,
    pub(super) src_one: bool,
    pub(super) min_camera_dist: f32,
    pub(super) max_camera_dist: f32,
    pub(super) alpha_falloff: f32,
    pub(super) far_alpha_falloff: f32,
    pub(super) collision_response: CollisionResponse,
    pub(super) ground_y: f32,
    pub(super) material: BillboardMat,
}

/// An active 3D `.gr2` effect model or ground projector animation.
#[derive(Component)]
pub struct FxTimedMesh {
    pub(super) age: f32,
    pub(super) delay: f32,
    pub(super) duration: f32,
    pub(super) base_pos: Vec3,
    pub(super) base_scale: Vec3,
    pub(super) velocity: Vec3,
    pub(super) delta_rot_3d: Vec3,
    pub(super) delta_rot_local: bool,
    pub(super) buoyancy: f32,
    pub(super) drag: f32,
    pub(super) animated_position: Option<Curve<[f32; 3]>>,
    pub(super) animated_scale: Option<Curve<[f32; 3]>>,
    pub(super) animated_rotation: Option<Curve<f32>>,
    pub(super) animated_full_rotation_deg: Option<Curve<[f32; 3]>>,
    pub(super) base_rot: Quat,
    pub(super) fade_in: Option<Curve<f32>>,
    pub(super) fade_out: Option<Curve<f32>>,
    pub(super) color: Option<Curve<[f32; 4]>>,
    pub(super) tint: [f32; 4],
    pub(super) u_scroll: f32,
    pub(super) v_scroll: f32,
    pub(super) u_tile: f32,
    pub(super) v_tile: f32,
    pub(super) is_opaque: bool,
    pub(super) additive: bool,
    pub(super) material: Option<Handle<StandardMaterial>>,
    pub(super) decal_material: Option<Handle<ProjectorDecalMaterial>>,
    pub(super) batched_mesh: Option<Handle<Mesh>>,
}

/// An active temporary point light from `_fxLightList`.
#[derive(Component)]
pub struct FxPointLight {
    pub(super) age: f32,
    pub(super) delay: f32,
    pub(super) duration: f32,
    pub(super) base_intensity: f32,
    pub(super) fade_in: Option<Curve<f32>>,
    pub(super) fade_out: Option<Curve<f32>>,
}

/// One stateful control point in `NewLightningNode`.
#[derive(Debug, Clone, Copy)]
pub struct LightningCPoint {
    pub t: f32,
    pub u: f32,
    pub v: f32,
    pub rise_accum: f32,
    pub prev_pos: Option<Vec3>,
}

/// An active lightning arc strip between two live endpoints.
#[derive(Component)]
pub struct FxBeam {
    pub(super) caster_id: EntityId,
    pub(super) ability: AbilityId,
    pub(super) is_channel: bool,
    pub(super) age: f32,
    pub(super) duration: f32,
    pub(super) jolt_timer: f32,
    pub(super) seed: u32,
    pub(super) min_width: f32,
    pub(super) max_width: f32,
    pub(super) cpoints: Vec<LightningCPoint>,
    pub(super) uv_scroll_offset: f32,
    pub(super) width_shape: Option<Curve<f32>>,
    pub(super) tile_dist: f32,
    pub(super) envelope_min_radius: f32,
    pub(super) envelope_max_radius: f32,
    pub(super) envelope_length: f32,
    pub(super) envelope_shape: Option<Curve<f32>>,
    pub(super) cpoint_tension: f32,
    pub(super) tessellation_dist: f32,
    pub(super) cpoint_spacing: f32,
    pub(super) cpoint_recreate_time: f32,
    pub(super) cpoint_rise_per_sec: f32,
    pub(super) cpoint_rotate_deg_per_sec: f32,
    pub(super) cpoint_travel_dist_per_sec: f32,
    pub(super) cpoint_simulation_influence: Option<Curve<f32>>,
    pub(super) random_width_percent: f32,
    pub(super) eval_random_width_per_frame: bool,
    pub(super) eval_uv_scroll_per_frame: bool,
    pub(super) eval_cpoint_rotate_per_frame: bool,
    pub(super) start_delay: f32,
    pub(super) uv_offset: f32,
    pub(super) animate_texture: bool,
    pub(super) texture_anim_timer: f32,
    pub(super) tex_anim_accum: f32,
    pub(super) envelope_width_amt: f32,
    pub(super) envelope_height_amt: f32,
    pub(super) envelope_depth_amt: f32,
    pub(super) color: Option<Curve<[f32; 4]>>,
    pub(super) color_ramp_start: f32,
    pub(super) color_range: f32,
    pub(super) dynamic_color: Option<Curve<[f32; 4]>>,
    pub(super) reset_dynamic_color_on_regen: bool,
    pub(super) dyn_color_age: f32,
    pub(super) hdr_boost: f32,
    pub(super) additive: bool,
    pub(super) linked_light: Option<Entity>,
    pub(super) uv_scroll_rate: f32,
    pub(super) material: Handle<StandardMaterial>,
    pub(super) from_entity: Option<Entity>,
    pub(super) to_entity: Option<Entity>,
    pub(super) from_pos: Vec3,
    pub(super) to_pos: Vec3,
}

/// A continuous particle emitter driven by `.EmitFrequency`.
#[derive(Component)]
pub struct FxContinuousEmitter {
    pub(super) caster_id: EntityId,
    pub(super) caster_entity: Option<Entity>,
    pub(super) ability: AbilityId,
    pub(super) is_channel: bool,
    pub(super) age: f32,
    pub(super) duration: f32,
    pub(super) interval: f32,
    pub(super) accum: f32,
    pub(super) emitter: ResolvedEmitter,
    pub(super) follow: Option<Entity>,
    pub(super) chase_target: Option<Entity>,
    pub(super) link_children: bool,
    pub(super) tint: [f32; 3],
    pub(super) base_pos: Vec3,
    pub(super) last_origin: Option<Vec3>,
    pub(super) ground_y: f32,
    pub(super) body_rot: Quat,
    pub(super) local_offset_vec: Vec3,
    pub(super) texture: Handle<Image>,
    pub(super) death_tex: Option<Handle<Image>>,
    pub(super) gpu_mask_tex: Option<Handle<Image>>,
    pub(super) batched_style: Option<Arc<BatchedParticleStyle>>,
    pub(super) quad: Handle<Mesh>,
    pub(super) emitted_total: u32,
    pub(super) seq: u32,
}

/// Shared curves and rendering flags for a group of pooled billboard particles.
/// Stored in an [`Arc`] so continuous and burst emitters never clone curve
/// vectors per particle.
pub(super) struct BatchedParticleStyle {
    pub(super) size: Curve<f32>,
    pub(super) x_scale: Curve<f32>,
    pub(super) y_scale: Curve<f32>,
    pub(super) emitter_scale: [f32; 2],
    pub(super) color: Curve<[f32; 4]>,
    pub(super) animated_tint: Option<Curve<[f32; 4]>>,
    pub(super) tint: [f32; 3],
    pub(super) bloom_boost: f32,
    pub(super) motion: Option<Curve<[f32; 3]>>,
    pub(super) alpha_test_ref: Option<Curve<f32>>,
    pub(super) alpha_threshold_range: f32,
    pub(super) alpha_ref_uses_emitter_lifespan: bool,
    pub(super) grid: [u32; 2],
    pub(super) texture_number: u32,
    pub(super) frame_move_dir: i8,
    pub(super) anim_speed: f32,
    pub(super) additive: bool,
    pub(super) src_one: bool,
    pub(super) min_camera_dist: f32,
    pub(super) max_camera_dist: f32,
    pub(super) alpha_falloff: f32,
    pub(super) far_alpha_falloff: f32,
    pub(super) buoyancy_curve: Curve<f32>,
    pub(super) drag_curve: Curve<f32>,
    pub(super) sort: bool,
    pub(super) min_emit_alpha: f32,
    pub(super) max_emit_alpha: f32,
    pub(super) color_influence: f32,
    pub(super) attractor_strength: f32,
    pub(super) collide_with_attractor: bool,
    pub(super) wind_multiplier: f32,
    pub(super) lie_flat: bool,
    pub(super) lock_rotation: bool,
    pub(super) link_to_camera: bool,
    pub(super) resize_each_update: bool,
    pub(super) scale_each_update: bool,
    pub(super) distance_scale_adj: f32,
    pub(super) scale_clamp_distance: f32,
    pub(super) orientation: OrientationAxis,
    pub(super) align_to_trajectory: bool,
    pub(super) u_pivot: f32,
    pub(super) v_pivot: f32,
    pub(super) u_pivot_curve: Curve<f32>,
    pub(super) v_pivot_curve: Curve<f32>,
    pub(super) collision_response: CollisionResponse,
    pub(super) death_burst: Option<DeathBurst>,
}

impl BatchedParticleStyle {
    pub(super) fn from_emitter(
        e: &ResolvedEmitter,
        tint: [f32; 3],
        body_scale: Vec3,
        death_burst: Option<DeathBurst>,
    ) -> Self {
        Self {
            size: e.size.clone(),
            x_scale: e.x_scale.clone(),
            y_scale: e.y_scale.clone(),
            emitter_scale: [e.scale[0] * body_scale.x, e.scale[1] * body_scale.y],
            color: e.color.clone(),
            animated_tint: e.animated_tint.clone(),
            tint,
            bloom_boost: e.bloom_boost,
            motion: e.motion.clone(),
            alpha_test_ref: e.alpha_test_ref.clone(),
            alpha_threshold_range: e.alpha_threshold_range,
            alpha_ref_uses_emitter_lifespan: e.alpha_ref_uses_emitter_lifespan,
            grid: e.grid,
            texture_number: e.texture_number,
            frame_move_dir: e.frame_move_dir,
            anim_speed: e.anim_speed,
            additive: e.additive,
            src_one: e.src_one,
            min_camera_dist: e.min_camera_dist,
            max_camera_dist: e.max_camera_dist,
            alpha_falloff: e.alpha_falloff,
            far_alpha_falloff: e.far_alpha_falloff,
            buoyancy_curve: e.buoyancy_curve.clone(),
            drag_curve: e.drag_curve.clone(),
            sort: e.sort || e.slow_z_sort || e.is_sortable,
            min_emit_alpha: e.min_emit_alpha,
            max_emit_alpha: e.max_emit_alpha,
            color_influence: e.color_influence,
            attractor_strength: e.attractor_strength,
            collide_with_attractor: e.collide_with_attractor,
            wind_multiplier: e.wind_multiplier,
            lie_flat: e.lie_flat,
            lock_rotation: e.lock_rotation,
            link_to_camera: e.link_to_camera,
            resize_each_update: e.resize_each_update,
            scale_each_update: e.scale_each_update,
            distance_scale_adj: e.distance_scale_adj,
            scale_clamp_distance: e.scale_clamp_distance,
            orientation: e.orientation,
            align_to_trajectory: e.align_to_trajectory,
            u_pivot: e.u_pivot_offset,
            v_pivot: e.v_pivot_offset,
            u_pivot_curve: e.u_pivot_curve.clone(),
            v_pivot_curve: e.v_pivot_curve.clone(),
            collision_response: e.collision_response,
            death_burst,
        }
    }
}

pub(super) struct BatchedParticle {
    pub(super) style: Arc<BatchedParticleStyle>,
    pub(super) pos: Vec3,
    pub(super) rot: Quat,
    pub(super) scale: Vec2,
    pub(super) age: f32,
    pub(super) lifespan: f32,
    pub(super) emitter_age: f32,
    pub(super) emitter_duration: f32,
    pub(super) velocity: Vec3,
    pub(super) buoyancy_vel: f32,
    pub(super) init_size: f32,
    pub(super) init_x_scale: f32,
    pub(super) init_y_scale: f32,
    pub(super) attractor_pos: Vec3,
    pub(super) chase_target: Option<Entity>,
    pub(super) follow: Option<Entity>,
    pub(super) follow_offset: Vec3,
    pub(super) follow_disp: Vec3,
    pub(super) base_rot: Quat,
    pub(super) rot_2d: f32,
    pub(super) delta_rot_2d: f32,
    pub(super) pivot_applied: Vec3,
    pub(super) start_frame: f32,
    pub(super) ground_y: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ParticleBatchKey {
    pub(super) texture: AssetId<Image>,
    pub(super) blend_mode: u8,
    pub(super) cull_back: bool,
    pub(super) fog_enabled: bool,
    pub(super) depth_bias_bits: u32,
    pub(super) soft_depth_bits: u32,
    pub(super) soft_sharpness_bits: u32,
    pub(super) bloom_gain_bits: u32,
    pub(super) hue_hash: u64,
    pub(super) lit_bits: u32,
}

pub(super) struct ParticleBatch {
    pub(super) entity: Entity,
    pub(super) mesh: Handle<Mesh>,
    pub(super) _texture: Handle<Image>,
    pub(super) was_visible: bool,
    pub(super) last_vert_count: usize,
    pub(super) particles: Vec<BatchedParticle>,
}

/// Pooled dynamic billboard batcher that collapses unlit combat particles
/// sharing the same texture and blend state into one draw call per batch.
#[derive(Resource, Default)]
pub struct FxParticleBatches {
    pub(super) batches: HashMap<ParticleBatchKey, ParticleBatch>,
}

impl FxParticleBatches {
    pub fn active_count(&self) -> usize {
        self.batches.values().map(|b| b.particles.len()).sum()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push(
        &mut self,
        texture: &Handle<Image>,
        alpha_mode: AlphaMode,
        blend_mode: u8,
        cull_back: bool,
        fog_enabled: bool,
        depth_bias: f32,
        soft_depth: f32,
        soft_sharpness: f32,
        bloom_gain: f32,
        hue_stops: Option<(Vec4, Vec4, Vec4, Vec4)>,
        lit_intensity: f32,
        particle: BatchedParticle,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        soft_materials: &mut Assets<SoftParticleMaterial>,
    ) {
        let hue_hash = hue_stops.map_or(0u64, |(h0, h1, h2, h3)| {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for f in [
                h0.x, h0.y, h0.z, h0.w, h1.x, h1.y, h1.z, h1.w, h2.x, h2.y, h2.z, h2.w, h3.x, h3.y,
                h3.z, h3.w,
            ] {
                h ^= f.to_bits() as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h
        });
        let key = ParticleBatchKey {
            texture: texture.id(),
            blend_mode,
            cull_back,
            fog_enabled,
            depth_bias_bits: depth_bias.to_bits(),
            soft_depth_bits: soft_depth.to_bits(),
            soft_sharpness_bits: soft_sharpness.to_bits(),
            bloom_gain_bits: bloom_gain.to_bits(),
            hue_hash,
            lit_bits: lit_intensity.to_bits(),
        };
        let (use_hue_ramp, hue0, hue1, hue2, hue3) = match hue_stops {
            Some((h0, h1, h2, h3)) => (1u32, h0, h1, h2, h3),
            None => (
                0u32,
                Vec4::new(0.0, 0.0, 0.0, 0.0),
                Vec4::new(0.5, 0.5, 0.5, 0.5),
                Vec4::new(1.0, 1.0, 1.0, 1.0),
                Vec4::ZERO,
            ),
        };
        let is_additive = u32::from(blend_mode == 1);
        let batch = self.batches.entry(key).or_insert_with(|| {
            let mut mesh = Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::MAIN_WORLD
                    | bevy::asset::RenderAssetUsages::RENDER_WORLD,
            );
            // Seed with one degenerate triangle so Bevy's MeshAllocator never sees a 0-byte slab.
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; 3]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32; 4]; 3]);
            mesh.insert_indices(bevy::mesh::Indices::U32(vec![0, 0, 0]));
            let mesh_handle = meshes.add(mesh);
            let mat_handle = soft_materials.add(SoftParticleMaterial {
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    base_color_texture: Some(texture.clone()),
                    emissive: LinearRgba::BLACK,
                    unlit: true,
                    fog_enabled,
                    alpha_mode,
                    depth_bias,
                    cull_mode: if cull_back {
                        Some(bevy::render::render_resource::Face::Back)
                    } else {
                        None
                    },
                    ..default()
                },
                extension: SoftParticleExt {
                    max_depth: soft_depth,
                    is_additive,
                    sharpness: soft_sharpness,
                    blur_factor: 0.0,
                    normal_curvature: 0.0,
                    reflect_strength: 0.0,
                    has_mask: 0,
                    tex2_atlassed: 0,
                    mask_uv_scale: Vec2::ONE,
                    mask_uv_offset: Vec2::ZERO,
                    hue0,
                    hue1,
                    hue2,
                    hue3,
                    use_hue_ramp,
                    bloom_gain,
                    erode_threshold: 0.0,
                    lit_intensity,
                    mask_texture: None,
                },
            });
            let entity = commands
                .spawn((
                    Mesh3d(mesh_handle.clone()),
                    MeshMaterial3d(mat_handle),
                    Transform::IDENTITY,
                    Visibility::Visible,
                    NotShadowCaster,
                    bevy::camera::visibility::NoFrustumCulling,
                ))
                .id();
            ParticleBatch {
                entity,
                mesh: mesh_handle,
                _texture: texture.clone(),
                was_visible: true,
                last_vert_count: 3,
                particles: Vec::with_capacity(32),
            }
        });
        batch.particles.push(particle);
    }
}

/// A periodic nested `.fxspec` spawner (e.g. Force Storm sky-to-ground lightning
/// strikes or Mortar Volley shells distributed across an AoE radius).
#[derive(Component)]
pub struct FxSubSpawner {
    pub(super) caster_id: EntityId,
    pub(super) target: Option<EntityId>,
    pub(super) ability: AbilityId,
    pub(super) is_channel: bool,
    pub(super) age: f32,
    pub(super) duration: f32,
    pub(super) interval: f32,
    pub(super) accum: f32,
    pub(super) center: Vec3,
    pub(super) radius: [f32; 3],
    pub(super) sub_fx: Arc<ResolvedFx>,
    pub(super) seq: u32,
}

/// An active ribbon trail following a weapon blade over an attack swing.
#[derive(Component)]
pub struct FxTrail {
    pub(super) age: f32,
    pub(super) max_duration: f32,
    pub(super) min_duration: f32,
    pub(super) decay: f32,
    pub(super) add_rate: f32,
    pub(super) add_accum: f32,
    pub(super) width: f32,
    pub(super) secondary_width: f32,
    pub(super) vertex1: Option<[f32; 3]>,
    pub(super) vertex2: Option<[f32; 3]>,
    pub(super) secondary_vertex1: Option<[f32; 3]>,
    pub(super) secondary_vertex2: Option<[f32; 3]>,
    pub(super) caster: Entity,
    pub(super) follow: Entity,
    pub(super) is_blade: bool,
    pub(super) head_color: [f32; 4],
    pub(super) tail_color: [f32; 4],
    pub(super) texture: Option<Handle<Image>>,
    pub(super) samples: Vec<(Vec3, Vec3, f32)>,
    pub(super) secondary_samples: Vec<(Vec3, Vec3, f32)>,
}

pub(super) fn spawn_death_burst_at(
    db: &DeathBurst,
    pos: Vec3,
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
) {
    let c = db.color;
    let mat = materials.add(StandardMaterial {
        base_color: Color::srgba(c[0], c[1], c[2], c[3]),
        base_color_texture: Some(db.texture.clone()),
        unlit: true,
        alpha_mode: if db.additive {
            AlphaMode::Add
        } else {
            AlphaMode::Blend
        },
        cull_mode: None,
        ..default()
    });
    let w = (db.scale[0] * 10.0).clamp(0.04, 2.0);
    let h = (db.scale[1] * 10.0).clamp(0.04, 2.0);
    commands.spawn((
        Mesh3d(db.quad.clone()),
        MeshMaterial3d(mat.clone()),
        Transform::from_translation(pos).with_scale(Vec3::new(w, h, 1.0)),
        Visibility::Visible,
        NotShadowCaster,
        FxBillboard {
            age: 0.0,
            delay: 0.0,
            lifespan: db.lifespan,
            velocity: Vec3::ZERO,
            buoyancy_vel: 0.0,
            buoyancy_curve: Curve::constant(1.0),
            drag_curve: Curve::constant(0.0),
            attractor_pos: Vec3::ZERO,
            attractor_strength: 0.0,
            collide_with_attractor: false,
            chase_target: None,
            death_burst: None,
            follow: None,
            follow_offset: Vec3::ZERO,
            follow_disp: Vec3::ZERO,
            base_rot: Quat::IDENTITY,
            lie_flat: false,
            lock_rotation: false,
            link_to_camera: false,
            resize_each_update: true,
            scale_each_update: true,
            distance_scale_adj: 1.0,
            scale_clamp_distance: 0.0,
            alpha_test_ref: None,
            alpha_threshold_range: 0.1,
            alpha_ref_uses_emitter_lifespan: false,
            emitter_age: 0.0,
            emitter_duration: 1.0,
            wind_multiplier: 0.0,
            orientation: OrientationAxis::None,
            align_to_trajectory: false,
            rot_2d: 0.0,
            delta_rot_2d: 0.0,
            u_pivot: 0.0,
            v_pivot: 0.0,
            u_pivot_curve: Curve::constant(0.0),
            v_pivot_curve: Curve::constant(0.0),
            pivot_applied: Vec3::ZERO,
            size: Curve {
                keys: vec![
                    fmt_swtor::fxspec::Keyframe {
                        t: 0.0,
                        value: 0.5,
                        interp: fmt_swtor::fxspec::Interp::Linear,
                    },
                    fmt_swtor::fxspec::Keyframe {
                        t: 1.0,
                        value: 1.2,
                        interp: fmt_swtor::fxspec::Interp::Linear,
                    },
                ],
                loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
                cycle_duration: None,
            },
            x_scale: Curve::constant(db.scale[0]),
            y_scale: Curve::constant(db.scale[1]),
            init_size: 0.5,
            init_x_scale: db.scale[0],
            init_y_scale: db.scale[1],
            emitter_scale: [1.0, 1.0],
            color: Curve {
                keys: vec![
                    fmt_swtor::fxspec::Keyframe {
                        t: 0.0,
                        value: c,
                        interp: fmt_swtor::fxspec::Interp::Linear,
                    },
                    fmt_swtor::fxspec::Keyframe {
                        t: 1.0,
                        value: [c[0], c[1], c[2], 0.0],
                        interp: fmt_swtor::fxspec::Interp::Linear,
                    },
                ],
                loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
                cycle_duration: None,
            },
            animated_tint: None,
            grid: [1, 1],
            texture_number: 0,
            tint: [1.0, 1.0, 1.0],
            bloom_boost: 1.0,
            motion: None,
            start_frame: 0.0,
            frame_move_dir: 0,
            anim_speed: 0.0,
            additive: db.additive,
            src_one: false,
            min_camera_dist: 0.0,
            max_camera_dist: 0.0,
            alpha_falloff: 0.0,
            far_alpha_falloff: 0.0,
            collision_response: CollisionResponse::None,
            ground_y: pos.y - 1.0,
            material: BillboardMat::Standard(mat),
        },
    ));
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn step_particle_batches(
    batches: &mut FxParticleBatches,
    dt: f32,
    area_wind: Vec3,
    cam_pos: Option<Vec3>,
    cam_view_proj: Option<Mat4>,
    places: &Query<
        &GlobalTransform,
        (Without<FxBillboard>, Without<FxTimedMesh>, Without<FxTrail>),
    >,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    for batch in batches.batches.values_mut() {
        let mut idx = 0;
        while idx < batch.particles.len() {
            let p = &mut batch.particles[idx];
            p.age += dt;
            let t = p.age / p.lifespan.max(0.01);
            if t >= 1.0 {
                if let Some(db) = &p.style.death_burst {
                    spawn_death_burst_at(db, p.pos, commands, materials);
                }
                batch.particles.swap_remove(idx);
                continue;
            }
            p.emitter_age += dt;
            let elapsed = p.age;
            let s = &p.style;
            if let Some(chase) = p.chase_target
                && let Ok(cxf) = places.get(chase)
            {
                let to_chase = (cxf.translation() - p.pos).normalize_or_zero();
                let spd = p.velocity.length().max(6.0);
                p.velocity = p.velocity.lerp(to_chase * spd, (dt * 8.0).clamp(0.0, 1.0));
            }
            let motion_vel = s
                .motion
                .as_ref()
                .map(|m| p.base_rot * (Vec3::from_array(m.sample_at(elapsed, p.lifespan)) * 10.0))
                .unwrap_or(Vec3::ZERO);
            let wind_vel = if s.wind_multiplier.abs() > 1e-3 {
                area_wind * s.wind_multiplier
            } else {
                Vec3::ZERO
            };
            let mut vel_tmp = p.velocity;
            let mut buoy_tmp = p.buoyancy_vel;
            let step_res = crate::fx_eval::step_particle_motion(
                p.pos - p.pivot_applied,
                &mut vel_tmp,
                &mut buoy_tmp,
                elapsed,
                p.lifespan,
                dt,
                &s.drag_curve,
                &s.buoyancy_curve,
                motion_vel,
                wind_vel,
                p.attractor_pos,
                s.attractor_strength,
                s.collide_with_attractor,
            );
            p.velocity = vel_tmp;
            p.buoyancy_vel = buoy_tmp;
            if step_res.arrived_at_attractor {
                if let Some(db) = &p.style.death_burst {
                    spawn_death_burst_at(db, p.pos, commands, materials);
                }
                batch.particles.swap_remove(idx);
                continue;
            }
            if s.link_to_camera
                && let Some(cam) = cam_pos
            {
                p.pos = cam + p.follow_offset;
                p.pivot_applied = Vec3::ZERO;
            } else if let Some(target) = p.follow
                && let Ok(xf) = places.get(target)
            {
                p.follow_disp += step_res.delta_pos;
                p.pos = xf.translation() + p.follow_offset + p.follow_disp;
                p.pivot_applied = Vec3::ZERO;
            } else {
                p.pos -= p.pivot_applied;
                p.pos += step_res.delta_pos;
                if s.collision_response != CollisionResponse::None && p.pos.y < p.ground_y {
                    let hit = Vec3::new(p.pos.x, p.ground_y, p.pos.z);
                    let col = crate::fx_eval::step_particle_collision(
                        s.collision_response,
                        &mut p.pos,
                        &mut p.velocity,
                        &mut p.buoyancy_vel,
                        hit,
                        Vec3::Y,
                    );
                    if (col.emit_death || col.emit_collision)
                        && let Some(db) = &p.style.death_burst
                    {
                        spawn_death_burst_at(db, p.pos, commands, materials);
                    }
                    if col.kill {
                        batch.particles.swap_remove(idx);
                        continue;
                    }
                }
            }
            p.rot = crate::fx_eval::eval_billboard_rotation(
                p.pos,
                p.velocity + motion_vel,
                p.base_rot,
                p.rot_2d + p.delta_rot_2d * elapsed,
                s.lock_rotation,
                s.lie_flat,
                s.orientation,
                s.align_to_trajectory,
                cam_pos,
                cam_view_proj,
            );
            if s.resize_each_update || s.scale_each_update {
                p.scale = crate::fx_eval::eval_billboard_scale(
                    elapsed,
                    p.lifespan,
                    s.resize_each_update,
                    s.scale_each_update,
                    p.init_size,
                    p.init_x_scale,
                    p.init_y_scale,
                    &s.size,
                    &s.x_scale,
                    &s.y_scale,
                    s.emitter_scale,
                    s.distance_scale_adj,
                    s.scale_clamp_distance,
                    s.min_camera_dist,
                    s.max_camera_dist,
                    cam_pos.map(|c| (c - p.pos).length()),
                );
            }
            let u_piv = if s.u_pivot_curve.keys.len() > 1 {
                s.u_pivot_curve
                    .sample_at(elapsed, p.lifespan)
                    .clamp(-1.0, 1.0)
            } else {
                s.u_pivot
            };
            let v_piv = if s.v_pivot_curve.keys.len() > 1 {
                s.v_pivot_curve
                    .sample_at(elapsed, p.lifespan)
                    .clamp(-1.0, 1.0)
            } else {
                s.v_pivot
            };
            if u_piv.abs() > 1e-4 || v_piv.abs() > 1e-4 {
                let shift =
                    p.rot * Vec3::new(-u_piv * 0.5 * p.scale.x, -v_piv * 0.5 * p.scale.y, 0.0);
                p.pos += shift;
                p.pivot_applied = shift;
            } else {
                p.pivot_applied = Vec3::ZERO;
            }
            idx += 1;
        }

        if batch.particles.is_empty() {
            if batch.was_visible {
                batch.was_visible = false;
                // Hide without clearing vertex buffers to 0 bytes so Bevy's MeshAllocator
                // never frees and reallocates an active slab entry mid-frame.
                commands.entity(batch.entity).try_insert(Visibility::Hidden);
            }
            continue;
        }

        if !batch.was_visible {
            batch.was_visible = true;
            commands
                .entity(batch.entity)
                .try_insert(Visibility::Visible);
        }

        // Back-to-front depth sort for alpha-blended sorted batches.
        if let Some(cam) = cam_pos
            && batch.particles.len() > 1
            && !batch.particles[0].style.additive
            && batch.particles[0].style.sort
        {
            batch.particles.sort_unstable_by(|a, b| {
                let da = (cam - a.pos).length_squared();
                let db = (cam - b.pos).length_squared();
                db.total_cmp(&da)
            });
        }

        let n = batch.particles.len();
        let vert_count = n * 4;
        let idx_count = n * 6;
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
        let mut normals: Vec<[f32; 3]> = Vec::with_capacity(vert_count);
        let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(vert_count);
        let mut colors: Vec<[f32; 4]> = Vec::with_capacity(vert_count);
        let mut indices: Vec<u32> = Vec::with_capacity(idx_count);

        for (pi, p) in batch.particles.iter().enumerate() {
            let s = &p.style;
            let elapsed = p.age;
            let t = elapsed / p.lifespan.max(0.01);
            let base_c = s.color.sample_at(elapsed, p.lifespan);
            let at_c = s
                .animated_tint
                .as_ref()
                .map(|ac| ac.sample_at(elapsed, p.lifespan))
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let ci = s.color_influence.clamp(0.0, 1.0);
            let mut c = [
                (1.0 - ci) + base_c[0] * at_c[0] * ci,
                (1.0 - ci) + base_c[1] * at_c[1] * ci,
                (1.0 - ci) + base_c[2] * at_c[2] * ci,
                (base_c[3] * at_c[3]).clamp(s.min_emit_alpha, s.max_emit_alpha),
            ];
            if let Some(atr) = &s.alpha_test_ref {
                let (t_age, t_dur) = if s.alpha_ref_uses_emitter_lifespan {
                    (p.emitter_age, p.emitter_duration)
                } else {
                    (elapsed, p.lifespan)
                };
                let threshold = atr.sample_at(t_age, t_dur).clamp(0.0, 1.0);
                let range = s.alpha_threshold_range.max(0.01);
                c[3] = ((c[3] - threshold) / range).clamp(0.0, 1.0);
            }
            let soft_fade = crate::fx_eval::eval_distance_alpha_falloff(
                p.pos,
                p.base_rot,
                s.orientation,
                cam_pos,
                s.min_camera_dist,
                s.max_camera_dist,
                s.alpha_falloff,
                s.far_alpha_falloff,
            );
            let r = c[0] * s.tint[0] * s.bloom_boost;
            let g = c[1] * s.tint[1] * s.bloom_boost;
            let bl = c[2] * s.tint[2] * s.bloom_boost;
            let srgba = if s.additive {
                let life_fade = (c[3] * soft_fade).clamp(0.0, 1.0);
                Color::srgba(r * life_fade, g * life_fade, bl * life_fade, 1.0)
            } else if s.src_one {
                let a = (c[3] * soft_fade).clamp(0.0, 1.0);
                Color::srgba(r * a, g * a, bl * a, a)
            } else {
                Color::srgba(r, g, bl, (c[3] * soft_fade).clamp(0.0, 1.0))
            };
            let lin = srgba.to_linear().to_f32_array();

            let uv_xf = flipbook_uv(
                s.grid,
                s.texture_number,
                p.start_frame,
                s.frame_move_dir,
                s.anim_speed,
                elapsed,
                t,
            );
            let uv0 = uv_xf.transform_point2(Vec2::new(0.0, 1.0)).to_array();
            let uv1 = uv_xf.transform_point2(Vec2::new(1.0, 1.0)).to_array();
            let uv2 = uv_xf.transform_point2(Vec2::new(1.0, 0.0)).to_array();
            let uv3 = uv_xf.transform_point2(Vec2::new(0.0, 0.0)).to_array();

            let right = p.rot * Vec3::X * (p.scale.x * 0.5);
            let up = p.rot * Vec3::Y * (p.scale.y * 0.5);
            let norm = (p.rot * Vec3::Z).to_array();

            let p0 = (p.pos - right - up).to_array();
            let p1 = (p.pos + right - up).to_array();
            let p2 = (p.pos + right + up).to_array();
            let p3 = (p.pos - right + up).to_array();

            positions.extend_from_slice(&[p0, p1, p2, p3]);
            normals.extend_from_slice(&[norm, norm, norm, norm]);
            uvs.extend_from_slice(&[uv0, uv1, uv2, uv3]);
            colors.extend_from_slice(&[lin, lin, lin, lin]);

            let base_v = (pi * 4) as u32;
            indices.extend_from_slice(&[
                base_v,
                base_v + 1,
                base_v + 2,
                base_v,
                base_v + 2,
                base_v + 3,
            ]);
        }

        if vert_count != batch.last_vert_count {
            let mut new_mesh = Mesh::new(
                bevy::mesh::PrimitiveTopology::TriangleList,
                bevy::asset::RenderAssetUsages::MAIN_WORLD
                    | bevy::asset::RenderAssetUsages::RENDER_WORLD,
            );
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            new_mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            new_mesh.insert_indices(bevy::mesh::Indices::U32(indices));
            batch.mesh = meshes.add(new_mesh);
            batch.last_vert_count = vert_count;
            commands
                .entity(batch.entity)
                .try_insert(Mesh3d(batch.mesh.clone()));
        } else if let Some(mut mesh) = meshes.get_mut(&batch.mesh) {
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            mesh.insert_indices(bevy::mesh::Indices::U32(indices));
        }
    }
}
