//! The Collections window's queries (`as.GetsGeneral.getsCollection*`),
//! answered from [`crate::collections::Collections`]. Layouts: see that
//! module.

use crate::Value;
use crate::collections::{Query, STATUS_ALL};
use crate::game::GameData;

fn number(args: &[Value], idx: usize) -> Option<f64> {
    match args.get(idx) {
        Some(Value::Number(n)) if n.is_finite() => Some(*n),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

fn text(args: &[Value], idx: usize) -> String {
    match args.get(idx) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// Answer a Collections query; `None` for any other call.
pub fn handle(game: &GameData, name: &str, args: &[Value]) -> Option<Value> {
    match name {
        // Nothing to list before the host has read the install's records.
        "getsCollectionCategories" => Some(Value::List(
            game.collections()
                .map(|c| c.category_tuples())
                .unwrap_or_default(),
        )),
        "getsCollectionCategoryItems" => {
            let query = Query {
                node: number(args, 0).unwrap_or(0.0).max(0.0) as u32,
                text: text(args, 1),
                status: number(args, 2).map_or(STATUS_ALL, |n| n.max(0.0) as u32),
            };
            let start = number(args, 3).unwrap_or(1.0).max(1.0) as usize;
            let count = number(args, 4).unwrap_or(12.0).max(0.0) as usize;
            let out = game
                .collections()
                .map(|c| c.category_items(query.node, &query.text, query.status, start, count))
                .unwrap_or_else(|| vec![Value::Bool(false)]);
            game.set_collection_query(query);
            Some(Value::List(out))
        }
        // No arguments: the window means its last question.
        "getsFilteredCollectionItemsCount" => {
            let q = game.collection_query();
            Some(Value::Number(game.collections().map_or(0.0, |c| {
                c.filtered(q.node, &q.text, q.status).len() as f64
            })))
        }
        _ => None,
    }
}
