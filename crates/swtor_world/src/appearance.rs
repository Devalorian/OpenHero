//! NPC faces: an NPC record's `npp.` appearance, its head slot, and the
//! mesh and materials the head's index names in the player's install.
//!
//! The appearance and its head are [`fmt_swtor::appearance`]'s: one record
//! for an NPC, the player character and a restyle override alike. This
//! module only knows how to find an NPC's in the object database and to
//! read the index the install keeps.

use crate::catalog::PrototypeCatalog;
use fmt_swtor::appearance::{self, Appearance, Index, Names};
use fmt_swtor::gom::fields::{Field, Fields, Value};

pub use fmt_swtor::appearance::{Head, head_from};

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
    let record = catalog.spawner_record(install, spawner)?;
    appearance_of(install, catalog, &record)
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
    Err("record names no npp appearance".into())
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
