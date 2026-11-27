//! Quest progress: which step each quest a character has is at.
//!
//! Quests are named by their game object id and steps by their number
//! within the quest (`fmt_swtor::qst`); what a step means is the game
//! data's business. The log is part of the world (`World::hash`), and it
//! saves as plain text, one quest a line: `<id in hex> <step>` or
//! `<id in hex> done`.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    At(i64),
    Done,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    quests: BTreeMap<u64, Progress>,
}

impl Log {
    /// Take a quest at its first step (1). Taking one already held does
    /// nothing.
    pub fn take(&mut self, quest: u64) {
        self.quests.entry(quest).or_insert(Progress::At(1));
    }

    /// Move a held quest to `step`. False if the quest isn't held or is done.
    pub fn set_step(&mut self, quest: u64, step: i64) -> bool {
        match self.quests.get_mut(&quest) {
            Some(p @ Progress::At(_)) => {
                *p = Progress::At(step);
                true
            }
            _ => false,
        }
    }

    pub fn finish(&mut self, quest: u64) {
        self.quests.insert(quest, Progress::Done);
    }

    pub fn abandon(&mut self, quest: u64) {
        self.quests.remove(&quest);
    }

    pub fn progress(&self, quest: u64) -> Option<Progress> {
        self.quests.get(&quest).copied()
    }

    /// The step a quest is at, if it is held and not done.
    pub fn step(&self, quest: u64) -> Option<i64> {
        match self.progress(quest)? {
            Progress::At(s) => Some(s),
            Progress::Done => None,
        }
    }

    /// Every quest and its progress, in id order (for the world hash).
    pub fn iter(&self) -> impl Iterator<Item = (u64, Progress)> + '_ {
        self.quests.iter().map(|(q, p)| (*q, *p))
    }

    pub fn to_text(&self) -> String {
        self.iter()
            .map(|(q, p)| match p {
                Progress::At(s) => format!("{q:016x} {s}\n"),
                Progress::Done => format!("{q:016x} done\n"),
            })
            .collect()
    }

    /// Reads [`Log::to_text`]'s form; lines it can't read are skipped and
    /// returned, so a hand edit gone wrong is reported rather than fatal.
    pub fn from_text(text: &str) -> (Log, Vec<String>) {
        let mut log = Log::default();
        let mut bad = vec![];
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let mut parts = line.split_whitespace();
            let quest = parts.next().and_then(|q| u64::from_str_radix(q, 16).ok());
            let progress = match parts.next() {
                Some("done") => Some(Progress::Done),
                Some(s) => s.parse().ok().map(Progress::At),
                None => None,
            };
            match (quest, progress, parts.next()) {
                (Some(q), Some(p), None) => {
                    log.quests.insert(q, p);
                }
                _ => bad.push(line.to_string()),
            }
        }
        (log, bad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q: u64 = 0xe000_dde9_0a0f_682e;

    #[test]
    fn take_step_finish() {
        let mut log = Log::default();
        assert_eq!(log.step(Q), None);
        assert!(!log.set_step(Q, 3), "can't move a quest not held");
        log.take(Q);
        assert_eq!(log.step(Q), Some(1));
        assert!(log.set_step(Q, 11));
        log.take(Q);
        assert_eq!(log.step(Q), Some(11), "taking again keeps progress");
        log.finish(Q);
        assert_eq!((log.step(Q), log.progress(Q)), (None, Some(Progress::Done)));
        assert!(!log.set_step(Q, 2), "a done quest stays done");
        log.abandon(Q);
        assert_eq!(log.progress(Q), None);
    }

    #[test]
    fn saves_as_text_and_reads_back() {
        let mut log = Log::default();
        log.take(Q);
        log.set_step(Q, 11);
        log.finish(7);
        let text = log.to_text();
        assert_eq!(text, "0000000000000007 done\ne000dde90a0f682e 11\n");
        let (back, bad) = Log::from_text(&format!("# my quests\n{text}\nnonsense here\n"));
        assert_eq!(back, log);
        assert_eq!(bad, ["nonsense here"]);
    }
}
