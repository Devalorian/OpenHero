//! Conversations (`cnv.` game objects): their nodes and how they link.
//!
//! A conversation's fields hold a map of nodes keyed by node number. Each
//! node is an object whose fields give its number, the nodes that follow
//! it, who speaks, the voice bank and sound, and its line as a string
//! reference (`str.cnv...` table plus string id; the text itself lives in
//! the string tables, [`crate::stb`]).
//!
//! Field ids, worked out on the Jedi Knight's ship droid conversation:
//! the follow-on field is the one whose numbers are other nodes' numbers
//! (11 of its 13 there; the other two are link nodes, in a second map,
//! that only jump to another node). Every
//! conversation prototype decodes (17,081 of 17,081).
//!
//! A line's camera is part of the conversation too: which mark of the stage
//! it cuts to ("Set Camera CAMn"), which it pans to and over how many
//! seconds ("Move Camera To Mark CAMm"). Those field ids are not known
//! either, so the instructions are found by shape ([`camera_action`]): an
//! embedded object holding a mark-shaped name (`CAM1`, `AUTO3`, ...) is one,
//! and so is one pairing a mark number or a reference with a duration of
//! [`SECONDS_MIN`]–[`SECONDS_MAX`] seconds. A duration makes it a pan and
//! its absence a cut. [verify] all of it: `tor cnv <name>` prints what a
//! conversation's nodes carry.
//!
//! A conversation that names its stage (`stg.…`) says so in one of its
//! strings; [`Conversation::stage`] takes the first. [verify] that too.

use crate::gom::fields::{Field, Fields, Value};
use crate::stg::looks_like_mark_name;

/// The map of nodes, keyed by node number.
pub const NODES: u64 = 0x4000_0007_6683_c66d;
/// The root object; its follow-on field lists the start nodes in order.
pub const ROOT: u64 = 0x4000_0035_5028_1a20;
/// A node's quest conditions: quest -> a flag, and quest -> step ids
/// (the quest's own step id field is `...4164287098`).
pub const QUEST_FLAG: u64 = 0x4000_0034_c458_52d2;
pub const QUEST_STEPS: u64 = 0x4000_0041_6428_709a;
/// A flag on start nodes, almost never with quest conditions (9,410 have
/// only it, 12,452 only quest conditions, 137 both). Likely "an ambient
/// one-liner": 77% of the starts it marks are a line with nothing after
/// it, against 15% of quest-conditioned starts and 27% of the rest.
pub const PLAIN_START: u64 = 0x4000_0002_e82b_5106;
/// A list of other conditions (objects; not decoded yet).
pub const OTHER_CONDITIONS: u64 = 0x4000_0003_1a4f_51c8;

/// Link nodes: a second map whose entries only jump to another node.
pub const LINKS: u64 = 0x4000_0007_6683_c66e;
/// Where a link node jumps to.
pub const LINK_TO: u64 = 0x4000_0000_24cd_478e;
/// A node's own number.
pub const NODE_ID: u64 = 0x4000_0000_24c9_78e5;
/// The numbers of the nodes that can follow.
pub const NEXT: u64 = 0x4000_0000_24c9_78b9;
/// Who speaks: a game object reference.
pub const SPEAKER: u64 = 0x4000_000b_ada8_873c;
/// The voice bank (`.acb` name) and the sound within it.
pub const VOICE_BANK: u64 = 0x4000_0004_7332_dbd7;
pub const SOUND: u64 = 0x4000_0004_7332_dbd6;
/// The node's line: a map of one object holding the string id and table.
pub const LINE: u64 = 0x4000_0013_a787_ee87;
pub const LINE_STRING: u64 = 0x4000_0011_5ce8_7488;
pub const LINE_TABLE: u64 = 0x4000_0011_5ce8_7489;

/// The numbers taken as a camera mark's number, when an instruction gives a
/// number instead of a name.
pub const MARK_NUMBER_MIN: i64 = 1;
pub const MARK_NUMBER_MAX: i64 = 128;
/// The floats taken as a pan's seconds.
pub const SECONDS_MIN: f32 = 0.05;
pub const SECONDS_MAX: f32 = 60.0;

/// What a camera instruction does with its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraActionKind {
    /// Cut to the mark.
    Set,
    /// Pan to the mark over [`CameraAction::seconds`].
    Move,
}

/// A camera instruction a line carries: the mark it cuts or pans to, and how
/// long a pan takes.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraAction {
    /// The id of the field the instruction was found under, for checking the
    /// shape rule on a real conversation.
    pub field: u64,
    pub kind: CameraActionKind,
    /// The mark, as named; a stored number becomes `CAM<n>` ([verify]
    /// whether the game counts its marks from 1).
    pub mark: Option<String>,
    /// The mark by reference, when that is what the instruction holds.
    pub mark_ref: Option<u64>,
    /// A pan's length in seconds.
    pub seconds: Option<f32>,
    /// The instruction's other floats, in order.
    pub numbers: Vec<f32>,
}

impl CameraAction {
    /// The mark's name, if the instruction gives one (a number was turned
    /// into `CAM<n>` when it was read).
    pub fn mark_name(&self) -> Option<&str> {
        self.mark.as_deref()
    }
}

/// The camera instructions in an object's fields: one for each embedded
/// object that has the shape of one ([`camera_action`]).
pub fn camera_actions(fields: &[Field]) -> Vec<CameraAction> {
    fields.iter().flat_map(actions_under).collect()
}

/// The camera instructions inside one of an object's fields.
fn actions_under(field: &Field) -> Vec<CameraAction> {
    let mut objects = vec![];
    objects_in(&field.value, &mut objects);
    objects
        .into_iter()
        .filter_map(|object| camera_action(object, field.id))
        .collect()
}

/// Every embedded object in a value, nested ones included.
fn objects_in<'a>(value: &'a Value, out: &mut Vec<&'a [Field]>) {
    match value {
        Value::Object(fields) => {
            out.push(fields);
            for field in fields {
                objects_in(&field.value, out);
            }
        }
        Value::List(items) => items.iter().for_each(|item| objects_in(item, out)),
        Value::Map(entries) => entries.iter().for_each(|(_, value)| objects_in(value, out)),
        _ => {}
    }
}

/// A camera instruction, from the shape of the object that holds it, or
/// `None` if it isn't one.
fn camera_action(fields: &[Field], via: u64) -> Option<CameraAction> {
    let mut name: Option<String> = None;
    let mut number: Option<i64> = None;
    let mut reference: Option<u64> = None;
    let mut seconds: Option<f32> = None;
    let mut numbers = vec![];
    for field in fields {
        camera_values(
            &field.value,
            &mut name,
            &mut number,
            &mut reference,
            &mut seconds,
            &mut numbers,
        );
    }
    // A name is evidence on its own. A number or a reference only counts
    // beside a duration, or every object with a small enum would be one.
    let named = name.is_some();
    let mark = name.or_else(|| number.map(|n| format!("CAM{n}")));
    if !named && seconds.is_none() {
        return None;
    }
    if mark.is_none() && reference.is_none() {
        return None;
    }
    Some(CameraAction {
        field: via,
        kind: if seconds.is_some() {
            CameraActionKind::Move
        } else {
            CameraActionKind::Set
        },
        mark,
        mark_ref: reference,
        seconds,
        numbers,
    })
}

fn camera_values(
    value: &Value,
    name: &mut Option<String>,
    number: &mut Option<i64>,
    reference: &mut Option<u64>,
    seconds: &mut Option<f32>,
    numbers: &mut Vec<f32>,
) {
    match value {
        Value::Str(s) if looks_like_mark_name(s) => {
            if name.is_none() {
                *name = Some(s.trim().to_string());
            }
        }
        Value::Int(x) | Value::Enum(x) if (MARK_NUMBER_MIN..=MARK_NUMBER_MAX).contains(x) => {
            if number.is_none() {
                *number = Some(*x);
            }
        }
        Value::Ref(x) | Value::Ref2(x) => {
            if reference.is_none() {
                *reference = Some(*x);
            }
        }
        Value::Float(x) if (SECONDS_MIN..=SECONDS_MAX).contains(x) => match seconds {
            None => *seconds = Some(*x),
            Some(_) => numbers.push(*x),
        },
        Value::Float(x) => numbers.push(*x),
        Value::List(items) => items
            .iter()
            .for_each(|item| camera_values(item, name, number, reference, seconds, numbers)),
        Value::Map(entries) => entries.iter().for_each(|(key, value)| {
            camera_values(key, name, number, reference, seconds, numbers);
            camera_values(value, name, number, reference, seconds, numbers);
        }),
        _ => {}
    }
}

/// The stage a conversation films, from the first string naming one.
fn stage_name(fields: &[Field]) -> Option<String> {
    fn find(value: &Value) -> Option<&str> {
        match value {
            Value::Str(s) if is_stage_name(s) => Some(s.trim()),
            Value::List(items) => items.iter().find_map(find),
            Value::Map(entries) => entries
                .iter()
                .find_map(|(key, value)| find(key).or_else(|| find(value))),
            Value::Object(inner) => inner.iter().find_map(|field| find(&field.value)),
            _ => None,
        }
    }
    fields
        .iter()
        .find_map(|field| find(&field.value))
        .map(str::to_string)
}

fn is_stage_name(s: &str) -> bool {
    let s = s.trim();
    s.starts_with("stg.") || s.contains(".stg.")
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub id: i64,
    pub next: Vec<i64>,
    pub speaker: Option<u64>,
    pub voice_bank: Option<String>,
    pub sound: Option<i64>,
    /// The string table (`str.cnv...`) and the string's id in it.
    pub line: Option<(String, u64)>,
    /// The camera instructions this node's line carries.
    pub camera: Vec<CameraAction>,
    /// Quest conditions: (quest, its flag, the step ids it must be at).
    pub quests: Vec<QuestCondition>,
    pub plain_start: bool,
    /// How many entries the other-conditions list holds.
    pub other_conditions: usize,
    /// For a node from another node-shaped map than the main one (later
    /// expansions' special nodes), that map's field id; their own fields
    /// are not decoded.
    pub special: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct QuestCondition {
    pub quest: u64,
    pub flag: Option<bool>,
    pub steps: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Conversation {
    /// In node number order.
    pub nodes: Vec<Node>,
    /// Link nodes: (number, the node it jumps to), in number order.
    pub links: Vec<(i64, i64)>,
    /// The start nodes in the root's order (empty if it has no root).
    pub root: Vec<i64>,
    /// The stage the conversation films, where it names one (`stg.…`).
    pub stage: Option<String>,
    /// Camera instructions outside the nodes.
    pub camera: Vec<CameraAction>,
}

impl Conversation {
    pub fn node(&self, id: i64) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The node a number leads to, following link nodes (at most a few
    /// hops, so a loop of links can't hang).
    pub fn resolve(&self, mut id: i64) -> Option<&Node> {
        for _ in 0..8 {
            if let Some(n) = self.node(id) {
                return Some(n);
            }
            id = self.links.iter().find(|(from, _)| *from == id)?.1;
        }
        None
    }

    /// Every camera instruction with the node it belongs to (`None` for one
    /// outside the nodes), in node order.
    pub fn camera_actions(&self) -> Vec<(Option<i64>, &CameraAction)> {
        let mut out: Vec<(Option<i64>, &CameraAction)> = vec![];
        for node in &self.nodes {
            out.extend(node.camera.iter().map(|action| (Some(node.id), action)));
        }
        out.extend(self.camera.iter().map(|action| (None, action)));
        out
    }

    /// Nodes no other node leads to. The game's own list is [`Self::root`]
    /// (in order); this is a check against it.
    pub fn starts(&self) -> Vec<i64> {
        self.nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| !self.nodes.iter().any(|n| n.next.contains(id)))
            .collect()
    }

    /// Where the conversation starts, given the state values each quest's
    /// current step carries ([`crate::qst::Quest::states_at`]; `None`: the
    /// player doesn't have the quest).
    ///
    /// The first start in the root's order whose quest conditions all hold
    /// wins. A condition with step ids holds when the quest is at one of
    /// them; one with only a flag holds when having the quest matches the
    /// flag [verify]. Failing those, the first start with no conditions at
    /// all [verify: the game may choose among these by chance]. Starts
    /// with conditions not decoded yet (`other_conditions`) are passed
    /// over, as their conditions can't be checked.
    pub fn start(&self, quest_states: &dyn Fn(u64) -> Option<Vec<i64>>) -> Option<&Node> {
        let holds = |q: &QuestCondition| match (quest_states(q.quest), q.steps.is_empty()) {
            (Some(states), false) => q.steps.iter().any(|s| states.contains(s)),
            (None, false) => false,
            (at, true) => q.flag.is_none_or(|f| f == at.is_some()),
        };
        let starts: Vec<&Node> = self
            .root
            .iter()
            .filter_map(|id| self.resolve(*id))
            .collect();
        starts
            .iter()
            .find(|n| !n.quests.is_empty() && n.quests.iter().all(holds))
            .or_else(|| {
                starts
                    .iter()
                    .find(|n| n.quests.is_empty() && n.other_conditions == 0)
            })
            .copied()
    }

    /// Follow-on numbers that reach no node, even through link nodes.
    pub fn dangling(&self) -> Vec<(i64, i64)> {
        self.nodes
            .iter()
            .flat_map(|n| n.next.iter().map(move |to| (n.id, *to)))
            .filter(|(_, to)| self.resolve(*to).is_none())
            .collect()
    }
}

/// The voice bank of a conversation's own voiced lines:
/// `/resources/<language>/bnk2/<name, dots as underscores>.acb`. Checked on a
/// flashpoint conversation: all 15 of its bank's sounds are named for its
/// nodes with lines. Some speakers (the ship droid) use a shared bank and a
/// sound id instead ([`Node::voice_bank`], [`Node::sound`]), not mapped yet.
pub fn voice_bank_path(language: &str, conversation: &str) -> String {
    format!(
        "/resources/{language}/bnk2/{}.acb",
        conversation.replace('.', "_")
    )
}

/// A node's sound in its conversation's bank, best match first. The
/// player character's lines are voiced per class and gender:
/// `<bank name>_<node>_<class>_<m|f>.wem` (class as the game names it:
/// `jedi_knight`, `jedi_wizard`, `trooper`, `smuggler`, ...). Other
/// speakers' lines are `<bank name>_<node>_<m|f>.wem`, the letter for the
/// player's gender (often only `m`). Both are offered, class first.
/// Checked on two conversations: the Republic ship droid's (its 38 lines
/// plain; 12 of the player's 13 lines by class) and a Jedi Knight story
/// one (the player's 3 lines as `jedi_knight_m` and `_f`).
pub fn voice_entries(conversation: &str, node: i64, class: &str, female: bool) -> Vec<String> {
    let base = format!("{}_{node}", conversation.replace('.', "_"));
    let genders = if female { ["f", "m"] } else { ["m", "f"] };
    let mut out: Vec<String> = genders
        .iter()
        .map(|g| format!("{base}_{class}_{g}.wem"))
        .collect();
    out.extend(genders.iter().map(|g| format!("{base}_{g}.wem")));
    out
}

/// A conversation's FaceFX animations: one `.fxe` per conversation,
/// `cnv.a.b` -> `/resources/<language>/fxe/cnv/a/b.fxe`, and the alien-voice
/// lines in a second tree. Both are offered, the localized one first, so the
/// caller reads the first that exists and does not guess which. [verify] on a
/// real conversation's own `.fxe`.
pub fn face_anim_paths(language: &str, conversation: &str) -> Vec<String> {
    let stem = conversation
        .strip_prefix("cnv.")
        .unwrap_or(conversation)
        .replace('.', "/");
    vec![
        format!("/resources/{language}/fxe/cnv/{stem}.fxe"),
        format!("/resources/alien/fxe/cnv/alien_vo/{stem}.fxe"),
    ]
}

/// A localized string reference held in an object's fields (`...a787ee87`:
/// a map of one object holding the table and the string's id). The same
/// map gives a conversation node its line and an NPC its on-screen name
/// (table `str.npc`).
pub fn string_ref(fields: &[Field]) -> Option<(String, u64)> {
    match get(fields, LINE) {
        Some(Value::Map(entries)) => entries.iter().find_map(|(_, v)| {
            let Value::Object(f) = v else { return None };
            match (get(f, LINE_TABLE), get(f, LINE_STRING)) {
                (Some(Value::Str(t)), Some(Value::Int(s))) => Some((t.clone(), *s as u64)),
                _ => None,
            }
        }),
        _ => None,
    }
}

fn get(fields: &[Field], id: u64) -> Option<&Value> {
    fields.iter().find(|f| f.id == id).map(|f| &f.value)
}

fn ints(v: Option<&Value>) -> Vec<i64> {
    match v {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|x| match x {
                Value::Int(i) => Some(*i),
                _ => None,
            })
            .collect(),
        _ => vec![],
    }
}

fn quest_entry(quests: &mut Vec<QuestCondition>, quest: u64) -> usize {
    if let Some(i) = quests.iter().position(|q| q.quest == quest) {
        return i;
    }
    quests.push(QuestCondition {
        quest,
        ..Default::default()
    });
    quests.len() - 1
}

fn node(fields: &[Field]) -> Option<Node> {
    let Some(Value::Int(id)) = get(fields, NODE_ID) else {
        return None;
    };
    let line = string_ref(fields);
    let mut quests: Vec<QuestCondition> = vec![];
    if let Some(Value::Map(m)) = get(fields, QUEST_FLAG) {
        for (k, v) in m {
            if let (Value::Ref(q) | Value::Ref2(q), Value::Bool(b)) = (k, v) {
                let i = quest_entry(&mut quests, *q);
                quests[i].flag = Some(*b);
            }
        }
    }
    if let Some(Value::Map(m)) = get(fields, QUEST_STEPS) {
        for (k, v) in m {
            if let Value::Ref(q) | Value::Ref2(q) = k {
                let i = quest_entry(&mut quests, *q);
                quests[i].steps = ints(Some(v));
            }
        }
    }
    Some(Node {
        camera: camera_actions(fields),
        quests,
        special: None,
        plain_start: matches!(get(fields, PLAIN_START), Some(Value::Bool(true))),
        other_conditions: match get(fields, OTHER_CONDITIONS) {
            Some(Value::List(l)) => l.len(),
            _ => 0,
        },
        id: *id,
        next: ints(get(fields, NEXT)),
        speaker: match get(fields, SPEAKER) {
            Some(Value::Ref(r) | Value::Ref2(r)) => Some(*r),
            _ => None,
        },
        voice_bank: match get(fields, VOICE_BANK) {
            Some(Value::Str(s)) => Some(s.clone()),
            _ => None,
        },
        sound: match get(fields, SOUND) {
            Some(Value::Int(i)) => Some(*i),
            _ => None,
        },
        line,
    })
}

/// A conversation's nodes from its decoded fields; `None` if it has no
/// node map.
pub fn read(fields: &Fields) -> Option<Conversation> {
    let Some(Value::Map(entries)) = get(&fields.fields, NODES) else {
        return None;
    };
    let mut nodes: Vec<Node> = entries
        .iter()
        .filter_map(|(_, v)| match v {
            Value::Object(f) => node(f),
            _ => None,
        })
        .collect();
    // Other maps of node-shaped objects (a number and a follow-on list):
    // special nodes some conversations link to.
    let mut node_maps = vec![NODES];
    for top in &fields.fields {
        if top.id == NODES || top.id == LINKS {
            continue;
        }
        let Value::Map(entries) = &top.value else {
            continue;
        };
        let mut is_node_map = false;
        for (_, v) in entries {
            let Value::Object(f) = v else { continue };
            if get(f, NEXT).is_none() {
                continue;
            }
            if let Some(mut n) = node(f) {
                n.special = Some(top.id);
                nodes.push(n);
                is_node_map = true;
            }
        }
        if is_node_map {
            node_maps.push(top.id);
        }
    }
    nodes.sort_by_key(|n| n.id);
    let mut links: Vec<(i64, i64)> = match get(&fields.fields, LINKS) {
        Some(Value::Map(entries)) => entries
            .iter()
            .filter_map(|(_, v)| {
                let Value::Object(f) = v else { return None };
                match (get(f, NODE_ID), get(f, LINK_TO)) {
                    (Some(Value::Int(from)), Some(Value::Int(to))) => Some((*from, *to)),
                    _ => None,
                }
            })
            .collect(),
        _ => vec![],
    };
    links.sort_unstable();
    let root = match get(&fields.fields, ROOT) {
        Some(Value::Object(f)) => ints(get(f, NEXT)),
        _ => vec![],
    };
    // Camera instructions outside the node maps (a per-node camera map, say).
    let mut camera = vec![];
    for top in &fields.fields {
        if node_maps.contains(&top.id) || top.id == LINKS || top.id == ROOT {
            continue;
        }
        camera.extend(actions_under(top));
    }
    Some(Conversation {
        nodes,
        links,
        root,
        stage: stage_name(&fields.fields),
        camera,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: u64, value: Value) -> Field {
        Field { id, kind: 0, value }
    }

    fn node_value(id: i64, next: &[i64], string: i64) -> Value {
        Value::Object(vec![
            f(NODE_ID, Value::Int(id)),
            f(
                NEXT,
                Value::List(next.iter().map(|&n| Value::Int(n)).collect()),
            ),
            f(SPEAKER, Value::Ref(0xe000_0000_0000_0001)),
            f(VOICE_BANK, Value::Str("cnv.bank".into())),
            f(SOUND, Value::Int(42)),
            f(
                LINE,
                Value::Map(vec![(
                    Value::Int(id),
                    Value::Object(vec![
                        f(LINE_STRING, Value::Int(string)),
                        f(LINE_TABLE, Value::Str("str.cnv.test".into())),
                    ]),
                )]),
            ),
        ])
    }

    #[test]
    fn reads_nodes_links_and_lines() {
        let fields = Fields {
            header_ids: vec![],
            class: 25,
            fields: vec![
                f(
                    NODES,
                    Value::Map(vec![
                        (Value::Int(3), node_value(3, &[], 300)),
                        (Value::Int(1), node_value(1, &[2, 3], 100)),
                        (Value::Int(2), node_value(2, &[3, 9, 7], 200)),
                    ]),
                ),
                f(
                    ROOT,
                    Value::Object(vec![f(
                        NEXT,
                        Value::List(vec![Value::Int(2), Value::Int(1)]),
                    )]),
                ),
                f(
                    LINKS,
                    Value::Map(vec![(
                        Value::Int(7),
                        Value::Object(vec![f(NODE_ID, Value::Int(7)), f(LINK_TO, Value::Int(1))]),
                    )]),
                ),
            ],
        };
        let c = read(&fields).unwrap();
        assert_eq!(c.nodes.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(c.node(1).unwrap().next, [2, 3]);
        assert_eq!(c.node(2).unwrap().line, Some(("str.cnv.test".into(), 200)));
        assert_eq!(c.node(1).unwrap().voice_bank.as_deref(), Some("cnv.bank"));
        assert_eq!(c.starts(), [1]);
        assert_eq!(c.links, [(7, 1)]);
        assert_eq!(c.root, [2, 1]);
        assert_eq!(c.resolve(7).map(|n| n.id), Some(1));
        assert_eq!(c.dangling(), [(2, 9)]);
    }

    #[test]
    fn objects_without_nodes_are_not_conversations() {
        let fields = Fields {
            header_ids: vec![],
            class: 0,
            fields: vec![],
        };
        assert!(read(&fields).is_none());
    }

    #[test]
    fn reads_quest_conditions() {
        let quest = 0xe000_0000_0000_00aa;
        let mut node = match node_value(4, &[], 400) {
            Value::Object(f) => f,
            _ => unreachable!(),
        };
        node.push(f(
            QUEST_FLAG,
            Value::Map(vec![(Value::Ref(quest), Value::Bool(true))]),
        ));
        node.push(f(
            QUEST_STEPS,
            Value::Map(vec![(Value::Ref(quest), Value::List(vec![Value::Int(77)]))]),
        ));
        node.push(f(PLAIN_START, Value::Bool(true)));
        let fields = Fields {
            header_ids: vec![],
            class: 25,
            fields: vec![f(
                NODES,
                Value::Map(vec![(Value::Int(4), Value::Object(node))]),
            )],
        };
        let n = read(&fields).unwrap().nodes.remove(0);
        assert_eq!(
            n.quests,
            [QuestCondition {
                quest,
                flag: Some(true),
                steps: vec![77]
            }]
        );
        assert!(n.plain_start);
        assert_eq!(n.other_conditions, 0);
    }

    #[test]
    fn the_start_follows_quest_steps() {
        let quest = 0xe000_0000_0000_00aa;
        let conditioned = |id: i64, steps: Vec<i64>| {
            let Value::Object(mut f) = node_value(id, &[], 0) else {
                unreachable!()
            };
            f.push(super::tests::f(
                QUEST_STEPS,
                Value::Map(vec![(
                    Value::Ref(quest),
                    Value::List(steps.into_iter().map(Value::Int).collect()),
                )]),
            ));
            Value::Object(f)
        };
        let fields = Fields {
            header_ids: vec![],
            class: 25,
            fields: vec![
                f(
                    NODES,
                    Value::Map(vec![
                        (Value::Int(1), node_value(1, &[], 0)),
                        (Value::Int(2), node_value(2, &[], 0)),
                        (Value::Int(3), conditioned(3, vec![77, 78])),
                    ]),
                ),
                f(
                    ROOT,
                    Value::Object(vec![f(
                        NEXT,
                        Value::List(vec![Value::Int(2), Value::Int(3), Value::Int(1)]),
                    )]),
                ),
            ],
        };
        let c = read(&fields).unwrap();
        let at = |step: Option<i64>| {
            c.start(&move |q| (q == quest).then_some(step).flatten().map(|s| vec![s]))
                .map(|n| n.id)
        };
        // At a listed step, the conditioned start wins though it comes second.
        assert_eq!(at(Some(78)), Some(3));
        // Otherwise the first unconditioned start in the root's order.
        assert_eq!(at(Some(5)), Some(2));
        assert_eq!(at(None), Some(2));
    }

    #[test]
    fn voice_files_follow_the_conversation_name() {
        assert_eq!(
            voice_bank_path("en-us", "cnv.qtr.1x3.event"),
            "/resources/en-us/bnk2/cnv_qtr_1x3_event.acb"
        );
        assert_eq!(
            voice_entries("cnv.a.b", 29, "trooper", true),
            [
                "cnv_a_b_29_trooper_f.wem",
                "cnv_a_b_29_trooper_m.wem",
                "cnv_a_b_29_f.wem",
                "cnv_a_b_29_m.wem"
            ]
        );
    }

    #[test]
    fn face_animations_follow_the_conversation_name() {
        assert_eq!(
            face_anim_paths("en-us", "cnv.location.a.b"),
            vec![
                "/resources/en-us/fxe/cnv/location/a/b.fxe".to_string(),
                "/resources/alien/fxe/cnv/alien_vo/location/a/b.fxe".to_string(),
            ]
        );
    }

    #[test]
    fn special_node_maps_are_followed() {
        let special = 0x4000_0042_9801_f2f4;
        let fields = Fields {
            header_ids: vec![],
            class: 25,
            fields: vec![
                f(
                    NODES,
                    Value::Map(vec![(Value::Int(1), node_value(1, &[5], 0))]),
                ),
                f(
                    special,
                    Value::Map(vec![(
                        Value::Int(5),
                        Value::Object(vec![
                            f(NODE_ID, Value::Int(5)),
                            f(NEXT, Value::List(vec![])),
                        ]),
                    )]),
                ),
            ],
        };
        let c = read(&fields).unwrap();
        assert_eq!(c.node(5).unwrap().special, Some(special));
        assert!(c.dangling().is_empty());
    }

    #[test]
    fn reads_camera_instructions_by_shape() {
        let instructions = Value::Map(vec![
            (
                Value::Int(1),
                Value::Object(vec![
                    f(0x40, Value::Str("CAM2".into())),
                    f(0x41, Value::Float(2.5)),
                ]),
            ),
            (
                Value::Int(2),
                Value::Object(vec![f(0x40, Value::Int(3)), f(0x41, Value::Float(1.0))]),
            ),
            (
                Value::Int(3),
                Value::Object(vec![f(0x40, Value::Str("CAM4".into()))]),
            ),
            // A small number on its own is not evidence: too many objects
            // hold one.
            (Value::Int(4), Value::Object(vec![f(0x40, Value::Int(7))])),
        ]);
        let Value::Object(mut node_fields) = node_value(1, &[], 100) else {
            unreachable!()
        };
        node_fields.push(f(0x42, instructions));
        let fields = Fields {
            header_ids: vec![],
            class: 25,
            fields: vec![
                f(
                    NODES,
                    Value::Map(vec![(Value::Int(1), Value::Object(node_fields))]),
                ),
                f(0x43, Value::Str("stg.test.intro".into())),
            ],
        };
        let c = read(&fields).unwrap();
        assert_eq!(c.stage.as_deref(), Some("stg.test.intro"));
        let actions = &c.nodes[0].camera;
        assert_eq!(actions.len(), 3);
        assert_eq!(actions[0].kind, CameraActionKind::Move);
        assert_eq!(actions[0].mark.as_deref(), Some("CAM2"));
        assert_eq!(actions[0].seconds, Some(2.5));
        // The field it was found under, so the rule can be checked.
        assert_eq!(actions[0].field, 0x42);
        // A number beside a duration is a mark's number.
        assert_eq!(actions[1].kind, CameraActionKind::Move);
        assert_eq!(actions[1].mark.as_deref(), Some("CAM3"));
        // A name with no duration is a cut.
        assert_eq!(actions[2].kind, CameraActionKind::Set);
        assert_eq!(actions[2].seconds, None);
        assert_eq!(c.camera_actions().len(), 3);
        assert_eq!(c.camera_actions()[0].0, Some(1));
    }

    #[test]
    fn camera_instructions_can_sit_outside_the_nodes() {
        let fields = Fields {
            header_ids: vec![],
            class: 25,
            fields: vec![
                f(
                    NODES,
                    Value::Map(vec![(Value::Int(1), node_value(1, &[], 0))]),
                ),
                f(
                    0x50,
                    Value::Map(vec![(
                        Value::Int(1),
                        Value::Object(vec![
                            f(0x51, Value::Ref(0xe000_0000_0000_00aa)),
                            f(0x52, Value::Float(0.75)),
                        ]),
                    )]),
                ),
            ],
        };
        let c = read(&fields).unwrap();
        assert_eq!(c.camera.len(), 1);
        assert_eq!(c.camera[0].kind, CameraActionKind::Move);
        assert_eq!(c.camera[0].mark_ref, Some(0xe000_0000_0000_00aa));
        assert_eq!(c.camera[0].mark, None);
        // The node maps are not read twice.
        assert!(c.nodes[0].camera.is_empty());
        assert_eq!(c.camera_actions().len(), 1);
        assert_eq!(c.camera_actions()[0].0, None);
        assert_eq!(c.stage, None);
    }
}
