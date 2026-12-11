use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use fmt_swtor::fxspec::Curve;
use play::EntityId;
use swtor_world::fx::{AttachTarget, FxTrigger, ResolvedLightning};
use viewer::state::SharedInstall;

use super::*;
use crate::{Body, SkinnedBody};

pub(super) type LightningStripData = (
    Vec<[f32; 3]>,
    Vec<[f32; 3]>,
    Vec<[f32; 2]>,
    Vec<[f32; 4]>,
    Vec<u32>,
);

fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    if (p0 - p1).length_squared() < 1e-8 {
        return p1.lerp(p2, t);
    }
    let m1 = (p2 - p0) * 0.5;
    let m2 = (p3 - p1) * 0.5;
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    p1 * h00 + m1 * h10 + p2 * h01 + m2 * h11
}

/// Evaluates `NewLightningNode` stateful control-point simulation, Catmull-Rom
/// spline tessellation, camera-facing ribbon expansion, and UV scrolling.
#[allow(clippy::too_many_arguments)]
pub(super) fn step_lightning_node(
    cpoints: &mut Vec<LightningCPoint>,
    uv_scroll_offset: &mut f32,
    seed: &mut u32,
    regen: bool,
    dt: f32,
    from: Vec3,
    to: Vec3,
    cam_pos: Option<Vec3>,
    min_width: f32,
    max_width: f32,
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
    rise_per_sec: f32,
    travel_dist_per_sec: f32,
    sim_influence: Option<&Curve<f32>>,
    rotate_deg_per_sec: f32,
    eval_rotate_per_frame: bool,
    random_width_percent: f32,
    length_color: Option<&Curve<[f32; 4]>>,
    color_ramp_start: f32,
    color_range: f32,
    uv_scroll_rate: f32,
    eval_uv_scroll_per_frame: bool,
    base_uv_offset: f32,
    tint: [f32; 4],
) -> LightningStripData {
    let span = to - from;
    let len = span.length();
    // Abort when bolt length L < 0.001 HeroEngine units (0.01 m).
    if len < 0.01 {
        return (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    }

    if eval_uv_scroll_per_frame {
        *uv_scroll_offset -= dt * uv_scroll_rate;
    }

    // Build orthonormal bolt frame: Z = (end - start) / L, up = (0, 1, 0) (fallback when dir.y > 0.999).
    let z_axis = span / len;
    let world_up = if z_axis.y.abs() > 0.999 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let x_axis = world_up.cross(z_axis).normalize_or_zero();
    let y_axis = z_axis.cross(x_axis).normalize_or_zero();

    // GetCPointSpacing: 0.25 HE (2.5 m) default, 0.05 HE (0.5 m) floor.
    let spacing_m = if cpoint_spacing > 1e-4 {
        cpoint_spacing.abs().max(0.5)
    } else {
        2.5
    };
    let spacing_t = (spacing_m / len).clamp(0.04, 0.5);

    // Initialize or regenerate control points, keeping at least two interior
    // points so short-range beams (e.g. 2 m Force Lightning) never collapse.
    if cpoints.is_empty() || regen {
        let prev_positions: Vec<Vec3> = cpoints.iter().filter_map(|cp| cp.prev_pos).collect();
        cpoints.clear();
        let count = ((len / spacing_m).ceil() as usize).clamp(3, 32);
        for i in 1..count {
            let t = i as f32 / count as f32;
            *seed = seed.wrapping_add(1);
            let u = fx_hash_f32(*seed, 11) * 2.0 - 1.0;
            let v = fx_hash_f32(*seed, 17) * 2.0 - 1.0;
            let prev_pos = prev_positions.get(i - 1).copied();
            cpoints.push(LightningCPoint {
                t,
                u,
                v,
                rise_accum: 0.0,
                prev_pos,
            });
        }
    }

    // Advance existing control points and prepend when first CP moves past spacing_t.
    let travel_t_rate = if len > 1e-4 {
        travel_dist_per_sec / len
    } else {
        0.0
    };
    let rot_rad = if eval_rotate_per_frame {
        rotate_deg_per_sec.to_radians() * dt
    } else {
        0.0
    };
    let (sr, cr) = rot_rad.sin_cos();

    if travel_t_rate > 1e-4 {
        for cp in cpoints.iter_mut() {
            cp.t = (cp.t + travel_t_rate * dt).min(1.0);
        }
        cpoints.retain(|cp| cp.t < 0.999);
        if cpoints.first().is_none_or(|first| first.t > spacing_t) {
            *seed = seed.wrapping_add(1);
            cpoints.insert(
                0,
                LightningCPoint {
                    t: spacing_t * 0.5,
                    u: fx_hash_f32(*seed, 23) * 2.0 - 1.0,
                    v: fx_hash_f32(*seed, 29) * 2.0 - 1.0,
                    rise_accum: 0.0,
                    prev_pos: None,
                },
            );
        }
    }

    let env_len = if envelope_length > 1e-4 {
        envelope_length
    } else {
        len
    };
    let env_scale = if len < env_len {
        envelope_min_radius.max((len / env_len) * envelope_max_radius)
    } else {
        envelope_max_radius
    };

    let mut ctrl_pts = Vec::with_capacity(cpoints.len() + 2);
    ctrl_pts.push(from);
    for cp in cpoints.iter_mut() {
        if rot_rad.abs() > 1e-6 {
            let nu = cp.u * cr - cp.v * sr;
            let nv = cp.u * sr + cp.v * cr;
            cp.u = nu;
            cp.v = nv;
        }
        let env_r = envelope_shape
            .map(|c| c.sample(cp.t).abs())
            .unwrap_or_else(|| (cp.t * std::f32::consts::PI).sin())
            * env_scale;
        let local_x = cp.u * env_r * envelope_width_amt;
        let scale_pos_y = envelope_height_amt;
        let scale_neg_y = envelope_depth_amt;
        let v_lerp = -scale_neg_y + (scale_pos_y + scale_neg_y) * ((cp.v + 1.0) * 0.5);
        let local_y = v_lerp * env_r;
        let local_z = cp.t * len;

        let mut target_pos = from + x_axis * local_x + y_axis * local_y + z_axis * local_z;
        cp.rise_accum += rise_per_sec * dt;
        let rise_weight = sim_influence
            .map(|c| c.sample(cp.t).max(0.0))
            .unwrap_or(1.0);
        target_pos.y += cp.rise_accum * rise_weight;

        let world_pos = if cpoint_tension < 1.0
            && let Some(prev) = cp.prev_pos
        {
            let blend = (1.0 + (cpoint_tension - 1.0) * rise_weight).clamp(0.05, 1.0);
            prev + (target_pos - prev) * blend
        } else {
            target_pos
        };
        cp.prev_pos = Some(world_pos);
        ctrl_pts.push(world_pos);
    }
    ctrl_pts.push(to);

    // Tessellate Catmull-Rom spline with n_sub = (segment_len / tess_dist + 0.25) as usize.
    let tess_m = tessellation_dist.max(0.05);
    let mut pts = Vec::with_capacity(ctrl_pts.len() * 4);
    pts.push(ctrl_pts[0]);
    for seg in 0..(ctrl_pts.len() - 1) {
        let p0 = if seg == 0 {
            ctrl_pts[0]
        } else {
            ctrl_pts[seg - 1]
        };
        let p1 = ctrl_pts[seg];
        let p2 = ctrl_pts[seg + 1];
        let p3 = if seg + 2 < ctrl_pts.len() {
            ctrl_pts[seg + 2]
        } else {
            ctrl_pts[ctrl_pts.len() - 1]
        };
        let seg_len = (p2 - p1).length();
        let n_sub = ((seg_len / tess_m + 0.25) as usize).clamp(1, 16);
        for s in 1..=n_sub {
            let st = s as f32 / n_sub as f32;
            pts.push(catmull_rom(p0, p1, p2, p3, st));
        }
    }

    let rand_w = if random_width_percent > 1e-5 {
        ((fx_hash_f32(*seed, 31) * 2.0 - 1.0) * random_width_percent + 1.0).abs()
    } else {
        1.0
    };
    let w_scale = if len < env_len {
        min_width.max((len / env_len) * max_width)
    } else {
        max_width
    };
    let v_tiles = if tile_dist > 0.01 {
        (len / (tile_dist * 10.0).max(0.5)).clamp(1.0, 24.0)
    } else {
        1.0
    };
    let uv_v_offset = base_uv_offset + *uv_scroll_offset;

    let segs = pts.len().saturating_sub(1);
    let mut positions = Vec::with_capacity(pts.len() * 2);
    let mut normals = Vec::with_capacity(pts.len() * 2);
    let mut uvs = Vec::with_capacity(pts.len() * 2);
    let mut colors = Vec::with_capacity(pts.len() * 2);
    let mut indices = Vec::with_capacity(segs * 6);

    for (i, &p) in pts.iter().enumerate() {
        let u = if segs > 0 {
            i as f32 / segs as f32
        } else {
            0.0
        };
        let next_pt = if i + 1 < pts.len() {
            pts[i + 1]
        } else {
            p + z_axis
        };
        let to_cam = cam_pos
            .map(|c| (c - p).normalize_or_zero())
            .unwrap_or(Vec3::Y);
        let axis = to_cam.cross(next_pt - p).normalize_or_zero();
        let axis = if axis.length_squared() > 1e-4 {
            axis
        } else {
            x_axis
        };
        let shape_mult = width_shape.map(|c| c.sample(u).abs()).unwrap_or(1.0);
        let half_w = (0.5 * w_scale * shape_mult * rand_w).max(0.005);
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
    bodies: &Query<(Entity, &FxId, Option<&SkinnedBody>, &GlobalTransform)>,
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
            base_color: Color::srgba(c[0] * hdr * fade, c[1] * hdr * fade, c[2] * hdr * fade, 1.0),
            base_color_texture: tex,
            emissive: LinearRgba::BLACK,
            unlit: true,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            ..default()
        })
    };
    let seed = CAST_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
        } else {
            chan_dur.max(zap.duration)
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
                min_width: zap.min_width.max(0.02),
                max_width: zap.max_width.max(zap.min_width).max(0.04),
                cpoints: Vec::new(),
                uv_scroll_offset: 0.0,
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
                        min_width: zap.min_width.max(0.02),
                        max_width: zap.max_width.max(zap.min_width).max(0.04),
                        cpoints: Vec::new(),
                        uv_scroll_offset: 0.0,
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
    cameras: Query<(&GlobalTransform, Has<viewer::MainCamera>), With<Camera3d>>,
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
            commands
                .entity(ent)
                .try_insert(viewer::force_ghost::StealthActor);
        } else if !want_stealth && has_stealth.is_some() {
            commands
                .entity(ent)
                .remove::<viewer::force_ghost::StealthActor>();
        }
    }

    let Some(ch) = game.interact_channel else {
        return;
    };
    let Some(item) = game.interactables.iter().find(|i| i.id == ch.target_id) else {
        return;
    };
    let Some((_, _, skinned, root_xf, _)) =
        bodies.iter().find(|(_, b, _, _, _)| b.0 == viewer::PLAYER)
    else {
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
    let cam_pos = super::view_camera(cameras.iter()).map(|c| c.translation());
    let pulse = 0.72 + 0.28 * (time.elapsed_secs() * 9.0).sin();
    let mut interact_cpoints = Vec::new();
    let mut interact_uv_scroll = -(time.elapsed_secs() * 2.5);
    let mut interact_seed = (time.elapsed_secs() * 12.0) as u32;
    let (positions, normals, uvs, colors, indices) = step_lightning_node(
        &mut interact_cpoints,
        &mut interact_uv_scroll,
        &mut interact_seed,
        true,
        time.delta_secs(),
        from,
        to,
        cam_pos,
        0.04,
        0.06,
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
        0.5,
        0.0,
        0.0,
        None,
        0.0,
        false,
        0.0,
        None,
        0.0,
        1.0,
        0.0,
        false,
        0.0,
        [0.25 * pulse, 0.82 * pulse, 1.0 * pulse, 0.85],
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
