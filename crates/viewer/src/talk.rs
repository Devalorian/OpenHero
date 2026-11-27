//! Conversations in the viewer: find one in the install, read the quests
//! it checks, and pick where it starts from the player's quest log.
//! Reports node numbers and speakers; no dialogue text is shown yet.

use fmt_swtor::cnv::Conversation;
use fmt_swtor::qst::Quest;
use std::collections::HashMap;

/// A conversation by name (`cnv....`) or by 16-hex-digit id.
pub fn find_conversation(
    install: &tor_vfs::Install,
    spec: &str,
) -> Result<(String, Conversation), String> {
    use fmt_swtor::gom::prototype;
    let decode = |bytes: &[u8]| -> Option<(String, Conversation)> {
        let node = prototype::read(bytes).ok()?;
        let c = fmt_swtor::cnv::read(&node.decode().ok()?)?;
        Some((node.name.to_string(), c))
    };
    if spec.len() == 16
        && let Ok(id) = u64::from_str_radix(spec, 16)
    {
        let path = format!("/resources/systemgenerated/prototypes/{id}.node");
        let bytes = install
            .read(&path)
            .ok_or("no such conversation in the install")?
            .map_err(|e| e.to_string())?;
        return decode(&bytes).ok_or_else(|| "not a conversation".to_string());
    }
    for (h, _) in install.iter() {
        let Some(Ok(head)) = install.read_hash_prefix(*h, 4) else {
            continue;
        };
        if &head[..] != prototype::MAGIC {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(*h) else {
            continue;
        };
        if let Ok(node) = prototype::read(&bytes)
            && node.name == spec
        {
            return decode(&bytes).ok_or_else(|| "not a conversation".to_string());
        }
    }
    Err("no such conversation in the install".into())
}

/// The quests among `wanted`, and the names of every object among `wanted`,
/// read from the install's buckets.
pub fn read_objects(
    install: &tor_vfs::Install,
    wanted: &[u64],
) -> (HashMap<u64, Quest>, HashMap<u64, String>) {
    use fmt_swtor::gom::bucket;
    let (mut quests, mut names) = (HashMap::new(), HashMap::new());
    for (h, _) in install.iter() {
        let Some(Ok(head)) = install.read_hash_prefix(*h, 4) else {
            continue;
        };
        if &head[..] != bucket::MAGIC {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(*h) else {
            continue;
        };
        for n in bucket::read(&bytes).unwrap_or_default() {
            if !wanted.contains(&n.id) {
                continue;
            }
            names.insert(n.id, n.name.to_string());
            if n.kind() == "qst"
                && let Some(q) = n.decode().ok().and_then(|f| fmt_swtor::qst::read(&f))
            {
                quests.insert(n.id, q);
            }
        }
    }
    (quests, names)
}

/// Every quest a conversation's nodes check, without repeats.
pub fn quests_checked(c: &Conversation) -> Vec<u64> {
    let mut out: Vec<u64> = c
        .nodes
        .iter()
        .flat_map(|n| n.quests.iter().map(|q| q.quest))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Where the conversation starts for a player with this quest log.
pub fn start(
    c: &Conversation,
    quests: &HashMap<u64, Quest>,
    log: &sim::quests::Log,
) -> Option<i64> {
    c.start(&|q| {
        let step = log.step(q)?;
        Some(
            quests
                .get(&q)
                .map(|quest| quest.states_at(step))
                .unwrap_or_default(),
        )
    })
    .map(|n| n.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::cnv::{Node, QuestCondition};
    use fmt_swtor::qst::{Branch, Step, Task};

    #[test]
    fn the_log_picks_the_start() {
        let quest_id = 0xe000_0000_0000_00aa;
        let step = |number, state| Step {
            number,
            tasks: vec![Task {
                id: None,
                state: Some(state),
            }],
        };
        let quest = Quest {
            branches: vec![Branch {
                number: 1,
                steps: vec![step(1, 10), step(2, 20)],
            }],
        };
        let conv = Conversation {
            nodes: vec![
                Node {
                    id: 1,
                    plain_start: true,
                    ..Default::default()
                },
                Node {
                    id: 2,
                    quests: vec![QuestCondition {
                        quest: quest_id,
                        flag: None,
                        steps: vec![20],
                    }],
                    ..Default::default()
                },
            ],
            links: vec![],
            root: vec![1, 2],
        };
        let quests = HashMap::from([(quest_id, quest)]);
        let mut log = sim::quests::Log::default();
        assert_eq!(quests_checked(&conv), [quest_id]);
        assert_eq!(
            start(&conv, &quests, &log),
            Some(1),
            "no quest: the plain start"
        );
        log.take(quest_id);
        assert_eq!(
            start(&conv, &quests, &log),
            Some(1),
            "step 1 is not the one"
        );
        log.set_step(quest_id, 2);
        assert_eq!(
            start(&conv, &quests, &log),
            Some(2),
            "step 2 opens the main node"
        );
    }
}
