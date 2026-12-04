//! Offscreen 3D portrait cameras for SWTOR's `img://rtt_1001` (player) and
//! `img://rtt_uitarget` (current target) unit-frame portraits.

use std::time::{Duration, Instant};

use bevy::camera::RenderTarget;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};

use crate::flash::{Overlay, PLAYER_ID};

const PORTRAIT_SIZE: u32 = 128;
const REFRESH_INTERVAL: Duration = Duration::from_millis(250);

/// Extract tightly packed RGBA rows from a GPU texture readback buffer,
/// stripping any `wgpu` 256-byte row-pitch padding.
fn unpack_readback_rgba(data: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let row_bytes = (width as usize) * 4;
    let h = height as usize;
    let tight = row_bytes * h;
    if data.len() == tight {
        return Some(data.to_vec());
    }
    let padded_row = row_bytes.next_multiple_of(256);
    if data.len() >= padded_row * h {
        let mut out = Vec::with_capacity(tight);
        for y in 0..h {
            let start = y * padded_row;
            out.extend_from_slice(&data[start..start + row_bytes]);
        }
        return Some(out);
    }
    None
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum PortraitKind {
    Player,
    Target,
}

#[derive(Resource)]
pub struct PortraitState {
    last_refresh: Instant,
    last_target: Option<play::EntityId>,
    pending_player: bool,
    pending_target: bool,
}

impl Default for PortraitState {
    fn default() -> Self {
        Self {
            last_refresh: Instant::now() - REFRESH_INTERVAL,
            last_target: None,
            pending_player: true,
            pending_target: false,
        }
    }
}

fn make_portrait_target(images: &mut Assets<Image>) -> Handle<Image> {
    let mut img = Image::new_fill(
        Extent3d {
            width: PORTRAIT_SIZE,
            height: PORTRAIT_SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[12, 22, 38, 255],
        TextureFormat::Rgba8UnormSrgb,
        default(),
    );
    img.texture_descriptor.usage = TextureUsages::RENDER_ATTACHMENT
        | TextureUsages::COPY_SRC
        | TextureUsages::TEXTURE_BINDING;
    images.add(img)
}

pub fn setup_portraits(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let player_tex = make_portrait_target(&mut images);
    let target_tex = make_portrait_target(&mut images);

    commands.spawn((
        PortraitKind::Player,
        Camera3d::default(),
        Tonemapping::Reinhard,
        Camera {
            order: -10,
            is_active: false,
            clear_color: ClearColorConfig::Custom(Color::srgba(0.05, 0.09, 0.16, 1.0)),
            ..default()
        },
        RenderTarget::Image(player_tex.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            fov: 32f32.to_radians(),
            near: 0.1,
            far: 20.0,
            ..default()
        }),
        Transform::from_xyz(0.0, 1.6, 0.8).looking_at(Vec3::new(0.0, 1.58, 0.0), Vec3::Y),
    ));

    commands.spawn((
        PortraitKind::Target,
        Camera3d::default(),
        Tonemapping::Reinhard,
        Camera {
            order: -11,
            is_active: false,
            clear_color: ClearColorConfig::Custom(Color::srgba(0.14, 0.05, 0.06, 1.0)),
            ..default()
        },
        RenderTarget::Image(target_tex.clone().into()),
        Projection::Perspective(PerspectiveProjection {
            fov: 32f32.to_radians(),
            near: 0.1,
            far: 20.0,
            ..default()
        }),
        Transform::from_xyz(0.0, 1.6, 0.8).looking_at(Vec3::new(0.0, 1.58, 0.0), Vec3::Y),
    ));

    let player_addr = format!("img://rtt_{}", PLAYER_ID as u64);
    commands.spawn(Readback::texture(player_tex)).observe(
        move |trigger: On<ReadbackComplete>, overlay: Option<Res<Overlay>>| {
            let Some(overlay) = overlay else { return };
            if let Some(rgba) = unpack_readback_rgba(&trigger.event().data, PORTRAIT_SIZE, PORTRAIT_SIZE) {
                overlay.thread.set_dynamic_image(
                    &player_addr,
                    flash_hud::game::Image {
                        width: PORTRAIT_SIZE,
                        height: PORTRAIT_SIZE,
                        rgba,
                    },
                );
            }
        },
    );

    commands.spawn(Readback::texture(target_tex)).observe(
        move |trigger: On<ReadbackComplete>, overlay: Option<Res<Overlay>>| {
            let Some(overlay) = overlay else { return };
            if let Some(rgba) = unpack_readback_rgba(&trigger.event().data, PORTRAIT_SIZE, PORTRAIT_SIZE) {
                overlay.thread.set_dynamic_image(
                    "img://rtt_uitarget",
                    flash_hud::game::Image {
                        width: PORTRAIT_SIZE,
                        height: PORTRAIT_SIZE,
                        rgba,
                    },
                );
            }
        },
    );
}

fn head_position_for(
    entity_id: play::EntityId,
    fallback_feet: Vec3,
    bodies: &Query<
        (&viewer_bodies::Body, Option<&viewer_bodies::SkinnedBody>, &GlobalTransform),
        Without<PortraitKind>,
    >,
    joints: &Query<&GlobalTransform, Without<PortraitKind>>,
) -> (Vec3, f32) {
    for (body, skinned, root_tf) in bodies {
        if body.0 != entity_id {
            continue;
        }
        let scale = root_tf.to_scale_rotation_translation().0.y.abs().clamp(0.4, 3.0);
        if let Some(skinned) = skinned
            && let Some(head_idx) = skinned
                .set
                .skeleton
                .skeleton
                .iter()
                .position(|b| b.name.eq_ignore_ascii_case("Head"))
            && let Some(&joint_entity) = skinned.joints.get(head_idx)
            && let Ok(joint_tf) = joints.get(joint_entity)
        {
            return (joint_tf.translation(), scale);
        }
        return (fallback_feet + Vec3::Y * (1.58 * scale), scale);
    }
    (fallback_feet + Vec3::Y * 1.58, 1.0)
}

pub fn update_portraits(
    game: Res<crate::Game>,
    walk: Res<crate::Walk>,
    mut state: ResMut<PortraitState>,
    bodies: Query<
        (&viewer_bodies::Body, Option<&viewer_bodies::SkinnedBody>, &GlobalTransform),
        Without<PortraitKind>,
    >,
    joints: Query<&GlobalTransform, Without<PortraitKind>>,
    mut cams: Query<(&PortraitKind, &mut Camera, &mut Transform)>,
) {
    if !game.flash_hud {
        for (_, mut cam, _) in &mut cams {
            cam.is_active = false;
        }
        return;
    }

    let me = game.world.unit(viewer::PLAYER);
    let target_id = me
        .and_then(|u| u.target)
        .filter(|&id| game.world.unit(id).is_some_and(|u| u.alive()));
    let target_changed = target_id != state.last_target;
    if target_changed {
        state.last_target = target_id;
        state.pending_target = target_id.is_some();
    }

    let due = state.last_refresh.elapsed() >= REFRESH_INTERVAL;
    if due {
        state.last_refresh = Instant::now();
        state.pending_player = true;
        if target_id.is_some() {
            state.pending_target = true;
        }
    }

    let player_feet = walk
        .feet(&game.world)
        .unwrap_or_else(|| me.map_or(Vec3::ZERO, |u| viewer::to_bevy(u.position)));
    let player_forward = Vec3::new(game.facing.sin(), 0.0, -game.facing.cos()).normalize_or(Vec3::NEG_Z);

    for (kind, mut cam, mut tf) in &mut cams {
        match kind {
            PortraitKind::Player => {
                if state.pending_player {
                    let (head, scale) =
                        head_position_for(viewer::PLAYER, player_feet, &bodies, &joints);
                    let eye = head + player_forward * (0.72 * scale) + Vec3::Y * (0.04 * scale);
                    *tf = Transform::from_translation(eye).looking_at(head, Vec3::Y);
                    cam.is_active = true;
                    state.pending_player = false;
                } else {
                    cam.is_active = false;
                }
            }
            PortraitKind::Target => {
                if state.pending_target
                    && let Some(tid) = target_id
                    && let Some(tu) = game.world.unit(tid)
                {
                    let target_feet = walk
                        .foes
                        .get(&tid)
                        .map(|f| viewer::area_to_bevy(f.motion.feet))
                        .unwrap_or_else(|| viewer::to_bevy(tu.position));
                    let to_player = (player_feet - target_feet)
                        .with_y(0.0)
                        .normalize_or(Vec3::Z);
                    let (head, scale) = head_position_for(tid, target_feet, &bodies, &joints);
                    let eye = head + to_player * (0.72 * scale) + Vec3::Y * (0.04 * scale);
                    *tf = Transform::from_translation(eye).looking_at(head, Vec3::Y);
                    cam.is_active = true;
                    state.pending_target = false;
                } else {
                    cam.is_active = false;
                }
            }
        }
    }
}
