//! GPU readback bridge feeding `crate::portrait::Portraits` (isolated
//! transparent motionless busts) into SWTOR's `img://rtt_1` (player) and
//! `img://rtt_uitarget` (target) Flash HUD portraits.

use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};

use crate::flash::{Overlay, PLAYER_ID};
use crate::portrait::Portraits;

const PORTRAIT_SIZE: u32 = 192;

#[derive(Resource, Default)]
pub struct PortraitState {
    player_gen: u64,
    target_gen: u64,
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

/// Apply a soft circular alpha mask so the bust stays cleanly inside SWTOR's
/// circular portrait ring without square corners poking past the bezel.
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

/// Spawn one-shot GPU readbacks for `Portraits.player` and `Portraits.target`
/// only when a portrait camera finishes a capture, then despawn immediately.
pub fn update_portraits(
    mut commands: Commands,
    mut state: ResMut<PortraitState>,
    portraits: Option<Res<Portraits>>,
) {
    let Some(portraits) = portraits else { return };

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
                if !rgba.chunks_exact(4).any(|p| p[3] > 0) {
                    return;
                }
                // Feed the unmasked 3D player render to the Character Sheet and
                // Dressing Room virtual rooms (`rtt_csheet_pc`, `rtt_legacydressingroom`).
                let unmasked = rgba.clone();
                overlay.thread.set_dynamic_image(
                    "img://rtt_csheet_pc",
                    flash_hud::game::Image {
                        width: PORTRAIT_SIZE,
                        height: PORTRAIT_SIZE,
                        rgba: unmasked.clone(),
                    },
                );
                overlay.thread.set_dynamic_image(
                    "img://rtt_legacydressingroom",
                    flash_hud::game::Image {
                        width: PORTRAIT_SIZE,
                        height: PORTRAIT_SIZE,
                        rgba: unmasked,
                    },
                );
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
                if !rgba.chunks_exact(4).any(|p| p[3] > 0) {
                    return;
                }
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
