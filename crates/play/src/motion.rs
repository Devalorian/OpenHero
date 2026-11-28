//! The motion vocabulary: `data/abilities/motions.txt`, our own design, with
//! nothing from the game in it but the ids the game itself gives.
//!
//! Abilities share a small set of body motions: one overhead chop plays for a
//! dozen abilities across classes. The vocabulary names those motions so a
//! clip can be bound once and played by every ability that shares it.
//!
//! A motion's clip and the abilities bound to it are filled from the player's
//! own install, like the clips themselves: an ability is named the way the
//! GOM names it (`abl.…`) and hashed here exactly as the rotation hashes one
//! ([`crate::rotation::ability`]), so a motion is keyed by the id the install
//! gives the ability, never by a display name typed from memory. The shipped
//! file binds no ability at all.
//!
//! ```text
//! # motion id | what the body does | clip | abilities
//! motion.melee.chop | One heavy saber cut, overhead or diagonal, ending low | - | -
//! ```
//!
//! Casts, channels and instants are properties of an ability, not the motion:
//! most motions can be used by any of the three, and the clip is what decides
//! how long it runs.

use crate::AbilityId;
use crate::rotation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motion {
    /// Ours, stable: `motion.<kind>.<name>`.
    pub id: String,
    /// What the body does, in our own words.
    pub about: String,
    /// Bound from the player's install; never shipped.
    pub clip: Option<String>,
    /// The ids of the abilities that play it, from the install (`abl.…`
    /// names, hashed). Empty until bound from the player's own files.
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
            let mut abilities = Vec::new();
            for name in f[3].split(',').map(str::trim) {
                if name.is_empty() || name == "-" {
                    continue;
                }
                if !name.starts_with("abl.") {
                    return Err(err("an ability is named as the install names it (`abl.…`)"));
                }
                abilities.push(rotation::ability(name));
            }
            motions.push(Motion {
                id: f[0].to_string(),
                about: f[1].to_string(),
                clip: (f[2] != "-" && !f[2].is_empty()).then(|| f[2].to_string()),
                abilities,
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

    /// The motion an install's ability belongs to, once it is bound.
    pub fn of_ability(&self, ability: AbilityId) -> Option<&Motion> {
        self.motions.iter().find(|m| m.abilities.contains(&ability))
    }

    /// Binds an ability the install names (`abl.…`) to a motion. False when
    /// no motion has that id.
    pub fn bind(&mut self, motion: &str, ability: &str) -> bool {
        let id = rotation::ability(ability);
        let Some(m) = self.motions.iter_mut().find(|m| m.id == motion) else {
            return false;
        };
        if !m.abilities.contains(&id) {
            m.abilities.push(id);
        }
        true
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
motion.melee.combo | Several rapid strikes | - | abl.knight.slash, abl.warrior.slash\n";

    #[test]
    fn reads_a_motion() {
        let m = Motions::parse(VOCABULARY).unwrap();
        assert_eq!(m.motions.len(), 2);
        let chop = m.get("motion.melee.chop").unwrap();
        assert_eq!(chop.about, "One heavy cut");
        assert_eq!(chop.clip, None);
        assert!(chop.abilities.is_empty());
        let combo = m.get("motion.melee.combo").unwrap();
        assert_eq!(
            combo.abilities,
            vec![
                rotation::ability("abl.knight.slash"),
                rotation::ability("abl.warrior.slash")
            ]
        );
    }

    #[test]
    fn binds_from_the_installs_names() {
        let mut m = Motions::parse(VOCABULARY).unwrap();
        assert!(m.bind("motion.melee.chop", "abl.knight.overhead_slash"));
        assert_eq!(
            m.of_ability(rotation::ability("abl.knight.overhead_slash"))
                .unwrap()
                .id,
            "motion.melee.chop"
        );
        // Binding the same ability twice keeps one id, and an unknown motion
        // is refused rather than created.
        assert!(m.bind("motion.melee.chop", "abl.knight.overhead_slash"));
        assert_eq!(m.get("motion.melee.chop").unwrap().abilities.len(), 1);
        assert!(!m.bind("motion.none", "abl.knight.overhead_slash"));
        assert!(m.of_ability(rotation::ability("abl.unknown")).is_none());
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
        // A display name is not an ability: only the install's own names are.
        let e = Motions::parse("motion.x | y | - | Sundering Strike").unwrap_err();
        assert!(e.message.contains("abl."));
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
                x.abilities.is_empty(),
                "{} ships abilities; they are bound from the install",
                x.id
            );
        }
        assert!(m.get("motion.none").is_some());
        assert!(m.get("motion.melee.chop").is_some());
        assert!(m.get("motion.tech.cover").is_some());
    }
}
