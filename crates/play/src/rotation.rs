//! The one-button rotation (in the spirit of WoW's single-button assistant):
//! a priority list per discipline, read top to bottom; the first ability
//! whose conditions hold is the suggestion. Pressing the rotation button
//! uses it through the normal `Intent::Use` path, and the UI can highlight
//! it on the bars instead ("assisted highlight") for players who press
//! their own buttons.
//!
//! Lists are data, not code (`parse`), so a game update that retunes an
//! ability is fixed by editing a text file, and players can share their own.
//! It only ever suggests *which* ability: it never moves, targets or
//! repeats faster than the global cooldown, so it can't out-play a player.
//!
//! ```text
//! # comment
//! discipline vengeance
//! use abl.juggernaut.shatter    if ready, target_debuff_missing abl.juggernaut.shatter_dot
//! use abl.juggernaut.vicious_throw if ready, target_health_below 30
//! use abl.juggernaut.force_scream  if ready, resource_at_least 3
//! use abl.juggernaut.assault       if ready
//! ```

use crate::AbilityId;
use crate::rotation::Condition::*;

#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Ready,
    InRange,
    ResourceAtLeast(f32),
    ResourceBelow(f32),
    TargetHealthBelow(f32),
    SelfHealthBelow(f32),
    HasBuff(AbilityId),
    BuffMissing(AbilityId),
    TargetDebuffMissing(AbilityId),
    /// More than this many enemies near the target (AoE abilities).
    EnemiesNearTargetAtLeast(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub ability: AbilityId,
    pub when: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Priority {
    pub discipline: String,
    pub rules: Vec<Rule>,
}

/// What the rotation may know: exactly what the player's own UI shows.
pub trait View {
    fn ready(&self, a: AbilityId) -> bool;
    fn in_range(&self, a: AbilityId) -> bool;
    fn resource(&self) -> f32;
    fn self_health(&self) -> f32;
    /// None without a target.
    fn target_health(&self) -> Option<f32>;
    fn has_buff(&self, b: AbilityId) -> bool;
    fn target_has_debuff(&self, d: AbilityId) -> bool;
    fn enemies_near_target(&self) -> u32;
    /// The global cooldown or a cast is running: no suggestion yet.
    fn busy(&self) -> bool;
}

impl Priority {
    pub fn next(&self, v: &dyn View) -> Option<AbilityId> {
        if v.busy() {
            return None;
        }
        self.rules
            .iter()
            .find(|r| r.when.iter().all(|c| holds(c, r.ability, v)))
            .map(|r| r.ability)
    }
}

fn holds(c: &Condition, a: AbilityId, v: &dyn View) -> bool {
    match c {
        Ready => v.ready(a),
        InRange => v.in_range(a),
        ResourceAtLeast(n) => v.resource() >= *n,
        ResourceBelow(n) => v.resource() < *n,
        TargetHealthBelow(p) => v.target_health().is_some_and(|h| h < *p),
        SelfHealthBelow(p) => v.self_health() < *p,
        HasBuff(b) => v.has_buff(*b),
        BuffMissing(b) => !v.has_buff(*b),
        TargetDebuffMissing(d) => !v.target_has_debuff(*d),
        EnemiesNearTargetAtLeast(n) => v.enemies_near_target() >= *n,
    }
}

/// Ability names are hashed the same way wherever they are read, so the
/// text file names abilities as the GOM does.
pub fn ability(name: &str) -> AbilityId {
    AbilityId(
        name.to_ascii_lowercase()
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
                (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
            }),
    )
}

#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

pub fn parse(text: &str) -> Result<Priority, ParseError> {
    let mut p = Priority::default();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap().trim();
        if line.is_empty() {
            continue;
        }
        let err = |m: &str| ParseError {
            line: n + 1,
            message: m.to_string(),
        };
        if let Some(d) = line.strip_prefix("discipline ") {
            p.discipline = d.trim().into();
            continue;
        }
        let rest = line
            .strip_prefix("use ")
            .ok_or_else(|| err("expected `use` or `discipline`"))?;
        let (name, conds) = match rest.split_once(" if ") {
            Some((a, c)) => (a.trim(), c),
            None => (rest.trim(), ""),
        };
        let mut when = vec![];
        for c in conds.split(',').map(str::trim).filter(|c| !c.is_empty()) {
            let mut w = c.split_whitespace();
            let key = w.next().unwrap();
            let arg = w.next();
            let num = || {
                arg.and_then(|a| a.parse::<f32>().ok())
                    .ok_or_else(|| err(&format!("`{key}` needs a number")))
            };
            let id = || {
                arg.map(ability)
                    .ok_or_else(|| err(&format!("`{key}` needs an ability name")))
            };
            when.push(match key {
                "ready" => Ready,
                "in_range" => InRange,
                "resource_at_least" => ResourceAtLeast(num()?),
                "resource_below" => ResourceBelow(num()?),
                "target_health_below" => TargetHealthBelow(num()?),
                "self_health_below" => SelfHealthBelow(num()?),
                "has_buff" => HasBuff(id()?),
                "buff_missing" => BuffMissing(id()?),
                "target_debuff_missing" => TargetDebuffMissing(id()?),
                "enemies_near_target_at_least" => EnemiesNearTargetAtLeast(num()? as u32),
                other => return Err(err(&format!("unknown condition `{other}`"))),
            });
        }
        p.rules.push(Rule {
            ability: ability(name),
            when,
        });
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[derive(Default)]
    struct Fake {
        ready: HashSet<AbilityId>,
        resource: f32,
        target: Option<f32>,
        debuffs: HashSet<AbilityId>,
        busy: bool,
    }
    impl View for Fake {
        fn ready(&self, a: AbilityId) -> bool {
            self.ready.contains(&a)
        }
        fn in_range(&self, _: AbilityId) -> bool {
            true
        }
        fn resource(&self) -> f32 {
            self.resource
        }
        fn self_health(&self) -> f32 {
            100.0
        }
        fn target_health(&self) -> Option<f32> {
            self.target
        }
        fn has_buff(&self, _: AbilityId) -> bool {
            false
        }
        fn target_has_debuff(&self, d: AbilityId) -> bool {
            self.debuffs.contains(&d)
        }
        fn enemies_near_target(&self) -> u32 {
            1
        }
        fn busy(&self) -> bool {
            self.busy
        }
    }

    const LIST: &str = "discipline test\nuse a.dot if ready, target_debuff_missing a.dot_effect\nuse a.execute if ready, target_health_below 30\nuse a.spender if ready, resource_at_least 3\nuse a.filler  # always\n";

    #[test]
    fn first_rule_that_holds_wins() {
        let p = parse(LIST).unwrap();
        let mut v = Fake {
            target: Some(80.0),
            ..Default::default()
        };
        for a in ["a.dot", "a.execute", "a.spender", "a.filler"] {
            v.ready.insert(ability(a));
        }
        assert_eq!(p.next(&v), Some(ability("a.dot")));
        v.debuffs.insert(ability("a.dot_effect"));
        assert_eq!(p.next(&v), Some(ability("a.filler")));
        v.resource = 3.0;
        assert_eq!(p.next(&v), Some(ability("a.spender")));
        v.target = Some(20.0);
        assert_eq!(p.next(&v), Some(ability("a.execute")));
        v.busy = true;
        assert_eq!(p.next(&v), None);
    }

    #[test]
    fn errors_name_the_line() {
        assert_eq!(parse("use x if sometimes").unwrap_err().line, 1);
        assert!(
            parse("\n\nuse x if resource_at_least lots")
                .unwrap_err()
                .message
                .contains("number")
        );
    }
}
