//! GPU readback bridge feeding `crate::portrait::Portraits` (isolated
//! transparent motionless busts) into SWTOR's `img://rtt_1` (player) and
//! `img://rtt_uitarget` (target) Flash HUD portraits.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::render::gpu_readback::{Readback, ReadbackComplete};

use crate::flash::{Overlay, PLAYER_ID};
use crate::portrait::Portraits;

const PORTRAIT_SIZE: u32 = 192;

#[derive(Resource, Default)]
pub struct PortraitState {
    attached: bool,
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

/// Attach GPU readback observers to `Portraits.player` and `Portraits.target`
/// once they exist. Only forwards frames whose pixels actually changed.
pub fn update_portraits(
    mut commands: Commands,
    mut state: ResMut<PortraitState>,
    portraits: Option<Res<Portraits>>,
) {
    if state.attached {
        return;
    }
    let Some(portraits) = portraits else { return };
    let (Some(player_tex), Some(target_tex)) = (portraits.player.clone(), portraits.target.clone())
    else {
        return;
    };
    state.attached = true;

    let player_addr = format!("img://rtt_{}", PLAYER_ID as u64);
    let last_player: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    commands.spawn(Readback::texture(player_tex)).observe(
        move |trigger: On<ReadbackComplete>, overlay: Option<Res<Overlay>>| {
            let Some(overlay) = overlay else { return };
            let Some(mut rgba) =
                unpack_readback_rgba(&trigger.event().data, PORTRAIT_SIZE, PORTRAIT_SIZE)
            else {
                return;
            };
            // Skip completely transparent blank frames before the first render.
            if !rgba.chunks_exact(4).any(|p| p[3] > 0) {
                return;
            }
            mask_circle(&mut rgba, PORTRAIT_SIZE);
            if let Ok(mut prev) = last_player.lock() {
                if *prev == rgba {
                    return;
                }
                *prev = rgba.clone();
            }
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

    let last_target: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    commands.spawn(Readback::texture(target_tex)).observe(
        move |trigger: On<ReadbackComplete>, overlay: Option<Res<Overlay>>| {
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
            if let Ok(mut prev) = last_target.lock() {
                if *prev == rgba {
                    return;
                }
                *prev = rgba.clone();
            }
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
