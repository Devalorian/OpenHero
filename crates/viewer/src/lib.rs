//! What the viewer needs that can be tested without a window: device names
//! into `input`'s, sim space into Bevy's, the camera's place, the demo arena.

pub mod appearance;
pub mod dds;
pub mod materials;
pub mod model;
pub mod options;
pub mod talk;

use bevy::input::gamepad::GamepadButton;
use bevy::input::keyboard::KeyCode;
use bevy::math::{Quat, Vec3};
use play::camera::Rig;
use swtor_prep::camera::CameraPose;

/// The camera's walk around the character, the area play report and the
/// practice arena are all in crates that need no window, so they are tested
/// there; these are the names the viewer and its log use.
pub use play::camera::{EYE_HEIGHT, camera_relative};
pub use sim::demo::{
    BASIC_ATTACK, DEMO_ROTATION, DEMO_SLOTS, FOE_BOLT, FOE_HEAVY, FOE_SLASH, FOE_ZAP, PLAYER,
    demo_world,
};
pub use swtor_world::areas::{area_in_play, area_play_report};

/// A key as `input` names it: Bevy's own name (`KeyW`, `Digit1`, `Tab`).
pub fn key_name(k: KeyCode) -> String {
    format!("{k:?}")
}

/// Bevy's pad buttons as `input`'s. Bevy calls the bumpers `LeftTrigger`
/// and `RightTrigger` and the analog triggers `...Trigger2`; the analog
/// triggers come in as axes instead (`input::PadAxis`), so they map to none.
pub fn pad_button(b: GamepadButton) -> Option<input::PadButton> {
    use input::PadButton as P;
    Some(match b {
        GamepadButton::South => P::South,
        GamepadButton::East => P::East,
        GamepadButton::West => P::West,
        GamepadButton::North => P::North,
        GamepadButton::LeftTrigger => P::LeftBumper,
        GamepadButton::RightTrigger => P::RightBumper,
        GamepadButton::Select => P::Select,
        GamepadButton::Start => P::Start,
        GamepadButton::LeftThumb => P::LeftStick,
        GamepadButton::RightThumb => P::RightStick,
        GamepadButton::DPadUp => P::DPadUp,
        GamepadButton::DPadDown => P::DPadDown,
        GamepadButton::DPadLeft => P::DPadLeft,
        GamepadButton::DPadRight => P::DPadRight,
        _ => return None,
    })
}

/// Sim space (centimetres; x right, y forward, z up) to Bevy's (metres;
/// x right, y up, -z forward).
pub fn to_bevy(p: [i32; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[2] as f32, -(p[1] as f32)) / 100.0
}

/// A direction in `play`'s space (z up, y forward) to Bevy's.
pub fn dir_to_bevy(d: [f32; 3]) -> Vec3 {
    Vec3::new(d[0], d[2], -d[1])
}

/// Back to `play`'s space, for the reticle's eye and look direction.
pub fn from_bevy(v: Vec3) -> [f32; 3] {
    [v.x * 100.0, -v.z * 100.0, v.y * 100.0]
}

/// Bevy metres to `play`'s space (metres, x right, y forward, z up).
fn metres_to_play(v: Vec3) -> [f32; 3] {
    [v.x, -v.z, v.y]
}

/// `play`'s space back to Bevy metres.
fn metres_to_bevy(p: [f32; 3]) -> Vec3 {
    Vec3::new(p[0], p[2], -p[1])
}

/// Where the camera stands and what it looks at, in Bevy space. The maths is
/// `play::camera::orbit`'s; this turns its answer into Bevy's axes.
pub fn camera_pose(rig: &Rig, feet: Vec3) -> (Vec3, Vec3) {
    let (eye, look) = play::camera::orbit(rig, metres_to_play(feet));
    (metres_to_bevy(eye), metres_to_bevy(look))
}

/// A conversation camera's pose in Bevy space: the eye, the camera's turn,
/// and its vertical field of view in degrees (0 when the mark stored none).
///
/// The pose is in game space: metres, Z up, forward +Y, with the camera's
/// own frame the same as a camera's everywhere (looking down its local −Z
/// with +Y up). Game (x, y, z) is Bevy (x, z, −y), a quarter turn about X,
/// and the camera's own frame takes the same quarter turn.
pub fn talk_camera(pose: &CameraPose) -> (Vec3, Quat, f32) {
    let view = swtor_world::talk::view(pose);
    let turn = view.turn;
    (
        Vec3::from_array(view.eye),
        Quat::from_xyzw(turn.x, turn.y, turn.z, turn.w),
        view.field_of_view,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_agree() {
        assert_eq!(to_bevy([100, 200, 50]), Vec3::new(1.0, 0.5, -2.0));
        assert_eq!(from_bevy(Vec3::new(1.0, 0.5, -2.0)), [100.0, 200.0, 50.0]);
        // Facing forward, the stick's forward is the sim's +y.
        let (x, y) = camera_relative(0.0, 1.0, 0.0);
        assert!(x.abs() < 1e-6 && (y - 1.0).abs() < 1e-6);
        // Turned a quarter right, forward becomes +x.
        let (x, y) = camera_relative(0.0, 1.0, std::f32::consts::FRAC_PI_2);
        assert!((x - 1.0).abs() < 1e-6 && y.abs() < 1e-6);
    }

    #[test]
    fn keys_and_buttons() {
        assert_eq!(key_name(KeyCode::KeyW), "KeyW");
        assert_eq!(key_name(KeyCode::Digit1), "Digit1");
        assert_eq!(
            pad_button(GamepadButton::LeftTrigger),
            Some(input::PadButton::LeftBumper)
        );
        assert_eq!(pad_button(GamepadButton::LeftTrigger2), None);
    }
}
