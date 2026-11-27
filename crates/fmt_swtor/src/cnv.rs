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

use crate::gom::fields::{Field, Fields, Value};

/// The map of nodes, keyed by node number.
pub const NODES: u64 = 0x4000_0007_6683_c66d;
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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub id: i64,
    pub next: Vec<i64>,
    pub speaker: Option<u64>,
    pub voice_bank: Option<String>,
    pub sound: Option<i64>,
    /// The string table (`str.cnv...`) and the string's id in it.
    pub line: Option<(String, u64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Conversation {
    /// In node number order.
    pub nodes: Vec<Node>,
    /// Link nodes: (number, the node it jumps to), in number order.
    pub links: Vec<(i64, i64)>,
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

    /// Nodes no other node leads to: where the conversation can start.
    pub fn starts(&self) -> Vec<i64> {
        self.nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| !self.nodes.iter().any(|n| n.next.contains(id)))
            .collect()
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

fn node(fields: &[Field]) -> Option<Node> {
    let Some(Value::Int(id)) = get(fields, NODE_ID) else {
        return None;
    };
    let line = match get(fields, LINE) {
        Some(Value::Map(entries)) => entries.iter().find_map(|(_, v)| {
            let Value::Object(f) = v else { return None };
            match (get(f, LINE_TABLE), get(f, LINE_STRING)) {
                (Some(Value::Str(t)), Some(Value::Int(s))) => Some((t.clone(), *s as u64)),
                _ => None,
            }
        }),
        _ => None,
    };
    Some(Node {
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
    Some(Conversation { nodes, links })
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
}
