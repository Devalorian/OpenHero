//! The Collections window's host side: reading the install's collection
//! records once on a worker, handing them to the HUD, opening an item's
//! details and claiming an item into the bag.
//!
//! The window's calls and their layouts are in `flash_hud::collections` and
//! `docs/handlers-collections.md`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use flash_hud::Value;
use flash_hud::collections::{Collections, Look};

use super::inventory_ui::PlayerInventory;

/// Where the worker is.
enum Load {
    Idle,
    Working,
    /// Read, not yet given to the HUD.
    Ready(Box<Collections>),
    Done,
}

static LOAD: Mutex<Load> = Mutex::new(Load::Idle);
/// The collection as read, for the commands that name an item.
static LOADED: Mutex<Option<Arc<Collections>>> = Mutex::new(None);
/// Item ids the window asked to open and to claim, in order.
static OPEN: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static CLAIM: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// A string table's entries by string id (the high 32 bits): the name
/// (variant 0) and the text (variant 1).
fn texts(install: &tor_vfs::Install, table: &str) -> HashMap<u64, (String, String)> {
    use fmt_swtor::stb;
    let mut out: HashMap<u64, (String, String)> = HashMap::new();
    let Some(Ok(bytes)) = install.read(&stb::path("en-us", table)) else {
        return out;
    };
    for e in stb::read(&bytes).unwrap_or_default() {
        let slot = out.entry(e.id >> 32).or_default();
        match e.id & 0xffff_ffff {
            0 => slot.0 = e.text.to_string(),
            1 => slot.1 = e.text.to_string(),
            _ => {}
        }
    }
    out
}

/// Read the collection: categories and items from the two prototypes, the
/// category names from `str.gui.collection`, each piece's look from its
/// `itm.*` record and `str.itm`. `None` when the install lacks the records.
pub(super) fn load(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
) -> Option<Collections> {
    let started = std::time::Instant::now();
    let categories = catalog
        .fields_by_name(install, "colCollectionCategoriesPrototype")
        .ok()?;
    let items = catalog
        .fields_by_name(install, "colCollectionItemsPrototype")
        .ok()?;
    // A category's name is its string id, whole, in the window's own table.
    let names: HashMap<u64, String> = {
        let bytes = install
            .read(&fmt_swtor::stb::path("en-us", "gui.collection"))
            .and_then(Result::ok);
        bytes
            .as_deref()
            .and_then(|b| fmt_swtor::stb::read(b).ok())
            .map(|entries| {
                entries
                    .iter()
                    .map(|e| (e.id, e.text.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut collection = Collections::parse(&categories, &items, &|id| names.get(&id).cloned());
    let wanted = collection.wanted_records();
    let itm_text = texts(install, "itm");
    use fmt_swtor::gom::known::ItemRecord;
    let looks = catalog.read_objects(install, &wanted, |_, fields| {
        let record = ItemRecord::from_fields(fields);
        let (name, description) = record
            .name_encoded
            .as_deref()
            .and_then(fmt_swtor::stb::parse_ref)
            .and_then(|(_, id)| itm_text.get(&(id >> 32)))
            .cloned()
            .unwrap_or_default();
        Look {
            name,
            icon: record.icon.unwrap_or_default(),
            quality: record.base_quality.unwrap_or(1).max(0) as u32,
            description,
        }
    });
    collection.looks = looks;
    eprintln!(
        "collections: {} categories, {} items, {} pieces read in {} ms",
        collection.categories.len(),
        collection.items.len(),
        collection.looks.len(),
        started.elapsed().as_millis()
    );
    Some(collection)
}

/// The commands the Collections window sends the host. `true` when `name`
/// was one of them.
pub(super) fn take_command(name: &str, args: &[Value]) -> bool {
    let id = || match args.first() {
        Some(Value::Number(n)) if *n >= 1.0 => Some(*n as u32),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    let queue = match name {
        // The inspect button: open the details window for the item.
        "cmdGUIRequestOpenCollectionItemDetails" => &OPEN,
        // The claim button: a copy of the item into the bag.
        "cmdReclaimCollectionItems" => &CLAIM,
        // The store is not in the game.
        "cmdOpenCollectionsPurchaseReclaimDialog"
        | "cmdsMTXSRequestWindowAtItem" => return true,
        _ => return false,
    };
    if let (Some(id), Ok(mut q)) = (id(), queue.lock()) {
        q.push(id);
    }
    true
}

/// Once a frame: start the read the first time the install can answer, hand
/// the result to the HUD, and do the window's requests.
pub(super) fn drive(
    thread: &flash_hud::HudThread,
    _inventory: &mut PlayerInventory,
    install: &Arc<tor_vfs::Install>,
    catalog: &Arc<swtor_world::catalog::PrototypeCatalog>,
) {
    let Ok(mut load_state) = LOAD.lock() else {
        return;
    };
    match &*load_state {
        Load::Idle => {
            *load_state = Load::Working;
            let (install, catalog) = (install.clone(), catalog.clone());
            let spawned = std::thread::Builder::new()
                .name("openhero-collections".into())
                .spawn(move || {
                    let read = load(&install, &catalog);
                    if let Ok(mut state) = LOAD.lock() {
                        *state = match read {
                            Some(c) => Load::Ready(Box::new(c)),
                            None => {
                                eprintln!("collections: the install's records were not read");
                                Load::Done
                            }
                        };
                    }
                });
            if spawned.is_err() {
                *load_state = Load::Done;
            }
            return;
        }
        Load::Ready(_) => {
            if let Load::Ready(c) = std::mem::replace(&mut *load_state, Load::Done) {
                let c = *c;
                if let Ok(mut loaded) = LOADED.lock() {
                    *loaded = Some(Arc::new(c.clone()));
                }
                thread.set_collections(c);
            }
        }
        Load::Working | Load::Done => {}
    }
    drop(load_state);
    let Some(collection) = LOADED.lock().ok().and_then(|l| l.clone()) else {
        return;
    };
    let open: Vec<u32> = OPEN.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
    for id in open {
        if let Some(item) = collection.item(id) {
            thread.invoke("openCollectionItemDetails", collection.details(item));
        }
    }
    let claims: Vec<u32> = CLAIM.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
    for id in claims {
        if let Some(item) = collection.item(id) {
            // Claiming waits for the inventory and outfitter work to be merged.
            eprintln!(
                "collections: claim of {} ({} pieces) is not done yet; nothing went to the bag",
                collection.item_name(item),
                item.pieces.len()
            );
        }
    }
}

/// SWTOR's claim: a copy of every piece of the item goes to the bag.
#[allow(dead_code)] // The claim waits for the inventory merge.
fn claim(
    collection: &Collections,
    item: &flash_hud::collections::Item,
    inventory: &mut PlayerInventory,
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
) {
    let pieces = if item.pieces.is_empty() {
        &item.display
    } else {
        &item.pieces
    };
    let mut added = 0;
    for record in pieces {
        let Some(fqn) = catalog.name_by_id(install, *record) else {
            continue;
        };
        match inventory.add_item_to_bag(install, catalog, &fqn) {
            Some(slot) => {
                added += 1;
                eprintln!("collections: claimed {fqn} into bag slot {slot}");
            }
            None => eprintln!("collections: could not claim {fqn} (bag full?)"),
        }
    }
    eprintln!(
        "collections: claimed {} ({added} of {} pieces)",
        collection.item_name(item),
        pieces.len()
    );
}
