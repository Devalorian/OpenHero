use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use fmt_swtor::fxspec::Curve;
use play::EntityId;
use swtor_world::fx::{AttachTarget, FxTrigger, ResolvedLightning};
use viewer::state::SharedInstall;

use crate::{Body, SkinnedBody};
use super::*;

pub(super) type LightningStripData = (
    Vec<[f32; 3]>,
    Vec<[f32; 3]>,
    Vec<[f32; 2]>,
    Vec<[f32; 4]>,
    Vec<u32>,
);

#[allow(clippy::too_many_arguments)]
pub(super) fn build_lightning_strip_data(
    from: Vec3,
    to: Vec3,
    cam_pos: Option<Vec3>,
    width: f32,
    width_shape: Option<&Curve<f32>>,
    tile_dist: f32,
    envelope_min_radius: f32,
    envelope_max_radius: f32,
    envelope_length: f32,
    envelope_shape: Option<&Curve<f32>>,
    cpoint_tension: f32,
    envelope_width_amt: f32,
    envelope_height_amt: f32,
    envelope_depth_amt: f32,
    tessellation_dist: f32,
    cpoint_spacing: f32,
    rise_offset: f32,
    travel_offset: f32,
    sim_influence: Option<&Curve<f32>>,
    rotate_angle: f32,
    random_width_percent: f32,
    length_color: Option<&Curve<[f32; 4]>>,
    color_ramp_start: f32,
    color_range: f32,
    uv_v_offset: f32,
    tint: [f32; 4],
    seed: u32,
) -> LightningStripData {
    let span = to - from;
    let len = span.length().max(0.05);
    let step_len = cpoint_spacing.min(tessellation_dist.max(0.2)).max(0.18);
    let segs: usize = ((len / step_len).round() as usize).clamp(8, 48);
    let dir = span / len;
    let base_side = if dir.y.abs() < 0.9 {
        dir.cross(Vec3::Y).normalize_or_zero()
    } else {
        dir.cross(Vec3::X).normalize_or_zero()
    };
    let base_up = base_side.cross(dir).normalize_or_zero();
    let (sr, cr) = rotate_angle.sin_cos();
    let side = base_side * cr + base_up * sr;
    let up = -base_side * sr + base_up * cr;
    let base_jitter = if envelope_max_radius > 0.01 {
        (envelope_max_radius * 0.45).clamp(0.04, 0.75)
    } else {
        (len * 0.05).clamp(0.04, 0.35)
    };
    let min_jitter = (envelope_min_radius * 0.45).clamp(0.0, base_jitter);
    let rand_w = 1.0 + (fx_hash_f32(seed, 31) * 2.0 - 1.0) * random_width_percent;
    let base_half_w = (width * rand_w).clamp(0.02, 0.28);
    let v_tiles = if tile_dist > 0.01 {
        (len / tile_dist.max(0.5)).clamp(1.0, 12.0)
    } else {
        (len / 2.0).clamp(1.0, 12.0)
    };

    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let u = i as f32 / segs as f32;
        let mut p = from.lerp(to, u);
        if i > 0 && i < segs {
            let u_env = if envelope_length > 0.01 {
                (u * len / envelope_length).clamp(0.0, 1.0)
            } else {
                u
            };
            let env_mult = envelope_shape
                .map(|c| c.sample(u_env).clamp(0.0, 2.0))
                .unwrap_or_else(|| (u * std::f32::consts::PI).sin());
            let sim_mult = sim_influence
                .map(|c| c.sample(u).clamp(0.0, 2.0))
                .unwrap_or(1.0);
            let jitter_amp = (min_jitter + (base_jitter - min_jitter) * env_mult).clamp(0.0, 0.85);
            let h1 = ((seed.wrapping_mul(2654435761) ^ (i as u32 * 374761393)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let h2 = ((seed.wrapping_mul(2246822519) ^ (i as u32 * 668265263)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let h3 = ((seed.wrapping_mul(3266489917) ^ (i as u32 * 2246822519)) as f32 / u32::MAX as f32) * 2.0 - 1.0;
            p += side * (h1 * jitter_amp * envelope_width_amt)
                + up * (h2 * jitter_amp * envelope_height_amt + rise_offset * env_mult * sim_mult)
                + dir * ((h3 * jitter_amp * 0.35 * envelope_depth_amt) + travel_offset * env_mult * sim_mult);
        }
        pts.push(p);
    }
    if cpoint_tension > 0.05 && pts.len() >= 4 {
        let smooth = (cpoint_tension / (1.0 + cpoint_tension)).clamp(0.0, 0.65);
        let orig = pts.clone();
        for i in 1..(pts.len() - 1) {
            let avg = (orig[i - 1] + orig[i + 1]) * 0.5;
            pts[i] = orig[i].lerp(avg, smooth * 0.5);
        }
    }

    let mut positions = Vec::with_capacity((segs + 1) * 2);
    let mut normals = Vec::with_capacity((segs + 1) * 2);
    let mut uvs = Vec::with_capacity((segs + 1) * 2);
    let mut colors = Vec::with_capacity((segs + 1) * 2);
    let mut indices = Vec::with_capacity(segs * 6);

    // Camera-facing billboarded lightning ribbon so arcs stay crisp with no X-plane seam.
    for (i, &p) in pts.iter().enumerate() {
        let u = i as f32 / segs as f32;
        let tangent = if i == 0 {
            (pts[1] - pts[0]).normalize_or_zero()
        } else if i == segs {
            (pts[segs] - pts[segs - 1]).normalize_or_zero()
        } else {
            (pts[i + 1] - pts[i - 1]).normalize_or_zero()
        };
        let to_cam = cam_pos
            .map(|c| (c - p).normalize_or_zero())
            .unwrap_or(Vec3::Y);
        let axis = tangent.cross(to_cam).normalize_or_zero();
        let axis = if axis.length_squared() > 1e-4 {
            axis
        } else {
            side
        };
        let shape_mult = width_shape
            .map(|c| c.sample(u).clamp(0.1, 2.5))
            .unwrap_or(1.0);
        let half_w = (base_half_w * shape_mult).clamp(0.015, 0.32);
        let vc = length_color
            .map(|c| c.sample((color_ramp_start + u * color_range).clamp(0.0, 1.0)))
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        let col = [
            vc[0] * tint[0],
            vc[1] * tint[1],
            vc[2] * tint[2],
            vc[3] * tint[3],
        ];
        positions.push((p - axis * half_w).to_array());
        positions.push((p + axis * half_w).to_array());
        normals.push(to_cam.to_array());
        normals.push(to_cam.to_array());
        uvs.push([0.0, u * v_tiles + uv_v_offset]);
        uvs.push([1.0, u * v_tiles + uv_v_offset]);
        colors.push(col);
        colors.push(col);
    }
    for i in 0..segs as u32 {
        let a = i * 2;
        let b = a + 1;
        let c = a + 2;
        let d = a + 3;
        indices.extend_from_slice(&[a, b, c, b, d, c]);
    }

    (positions, normals, uvs, colors, indices)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_lightning_node(
    commands: &mut Commands,
    inst: &mut FxInstance,
    zap: &ResolvedLightning,
    install: Option<&SharedInstall>,
    cache: &mut FxTextureCache,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) {
    let Some((from, from_entity)) = zap
        .source_node
        .as_deref()
        .and_then(|n| {
            let ent = inst.nodes.get(&n.to_ascii_lowercase()).copied();
            resolve_node_world(inst, n, places).map(|(p, _)| (p, ent))
        })
        .or_else(|| {
            find_attach(
                zap.source_target,
                &zap.source_bone,
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(p, e, _, _)| (p, e))
        })
    else {
        return;
    };
    let same_actor_target = inst.target.is_none() || inst.target == Some(inst.caster);
    let Some((to, to_entity)) = zap
        .dest_node
        .as_deref()
        .and_then(|n| {
            let ent = inst.nodes.get(&n.to_ascii_lowercase()).copied();
            resolve_node_world(inst, n, places).map(|(p, _)| (p, ent))
        })
        .or_else(|| {
            // If an explicit dest_node was named (e.g. a projectile dummy) and
            // is not alive, never fall back to the caster's own feet.
            if zap.dest_node.is_some()
                && (zap.dest_target == AttachTarget::Caster || same_actor_target)
            {
                return None;
            }
            // Avoid tethering a caster-muzzle lightning arc straight down to
            // the caster's own root/feet when self-targeted with no dest bone.
            if zap.source_target == AttachTarget::Caster
                && (zap.dest_target == AttachTarget::Caster || same_actor_target)
                && zap.dest_bone.is_empty()
            {
                return None;
            }
            if zap.dest_target == AttachTarget::Target
                && let Some(gp) = inst.ground_pos
                && inst.target.is_none()
            {
                return Some((gp, None));
            }
            find_attach(
                zap.dest_target,
                &zap.dest_bone,
                inst.caster,
                inst.target,
                bodies,
                places,
            )
            .map(|(p, e, _, _)| (p, e))
        })
    else {
        return;
    };
    if (to - from).length() < 0.05 {
        return;
    }
    let tex = cache.texture_opt(
        zap.texture.as_deref(),
        zap.hue_ramp.as_ref(),
        install,
        images,
    );
    let is_smoke = zap
        .texture
        .as_deref()
        .is_some_and(|t| t.to_ascii_lowercase().contains("/smoke/"));
    let base_c = if zap.hue_ramp.is_some() {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        zap.color.sample(0.5)
    };
    let dyn_c = zap
        .dynamic_color
        .as_ref()
        .map(|dc| dc.sample(0.5))
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
    let c = [
        base_c[0] * dyn_c[0],
        base_c[1] * dyn_c[1],
        base_c[2] * dyn_c[2],
        base_c[3] * dyn_c[3],
    ];
    let mat = if is_smoke {
        materials.add(StandardMaterial {
            base_color: Color::srgba(c[0], c[1], c[2], (c[3] * 0.25).clamp(0.05, 0.35)),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        })
    } else if zap.use_alpha_blend {
        materials.add(StandardMaterial {
            base_color: Color::srgba(c[0], c[1], c[2], c[3]),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            ..default()
        })
    } else {
        let hdr = zap.bloom_boost;
        let fade = c[3].clamp(0.0, 1.0);
        materials.add(StandardMaterial {
            base_color: Color::srgba(
                c[0] * hdr * fade,
                c[1] * hdr * fade,
                c[2] * hdr * fade,
                1.0,
            ),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            ..default()
        })
    };
    let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let width = (zap.width * 0.6).clamp(0.03, 0.22);
    if !zap.name.is_empty()
        && let Some(prev_ent) = inst.nodes.remove(&zap.name.to_ascii_lowercase())
    {
        commands.entity(prev_ent).try_despawn();
    }
    let beam_duration = if let Some((chan_dur, chan_int)) = inst.channel {
        if zap.when_to_start == FxTrigger::OnFxTick {
            (chan_int + 0.08).clamp(0.2, 1.5)
        } else if inst.on_hit {
            (chan_int + 0.1).max(zap.duration)
        } else if inst.spec.master_timeout <= 0.0 {
            chan_dur
        } else {
            zap.duration.max(0.25)
        }
    } else {
        zap.duration.max(0.25)
    };
    let beam_length_color = if zap.hue_ramp.is_none() && zap.color.keys.len() > 1 {
        Some(zap.color.clone())
    } else {
        None
    };
    let linked_light = zap
        .light_name
        .as_deref()
        .and_then(|ln| inst.nodes.get(&ln.to_ascii_lowercase()).copied());
    if let Some(light_ent) = linked_light
        && zap.additional_light_range > 0.1
    {
        let extra = zap.additional_light_range;
        commands.queue(move |world: &mut World| {
            if let Ok(mut e) = world.get_entity_mut(light_ent)
                && let Some(mut pl) = e.get_mut::<PointLight>()
            {
                pl.range = (pl.range + extra).clamp(1.5, 24.0);
            }
        });
    }
    let beam_additive = !is_smoke && !zap.use_alpha_blend;
    let uv_offset = if zap.random_initial_uv {
        fx_hash_f32(seed, 37)
    } else {
        0.0
    };
    let _ = meshes;
    let beam_ent = commands
        .spawn((
            Transform::IDENTITY,
            NotShadowCaster,
            FxNode,
            FxBeam {
                caster_id: inst.owner_caster,
                ability: inst.ability,
                is_channel: inst.channel.is_some(),
                age: 0.0,
                duration: beam_duration,
                jolt_timer: 0.0,
                seed,
                width,
                width_shape: zap.width_shape.clone(),
                tile_dist: zap.tile_dist,
                envelope_min_radius: zap.envelope_min_radius,
                envelope_max_radius: zap.envelope_max_radius,
                envelope_length: zap.envelope_length,
                envelope_shape: zap.envelope_shape.clone(),
                cpoint_tension: zap.cpoint_tension,
                tessellation_dist: zap.tessellation_dist,
                cpoint_spacing: zap.cpoint_spacing,
                cpoint_recreate_time: zap.cpoint_recreate_time,
                cpoint_rise_per_sec: zap.cpoint_rise_per_sec,
                cpoint_rotate_deg_per_sec: zap.cpoint_rotate_deg_per_sec,
                cpoint_travel_dist_per_sec: zap.cpoint_travel_dist_per_sec,
                cpoint_simulation_influence: zap.cpoint_simulation_influence.clone(),
                random_width_percent: zap.random_width_percent,
                eval_random_width_per_frame: zap.eval_random_width_per_frame,
                eval_uv_scroll_per_frame: zap.eval_uv_scroll_per_frame,
                eval_cpoint_rotate_per_frame: zap.eval_cpoint_rotate_per_frame,
                start_delay: 0.0,
                uv_offset,
                animate_texture: zap.animate_texture,
                texture_anim_timer: zap.texture_anim_timer,
                tex_anim_accum: 0.0,
                envelope_width_amt: zap.envelope_width_amt,
                envelope_height_amt: zap.envelope_height_amt,
                envelope_depth_amt: zap.envelope_depth_amt,
                color: beam_length_color.clone(),
                color_ramp_start: zap.color_ramp_start,
                color_range: zap.color_range,
                dynamic_color: zap.dynamic_color.clone(),
                reset_dynamic_color_on_regen: zap.reset_dynamic_color_on_regen,
                dyn_color_age: 0.0,
                hdr_boost: zap.bloom_boost,
                additive: beam_additive,
                linked_light,
                uv_scroll_rate: zap.uv_scroll_rate,
                material: mat.clone(),
                from_entity,
                to_entity,
                from_pos: from,
                to_pos: to,
            },
        ))
        .id();
    inst.owned.push(beam_ent);
    if inst.spec.chained_multi_target
        && let Some(primary_target) = inst.target
    {
        let mut visited: Vec<EntityId> = vec![inst.caster, primary_target];
        let mut prev_pos = to;
        let mut prev_ent = to_entity;
        for hop in 0..3 {
            let next = bodies
                .iter()
                .filter(|(_, b, _, _)| !visited.contains(&b.0))
                .filter_map(|(_, b, _, xf)| {
                    let chest = xf.translation() + Vec3::Y * 1.1;
                    let d = chest.distance(prev_pos);
                    (d > 0.2 && d <= 10.0).then_some((d, b.0))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, next_id)) = next else {
                break;
            };
            visited.push(next_id);
            let Some((next_pos, next_ent, _, _)) = find_attach(
                AttachTarget::Target,
                &zap.dest_bone,
                inst.caster,
                Some(next_id),
                bodies,
                places,
            ) else {
                break;
            };
            let hop_seed = seed.wrapping_add((hop as u32 + 1) * 7919);
            let hop_ent = commands
                .spawn((
                    Transform::IDENTITY,
                    NotShadowCaster,
                    FxBeam {
                        caster_id: inst.owner_caster,
                        ability: inst.ability,
                        is_channel: inst.channel.is_some(),
                        age: 0.0,
                        duration: beam_duration,
                        jolt_timer: 0.0,
                        seed: hop_seed,
                        width,
                        width_shape: zap.width_shape.clone(),
                        tile_dist: zap.tile_dist,
                        envelope_min_radius: zap.envelope_min_radius,
                        envelope_max_radius: zap.envelope_max_radius,
                        envelope_length: zap.envelope_length,
                        envelope_shape: zap.envelope_shape.clone(),
                        cpoint_tension: zap.cpoint_tension,
                        tessellation_dist: zap.tessellation_dist,
                        cpoint_spacing: zap.cpoint_spacing,
                        cpoint_recreate_time: zap.cpoint_recreate_time,
                        cpoint_rise_per_sec: zap.cpoint_rise_per_sec,
                        cpoint_rotate_deg_per_sec: zap.cpoint_rotate_deg_per_sec,
                        cpoint_travel_dist_per_sec: zap.cpoint_travel_dist_per_sec,
                        cpoint_simulation_influence: zap.cpoint_simulation_influence.clone(),
                        random_width_percent: zap.random_width_percent,
                        eval_random_width_per_frame: zap.eval_random_width_per_frame,
                        eval_uv_scroll_per_frame: zap.eval_uv_scroll_per_frame,
                        eval_cpoint_rotate_per_frame: zap.eval_cpoint_rotate_per_frame,
                        start_delay: if inst
                            .spec
                            .master_clone_start_method
                            .eq_ignore_ascii_case("AFTERDELAY")
                            && inst.spec.master_clone_start_delay > 0.0
                        {
                            (hop as f32 + 1.0) * inst.spec.master_clone_start_delay
                        } else {
                            0.0
                        },
                        uv_offset,
                        animate_texture: zap.animate_texture,
                        texture_anim_timer: zap.texture_anim_timer,
                        tex_anim_accum: 0.0,
                        envelope_width_amt: zap.envelope_width_amt,
                        envelope_height_amt: zap.envelope_height_amt,
                        envelope_depth_amt: zap.envelope_depth_amt,
                        color: beam_length_color.clone(),
                        color_ramp_start: zap.color_ramp_start,
                        color_range: zap.color_range,
                        dynamic_color: zap.dynamic_color.clone(),
                        reset_dynamic_color_on_regen: zap.reset_dynamic_color_on_regen,
                        dyn_color_age: 0.0,
                        hdr_boost: zap.bloom_boost,
                        additive: beam_additive,
                        linked_light: None,
                        uv_scroll_rate: zap.uv_scroll_rate,
                        material: mat.clone(),
                        from_entity: prev_ent,
                        to_entity: next_ent,
                        from_pos: prev_pos,
                        to_pos: next_pos,
                    },
                ))
                .id();
            inst.owned.push(hop_ent);
            prev_pos = next_pos;
            prev_ent = next_ent;
        }
    }
    if !zap.name.is_empty() {
        inst.nodes.insert(zap.name.to_ascii_lowercase(), beam_ent);
        inst.events.push(FxEvent::Started(zap.name.clone()));
    }
}


/// Synchronizes combat stealth translucency (`StealthActor`) with `sim::World`
/// and draws a cyan hologram scan beam while a timed placeable interaction
/// channel (`Game::interact_channel`) is active.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn sync_stealth_and_interact_vfx(
    mut commands: Commands,
    time: Res<Time>,
    game: Option<Res<viewer::Game>>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    bodies: Query<(
        Entity,
        &Body,
        Option<&SkinnedBody>,
        &GlobalTransform,
        Option<&viewer::force_ghost::StealthActor>,
    )>,
    places: Query<&GlobalTransform>,
    mut lightning_batches: ResMut<crate::fx_batches::FxLightningBatches>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(game) = game else {
        return;
    };

    for (ent, body, _, _, has_stealth) in &bodies {
        let want_stealth = game.world.unit(body.0).is_some_and(|u| u.stealthed);
        if want_stealth && has_stealth.is_none() {
            commands.entity(ent).try_insert(viewer::force_ghost::StealthActor);
        } else if !want_stealth && has_stealth.is_some() {
            commands.entity(ent).remove::<viewer::force_ghost::StealthActor>();
        }
    }

    let Some(ch) = game.interact_channel else {
        return;
    };
    let Some(item) = game.interactables.iter().find(|i| i.id == ch.target_id) else {
        return;
    };
    let Some((_, _, skinned, root_xf, _)) = bodies.iter().find(|(_, b, _, _, _)| b.0 == viewer::PLAYER) else {
        return;
    };
    let from = skinned
        .and_then(|s| {
            ["vfx_hand_right", "RightWeapon", "vfx_chest", "Chest"]
                .iter()
                .find_map(|name| {
                    s.set
                        .skeleton
                        .skeleton
                        .iter()
                        .position(|b| b.name.eq_ignore_ascii_case(name))
                        .and_then(|idx| s.joints.get(idx))
                        .and_then(|&j| places.get(j).ok())
                        .map(|xf| xf.translation())
                })
        })
        .unwrap_or_else(|| root_xf.translation() + Vec3::Y * 1.25);
    let to = Vec3::from_array(item.position) + Vec3::Y * 1.05;
    let cam_pos = cameras.iter().next().map(|c| c.translation());
    let pulse = 0.72 + 0.28 * (time.elapsed_secs() * 9.0).sin();
    let (positions, normals, uvs, colors, indices) = build_lightning_strip_data(
        from,
        to,
        cam_pos,
        0.05,
        None,
        0.4,
        0.0,
        0.03,
        0.4,
        None,
        0.5,
        1.0,
        1.0,
        1.0,
        0.15,
        0.25,
        0.0,
        0.0,
        None,
        0.0,
        0.0,
        None,
        0.0,
        1.0,
        time.elapsed_secs() * 2.5,
        [0.25 * pulse, 0.82 * pulse, 1.0 * pulse, 0.85],
        (time.elapsed_secs() * 12.0) as u32,
    );
    if !positions.is_empty() {
        lightning_batches.submit(
            None,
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
