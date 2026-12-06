//! Dynamic player classes, advanced classes, and disciplines loaded from
//! `class.*` and `dis.*` GOM objects and the install's string tables.

use std::collections::HashMap;

use fmt_swtor::gom::known::{ClassRecord, DisciplineRecord};
use fmt_swtor::stb;
use tor_vfs::Install;

use crate::catalog::PrototypeCatalog;

/// A playable base story class (such as Jedi Knight or Imperial Agent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseClass {
    pub id: u64,
    pub fqn: String,
    pub key: String,
    pub display_name: String,
    pub prefer_ranged: bool,
}

/// An advanced class (such as Guardian, Sentinel, or Vanguard).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedClass {
    pub id: u64,
    pub fqn: String,
    pub key: String,
    pub display_name: String,
    pub story_class_id: u64,
    pub story_class_key: String,
    pub pool_package_id: Option<u64>,
    pub weapon_lockbox: Option<String>,
    pub is_tank: bool,
    pub is_healer: bool,
    pub is_dps: bool,
}

/// One of the 48 playable disciplines loaded from `dis.*` GOM records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discipline {
    pub id: u64,
    pub fqn: String,
    pub key: String,
    pub display_name: String,
    pub tab_name: String,
    pub ui_icon: Option<String>,
    pub role: Option<i64>,
    pub ability_package_ids: Vec<u64>,
    pub is_ranged: bool,
    pub uses_tech: bool,
}

/// Complete class and discipline roster read dynamically from the install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassRoster {
    pub base_classes: Vec<BaseClass>,
    pub advanced_classes: Vec<AdvancedClass>,
    pub disciplines: Vec<Discipline>,
}

const CLASS_STRING_TABLES: &[&str] = &[
    "class",
    "dis",
    "chr",
    "chr.class",
    "pc.class",
    "sys.class",
    "gui.charactercreation",
    "gui.characterdetails",
    "gui.disciplines",
    "gui.tooltips",
];

fn load_string_tables(install: &Install, lang: &str) -> HashMap<u64, String> {
    let mut map = HashMap::new();
    for t in CLASS_STRING_TABLES {
        let Some(Ok(bytes)) = install.read(&stb::path(lang, t)) else {
            continue;
        };
        let Ok(entries) = stb::read(&bytes) else {
            continue;
        };
        for entry in entries {
            if !entry.text.trim().is_empty() {
                map.entry(entry.id).or_insert_with(|| entry.text.to_string());
                // Also index by base id (low 32 bits cleared) if not already set.
                let base = entry.id & !0xffff_ffff;
                if base != entry.id {
                    map.entry(base).or_insert_with(|| entry.text.to_string());
                }
            }
        }
    }
    map
}

fn lookup_name(tables: &HashMap<u64, String>, id: Option<i64>) -> Option<String> {
    let id = u64::try_from(id?).ok()?;
    tables
        .get(&id)
        .or_else(|| tables.get(&(id & !0xffff_ffff)))
        .cloned()
}

fn fallback_title(key: &str) -> String {
    key.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl ClassRoster {
    /// Reads every playable base class, advanced class, and discipline from
    /// the GOM catalog and resolves their display names in `lang`.
    pub fn load(install: &Install, catalog: &PrototypeCatalog, lang: &str) -> Self {
        let tables = load_string_tables(install, lang);
        let mut class_records: HashMap<u64, (String, ClassRecord)> = HashMap::new();
        let mut story_ids: Vec<u64> = Vec::new();
        let mut adv_ids: Vec<u64> = Vec::new();

        for (id, name, fields) in catalog.records_starting_with(install, "class.") {
            let rec = ClassRecord::from_fields(&fields);
            if let Some(story_id) = rec.default_story_class_id
                && rec.advanced_name_id.is_some()
            {
                adv_ids.push(id);
                if !story_ids.contains(&story_id) {
                    story_ids.push(story_id);
                }
            }
            class_records.insert(id, (name, rec));
        }

        let mut base_classes: Vec<BaseClass> = story_ids
            .iter()
            .filter_map(|id| {
                let (fqn, rec) = class_records.get(id)?;
                let key = fqn.rsplit('.').next().unwrap_or(fqn).to_string();
                let display_name = lookup_name(&tables, rec.name_id)
                    .or_else(|| rec.name.clone().filter(|s| !s.trim().is_empty()))
                    .unwrap_or_else(|| fallback_title(&key));
                Some(BaseClass {
                    id: *id,
                    fqn: fqn.clone(),
                    key,
                    display_name,
                    prefer_ranged: rec.prefer_ranged,
                })
            })
            .collect();
        base_classes.sort_by(|a, b| a.key.cmp(&b.key));

        let story_key_by_id: HashMap<u64, String> = base_classes
            .iter()
            .map(|c| (c.id, c.key.clone()))
            .collect();

        let mut advanced_classes: Vec<AdvancedClass> = adv_ids
            .iter()
            .filter_map(|id| {
                let (fqn, rec) = class_records.get(id)?;
                let story_class_id = rec.default_story_class_id?;
                let key = fqn.rsplit('.').next().unwrap_or(fqn).to_string();
                let display_name = lookup_name(&tables, rec.advanced_name_id)
                    .or_else(|| lookup_name(&tables, rec.name_id))
                    .or_else(|| {
                        rec.public_name
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .map(fallback_title)
                    })
                    .unwrap_or_else(|| fallback_title(&key));
                let story_class_key = story_key_by_id
                    .get(&story_class_id)
                    .cloned()
                    .unwrap_or_default();
                Some(AdvancedClass {
                    id: *id,
                    fqn: fqn.clone(),
                    key,
                    display_name,
                    story_class_id,
                    story_class_key,
                    pool_package_id: rec.pool_package_id,
                    weapon_lockbox: rec.weapon_lockbox.clone(),
                    is_tank: rec.is_tank,
                    is_healer: rec.is_healer,
                    is_dps: rec.is_dps,
                })
            })
            .collect();
        advanced_classes.sort_by(|a, b| a.key.cmp(&b.key));

        let mut disciplines: Vec<Discipline> = catalog
            .records_starting_with(install, "dis.")
            .into_iter()
            .map(|(id, name, fields)| {
                let rec = DisciplineRecord::from_fields(&fields);
                let key = name.rsplit('.').next().unwrap_or(&name).to_string();
                let display_name =
                    lookup_name(&tables, rec.name_id).unwrap_or_else(|| fallback_title(&key));
                let tab_name = lookup_name(&tables, rec.tab_name_id).unwrap_or_default();
                Discipline {
                    id,
                    fqn: name,
                    key,
                    display_name,
                    tab_name,
                    ui_icon: rec.ui_icon,
                    role: rec.role,
                    ability_package_ids: rec.package_ids,
                    is_ranged: rec.is_ranged,
                    uses_tech: rec.uses_tech,
                }
            })
            .collect();
        disciplines.sort_by(|a, b| a.fqn.cmp(&b.fqn));

        Self {
            base_classes,
            advanced_classes,
            disciplines,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_title_formats_snake_case() {
        assert_eq!(fallback_title("jedi_knight"), "Jedi Knight");
        assert_eq!(fallback_title("bounty_hunter"), "Bounty Hunter");
    }

    #[test]
    #[ignore]
    fn loads_real_class_roster_from_install() {
        let root = Install::find().expect("no install");
        let install = Install::open(&root).expect("open install");
        let catalog = PrototypeCatalog::new(&install);
        let roster = ClassRoster::load(&install, &catalog, "en-us");
        assert_eq!(roster.base_classes.len(), 8);
        assert_eq!(roster.advanced_classes.len(), 16);
        assert_eq!(roster.disciplines.len(), 48);
        assert!(
            roster
                .base_classes
                .iter()
                .any(|c| c.key == "jedi_wizard" && c.display_name == "Jedi Consular")
        );
        assert!(
            roster
                .advanced_classes
                .iter()
                .any(|a| a.key == "specialist" && a.display_name == "Vanguard")
        );
    }
}
