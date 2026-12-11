//! The companions the install itself holds, read from the tables the game
//! uses rather than from a name convention.
//!
//! `chrCompanionInfo_Prototype` holds one row per companion, keyed by that
//! companion's NPC record id. `chrCompanionTable_Prototype` holds one row per
//! origin class, and each row lists the companions that class owns. The
//! contact records in `contactsPrototype` say which `nco.*` record a companion
//! appears under.
//!
//! The roster is not written here. Which companions a character has unlocked,
//! and what a companion can do, are the game's own data and a character's own
//! progress; neither is in this crate.
//!
//! `tor companions` prints what one install holds, and `tor companions --check`
//! reports every row that did not resolve.

use crate::catalog::PrototypeCatalog;
use fmt_swtor::cnv;
use fmt_swtor::gom::fields::{Fields, Value};
use fmt_swtor::stb;
use std::collections::HashMap;
use tor_vfs::Install;

/// `chrCompanionInfo_Prototype`: one row per companion.
pub const INFO_TABLE: &str = "chrCompanionInfo_Prototype";
/// `chrCompanionTable_Prototype`: one row per origin class.
pub const CLASS_TABLE: &str = "chrCompanionTable_Prototype";
/// `contactsPrototype`: the contact list.
pub const CONTACTS_TABLE: &str = "contactsPrototype";

/// The info table's map of companion spec id to its row.
const INFO_ROWS: u64 = 0x4000_000a_4e63_e822;
/// Spec id to a short name id.
const SPEC_SHORT_NAME: u64 = 0x4000_000b_6e5b_b1b8;
/// Short name id to its text.
const SHORT_NAME_TEXT: u64 = 0x4000_000b_72f7_32d7;
/// The class table's map of origin class id to its row.
const CLASS_ROWS: u64 = 0x4000_0010_520a_476a;
/// A class row's list of companion spec ids.
const CLASS_SPECS: u64 = 0x4000_0007_8f6e_ef53;
/// The contact list's map of NPC record id to contact record id.
const NPCS_TO_CONTACTS: u64 = 0x4000_004e_0309_bd99;

/// Where a companion's class came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassSource {
    /// `chrCompanionTable_Prototype` lists the companion under that class.
    Table,
    /// Only the record's own name says which class it belongs to.
    FromName,
    /// Nothing says.
    None,
}

/// One companion row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Companion {
    /// The companion's spec id, which is its NPC record's id.
    pub spec: u64,
    /// The install's name for the NPC record.
    pub record: String,
    /// The origin classes that list it, sorted. A ship droid is listed by
    /// four classes, an ordinary companion by one, and a later-expansion
    /// companion by none.
    pub classes: Vec<String>,
    /// Where `class` came from.
    pub class_source: ClassSource,
    /// The on-screen name, from the record's own string reference.
    pub display: Option<String>,
    /// The short key the name tables give it, such as `ashara`.
    pub short: Option<String>,
    /// The `nco.*` contact record it appears under.
    pub contact: Option<String>,
}

impl Companion {
    /// True when an origin class lists this companion.
    pub fn listed(&self) -> bool {
        self.class_source == ClassSource::Table
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roster {
    pub companions: Vec<Companion>,
    /// How many rows the class table holds, zero when it will not read.
    pub class_rows: usize,
    /// Tables that would not read. An empty list means every table was read.
    pub warnings: Vec<String>,
}

impl Roster {
    /// The companions one origin class owns, in the roster's order.
    pub fn of_class<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a Companion> {
        self.companions
            .iter()
            .filter(move |c| c.listed() && c.classes.iter().any(|x| x == class))
    }

    /// The companions no origin class lists.
    pub fn unlisted(&self) -> impl Iterator<Item = &Companion> {
        self.companions.iter().filter(|c| !c.listed())
    }

    pub fn by_name(&self, display: &str) -> Option<&Companion> {
        self.companions.iter().find(|c| {
            c.display
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(display))
        })
    }
}

/// The class a record's name gives it, if any. This is a fallback: the class
/// table is the authored answer.
pub fn class_of(record: &str) -> String {
    let mut parts = record.split('.');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("npc"), Some("companion"), Some(class)) => class.to_string(),
        _ => String::new(),
    }
}

/// The class an origin class record names, from its own name
/// (`class.pc.sith_warrior` gives `sith_warrior`).
fn class_of_class_record(record: &str) -> String {
    record.rsplit('.').next().unwrap_or(record).to_string()
}

/// Every companion the install holds. A table that will not read is named in
/// the roster's warnings rather than guessed at.
pub fn read(install: &Install, catalog: &PrototypeCatalog, language: &str) -> Roster {
    let mut warnings = Vec::new();

    let info = match catalog.fields_by_name(install, INFO_TABLE) {
        Ok(fields) => fields,
        Err(e) => {
            warnings.push(format!("{INFO_TABLE}: {e}"));
            return Roster {
                companions: Vec::new(),
                class_rows: 0,
                warnings,
            };
        }
    };
    let specs = object_keys(&info, INFO_ROWS);
    let short_names = short_names(&info);

    let (classes, class_rows) = match catalog.fields_by_name(install, CLASS_TABLE) {
        Ok(fields) => class_rows(install, catalog, &fields),
        Err(e) => {
            warnings.push(format!("{CLASS_TABLE}: {e}"));
            (HashMap::new(), 0)
        }
    };

    let contacts = match contact_names(install, catalog) {
        Ok(map) => map,
        Err(e) => {
            warnings.push(format!("{CONTACTS_TABLE}: {e}"));
            HashMap::new()
        }
    };

    let mut name_cache: HashMap<String, Option<HashMap<u64, String>>> = HashMap::new();
    let mut companions: Vec<Companion> = specs
        .into_iter()
        .map(|spec| {
            let record = match catalog.name_by_id(install, spec) {
                Some(name) => name,
                None => format!("{spec:#018x}"),
            };
            let (classes, class_source) = class_for(spec, &classes, &record);
            let display = catalog
                .fields_by_name(install, &record)
                .ok()
                .and_then(|fields| display_name(install, language, &fields, &mut name_cache));
            Companion {
                spec,
                display,
                short: short_names.get(&spec).cloned(),
                contact: contacts.get(&spec).cloned(),
                record,
                classes,
                class_source,
            }
        })
        .collect();
    let first = |c: &Companion| c.classes.first().map(String::as_str).unwrap_or("").to_string();
    companions.sort_by(|a, b| (first(a), a.record.clone(), a.spec).cmp(&(
        first(b),
        b.record.clone(),
        b.spec,
    )));

    Roster {
        companions,
        class_rows,
        warnings,
    }
}

/// The class table's answer, else the record name's.
fn class_for(
    spec: u64,
    from_table: &HashMap<u64, Vec<String>>,
    record: &str,
) -> (Vec<String>, ClassSource) {
    if let Some(classes) = from_table.get(&spec) {
        return (classes.clone(), ClassSource::Table);
    }
    let class = class_of(record);
    if class.is_empty() {
        (Vec::new(), ClassSource::None)
    } else {
        (vec![class], ClassSource::FromName)
    }
}

/// A map field's entries, or nothing when the field is absent or not a map.
fn entries<'a>(fields: &'a Fields, id: u64) -> &'a [(Value, Value)] {
    match fields
        .fields
        .iter()
        .find(|f| f.id == id)
        .map(|f| &f.value)
    {
        Some(Value::Map(map)) => map.as_slice(),
        _ => &[],
    }
}

/// The object ids a map uses as keys.
fn object_keys(fields: &Fields, id: u64) -> Vec<u64> {
    entries(fields, id)
        .iter()
        .filter_map(|(key, _)| match key {
            Value::Ref(spec) => Some(*spec),
            _ => None,
        })
        .collect()
}

/// The short name each companion spec carries, from the two name maps.
fn short_names(fields: &Fields) -> HashMap<u64, String> {
    let mut text: HashMap<i64, String> = HashMap::new();
    for (key, value) in entries(fields, SHORT_NAME_TEXT) {
        if let (Value::Int(id), Value::Str(s)) = (key, value) {
            text.insert(*id, s.clone());
        }
    }
    let mut out = HashMap::new();
    for (key, value) in entries(fields, SPEC_SHORT_NAME) {
        if let (Value::Ref(spec), Value::Int(id)) = (key, value)
            && let Some(s) = text.get(id)
        {
            out.insert(*spec, s.clone());
        }
    }
    out
}

/// Every origin class row's companion list, as spec id to the classes that
/// list it.
fn class_rows(
    install: &Install,
    catalog: &PrototypeCatalog,
    fields: &Fields,
) -> (HashMap<u64, Vec<String>>, usize) {
    let mut out: HashMap<u64, Vec<String>> = HashMap::new();
    let rows = entries(fields, CLASS_ROWS).len();
    for (key, value) in entries(fields, CLASS_ROWS) {
        let (Value::Ref(class_id), Value::Object(row)) = (key, value) else {
            continue;
        };
        let Some(name) = catalog.name_by_id(install, *class_id) else {
            continue;
        };
        let class = class_of_class_record(&name);
        if let Some(Value::List(specs)) = row.iter().find(|f| f.id == CLASS_SPECS).map(|f| &f.value)
        {
            for spec in specs {
                if let Value::Ref(spec) = spec {
                    let classes = out.entry(*spec).or_default();
                    if !classes.contains(&class) {
                        classes.push(class.clone());
                    }
                }
            }
        }
    }
    for classes in out.values_mut() {
        classes.sort();
    }
    (out, rows)
}

/// The `nco.*` record each NPC appears under.
fn contact_names(
    install: &Install,
    catalog: &PrototypeCatalog,
) -> Result<HashMap<u64, String>, String> {
    let fields = catalog.fields_by_name(install, CONTACTS_TABLE)?;
    let mut out = HashMap::new();
    for (key, value) in entries(&fields, NPCS_TO_CONTACTS) {
        if let (Value::Ref(npc), Value::Ref(contact)) = (key, value)
            && let Some(name) = catalog.name_by_id(install, *contact)
        {
            out.insert(*npc, name);
        }
    }
    Ok(out)
}

/// The on-screen name a record points at, from its own string table (cached
/// per table).
///
/// A string reference names its table with the `str.` prefix (`str.npc`), and
/// [`stb::path`] wants the bare name, so the prefix comes off here.
fn display_name(
    install: &Install,
    language: &str,
    fields: &Fields,
    cache: &mut HashMap<String, Option<HashMap<u64, String>>>,
) -> Option<String> {
    let (table, id) = cnv::string_ref(&fields.fields)?;
    let table = table.strip_prefix("str.").unwrap_or(&table).to_string();
    let parsed = cache.entry(table.clone()).or_insert_with_key(|table| {
        let bytes = install.read(&stb::path(language, table))?.ok()?;
        let entries = stb::read(&bytes).ok()?;
        let mut map: HashMap<u64, String> = HashMap::with_capacity(entries.len());
        for e in entries {
            if e.text.is_empty() {
                continue;
            }
            let base = e.id & !0xffff_ffff;
            if e.id & 0xffff_ffff == 0 {
                map.insert(base, e.text.to_string());
            } else {
                map.entry(base).or_insert_with(|| e.text.to_string());
            }
            map.entry(e.id).or_insert_with(|| e.text.to_string());
        }
        Some(map)
    });
    let map = parsed.as_ref()?;
    map.get(&(id & !0xffff_ffff))
        .or_else(|| map.get(&id))
        .cloned()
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
    fn an_origin_class_record_names_its_class() {
        assert_eq!(
            class_of_class_record("class.pc.sith_warrior"),
            "sith_warrior"
        );
        assert_eq!(class_of_class_record("class.pc.trooper"), "trooper");
    }

    #[test]
    fn the_class_table_wins_over_the_record_name() {
        let mut table = HashMap::new();
        table.insert(1u64, vec!["smuggler".to_string()]);
        let (classes, source) = class_for(1, &table, "npc.companion.jedi_knight.t7");
        assert_eq!(classes, ["smuggler"]);
        assert_eq!(source, ClassSource::Table);
    }

    #[test]
    fn a_companion_listed_by_four_classes_keeps_all_four() {
        let mut table = HashMap::new();
        table.insert(
            1u64,
            vec![
                "bounty_hunter".to_string(),
                "imperial_agent".to_string(),
                "sith_sorcerer".to_string(),
                "sith_warrior".to_string(),
            ],
        );
        let (classes, source) = class_for(1, &table, "npc.companion.generic.2vr8");
        assert_eq!(classes.len(), 4);
        assert_eq!(source, ClassSource::Table);
    }

    #[test]
    fn a_companion_no_class_lists_is_marked_unlisted() {
        let table = HashMap::new();
        let (classes, source) = class_for(2, &table, "npc.companion.alliance.zenith");
        assert_eq!(classes, ["alliance"]);
        assert_eq!(source, ClassSource::FromName);

        let (classes, source) = class_for(3, &table, "npc.companion");
        assert!(classes.is_empty());
        assert_eq!(source, ClassSource::None);
    }

    #[test]
    fn the_roster_filters_by_class() {
        let roster = Roster {
            companions: vec![
                Companion {
                    spec: 1,
                    record: "npc.companion.jedi_knight.t7".into(),
                    classes: vec!["jedi_knight".into()],
                    class_source: ClassSource::Table,
                    display: Some("T7-O1".into()),
                    short: Some("t7".into()),
                    contact: Some("nco.companions_original.jedi_knight.t7".into()),
                },
                Companion {
                    spec: 2,
                    record: "npc.companion.jedi_knight.doc".into(),
                    classes: vec!["jedi_knight".into()],
                    class_source: ClassSource::Table,
                    display: Some("Doc".into()),
                    short: Some("doc".into()),
                    contact: None,
                },
                Companion {
                    spec: 3,
                    record: "npc.companion.alliance.zenith".into(),
                    classes: vec!["alliance".into()],
                    class_source: ClassSource::FromName,
                    display: None,
                    short: None,
                    contact: None,
                },
            ],
            class_rows: 1,
            warnings: Vec::new(),
        };
        assert_eq!(roster.of_class("jedi_knight").count(), 2);
        assert_eq!(roster.of_class("trooper").count(), 0);
        assert_eq!(roster.unlisted().count(), 1);
        assert_eq!(roster.of_class("alliance").count(), 0);
        assert_eq!(
            roster.by_name("doc").unwrap().record,
            "npc.companion.jedi_knight.doc"
        );
        assert!(roster.by_name("nobody").is_none());
    }
}
