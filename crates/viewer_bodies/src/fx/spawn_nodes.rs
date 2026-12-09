use std::collections::HashSet;
use std::sync::Arc;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use fmt_swtor::fxspec::Curve;
use swtor_world::fx::{
    AttachTarget, EmitterShape, ModelBlend, ResolvedDummy, ResolvedEmitter, ResolvedModel,
    ResolvedSubFxSpawner, TransformCurve,
};
use viewer::state::SharedInstall;

use super::*;
use crate::SkinnedBody;

pub(super) fn spawn_dummy_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    d: &ResolvedDummy,
    bodies: &Query<(Entity, &FxId, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let mut parent_ent = d
        .attach_to_node
        .as_deref()
        .and_then(|n| inst.nodes.get(&n.to_ascii_lowercase()).copied());

    let (tf, world_pos, world_rot) = if let (Some(parent_name), Some(_)) =
        (d.attach_to_node.as_deref(), parent_ent)
    {
        let (pp, pr) =
            resolve_node_world(inst, parent_name, places).unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        let wp = pp + pr * Vec3::from_array(d.offset);
        let mut wr = pr * rot_deg_yxz(d.rotation);
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        let local_rot = if d.facing {
            pr.inverse() * wr
        } else {
            rot_deg_yxz(d.rotation)
        };
        let local_tf = Transform::from_translation(Vec3::from_array(d.offset))
            .with_rotation(local_rot)
            .with_scale(Vec3::from_array(d.scale));
        (local_tf, wp, wr)
    } else if let Some(src_name) = d.start_loc_node.as_deref()
        && let Some((sp, sr)) = resolve_node_world(inst, src_name, places)
    {
        let wp = sp + sr * Vec3::from_array(d.offset);
        let mut wr = sr * rot_deg_yxz(d.rotation);
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        (
            Transform::from_translation(wp)
                .with_rotation(wr)
                .with_scale(Vec3::from_array(d.scale)),
            wp,
            wr,
        )
    } else if let Some(anchor) = inst.anchor_override {
        let wp = anchor + Vec3::from_array(d.offset);
        let mut wr = rot_deg_yxz(d.rotation);
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        (
            Transform::from_translation(wp)
                .with_rotation(wr)
                .with_scale(Vec3::from_array(d.scale)),
            wp,
            wr,
        )
    } else if let Some(gp) = inst.use_ground_pos(d.start_loc, &d.attach_bone) {
        let wp = gp + Vec3::from_array(d.offset);
        let mut wr = rot_deg_yxz(d.rotation);
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        (
            Transform::from_translation(wp)
                .with_rotation(wr)
                .with_scale(Vec3::from_array(d.scale)),
            wp,
            wr,
        )
    } else {
        let Some((pos, joint_ent, _, body_rot)) = find_attach(
            d.start_loc,
            inst.effective_bone(d.start_loc, &d.attach_bone),
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        let wp = pos + body_rot * Vec3::from_array(d.offset);
        let rand_rot = if d.name.to_ascii_lowercase().contains("rand_rotation") {
            let s = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let yaw =
                ((s.wrapping_mul(1103515245) & 0xfff) as f32 / 4096.0) * std::f32::consts::TAU;
            let pitch = 0.6 + (((s.wrapping_mul(2654435761) >> 12) & 0xfff) as f32 / 4096.0) * 1.2;
            Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
        } else {
            Quat::IDENTITY
        };
        let mut wr = body_rot * rot_deg_yxz(d.rotation) * rand_rot;
        if d.facing {
            wr = facing_toward_target(wp, inst, bodies, places, wr);
        }
        let mut wp = wp;
        if d.speed > 0.01 && inst.spec.projectile_start_offset > 0.01 {
            wp += (wr * Vec3::Z) * inst.spec.projectile_start_offset;
        }
        if d.speed <= 0.01
            && !d.facing
            && let Some(joint) = joint_ent
            && let Ok(jxf) = places.get(joint)
        {
            parent_ent = Some(joint);
            let (_, jrot, jpos) = jxf.to_scale_rotation_translation();
            let inv = jrot.inverse();
            let local_tf = Transform::from_translation(inv * (wp - jpos))
                .with_rotation(inv * wr)
                .with_scale(Vec3::from_array(d.scale));
            (local_tf, wp, wr)
        } else {
            (
                Transform::from_translation(wp)
                    .with_rotation(wr)
                    .with_scale(Vec3::from_array(d.scale)),
                wp,
                wr,
            )
        }
    };

    let ent = commands.spawn((tf, Visibility::Visible, FxNode)).id();
    if let Some(parent) = parent_ent {
        try_add_child(commands, parent, ent);
    } else if d.facing && d.speed <= 0.01 {
        inst.facing_dummies.push(ent);
    }
    inst.owned.push(ent);
    if !d.name.is_empty() {
        let key = d.name.to_ascii_lowercase();
        inst.nodes.insert(key.clone(), ent);
        inst.node_world.insert(key, (world_pos, world_rot, false));
        inst.events.push(FxEvent::Started(d.name.clone()));
        if fx_log_enabled() {
            println!(
                "fx[{}] dummy '{}' @ {:?} speed={:.1}",
                inst.spec.name, d.name, world_pos, d.speed
            );
        }
    }
    if d.speed > 0.01 && parent_ent.is_none() {
        let target_kind = if d.target_node.eq_ignore_ascii_case("CASTER") {
            AttachTarget::Caster
        } else {
            AttachTarget::Target
        };
        let target_bone = if d.target_bone.is_empty() {
            "vfx_aim01".to_string()
        } else {
            d.target_bone.clone()
        };
        let fallback_pos = world_pos + world_rot * Vec3::Z * 12.0;
        inst.movers.push(ActiveMover {
            name: d.name.clone(),
            entity: ent,
            target_kind,
            target_bone,
            cached_target: None,
            fallback_pos,
            speed: d.speed,
            tolerance: d.tolerance,
            move_speed: d.move_speed,
            move_modes: d.move_modes,
            max_drift_distance: d.max_drift_distance,
            drift_min: d.drift_min,
            drift_max: d.drift_max,
            rot_modes: d.rot_modes,
            velocity_curves: d.velocity_curves,
            velocity_curve_radii: d.velocity_curve_radii,
            rotation_speed: d.rotation_speed,
            prev_dest: None,
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_model_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    m: &ResolvedModel,
    install: Option<&SharedInstall>,
    cache: &mut FxTextureCache,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    distortion_materials: &mut Assets<crate::distortion::DistortionMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &FxId, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let mut parent_ent = m
        .attach_to_node
        .as_deref()
        .and_then(|n| inst.nodes.get(&n.to_ascii_lowercase()).copied());

    let (tf, world_pos, world_rot, body_rot) =
        if let (Some(parent_name), Some(_)) = (m.attach_to_node.as_deref(), parent_ent) {
            let (pp, pr) = resolve_node_world(inst, parent_name, places)
                .unwrap_or((Vec3::ZERO, Quat::IDENTITY));
            (
                Transform::from_translation(Vec3::from_array(m.local_offset))
                    .with_rotation(rot_deg_yxz(m.local_rotation))
                    .with_scale(Vec3::from_array(m.scale)),
                pp + pr * Vec3::from_array(m.local_offset),
                pr * rot_deg_yxz(m.local_rotation),
                Quat::IDENTITY,
            )
        } else if let Some(anchor) = inst.anchor_override {
            let wp = anchor + Vec3::from_array(m.offset);
            let wr = rot_deg_yxz(m.rotation);
            (
                Transform::from_translation(wp)
                    .with_rotation(wr)
                    .with_scale(Vec3::from_array(m.scale)),
                wp,
                wr,
                Quat::IDENTITY,
            )
        } else if let Some(gp) = inst.use_ground_pos(m.attach_target, &m.attach_bone) {
            let wp = gp + Vec3::from_array(m.offset);
            let wr = rot_deg_yxz(m.rotation);
            (
                Transform::from_translation(wp)
                    .with_rotation(wr)
                    .with_scale(Vec3::from_array(m.scale)),
                wp,
                wr,
                Quat::IDENTITY,
            )
        } else {
            let Some((pos, joint_ent, _, body_rot)) = find_attach(
                m.attach_target,
                inst.effective_bone(m.attach_target, &m.attach_bone),
                inst.caster,
                inst.target,
                bodies,
                places,
            ) else {
                return;
            };
            let wp = pos + body_rot * Vec3::from_array(m.offset);
            let mut wr = body_rot * rot_deg_yxz(m.rotation);
            if m.facing {
                wr = facing_toward_target(wp, inst, bodies, places, wr);
            }
            if !m.facing
                && let Some(joint) = joint_ent
                && let Ok(jxf) = places.get(joint)
            {
                parent_ent = Some(joint);
                let (_, jrot, jpos) = jxf.to_scale_rotation_translation();
                let inv = jrot.inverse();
                (
                    Transform::from_translation(inv * (wp - jpos))
                        .with_rotation(inv * wr)
                        .with_scale(Vec3::from_array(m.scale)),
                    wp,
                    wr,
                    body_rot,
                )
            } else {
                (
                    Transform::from_translation(wp)
                        .with_rotation(wr)
                        .with_scale(if m.use_body_type_scale {
                            let body_s = bodies
                                .iter()
                                .find(|(_, b, _, _)| {
                                    b.0 == match m.attach_target {
                                        AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                                        AttachTarget::Caster => inst.caster,
                                    }
                                })
                                .map(|(_, _, _, xf)| xf.to_scale_rotation_translation().0)
                                .unwrap_or(Vec3::ONE);
                            Vec3::from_array(m.scale) * body_s
                        } else {
                            Vec3::from_array(m.scale)
                        }),
                    wp,
                    wr,
                    body_rot,
                )
            }
        };

    // Invisible/dummy/test-axis/zero-scale models (e.g. `fx_dummy_cube.gr2`,
    // `andy_test_axis.gr2`, `fx_invis_sphere_double.gr2`), and models using the
    // all-black `fx_transparent_d.dds` placeholder without an in-FX projector,
    // act as parent transform anchors and trigger downstream nodes.
    let res_lower = m.resource.to_ascii_lowercase();
    let is_transparent_placeholder = m
        .diffuse_texture
        .as_deref()
        .is_some_and(|p| p.to_ascii_lowercase().ends_with("fx_transparent_d.dds"));
    let fx_only_projector = if is_transparent_placeholder || res_lower.contains("fx_invis_") {
        inst.spec
            .projectors
            .iter()
            .find(|p| !p.project_on_world && p.texture.is_some())
            .cloned()
    } else {
        None
    };
    let is_invisible_anchor = res_lower.ends_with("fx_dummy_cube.gr2")
        || res_lower.contains("test_axis")
        || (res_lower.contains("fx_invis_") && fx_only_projector.is_none())
        || (is_transparent_placeholder && fx_only_projector.is_none())
        || (m.scale[0].abs() < 1e-4 && m.scale[1].abs() < 1e-4 && m.scale[2].abs() < 1e-4);
    let mesh_list_opt = if is_invisible_anchor {
        None
    } else {
        cache.model_meshes(&m.resource, install, meshes)
    };
    let Some(mesh_list) = mesh_list_opt else {
        let root = commands.spawn((tf, Visibility::Visible, FxNode)).id();
        if let Some(parent) = parent_ent {
            try_add_child(commands, parent, root);
        }
        if m.ignore_external_projectors {
            commands.entity(root).insert(IgnoreExternalProjectors);
        }
        if let Some(tr) = &m.transformer {
            inst.transformers.push(ActiveTransformer {
                entity: root,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
        inst.owned.push(root);
        if !m.name.is_empty() {
            let key = m.name.to_ascii_lowercase();
            inst.nodes.insert(key.clone(), root);
            inst.node_world.insert(key, (world_pos, world_rot, false));
            inst.events.push(FxEvent::Started(m.name.clone()));
        }
        return;
    };
    let mut c0 = m
        .color
        .as_ref()
        .map(|c| c.sample(0.0))
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
    if m.fade_in > 0.005 {
        c0[3] = 0.0;
    }

    let is_distortion_model = res_lower.contains("distort")
        || res_lower.contains("refract")
        || res_lower.contains("heatwave")
        || res_lower.contains("shockwave")
        || m.materials
            .iter()
            .any(|s| s.material_name.to_ascii_lowercase().contains("distort"));
    let distortion_mat = if is_distortion_model {
        let primary_tex = cache.texture_masked(m.diffuse_texture.as_deref(), None, install, images);
        let second_tex = cache.texture_masked(m.mask_texture.as_deref(), None, install, images);
        Some(
            distortion_materials.add(crate::distortion::DistortionMaterial {
                base: StandardMaterial {
                    base_color: Color::srgba(
                        c0[0] * m.tint[0],
                        c0[1] * m.tint[1],
                        c0[2] * m.tint[2],
                        c0[3] * m.tint[3],
                    ),
                    base_color_texture: primary_tex,
                    specular_transmission: 0.9,
                    ior: 1.08,
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    cull_mode: None,
                    ..default()
                },
                extension: crate::distortion::DistortionExt {
                    pan: Vec2::new(m.uv_scroll[0], m.uv_scroll[1]),
                    rot_speed: 0.4,
                    uv_scale: 1.0,
                    strength: 1.0,
                    alpha_max: (c0[3] * m.tint[3]).clamp(0.15, 1.0),
                    fresnel_hue0: Vec4::new(
                        c0[0] * m.tint[0],
                        c0[1] * m.tint[1],
                        c0[2] * m.tint[2],
                        1.0,
                    ),
                    has_second_map: u32::from(second_tex.is_some()),
                    second_map: second_tex,
                },
            }),
        )
    } else {
        None
    };

    let mut build_mat = |diffuse: Option<&str>,
                         mask: Option<&str>,
                         tint: [f32; 4],
                         blend: ModelBlend|
     -> Option<(Handle<StandardMaterial>, bool, bool)> {
        let tex = cache.texture_masked(diffuse, mask, install, images);
        if tex.is_none() && blend != ModelBlend::Opaque {
            return None;
        }
        let (alpha_mode, unlit, is_opaque, additive) = match blend {
            ModelBlend::Opaque => (AlphaMode::Opaque, false, true, false),
            ModelBlend::AlphaBlend => (AlphaMode::Blend, true, false, false),
            ModelBlend::Additive => (AlphaMode::Add, true, false, true),
        };
        let fade = if additive {
            (c0[3] * tint[3]).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let handle = materials.add(StandardMaterial {
            base_color: Color::srgba(
                c0[0] * tint[0] * fade,
                c0[1] * tint[1] * fade,
                c0[2] * tint[2] * fade,
                if additive { 1.0 } else { c0[3] * tint[3] },
            ),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit,
            alpha_mode,
            cull_mode: if is_opaque {
                Some(bevy::render::render_resource::Face::Back)
            } else {
                None
            },
            ..default()
        });
        Some((handle, is_opaque, additive))
    };

    #[allow(clippy::type_complexity)]
    let slot_mats: Vec<(
        String,
        Option<(Handle<StandardMaterial>, [f32; 4], [f32; 2], bool, bool)>,
    )> = m
        .materials
        .iter()
        .map(|slot| {
            let built = build_mat(
                slot.diffuse_texture.as_deref(),
                slot.mask_texture.as_deref(),
                slot.tint,
                slot.blend,
            )
            .map(|(h, op, add)| (h, slot.tint, slot.uv_scroll, op, add));
            (slot.material_name.to_ascii_lowercase(), built)
        })
        .collect();

    let Some((primary_mat, primary_opaque, primary_additive)) = fx_only_projector
        .as_ref()
        .and_then(|proj| {
            let pc = proj.color.sample(0.25);
            // Multiply by 2.5 to compensate for 4 overlapping projectors in SWTOR
            // and sRGB-to-linear darkening on StandardMaterial::base_color.
            let tint = [
                (pc[0].max(0.15) * 2.5).min(4.0),
                (pc[1].max(0.15) * 2.5).min(4.0),
                (pc[2].max(0.15) * 2.5).min(4.0),
                pc[3].clamp(0.6, 1.0),
            ];
            build_mat(proj.texture.as_deref(), None, tint, ModelBlend::Additive)
        })
        .or_else(|| {
            build_mat(
                m.diffuse_texture.as_deref(),
                m.mask_texture.as_deref(),
                m.tint,
                m.blend,
            )
        })
        .or_else(|| {
            slot_mats
                .iter()
                .find_map(|(_, s)| s.as_ref().map(|(h, _, _, op, add)| (h.clone(), *op, *add)))
        })
    else {
        let root = commands.spawn((tf, Visibility::Visible, FxNode)).id();
        if let Some(parent) = parent_ent {
            try_add_child(commands, parent, root);
        }
        if let Some(tr) = &m.transformer {
            inst.transformers.push(ActiveTransformer {
                entity: root,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
        inst.owned.push(root);
        if !m.name.is_empty() {
            let key = m.name.to_ascii_lowercase();
            inst.nodes.insert(key.clone(), root);
            inst.node_world.insert(key, (world_pos, world_rot, false));
            inst.events.push(FxEvent::Started(m.name.clone()));
        }
        return;
    };

    if !m.name.is_empty() {
        inst.events.push(FxEvent::Started(m.name.clone()));
    }

    if fx_log_enabled() {
        println!(
            "fx[{}] model '{}' res={} parent={:?} slots={} blend={:?} pos={:?} scale={:?}",
            inst.spec.name,
            m.name,
            m.resource,
            m.attach_to_node,
            slot_mats.len(),
            m.blend,
            tf.translation,
            tf.scale
        );
    }
    let dur = m.duration.max(0.05);
    let to_interp = |tc: TransformCurve| match tc {
        TransformCurve::Smooth | TransformCurve::Twist => fmt_swtor::fxspec::Interp::Smooth,
        TransformCurve::EaseIn | TransformCurve::Square => fmt_swtor::fxspec::Interp::EaseIn,
        TransformCurve::EaseOut | TransformCurve::InvSquare => fmt_swtor::fxspec::Interp::EaseOut,
        TransformCurve::Hold => fmt_swtor::fxspec::Interp::Hold,
        TransformCurve::Linear => fmt_swtor::fxspec::Interp::Linear,
    };
    let has_explicit_alpha_curve = m
        .color
        .as_ref()
        .is_some_and(|c| c.keys.len() > 1 && c.keys.iter().any(|k| k.value[3] < 0.99));
    let model_fade_in = (m.fade_in > 0.005 && m.fade_in < dur * 0.9 && !has_explicit_alpha_curve)
        .then(|| {
            let t_in = (m.fade_in / dur).clamp(0.01, 0.9);
            let interp = to_interp(m.fade_in_curve);
            Curve {
                keys: vec![
                    fmt_swtor::fxspec::Keyframe {
                        t: 0.0,
                        value: 0.0,
                        interp,
                    },
                    fmt_swtor::fxspec::Keyframe {
                        t: t_in,
                        value: 1.0,
                        interp: fmt_swtor::fxspec::Interp::Linear,
                    },
                    fmt_swtor::fxspec::Keyframe {
                        t: 1.0,
                        value: 1.0,
                        interp: fmt_swtor::fxspec::Interp::Linear,
                    },
                ],
                loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
                cycle_duration: None,
            }
        });
    let model_fade_out = (m.fade_out > 0.005).then(|| {
        let t_out = (1.0 - m.fade_out / dur).clamp(0.0, 0.99);
        let interp = to_interp(m.fade_out_curve);
        Curve {
            keys: vec![
                fmt_swtor::fxspec::Keyframe {
                    t: 0.0,
                    value: 1.0,
                    interp: fmt_swtor::fxspec::Interp::Linear,
                },
                fmt_swtor::fxspec::Keyframe {
                    t: t_out,
                    value: 1.0,
                    interp,
                },
                fmt_swtor::fxspec::Keyframe {
                    t: 1.0,
                    value: 0.0,
                    interp: fmt_swtor::fxspec::Interp::Linear,
                },
            ],
            loop_mode: fmt_swtor::fxspec::CurveLoopMode::Once,
            cycle_duration: None,
        }
    });
    let burst_count = m.burst_count.clamp(1, 12);
    let burst_seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let is_burst = burst_count > 1 || m.initial_speed > 0.01 || m.delta_rot_3d != [0.0; 3];
    for burst_idx in 0..burst_count {
        let mut piece_tf = tf;
        let p_seed = burst_seed.wrapping_add(burst_idx.wrapping_mul(2654435761));
        let ir = [
            m.initial_rot_3d[0].sample(fx_hash_f32(p_seed, 11)),
            m.initial_rot_3d[1].sample(fx_hash_f32(p_seed, 12)),
            m.initial_rot_3d[2].sample(fx_hash_f32(p_seed, 13)),
        ];
        if ir[0].abs() > 1e-4 || ir[1].abs() > 1e-4 || ir[2].abs() > 1e-4 {
            piece_tf.rotation *= rot_deg_yxz(ir);
        }
        let piece_vel = if is_burst {
            let (spread, vel) = shape_offset_and_vel(
                EmitterShape::Ellipsoid,
                m.emitter_radius,
                false,
                0.0,
                0.0,
                1.0,
                1.0,
                45.0,
                m.initial_speed,
                burst_idx,
                burst_count,
            );
            piece_tf.translation += body_rot * spread;
            body_rot * vel
        } else {
            Vec3::ZERO
        };
        let root = commands
            .spawn((
                piece_tf,
                Visibility::Visible,
                FxNode,
                FxTimedMesh {
                    age: 0.0,
                    delay: 0.0,
                    duration: m.duration,
                    base_pos: piece_tf.translation,
                    base_scale: Vec3::from_array(m.scale)
                        * if m.use_group_scale {
                            parent_ent
                                .and_then(|pe| places.get(pe).ok())
                                .map(|pxf| pxf.to_scale_rotation_translation().0)
                                .unwrap_or(Vec3::ONE)
                        } else {
                            Vec3::ONE
                        },
                    velocity: piece_vel,
                    delta_rot_3d: Vec3::from_array(m.delta_rot_3d),
                    delta_rot_local: m.delta_rot_local,
                    buoyancy: m.buoyancy,
                    drag: m.drag,
                    animated_position: None,
                    animated_scale: None,
                    animated_rotation: None,
                    animated_full_rotation_deg: None,
                    base_rot: piece_tf.rotation,
                    fade_in: model_fade_in.clone(),
                    fade_out: model_fade_out.clone(),
                    color: m.color.clone(),
                    tint: fx_only_projector
                        .as_ref()
                        .map(|p| {
                            let pc = p.color.sample(0.25);
                            [
                                (pc[0].max(0.15) * 2.5).min(4.0),
                                (pc[1].max(0.15) * 2.5).min(4.0),
                                (pc[2].max(0.15) * 2.5).min(4.0),
                                pc[3].clamp(0.6, 1.0),
                            ]
                        })
                        .unwrap_or(m.tint),
                    u_scroll: if fx_only_projector.is_some() && m.uv_scroll == [0.0, 0.0] {
                        0.35
                    } else {
                        m.uv_scroll[0]
                    },
                    v_scroll: if fx_only_projector.is_some() && m.uv_scroll == [0.0, 0.0] {
                        0.25
                    } else {
                        m.uv_scroll[1]
                    },
                    u_tile: 1.0,
                    v_tile: 1.0,
                    is_opaque: primary_opaque,
                    additive: primary_additive,
                    material: Some(primary_mat.clone()),
                    decal_material: None,
                    batched_mesh: if distortion_mat.is_none()
                        && mesh_list.len() == 1
                        && parent_ent.is_none()
                    {
                        Some(mesh_list[0].1.clone())
                    } else {
                        None
                    },
                },
            ))
            .id();
        if let Some(parent) = parent_ent {
            try_add_child(commands, parent, root);
        }
        if m.ignore_external_projectors {
            commands.entity(root).insert(IgnoreExternalProjectors);
        }
        if let Some(tr) = &m.transformer {
            inst.transformers.push(ActiveTransformer {
                entity: root,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
        if !(distortion_mat.is_none() && mesh_list.len() == 1 && parent_ent.is_none()) {
            let mut animated_extra_slots: HashSet<String> = HashSet::new();
            for (mat_name, mesh) in &mesh_list {
                if let Some(ref dmat) = distortion_mat {
                    let child = commands
                        .spawn((
                            Mesh3d(mesh.clone()),
                            MeshMaterial3d(dmat.clone()),
                            Transform::IDENTITY,
                            NotShadowCaster,
                        ))
                        .id();
                    try_add_child(commands, root, child);
                    continue;
                }
                let mat_key = mat_name.trim().to_ascii_lowercase();
                let chosen = if fx_only_projector.is_none() {
                    slot_mats
                        .iter()
                        .find(|(k, _)| *k == mat_key)
                        .and_then(|(_, s)| s.as_ref())
                } else {
                    None
                };
                let child_mat = chosen
                    .map(|(h, _, _, _, _)| h.clone())
                    .unwrap_or_else(|| primary_mat.clone());
                let mut child_cmd = commands.spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(child_mat.clone()),
                    Transform::IDENTITY,
                ));
                if !(m.cast_shadows && primary_opaque) {
                    child_cmd.insert(NotShadowCaster);
                }
                if burst_idx == 0
                    && let Some((_, tint, uv_scroll, is_opaque, additive)) = chosen
                    && animated_extra_slots.insert(mat_key)
                {
                    child_cmd.insert(FxTimedMesh {
                        age: 0.0,
                        delay: 0.0,
                        duration: m.duration,
                        base_pos: Vec3::ZERO,
                        base_scale: Vec3::ONE,
                        velocity: Vec3::ZERO,
                        delta_rot_3d: Vec3::ZERO,
                        delta_rot_local: true,
                        buoyancy: 0.0,
                        drag: 0.0,
                        animated_position: None,
                        animated_scale: None,
                        animated_rotation: None,
                        animated_full_rotation_deg: None,
                        base_rot: Quat::IDENTITY,
                        fade_in: model_fade_in.clone(),
                        fade_out: model_fade_out.clone(),
                        color: m.color.clone(),
                        tint: *tint,
                        u_scroll: uv_scroll[0],
                        v_scroll: uv_scroll[1],
                        u_tile: 1.0,
                        v_tile: 1.0,
                        is_opaque: *is_opaque,
                        additive: *additive,
                        material: Some(child_mat),
                        decal_material: None,
                        batched_mesh: None,
                    });
                }
                let child = child_cmd.id();
                try_add_child(commands, root, child);
            }
        }
        inst.owned.push(root);
        if burst_idx == 0 && !m.name.is_empty() {
            let key = m.name.to_ascii_lowercase();
            inst.nodes.insert(key.clone(), root);
            inst.node_world
                .insert(key.clone(), (world_pos, world_rot, false));
            inst.node_materials.insert(key, primary_mat.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_emitter_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    e: &ResolvedEmitter,
    quad: &Handle<Mesh>,
    cam_pos: Option<Vec3>,
    install: Option<&SharedInstall>,
    cache: &mut FxTextureCache,
    particle_batches: &mut FxParticleBatches,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    soft_materials: &mut Assets<SoftParticleMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &FxId, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
    children: &Query<&Children>,
    blades: &Query<&crate::driven::SaberBlade>,
) {
    if !e.name.is_empty() {
        inst.events.push(FxEvent::Started(e.name.clone()));
    }
    if e.do_trail
        && let Some((_, Some(joint), caster_entity, _)) = find_attach(
            e.attach_target,
            &e.attach_bone,
            inst.caster,
            inst.target,
            bodies,
            places,
        )
    {
        let want_second_blade = e.attach_bone.to_ascii_lowercase().contains("saber_02")
            || e.attach_bone.to_ascii_lowercase().contains("saber02");
        let blade_list: Vec<Entity> = children
            .iter_descendants(joint)
            .filter(|&child| blades.contains(child))
            .collect();
        let blade_entity = if want_second_blade && blade_list.len() >= 2 {
            Some(blade_list[1])
        } else {
            blade_list.first().copied()
        };
        let (follow, is_blade, blade_color) = match blade_entity {
            Some(b) => {
                let c = blades.get(b).map(|sb| sb.color).unwrap_or([0.5, 0.85, 1.0]);
                (b, true, c)
            }
            None => {
                let fallback_c = children
                    .iter_descendants(caster_entity)
                    .find_map(|c| blades.get(c).ok().map(|sb| sb.color))
                    .unwrap_or([1.0, 1.0, 1.0]);
                (joint, false, fallback_c)
            }
        };
        let chosen_trail_tex = if !e.weapon_color_trail_textures.is_empty() {
            let bucket = classify_weapon_color(blade_color);
            e.weapon_color_trail_textures
                .iter()
                .find(|(k, _)| k == bucket)
                .or_else(|| e.weapon_color_trail_textures.first())
                .map(|(_, p)| p.as_str())
                .or(e.trail_texture.as_deref())
        } else {
            e.trail_texture.as_deref()
        };
        if let Some(tex) = cache.texture_opt(chosen_trail_tex, None, install, images) {
            let tc = e.trail_color;
            let tt = e.trail_color_tail;
            let use_blade_tint = is_blade || is_weapon_bone(&e.attach_bone);
            let head_color = [
                if use_blade_tint {
                    tc[0] * blade_color[0]
                } else {
                    tc[0]
                },
                if use_blade_tint {
                    tc[1] * blade_color[1]
                } else {
                    tc[1]
                },
                if use_blade_tint {
                    tc[2] * blade_color[2]
                } else {
                    tc[2]
                },
                tc[3].clamp(0.0, 1.0),
            ];
            let tail_color = [
                if use_blade_tint {
                    tt[0] * blade_color[0]
                } else {
                    tt[0]
                },
                if use_blade_tint {
                    tt[1] * blade_color[1]
                } else {
                    tt[1]
                },
                if use_blade_tint {
                    tt[2] * blade_color[2]
                } else {
                    tt[2]
                },
                tt[3].clamp(0.0, 1.0),
            ];
            let trail_ent = commands
                .spawn((
                    Transform::IDENTITY,
                    NotShadowCaster,
                    FxTrail {
                        age: 0.0,
                        max_duration: 1.2,
                        min_duration: 0.25,
                        decay: e.trail_decay,
                        add_rate: e.trail_add_rate,
                        add_accum: 0.0,
                        width: e.trail_width,
                        secondary_width: if e.do_secondary_trail && !is_blade {
                            e.secondary_trail_width
                        } else {
                            0.0
                        },
                        vertex1: e.trail_vertex1,
                        vertex2: e.trail_vertex2,
                        secondary_vertex1: if e.do_secondary_trail && !is_blade {
                            e.secondary_trail_vertex1
                        } else {
                            None
                        },
                        secondary_vertex2: if e.do_secondary_trail && !is_blade {
                            e.secondary_trail_vertex2
                        } else {
                            None
                        },
                        caster: caster_entity,
                        follow,
                        is_blade,
                        head_color,
                        tail_color,
                        texture: Some(tex),
                        samples: Vec::new(),
                        secondary_samples: Vec::new(),
                    },
                ))
                .id();
            inst.owned.push(trail_ent);
            if is_blade || e.texture.is_none() {
                return;
            }
        }
    }
    if (e.attach_bone.eq_ignore_ascii_case("fx_saber_01") || e.attach_bone.contains("fx_saber_02"))
        && e.lifespan >= 10.0
        && e.group_timeout <= 0.0
    {
        return;
    }
    let blade_rgb =
        if !e.weapon_color_textures.is_empty() || !e.weapon_color_texture_nums.is_empty() {
            bodies
                .iter()
                .find(|(_, b, _, _)| b.0 == inst.owner_caster)
                .and_then(|(body_ent, _, _, _)| {
                    children
                        .iter_descendants(body_ent)
                        .find_map(|c| blades.get(c).ok().map(|sb| sb.color))
                })
        } else {
            None
        };
    let (resolved_tex_path, mut weapon_tint) = resolve_emitter_texture_and_tint(e, blade_rgb);
    if e.use_lighting && (e.light_multiplier - 1.0).abs() > 1e-3 {
        let lm = e.light_multiplier.clamp(0.1, 4.0);
        weapon_tint = [
            weapon_tint[0] * lm,
            weapon_tint[1] * lm,
            weapon_tint[2] * lm,
        ];
    }
    let eff_texture_number = blade_rgb
        .and_then(|rgb| {
            let bucket = classify_weapon_color(rgb);
            e.weapon_color_texture_nums
                .iter()
                .find(|(k, _)| k == bucket)
                .map(|(_, n)| *n)
        })
        .unwrap_or(e.texture_number);
    if resolved_tex_path.is_some_and(|t| t.ends_with("/black.dds")) {
        return;
    }
    let gpu_mask_tex = if e.texture2_atlassed && e.mask_texture.is_some() {
        cache.texture_opt(e.mask_texture.as_deref(), None, install, images)
    } else {
        None
    };
    let tex = if e.mask_texture.is_some() && e.hue_ramp.is_none() && gpu_mask_tex.is_none() {
        cache.texture_masked(
            resolved_tex_path,
            e.mask_texture.as_deref(),
            install,
            images,
        )
    } else {
        // Pass `None` for hue_ramp so the GPU 3-stop hue ramp in `soft_particle.wgsl`
        // evaluates the exact (0.33, 0.34, 0.33) luminance curve directly on the GPU.
        cache.texture_opt(resolved_tex_path, None, install, images)
    };
    let parent_ent = e
        .attach_to_node
        .as_deref()
        .and_then(|n| inst.nodes.get(&n.to_ascii_lowercase()).copied());

    let (pos, follow_ent, body_rot, offset_vec) = if let Some(parent_name) =
        e.attach_to_node.as_deref()
        && let Some((ppos, prot)) = resolve_node_world(inst, parent_name, places)
    {
        (
            ppos,
            parent_ent,
            prot,
            prot * Vec3::from_array(e.local_offset),
        )
    } else if let Some(anchor) = inst.anchor_override {
        (anchor, None, Quat::IDENTITY, Vec3::from_array(e.offset))
    } else if let Some(gp) = inst.use_ground_pos(e.attach_target, &e.attach_bone) {
        (gp, None, Quat::IDENTITY, Vec3::from_array(e.offset))
    } else {
        let Some((pos, follow_ent, _, body_rot)) = find_attach(
            e.attach_target,
            &e.attach_bone,
            inst.caster,
            inst.target,
            bodies,
            places,
        ) else {
            return;
        };
        (
            pos,
            follow_ent,
            body_rot,
            body_rot * Vec3::from_array(e.offset),
        )
    };

    let base_rot = body_rot * rot_deg_yxz(e.rotation);
    let Some(tex) = tex else {
        // Textureless locator/dummy emitters (e.g. `dummy_dustrotate_01`,
        // `DecalLocatorDummy`) still act as parent transform anchors and
        // receive transformer animations for child emitters and projectors.
        let world_pos = pos + offset_vec;
        let local_tf = if let Some(parent) = parent_ent
            && let Ok(pxf) = places.get(parent)
        {
            let (_, prot, ppos) = pxf.to_scale_rotation_translation();
            let inv = prot.inverse();
            Transform::from_translation(inv * (world_pos - ppos)).with_rotation(inv * base_rot)
        } else {
            Transform::from_translation(world_pos).with_rotation(base_rot)
        };
        let ent = commands.spawn((local_tf, Visibility::Visible, FxNode)).id();
        if let Some(parent) = parent_ent {
            try_add_child(commands, parent, ent);
        }
        inst.owned.push(ent);
        if !e.name.is_empty() {
            let key = e.name.to_ascii_lowercase();
            inst.nodes.insert(key.clone(), ent);
            inst.node_world.insert(key, (world_pos, base_rot, false));
            inst.events.push(FxEvent::Started(e.name.clone()));
        }
        return;
    };

    let follow = if e.link_children || parent_ent.is_some() {
        follow_ent
    } else {
        None
    };
    let is_continuous = e.emit_frequency >= 0.0 && e.emit_frequency < 1.5;
    let c0 = e.color.sample(0.0);
    let (alpha_mode, blend_tag) =
        particle_alpha_mode(e.source_blend, e.dest_blend, e.additive, e.src_one);
    let bloom_gain = bloom_hdr_weight(e.bloom_mode, true);
    let uv_transform = flipbook_uv(
        e.grid,
        eff_texture_number,
        e.start_frame,
        e.frame_move_dir,
        e.anim_speed,
        0.0,
        0.0,
    );
    let body_scale = if e.use_body_type_scale {
        bodies
            .iter()
            .find(|(_, b, _, _)| {
                b.0 == match e.attach_target {
                    AttachTarget::Target => inst.target.unwrap_or(inst.caster),
                    AttachTarget::Caster => inst.caster,
                }
            })
            .map(|(_, _, _, xf)| xf.to_scale_rotation_translation().0)
            .unwrap_or(Vec3::ONE)
    } else {
        Vec3::ONE
    };
    let s0 = e.size.sample(0.0).max(0.01);
    let group_scale_vec = if e.use_group_scale {
        parent_ent
            .and_then(|pe| places.get(pe).ok())
            .map(|pxf| pxf.to_scale_rotation_translation().0)
            .unwrap_or(Vec3::ONE)
    } else {
        Vec3::ONE
    };
    let w0 = (e.x_scale.sample(0.0).max(0.01)
        * s0
        * 10.0
        * e.scale[0]
        * body_scale.x
        * group_scale_vec.x)
        .clamp(0.01, 8192.0);
    let h0 = (e.y_scale.sample(0.0).max(0.01)
        * s0
        * 10.0
        * e.scale[1]
        * body_scale.y
        * group_scale_vec.y)
        .clamp(0.01, 8192.0);
    let weapon_tint = if e.wind_color_variation > 1e-4 {
        let wv = (1.0 - e.wind_color_variation.clamp(0.0, 0.5) * 0.2).clamp(0.5, 1.0);
        [
            weapon_tint[0] * wv,
            weapon_tint[1] * wv,
            weapon_tint[2] * wv,
        ]
    } else {
        weapon_tint
    };
    let offset_scale = if e.offset_scale_influence > 1e-4 {
        let bs = if e.uniform_offset_scale {
            Vec3::splat((body_scale.x + body_scale.y + body_scale.z) / 3.0)
        } else {
            body_scale
        };
        Vec3::ONE.lerp(bs, e.offset_scale_influence.clamp(0.0, 1.0))
    } else {
        Vec3::ONE
    };
    let raw_local_offset = if e.attach_to_node.is_some() {
        Vec3::from_array(e.local_offset)
    } else {
        Vec3::from_array(e.offset)
    } * offset_scale;
    let offset_vec = offset_vec * offset_scale;
    let death_tex = cache.texture_opt(e.death_burst_texture.as_deref(), None, install, images);
    let attractor_pos = pos + offset_vec + body_rot * Vec3::from_array(e.attractor_position);
    let chase_target = if e.use_chase_target {
        find_attach(
            AttachTarget::Target,
            "vfx_aim01",
            inst.caster,
            inst.target,
            bodies,
            places,
        )
        .map(|(_, joint, body, _)| joint.unwrap_or(body))
    } else {
        None
    };
    let emit_seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let count = (e.count_range.sample(fx_hash_f32(emit_seed, 0)).round() as u32).clamp(1, 24);
    let ground_y = inst
        .ground_pos
        .map(|g| g.y)
        .or_else(|| {
            find_attach(
                e.attach_target,
                "root",
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(rp, _, _, _)| rp.y)
        })
        .unwrap_or(pos.y - 1.0);
    let mat_depth_bias = ((if e.soft_particle_depth > 0.0 {
        0.02
    } else {
        0.0
    }) + ((e.depth_bias - 1.0).max(0.0) * 0.005)
        + (e.draw_order.clamp(-10, 10) as f32) * 0.0002)
        .clamp(0.0, 0.05);
    let mat_cull = if e.back_face {
        None
    } else {
        Some(bevy::render::render_resource::Face::Back)
    };
    // The hue ramp is applied in `soft_particle.wgsl` only.
    let needs_soft_ext = e.soft_particle_depth > 0.0
        || e.blur_factor > 0.01
        || e.normal_curvature > 0.01
        || e.reflect
        || gpu_mask_tex.is_some()
        || e.hue_ramp.is_some();
    let batched_death_burst = death_tex.as_ref().map(|dt| DeathBurst {
        texture: dt.clone(),
        quad: quad.clone(),
        additive: e.death_burst_additive,
        lifespan: e.death_burst_lifespan,
        scale: e.death_burst_scale,
        color: e.death_burst_color,
    });
    let can_batch_style = !needs_soft_ext && (e.additive || !e.use_lighting);
    let batched_style = if can_batch_style {
        Some(Arc::new(BatchedParticleStyle::from_emitter(
            e,
            weapon_tint,
            body_scale,
            batched_death_burst,
        )))
    } else {
        None
    };
    let count = if count == 0 && e.number_to_plant > 0 {
        e.number_to_plant.min(64)
    } else if e.suppression > 1e-3 && count > 1 {
        ((count as f32) * (1.0 - e.suppression.clamp(0.0, 0.95)))
            .round()
            .max(1.0) as u32
    } else {
        count
    };
    let use_batched_burst = batched_style.is_some() && !e.hide_on_stop;
    for i in 0..count {
        let p_seed = emit_seed.wrapping_add(i.wrapping_mul(2654435761));
        let p_rot = e.initial_rot_2d_range.sample(fx_hash_f32(p_seed, 1));
        let p_drot = e.delta_rot_2d_range.sample(fx_hash_f32(p_seed, 2));
        let mut p_life = e.lifespan_range.sample(fx_hash_f32(p_seed, 3));
        if e.group_timeout > 0.0 {
            p_life = p_life.min(e.group_timeout.max(0.05));
        }
        p_life = p_life.clamp(0.01, 30.0);
        let p_speed = e.initial_speed_range.sample(fx_hash_f32(p_seed, 4));
        let p_traj = Vec3::new(
            e.trajectory_range[0].sample(fx_hash_f32(p_seed, 5)),
            e.trajectory_range[1].sample(fx_hash_f32(p_seed, 6)),
            e.trajectory_range[2].sample(fx_hash_f32(p_seed, 7)),
        );
        let (spread, shape_vel) = shape_offset_and_vel(
            e.shape,
            e.emitter_radius,
            e.within_radius,
            e.capsule_pos_z_radius,
            e.capsule_neg_z_radius,
            e.capsule_dome_amount,
            e.shell_thickness,
            e.spray_angle,
            p_speed,
            i,
            count,
        );
        let spawn_traj = e
            .trajectory_curve
            .as_ref()
            .map(|tc| Vec3::from_array(tc.sample(0.0)) * 10.0)
            .unwrap_or(p_traj);
        let init_vel = body_rot * (spawn_traj + shape_vel);
        let sub_step = if e.sub_frame_dist && count > 1 {
            init_vel * (i as f32 / count as f32) * 0.016
        } else {
            Vec3::ZERO
        };
        let world_pos = pos + offset_vec + body_rot * spread + sub_step;
        let init_age = if e.run_up && count > 1 {
            (i as f32 / count as f32) * p_life * 0.5
        } else {
            0.0
        };
        let mut tf = Transform::from_translation(world_pos).with_scale(Vec3::new(w0, h0, 1.0));
        if e.align_to_normal && spread.length_squared() > 1e-4 {
            let n = (body_rot * spread).normalize_or_zero();
            tf.look_to(-n, Vec3::Y);
            tf.rotate_local_z(p_rot);
        } else {
            tf.rotation = crate::fx_eval::eval_billboard_rotation(
                world_pos,
                init_vel,
                base_rot,
                p_rot,
                e.lock_rotation,
                e.lie_flat,
                e.orientation,
                e.align_to_trajectory,
                cam_pos,
                None,
            );
        }
        let particle_start_frame = if e.random_start_frame {
            (i.wrapping_mul(7).wrapping_add(3) % (e.grid[0].max(1) * e.grid[1].max(1))) as f32
        } else {
            e.start_frame
        };
        if use_batched_burst && let Some(style) = &batched_style {
            let batch_hue = e.hue_ramp.as_ref().map(curve_to_four_hue_stops);
            let batch_lit = if e.use_lighting && !e.additive {
                e.light_multiplier.clamp(0.25, 4.0)
            } else {
                0.0
            };
            particle_batches.push(
                &tex,
                alpha_mode,
                blend_tag,
                !e.back_face,
                e.fog_enabled,
                mat_depth_bias,
                e.soft_particle_depth,
                e.soft_particle_sharpness,
                bloom_gain,
                batch_hue,
                batch_lit,
                BatchedParticle {
                    style: Arc::clone(style),
                    pos: tf.translation,
                    rot: tf.rotation,
                    scale: Vec2::new(w0, h0),
                    age: init_age,
                    lifespan: p_life,
                    emitter_age: 0.0,
                    emitter_duration: e.group_timeout.max(e.lifespan).max(0.1),
                    velocity: init_vel,
                    buoyancy_vel: 0.0,
                    init_size: e.size.sample(0.0).max(0.01),
                    init_x_scale: e.x_scale.sample(0.0).max(0.01),
                    init_y_scale: e.y_scale.sample(0.0).max(0.01),
                    attractor_pos,
                    chase_target,
                    follow,
                    follow_offset: offset_vec + body_rot * spread,
                    follow_disp: Vec3::ZERO,
                    base_rot,
                    rot_2d: p_rot,
                    delta_rot_2d: p_drot,
                    pivot_applied: Vec3::ZERO,
                    start_frame: particle_start_frame,
                    ground_y,
                },
                commands,
                meshes,
                soft_materials,
            );
            continue;
        }
        let init_fade = if e.additive {
            c0[3].clamp(0.0, 1.0)
        } else {
            1.0
        };
        let base_mat = StandardMaterial {
            base_color: Color::srgba(
                c0[0] * weapon_tint[0] * e.bloom_boost * init_fade,
                c0[1] * weapon_tint[1] * e.bloom_boost * init_fade,
                c0[2] * weapon_tint[2] * e.bloom_boost * init_fade,
                if e.additive { 1.0 } else { c0[3] },
            ),
            base_color_texture: Some(tex.clone()),
            emissive: LinearRgba::BLACK,
            uv_transform,
            unlit: e.additive || !e.use_lighting,
            fog_enabled: e.fog_enabled,
            alpha_mode,
            depth_bias: mat_depth_bias,
            cull_mode: mat_cull,
            ..default()
        };
        let bb_mat = if needs_soft_ext {
            let mask_scale =
                Vec2::new(1.0 / e.grid[0].max(1) as f32, 1.0 / e.grid[1].max(1) as f32);
            BillboardMat::Soft(soft_materials.add(SoftParticleMaterial {
                base: base_mat,
                extension: {
                    let (use_hue, hue0, hue1, hue2, hue3) = match e.hue_ramp.as_ref() {
                        Some(ramp) => {
                            let (h0, h1, h2, h3) = curve_to_four_hue_stops(ramp);
                            (1u32, h0, h1, h2, h3)
                        }
                        None => (
                            0u32,
                            Vec4::new(0.0, 0.0, 0.0, 0.0),
                            Vec4::new(0.5, 0.5, 0.5, 0.5),
                            Vec4::new(1.0, 1.0, 1.0, 1.0),
                            Vec4::ZERO,
                        ),
                    };
                    let mask_mode = if gpu_mask_tex.is_some() {
                        if e.alpha_test_ref.is_some() {
                            2u32
                        } else {
                            1u32
                        }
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
                        hue3,
                        use_hue_ramp: use_hue,
                        bloom_gain,
                        erode_threshold: init_erode,
                        lit_intensity,
                        mask_texture: gpu_mask_tex.clone(),
                    }
                },
            }))
        } else {
            BillboardMat::Standard(materials.add(base_mat))
        };
        let mut ent = commands.spawn((
            Mesh3d(quad.clone()),
            tf,
            Visibility::Visible,
            NotShadowCaster,
            FxBillboard {
                age: init_age,
                delay: 0.0,
                lifespan: p_life,
                velocity: init_vel,
                buoyancy_vel: 0.0,
                buoyancy_curve: e.buoyancy_curve.clone(),
                drag_curve: e.drag_curve.clone(),
                attractor_pos,
                attractor_strength: e.attractor_strength,
                collide_with_attractor: e.collide_with_attractor,
                chase_target,
                death_burst: death_tex.as_ref().map(|dt| DeathBurst {
                    texture: dt.clone(),
                    quad: quad.clone(),
                    additive: e.death_burst_additive,
                    lifespan: e.death_burst_lifespan,
                    scale: e.death_burst_scale,
                    color: e.death_burst_color,
                }),
                follow,
                follow_offset: offset_vec + body_rot * spread,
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
                emitter_age: 0.0,
                emitter_duration: e.group_timeout.max(e.lifespan).max(0.1),
                wind_multiplier: e.wind_multiplier,
                orientation: e.orientation,
                align_to_trajectory: e.align_to_trajectory,
                rot_2d: p_rot,
                delta_rot_2d: p_drot,
                u_pivot: e.u_pivot_offset,
                v_pivot: e.v_pivot_offset,
                u_pivot_curve: e.u_pivot_curve.clone(),
                v_pivot_curve: e.v_pivot_curve.clone(),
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
                tint: weapon_tint,
                bloom_boost: e.bloom_boost,
                motion: e.motion.clone(),
                grid: e.grid,
                texture_number: eff_texture_number,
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
                ground_y,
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
        let ent_id = ent.id();
        if e.hide_on_stop {
            inst.owned.push(ent_id);
        }
        if i == 0
            && let Some(tr) = &e.transformer
        {
            inst.transformers.push(ActiveTransformer {
                entity: ent_id,
                tr: tr.clone(),
                age: 0.0,
                last_cycle: 0,
                base_pos: Vec3::ZERO,
                base_rot: Quat::IDENTITY,
                base_scale: Vec3::ONE,
                initialized: false,
            });
        }
    }
    if is_continuous {
        let emit_dur = if let Some((chan_dur, chan_int)) = inst.channel {
            if inst.on_hit {
                chan_int.clamp(0.4, 4.0)
            } else {
                chan_dur.clamp(0.5, 16.0)
            }
        } else if e.group_timeout > 0.0 {
            e.group_timeout.clamp(0.2, 2.0)
        } else {
            1.0
        };
        let interval = (e.emit_frequency.max(0.033) * e.update_rate_mult).clamp(0.033, 1.5);
        let caster_entity = bodies
            .iter()
            .find(|(_, b, _, _)| b.0 == inst.caster)
            .map(|(ent, _, _, _)| ent);
        let ce_ent = commands
            .spawn(FxContinuousEmitter {
                caster_id: inst.owner_caster,
                caster_entity,
                ability: inst.ability,
                is_channel: inst.channel.is_some(),
                age: 0.0,
                duration: emit_dur,
                interval,
                accum: 0.0,
                emitter: e.clone(),
                follow,
                chase_target,
                link_children: e.link_children,
                tint: weapon_tint,
                base_pos: pos,
                last_origin: Some(pos),
                ground_y,
                body_rot,
                local_offset_vec: raw_local_offset,
                texture: tex,
                death_tex,
                gpu_mask_tex,
                batched_style,
                quad: quad.clone(),
                emitted_total: count,
                seq: count,
            })
            .id();
        inst.owned.push(ce_ent);
        if !e.name.is_empty() {
            inst.nodes.insert(e.name.to_ascii_lowercase(), ce_ent);
        }
    }
}

pub(super) fn spawn_sub_fx_spawner(
    commands: &mut Commands,
    inst: &mut FxInstance,
    sp: &ResolvedSubFxSpawner,
    bodies: &Query<(Entity, &FxId, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    if !sp.name.is_empty() {
        inst.events.push(FxEvent::Started(sp.name.clone()));
    }
    let center = if let Some(parent_name) = sp.attach_to_node.as_deref()
        && let Some((pp, _)) = resolve_node_world(inst, parent_name, places)
    {
        pp
    } else if let Some(gp) = inst.ground_pos
        && inst.target.is_none()
        && sp.attach_target == AttachTarget::Target
    {
        gp
    } else if let Some((pos, _, _, _)) = find_attach(
        sp.attach_target,
        inst.effective_bone(sp.attach_target, &sp.attach_bone),
        inst.caster,
        inst.target,
        bodies,
        places,
    ) {
        pos
    } else {
        return;
    };
    let sub_fx = Arc::new((*sp.sub_fx).clone());
    let first_seq = CAST_COUNTER.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
    for k in 0..2u32 {
        let spot = random_in_radius(center, sp.radius, first_seq.wrapping_add(k));
        spawn_sub_fx_instance(
            commands,
            sub_fx.clone(),
            inst.owner_caster,
            inst.target,
            inst.ability,
            spot,
        );
    }
    let is_continuous = sp.emit_frequency > 0.0 && sp.emit_frequency < 1.5;
    if is_continuous {
        let duration = if let Some((chan_dur, _)) = inst.channel {
            chan_dur.clamp(0.5, 16.0)
        } else if sp.group_timeout > 0.0 {
            sp.group_timeout.clamp(0.5, 6.0)
        } else {
            2.5
        };
        let ent = commands
            .spawn(FxSubSpawner {
                caster_id: inst.owner_caster,
                target: inst.target,
                ability: inst.ability,
                is_channel: inst.channel.is_some(),
                age: 0.0,
                duration,
                interval: sp.emit_frequency.clamp(0.08, 2.0),
                accum: 0.0,
                center,
                radius: sp.radius,
                sub_fx,
                seq: first_seq.wrapping_add(2),
            })
            .id();
        inst.owned.push(ent);
        if !sp.name.is_empty() {
            inst.nodes.insert(sp.name.to_ascii_lowercase(), ent);
        }
    }
}
