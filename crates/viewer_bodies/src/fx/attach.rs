use bevy::prelude::*;
use play::EntityId;
use swtor_world::fx::{AttachTarget, EmitterShape, ResolvedEmitter};

use crate::{Body, SkinnedBody};
use super::*;

pub(super) fn rot_deg_yxz(deg: [f32; 3]) -> Quat {
    crate::fx_eval::rot_deg_yxz(deg)
}


/// Maps an RGB weapon crystal colour to the nearest SWTOR `.Texture_<Color>` bucket.
pub(super) fn classify_weapon_color(rgb: [f32; 3]) -> &'static str {
    const PALETTE: [(&str, [f32; 3]); 7] = [
        ("red", [1.0, 0.1, 0.1]),
        ("orange", [1.0, 0.5, 0.05]),
        ("yellow", [1.0, 0.95, 0.1]),
        ("green", [0.1, 1.0, 0.15]),
        ("blue", [0.1, 0.4, 1.0]),
        ("purple", [0.65, 0.15, 1.0]),
        ("white", [0.95, 0.95, 0.95]),
    ];
    let mut best = "white";
    let mut best_d2 = f32::MAX;
    for (name, p) in PALETTE {
        let dr = rgb[0] - p[0];
        let dg = rgb[1] - p[1];
        let db = rgb[2] - p[2];
        let d2 = dr * dr + dg * dg + db * db;
        if d2 < best_d2 {
            best_d2 = d2;
            best = name;
        }
    }
    best
}

/// Selects the emitter's texture and RGB tint for `.SpecifyTexturePerWeaponColor`
/// and `.UseWeaponColor` / `.WeaponColor_*`.
pub(super) fn resolve_emitter_texture_and_tint<'a>(
    e: &'a ResolvedEmitter,
    blade_rgb: Option<[f32; 3]>,
) -> (Option<&'a str>, [f32; 3]) {
    let bucket = blade_rgb.map(classify_weapon_color);
    let mut matched_per_color_tex = false;
    let tex_path = if !e.weapon_color_textures.is_empty() {
        let picked = bucket
            .and_then(|b| e.weapon_color_textures.iter().find(|(k, _)| k == b))
            .or_else(|| {
                e.weapon_color_textures
                    .iter()
                    .find(|(k, _)| k == "white" || k == "blue")
            })
            .or_else(|| e.weapon_color_textures.first())
            .map(|(_, p)| p.as_str());
        if picked.is_some() {
            matched_per_color_tex = true;
            picked
        } else {
            e.texture.as_deref()
        }
    } else {
        e.texture.as_deref()
    };
    let tint = if e.use_weapon_color {
        if let Some(b) = bucket
            && let Some((_, c)) = e.weapon_color_tints.iter().find(|(k, _)| k == b)
        {
            [c[0], c[1], c[2]]
        } else if matched_per_color_tex {
            [1.0, 1.0, 1.0]
        } else {
            blade_rgb.unwrap_or([1.0, 1.0, 1.0])
        }
    } else {
        [1.0, 1.0, 1.0]
    };
    (tex_path, tint)
}

pub(super) fn is_weapon_bone(bone: &str) -> bool {
    let lower = bone.to_ascii_lowercase();
    lower.starts_with("fx_saber")
        || lower == "fx_muzzle"
        || lower == "rightweapon"
        || lower == "leftweapon"
}

pub(super) fn is_ground_bone(bone: &str) -> bool {
    let lower = bone.to_ascii_lowercase();
    lower.contains("ground") || lower == "fxroot" || lower == "root"
}

/// Maps HeroEngine/SWTOR `.fxspec` bone aliases (including comma-separated
/// fallback lists like `"vfx_chest,root"`) to the bones actually present in
/// humanoid skeletons (`bmanew_skeleton.gr2`), avoiding stomach fallbacks.
pub(super) fn bone_candidates(bone: &str) -> Vec<&str> {
    crate::fx_eval::resolve_bone_candidates(bone)
}

pub(super) fn find_attach(
    target: AttachTarget,
    bone: &str,
    caster: EntityId,
    target_id: Option<EntityId>,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
) -> Option<(Vec3, Option<Entity>, Entity, Quat)> {
    let want = match target {
        AttachTarget::Caster => caster,
        AttachTarget::Target => match target_id {
            Some(id) => id,
            None if is_weapon_bone(bone) => caster,
            None => {
                // Untargeted ground AoE fallback: place 6m ahead of the caster.
                let (caster_ent, _, _, root_xf) =
                    bodies.iter().find(|(_, b, _, _)| b.0 == caster)?;
                let (_, body_rot, root_pos) = root_xf.to_scale_rotation_translation();
                let forward = (body_rot * Vec3::Z).normalize_or_zero();
                return Some((root_pos + forward * 6.0, None, caster_ent, body_rot));
            }
        },
    };
    let (body_entity, _, skinned, root_xf) = bodies.iter().find(|(_, b, _, _)| b.0 == want)?;
    let (_, body_rot, root_pos) = root_xf.to_scale_rotation_translation();
    if is_ground_bone(bone) {
        return Some((root_pos, None, body_entity, body_rot));
    }
    if bone.trim().is_empty() {
        if let Some(skinned) = skinned {
            for candidate in ["vfx_aim01", "vfx_chest", "Chest", "Bip01"] {
                if let Some(idx) = skinned
                    .set
                    .skeleton
                    .skeleton
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(candidate))
                    && let Some(&joint_entity) = skinned.joints.get(idx)
                    && let Ok(xf) = places.get(joint_entity)
                {
                    let (_, _, mut pos) = xf.to_scale_rotation_translation();
                    if (pos.y - root_pos.y).abs() < 0.15 {
                        pos.y += 1.05;
                    }
                    return Some((pos, Some(joint_entity), body_entity, body_rot));
                }
            }
        }
        return Some((root_pos + Vec3::Y * 1.1, None, body_entity, body_rot));
    }
    if let Some(skinned) = skinned {
        let bone_lower = bone.to_ascii_lowercase();
        if (bone_lower.starts_with("fx_muzzle") || bone_lower.starts_with("fx_scope"))
            && let Some(muzzle) = skinned.muzzle
            && let Ok(xf) = places.get(muzzle)
        {
            let (_, r, p) = xf.to_scale_rotation_translation();
            return Some((p, Some(muzzle), body_entity, r));
        }
        for candidate in bone_candidates(bone) {
            if let Some(idx) = skinned
                .set
                .skeleton
                .skeleton
                .iter()
                .position(|b| b.name.eq_ignore_ascii_case(candidate))
                && let Some(&joint_entity) = skinned.joints.get(idx)
                && let Ok(xf) = places.get(joint_entity)
            {
                let (_, jrot, mut pos) = xf.to_scale_rotation_translation();
                if (pos.y - root_pos.y).abs() < 0.15 && candidate.eq_ignore_ascii_case("bip01") {
                    pos.y += 1.05;
                }
                let attach_rot = if is_weapon_bone(bone) || is_weapon_bone(candidate) {
                    jrot
                } else {
                    body_rot
                };
                return Some((pos, Some(joint_entity), body_entity, attach_rot));
            }
        }
    }
    Some((root_pos + Vec3::Y * 1.1, None, body_entity, body_rot))
}

pub(super) fn fx_hash_f32(seed: u32, salt: u32) -> f32 {
    let mut x = seed ^ salt.wrapping_mul(0x9e37_79b9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x >> 8) as f32 / ((1u32 << 24) as f32)
}

pub(super) fn shape_offset_and_vel(
    shape: EmitterShape,
    radius: [f32; 3],
    shell_thickness: f32,
    spray_angle: f32,
    speed: f32,
    i: u32,
    count: u32,
) -> (Vec3, Vec3) {
    crate::fx_eval::eval_emitter_shape(
        shape,
        radius,
        shell_thickness,
        spray_angle,
        speed,
        count.wrapping_mul(31) ^ i,
        i,
    )
}


pub(super) fn try_add_child(commands: &mut Commands, parent: Entity, child: Entity) {
    commands.queue(move |world: &mut World| {
        if world.get_entity(parent).is_ok() && world.get_entity(child).is_ok() {
            world.entity_mut(parent).add_child(child);
        }
    });
}


pub(super) fn resolve_node_world(
    inst: &FxInstance,
    name: &str,
    places: &Query<&GlobalTransform>,
) -> Option<(Vec3, Quat)> {
    let key = name.to_ascii_lowercase();
    if let Some(&(p, r, true)) = inst.node_world.get(&key) {
        return Some((p, r));
    }
    if let Some(&ent) = inst.nodes.get(&key)
        && let Ok(xf) = places.get(ent)
    {
        let (_, r, p) = xf.to_scale_rotation_translation();
        return Some((p, r));
    }
    inst.node_world.get(&key).map(|&(p, r, _)| (p, r))
}

pub(super) fn fx_log_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("OPENHERO_FX_LOG").is_ok_and(|v| v == "1"))
}

pub(super) fn facing_toward_target(
    from: Vec3,
    inst: &FxInstance,
    bodies: &Query<(Entity, &Body, Option<&SkinnedBody>, &GlobalTransform)>,
    places: &Query<&GlobalTransform>,
    fallback: Quat,
) -> Quat {
    let Some((to, _, _, _)) = find_attach(
        AttachTarget::Target,
        "vfx_aim01",
        inst.caster,
        inst.target,
        bodies,
        places,
    ) else {
        return fallback;
    };
    let dir = (to - from).normalize_or_zero();
    if dir.length_squared() < 1e-4 {
        return fallback;
    }
    Transform::from_translation(from).looking_to(-dir, Vec3::Y).rotation
}


pub(super) fn random_in_radius(center: Vec3, radius: [f32; 3], seq: u32) -> Vec3 {
    let h1 = ((seq.wrapping_mul(2654435761)) as f32) / u32::MAX as f32;
    let h2 = ((seq.wrapping_mul(2246822519) ^ 0x9e37_79b9) as f32) / u32::MAX as f32;
    let angle = h1 * std::f32::consts::TAU;
    let dist = h2.sqrt();
    let rx = radius[0].min(8.0);
    let rz = radius[2].min(8.0);
    Vec3::new(
        center.x + angle.cos() * dist * rx,
        center.y,
        center.z + angle.sin() * dist * rz,
    )
}

