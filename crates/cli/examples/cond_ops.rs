//! Census of the comparison tokens in conversation conditions and actions:
//! what each comparison compares (a literal, a quest variable with or
//! without a starting value, another term), and how often sibling branches
//! compare one variable against different starting values (an exclusive
//! choice). Also counts the quest variables that declare a starting value.
//!
//! cargo run --release -p cli --example cond_ops

use std::collections::{BTreeMap, HashMap};

fn main() {
    let root = tor_vfs::Install::find().expect("no install");
    let install = tor_vfs::Install::open(&root).expect("open install");
    let catalog = swtor_world::catalog::PrototypeCatalog::new(&install);
    let mut defaults: HashMap<u64, i64> = HashMap::new();
    let mut declared = 0usize;
    let mut with_defaults = 0usize;
    for (_, _, fields) in catalog.records_starting_with(&install, "qst.") {
        if let Some(q) = fmt_swtor::qst::read(&fields) {
            declared += q.variables.len();
            if !q.defaults.is_empty() {
                with_defaults += 1;
            }
            defaults.extend(q.defaults.iter().copied());
        }
    }
    let mut values: BTreeMap<i64, usize> = BTreeMap::new();
    for v in defaults.values() {
        *values.entry(*v).or_default() += 1;
    }
    println!(
        "quest variables: {declared} declared, {} with a starting value in {with_defaults} quests; values {:?}",
        defaults.len(),
        values.iter().take(12).collect::<Vec<_>>()
    );

    let kind = |t: u64| -> &'static str {
        if t <= 2 {
            "lit"
        } else if t <= 0xfff {
            "op"
        } else if fmt_swtor::cnv::player_term(t, "", false).is_some() {
            "player"
        } else if defaults.contains_key(&t) {
            "var+default"
        } else {
            "var"
        }
    };
    let mut ops: BTreeMap<(u64, &str, &str), usize> = BTreeMap::new();
    let mut actions: BTreeMap<(u64, &str), usize> = BTreeMap::new();
    let (mut groups, mut exclusive, mut overlapping) = (0usize, 0usize, 0usize);
    let mut example = None;
    let mut convs = 0usize;
    for h in &install.sweep_order() {
        let Some(Ok(head)) = install.read_hash_prefix(*h, 4) else {
            continue;
        };
        if &head[..] != fmt_swtor::gom::prototype::MAGIC {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(*h) else {
            continue;
        };
        let Ok(node) = fmt_swtor::gom::prototype::read(&bytes) else {
            continue;
        };
        if node.kind() != "cnv" {
            continue;
        }
        let Some(c) = node.decode().ok().and_then(|f| fmt_swtor::cnv::read(&f)) else {
            continue;
        };
        convs += 1;
        for n in &c.nodes {
            let t = &n.condition;
            for i in 2..t.len() {
                if (3..=0xfff).contains(&t[i]) && t[i] != 8 && t[i] != 9 {
                    *ops.entry((t[i], kind(t[i - 2]), kind(t[i - 1])))
                        .or_default() += 1;
                }
            }
            if let Some((_, e)) = &n.action
                && e.len() >= 3
            {
                *actions.entry((e[2], kind(e[1]))).or_default() += 1;
            }
            // Sibling branches each comparing one variable with op 12.
            let compared: Vec<(u64, u64)> = n
                .next
                .iter()
                .filter_map(|id| c.resolve(*id))
                .filter_map(|b| {
                    let t = &b.condition;
                    (2..t.len())
                        .find(|&i| t[i] == 12 && kind(t[i - 2]) != "lit" && kind(t[i - 1]) != "lit")
                        .map(|i| (t[i - 2], t[i - 1]))
                })
                .collect();
            if compared.len() >= 2 && compared.len() == n.next.len() {
                groups += 1;
                let values: Option<Vec<i64>> = compared
                    .iter()
                    .map(|(_, c)| defaults.get(c).copied())
                    .collect();
                let same_var = compared.iter().all(|(v, _)| *v == compared[0].0);
                match values {
                    Some(mut v) if same_var => {
                        let len = v.len();
                        v.sort_unstable();
                        v.dedup();
                        if v.len() == len {
                            exclusive += 1;
                            example.get_or_insert_with(|| (node.name.to_string(), n.id));
                        } else {
                            overlapping += 1;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    println!("{convs} conversations");
    println!("condition comparisons (op, left, right): count");
    for (k, v) in &ops {
        println!("  {k:?}: {v}");
    }
    println!("actions (op, operand): count");
    for (k, v) in &actions {
        println!("  {k:?}: {v}");
    }
    println!(
        "branch groups all comparing with 12: {groups}; one variable against distinct starting values: {exclusive}; repeated values: {overlapping}; e.g. {example:?}"
    );
}
