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

/// Where the camera stands and what it looks at, in Bevy space.
pub fn camera_pose(rig: &Rig, feet: Vec3) -> (Vec3, Vec3) {
    let forward = dir_to_bevy(rig.forward());
    let focus = feet + Vec3::Y * EYE_HEIGHT;
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let eye = focus - forward * rig.distance + right * rig.shoulder;
    (eye, eye + forward)
}

/// A conversation camera's pose in Bevy space: the eye, the camera's turn,
/// and its vertical field of view in degrees (0 when the mark stored none).
///
/// The pose is in game space: metres, Z up, forward +Y, with the camera's
/// own frame the same as a camera's everywhere (looking down its local −Z
/// with +Y up). Game (x, y, z) is Bevy (x, z, −y), a quarter turn about X,
/// and the camera's own frame takes the same quarter turn.
pub fn talk_camera(pose: &CameraPose) -> (Vec3, Quat, f32) {
    let frame = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let eye = Vec3::new(pose.eye.x, pose.eye.z, -pose.eye.y);
    let q = pose.rotation;
    let turn = Quat::from_xyzw(q.x, q.y, q.z, q.w);
    (eye, frame * turn, pose.field_of_view)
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
    fn a_conversation_camera_becomes_bevys_own() {
        use swtor_prep::camera::{CameraPose, hook_rotation};
        use swtor_prep::math::V3;
        // Looking along the game's forward (+Y) with +Z up: in Bevy that is
        // the camera's own frame, looking down -Z with +Y up.
        let pose = CameraPose {
            eye: V3::new(1.0, 2.0, 0.5),
            rotation: hook_rotation(V3::Y, V3::Z),
            field_of_view: 25.0,
        };
        let (eye, rotation, fov) = talk_camera(&pose);
        assert!((eye - Vec3::new(1.0, 0.5, -2.0)).length() < 1e-5, "{eye:?}");
        let forward = rotation * Vec3::NEG_Z;
        assert!(forward.dot(Vec3::NEG_Z) > 0.999, "{forward:?}");
        let up = rotation * Vec3::Y;
        assert!(up.y > 0.999, "{up:?}");
        assert!((fov - 25.0).abs() < 1e-5);
    }

    #[test]
    fn a_turned_conversation_camera_keeps_its_direction() {
        use swtor_prep::camera::{CameraPose, hook_rotation};
        use swtor_prep::math::V3;
        // A mark turned 90 degrees from forward: looking along -X.
        let look = V3::new(-1.0, 0.0, 0.0);
        let pose = CameraPose {
            eye: V3::ZERO,
            rotation: hook_rotation(look, V3::Z),
            field_of_view: 0.0,
        };
        let (_, rotation, fov) = talk_camera(&pose);
        // Game -X is Bevy -X, so the camera looks along Bevy's -X.
        let forward = rotation * Vec3::NEG_Z;
        assert!(forward.dot(Vec3::NEG_X) > 0.999, "{forward:?}");
        assert_eq!(fov, 0.0, "a mark with no field of view says so");
    }

    #[test]
    fn camera_stands_behind() {
        let rig = Rig {
            pitch: 0.0,
            ..Rig::default()
        };
        let (eye, look) = camera_pose(&rig, Vec3::ZERO);
        assert!(eye.z > 0.0, "behind the character (Bevy's forward is -z)");
        assert!(look.z < eye.z);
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
