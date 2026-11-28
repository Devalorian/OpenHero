//! Camera modes. The renderer reads `Rig` each frame; switching mode keeps
//! the camera where it is, so the toggle never jumps.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// SWTOR-style: free cursor, orbit while a mouse button is held,
    /// character turns with the camera only while moving.
    #[default]
    Classic,
    /// ESO/WildStar-style: cursor locked, the character faces where the
    /// camera looks, a reticle in the middle picks targets.
    Action,
}

#[derive(Debug, Clone, Copy)]
pub struct Rig {
    pub mode: Mode,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Over-the-shoulder offset in the action camera (metres right).
    pub shoulder: f32,
    /// The cursor is free (classic, or `ShowCursor` held in action mode).
    pub cursor_free: bool,
}

impl Default for Rig {
    fn default() -> Self {
        Rig {
            mode: Mode::Classic,
            yaw: 0.0,
            pitch: -0.38,
            distance: 6.5,
            shoulder: 0.0,
            cursor_free: true,
        }
    }
}

pub const PITCH_LIMIT: f32 = 1.3;

impl Rig {
    pub fn toggle(&mut self) {
        self.mode = match self.mode {
            Mode::Classic => Mode::Action,
            Mode::Action => Mode::Classic,
        };
        self.cursor_free = self.mode == Mode::Classic;
        self.shoulder = if self.mode == Mode::Action { 0.6 } else { 0.0 };
    }

    /// Applies a frame's look. In classic mode the mouse only looks while
    /// `orbit_held`; a gamepad's stick always looks, in either mode.
    pub fn look(&mut self, dx: f32, dy: f32, orbit_held: bool, from_pad: bool) {
        let active = match self.mode {
            Mode::Action => !self.cursor_free,
            Mode::Classic => orbit_held,
        } || from_pad;
        if !active {
            return;
        }
        self.yaw = (self.yaw + dx).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch - dy).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Where the camera looks, as a unit vector (Z up, yaw 0 along +Y).
    pub fn forward(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        [sy * cp, cy * cp, sp]
    }

    /// Whether the character should turn to face the camera's yaw now.
    pub fn character_follows(&self, moving: bool) -> bool {
        self.mode == Mode::Action || moving
    }
}

/// Stick or keys (x right, y forward, relative to the camera) turned into
/// sim-space directions by the camera's yaw.
pub fn camera_relative(x: f32, y: f32, yaw: f32) -> (f32, f32) {
    let (s, c) = yaw.sin_cos();
    // yaw 0 looks along +y; positive yaw turns toward +x.
    (x * c + y * s, -x * s + y * c)
}

/// Height of the point the camera orbits, above the character's feet.
pub const EYE_HEIGHT: f32 = 1.6;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_differ_in_who_looks() {
        let mut r = Rig::default();
        r.look(0.5, 0.0, false, false);
        assert_eq!(
            r.yaw, 0.0,
            "classic: mouse without a held button doesn't orbit"
        );
        r.look(0.5, 0.0, false, true);
        assert!(r.yaw > 0.0, "a stick always looks");
        r.toggle();
        assert!(!r.cursor_free);
        let before = r.yaw;
        r.look(0.5, 10.0, false, false);
        assert!(r.yaw > before && r.pitch == -PITCH_LIMIT);
    }
}
