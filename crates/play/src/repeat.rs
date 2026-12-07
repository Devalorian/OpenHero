//! Hold to keep attacking (Dragon Age: Inquisition's right trigger, a held
//! mouse button): while the button is held, the basic attack is used again
//! each time the sim says it can be, with no need to re-press.

#[derive(Debug, Default, Clone, Copy)]
pub struct Repeater {
    held: bool,
}

impl Repeater {
    pub fn press(&mut self) {
        self.held = true;
    }
    pub fn release(&mut self) {
        self.held = false;
    }
    /// Whether the attack button is currently held down.
    pub fn is_held(&self) -> bool {
        self.held
    }
    /// Call each tick with whether the attack could start now. True means
    /// issue its `Intent::Use` this tick.
    pub fn tick(&mut self, ready: bool) -> bool {
        self.held && ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_only_while_held_and_ready() {
        let mut r = Repeater::default();
        assert!(!r.tick(true));
        r.press();
        assert!(r.tick(true));
        assert!(!r.tick(false), "waits out the swing");
        assert!(r.tick(true));
        r.release();
        assert!(!r.tick(true));
    }
}
