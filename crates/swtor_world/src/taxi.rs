//! An area's taxi network, as the game's own data lays it out.
//!
//! Each taxi pad is a map note (`mapnotes.not`) whose template is a
//! `mpn.….taxi.*` record. That record names its pad's terminal, a `tax.*`
//! record, and the terminal lists its routes: the terminal each leads to,
//! the fare, and the area path (`pth.….taxi.*` in `area.dat`) the speeder
//! flies, possibly backwards.

use std::collections::HashMap;

use fmt_swtor::gom::known::TaxiRecord;

use crate::catalog::{PrototypeCatalog, as_id, field};

/// A map note template's terminal (`mpn.….taxi.jeditemple` names
/// `tax.tython.poi_jedi_temple`).
const MPN_TAXI: u64 = 0x4000_0030_6768_8080;

/// One taxi terminal: where its pad's map note is, what it is called, and
/// where it flies.
#[derive(Debug, Clone, PartialEq)]
pub struct Terminal {
    /// The `tax.*` record's id.
    pub id: u64,
    /// The `tax.*` record's name (`tax.tython.poi_jedi_temple`).
    pub record: String,
    /// What the game calls it (`Jedi Temple`).
    pub name: String,
    /// The pad's map note, in the area's own units (a tenth of a metre).
    pub at: [f32; 3],
    pub routes: Vec<Route>,
    /// The area path a taxi lands along here (`pth.….taxi.arrival_*`).
    pub arrival: Option<String>,
}

/// One flight from a terminal.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// The terminal it lands at.
    pub to: u64,
    /// The fare, in credits.
    pub cost: i64,
    /// The area path the speeder flies (`pth.….taxi.*`).
    pub path: Option<String>,
    /// Whether the path is flown from its end to its start.
    pub reversed: bool,
}

/// The area's taxi terminals, each once, in map note order. An area with no
/// taxi pads has none.
pub fn terminals(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    area_id: &str,
) -> Vec<Terminal> {
    let path = format!("{}/mapnotes.not", crate::areas::area_folder(area_id));
    let Some(Ok(bytes)) = install.read(&path) else {
        return Vec::new();
    };
    let Ok(notes) = fmt_swtor::mapnotes::read(&bytes) else {
        return Vec::new();
    };
    // A terminal's name is an id in `str.tax.terminals` ("Jedi Temple
    // Speeder").
    let names = install
        .read(&fmt_swtor::stb::path("en-us", "tax.terminals"))
        .and_then(Result::ok);
    let entries = names
        .as_deref()
        .and_then(|bytes| fmt_swtor::stb::read(bytes).ok())
        .unwrap_or_default();
    let mut out: Vec<Terminal> = Vec::new();
    for note in &notes {
        let (Some(at), Some(template)) = (note.position, note.template_fqn.as_deref()) else {
            continue;
        };
        let Some(mpn) = template_record(template) else {
            continue;
        };
        let Ok(fields) = catalog.fields_by_name(install, &mpn) else {
            continue;
        };
        let Some(id) = field(&fields, MPN_TAXI).and_then(as_id) else {
            continue;
        };
        if out.iter().any(|t| t.id == id) {
            continue;
        }
        let Ok((record, tax)) = catalog.fields_and_name_by_id(install, id) else {
            continue;
        };
        let tax = TaxiRecord::from_fields(&tax);
        let name = tax
            .name_id
            .and_then(|n| u64::try_from(n).ok())
            .and_then(|id| {
                fmt_swtor::stb::exact(&entries, id)
                    .first()
                    .map(|e| e.text.trim().to_string())
            })
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| words(&record));
        out.push(Terminal {
            id,
            record,
            name,
            at,
            arrival: tax.arrival_point.clone(),
            routes: tax
                .routes
                .iter()
                .filter_map(|r| {
                    Some(Route {
                        to: r.destination_id?,
                        cost: r.cost.unwrap_or(0),
                        path: r.path_fqn.clone(),
                        reversed: r.reversed,
                    })
                })
                .collect(),
        });
    }
    out
}

/// The `mpn.*` record a map note's template file names:
/// `\server\mpn\location\tython\taxi\jeditemple.mpn` is
/// `mpn.location.tython.taxi.jeditemple`. Only taxi templates.
fn template_record(template: &str) -> Option<String> {
    let path = template.replace('\\', "/").to_ascii_lowercase();
    let rest = path.trim_start_matches('/').strip_prefix("server/mpn/")?;
    let stem = rest.strip_suffix(".mpn")?;
    if !stem.split('/').any(|part| part == "taxi") {
        return None;
    }
    Some(format!("mpn.{}", stem.replace('/', ".")))
}

/// A record name's last word as words: `poi_jedi_temple` is `Jedi Temple`.
fn words(record: &str) -> String {
    let last = record.rsplit('.').next().unwrap_or(record);
    last.split('_')
        .filter(|w| !w.is_empty() && !w.starts_with("poi"))
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The terminals a flight from `from` to `to` lands at on the way, both
/// ends included: the fewest legs, then the lowest fare. `None` when the
/// network does not join them.
pub fn route(terminals: &[Terminal], from: u64, to: u64) -> Option<Vec<u64>> {
    let by_id: HashMap<u64, &Terminal> = terminals.iter().map(|t| (t.id, t)).collect();
    by_id.get(&from)?;
    // Breadth first, the cheaper leg kept on a tie.
    let mut best: HashMap<u64, (usize, i64, u64)> = HashMap::new();
    best.insert(from, (0, 0, from));
    let mut frontier = vec![from];
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for at in frontier {
            let (legs, fare, _) = best[&at];
            let Some(t) = by_id.get(&at) else { continue };
            for r in &t.routes {
                let cand = (legs + 1, fare + r.cost, at);
                let better = match best.get(&r.to) {
                    None => true,
                    Some(old) => (cand.0, cand.1) < (old.0, old.1),
                };
                if better {
                    best.insert(r.to, cand);
                    next.push(r.to);
                }
            }
        }
        frontier = next;
    }
    best.get(&to)?;
    let mut out = vec![to];
    let mut at = to;
    while at != from {
        at = best[&at].2;
        out.push(at);
    }
    out.reverse();
    Some(out)
}

/// The fare from `from` to `to` along [`route`].
pub fn fare(terminals: &[Terminal], legs: &[u64]) -> i64 {
    legs.windows(2)
        .map(|w| {
            terminals
                .iter()
                .find(|t| t.id == w[0])
                .and_then(|t| t.routes.iter().find(|r| r.to == w[1]))
                .map_or(0, |r| r.cost)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: u64, routes: &[(u64, i64)]) -> Terminal {
        Terminal {
            id,
            record: format!("tax.test.poi_{id}"),
            name: String::new(),
            at: [0.0; 3],
            arrival: None,
            routes: routes
                .iter()
                .map(|&(to, cost)| Route {
                    to,
                    cost,
                    path: None,
                    reversed: false,
                })
                .collect(),
        }
    }

    #[test]
    fn a_template_names_its_record() {
        assert_eq!(
            template_record(r"\server\mpn\location\tython\taxi\jeditemple.mpn").as_deref(),
            Some("mpn.location.tython.taxi.jeditemple")
        );
        assert_eq!(
            template_record(r"\server\mpn\location\tython\world\x.mpn"),
            None
        );
        assert_eq!(
            words("tax.tython.poi05_kalikori_village"),
            "Kalikori Village"
        );
    }

    #[test]
    fn a_route_takes_the_fewest_legs_then_the_lowest_fare() {
        let net = vec![
            t(1, &[(2, 10), (3, 5)]),
            t(2, &[(4, 10)]),
            t(3, &[(4, 1)]),
            t(4, &[]),
        ];
        assert_eq!(route(&net, 1, 4), Some(vec![1, 3, 4]));
        assert_eq!(fare(&net, &[1, 3, 4]), 6);
        assert_eq!(route(&net, 4, 1), None);
        assert_eq!(route(&net, 1, 1), Some(vec![1]));
    }
}
