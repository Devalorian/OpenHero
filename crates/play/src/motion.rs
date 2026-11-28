//! The motion vocabulary: `data/abilities/motions.txt`, our own design, with
//! nothing from the game in it but the ids and animation names the game itself
//! gives.
//!
//! Abilities share a small set of body motions: one overhead chop plays for a
//! dozen abilities across classes. The vocabulary names those motions so a
//! clip can be bound once and played by every ability that shares it.
//!
//! A motion is bound to an **animation**, not to a list of abilities: your
//! install gives each `abl.…` record the animation it plays, and every ability
//! with that animation follows from one binding. `tor motions` prints those
//! groups from your own files, so an animation is chosen from what the install
//! holds rather than from memory. [`Motions::assign`] then fills the motion
//! with the abilities that play it, keyed by the id the install gives each one
//! (its `abl.…` name, hashed as the rotation hashes one).
//!
//! A motion's clip and its animations are filled from the player's own files
//! and are never shipped. A player's own file, laid over the compiled one by
//! [`Motions::overlay`], can bind any motion without a rebuild:
//!
//! ```text
//! # motion id | what the body does | clip | animations
//! motion.melee.chop | One heavy saber cut, overhead or diagonal, ending low | - | -
//! ```
//!
//! Casts, channels and instants are properties of an ability, not the motion:
//! most motions can be used by any of the three, and the clip is what decides
//! how long it runs.

use crate::AbilityId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motion {
    /// Ours, stable: `motion.<kind>.<name>`.
    pub id: String,
    /// What the body does, in our own words.
    pub about: String,
    /// Bound from the player's install; never shipped.
    pub clip: Option<String>,
    /// The animation names this motion is bound to, as your install's ability
    /// records spell them. Empty until bound from the player's own files.
    pub animations: Vec<String>,
    /// The ids of the abilities that play it, filled from the install once an
    /// animation is bound (`assign`). Never read from the file.
    pub abilities: Vec<AbilityId>,
}

#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Motions {
    pub motions: Vec<Motion>,
}

impl Motions {
    pub fn parse(text: &str) -> Result<Motions, ParseError> {
        let mut motions = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: &str| ParseError {
                line: n + 1,
                message: m.to_string(),
            };
            let f: Vec<&str> = line.split('|').map(str::trim).collect();
            if f.len() != 4 {
                return Err(err("expected 4 fields, `|` separated"));
            }
            if !f[0].starts_with("motion.") {
                return Err(err("a motion id starts with `motion.`"));
            }
            if f[1].is_empty() {
                return Err(err("a motion needs a description"));
            }
            let mut animations = Vec::new();
            for animation in f[3].split(',').map(str::trim) {
                if animation.is_empty() || animation == "-" {
                    continue;
                }
                animations.push(animation.to_string());
            }
            motions.push(Motion {
                id: f[0].to_string(),
                about: f[1].to_string(),
                clip: (f[2] != "-" && !f[2].is_empty()).then(|| f[2].to_string()),
                animations,
                abilities: Vec::new(),
            });
        }
        Ok(Motions { motions })
    }

    pub fn get(&self, id: &str) -> Option<&Motion> {
        self.motions.iter().find(|m| m.id == id)
    }

    /// The clip a motion plays, once the player's install has bound one.
    pub fn clip(&self, id: &str) -> Option<&str> {
        self.get(id).and_then(|m| m.clip.as_deref())
    }

    /// The motion bound to an animation your install's ability records name.
    pub fn of_animation(&self, animation: &str) -> Option<&Motion> {
        self.motions
            .iter()
            .find(|m| m.animations.iter().any(|a| a == animation))
    }

    /// The motion an install's ability belongs to, once it is filled.
    pub fn of_ability(&self, ability: AbilityId) -> Option<&Motion> {
        self.motions.iter().find(|m| m.abilities.contains(&ability))
    }

    /// Binds a motion to one of your install's animations. False when no motion
    /// has that id.
    pub fn bind(&mut self, motion: &str, animation: &str) -> bool {
        let Some(m) = self.motions.iter_mut().find(|m| m.id == motion) else {
            return false;
        };
        if !m.animations.iter().any(|a| a == animation) {
            m.animations.push(animation.to_string());
        }
        true
    }

    /// Lays a player's own file over this one, motion by motion: a motion the
    /// player's file names replaces the compiled one whole (its clip and its
    /// animations), so a binding works without a rebuild, and a motion only
    /// the player's file names is added after the rest. Order is kept.
    pub fn overlay(&mut self, player: Motions) {
        for motion in player.motions {
            match self.motions.iter_mut().find(|m| m.id == motion.id) {
                Some(slot) => *slot = motion,
                None => self.motions.push(motion),
            }
        }
    }

    /// Adds every ability that plays `animation` to the motions bound to it.
    /// Returns how many motions were given abilities.
    pub fn assign(&mut self, animation: &str, abilities: &[AbilityId]) -> usize {
        let mut filled = 0;
        for m in &mut self.motions {
            if !m.animations.iter().any(|a| a == animation) {
                continue;
            }
            for id in abilities {
                if !m.abilities.contains(id) {
                    m.abilities.push(*id);
                }
            }
            filled += 1;
        }
        filled
    }
}

/// The shipped vocabulary, for the viewer and tests.
pub const MOTIONS_TEXT: &str = include_str!("../../../data/abilities/motions.txt");

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const VOCABULARY: &str = "# comment\n\
motion.melee.chop | One heavy cut | - | -\n\
motion.melee.combo | Several rapid strikes | - | 2h_flurry, 1h_flurry\n";

    #[test]
    fn reads_a_motion() {
        let m = Motions::parse(VOCABULARY).unwrap();
        assert_eq!(m.motions.len(), 2);
        let chop = m.get("motion.melee.chop").unwrap();
        assert_eq!(chop.about, "One heavy cut");
        assert_eq!(chop.clip, None);
        assert!(chop.animations.is_empty());
        assert!(chop.abilities.is_empty());
        assert_eq!(
            m.get("motion.melee.combo").unwrap().animations,
            vec!["2h_flurry".to_string(), "1h_flurry".to_string()]
        );
        assert_eq!(
            m.of_animation("1h_flurry").unwrap().id,
            "motion.melee.combo"
        );
        assert!(m.of_animation("nothing").is_none());
    }

    #[test]
    fn binds_an_animation_and_fills_its_abilities() {
        let mut m = Motions::parse(VOCABULARY).unwrap();
        assert!(m.bind("motion.melee.chop", "2h_chop"));
        assert!(m.bind("motion.melee.chop", "2h_chop"));
        assert_eq!(m.get("motion.melee.chop").unwrap().animations.len(), 1);
        assert!(!m.bind("motion.none", "2h_chop"));

        let chop = crate::rotation::ability("abl.knight.slash");
        let flurry = crate::rotation::ability("abl.knight.blade_barrage");
        assert_eq!(m.assign("2h_chop", &[chop]), 1);
        assert_eq!(m.assign("2h_flurry", &[flurry]), 1);
        assert_eq!(m.of_ability(chop).unwrap().id, "motion.melee.chop");
        assert_eq!(m.of_ability(flurry).unwrap().id, "motion.melee.combo");
        assert!(
            m.of_ability(crate::rotation::ability("abl.unknown"))
                .is_none()
        );
        // Assigning the same group again adds nothing twice.
        m.assign("2h_chop", &[chop]);
        assert_eq!(m.get("motion.melee.chop").unwrap().abilities, vec![chop]);
        // An animation no motion is bound to changes nothing.
        assert_eq!(m.assign("nothing", &[chop]), 0);
    }

    #[test]
    fn a_players_file_overrides_motion_by_motion() {
        let mut m = Motions::parse(VOCABULARY).unwrap();
        m.bind("motion.melee.chop", "2h_chop");
        let player = Motions::parse(
            "motion.melee.chop | One heavy cut, mine | saber_chop | 2h_chop, 1h_chop\n\
             motion.mine.flourish | A flourish of my own | - | fancy\n",
        )
        .unwrap();
        m.overlay(player);
        let chop = m.get("motion.melee.chop").unwrap();
        assert_eq!(chop.about, "One heavy cut, mine");
        assert_eq!(chop.clip.as_deref(), Some("saber_chop"));
        assert_eq!(chop.animations, vec!["2h_chop", "1h_chop"]);
        // A motion the player's file does not name is left as it was, and one
        // only the player's file names is added after the rest.
        assert_eq!(m.get("motion.melee.combo").unwrap().animations.len(), 2);
        assert_eq!(m.motions.last().unwrap().id, "motion.mine.flourish");
        assert_eq!(m.motions.len(), 3);
        assert_eq!(m.of_animation("1h_chop").unwrap().id, "motion.melee.chop");
    }

    #[test]
    fn a_bad_line_names_itself() {
        let e = Motions::parse("a | b | c").unwrap_err();
        assert_eq!(e.line, 1);
        assert!(e.message.contains("4 fields"));
        let e = Motions::parse("melee.chop | x | - | -").unwrap_err();
        assert!(e.message.contains("motion."));
        let e = Motions::parse("\n\nmotion.x |  | - | -").unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("description"));
    }

    #[test]
    fn the_shipped_vocabulary_holds_together() {
        let m = Motions::parse(MOTIONS_TEXT).unwrap();
        assert!(m.motions.len() >= 40, "only {} motions", m.motions.len());
        let mut ids = HashSet::new();
        for x in &m.motions {
            assert!(ids.insert(x.id.clone()), "duplicate motion {}", x.id);
            assert!(!x.about.is_empty(), "{} has no description", x.id);
            assert!(
                x.clip.is_none(),
                "{} ships a clip; clips come from the install",
                x.id
            );
            assert!(
                x.animations.is_empty(),
                "{} ships an animation; it is bound from the install",
                x.id
            );
            assert!(x.abilities.is_empty(), "{} ships abilities", x.id);
        }
        assert!(m.get("motion.none").is_some());
        assert!(m.get("motion.melee.chop").is_some());
        assert!(m.get("motion.tech.cover").is_some());
    }
}
