//! `tor arena <area id>`: the enemies an area's spawners post — each
//! spawner, the `npc.` record its rows name, its anchor in the sim's own
//! space — with every room or spawner that could not be read, as a table or
//! as JSON. The same walk `swtor_world::encounter::from_spawners` takes, so
//! the postings can be checked against an install without the viewer.

use swtor_world::catalog::{InstallSource, PrototypeCatalog};
use swtor_world::encounter::{Posting, postings};
use swtor_world::spawners::area_spawners_with_problems;
use tor_vfs::Install;

use crate::json;

/// An area's name, the enemies its spawners post, and every note: a room
/// that could not be read, or a spawner whose rows name no creature.
pub fn collect(install: &Install, id: &str) -> Result<(String, Vec<Posting>, Vec<String>), String> {
    let (area, spawners, room_problems) = area_spawners_with_problems(install, id)?;
    let mut notes: Vec<String> = room_problems
        .into_iter()
        .map(|problem| format!("room not read: {problem}"))
        .collect();
    let catalog = PrototypeCatalog::new(install);
    let source = InstallSource {
        catalog: &catalog,
        install,
    };
    let (posted, spawner_notes) = postings(&source, &spawners);
    notes.extend(spawner_notes);
    Ok((area.name, posted, notes))
}

/// The table, a line at a time.
pub fn lines(area: &str, posted: &[Posting], notes: &[String]) -> Vec<String> {
    let mut out = vec![format!(
        "{area}: {} enemies posted by its spawners",
        posted.len()
    )];
    for enemy in posted {
        out.push(format!(
            "  {} | {} | ({}, {}, {}) cm",
            enemy.spawner, enemy.record, enemy.position[0], enemy.position[1], enemy.position[2]
        ));
    }
    for note in notes {
        out.push(format!("  note: {note}"));
    }
    out
}

/// The same postings as JSON, for a diff between two game builds.
pub fn json(area: &str, posted: &[Posting], notes: &[String]) -> String {
    let enemies: Vec<String> = posted
        .iter()
        .map(|enemy| {
            format!(
                "{{\"spawner\":{},\"record\":{},\"position\":[{},{},{}]}}",
                json::str(&enemy.spawner),
                json::str(&enemy.record),
                enemy.position[0],
                enemy.position[1],
                enemy.position[2]
            )
        })
        .collect();
    let notes: Vec<String> = notes.iter().map(|note| json::str(note)).collect();
    format!(
        "{{\"area\":{},\"enemies\":[{}],\"notes\":[{}]}}",
        json::str(area),
        enemies.join(","),
        notes.join(",")
    )
}

/// The table, printed; exits non-zero when the area has no `area.dat`.
pub fn show(install: &Install, id: &str, as_json: bool) {
    match collect(install, id) {
        Ok((area, posted, notes)) => {
            if as_json {
                println!("{}", json(&area, &posted, &notes));
                return;
            }
            for line in lines(&area, &posted, &notes) {
                println!("{line}");
            }
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posted() -> Vec<Posting> {
        vec![
            Posting {
                spawner: "guard".into(),
                record: "npc.ship.guard".into(),
                position: [150, 200, 0],
            },
            Posting {
                spawner: "c2n2".into(),
                record: "npc.ship.c2n2".into(),
                position: [0, 0, 0],
            },
        ]
    }

    #[test]
    fn the_table_names_the_spawner_record_and_anchor() {
        let lines = lines(
            "Ship",
            &posted(),
            &["empty: its spawner rows name no npc record".into()],
        );
        assert!(lines[0].contains("2 enemies posted"), "{lines:?}");
        assert!(lines[1].contains("guard"), "{lines:?}");
        assert!(lines[1].contains("npc.ship.guard"), "{lines:?}");
        assert!(lines[1].contains("(150, 200, 0) cm"), "{lines:?}");
        assert!(lines[3].contains("note: empty"), "{lines:?}");
    }

    #[test]
    fn json_carries_every_field() {
        let out = json("Ship", &posted(), &["plain: no npc record".into()]);
        assert!(
            out.starts_with(r#"{"area":"Ship","enemies":[{"spawner":"guard""#),
            "{out}"
        );
        assert!(
            out.contains(r#""record":"npc.ship.guard","position":[150,200,0]"#),
            "{out}"
        );
        assert!(
            out.ends_with(r#""notes":["plain: no npc record"]}"#),
            "{out}"
        );
    }
}
