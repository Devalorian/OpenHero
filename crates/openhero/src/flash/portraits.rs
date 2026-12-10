//! GPU readback bridge feeding `crate::portrait::Portraits` (isolated
//! transparent motionless busts) into SWTOR's `img://rtt_1` (player) and
//! `img://rtt_uitarget` (target) Flash HUD portraits.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};

use crate::flash::{Overlay, PLAYER_ID};
use crate::portrait::{Portraits, VirtualRoomState};

const PORTRAIT_SIZE: u32 = 192;

#[derive(Resource, Default)]
pub struct PortraitState {
    player_gen: u64,
    target_gen: u64,
    virtual_room_gen: u64,
    virtual_room_inflight: Arc<AtomicBool>,
}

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

/// Marks every drawn texel as covered. The cameras clear to transparent
/// black, but the character shaders write their own channel data into alpha
/// (an opaque body's alpha is a packed normal or mask, often near 0), so
/// alpha alone does not say where the character is: any texel that is not
/// the clear colour is.
fn cover_drawn(rgba: &mut [u8]) {
    for p in rgba.chunks_exact_mut(4) {
        if p[0] != 0 || p[1] != 0 || p[2] != 0 {
            p[3] = 255;
        }
    }
}

/// Apply a soft circular alpha mask so the bust stays cleanly inside SWTOR's
/// circular portrait ring without square corners poking past the bezel.
/// Lays the face over the dark blue backdrop SWTOR's portrait discs have
/// (lighter at the top), instead of the world showing through around it.
fn backdrop(rgba: &mut [u8], size: u32) {
    const TOP: [f32; 3] = [22.0, 36.0, 52.0];
    const BOTTOM: [f32; 3] = [5.0, 9.0, 15.0];
    for (i, p) in rgba.chunks_exact_mut(4).enumerate() {
        let t = (i as u32 / size) as f32 / size.max(1) as f32;
        let a = f32::from(p[3]) / 255.0;
        for c in 0..3 {
            let back = TOP[c] + (BOTTOM[c] - TOP[c]) * t;
            p[c] = (f32::from(p[c]) * a + back * (1.0 - a)).round() as u8;
        }
        p[3] = 255;
    }
}

fn mask_circle(rgba: &mut [u8], size: u32) {
    let half = size as f32 * 0.5;
    let radius = half - 6.0;
    let feather = 2.0;
    for y in 0..size {
        let dy = (y as f32 + 0.5) - half;
        for x in 0..size {
            let dx = (x as f32 + 0.5) - half;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= radius {
                let idx = ((y * size + x) * 4 + 3) as usize;
                rgba[idx] = 0;
            } else if dist > radius - feather {
                let t = (radius - dist) / feather;
                let idx = ((y * size + x) * 4 + 3) as usize;
                rgba[idx] = ((rgba[idx] as f32) * t).round() as u8;
            }
        }
    }
}

/// No-op startup hook kept for plugin schedule compatibility; readbacks attach
/// once `PortraitPlugin` has created `Portraits`.
pub fn setup_portraits() {}

/// Spawn one-shot GPU readbacks for `Portraits.player`, `Portraits.target`,
/// and `VirtualRoomState.image` when their cameras finish rendering.
pub fn update_portraits(
    mut commands: Commands,
    mut state: ResMut<PortraitState>,
    portraits: Option<Res<Portraits>>,
    virtual_room: Option<Res<VirtualRoomState>>,
    overlay: Option<Res<Overlay>>,
) {
    if let Some(portraits) = portraits {
        if portraits.player_capture_gen != state.player_gen
            && let Some(player_tex) = portraits.player.clone()
        {
            state.player_gen = portraits.player_capture_gen;
            let player_addr = format!("img://rtt_{}", PLAYER_ID as u64);
            commands.spawn(Readback::texture(player_tex)).observe(
                move |trigger: On<ReadbackComplete>,
                      mut commands: Commands,
                      overlay: Option<Res<Overlay>>| {
                    commands.entity(trigger.entity).try_despawn();
                    let Some(overlay) = overlay else { return };
                    let Some(mut rgba) =
                        unpack_readback_rgba(&trigger.event().data, PORTRAIT_SIZE, PORTRAIT_SIZE)
                    else {
                        return;
                    };
                    cover_drawn(&mut rgba);
                    if !rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0) {
                        crate::portrait::player_came_back_empty();
                        return;
                    }
                    backdrop(&mut rgba, PORTRAIT_SIZE);
                    mask_circle(&mut rgba, PORTRAIT_SIZE);
                    overlay.thread.set_dynamic_image(
                        &player_addr,
                        flash_hud::game::Image {
                            width: PORTRAIT_SIZE,
                            height: PORTRAIT_SIZE,
                            rgba,
                        },
                    );
                },
            );
        }

        if portraits.target_capture_gen != state.target_gen
            && let Some(target_tex) = portraits.target.clone()
        {
            state.target_gen = portraits.target_capture_gen;
            commands.spawn(Readback::texture(target_tex)).observe(
                move |trigger: On<ReadbackComplete>,
                      mut commands: Commands,
                      overlay: Option<Res<Overlay>>| {
                    commands.entity(trigger.entity).try_despawn();
                    let Some(overlay) = overlay else { return };
                    let Some(mut rgba) =
                        unpack_readback_rgba(&trigger.event().data, PORTRAIT_SIZE, PORTRAIT_SIZE)
                    else {
                        return;
                    };
                    cover_drawn(&mut rgba);
                    if !rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0) {
                        crate::portrait::target_came_back_empty();
                        return;
                    }
                    backdrop(&mut rgba, PORTRAIT_SIZE);
                    mask_circle(&mut rgba, PORTRAIT_SIZE);
                    overlay.thread.set_dynamic_image(
                        "img://rtt_uitarget",
                        flash_hud::game::Image {
                            width: PORTRAIT_SIZE,
                            height: PORTRAIT_SIZE,
                            rgba,
                        },
                    );
                },
            );
        }
    }

    let bevy_cs_active = overlay
        .as_deref()
        .is_some_and(|o| o.bevy_char_sheet_enabled);
    if !bevy_cs_active
        && let Some(vr) = virtual_room
        && vr.active
        && vr.capture_gen != state.virtual_room_gen
        && let Some(vr_tex) = vr.image.clone()
        && state
            .virtual_room_inflight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    {
        state.virtual_room_gen = vr.capture_gen;
        let inflight = Arc::clone(&state.virtual_room_inflight);
        let rtt_addr = format!("img://{}", vr.rtt_name);
        let vr_w = vr.width;
        let vr_h = vr.height;
        commands.spawn(Readback::texture(vr_tex)).observe(
            move |trigger: On<ReadbackComplete>,
                  mut commands: Commands,
                  overlay: Option<Res<Overlay>>| {
                commands.entity(trigger.entity).try_despawn();
                inflight.store(false, Ordering::Release);
                let Some(overlay) = overlay else { return };
                let Some(mut rgba) = unpack_readback_rgba(&trigger.event().data, vr_w, vr_h) else {
                    return;
                };
                cover_drawn(&mut rgba);
                if !rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0) {
                    return;
                }
                overlay.thread.set_dynamic_image(
                    &rtt_addr,
                    flash_hud::game::Image {
                        width: vr_w,
                        height: vr_h,
                        rgba: rgba.clone(),
                    },
                );
                if rtt_addr != "img://rtt_csheet_pc" {
                    overlay.thread.set_dynamic_image(
                        "img://rtt_csheet_pc",
                        flash_hud::game::Image {
                            width: vr_w,
                            height: vr_h,
                            rgba,
                        },
                    );
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_texel_counts_whatever_alpha_its_shader_wrote() {
        // Clear colour, a body texel whose shader wrote alpha 0, and a
        // texel already opaque.
        let mut rgba = vec![0, 0, 0, 0, 120, 80, 60, 0, 10, 10, 10, 255];
        cover_drawn(&mut rgba);
        assert_eq!(rgba[3], 0);
        assert_eq!(rgba[7], 255);
        assert_eq!(rgba[11], 255);
    }
}
