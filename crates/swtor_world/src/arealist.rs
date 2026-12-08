//! Every area a picker can offer, by the folder its files sit in and the
//! name its own data carries.
//!
//! The archives keep their file names hashed, so the area folders cannot be
//! listed by reading the install the way `tor ls` lists a path prefix, and
//! the install ships no hash dictionary. `data/areas.txt` holds the ids
//! instead. Each one is checked here by reading its `area.dat`, so an area
//! this install does not hold is left out of the list rather than shown and
//! then failed on. A hash dictionary, when the run has one, adds the areas a
//! patch brought in without needing a new list.

use std::path::{Path, PathBuf};

use fmt_swtor::area;
use tor_vfs::Install;

/// Where the list lives, from the repository root or a release folder.
pub const LIST: &str = "data/areas.txt";

/// One area: the folder its files sit in, and the name its data gives it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Area {
    pub id: String,
    pub name: String,
}

impl Area {
    /// What a picker shows: the name the game uses and the id, since two
    /// areas can carry the same name (a planet and its story-only copy). An
    /// entry the program adds itself, such as the practice arena, has a word
    /// for an id instead of the game's number, and shows its name alone.
    pub fn label(&self) -> String {
        if self.id.bytes().all(|b| b.is_ascii_digit()) {
            format!("{} ({})", self.name, self.id)
        } else {
            self.name.clone()
        }
    }
}

/// Reads `id<TAB>name` lines; blank lines and a line starting with `#` are
/// skipped. The name is only a fallback: the area's own data names it once
/// the folder is read.
pub fn parse(text: &str) -> Vec<Area> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let (id, name) = line.split_once('\t')?;
            let id = id.trim();
            (!id.is_empty()).then(|| Area {
                id: id.to_string(),
                name: name.trim().to_string(),
            })
        })
        .collect()
}

/// The list the run reads: `OPENHERO_AREAS` when it names one, else the
/// file beside the program or in the current folder.
pub fn path() -> PathBuf {
    match std::env::var("OPENHERO_AREAS") {
        Ok(named) if !named.trim().is_empty() => PathBuf::from(named),
        _ => crate::preset::beside_program(PathBuf::from(LIST)),
    }
}

/// A list file, read and parsed.
pub fn listed(path: &Path) -> Result<Vec<Area>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(parse(&text))
}

/// The list's areas this install holds, each named by its own data, sorted
/// by name. Ids a loaded hash dictionary names are added too.
pub fn catalog(install: &Install, listed: &[Area]) -> Vec<Area> {
    let mut ids: Vec<String> = listed.iter().map(|area| area.id.clone()).collect();
    for (hash, _) in install.iter() {
        if let Some(path) = install.name(*hash)
            && let Some(id) = crate::areas::area_id(path)
        {
            ids.push(id);
        }
    }
    resolve_ids(install, ids)
}

/// Discovers every area referenced by `world.*` GOM objects (`mapDataContainerAreaID`)
/// whose `area.dat` is present in the install, sorted by name.
pub fn discover_from_gom(install: &Install, gom: &crate::catalog::PrototypeCatalog) -> Vec<Area> {
    let ids: Vec<String> = gom
        .records_starting_with(install, "world.")
        .into_iter()
        .filter_map(|(_, _, fields)| fmt_swtor::gom::known::area_id_from_world_fields(&fields))
        .map(|id| id.to_string())
        .collect();
    resolve_ids(install, ids)
}

/// Discovers areas from `world.*` GOM objects and merges any extra ids from
/// `listed` or a loaded hash dictionary, sorted by name.
pub fn catalog_with_gom(
    install: &Install,
    gom: &crate::catalog::PrototypeCatalog,
    listed: &[Area],
) -> Vec<Area> {
    let mut ids: Vec<String> = listed.iter().map(|area| area.id.clone()).collect();
    for (_, _, fields) in gom.records_starting_with(install, "world.") {
        if let Some(id) = fmt_swtor::gom::known::area_id_from_world_fields(&fields) {
            ids.push(id.to_string());
        }
    }
    for (hash, _) in install.iter() {
        if let Some(path) = install.name(*hash)
            && let Some(id) = crate::areas::area_id(path)
        {
            ids.push(id);
        }
    }
    resolve_ids(install, ids)
}

fn resolve_ids(install: &Install, mut ids: Vec<String>) -> Vec<Area> {
    ids.sort();
    ids.dedup();
    let mut out: Vec<Area> = ids.iter().filter_map(|id| read_area(install, id)).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    out
}

/// One area, read to confirm it is here and to take the name its data
/// carries: `None` when the install has no `area.dat` for the id, or the
/// file cannot be read as an area.
pub fn read_area(install: &Install, id: &str) -> Option<Area> {
    let path = format!("/resources/world/areas/{id}/area.dat");
    let bytes = install.read(&path).and_then(Result::ok)?;
    let area = area::read_area(&bytes).ok()?;
    Some(Area {
        id: id.to_string(),
        name: area.name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_an_id_then_a_tab_then_a_name() {
        let areas = parse("# a comment\n\n4611686198204660000\tRepublic Fleet\n");
        assert_eq!(
            areas,
            vec![Area {
                id: "4611686198204660000".into(),
                name: "Republic Fleet".into(),
            }]
        );
        assert_eq!(areas[0].label(), "Republic Fleet (4611686198204660000)");
    }

    #[test]
    #[ignore]
    fn discovers_real_areas_from_gom() {
        let root = Install::find().expect("no install");
        let install = Install::open(&root).expect("open install");
        let gom = crate::catalog::PrototypeCatalog::new(&install);
        let areas = discover_from_gom(&install, &gom);
        eprintln!("discovered {} areas from world.* GOM objects", areas.len());
        assert!(
            areas.len() > 200,
            "expected >200 areas, got {}",
            areas.len()
        );
    }

    #[test]
    fn a_line_without_a_tab_is_left_out() {
        assert!(parse("4611686198204660000 Republic Fleet\n").is_empty());
        assert!(parse("\tname only\n").is_empty());
    }

    #[test]
    fn the_list_is_written_with_tabs() {
        // The shipped file is written this way; a space would lose the id.
        let text = include_str!("../../../data/areas.txt");
        let areas = parse(text);
        assert!(areas.len() > 250, "{} areas", areas.len());
        assert!(areas.iter().all(|a| a.id.len() == 19), "an id is 19 digits");
        assert!(areas.iter().any(|a| a.id == "4611686198204660000"));
    }
}
