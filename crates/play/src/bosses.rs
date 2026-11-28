//! The boss mechanic catalog: `data/bosses/catalog.txt`, read here.
//!
//! One line per mechanic, grouped by instance - the operations and the
//! flashpoints - with what it does and what the group does about it. It exists
//! so the sim can run an encounter's mechanics and so a companion or a
//! training view can explain a fight without a browser.
//!
//! What is here is the shape of a fight, not its numbers: health thresholds,
//! timers, damage and stack counts come from the game and the instance. Names
//! come from public community guides, written out in our own words; an entry
//! whose name the guides only describe is marked "(name unconfirmed)".

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difficulty {
    /// Every difficulty.
    All,
    Story,
    /// Veteran and Master.
    Veteran,
    /// Master only.
    Master,
}

impl Difficulty {
    pub fn parse(s: &str) -> Option<Difficulty> {
        Some(match s {
            "all" => Difficulty::All,
            "story" => Difficulty::Story,
            "veteran" => Difficulty::Veteran,
            "master" => Difficulty::Master,
            _ => return None,
        })
    }

    /// Whether an entry marked with this difficulty exists at `at`.
    /// `All` exists everywhere; `Veteran` also exists in `Master`.
    pub fn exists_at(self, at: Difficulty) -> bool {
        use Difficulty::*;
        match self {
            All => true,
            Story => at == Story,
            Veteran => at != Story,
            Master => at == Master,
        }
    }
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Difficulty::All => "all",
            Difficulty::Story => "story",
            Difficulty::Veteran => "veteran",
            Difficulty::Master => "master",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mechanic {
    /// Ours, stable: `operation.boss.mechanic`.
    pub key: String,
    pub boss: String,
    pub operation: String,
    pub name: String,
    /// One of the kinds in the catalog header: `tank`, `ground`, `soak`, ...
    pub kind: String,
    pub difficulty: Difficulty,
    pub effect: String,
    pub answer: String,
}

#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bosses {
    pub mechanics: Vec<Mechanic>,
}

pub const KINDS: &[&str] = &[
    "tank",
    "cleave",
    "aoe",
    "burst",
    "ground",
    "add",
    "interrupt",
    "cleanse",
    "soak",
    "stack",
    "spread",
    "knockback",
    "pull",
    "stun",
    "debuff",
    "dot",
    "shield",
    "reflect",
    "enrage",
    "phase",
    "puzzle",
    "positioning",
    "chase",
    "heal",
    "los",
    "platform",
    "resource",
    "aura",
    "taunt",
    "duel",
    "priority",
    "threat",
];

impl Bosses {
    pub fn parse(text: &str) -> Result<Bosses, ParseError> {
        let mut mechanics = Vec::new();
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
            if f.len() != 8 {
                return Err(err("expected 8 fields, `|` separated"));
            }
            let difficulty = Difficulty::parse(f[5])
                .ok_or_else(|| err(&format!("unknown difficulty `{}`", f[5])))?;
            if !KINDS.contains(&f[4]) {
                return Err(err(&format!("unknown kind `{}`", f[4])));
            }
            if f[0].is_empty() || f[1].is_empty() || f[3].is_empty() || f[7].is_empty() {
                return Err(err("key, boss, mechanic and answer are required"));
            }
            mechanics.push(Mechanic {
                key: f[0].to_string(),
                boss: f[1].to_string(),
                operation: f[2].to_string(),
                name: f[3].to_string(),
                kind: f[4].to_string(),
                difficulty,
                effect: f[6].to_string(),
                answer: f[7].to_string(),
            });
        }
        Ok(Bosses { mechanics })
    }

    pub fn get(&self, key: &str) -> Option<&Mechanic> {
        self.mechanics.iter().find(|m| m.key == key)
    }

    /// Everything one boss does, in file order.
    pub fn of_boss<'a>(&'a self, boss: &'a str) -> impl Iterator<Item = &'a Mechanic> {
        self.mechanics.iter().filter(move |m| m.boss == boss)
    }

    pub fn of_operation<'a>(&'a self, operation: &'a str) -> impl Iterator<Item = &'a Mechanic> {
        self.mechanics
            .iter()
            .filter(move |m| m.operation == operation)
    }

    pub fn of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Mechanic> {
        self.mechanics.iter().filter(move |m| m.kind == kind)
    }

    /// The mechanics that exist at a difficulty.
    pub fn at(&self, difficulty: Difficulty) -> impl Iterator<Item = &Mechanic> {
        self.mechanics
            .iter()
            .filter(move |m| m.difficulty.exists_at(difficulty))
    }

    /// Operations in the order the catalog covers them.
    pub fn operations(&self) -> Vec<&str> {
        self.distinct(|m| m.operation.as_str())
    }

    /// Bosses in catalog order, each once.
    pub fn bosses(&self) -> Vec<&str> {
        self.distinct(|m| m.boss.as_str())
    }

    fn distinct(&self, f: impl Fn(&Mechanic) -> &str) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for m in &self.mechanics {
            let v = f(m);
            if !out.contains(&v) {
                out.push(v);
            }
        }
        out
    }
}

/// The shipped catalog, for the sim, the viewer and tests.
pub const TEXT: &str = include_str!("../../../data/bosses/catalog.txt");

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const FIXTURE: &str = "# a comment\n\
ev.xrr3.missile_salvo | Annihilation Droid XRR-3 | Eternity Vault | Missile Salvo | aoe | all | Raid-wide missiles. | Stack for healing.\n\
ev.xrr3.burn | Annihilation Droid XRR-3 | Eternity Vault | Burn phase | phase | master | He stops changing targets. | Finish it.\n";

    #[test]
    fn reads_a_mechanic() {
        let b = Bosses::parse(FIXTURE).unwrap();
        assert_eq!(b.mechanics.len(), 2);
        let m = b.get("ev.xrr3.missile_salvo").unwrap();
        assert_eq!(m.boss, "Annihilation Droid XRR-3");
        assert_eq!(m.kind, "aoe");
        assert_eq!(m.difficulty, Difficulty::All);
        assert_eq!(m.answer, "Stack for healing.");
        assert_eq!(b.of_boss("Annihilation Droid XRR-3").count(), 2);
        assert_eq!(b.of_operation("Eternity Vault").count(), 2);
        assert_eq!(b.operations(), vec!["Eternity Vault"]);
        assert_eq!(b.bosses(), vec!["Annihilation Droid XRR-3"]);
    }

    #[test]
    fn difficulty_narrows() {
        let b = Bosses::parse(FIXTURE).unwrap();
        assert_eq!(b.at(Difficulty::Story).count(), 1);
        assert_eq!(b.at(Difficulty::Veteran).count(), 1);
        assert_eq!(b.at(Difficulty::Master).count(), 2);
        assert!(Difficulty::Story.exists_at(Difficulty::Story));
        assert!(!Difficulty::Story.exists_at(Difficulty::Master));
        assert!(Difficulty::Veteran.exists_at(Difficulty::Master));
        assert!(!Difficulty::Master.exists_at(Difficulty::Veteran));
    }

    #[test]
    fn a_bad_line_names_itself() {
        let e = Bosses::parse("a | b | c").unwrap_err();
        assert_eq!(e.line, 1);
        assert!(e.message.contains("8 fields"));
        let e = Bosses::parse("k | b | o | n | aoe | sometimes | e | a").unwrap_err();
        assert!(e.message.contains("difficulty"));
        let e = Bosses::parse("\n\nk | b | o | n | wobble | all | e | a").unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("kind"));
        let e = Bosses::parse("k | b | o | n | aoe | all | e | ").unwrap_err();
        assert!(e.message.contains("required"));
    }

    #[test]
    fn the_shipped_catalog_holds_together() {
        let b = Bosses::parse(TEXT).unwrap();
        assert!(
            b.mechanics.len() > 300,
            "only {} mechanics",
            b.mechanics.len()
        );
        let mut keys = HashSet::new();
        for m in &b.mechanics {
            assert!(keys.insert(m.key.clone()), "duplicate key {}", m.key);
            assert!(!m.effect.is_empty(), "{} has no effect", m.key);
            assert!(!m.name.is_empty(), "{} has no name", m.key);
        }
        assert_eq!(b.operations().len(), 43, "{:?}", b.operations());
        assert!(b.bosses().len() >= 190, "only {} bosses", b.bosses().len());
        for op in b.operations() {
            let n = b.of_operation(op).count();
            assert!(n >= 12, "{op} has only {n} mechanics");
        }
        // Each boss is covered by more than a single line.
        for boss in b.bosses() {
            let n = b.of_boss(boss).count();
            assert!(n >= 2, "{boss} has only {n} mechanics");
        }
        // Every kind in the header is actually used, and none is invented.
        for kind in KINDS {
            assert!(b.of_kind(kind).count() > 0, "kind {kind} unused");
        }
        // The fight every character starts with is present and complete.
        let m = b.get("ev.xrr3.missile_salvo").unwrap();
        assert_eq!(m.operation, "Eternity Vault");
        assert_eq!(m.difficulty, Difficulty::All);
        assert!(!m.answer.is_empty());
        assert!(b.get("sv.styrak.chained_manifestation").is_some());
        assert!(b.get("r4.dominique.devastation").is_some());
        // Flashpoints sit in the same file, as instances of their own.
        assert!(b.get("bt.yadira.cyclone_nova").is_some());
        assert!(b.get("om.tau.breath").is_some());
        assert!(b.of_operation("The Black Talon").count() >= 12);
        assert!(b.of_operation("Depths of Manaan").count() >= 12);
    }
}
