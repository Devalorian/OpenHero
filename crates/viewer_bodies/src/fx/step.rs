use std::sync::Arc;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use fmt_swtor::fxspec::Curve;
use swtor_world::fx::{CollisionResponse, OrientationAxis};

use super::*;

/// Advances active billboards, timed meshes, point lights, beams, and trails.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn step_fx(
    mut commands: Commands,
    time: Res<Time>,
    cameras: Query<(&GlobalTransform, Option<&Camera>), With<Camera3d>>,
    places: Query<&GlobalTransform, (Without<FxBillboard>, Without<FxTimedMesh>, Without<FxTrail>)>,
    driven: Query<&crate::driven::Driven>,
    (mut particle_batches, mut trail_batches, mut lightning_batches, mut model_batches, accum_trails, mut meshes): (
        ResMut<FxParticleBatches>,
        ResMut<crate::fx_batches::FxTrailBatches>,
        ResMut<crate::fx_batches::FxLightningBatches>,
        ResMut<crate::fx_batches::FxModelBatches>,
        Res<crate::fx_batches::FxAccumTrailState>,
        ResMut<Assets<Mesh>>,
    ),
    (mut materials, mut soft_materials, mut decal_materials): (
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<SoftParticleMaterial>>,
        ResMut<Assets<ProjectorDecalMaterial>>,
    ),
    mut billboards: Query<(Entity, &mut FxBillboard, &mut Transform, &mut Visibility)>,
    mut timed_meshes: Query<
        (Entity, &mut FxTimedMesh, &mut Transform, &mut Visibility),
        Without<FxBillboard>,
    >,
    mut lights: Query<(Entity, &mut FxPointLight, Option<&mut PointLight>, Option<&mut SpotLight>)>,
    mut beams: Query<(Entity, &mut FxBeam)>,
    mut cont_emitters: Query<(Entity, &mut FxContinuousEmitter)>,
    mut sub_spawners: Query<(Entity, &mut FxSubSpawner)>,
    mut trails: Query<(Entity, &mut FxTrail, Option<&Mesh3d>)>,
) {
    let dt = time.delta_secs();
    let (cam_pos, cam_view_proj) = cameras
        .iter()
        .next()
        .map(|(xf, cam)| {
            let vp = cam.map(|c| c.clip_from_view() * xf.affine().inverse());
            (Some(xf.translation()), vp)
        })
        .unwrap_or((None, None));
    trail_batches.begin_frame();
    lightning_batches.begin_frame();
    model_batches.begin_frame();

    for (entity, mut b, mut tf, mut vis) in &mut billboards {
        b.age += dt;
        if b.age < b.delay {
            continue;
        }
        *vis = Visibility::Visible;
        let t = (b.age - b.delay) / b.lifespan.max(0.01);
        if t >= 1.0 {
            if let Some(db) = b.death_burst.take() {
                let c = db.color;
                let mat = materials.add(StandardMaterial {
                    base_color: Color::srgba(c[0], c[1], c[2], c[3]),
                    base_color_texture: Some(db.texture),
                    emissive: LinearRgba::BLACK,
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
                    Mesh3d(db.quad),
                    MeshMaterial3d(mat.clone()),
                    Transform::from_translation(tf.translation).with_scale(Vec3::new(w, h, 1.0)),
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
                        trajectory_curve: None,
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
                        distance_scale_adj: 0.0,
                        scale_clamp_distance: 0.0,
                        alpha_test_ref: None,
                        alpha_threshold_range: 0.1,
                        alpha_ref_uses_emitter_lifespan: false,
                        emitter_age: 0.0,
                        emitter_duration: 1.0,
                        wind_multiplier: 0.0,
                        orientation: OrientationAxis::Xyz,
                        align_to_trajectory: false,
                        rot_2d: 0.0,
                        delta_rot_2d: 0.0,
                        u_pivot: 0.0,
                        v_pivot: 0.0,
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
                        frame_move_dir: 1,
                        anim_speed: 0.0,
                        additive: db.additive,
                        src_one: false,
                        min_camera_dist: 0.0,
                        max_camera_dist: 0.0,
                        alpha_falloff: 0.0,
                        far_alpha_falloff: 0.0,
                        collision_response: CollisionResponse::None,
                        ground_y: tf.translation.y - 1.0,
                        material: BillboardMat::Standard(mat),
                    },
                ));
            }
            commands.entity(entity).try_despawn();
            continue;
        }
        b.emitter_age += dt;
        let elapsed = b.age - b.delay;
        if let Some(chase) = b.chase_target
            && let Ok(cxf) = places.get(chase)
        {
            let to_chase = (cxf.translation() - tf.translation).normalize_or_zero();
            let spd = b.velocity.length().max(6.0);
            b.velocity = b.velocity.lerp(to_chase * spd, (dt * 8.0).clamp(0.0, 1.0));
        }
        let traj_vel = b.base_rot
            * (b.trajectory_curve
                .as_ref()
                .map(|tc| Vec3::from_array(tc.sample_at(elapsed, b.lifespan)) * 10.0)
                .unwrap_or(Vec3::ZERO)
                + b.motion
                    .as_ref()
                    .map(|m| Vec3::from_array(m.sample_at(elapsed, b.lifespan)) * 10.0)
                    .unwrap_or(Vec3::ZERO));
        let wind_vel = if b.wind_multiplier.abs() > 1e-3 {
            Vec3::new(0.45, 0.0, 0.25) * b.wind_multiplier
        } else {
            Vec3::ZERO
        };
        let mut vel_tmp = b.velocity;
        let mut buoy_tmp = b.buoyancy_vel;
        let step_res = crate::fx_eval::step_particle_motion(
            tf.translation - b.pivot_applied,
            &mut vel_tmp,
            &mut buoy_tmp,
            elapsed,
            b.lifespan,
            dt,
            &b.drag_curve,
            &b.buoyancy_curve,
            traj_vel,
            wind_vel,
            b.attractor_pos,
            b.attractor_strength,
            b.collide_with_attractor,
        );
        b.velocity = vel_tmp;
        b.buoyancy_vel = buoy_tmp;
        if step_res.arrived_at_attractor {
            b.age = b.delay + b.lifespan;
        }
        if b.link_to_camera
            && let Some(cam) = cam_pos
        {
            tf.translation = cam + b.follow_offset;
            b.pivot_applied = Vec3::ZERO;
        } else if let Some(target) = b.follow
            && let Ok(xf) = places.get(target)
        {
            b.follow_disp += step_res.delta_pos;
            tf.translation = xf.translation() + b.follow_offset + b.follow_disp;
            b.pivot_applied = Vec3::ZERO;
        } else {
            tf.translation -= b.pivot_applied;
            tf.translation += step_res.delta_pos;
            if b.collision_response != CollisionResponse::None && tf.translation.y < b.ground_y {
                match b.collision_response {
                    CollisionResponse::Bounce => {
                        tf.translation.y = b.ground_y;
                        b.velocity.y = b.velocity.y.abs() * 0.45;
                        b.velocity.x *= 0.8;
                        b.velocity.z *= 0.8;
                    }
                    CollisionResponse::Stop => {
                        tf.translation.y = b.ground_y;
                        b.velocity = Vec3::ZERO;
                    }
                    CollisionResponse::Die => {
                        tf.translation.y = b.ground_y;
                        b.age = b.delay + b.lifespan;
                    }
                    CollisionResponse::None => {}
                }
            }
        }
        tf.rotation = crate::fx_eval::eval_billboard_rotation(
            tf.translation,
            b.velocity + traj_vel,
            b.base_rot,
            b.rot_2d + b.delta_rot_2d * elapsed,
            b.lock_rotation,
            b.lie_flat,
            b.orientation,
            b.align_to_trajectory,
            cam_pos,
            cam_view_proj,
        );
        if b.resize_each_update || b.scale_each_update {
            let sc = crate::fx_eval::eval_billboard_scale(
                elapsed,
                b.lifespan,
                b.resize_each_update,
                b.scale_each_update,
                b.init_size,
                b.init_x_scale,
                b.init_y_scale,
                &b.size,
                &b.x_scale,
                &b.y_scale,
                b.emitter_scale,
                b.distance_scale_adj,
                b.scale_clamp_distance,
                cam_pos.map(|c| (c - tf.translation).length()),
            );
            tf.scale = Vec3::new(sc.x, sc.y, 1.0);
        }
        let w = tf.scale.x;
        let h = tf.scale.y;
        if b.u_pivot.abs() > 1e-4 || b.v_pivot.abs() > 1e-4 {
            let shift = tf.rotation * Vec3::new(-b.u_pivot * 0.5 * w, -b.v_pivot * 0.5 * h, 0.0);
            tf.translation += shift;
            b.pivot_applied = shift;
        } else {
            b.pivot_applied = Vec3::ZERO;
        }
        let base_c = b.color.sample_at(elapsed, b.lifespan);
        let at_c = b
            .animated_tint
            .as_ref()
            .map(|ac| ac.sample_at(elapsed, b.lifespan))
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        let mut c = [
            base_c[0] * at_c[0],
            base_c[1] * at_c[1],
            base_c[2] * at_c[2],
            base_c[3] * at_c[3],
        ];
        let mut erode_thresh = 0.0f32;
        if let Some(atr) = &b.alpha_test_ref {
            let (t_age, t_dur) = if b.alpha_ref_uses_emitter_lifespan {
                (b.emitter_age, b.emitter_duration)
            } else {
                (elapsed, b.lifespan)
            };
            let threshold = atr.sample_at(t_age, t_dur).clamp(0.0, 1.0);
            erode_thresh = threshold;
            let range = b.alpha_threshold_range.max(0.01);
            c[3] = ((c[3] - threshold) / range).clamp(0.0, 1.0);
        }
        let update_bb_mat = |mat: &mut StandardMaterial| {
            let mut soft_fade = 1.0f32;
            if let Some(cam) = cam_pos {
                let cam_dist = (cam - tf.translation).length();
                if b.min_camera_dist > 0.01 && cam_dist < b.min_camera_dist {
                    soft_fade = 0.0;
                } else if b.alpha_falloff > 0.01 {
                    let near_start = b.min_camera_dist;
                    let near_span = b.alpha_falloff.min(2.5);
                    if cam_dist < near_start + near_span {
                        soft_fade *= ((cam_dist - near_start) / near_span).clamp(0.0, 1.0);
                    }
                }
                if b.max_camera_dist > 1.0 {
                    if cam_dist >= b.max_camera_dist {
                        soft_fade = 0.0;
                    } else if b.far_alpha_falloff > 0.01 {
                        let fade_start = (b.max_camera_dist - b.far_alpha_falloff).max(0.0);
                        if cam_dist > fade_start {
                            soft_fade *= ((b.max_camera_dist - cam_dist) / b.far_alpha_falloff)
                                .clamp(0.0, 1.0);
                        }
                    }
                }
            }
            let r = c[0] * b.tint[0] * b.bloom_boost;
            let g = c[1] * b.tint[1] * b.bloom_boost;
            let bl = c[2] * b.tint[2] * b.bloom_boost;
            if b.additive {
                let life_fade = (c[3] * soft_fade).clamp(0.0, 1.0);
                mat.base_color = Color::srgba(r * life_fade, g * life_fade, bl * life_fade, 1.0);
            } else if b.src_one {
                let a = (c[3] * soft_fade).clamp(0.0, 1.0);
                mat.base_color = Color::srgba(r * a, g * a, bl * a, a);
            } else {
                mat.base_color = Color::srgba(r, g, bl, (c[3] * soft_fade).clamp(0.0, 1.0));
            }
            mat.uv_transform = flipbook_uv(
                b.grid,
                b.texture_number,
                b.start_frame,
                b.frame_move_dir,
                b.anim_speed,
                elapsed,
                t,
            );
        };
        match &b.material {
            BillboardMat::Standard(h) => {
                if let Some(mut mat) = materials.get_mut(h) {
                    update_bb_mat(&mut mat);
                }
            }
            BillboardMat::Soft(h) => {
                if let Some(mut mat) = soft_materials.get_mut(h) {
                    update_bb_mat(&mut mat.base);
                    if mat.extension.tex2_atlassed != 0 {
                        mat.extension.mask_uv_offset = mat.base.uv_transform.translation;
                    }
                    if mat.extension.has_mask == 2 {
                        mat.extension.erode_threshold = erode_thresh;
                    }
                }
            }
        }
    }

    for (entity, mut tm, mut tf, mut vis) in &mut timed_meshes {
        tm.age += dt;
        if tm.age < tm.delay {
            continue;
        }
        *vis = Visibility::Visible;
        let elapsed = tm.age - tm.delay;
        let t = elapsed / tm.duration.max(0.01);
        if t >= 1.0 {
            commands.entity(entity).try_despawn();
            continue;
        }
        if tm.velocity.length_squared() > 1e-6 || tm.buoyancy.abs() > 1e-4 {
            let buoy = tm.buoyancy;
            let drag = tm.drag;
            tm.velocity.y += buoy * dt;
            if drag > 0.0 {
                tm.velocity *= (1.0 - drag * dt).max(0.0);
            }
            tf.translation += tm.velocity * dt;
        }
        if tm.delta_rot_3d.length_squared() > 1e-6 {
            let dr = tm.delta_rot_3d * dt;
            let dq = Quat::from_euler(EulerRot::YXZ, dr.y, dr.x, dr.z);
            if tm.delta_rot_local {
                tf.rotation *= dq;
            } else {
                tf.rotation = dq * tf.rotation;
            }
        }
        if let Some(anim_p) = &tm.animated_position {
            let pv = anim_p.sample_at(elapsed, tm.duration);
            tf.translation = tm.base_pos + tm.base_rot * Vec3::from_array(pv);
        }
        if let Some(anim_s) = &tm.animated_scale {
            let sv = anim_s.sample_at(elapsed, tm.duration);
            tf.scale = tm.base_scale * Vec3::new(sv[0], sv[1], sv[2]);
        }
        if let Some(anim_fr) = &tm.animated_full_rotation_deg {
            let deg = anim_fr.sample_at(elapsed, tm.duration);
            tf.rotation = tm.base_rot * rot_deg_yxz(deg);
        } else if let Some(anim_r) = &tm.animated_rotation {
            let angle = anim_r.sample_at(elapsed, tm.duration);
            tf.rotation = tm.base_rot * Quat::from_rotation_z(angle);
        }
        let update_tm_mat = |mat: &mut StandardMaterial| {
            if !tm.is_opaque {
                let mut c = tm
                    .color
                    .as_ref()
                    .map(|curve| curve.sample_at(elapsed, tm.duration))
                    .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                c[0] *= tm.tint[0];
                c[1] *= tm.tint[1];
                c[2] *= tm.tint[2];
                c[3] *= tm.tint[3];
                if let Some(fade_in_curve) = &tm.fade_in {
                    c[3] *= fade_in_curve.sample_at(elapsed, tm.duration).clamp(0.0, 1.0);
                }
                if let Some(fade_curve) = &tm.fade_out {
                    c[3] *= fade_curve.sample_at(elapsed, tm.duration).clamp(0.0, 1.0);
                }
                if tm.additive {
                    let fade = c[3].clamp(0.0, 1.0);
                    mat.base_color = Color::srgba(c[0] * fade, c[1] * fade, c[2] * fade, 1.0);
                } else {
                    mat.base_color = Color::srgba(c[0], c[1], c[2], c[3]);
                }
            }
            if tm.u_scroll != 0.0 || tm.v_scroll != 0.0 || tm.u_tile != 1.0 || tm.v_tile != 1.0 {
                mat.uv_transform = bevy::math::Affine2::from_scale_angle_translation(
                    Vec2::new(tm.u_tile, tm.v_tile),
                    0.0,
                    Vec2::new(tm.u_scroll * elapsed, tm.v_scroll * elapsed),
                );
            }
        };
        if let Some(ref handle) = tm.material
            && let Some(mut mat) = materials.get_mut(handle)
        {
            update_tm_mat(&mut mat);
        }
        if let Some(ref handle) = tm.decal_material
            && let Some(mut mat) = decal_materials.get_mut(handle)
        {
            update_tm_mat(&mut mat.base);
        }
        if let (Some(bmesh), Some(bmat)) = (&tm.batched_mesh, &tm.material) {
            model_batches.submit(crate::fx_batches::ModelBatchEntry {
                mesh: bmesh.clone(),
                material: bmat.clone(),
                transform: *tf,
            });
        }
    }

    for (entity, mut l, point, spot) in &mut lights {
        l.age += dt;
        if l.age < l.delay {
            continue;
        }
        let elapsed = l.age - l.delay;
        let t = elapsed / l.duration.max(0.01);
        if t >= 1.0 {
            commands.entity(entity).try_despawn();
            continue;
        }
        let mut mult = 1.0f32;
        if let Some(fi) = &l.fade_in {
            mult *= fi.sample_at(elapsed, l.duration).clamp(0.0, 2.0);
        }
        if let Some(fo) = &l.fade_out {
            mult *= fo.sample_at(elapsed, l.duration).clamp(0.0, 2.0);
        }
        if l.fade_in.is_none() && l.fade_out.is_none() {
            mult = 1.0 - t;
        }
        if let Some(mut p) = point {
            p.intensity = l.base_intensity * mult;
        }
        if let Some(mut s) = spot {
            s.intensity = l.base_intensity * 2.0 * mult;
        }
    }

    for (entity, mut beam) in &mut beams {
        beam.age += dt;
        if beam.age < beam.start_delay {
            continue;
        }
        beam.dyn_color_age += dt;
        if beam.age >= beam.start_delay + beam.duration {
            commands.entity(entity).try_despawn();
            continue;
        }
        if beam.animate_texture {
            beam.tex_anim_accum += dt;
            if beam.tex_anim_accum >= beam.texture_anim_timer {
                beam.tex_anim_accum -= beam.texture_anim_timer;
                beam.uv_offset = (beam.uv_offset + 0.25).fract();
            }
        }
        let scroll = if beam.eval_uv_scroll_per_frame {
            beam.uv_scroll_rate * (beam.age - beam.start_delay)
        } else {
            0.0
        };
        let uv_v_offset = beam.uv_offset + scroll;
        let beam_tint = if let Some(dc) = &beam.dynamic_color {
            let c = dc.sample_at(beam.dyn_color_age, beam.duration);
            if beam.additive {
                let fade = c[3].clamp(0.0, 1.0);
                [
                    c[0] * beam.hdr_boost * fade,
                    c[1] * beam.hdr_boost * fade,
                    c[2] * beam.hdr_boost * fade,
                    1.0,
                ]
            } else {
                c
            }
        } else if let Some(mat) = materials.get(&beam.material) {
            let lin = mat.base_color.to_linear();
            [lin.red, lin.green, lin.blue, lin.alpha]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        beam.jolt_timer += dt;
        let rebuild_interval = if beam.eval_random_width_per_frame && beam.random_width_percent > 0.0 {
            beam.cpoint_recreate_time.min(0.033)
        } else {
            beam.cpoint_recreate_time
        };
        if beam.jolt_timer >= rebuild_interval {
            beam.jolt_timer = 0.0;
            beam.seed = beam.seed.wrapping_add(1);
            if beam.reset_dynamic_color_on_regen {
                beam.dyn_color_age = 0.0;
            }
            let from = beam
                .from_entity
                .and_then(|e| places.get(e).ok().map(GlobalTransform::translation))
                .unwrap_or(beam.from_pos);
            let to = beam
                .to_entity
                .and_then(|e| places.get(e).ok().map(GlobalTransform::translation))
                .unwrap_or(beam.to_pos);
            beam.from_pos = from;
            beam.to_pos = to;
            if let Some(light_ent) = beam.linked_light {
                let mid = (from + to) * 0.5;
                commands.queue(move |world: &mut World| {
                    if let Ok(mut e) = world.get_entity_mut(light_ent)
                        && let Some(mut tf) = e.get_mut::<Transform>()
                    {
                        tf.translation = mid;
                    }
                });
            }
        }
        let beam_tex = materials
            .get(&beam.material)
            .and_then(|m| m.base_color_texture.clone());
        let (b_pos, b_norm, b_uv, b_col, b_idx) = build_lightning_strip_data(
            beam.from_pos,
            beam.to_pos,
            cam_pos,
            beam.width,
            beam.width_shape.as_ref(),
            beam.tile_dist,
            beam.envelope_min_radius,
            beam.envelope_max_radius,
            beam.envelope_length,
            beam.envelope_shape.as_ref(),
            beam.cpoint_tension,
            beam.envelope_width_amt,
            beam.envelope_height_amt,
            beam.envelope_depth_amt,
            beam.tessellation_dist,
            beam.cpoint_spacing,
            (beam.cpoint_rise_per_sec * beam.age).clamp(-1.5, 1.5),
            (beam.cpoint_travel_dist_per_sec * beam.age).clamp(-1.5, 1.5),
            beam.cpoint_simulation_influence.as_ref(),
            if beam.eval_cpoint_rotate_per_frame {
                (beam.cpoint_rotate_deg_per_sec * beam.age).to_radians()
            } else {
                0.0
            },
            beam.random_width_percent,
            beam.color.as_ref(),
            beam.color_ramp_start,
            beam.color_range,
            uv_v_offset,
            beam_tint,
            beam.seed,
        );
        lightning_batches.submit(
            beam_tex.as_ref(),
            beam.additive,
            &b_pos,
            &b_norm,
            &b_uv,
            &b_col,
            &b_idx,
            &mut commands,
            &mut meshes,
            &mut materials,
        );
    }

    for (entity, mut ce) in &mut cont_emitters {
        ce.age += dt;
        if ce.age >= ce.duration {
            commands.entity(entity).try_despawn();
            continue;
        }
        let (origin, live_rot) = if let Some(f) = ce.follow
            && let Ok(xf) = places.get(f)
        {
            let (_, r, p) = xf.to_scale_rotation_translation();
            (p, r)
        } else if let Some(c_ent) = ce.caster_entity
            && let Ok(xf) = places.get(c_ent)
        {
            let (_, r, _) = xf.to_scale_rotation_translation();
            (ce.base_pos, r)
        } else {
            (ce.base_pos, ce.body_rot)
        };
        let prev_origin = ce.last_origin.unwrap_or(origin);
        ce.last_origin = Some(origin);
        let moved = origin.distance(prev_origin);
        let emitter_vel = if ce.emitter.children_inherit_momentum && dt > 1e-4 {
            ((origin - prev_origin) / dt).clamp_length_max(25.0)
        } else {
            Vec3::ZERO
        };
        let eff_interval = if (ce.emitter.distance_rate_adj - 1.0).abs() > 1e-3
            && let Some(cam) = cam_pos
        {
            let factor = (1.0 + (cam.distance(origin) * 0.04) * (ce.emitter.distance_rate_adj - 1.0))
                .clamp(0.25, 4.0);
            (ce.interval * factor).max(0.02)
        } else {
            ce.interval
        };
        let infill = if ce.emitter.min_particles_per_meter > 0.01 && moved > 0.02 {
            (moved * ce.emitter.min_particles_per_meter).floor().min(6.0) as u32
        } else {
            0
        };
        ce.accum += dt;
        if ce.accum < eff_interval && infill == 0 {
            continue;
        }
        if ce.accum >= eff_interval {
            ce.accum -= eff_interval;
        }
        if ce.emitter.max_active_emissions > 0
            && ce.emitted_total >= ce.emitter.max_active_emissions
        {
            commands.entity(entity).try_despawn();
            continue;
        }
        let burst_seed = ce.seq.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut burst = ((ce
            .emitter
            .count_range
            .sample(fx_hash_f32(burst_seed, 0))
            .round() as u32)
            .max(1)
            + infill)
            .clamp(1, 12);
        if ce.emitter.max_active_emissions > 0 {
            let rem = ce.emitter.max_active_emissions.saturating_sub(ce.emitted_total);
            burst = burst.min(rem);
        }
        let start_seq = ce.seq;
        ce.seq = ce.seq.wrapping_add(burst);
        ce.emitted_total = ce.emitted_total.saturating_add(burst);
        let e = &ce.emitter;
        let ce_depth_bias = ((if e.soft_particle_depth > 0.0 { 0.02 } else { 0.0 })
            + ((e.depth_bias - 1.0).max(0.0) * 0.005)
            + (e.draw_order.clamp(-10, 10) as f32) * 0.0002)
            .clamp(0.0, 0.05);
        let ce_cull = if e.back_face {
            None
        } else {
            Some(bevy::render::render_resource::Face::Back)
        };
        let ce_ground_y = ce.ground_y;
        let s0 = e.size.sample(0.0).max(0.01);
        let w0 = (e.x_scale.sample(0.0).max(0.01) * s0 * 10.0 * e.scale[0]).clamp(0.02, 16.0);
        let h0 = (e.y_scale.sample(0.0).max(0.01) * s0 * 10.0 * e.scale[1]).clamp(0.02, 16.0);
        let base_rot = live_rot * rot_deg_yxz(e.rotation);
        let c0 = e.color.sample(0.0);
        let alpha_mode = if e.additive {
            AlphaMode::Add
        } else if e.src_one {
            AlphaMode::Premultiplied
        } else {
            AlphaMode::Blend
        };
        let uv_transform = flipbook_uv(
            e.grid,
            e.texture_number,
            e.start_frame,
            e.frame_move_dir,
            e.anim_speed,
            0.0,
            0.0,
        );
        for k in 0..burst {
            let idx = start_seq.wrapping_add(k);
            let p_seed = idx.wrapping_mul(2654435761);
            let p_rot = e.initial_rot_2d_range.sample(fx_hash_f32(p_seed, 1));
            let p_drot = e.delta_rot_2d_range.sample(fx_hash_f32(p_seed, 2));
            let p_life = e.lifespan_range.sample(fx_hash_f32(p_seed, 3)).clamp(0.05, 3.5);
            let p_speed = e.initial_speed_range.sample(fx_hash_f32(p_seed, 4));
            let p_traj = Vec3::new(
                e.trajectory_range[0].sample(fx_hash_f32(p_seed, 5)),
                e.trajectory_range[1].sample(fx_hash_f32(p_seed, 6)),
                e.trajectory_range[2].sample(fx_hash_f32(p_seed, 7)),
            );
            let (spread, shape_vel) = shape_offset_and_vel(
                e.shape,
                e.emitter_radius,
                e.shell_thickness,
                e.spray_angle,
                p_speed,
                idx % 12,
                12,
            );
            let live_offset = live_rot * ce.local_offset_vec;
            let world_pos = origin + live_offset + live_rot * spread;
            let mut tf = Transform::from_translation(world_pos).with_scale(Vec3::new(w0, h0, 1.0));
            if e.lie_flat {
                tf.rotation = base_rot
                    * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
                    * Quat::from_rotation_z(p_rot);
            } else if matches!(
                e.orientation,
                OrientationAxis::None | OrientationAxis::X | OrientationAxis::Z
            ) {
                tf.rotation = base_rot * Quat::from_rotation_z(p_rot);
            } else if let Some(cam) = cam_pos {
                let look = (cam - world_pos).normalize_or_zero();
                if look.length_squared() > 0.0 {
                    tf.look_to(-look, Vec3::Y);
                    tf.rotate_local_z(p_rot);
                }
            }
            let particle_start_frame = if e.random_start_frame {
                (idx.wrapping_mul(7).wrapping_add(3) % (e.grid[0].max(1) * e.grid[1].max(1))) as f32
            } else {
                e.start_frame
            };
            if let Some(style) = &ce.batched_style {
                let batch_hue = e.hue_ramp.as_ref().map(curve_to_three_hue_stops);
                let batch_lit = if e.use_lighting && !e.additive {
                    e.light_multiplier.clamp(0.25, 4.0)
                } else {
                    0.0
                };
                particle_batches.push(
                    &ce.texture,
                    e.additive,
                    !e.back_face,
                    e.fog_enabled,
                    ce_depth_bias,
                    batch_hue,
                    batch_lit,
                    BatchedParticle {
                        style: Arc::clone(style),
                        pos: tf.translation,
                        rot: tf.rotation,
                        scale: Vec2::new(w0, h0),
                        age: 0.0,
                        lifespan: p_life,
                        emitter_age: ce.age,
                        emitter_duration: ce.duration.max(0.1),
                        velocity: live_rot * (p_traj + shape_vel) + emitter_vel,
                        buoyancy_vel: 0.0,
                        init_size: e.size.sample(0.0).max(0.01),
                        init_x_scale: e.x_scale.sample(0.0).max(0.01),
                        init_y_scale: e.y_scale.sample(0.0).max(0.01),
                        attractor_pos: origin
                            + live_offset
                            + live_rot * Vec3::from_array(e.attractor_position),
                        chase_target: ce.chase_target,
                        follow: if ce.link_children { ce.follow } else { None },
                        follow_offset: live_offset + live_rot * spread,
                        follow_disp: Vec3::ZERO,
                        base_rot,
                        rot_2d: p_rot,
                        delta_rot_2d: p_drot,
                        pivot_applied: Vec3::ZERO,
                        start_frame: particle_start_frame,
                        ground_y: ce_ground_y,
                    },
                    &mut commands,
                    &mut meshes,
                    &mut soft_materials,
                );
                continue;
            }
            let init_fade = if e.additive { c0[3].clamp(0.0, 1.0) } else { 1.0 };
            let base_mat = StandardMaterial {
                base_color: Color::srgba(
                    c0[0] * ce.tint[0] * e.bloom_boost * init_fade,
                    c0[1] * ce.tint[1] * e.bloom_boost * init_fade,
                    c0[2] * ce.tint[2] * e.bloom_boost * init_fade,
                    if e.additive { 1.0 } else { c0[3] },
                ),
                base_color_texture: Some(ce.texture.clone()),
                emissive: LinearRgba::BLACK,
                uv_transform,
                unlit: e.additive || !e.use_lighting,
                fog_enabled: e.fog_enabled,
                alpha_mode,
                depth_bias: ce_depth_bias,
                cull_mode: ce_cull,
                ..default()
            };
            let needs_soft_ext = e.soft_particle_depth > 0.0
                || e.blur_factor > 0.01
                || e.normal_curvature > 0.01
                || e.reflect
                || ce.gpu_mask_tex.is_some();
            let bb_mat = if needs_soft_ext {
                let mask_scale = Vec2::new(
                    1.0 / e.grid[0].max(1) as f32,
                    1.0 / e.grid[1].max(1) as f32,
                );
                BillboardMat::Soft(soft_materials.add(SoftParticleMaterial {
                    base: base_mat,
                    extension: {
                        let (use_hue, hue0, hue1, hue2) = match e.hue_ramp.as_ref() {
                            Some(ramp) => {
                                let (h0, h1, h2) = curve_to_three_hue_stops(ramp);
                                (1u32, h0, h1, h2)
                            }
                            None => (
                                0u32,
                                Vec4::new(0.0, 0.0, 0.0, 0.0),
                                Vec4::new(0.5, 0.5, 0.5, 0.5),
                                Vec4::new(1.0, 1.0, 1.0, 1.0),
                            ),
                        };
                        let mask_mode = if ce.gpu_mask_tex.is_some() {
                            if e.alpha_test_ref.is_some() { 2u32 } else { 1u32 }
                        } else {
                            0u32
                        };
                        let init_erode = e
                            .alpha_test_ref
                            .as_ref()
                            .map_or(0.0, |c| c.sample(0.0).clamp(0.0, 1.0));
                        let lit_intensity = if e.use_lighting && !e.additive {
                            e.light_multiplier.clamp(0.25, 4.0)
                        } else {
                            0.0
                        };
                        SoftParticleExt {
                            max_depth: e.soft_particle_depth,
                            is_additive: u32::from(e.additive),
                            sharpness: e.soft_particle_sharpness,
                            blur_factor: e.blur_factor,
                            normal_curvature: e.normal_curvature,
                            reflect_strength: if e.reflect { 1.0 } else { 0.0 },
                            has_mask: mask_mode,
                            tex2_atlassed: u32::from(e.texture2_atlassed)
                        | (u32::from(e.texture2_anim_blend) << 1),
                            mask_uv_scale: mask_scale,
                            mask_uv_offset: uv_transform.translation,
                            hue0,
                            hue1,
                            hue2,
                            use_hue_ramp: use_hue,
                            bloom_gain: 1.0,
                            erode_threshold: init_erode,
                            lit_intensity,
                            mask_texture: ce.gpu_mask_tex.clone(),
                        }
                    },
                }))
            } else {
                BillboardMat::Standard(materials.add(base_mat))
            };
            let mut ent = commands.spawn((
                Mesh3d(ce.quad.clone()),
                tf,
                Visibility::Visible,
                NotShadowCaster,
                FxBillboard {
                    age: 0.0,
                    delay: 0.0,
                    lifespan: p_life,
                    velocity: if e.trajectory_curve.is_some() {
                        live_rot * shape_vel + emitter_vel
                    } else {
                        live_rot * (p_traj + shape_vel) + emitter_vel
                    },
                    buoyancy_vel: 0.0,
                    buoyancy_curve: e.buoyancy_curve.clone(),
                    drag_curve: e.drag_curve.clone(),
                    trajectory_curve: e.trajectory_curve.clone(),
                    attractor_pos: origin + live_offset + live_rot * Vec3::from_array(e.attractor_position),
                    attractor_strength: e.attractor_strength,
                    collide_with_attractor: e.collide_with_attractor,
                    chase_target: ce.chase_target,
                    death_burst: ce.death_tex.as_ref().map(|dt| DeathBurst {
                        texture: dt.clone(),
                        quad: ce.quad.clone(),
                        additive: e.death_burst_additive,
                        lifespan: e.death_burst_lifespan,
                        scale: e.death_burst_scale,
                        color: e.death_burst_color,
                    }),
                    follow: if ce.link_children { ce.follow } else { None },
                    follow_offset: live_offset + live_rot * spread,
                    follow_disp: Vec3::ZERO,
                    base_rot,
                    lie_flat: e.lie_flat,
                    lock_rotation: e.lock_rotation,
                    link_to_camera: e.link_to_camera,
                    resize_each_update: e.resize_each_update,
                    scale_each_update: e.scale_each_update,
                    distance_scale_adj: e.distance_scale_adj,
                    scale_clamp_distance: e.scale_clamp_distance,
                    alpha_test_ref: e.alpha_test_ref.clone(),
                    alpha_threshold_range: e.alpha_threshold_range,
                    alpha_ref_uses_emitter_lifespan: e.alpha_ref_uses_emitter_lifespan,
                    emitter_age: ce.age,
                    emitter_duration: ce.duration.max(0.1),
                    wind_multiplier: e.wind_multiplier,
                    orientation: e.orientation,
                    align_to_trajectory: e.align_to_trajectory,
                    rot_2d: p_rot,
                    delta_rot_2d: p_drot,
                    u_pivot: e.u_pivot_offset,
                    v_pivot: e.v_pivot_offset,
                    pivot_applied: Vec3::ZERO,
                    size: e.size.clone(),
                    x_scale: e.x_scale.clone(),
                    y_scale: e.y_scale.clone(),
                    init_size: e.size.sample(0.0).max(0.01),
                    init_x_scale: e.x_scale.sample(0.0).max(0.01),
                    init_y_scale: e.y_scale.sample(0.0).max(0.01),
                    emitter_scale: [e.scale[0], e.scale[1]],
                    color: e.color.clone(),
                    animated_tint: e.animated_tint.clone(),
                    tint: ce.tint,
                    bloom_boost: e.bloom_boost,
                    motion: e.motion.clone(),
                    grid: e.grid,
                    texture_number: e.texture_number,
                    start_frame: particle_start_frame,
                    frame_move_dir: e.frame_move_dir,
                    anim_speed: e.anim_speed,
                    additive: e.additive,
                    src_one: e.src_one,
                    min_camera_dist: e.min_camera_dist,
                    max_camera_dist: e.max_camera_dist,
                    alpha_falloff: e.alpha_falloff,
                    far_alpha_falloff: e.far_alpha_falloff,
                    collision_response: e.collision_response,
                    ground_y: ce_ground_y,
                    material: match &bb_mat {
                        BillboardMat::Standard(h) => BillboardMat::Standard(h.clone()),
                        BillboardMat::Soft(h) => BillboardMat::Soft(h.clone()),
                    },
                },
            ));
            match bb_mat {
                BillboardMat::Standard(h) => {
                    ent.insert(MeshMaterial3d(h));
                }
                BillboardMat::Soft(h) => {
                    ent.insert(MeshMaterial3d(h));
                }
            }
        }
    }

    for (entity, mut sp) in &mut sub_spawners {
        sp.age += dt;
        if sp.age >= sp.duration {
            commands.entity(entity).try_despawn();
            continue;
        }
        sp.accum += dt;
        if sp.accum < sp.interval {
            continue;
        }
        sp.accum -= sp.interval;
        sp.seq = sp.seq.wrapping_add(1);
        let spot = random_in_radius(sp.center, sp.radius, sp.seq);
        spawn_sub_fx_instance(
            &mut commands,
            sp.sub_fx.clone(),
            sp.caster_id,
            sp.target,
            sp.ability,
            spot,
        );
    }

    for (entity, mut trail, mesh3d_opt) in &mut trails {
        trail.age += dt;
        let age = trail.age;
        let swinging = age < trail.min_duration
            || (age < trail.max_duration
                && driven
                    .get(trail.caster)
                    .is_ok_and(|d| d.driver.swinging()));
        trail.add_accum += dt;
        let sample_due = trail.add_rate <= 1e-4 || trail.add_accum >= trail.add_rate;
        if swinging
            && sample_due
            && let Ok(xf) = places.get(trail.follow)
        {
            if trail.add_rate > 1e-4 {
                trail.add_accum = 0.0;
            }
            let (base, tip) = if trail.is_blade {
                let c = xf.translation();
                let half = (trail.width * 0.5).clamp(0.25, 0.75);
                let up = *xf.up() * half;
                (c - up, c + up)
            } else {
                let b = xf.translation();
                let half = (trail.width * 0.5).clamp(0.02, 2.5);
                (b - *xf.up() * half, b + *xf.up() * half)
            };
            trail.samples.push((base, tip, age));
            if trail.secondary_width > 0.0 {
                let c = xf.translation();
                let half_sec = (trail.secondary_width * 0.5).clamp(0.02, 2.5);
                let right = *xf.right() * half_sec;
                trail.secondary_samples.push((c - right, c + right, age));
            }
        }
        let cutoff = age - trail.decay;
        trail.samples.retain(|(_, _, t)| *t >= cutoff);
        trail.secondary_samples.retain(|(_, _, t)| *t >= cutoff);
        if !swinging && trail.samples.len() < 2 {
            commands.entity(entity).try_despawn();
            continue;
        }
        let n = trail.samples.len();
        if n >= 2 {
            let _ = mesh3d_opt;
            let has_sec = trail.secondary_samples.len() == n;
            let total_verts = if has_sec { n * 4 } else { n * 2 };
            let total_idx = if has_sec { (n - 1) * 12 } else { (n - 1) * 6 };
            let mut positions: Vec<[f32; 3]> = Vec::with_capacity(total_verts);
            let mut normals: Vec<[f32; 3]> = Vec::with_capacity(total_verts);
            let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(total_verts);
            let mut colors: Vec<[f32; 4]> = Vec::with_capacity(total_verts);
            let mut indices: Vec<u32> = Vec::with_capacity(total_idx);
            let decay_mult = if accum_trails.enabled {
                (1.0 / (1.0 - accum_trails.decay_rate).max(0.1)).clamp(1.0, 6.0)
            } else {
                1.0
            };
            let decay = (trail.decay * decay_mult).max(0.05);
            let lerp_trail_col = |sample_t: f32| -> [f32; 4] {
                crate::fx_eval::eval_trail_sample_color(
                    trail.head_color,
                    trail.tail_color,
                    age,
                    sample_t,
                    decay,
                )
            };
            for (i, &(base, tip, sample_t)) in trail.samples.iter().enumerate() {
                let u = i as f32 / (n - 1) as f32;
                let vc = lerp_trail_col(sample_t);
                positions.push(base.to_array());
                positions.push(tip.to_array());
                normals.push([0.0, 1.0, 0.0]);
                normals.push([0.0, 1.0, 0.0]);
                uvs.push([u, 1.0]);
                uvs.push([u, 0.0]);
                colors.push(vc);
                colors.push(vc);
            }
            for i in 0..(n - 1) as u32 {
                let a = i * 2;
                let b = a + 1;
                let c = a + 2;
                let d = a + 3;
                indices.extend_from_slice(&[a, b, c, b, d, c]);
            }
            if has_sec {
                let base_v = (n * 2) as u32;
                for (i, &(sbase, stip, sample_t)) in trail.secondary_samples.iter().enumerate() {
                    let u = i as f32 / (n - 1) as f32;
                    let vc = lerp_trail_col(sample_t);
                    positions.push(sbase.to_array());
                    positions.push(stip.to_array());
                    normals.push([1.0, 0.0, 0.0]);
                    normals.push([1.0, 0.0, 0.0]);
                    uvs.push([u, 1.0]);
                    uvs.push([u, 0.0]);
                    colors.push(vc);
                    colors.push(vc);
                }
                for i in 0..(n - 1) as u32 {
                    let a = base_v + i * 2;
                    let b = a + 1;
                    let c = a + 2;
                    let d = a + 3;
                    indices.extend_from_slice(&[a, b, c, b, d, c]);
                }
            }
            trail_batches.submit(
                trail.texture.as_ref(),
                true,
                &positions,
                &normals,
                &uvs,
                &colors,
                &indices,
                &mut commands,
                &mut meshes,
                &mut materials,
            );
        }
    }

    // Step and rebuild all pooled billboard particle batches in-place.
    step_particle_batches(
        &mut particle_batches,
        dt,
        cam_pos,
        cam_view_proj,
        &places,
        &mut commands,
        &mut meshes,
    );
    trail_batches.flush(&mut commands, &mut meshes);
    lightning_batches.flush(&mut commands, &mut meshes);
    model_batches.flush(&mut commands);
}

