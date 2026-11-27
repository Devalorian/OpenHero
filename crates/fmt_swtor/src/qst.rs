//! Quests (`qst.` game objects): their branches, steps and tasks.
//!
//! A quest holds a list of branches; a branch a list of numbered steps; a
//! step a list of tasks. Each task carries a state value
//! (`...4164287098`) that conversations' quest conditions name
//! ([`crate::cnv::QuestCondition::steps`]): the Jedi Knight ship droid's
//! conversation starts its main node when its quest is at step 11, the one
//! step of that quest holding the value its condition names. Most values
//! are particular to one step; a few repeat across steps and quests
//! (likely shared placeholders). Worked out on that quest.

use crate::gom::fields::{Field, Fields, Value};

pub const BRANCHES: u64 = 0x4000_0005_05a2_a6d3;
pub const BRANCH_NUMBER: u64 = 0x4000_0000_308a_97a4;
pub const STEPS: u64 = 0x4000_0005_05a2_a6d1;
pub const STEP_NUMBER: u64 = 0x4000_0000_308a_9b02;
pub const TASKS: u64 = 0x4000_0005_05a2_a6d0;
/// A task's own id: the quest's id shifted 16 bits up, plus an index.
pub const TASK_ID: u64 = 0x4000_0030_7860_fc01;
/// The state value conversations test.
pub const TASK_STATE: u64 = 0x4000_0041_6428_7098;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Task {
    pub id: Option<u64>,
    pub state: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Step {
    pub number: i64,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Branch {
    pub number: i64,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quest {
    pub branches: Vec<Branch>,
}

impl Quest {
    /// Every step, branch by branch.
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.branches.iter().flat_map(|b| &b.steps)
    }

    /// Whether any task of the quest carries `state`.
    pub fn has_state(&self, state: i64) -> bool {
        self.steps()
            .flat_map(|s| &s.tasks)
            .any(|t| t.state == Some(state))
    }

    /// The state values of step `number` (first branch that has it): what
    /// a conversation sees while the quest is at that step.
    pub fn states_at(&self, number: i64) -> Vec<i64> {
        self.steps()
            .find(|s| s.number == number)
            .map(|s| s.tasks.iter().filter_map(|t| t.state).collect())
            .unwrap_or_default()
    }
}

fn get(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn objects(v: Option<&Value>) -> impl Iterator<Item = &Vec<Field>> {
    let items: &[Value] = match v {
        Some(Value::List(items)) => items,
        _ => &[],
    };
    items.iter().filter_map(|x| match x {
        Value::Object(f) => Some(f),
        _ => None,
    })
}

fn int(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    }
}

/// A quest's structure from its decoded fields; `None` if it has no
/// branches.
pub fn read(fields: &Fields) -> Option<Quest> {
    get(&fields.fields, BRANCHES)?;
    let branches = objects(get(&fields.fields, BRANCHES))
        .map(|b| Branch {
            number: int(get(b, BRANCH_NUMBER)).unwrap_or(0),
            steps: objects(get(b, STEPS))
                .map(|s| Step {
                    number: int(get(s, STEP_NUMBER)).unwrap_or(0),
                    tasks: objects(get(s, TASKS))
                        .map(|t| Task {
                            id: match get(t, TASK_ID) {
                                Some(Value::Ref(r) | Value::Ref2(r)) => Some(*r),
                                _ => None,
                            },
                            state: int(get(t, TASK_STATE)),
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    Some(Quest { branches })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: u64, value: Value) -> Field {
        Field { id, kind: 0, value }
    }

    fn step(number: i64, state: i64) -> Value {
        Value::Object(vec![
            f(STEP_NUMBER, Value::Int(number)),
            f(
                TASKS,
                Value::List(vec![Value::Object(vec![
                    f(TASK_ID, Value::Ref(0xabcd_0000 + number as u64)),
                    f(TASK_STATE, Value::Int(state)),
                ])]),
            ),
        ])
    }

    #[test]
    fn reads_branches_steps_and_task_states() {
        let fields = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![f(
                BRANCHES,
                Value::List(vec![Value::Object(vec![
                    f(BRANCH_NUMBER, Value::Int(1)),
                    f(STEPS, Value::List(vec![step(1, 100), step(2, 200)])),
                ])]),
            )],
        };
        let q = read(&fields).unwrap();
        assert_eq!(q.branches.len(), 1);
        assert_eq!(q.steps().map(|s| s.number).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(q.states_at(2), [200]);
        assert!(q.states_at(3).is_empty());
        assert!(q.has_state(100) && !q.has_state(300));
        assert_eq!(q.branches[0].steps[0].tasks[0].id, Some(0xabcd_0001));
    }

    #[test]
    fn objects_without_branches_are_not_quests() {
        let fields = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![],
        };
        assert!(read(&fields).is_none());
    }
}
