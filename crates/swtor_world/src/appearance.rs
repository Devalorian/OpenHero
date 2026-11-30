//! NPC faces: an NPC record's `npp.` appearance, its head slot, and the
//! mesh and materials the head's index names in the player's install.
//!
//! The appearance and its head are [`fmt_swtor::appearance`]'s: one record
//! for an NPC, the player character and a restyle override alike. This
//! module only knows how to find an NPC's in the object database and to
//! read the index the install keeps.

use std::collections::BTreeSet;

use crate::catalog::PrototypeCatalog;
use crate::spawners::{Spawner, SpawnerKind};
use fmt_swtor::appearance::{self, Appearance, Index, Names};
use fmt_swtor::gom::fields::{Field, Fields, Value};

pub use fmt_swtor::appearance::{Head, Outfit, Part, head_from};

/// The largest side a head's texture is decoded at. A conversation camera
/// fills the screen with one head, and only one or two maps are on screen
/// at a time, so a head's map is worth eight times a prop's.
pub const HEAD_MAX_SIDE: u32 = 1024;

/// An NPC's appearance, read from the record a spawner's data names.
pub fn appearance_for_spawner(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    spawner: &crate::spawners::Spawner,
) -> Result<Appearance, String> {
    // The spawner's own record holds no appearance. The NPC record its rows
    // spawn does, so each spawned record is tried in row order.
    let mut first_problem = None;
    for (name, record) in catalog.spawned_records(install, spawner)? {
        match appearance_of(install, catalog, &record) {
            Ok(appearance) => return Ok(appearance),
            Err(problem) => {
                first_problem.get_or_insert(format!("{name}: {problem}"));
            }
        }
    }
    Err(first_problem.unwrap_or_else(|| "spawner spawns no record".to_string()))
}

/// A record's appearance, by name: `npc.…` or `npp.…`.
pub fn appearance_for_record(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    name: &str,
) -> Result<Appearance, String> {
    let record = catalog.fields_by_name(install, name)?;
    if name.starts_with("npp.") {
        let lookup = CatalogLookup { install, catalog };
        return Appearance::read(&record, &lookup);
    }
    appearance_of(install, catalog, &record)
}

/// A record's head, by name: `npc.…` or `npp.…`.
pub fn head_for_record(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    name: &str,
) -> Result<Head, String> {
    head_of(install, &appearance_for_record(install, catalog, name)?)
}

/// The heads an area's creature spawners resolve to, each spawner name
/// tried once, and the ones that do not resolve named with the reason. The
/// viewer's log and `tor coverage` report the same list, so what a run
/// cannot wear is named in both.
pub struct Heads {
    /// Creature spawners placed, including the ones that resolve to no head.
    pub placed: usize,
    /// Each resolved spawner's name and head.
    pub resolved: Vec<(String, Head)>,
    /// Spawners that resolved to nothing, and why.
    pub unresolved: BTreeSet<String>,
}

/// Resolve every creature spawner's head, once per distinct spawner name.
/// A head index the install does not have is the caller's to report: pass
/// `None` and nothing resolves rather than guessing at a mesh.
pub fn creature_heads(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    index: Option<&Index>,
    spawners: &[Spawner],
) -> Heads {
    let creatures: Vec<&Spawner> = spawners
        .iter()
        .filter(|spawner| spawner.kind == SpawnerKind::Creature)
        .collect();
    let mut heads = Heads {
        placed: creatures.len(),
        resolved: vec![],
        unresolved: BTreeSet::new(),
    };
    let Some(index) = index else {
        return heads;
    };
    let mut tried: BTreeSet<&str> = BTreeSet::new();
    for spawner in creatures {
        if !tried.insert(spawner.name.as_str()) {
            continue;
        }
        let head = appearance_for_spawner(install, catalog, spawner)
            .and_then(|appearance| head_from(&appearance, index));
        match head {
            Ok(head) => heads.resolved.push((spawner.name.clone(), head)),
            Err(e) => {
                heads.unresolved.insert(format!("{}: {e}", spawner.name));
            }
        }
    }
    heads
}

/// The first few of `items`, and how many are left out, for a log or report
/// line that names what could not be resolved instead of dropping it.
pub fn listed(items: &BTreeSet<String>) -> String {
    const SHOWN: usize = 5;
    let shown: Vec<&str> = items.iter().take(SHOWN).map(String::as_str).collect();
    let more = items.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} ({more} more)", shown.join(", "))
    }
}

/// The head index the install keeps: model ids to head meshes and their
/// materials. Read once per area rather than once per NPC.
pub fn head_index(install: &tor_vfs::Install) -> Result<Index, String> {
    let folder = "resources/art/dynamic/head";
    let path = format!("{folder}/index.xml");
    let xml = install
        .read(&path)
        .ok_or_else(|| format!("{path} is not in the install"))?
        .map_err(|e| e.to_string())?;
    let xml = String::from_utf8_lossy(&xml);
    Index::read(folder, &xml).map_err(|e| e.to_string())
}

/// The head an appearance's head slot names, read through the head index.
pub fn head_of(install: &tor_vfs::Install, appearance: &Appearance) -> Result<Head, String> {
    appearance::head_from(appearance, &head_index(install)?)
}

/// One slot's index from the install (`resources/art/dynamic/<slot>/
/// index.xml`), when the install has one. A colour slot has none: it shifts
/// a texture rather than naming a mesh.
pub fn slot_index(install: &tor_vfs::Install, slot: &str) -> Option<Index> {
    let path = appearance::index_path(slot);
    let xml = install.read(&path)?.ok()?;
    let folder = format!("resources/art/dynamic/{slot}");
    Index::read(&folder, &String::from_utf8_lossy(&xml)).ok()
}

/// A whole look assembled from every slot's own index, each index read once
/// for the appearance. Slots with no index and models an index cannot name
/// are reported in the outfit, never guessed at.
pub fn outfit_for_appearance(install: &tor_vfs::Install, appearance: &Appearance) -> Outfit {
    let mut indexes = Vec::new();
    let mut seen = BTreeSet::new();
    for slot in &appearance.slots {
        if !seen.insert(slot.slot.as_str()) {
            continue;
        }
        if let Some(index) = slot_index(install, &slot.slot) {
            indexes.push(index);
        }
    }
    appearance::outfit_from(appearance, &indexes)
}

/// A record's whole look, by name: `npc.…` or `npp.…`.
pub fn outfit_for_record(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    name: &str,
) -> Result<Outfit, String> {
    Ok(outfit_for_appearance(
        install,
        &appearance_for_record(install, catalog, name)?,
    ))
}

/// An `npc.` record's appearance: the `npp.` spec it names, read.
fn appearance_of(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    record: &Fields,
) -> Result<Appearance, String> {
    let (name, npp) = npp_record(install, catalog, record)?;
    let lookup = CatalogLookup { install, catalog };
    Appearance::read(&npp, &lookup).map_err(|e| format!("{name}: {e}"))
}

/// The `npp.` record an `npc.` record names, by name or by id.
fn npp_record(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    record: &Fields,
) -> Result<(String, Fields), String> {
    for field in &record.fields {
        match &field.value {
            Value::Str(name) if name.starts_with("npp.") => {
                let fields = catalog.fields_by_name(install, name)?;
                return Ok((name.clone(), fields));
            }
            Value::Ref(id) | Value::Ref2(id) => {
                if let Some(npp) = npp_by_id(install, catalog, *id) {
                    return Ok(npp);
                }
            }
            Value::Int(id) | Value::Enum(id) => {
                let Ok(id) = u64::try_from(*id) else {
                    continue;
                };
                if let Some(npp) = npp_by_id(install, catalog, id) {
                    return Ok(npp);
                }
            }
            _ => {}
        }
    }
    // Most NPC records keep the link one level down instead: a list of
    // appearance entries, each an object holding the body type (`bfn`),
    // a scale and a reference to the `npp.` record. Kira Carsen's record
    // on the Jedi Knight's ship is one. Inside nested values only names
    // and references are followed, never plain numbers, so the search
    // does not look up every integer a record holds.
    let mut nested = Vec::new();
    for field in &record.fields {
        nested_links(&field.value, 0, &mut nested);
    }
    for link in nested {
        match link {
            Value::Str(name) => {
                let fields = catalog.fields_by_name(install, name)?;
                return Ok((name.clone(), fields));
            }
            Value::Ref(id) | Value::Ref2(id) => {
                if let Some(npp) = npp_by_id(install, catalog, *id) {
                    return Ok(npp);
                }
            }
            _ => {}
        }
    }
    Err("record names no npp appearance".into())
}

/// The `npp.` names and every reference found inside a field's lists,
/// objects and maps, in the order they are stored. A top-level value is
/// not itself collected, because [`npp_record`] has already checked it.
/// The search goes at most four levels down.
fn nested_links<'a>(value: &'a Value, depth: usize, out: &mut Vec<&'a Value>) {
    if depth > 4 {
        return;
    }
    let mut visit = |inner: &'a Value| {
        match inner {
            Value::Str(name) if name.starts_with("npp.") => out.push(inner),
            Value::Ref(_) | Value::Ref2(_) => out.push(inner),
            _ => {}
        }
        nested_links(inner, depth + 1, out);
    };
    match value {
        Value::List(items) => items.iter().for_each(&mut visit),
        Value::Object(fields) => fields.iter().for_each(|f| visit(&f.value)),
        Value::Map(entries) => entries.iter().for_each(|(_, v)| visit(v)),
        _ => {}
    }
}

/// The `npp.` record an id names, from the catalog's index by id or, when
/// that misses, from the prototype the install keeps under that id.
fn npp_by_id(
    install: &tor_vfs::Install,
    catalog: &PrototypeCatalog,
    id: u64,
) -> Option<(String, Fields)> {
    if let Some(name) = catalog
        .name_by_id(install, id)
        .filter(|n| n.starts_with("npp."))
    {
        return catalog
            .fields_by_name(install, &name)
            .ok()
            .map(|fields| (name, fields));
    }
    let (name, fields) = catalog.fields_and_name_by_id(install, id).ok()?;
    name.starts_with("npp.").then_some((name, fields))
}

/// The object database as [`Names`]: slot types are references to
/// `appSlot…` objects, and slot entries can be references too.
struct CatalogLookup<'a> {
    install: &'a tor_vfs::Install,
    catalog: &'a PrototypeCatalog,
}

impl Names for CatalogLookup<'_> {
    fn name(&self, id: u64) -> Option<String> {
        self.catalog.name_by_id(self.install, id)
    }

    fn fields(&self, id: u64) -> Option<Vec<Field>> {
        self.catalog
            .fields_and_name_by_id(self.install, id)
            .ok()
            .map(|(_, fields)| fields.fields)
    }
}
