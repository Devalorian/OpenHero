//! SWTOR's keyboard steering in the classic camera.
//!
//! In SWTOR the forward and back keys move the character along the way it
//! faces, not the way the camera looks. The turn keys (A and D) turn the
//! character, and the camera swings with it. While the right mouse button
//! is held, the character faces where the camera looks, and the turn keys
//! strafe instead. The strafe keys (Q and E) always strafe. Moving backward,
//! straight or at a slant, is slower than running.
//!
//! [`steer`] turns the held keys into a facing, a camera yaw and a sim-space
//! movement. A yaw of 0 looks along +y, and a positive yaw turns toward +x,
//! as in [`crate::camera`].

/// Bearing angle threshold (degrees) separating forward locomotion from
/// backpedaling.
pub const BACKPEDAL_BEARING_DEG: f32 = 95.0;
/// Standard locomotion yaw turn rate (degrees per second).
pub const LOCO_TURN_RATE_DEG: f32 = 360.0;
/// Fast locomotion yaw turn rate (degrees per second).
pub const LOCO_FAST_TURN_RATE_DEG: f32 = 1440.0;

/// Returns whether a relative movement bearing in degrees (`-180..=180`,
/// where `0` is straight ahead) counts as backpedaling under SWTOR's
/// `95.0` degree threshold.
pub fn bearing_is_backpedal(bearing_deg: f32) -> bool {
    let wrapped = (bearing_deg + 180.0).rem_euclid(360.0) - 180.0;
    wrapped.abs() > BACKPEDAL_BEARING_DEG
}

/// The held movement keys, each from -1 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Keys {
    /// Forward (W) is 1 and back (S) is -1.
    pub forward: f32,
    /// The turn keys: right (D) is 1 and left (A) is -1.
    pub turn: f32,
    /// The strafe keys: right (E) is 1 and left (Q) is -1.
    pub strafe: f32,
}

/// The rates [`steer`] uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    /// How fast the turn keys turn the character, in radians a second.
    pub turn: f32,
    /// The share of the run speed kept while moving backward.
    pub backpedal: f32,
    /// How fast the camera swings back behind a character that moves
    /// forward or sideways, as a rate a second (0 leaves the camera alone).
    /// Each second closes this share of the gap, eased.
    pub follow: f32,
}

/// What the keys do this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Steered {
    /// The character's new facing.
    pub facing: f32,
    /// The camera's new yaw.
    pub camera_yaw: f32,
    /// Sim-space movement, x right and y forward, with a length of at most
    /// 1. A backward move is shorter, by the backpedal share.
    pub movement: (f32, f32),
    /// How fast the character turned, in radians a second, positive to the
    /// left (as the animation driver counts it).
    pub turn_rate: f32,
}

/// Steers for one frame of `dt` seconds. `mouse_steer` is whether the right
/// mouse button is held.
pub fn steer(
    keys: Keys,
    mouse_steer: bool,
    facing: f32,
    camera_yaw: f32,
    rates: Rates,
    dt: f32,
) -> Steered {
    let (mut facing, mut camera_yaw) = (facing, camera_yaw);
    let mut side = keys.strafe;
    let mut turned = 0.0;
    if mouse_steer {
        // The character faces the camera, and the turn keys strafe.
        turned = wrap(camera_yaw - facing);
        facing = camera_yaw;
        side += keys.turn;
    } else if keys.turn != 0.0 {
        turned = keys.turn * rates.turn * dt;
        facing += turned;
        camera_yaw += turned;
    }
    let side = side.clamp(-1.0, 1.0);
    let forward = keys.forward.clamp(-1.0, 1.0);
    // Running without a mouse button held swings the camera back behind
    // the character. A backpedal leaves it, so the player can watch what
    // they back away from.
    if !mouse_steer && rates.follow > 0.0 && forward >= 0.0 && (forward != 0.0 || side != 0.0) {
        let k = 1.0 - (-rates.follow * dt).exp();
        camera_yaw += wrap(facing - camera_yaw) * k;
    }
    let movement = local_move(side, forward, rates.backpedal);
    let (s, c) = facing.sin_cos();
    let world = (
        movement.0 * c + movement.1 * s,
        -movement.0 * s + movement.1 * c,
    );
    Steered {
        facing: facing.rem_euclid(std::f32::consts::TAU),
        camera_yaw: camera_yaw.rem_euclid(std::f32::consts::TAU),
        movement: world,
        turn_rate: if dt > 0.0 { -turned / dt } else { 0.0 },
    }
}

/// A move relative to the character's facing (x right, y forward), made at
/// most 1 long, and shortened by the backpedal share when it goes backward.
pub fn local_move(side: f32, forward: f32, backpedal: f32) -> (f32, f32) {
    let len = (side * side + forward * forward).sqrt();
    if len == 0.0 {
        return (0.0, 0.0);
    }
    let scale = if forward < 0.0 { backpedal } else { 1.0 } / len.max(1.0);
    (side * scale, forward * scale)
}

/// An angle wrapped into -π to π.
fn wrap(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    const RATES: Rates = Rates {
        turn: PI,
        backpedal: 0.6,
        follow: 0.0,
    };

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn forward_follows_the_facing_not_the_camera() {
        let keys = Keys {
            forward: 1.0,
            ..Keys::default()
        };
        // The camera looks along +y, and the character faces +x.
        let s = steer(keys, false, FRAC_PI_2, 0.0, RATES, 0.1);
        assert!(near(s.movement.0, 1.0) && near(s.movement.1, 0.0));
        assert!(near(s.facing, FRAC_PI_2) && near(s.camera_yaw, 0.0));
    }

    #[test]
    fn the_turn_keys_turn_the_character_and_the_camera() {
        let keys = Keys {
            turn: 1.0,
            ..Keys::default()
        };
        let s = steer(keys, false, 0.0, 0.0, RATES, 0.5);
        assert!(near(s.facing, FRAC_PI_2) && near(s.camera_yaw, FRAC_PI_2));
        assert_eq!(s.movement, (0.0, 0.0));
        // Turning right is a negative rate for the driver.
        assert!(near(s.turn_rate, -PI));
    }

    #[test]
    fn with_the_mouse_held_the_turn_keys_strafe() {
        let keys = Keys {
            turn: 1.0,
            ..Keys::default()
        };
        let s = steer(keys, true, 0.0, FRAC_PI_2, RATES, 0.1);
        // The character turns to the camera (+x), then strafes right (-y).
        assert!(near(s.facing, FRAC_PI_2));
        assert!(near(s.movement.0, 0.0) && near(s.movement.1, -1.0));
    }

    #[test]
    fn running_swings_the_camera_behind_but_a_backpedal_does_not() {
        let rates = Rates {
            follow: 3.0,
            ..RATES
        };
        let run = Keys {
            forward: 1.0,
            ..Keys::default()
        };
        let mut yaw = FRAC_PI_2;
        for _ in 0..120 {
            yaw = steer(run, false, 0.0, yaw, rates, 1.0 / 60.0).camera_yaw;
        }
        assert!(wrap(yaw).abs() < 0.01, "camera at {yaw}");
        let back = Keys {
            forward: -1.0,
            ..Keys::default()
        };
        let s = steer(back, false, 0.0, FRAC_PI_2, rates, 0.5);
        assert!(near(s.camera_yaw, FRAC_PI_2));
        // Standing still leaves the camera where the player put it.
        let s = steer(Keys::default(), false, 0.0, FRAC_PI_2, rates, 0.5);
        assert!(near(s.camera_yaw, FRAC_PI_2));
    }

    #[test]
    fn backward_is_slower_and_a_diagonal_is_not_faster() {
        assert_eq!(local_move(0.0, -1.0, 0.6), (0.0, -0.6));
        let (x, y) = local_move(1.0, 1.0, 0.6);
        assert!(near((x * x + y * y).sqrt(), 1.0));
        let (x, y) = local_move(1.0, -1.0, 0.6);
        assert!(near((x * x + y * y).sqrt(), 0.6));
        assert_eq!(local_move(1.0, 0.0, 0.6), (1.0, 0.0));
    }

    #[test]
    fn backpedal_bearing_splits_at_95_degrees() {
        assert!(!bearing_is_backpedal(0.0));
        assert!(!bearing_is_backpedal(90.0));
        assert!(!bearing_is_backpedal(95.0));
        assert!(bearing_is_backpedal(96.0));
        assert!(bearing_is_backpedal(-96.0));
        assert!(bearing_is_backpedal(180.0));
    }
}
