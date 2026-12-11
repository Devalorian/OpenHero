//! Sitting on the ground (SWTOR's X): the player sits down and stays seated
//! until X again, or until they move or jump, when they stand back up.

use super::*;

/// How many ways of sitting on the ground the game has: each has its own
/// sitting down, seated loop and standing up (`po_sit_ground_<n>_*`).
const WAYS: u32 = 6;

fn sit_down(n: u32) -> String {
    format!("po_normal_to_sit_ground_{n}")
}
fn seated(n: u32) -> String {
    format!("po_sit_ground_{n}_idle")
}
fn stand_up(n: u32) -> String {
    format!("po_sit_ground_{n}_to_normal")
}

/// Where the player is in sitting.
#[derive(Default)]
pub(crate) enum Seat {
    #[default]
    Standing,
    /// Seated on `body`, the `n`th way.
    Seated { body: Entity, n: u32 },
    /// Getting up on `body`: the seated pose stays under the clip for the
    /// seconds left, then goes.
    Rising { body: Entity, left: f32 },
}

/// Sits the player down on X and stands them up on X, a move or a jump.
/// A conversation or a taxi ride keeps its own posture, so X does nothing
/// then.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sit(
    mut game: ResMut<Game>,
    area: Option<Res<AreaMaterials>>,
    mut builder: Option<ResMut<TestBodyBuilder>>,
    mut gestures: ResMut<GestureCache>,
    mut bodies: Query<(Entity, &Body, &mut SkinnedBody)>,
    time: Res<Time>,
    #[cfg(feature = "flash_hud")] ride: Option<Res<crate::taxi::TaxiRide>>,
    mut seat: Local<Seat>,
) {
    let g = &mut *game;
    let pressed = std::mem::take(&mut g.sit);
    let Some((entity, _, mut body)) = bodies.iter_mut().find(|(_, b, _)| b.0 == PLAYER) else {
        *seat = Seat::Standing;
        return;
    };
    // A new body (logout, area change) starts standing.
    if let Seat::Seated { body: b, .. } | Seat::Rising { body: b, .. } = *seat
        && b != entity
    {
        *seat = Seat::Standing;
    }
    #[cfg(feature = "flash_hud")]
    let riding = ride.is_some();
    #[cfg(not(feature = "flash_hud"))]
    let riding = false;
    let busy = riding || g.talk.is_some();
    let keys = g.steer_keys;
    let moving = g.movement != (0.0, 0.0)
        || keys.forward != 0.0
        || keys.turn != 0.0
        || keys.strafe != 0.0
        || g.autorun
        || g.queued.iter().any(|i| matches!(i, Intent::Jump));
    let Some(install) = area.as_deref().map(|a| a.install.clone()) else {
        return;
    };
    let mut load = |body: &SkinnedBody, name: &str| {
        let mut local = None;
        let names = builder
            .as_deref_mut()
            .map(|b| &mut b.clip_names)
            .unwrap_or(&mut local);
        load_gesture_clip(
            &mut gestures,
            &install,
            names,
            &body.set.folder,
            &body.set.skeleton,
            name,
        )
    };
    match *seat {
        Seat::Standing => {
            if !pressed || busy || moving {
                return;
            }
            let n = 1 + (time.elapsed().subsec_nanos() % WAYS);
            let Some((idle, map)) = load(&body, &seated(n)) else {
                warn!("sit: no {} for {}", seated(n), body.set.folder);
                return;
            };
            // The seated loop holds the pose; the sitting-down clip plays
            // over it first.
            body.cutscene_anim
                .set_posture(idle, map, true, &Default::default());
            if let Some((clip, map)) = load(&body, &sit_down(n)) {
                body.cutscene_anim
                    .play(ActiveGesture::new(clip, map, 0.0, false));
            }
            *seat = Seat::Seated { body: entity, n };
            info!("sit: seated the {n} way ({})", body.set.folder);
        }
        Seat::Seated { n, .. } => {
            if !(pressed || moving || busy) {
                return;
            }
            // Moving or a scene stands them straight up; X gets up the
            // seated way.
            let rise = (!moving && !busy)
                .then(|| load(&body, &stand_up(n)))
                .flatten();
            match rise {
                Some((clip, map)) => {
                    let left = clip.length;
                    body.cutscene_anim
                        .play(ActiveGesture::new(clip, map, 0.0, false));
                    *seat = Seat::Rising { body: entity, left };
                }
                None => {
                    if !busy {
                        body.cutscene_anim.clear_posture();
                    }
                    *seat = Seat::Standing;
                }
            }
            info!("sit: standing up");
        }
        Seat::Rising { body: b, left } => {
            let left = left - time.delta_secs();
            if left > 0.0 && !moving && !busy {
                *seat = Seat::Rising { body: b, left };
                return;
            }
            if !busy {
                body.cutscene_anim.clear_posture();
            }
            *seat = Seat::Standing;
        }
    }
}
