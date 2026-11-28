//! Small vector, quaternion and rigid-transform types.
//!
//! Quaternions are kept as (x, y, z, w), as KJK's clip keys and model nodes
//! keep them (`asset_odyssey::anim::NodeTrack`, `NodeIr::rotation`). KOTOR's
//! placed cameras store (w, x, y, z); [`Quat::to_wxyz`] gives that order.

/// A 3D vector.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl V3 {
    pub const ZERO: V3 = V3::new(0.0, 0.0, 0.0);
    pub const X: V3 = V3::new(1.0, 0.0, 0.0);
    pub const Y: V3 = V3::new(0.0, 1.0, 0.0);
    pub const Z: V3 = V3::new(0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32) -> V3 {
        V3 { x, y, z }
    }

    pub fn from_array([x, y, z]: [f32; 3]) -> V3 {
        V3 { x, y, z }
    }

    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    pub fn dot(self, other: V3) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: V3) -> V3 {
        V3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// This vector at length 1; `None` when it is (almost) zero.
    pub fn normalized(self) -> Option<V3> {
        let length = self.length();
        (length > 1e-6).then(|| self * (1.0 / length))
    }

    /// The straight-line blend from `self` (at 0) to `other` (at 1).
    pub fn lerp(self, other: V3, t: f32) -> V3 {
        self + (other - self) * t
    }
}

impl std::ops::Add for V3 {
    type Output = V3;
    fn add(self, other: V3) -> V3 {
        V3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl std::ops::Sub for V3 {
    type Output = V3;
    fn sub(self, other: V3) -> V3 {
        V3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl std::ops::Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        V3::new(-self.x, -self.y, -self.z)
    }
}

impl std::ops::Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, scale: f32) -> V3 {
        V3::new(self.x * scale, self.y * scale, self.z * scale)
    }
}

/// A rotation as a unit quaternion (x, y, z, w).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Quat {
        Quat::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Quat = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    /// The turn of `degrees` about `axis` (any length but zero), by the
    /// right-hand rule.
    pub fn from_axis_degrees(axis: V3, degrees: f32) -> Quat {
        let axis = axis.normalized().unwrap_or(V3::Z);
        let half = degrees.to_radians() * 0.5;
        let (sin, cos) = half.sin_cos();
        Quat {
            x: axis.x * sin,
            y: axis.y * sin,
            z: axis.z * sin,
            w: cos,
        }
    }

    /// The rotation whose matrix has the columns `x`, `y` and `z` (each of
    /// length 1, square to the others, `x × y = z`).
    pub fn from_columns(x: V3, y: V3, z: V3) -> Quat {
        let trace = x.x + y.y + z.z;
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Quat {
                w: 0.25 * s,
                x: (y.z - z.y) / s,
                y: (z.x - x.z) / s,
                z: (x.y - y.x) / s,
            }
        } else if x.x > y.y && x.x > z.z {
            let s = (1.0 + x.x - y.y - z.z).sqrt() * 2.0;
            Quat {
                w: (y.z - z.y) / s,
                x: 0.25 * s,
                y: (y.x + x.y) / s,
                z: (z.x + x.z) / s,
            }
        } else if y.y > z.z {
            let s = (1.0 + y.y - x.x - z.z).sqrt() * 2.0;
            Quat {
                w: (z.x - x.z) / s,
                x: (y.x + x.y) / s,
                y: 0.25 * s,
                z: (z.y + y.z) / s,
            }
        } else {
            let s = (1.0 + z.z - x.x - y.y).sqrt() * 2.0;
            Quat {
                w: (x.y - y.x) / s,
                x: (z.x + x.z) / s,
                y: (z.y + y.z) / s,
                z: 0.25 * s,
            }
        };
        q.normalized()
    }

    pub fn normalized(self) -> Quat {
        let length = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if length < 1e-9 {
            return Quat::IDENTITY;
        }
        let inv = 1.0 / length;
        Quat {
            x: self.x * inv,
            y: self.y * inv,
            z: self.z * inv,
            w: self.w * inv,
        }
    }

    /// The opposite turn (for a unit quaternion, its conjugate).
    pub fn inverse(self) -> Quat {
        Quat {
            x: -self.x,
            y: -self.y,
            z: -self.z,
            w: self.w,
        }
    }

    pub fn dot(self, other: Quat) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z + self.w * other.w
    }

    /// `v` turned by this rotation.
    pub fn rotate(self, v: V3) -> V3 {
        let axis = V3::new(self.x, self.y, self.z);
        let t = axis.cross(v) * 2.0;
        v + t * self.w + axis.cross(t)
    }

    /// The smooth blend from `self` (at 0) to `other` (at 1), the short way
    /// round.
    pub fn slerp(self, other: Quat, t: f32) -> Quat {
        let mut other = other;
        let mut cos = self.dot(other);
        if cos < 0.0 {
            other = Quat {
                x: -other.x,
                y: -other.y,
                z: -other.z,
                w: -other.w,
            };
            cos = -cos;
        }
        if cos > 0.9995 {
            // Nearly the same turn: a straight blend is exact enough.
            return Quat {
                x: self.x + (other.x - self.x) * t,
                y: self.y + (other.y - self.y) * t,
                z: self.z + (other.z - self.z) * t,
                w: self.w + (other.w - self.w) * t,
            }
            .normalized();
        }
        let angle = cos.acos();
        let sin = angle.sin();
        let a = ((1.0 - t) * angle).sin() / sin;
        let b = (t * angle).sin() / sin;
        Quat {
            x: self.x * a + other.x * b,
            y: self.y * a + other.y * b,
            z: self.z * a + other.z * b,
            w: self.w * a + other.w * b,
        }
    }

    pub fn to_xyzw(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }

    /// The order KOTOR's GIT `CameraList` stores (`asset_odyssey::module::Camera`).
    pub fn to_wxyz(self) -> [f32; 4] {
        [self.w, self.x, self.y, self.z]
    }

    /// Whether two quaternions are the same turn (`q` and `−q` are).
    pub fn same_turn(self, other: Quat, tolerance: f32) -> bool {
        self.dot(other).abs() > 1.0 - tolerance
    }
}

impl std::ops::Mul for Quat {
    type Output = Quat;
    /// `self` after `other`: `(a * b).rotate(v) == a.rotate(b.rotate(v))`.
    fn mul(self, o: Quat) -> Quat {
        Quat {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }
}

/// A place and a turn: a point `p` in this transform's own space is
/// `translation + rotation.rotate(p)` in its parent's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Transform {
    pub translation: V3,
    pub rotation: Quat,
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        translation: V3::ZERO,
        rotation: Quat::IDENTITY,
    };

    pub fn new(translation: V3, rotation: Quat) -> Transform {
        Transform {
            translation,
            rotation,
        }
    }

    /// `point`, given in this transform's space, in its parent's.
    pub fn apply(self, point: V3) -> V3 {
        self.translation + self.rotation.rotate(point)
    }

    /// `child`, given in this transform's space, in its parent's: the
    /// transform that does `child` first, then `self`.
    pub fn then(self, child: Transform) -> Transform {
        Transform {
            translation: self.apply(child.translation),
            rotation: (self.rotation * child.rotation).normalized(),
        }
    }

    /// The transform that undoes this one.
    pub fn inverse(self) -> Transform {
        let rotation = self.rotation.inverse();
        Transform {
            translation: -rotation.rotate(self.translation),
            rotation,
        }
    }
}

/// Approximate equality, for tests here and in crates that use these types.
pub fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

/// Approximate equality of vectors, for tests.
pub fn close_v3(a: V3, b: V3, tolerance: f32) -> bool {
    close(a.x, b.x, tolerance) && close(a.y, b.y, tolerance) && close(a.z, b.z, tolerance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_about_z_takes_x_to_y() {
        let q = Quat::from_axis_degrees(V3::Z, 90.0);
        assert!(close_v3(q.rotate(V3::X), V3::Y, 1e-6));
    }

    #[test]
    fn product_applies_right_first() {
        let a = Quat::from_axis_degrees(V3::Z, 90.0);
        let b = Quat::from_axis_degrees(V3::X, 90.0);
        let v = V3::new(0.3, -1.2, 0.7);
        assert!(close_v3((a * b).rotate(v), a.rotate(b.rotate(v)), 1e-5));
    }

    #[test]
    fn columns_round_trip() {
        let q = (Quat::from_axis_degrees(V3::new(1.0, 2.0, -0.5), 73.0)).normalized();
        let back = Quat::from_columns(q.rotate(V3::X), q.rotate(V3::Y), q.rotate(V3::Z));
        assert!(q.same_turn(back, 1e-5));
    }

    #[test]
    fn transform_inverse_undoes() {
        let t = Transform::new(
            V3::new(4.0, -2.0, 1.5),
            Quat::from_axis_degrees(V3::Z, 130.0),
        );
        let p = V3::new(0.5, 7.0, -3.0);
        assert!(close_v3(t.inverse().apply(t.apply(p)), p, 1e-5));
        let id = t.then(t.inverse());
        assert!(close_v3(id.translation, V3::ZERO, 1e-5));
        assert!(id.rotation.same_turn(Quat::IDENTITY, 1e-6));
    }

    #[test]
    fn slerp_halfway_is_half_the_turn() {
        let a = Quat::IDENTITY;
        let b = Quat::from_axis_degrees(V3::Z, 120.0);
        let half = a.slerp(b, 0.5);
        assert!(half.same_turn(Quat::from_axis_degrees(V3::Z, 60.0), 1e-6));
    }

    #[test]
    fn slerp_takes_the_short_way() {
        let a = Quat::from_axis_degrees(V3::Z, 170.0);
        let b = Quat::from_axis_degrees(V3::Z, -170.0);
        let half = a.slerp(b, 0.5);
        assert!(half.same_turn(Quat::from_axis_degrees(V3::Z, 180.0), 1e-5));
    }

    #[test]
    fn turns_compose_in_rotation_order() {
        let half = Quat::from_axis_degrees(V3::Z, 90.0);
        let full = half * half;
        let x = full.rotate(V3::X);
        assert!((x - -V3::X).length() < 1e-5, "two quarter turns: {x:?}");
        // a * b turns by b, then by a.
        let a = Quat::from_axis_degrees(V3::X, 30.0);
        let b = Quat::from_axis_degrees(V3::Z, 60.0);
        let by_product = (a * b).rotate(V3::Y);
        let by_steps = a.rotate(b.rotate(V3::Y));
        assert!(
            (by_product - by_steps).length() < 1e-5,
            "{by_product:?} vs {by_steps:?}"
        );
        // The identity changes nothing either way.
        let same = (a * Quat::IDENTITY).rotate(V3::Y);
        assert!((same - a.rotate(V3::Y)).length() < 1e-6);
    }
}
