//! Where the dialogue wheel's replies stand, and which one the pointer or
//! stick picks.
//!
//! The wheel has six slots, three down each side, as SWTOR's does. A reply
//! takes the slot SWTOR's data gives it, else the first free one in
//! [`FILL_ORDER`]. It follows the power wheel's conventions
//! (`ui::screens::wheel`): bearings in degrees clockwise from straight up,
//! lengths as fractions of the frame's height (H), and a pointer that must
//! leave the centre by [`DEAD_IN`] to light a slot and come back inside
//! [`DEAD_OUT`] to clear it. Screen coordinates here have x to the right
//! and y down, from the wheel's centre.
//!
//! The number keys keep taking replies in the conversation's own order (as
//! `dialogue_view::ReplyInput` does), whatever slot each stands in.

/// How many slots the wheel has.
pub const SLOTS: usize = 6;

/// Each slot's bearing, in degrees clockwise from straight up: the right
/// side top to bottom, then the left side bottom to top. [verify] against
/// how SWTOR's data numbers its slots, and reorder this table to match.
pub const BEARINGS: [f32; SLOTS] = [45.0, 90.0, 135.0, 225.0, 270.0, 315.0];

/// The order free slots are filled for replies whose slot the data does
/// not give: the right side top to bottom, then the left side top to
/// bottom. [verify]
pub const FILL_ORDER: [usize; SLOTS] = [0, 1, 2, 5, 4, 3];

/// The radius to each slot's centre (H).
pub const RADIUS: f32 = 0.12;
/// The gap from a slot's centre to its words (H).
pub const LABEL_GAP: f32 = 0.03;
/// The pointer must be at least this far from the centre to light a slot
/// (H); a lit slot stays lit until it comes back inside [`DEAD_OUT`]. The
/// power wheel's values.
pub const DEAD_IN: f32 = 0.08;
pub const DEAD_OUT: f32 = 0.07;
/// A slot lights when the pointer's bearing is within this many degrees of
/// it (the nearest such slot), and stays lit within [`HOLD_APART`].
pub const PICK_APART: f32 = 40.0;
pub const HOLD_APART: f32 = 50.0;
/// A stick lights a slot past this share of its full push, and lets go
/// inside [`STICK_OUT`].
pub const STICK_IN: f32 = 0.5;
pub const STICK_OUT: f32 = 0.4;

/// How far bearing `a` is from bearing `b`, from -180 to 180 degrees
/// (`ui::screens::wheel::apart`).
pub fn apart(a: f32, b: f32) -> f32 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// The bearing of a screen offset (x right, y down), in degrees clockwise
/// from straight up, 0 to 360.
pub fn bearing([x, y]: [f32; 2]) -> f32 {
    x.atan2(-y).to_degrees().rem_euclid(360.0)
}

/// Which side of the wheel a slot stands on: its words run outward from
/// it, so a right slot's start at its right and a left slot's end at its
/// left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
}

/// One reply on the wheel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The reply's place in the conversation's own order.
    pub reply: usize,
    pub slot: usize,
    /// The slot's centre (H, from the wheel's centre, y down).
    pub centre: [f32; 2],
    /// Where its words start (right side) or end (left side).
    pub label_at: [f32; 2],
    pub side: Side,
}

/// The replies placed on the wheel, and any that found no slot (more than
/// six), in their order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub placed: Vec<Placed>,
    pub overflow: Vec<usize>,
}

impl Layout {
    /// The reply standing in `slot`, if any.
    pub fn in_slot(&self, slot: usize) -> Option<&Placed> {
        self.placed.iter().find(|p| p.slot == slot)
    }
}

/// A slot's centre and its words' anchor.
pub fn slot_spot(slot: usize) -> ([f32; 2], [f32; 2], Side) {
    let angle = BEARINGS[slot % SLOTS].to_radians();
    let (sin, cos) = angle.sin_cos();
    let centre = [RADIUS * sin, -RADIUS * cos];
    let side = if sin >= 0.0 { Side::Right } else { Side::Left };
    let out = match side {
        Side::Right => LABEL_GAP,
        Side::Left => -LABEL_GAP,
    };
    (centre, [centre[0] + out, centre[1]], side)
}

/// The wheel for replies whose wanted slots are `wanted` (in the
/// conversation's order; `None` where the data gives none). A wanted slot
/// already taken, or out of range, falls back to the fill order.
pub fn layout(wanted: &[Option<usize>]) -> Layout {
    let mut taken = [false; SLOTS];
    let mut slot_of: Vec<Option<usize>> = vec![None; wanted.len()];
    for (reply, want) in wanted.iter().enumerate() {
        if let Some(slot) = want.filter(|s| *s < SLOTS && !taken[*s]) {
            taken[slot] = true;
            slot_of[reply] = Some(slot);
        }
    }
    for slot_of_reply in slot_of.iter_mut().filter(|slot| slot.is_none()) {
        if let Some(&slot) = FILL_ORDER.iter().find(|s| !taken[**s]) {
            taken[slot] = true;
            *slot_of_reply = Some(slot);
        }
    }
    let mut out = Layout::default();
    for (reply, slot) in slot_of.into_iter().enumerate() {
        match slot {
            Some(slot) => {
                let (centre, label_at, side) = slot_spot(slot);
                out.placed.push(Placed {
                    reply,
                    slot,
                    centre,
                    label_at,
                    side,
                });
            }
            None => out.overflow.push(reply),
        }
    }
    out
}

/// Which slot the pointer or stick lights, remembered from frame to frame
/// so a highlight does not flicker at an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Picker {
    pub lit: Option<usize>,
}

impl Picker {
    /// The reply lit with the pointer `offset` from the wheel's centre (H,
    /// y down).
    pub fn point(&mut self, layout: &Layout, offset: [f32; 2]) -> Option<usize> {
        let length = (offset[0] * offset[0] + offset[1] * offset[1]).sqrt();
        self.step(layout, offset, length, DEAD_IN, DEAD_OUT)
    }

    /// The reply lit with the stick pushed `stick` (each axis −1 to 1,
    /// y down).
    pub fn stick(&mut self, layout: &Layout, stick: [f32; 2]) -> Option<usize> {
        let length = (stick[0] * stick[0] + stick[1] * stick[1]).sqrt().min(1.0);
        self.step(layout, stick, length, STICK_IN, STICK_OUT)
    }

    fn step(
        &mut self,
        layout: &Layout,
        offset: [f32; 2],
        length: f32,
        inner: f32,
        outer: f32,
    ) -> Option<usize> {
        let still_lit = self.lit.filter(|slot| layout.in_slot(*slot).is_some());
        let threshold = if still_lit.is_some() { outer } else { inner };
        if length < threshold {
            self.lit = None;
            return None;
        }
        let toward = bearing(offset);
        let held = still_lit.filter(|slot| apart(toward, BEARINGS[*slot]).abs() <= HOLD_APART);
        let nearest = layout
            .placed
            .iter()
            .map(|p| (p.slot, apart(toward, BEARINGS[p.slot]).abs()))
            .filter(|(_, off)| *off <= PICK_APART)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(slot, _)| slot);
        // Keep the lit slot while the pointer stays near it, unless another
        // slot is now clearly nearer.
        self.lit = match (held, nearest) {
            (Some(held), Some(near)) if near != held => {
                let held_off = apart(toward, BEARINGS[held]).abs();
                let near_off = apart(toward, BEARINGS[near]).abs();
                if held_off - near_off > HOLD_APART - PICK_APART {
                    Some(near)
                } else {
                    Some(held)
                }
            }
            (Some(held), _) => Some(held),
            (None, near) => near,
        };
        self.lit
            .and_then(|slot| layout.in_slot(slot))
            .map(|p| p.reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(degrees: f32, length: f32) -> [f32; 2] {
        let r = degrees.to_radians();
        [length * r.sin(), -length * r.cos()]
    }

    #[test]
    fn bearings_go_clockwise_from_up() {
        assert!((bearing([0.0, -1.0]) - 0.0).abs() < 1e-4);
        assert!((bearing([1.0, 0.0]) - 90.0).abs() < 1e-4);
        assert!((bearing([0.0, 1.0]) - 180.0).abs() < 1e-4);
        assert!((bearing([-1.0, 0.0]) - 270.0).abs() < 1e-4);
    }

    #[test]
    fn three_replies_fill_the_right_side() {
        let l = layout(&[None, None, None]);
        let slots: Vec<_> = l.placed.iter().map(|p| p.slot).collect();
        assert_eq!(slots, vec![0, 1, 2]);
        assert!(l.placed.iter().all(|p| p.side == Side::Right));
        // Top to bottom.
        assert!(l.placed[0].centre[1] < l.placed[1].centre[1]);
        assert!(l.placed[1].centre[1] < l.placed[2].centre[1]);
        assert!(l.overflow.is_empty());
    }

    #[test]
    fn wanted_slots_win_and_clashes_fall_back() {
        let l = layout(&[Some(4), Some(4), None, Some(9)]);
        assert_eq!(l.placed[0].slot, 4);
        assert_eq!(l.placed[1].slot, 0);
        assert_eq!(l.placed[2].slot, 1);
        assert_eq!(l.placed[3].slot, 2);
        assert_eq!(l.placed[0].side, Side::Left);
        assert!(l.placed[0].label_at[0] < l.placed[0].centre[0]);
    }

    #[test]
    fn a_seventh_reply_overflows() {
        let l = layout(&[None; 7]);
        assert_eq!(l.placed.len(), 6);
        assert_eq!(l.overflow, vec![6]);
    }

    #[test]
    fn pointer_lights_the_nearest_slot_and_holds_it() {
        let l = layout(&[None, None, None]);
        let mut p = Picker::default();
        assert_eq!(p.point(&l, at(80.0, 0.05)), None, "inside the dead zone");
        assert_eq!(p.point(&l, at(80.0, 0.1)), Some(1));
        // Just past halfway to the top slot: still the middle one.
        assert_eq!(p.point(&l, at(64.0, 0.1)), Some(1));
        // Well into the top slot's side.
        assert_eq!(p.point(&l, at(50.0, 0.1)), Some(0));
        // Back toward the centre, but outside DEAD_OUT: held.
        assert_eq!(p.point(&l, at(50.0, 0.075)), Some(0));
        assert_eq!(p.point(&l, at(50.0, 0.06)), None);
    }

    #[test]
    fn pointing_at_an_empty_side_lights_nothing() {
        let l = layout(&[None, None, None]);
        let mut p = Picker::default();
        assert_eq!(p.point(&l, at(270.0, 0.2)), None);
    }

    #[test]
    fn stick_needs_half_a_push() {
        let l = layout(&[None, None]);
        let mut p = Picker::default();
        assert_eq!(p.stick(&l, at(90.0, 0.45)), None);
        assert_eq!(p.stick(&l, at(90.0, 0.6)), Some(1));
        assert_eq!(p.stick(&l, at(90.0, 0.45)), Some(1));
        assert_eq!(p.stick(&l, at(90.0, 0.3)), None);
    }
}
