//! Quest progress: which step each quest a character has is at, and how
//! much of each task on that step is done.
//!
//! Quests are named by their game object id and steps by their number
//! within the quest (`fmt_swtor::qst`); what a step means is the game
//! data's business. A task's key packs its branch, step and number
//! ([`fmt_swtor::qst::task_key`]) so a count can be saved without keeping
//! the quest's whole record in memory.
//!
//! The log is part of the world (`World::hash`), and it saves as plain
//! text, one quest a line: `<id in hex> <step> [<key>:<count> ...]` or
//! `<id in hex> done`. A line without counts is a quest no task has ticked,
//! which is how the setting `OPENHERO_QUEST_STEP` writes one.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    At(i64),
    Done,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    quests: BTreeMap<u64, Progress>,
    /// Quest -> task key -> how many of the task's objects are done.
    tasks: BTreeMap<u64, BTreeMap<u32, i64>>,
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
        self.tasks.remove(&quest);
    }

    pub fn abandon(&mut self, quest: u64) {
        self.quests.remove(&quest);
        self.tasks.remove(&quest);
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

    /// Count `by` more of a task's objects on a held quest, and return the
    /// new count. A quest that isn't held, or is done, counts nothing and
    /// returns 0.
    pub fn add_task(&mut self, quest: u64, key: u32, by: i64) -> i64 {
        if self.step(quest).is_none() {
            return 0;
        }
        let count = self.tasks.entry(quest).or_default().entry(key).or_insert(0);
        *count += by.max(0);
        *count
    }

    /// How many of a task's objects are done, 0 when none.
    pub fn task_count(&self, quest: u64, key: u32) -> i64 {
        self.tasks
            .get(&quest)
            .and_then(|tasks| tasks.get(&key))
            .copied()
            .unwrap_or(0)
    }

    /// Every task count on a quest, in key order.
    pub fn tasks_of(&self, quest: u64) -> impl Iterator<Item = (u32, i64)> + '_ {
        self.tasks
            .get(&quest)
            .into_iter()
            .flat_map(|tasks| tasks.iter().map(|(key, count)| (*key, *count)))
    }

    /// Every quest and its progress, in id order (for the world hash).
    pub fn iter(&self) -> impl Iterator<Item = (u64, Progress)> + '_ {
        self.quests.iter().map(|(q, p)| (*q, *p))
    }

    pub fn is_empty(&self) -> bool {
        self.quests.is_empty()
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (quest, progress) in self.iter() {
            match progress {
                Progress::At(step) => out += &format!("{quest:016x} {step}"),
                Progress::Done => {
                    out += &format!("{quest:016x} done\n");
                    continue;
                }
            }
            for (key, count) in self.tasks_of(quest) {
                out += &format!(" {key}:{count}");
            }
            out.push('\n');
        }
        out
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
            let Some((quest, progress)) = quest.zip(progress) else {
                bad.push(line.to_string());
                continue;
            };
            let mut counts = vec![];
            let mut wrong = false;
            for part in parts {
                match part.split_once(':') {
                    Some((key, count)) => match (key.parse::<u32>(), count.parse::<i64>()) {
                        (Ok(key), Ok(count)) => counts.push((key, count)),
                        _ => wrong = true,
                    },
                    None => wrong = true,
                }
            }
            if wrong {
                bad.push(line.to_string());
                continue;
            }
            log.quests.insert(quest, progress);
            if !counts.is_empty() {
                log.tasks.insert(quest, counts.into_iter().collect());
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

    #[test]
    fn task_counts_tick_only_a_held_quest_and_survive_a_save() {
        let mut log = Log::default();
        let key = fmt_swtor_qst_key();
        assert_eq!(
            log.add_task(Q, key, 1),
            0,
            "a quest not held counts nothing"
        );
        log.take(Q);
        assert_eq!(log.add_task(Q, key, 1), 1);
        assert_eq!(log.add_task(Q, key, 2), 3);
        assert_eq!(log.task_count(Q, key), 3);
        let text = log.to_text();
        assert_eq!(text, format!("e000dde90a0f682e 1 {key}:3\n"));
        let (back, bad) = Log::from_text(&text);
        assert!(bad.is_empty());
        assert_eq!(back, log);
        assert_eq!(back.task_count(Q, key), 3);
        log.finish(Q);
        assert_eq!(log.task_count(Q, key), 0, "a done quest drops its counts");
    }

    /// The key the quest reader packs for branch 1, step 1, task 1. Written
    /// out rather than called so this crate keeps no dependency on `qst`.
    fn fmt_swtor_qst_key() -> u32 {
        (1 << 20) | (1 << 10) | 1
    }

    #[test]
    fn a_line_with_a_bad_count_is_reported_and_skipped() {
        let (log, bad) = Log::from_text("e000dde90a0f682e 3 1050625:2\n0000000000000007 1 nope\n");
        assert_eq!(log.step(Q), Some(3));
        assert_eq!(log.task_count(Q, 1050625), 2);
        assert_eq!(bad, ["0000000000000007 1 nope"]);
    }
}
