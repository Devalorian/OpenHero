//! `tor lights <area id>`: what an area's files carry that could light it,
//! printed without a window — the per-room settings text in `area.dat`,
//! the properties its rooms use beyond the four the engine reads, the
//! texture coordinates its models carry, and the material inputs the reader
//! does not use. `tor lights --areas` does the same across every area the
//! install names, listing each setting string, unknown property id and
//! unread material input once, with the areas it appears in, and reads only
//! each model's material names to do it.
//!
//! `--json` prints either as one JSON object, key by key in a fixed order,
//! so two patches' reports can be diffed. Nothing is guessed: a run's
//! lighting is chosen after this says what the install has.

use crate::json;
use swtor_world::lights;
use tor_vfs::Install;

pub fn show(install: &Install, id: &str, as_json: bool) {
    match lights::inventory(install, id) {
        Ok(inventory) => {
            if as_json {
                println!("{}", inventory_json(&inventory));
            } else {
                for line in lights::report(&inventory) {
                    println!("{line}");
                }
            }
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// Every area the install names, swept in one pass. Areas are found by name,
/// so without a hash dictionary (`--names dict.txt`) there are none to sweep.
pub fn areas(install: &Install, as_json: bool) {
    let ids = crate::palette::area_ids(install);
    let named = lights::sweep(install, &ids);
    let unnamed = install.unnamed().count();
    if ids.is_empty() {
        if as_json {
            println!("{}", sweep_json(&named));
        } else {
            println!("no areas are named in the install, so none can be swept");
            println!("a hash dictionary names them: tor lights --areas --names dict.txt");
            if unnamed > 0 {
                println!("{unnamed} entries stay unnamed without one");
            }
        }
        return;
    }
    if as_json {
        println!("{}", sweep_json(&named));
        return;
    }
    println!(
        "{} areas named in the install{}",
        ids.len(),
        if unnamed > 0 {
            format!(
                "; {unnamed} entries are unnamed, so areas among them are not swept (--names dict.txt)"
            )
        } else {
            String::new()
        }
    );
    for line in lights::sweep_report(&named) {
        println!("{line}");
    }
}

/// A JSON array of strings, in order.
fn strings(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|item| json::str(item)).collect();
    format!("[{}]", parts.join(","))
}

/// One area's report as JSON.
fn inventory_json(inventory: &lights::Inventory) -> String {
    let properties: Vec<String> = inventory
        .properties
        .iter()
        .map(|property| {
            format!(
                "{{\"id\":\"0x{:08x}\",\"known\":{},\"kind\":{},\"instances\":{},\"rooms\":{},\"example\":{}}}",
                property.id,
                property.known.map_or("null".to_string(), json::str),
                json::str(property.kind),
                property.instances,
                property.rooms,
                json::str(&property.example)
            )
        })
        .collect();
    let unread: Vec<String> = inventory
        .unread
        .iter()
        .map(|(name, count)| format!("{}:{count}", json::str(name)))
        .collect();
    format!(
        "{{\"area\":{},\"name\":{},\"rooms\":{},\"instances\":{},\"assets\":{},\"settings\":{},\"properties\":[{}],\"uvs\":{{\"models\":{},\"with_second\":{}}},\"unread\":{{{}}},\"other_assets\":{},\"problems\":{}}}",
        json::str(&inventory.area.id.to_string()),
        json::str(&inventory.area.name),
        inventory.area.rooms.len(),
        inventory.instances,
        inventory.area.assets.len(),
        strings(&inventory.settings),
        properties.join(","),
        inventory.uvs.models,
        inventory.uvs.with_second,
        unread.join(","),
        strings(&inventory.other_assets),
        strings(&inventory.problems)
    )
}

/// The sweep as JSON: one object per area, in the order swept.
fn sweep_json(sweep: &lights::Sweep) -> String {
    let areas: Vec<String> = sweep
        .areas
        .iter()
        .map(|area| {
            let unknown: Vec<String> = area
                .unknown
                .iter()
                .map(|property| {
                    format!(
                        "{{\"id\":\"0x{:08x}\",\"kind\":{},\"example\":{}}}",
                        property.id,
                        json::str(property.kind),
                        json::str(&property.example)
                    )
                })
                .collect();
            let unread: Vec<String> = area.unread.iter().map(|name| json::str(name)).collect();
            format!(
                "{{\"id\":{},\"settings\":{},\"unknown\":[{}],\"unread\":[{}],\"problems\":{},\"error\":{}}}",
                json::str(&area.id),
                strings(&area.settings),
                unknown.join(","),
                unread.join(","),
                strings(&area.problems),
                area.error
                    .as_ref()
                    .map_or("null".to_string(), |error| json::str(error))
            )
        })
        .collect();
    format!("{{\"areas\":[{}]}}", areas.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::area::Area;
    use std::collections::{BTreeMap, BTreeSet};
    use swtor_world::lights::{Findings, Inventory, Property, Sweep, UvSets};

    fn inventory() -> Inventory {
        Inventory {
            area: Area {
                rooms: vec!["room_a".into()],
                assets: vec![],
                paths: vec![],
                name: "a \"quoted\" area".into(),
                id: 7,
            },
            instances: 3,
            properties: vec![Property {
                id: 0x4f77_e269,
                known: Some("position"),
                kind: "vec3",
                instances: 3,
                rooms: 1,
                example: "(0.000, 0.000, 0.000)".into(),
            }],
            uvs: UvSets {
                models: 2,
                with_second: 1,
            },
            unread: BTreeMap::from([("LightmapMap".to_string(), 2)]),
            settings: vec!["sun=none".into()],
            other_assets: vec![r"\art\light.dds".into()],
            problems: vec![],
        }
    }

    #[test]
    fn an_inventory_is_json_with_every_field() {
        let text = inventory_json(&inventory());
        assert!(text.starts_with("{\"area\":\"7\""), "{text}");
        assert!(
            text.contains("\"name\":\"a \\\"quoted\\\" area\""),
            "{text}"
        );
        assert!(
            text.contains(
                "\"properties\":[{\"id\":\"0x4f77e269\",\"known\":\"position\",\"kind\":\"vec3\""
            ),
            "{text}"
        );
        assert!(
            text.contains("\"uvs\":{\"models\":2,\"with_second\":1}"),
            "{text}"
        );
        assert!(text.contains("\"unread\":{\"LightmapMap\":2}"), "{text}");
        assert!(text.contains("\"settings\":[\"sun=none\"]"), "{text}");
        assert!(text.ends_with("\"problems\":[]}"), "{text}");
    }

    #[test]
    fn a_sweep_is_json_with_a_null_error() {
        let sweep = Sweep {
            areas: vec![Findings {
                id: "a1".into(),
                settings: vec![],
                unknown: vec![],
                unread: BTreeSet::from(["LightmapMap".to_string()]),
                problems: vec!["x.gr2: short".into()],
                error: None,
            }],
        };
        assert_eq!(
            sweep_json(&sweep),
            "{\"areas\":[{\"id\":\"a1\",\"settings\":[],\"unknown\":[],\"unread\":[\"LightmapMap\"],\"problems\":[\"x.gr2: short\"],\"error\":null}]}"
        );
    }
}
