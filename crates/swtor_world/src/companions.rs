//! The companions the install itself names: its `npc.companion.*` records,
//! the class from the name's own segment (`npc.companion.jedi_knight.t7`,
//! the shape the ship droid's record has), and the on-screen name from the
//! string table the record points into.
//!
//! The roster is not written here. Which companions a character has
//! unlocked, and what a companion can do, are the game's own data and a
//! character's own progress; neither is in this crate.
//!
//! `[verify]` that `npc.companion.` holds every recruit: it is the game's own
//! naming, seen on the Jedi Knight ship droid's speaker record, and a
//! companion the install names another way is simply absent from this list
//! rather than guessed at. `tor companions` prints what one install holds.

use crate::catalog::PrototypeCatalog;
use fmt_swtor::cnv;
use fmt_swtor::stb;
use tor_vfs::Install;

/// One companion record the install names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Companion {
    /// The install's own name for the record (`npc.companion.…`).
    pub record: String,
    /// The class whose story it belongs to, from the record's own name;
    /// empty when the name does not say.
    pub class: String,
    /// The on-screen name, read from the string table the record names.
    pub display: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roster {
    pub companions: Vec<Companion>,
}

impl Roster {
    /// The companions one class's story has, in the install's name order.
    pub fn of_class<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a Companion> {
        self.companions.iter().filter(move |c| c.class == class)
    }

    pub fn by_name(&self, display: &str) -> Option<&Companion> {
        self.companions.iter().find(|c| {
            c.display
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(display))
        })
    }
}

/// The class a record's name gives it, if any.
pub fn class_of(record: &str) -> String {
    let mut parts = record.split('.');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("npc"), Some("companion"), Some(class)) => class.to_string(),
        _ => String::new(),
    }
}

/// Every companion record the install names, read from the catalog's one walk
/// of it. A record that will not decode is absent rather than fatal.
pub fn read(install: &Install, catalog: &PrototypeCatalog, language: &str) -> Roster {
    let mut companions: Vec<Companion> = catalog
        .names_starting_with("npc.companion.")
        .into_iter()
        .map(|record| Companion {
            class: class_of(&record),
            display: catalog
                .fields_by_name(install, &record)
                .ok()
                .and_then(|fields| display_name(install, language, &fields)),
            record,
        })
        .collect();
    companions.sort_by(|a, b| a.record.cmp(&b.record));
    Roster { companions }
}

/// The on-screen name a record points at, from its own string table.
fn display_name(
    install: &Install,
    language: &str,
    fields: &fmt_swtor::gom::fields::Fields,
) -> Option<String> {
    let (table, id) = cnv::string_ref(&fields.fields)?;
    let bytes = install.read(&stb::path(language, &table))?.ok()?;
    let entries = stb::read(&bytes).ok()?;
    let found = stb::lookup(&entries, id);
    // Variant 0 is a name; a reference may only have another variant.
    found
        .iter()
        .find(|e| e.id & 0xffff_ffff == 0)
        .or_else(|| found.first())
        .map(|e| e.text.to_string())
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_records_own_name_says_the_class() {
        assert_eq!(class_of("npc.companion.jedi_knight.t7"), "jedi_knight");
        assert_eq!(
            class_of("npc.companion.imperial_agent.kaliyo"),
            "imperial_agent"
        );
        assert_eq!(class_of("npc.location.ship.generic.c2n2"), "");
        assert_eq!(class_of("npc.companion"), "");
        assert_eq!(class_of("abl.knight.slash"), "");
    }

    #[test]
    fn the_roster_filters_by_class() {
        let roster = Roster {
            companions: vec![
                Companion {
                    record: "npc.companion.jedi_knight.t7".into(),
                    class: "jedi_knight".into(),
                    display: Some("T7-O1".into()),
                },
                Companion {
                    record: "npc.companion.jedi_knight.doc".into(),
                    class: "jedi_knight".into(),
                    display: Some("Doc".into()),
                },
                Companion {
                    record: "npc.companion.sith_warrior.vette".into(),
                    class: "sith_warrior".into(),
                    display: None,
                },
            ],
        };
        assert_eq!(roster.of_class("jedi_knight").count(), 2);
        assert_eq!(roster.of_class("trooper").count(), 0);
        assert_eq!(
            roster.by_name("doc").unwrap().record,
            "npc.companion.jedi_knight.doc"
        );
        assert!(roster.by_name("nobody").is_none());
    }
}
