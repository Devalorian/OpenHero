//! Binary-faithful Character Sheet and Inventory state and synchronization.
//!
//! All invoke names, argument lists, and container constants in this module
//! match SWTOR's `ui_hud.swf` bytecode:
//! - `as.HSLEnums.Enums` (sprite 21319): `CON_DRAGGER_*` constants.
//! - `as.UI.Window.CharacterSheet.SlotPanel` (sprite 20518): `setupSlotValues`
//!   (`getsPlayerEquipmentSlots` 10-tuples), `onChangedEquipmentSlot`,
//!   `setHideHelmet(canUseHideHelmet, hideHelmet)`, `onPlayerSlotPress`
//!   (drags by `slot.getId()` = `item.id`), and `dropDragger` (drops by
//!   `slot.slotIndex` = 1-based equipment slot `1..=15`).
//! - `as.UI.Window.CharacterSheet.GearPanel` (sprite 20607): `setName`,
//!   `setInfo`, `setPlayerDamageStat`, `setPlayerSurvivabilityStat`,
//!   `setPlayerSupportStat`, and `setPlayerItemRankStat`.
//! - `as.InvokeFunctions` (sprite 21619): `setPlayerName`, `setPlayerLevel`,
//!   and `setPlayerClass` update `as.VariablesPlayer` before dispatching.

use bevy::prelude::*;
use flash_hud::panels::{CharacterSheetInfo, ItemEntry, item_slot_tuple};
use flash_hud::{HudThread, Value};

use super::PLAYER_ID;

/// Number of player equipment slots in `GearPanel` (`1..=15`, `nSlotOffset = 1`).
pub(crate) const EQUIP_SLOT_COUNT: usize = 15;
/// Number of player inventory bag slots (`1..=80`).
pub(crate) const BAG_SLOT_COUNT: usize = 80;

pub(crate) use flash_hud::hsl_enums::{
    CON_DRAGGER_ABILITY_PANEL, CON_DRAGGER_DESTROY, CON_DRAGGER_INVENTORY,
    CON_DRAGGER_PLAYER_EQUIPMENT, CON_DRAGGER_QUICKBAR, EQUIP_SLOT_CHEST as SLOT_CHEST,
    EQUIP_SLOT_FEET as SLOT_FEET, EQUIP_SLOT_HANDS as SLOT_HANDS, EQUIP_SLOT_HEAD as SLOT_HEAD,
    EQUIP_SLOT_LEGS as SLOT_LEGS, EQUIP_SLOT_MAIN_HAND as SLOT_MAIN_HAND,
    EQUIP_SLOT_OFFHAND as SLOT_OFFHAND, EQUIP_SLOT_WAIST as SLOT_WAIST,
};

/// Outcome of right-clicking an item via `cmdUseItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UseItemOutcome {
    None,
    Equipped {
        item_name: String,
        slot: u8,
    },
    Unequipped {
        item_name: String,
        bag_slot: u8,
    },
    ConsumedHeal {
        item_name: String,
        heal_percent: u32,
    },
}

/// Live player inventory, equipped gear, and Character Sheet vanity state.
#[derive(Resource, Debug, Clone)]
pub(crate) struct PlayerInventory {
    pub equipped: [Option<ItemEntry>; EQUIP_SLOT_COUNT],
    pub bag: [Option<ItemEntry>; BAG_SLOT_COUNT],
    /// Tracks which 0-based bag slots were previously populated on the HUD so
    /// we only invoke `onChangedInventorySlot` for occupied or newly-cleared slots.
    last_occupied_bag: [bool; BAG_SLOT_COUNT],
    pub hide_helmet: bool,
    pub unify_colors: bool,
    pub dark_side_corruption: bool,
    seeded_class: Option<String>,
    seeded_with_catalog: bool,
    /// Starter gear icons resolved from the install, kept so a later re-seed
    /// does not read and parse the catalog again.
    pub(crate) gear_icons: Option<GearIcons>,
    /// The `itm.*` record each real item was read from, by item id: what its
    /// look and its saved state are found by.
    pub(crate) item_records: std::collections::HashMap<u32, String>,
    /// The next number [`PlayerInventory::put_in_bag`] gives an item.
    next_item_id: u32,
    /// Set whenever any slot or vanity flag changes so the HUD refreshes.
    pub dirty: bool,
}

/// First number handed to items added at run time (looted, claimed, read
/// from records); the made-up test gear uses 9001-9106.
pub(crate) const FIRST_RUNTIME_ITEM_ID: u32 = 20_000;

/// The equipment slot (`1..=15`, `hsl_enums::EQUIP_SLOT_*`) an item's
/// `itmSlotTypes` entry names: a value of the install's `conSlot` enum,
/// counted from 1 (`conSlotEquipHumanChest` is 7). Inventory, bank, loot
/// and the like name no equipment slot.
pub(crate) fn equip_slot_for_con_slot(con_slot: i64) -> Option<u8> {
    use flash_hud::hsl_enums as e;
    Some(match con_slot {
        3 | 29 | 34 | 38 | 39 => e::EQUIP_SLOT_MAIN_HAND, // main hand, ranged, custom
        4 | 35 | 40 | 50 => e::EQUIP_SLOT_OFFHAND,        // off hand, shield, focus
        5 => e::EQUIP_SLOT_WRISTS,
        6 => e::EQUIP_SLOT_WAIST,
        7 => e::EQUIP_SLOT_CHEST,
        8 => e::EQUIP_SLOT_EAR,
        9 => e::EQUIP_SLOT_HEAD,
        10 => e::EQUIP_SLOT_FEET,
        11 => e::EQUIP_SLOT_HANDS,
        12 => e::EQUIP_SLOT_IMPLANT_1,
        13 => e::EQUIP_SLOT_LEGS,
        49 => e::EQUIP_SLOT_RELIC_1,
        _ => return None,
    })
}

/// An item as the bag holds it, read from its `itm.*` record: its English
/// name, icon, quality, rating and the equipment slot it goes in. `id` is
/// left 0 for [`PlayerInventory::put_in_bag`] to number.
pub(crate) fn item_from_record(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
    fqn: &str,
) -> Option<ItemEntry> {
    use fmt_swtor::gom::known;
    let fields = catalog.fields_by_name(install, fqn).ok()?;
    let record = known::ItemRecord::from_fields(&fields);
    let name = fmt_swtor::cnv::string_ref(&fields.fields)
        .and_then(|r| {
            swtor_world::abilities::english_names(install, &[(play::AbilityId(0), r)])
                .remove(&play::AbilityId(0))
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| fqn.rsplit('.').next().unwrap_or(fqn).to_string());
    let equip_slot = record
        .slot_types
        .iter()
        .find_map(|s| equip_slot_for_con_slot(*s));
    let stack = record.stack_size.unwrap_or(1).max(1) as u32;
    Some(ItemEntry {
        id: 0,
        name,
        icon: record.icon.clone().unwrap_or_default(),
        quality: record.base_quality.unwrap_or(1).max(0) as u32,
        item_rating: record
            .effective_rating
            .or(record.base_level)
            .unwrap_or(1)
            .max(0) as u32,
        armor_rating: 0,
        owner_id: PLAYER_ID as u32,
        equip_slot,
        stack_count: 1,
        is_consumable: equip_slot.is_none() && stack > 1,
    })
}

impl Default for PlayerInventory {
    fn default() -> Self {
        Self {
            equipped: std::array::from_fn(|_| None),
            bag: std::array::from_fn(|_| None),
            last_occupied_bag: [false; BAG_SLOT_COUNT],
            hide_helmet: false,
            unify_colors: false,
            dark_side_corruption: false,
            seeded_class: None,
            seeded_with_catalog: false,
            gear_icons: None,
            item_records: Default::default(),
            next_item_id: FIRST_RUNTIME_ITEM_ID,
            dirty: true,
        }
    }
}

/// Icon names the starter gear uses, resolved from the install's `itm.*`
/// records.
#[derive(Debug, Clone, Default)]
pub(crate) struct GearIcons {
    saber: String,
    offhand: String,
    chest: String,
    legs: String,
    hands: String,
    feet: String,
    waist: String,
    head: String,
}

/// Read the starter gear icons out of the install. Each lookup parses an item
/// record, and the lightsaber fallback walks the weapon names until one has an
/// icon, so the result is kept in `PlayerInventory::gear_icons` and resolved
/// once per run.
pub(crate) fn resolve_gear_icons(
    install: &tor_vfs::Install,
    catalog: &swtor_world::catalog::PrototypeCatalog,
) -> GearIcons {
    let resolve = |fqn: &str| -> Option<String> {
        let fields = catalog.fields_by_name(install, fqn).ok()?;
        fmt_swtor::gom::known::ItemRecord::from_fields(&fields)
            .icon
            .filter(|s| !s.is_empty())
    };
    let find_matching = |prefix: &str, contains: &str| -> Option<String> {
        for fqn in catalog.names_starting_with(prefix) {
            if !contains.is_empty() && !fqn.contains(contains) {
                continue;
            }
            if let Ok(fields) = catalog.fields_by_name(install, &fqn)
                && let Some(icon) = fmt_swtor::gom::known::ItemRecord::from_fields(&fields).icon
                && !icon.is_empty()
            {
                return Some(icon);
            }
        }
        None
    };
    GearIcons {
        saber: resolve(
            "itm.gen.lots.weapon.inq_jco_dps.operation.ilvl_0160.artifact.mainhand_polesaber",
        )
        .or_else(|| find_matching("itm.gen.lots.weapon.", "lightsaber"))
        .unwrap_or_default(),
        offhand: resolve(
            "itm.gen.lots.relics.operation.ilvl_0160.artifact.fixed.relic_dps_power_onuse",
        )
        .unwrap_or_default(),
        chest: resolve(
            "itm.gen.lots.armor.inq_jco_dps.operation.ilvl_0160.artifact.armor_chest",
        )
        .unwrap_or_default(),
        legs: resolve("itm.gen.lots.armor.war_kni_dps.operation.ilvl_0160.artifact.armor_legs")
            .unwrap_or_default(),
        hands: resolve("itm.gen.lots.armor.war_kni_dps.operation.ilvl_0160.artifact.armor_hands")
            .unwrap_or_default(),
        feet: resolve("itm.gen.lots.armor.agnt_smu_dps.operation.ilvl_0160.artifact.armor_feet")
            .unwrap_or_default(),
        waist: resolve("itm.gen.lots.armor.war_kni_dps.operation.ilvl_0160.artifact.armor_waist")
            .unwrap_or_default(),
        head: resolve("itm.gen.lots.armor.bh_tro_dps.operation.ilvl_0160.artifact.armor_head")
            .unwrap_or_default(),
    }
}

impl PlayerInventory {
    /// Seed starter equipped gear and the 6 test items in bag slots `1..=6`
    /// (lightsaber, chestpiece, pants, gloves, boots, and helmet), resolving
    /// real `/resources/gfx/icons/` names from `itm.*` records in the install.
    pub fn ensure_seeded(
        &mut self,
        loadout: &str,
        level: u32,
        install: Option<&tor_vfs::Install>,
        catalog: Option<&swtor_world::catalog::PrototypeCatalog>,
    ) {
        let has_catalog = install.is_some() && catalog.is_some();
        if self.seeded_class.as_deref() == Some(loadout)
            && (self.seeded_with_catalog || !has_catalog)
        {
            return;
        }
        self.seeded_class = Some(loadout.to_string());
        self.seeded_with_catalog = has_catalog;
        self.equipped = std::array::from_fn(|_| None);
        self.bag = std::array::from_fn(|_| None);

        let icons = match (install, catalog) {
            (Some(inst), Some(cat)) => {
                if self.gear_icons.is_none() {
                    self.gear_icons = Some(resolve_gear_icons(inst, cat));
                }
                self.gear_icons.clone().unwrap_or_default()
            }
            _ => self.gear_icons.clone().unwrap_or_default(),
        };

        let base_rating = 8 + level * 4;
        let base_armor = 40 + level * 5;
        let make = |id: u32,
                    name: &str,
                    icon: &str,
                    quality: u32,
                    slot: u8,
                    rating_bonus: u32,
                    armor: u32| ItemEntry {
            id,
            name: name.to_string(),
            icon: icon.to_string(),
            quality,
            item_rating: base_rating + rating_bonus,
            armor_rating: armor,
            owner_id: PLAYER_ID as u32,
            equip_slot: Some(slot),
            stack_count: 1,
            is_consumable: false,
        };

        // Starter equipped gear so the Character Sheet starts populated.
        self.equipped[(SLOT_MAIN_HAND - 1) as usize] = Some(make(
            9001,
            "Training Lightsaber",
            &icons.saber,
            2,
            SLOT_MAIN_HAND,
            0,
            0,
        ));
        self.equipped[(SLOT_OFFHAND - 1) as usize] = Some(make(
            9002,
            "Force Focus",
            &icons.offhand,
            2,
            SLOT_OFFHAND,
            0,
            0,
        ));
        self.equipped[(SLOT_CHEST - 1) as usize] = Some(make(
            9003,
            "Initiate's Tunic",
            &icons.chest,
            1,
            SLOT_CHEST,
            0,
            base_armor,
        ));
        self.equipped[(SLOT_LEGS - 1) as usize] = Some(make(
            9004,
            "Initiate's Greaves",
            &icons.legs,
            1,
            SLOT_LEGS,
            0,
            base_armor,
        ));
        self.equipped[(SLOT_FEET - 1) as usize] = Some(make(
            9005,
            "Initiate's Boots",
            &icons.feet,
            1,
            SLOT_FEET,
            0,
            base_armor,
        ));
        self.equipped[(SLOT_HANDS - 1) as usize] = Some(make(
            9006,
            "Initiate's Gloves",
            &icons.hands,
            1,
            SLOT_HANDS,
            0,
            base_armor,
        ));
        self.equipped[(SLOT_WAIST - 1) as usize] = Some(make(
            9007,
            "Initiate's Belt",
            &icons.waist,
            1,
            SLOT_WAIST,
            0,
            base_armor,
        ));

        // Six test items placed directly into backpack slots 1..=6:
        // lightsaber, chestpiece, pants, gloves, boots, and helmet.
        self.bag[0] = Some(make(
            9101,
            "Guardian's Lightsaber",
            &icons.saber,
            3,
            SLOT_MAIN_HAND,
            12,
            0,
        ));
        self.bag[1] = Some(make(
            9102,
            "Battlelord's Chestpiece",
            &icons.chest,
            3,
            SLOT_CHEST,
            10,
            base_armor + 30,
        ));
        self.bag[2] = Some(make(
            9103,
            "Battlelord's Pants",
            &icons.legs,
            3,
            SLOT_LEGS,
            8,
            base_armor + 24,
        ));
        self.bag[3] = Some(make(
            9104,
            "Battlelord's Gloves",
            &icons.hands,
            3,
            SLOT_HANDS,
            8,
            base_armor + 18,
        ));
        self.bag[4] = Some(make(
            9105,
            "Battlelord's Boots",
            &icons.feet,
            3,
            SLOT_FEET,
            8,
            base_armor + 18,
        ));
        self.bag[5] = Some(make(
            9106,
            "Battlelord's Helmet",
            &icons.head,
            3,
            SLOT_HEAD,
            10,
            base_armor + 26,
        ));
        self.dirty = true;
    }

    /// Adds one item, read from its `itm.*` record (`fqn`), to the first free
    /// bag slot, as SWTOR does when a collection item is claimed or an item
    /// is looted. Returns the 1-based bag slot it went to; `None` when the
    /// record cannot be read or the bag is full. Stable entry point for other
    /// systems (collections, loot).
    #[allow(dead_code)] // Called by the collections and loot systems.
    pub fn add_item_to_bag(
        &mut self,
        install: &tor_vfs::Install,
        catalog: &swtor_world::catalog::PrototypeCatalog,
        fqn: &str,
    ) -> Option<u32> {
        let item = item_from_record(install, catalog, fqn)?;
        self.put_in_bag(item, Some(fqn))
    }

    /// Puts an already-built item in the first free bag slot, numbering it
    /// when its `id` is 0 or already taken; `record` is the `itm.*` record it
    /// came from, when there is one. Returns the 1-based bag slot.
    pub fn put_in_bag(&mut self, mut item: ItemEntry, record: Option<&str>) -> Option<u32> {
        let free = self.bag.iter().position(Option::is_none)?;
        let taken = |id: u32, inv: &Self| {
            inv.bag
                .iter()
                .chain(inv.equipped.iter())
                .flatten()
                .any(|it| it.id == id)
        };
        if item.id == 0 || taken(item.id, self) {
            while taken(self.next_item_id, self) {
                self.next_item_id += 1;
            }
            item.id = self.next_item_id;
            self.next_item_id += 1;
        }
        if let Some(fqn) = record {
            self.item_records.insert(item.id, fqn.to_string());
        }
        self.bag[free] = Some(item);
        self.dirty = true;
        Some(free as u32 + 1)
    }

    /// Move or swap two 1-based inventory bag slots (`1..=80`).
    pub fn move_bag_to_bag(&mut self, src_slot: u32, dst_slot: u32) -> bool {
        let Some(src) = src_slot.checked_sub(1).map(|i| i as usize) else {
            return false;
        };
        let Some(dst) = dst_slot.checked_sub(1).map(|i| i as usize) else {
            return false;
        };
        if src >= BAG_SLOT_COUNT || dst >= BAG_SLOT_COUNT || src == dst {
            return false;
        }
        if self.bag[src].is_none() && self.bag[dst].is_none() {
            return false;
        }
        self.bag.swap(src, dst);
        self.dirty = true;
        true
    }

    /// Equip an item from a 1-based bag slot into a 1-based equipment slot (`1..=15`).
    pub fn equip_from_bag(&mut self, bag_slot: u32, equip_slot: u32) -> bool {
        let Some(bag_idx) = bag_slot.checked_sub(1).map(|i| i as usize) else {
            return false;
        };
        let Some(eq_idx) = equip_slot.checked_sub(1).map(|i| i as usize) else {
            return false;
        };
        if bag_idx >= BAG_SLOT_COUNT || eq_idx >= EQUIP_SLOT_COUNT {
            return false;
        }
        let Some(item) = &self.bag[bag_idx] else {
            return false;
        };
        if item.equip_slot != Some(equip_slot as u8) {
            return false;
        }
        std::mem::swap(&mut self.bag[bag_idx], &mut self.equipped[eq_idx]);
        self.dirty = true;
        true
    }

    /// Unequip an item from Character Sheet to a 1-based bag slot.
    ///
    /// `SlotPanel.onPlayerSlotPress` and `onPlayerSlotDragOut` start drags
    /// with `slot.getId()` (the equipped item's `id`), so this matches by
    /// `item.id` first and falls back to 1-based equipment slot index `1..=15`.
    pub fn unequip_to_bag(&mut self, src_item_or_slot: u32, bag_slot: u32) -> bool {
        let Some(bag_idx) = bag_slot.checked_sub(1).map(|i| i as usize) else {
            return false;
        };
        if bag_idx >= BAG_SLOT_COUNT {
            return false;
        }
        let eq_idx = self
            .equipped
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|it| it.id == src_item_or_slot))
            .or_else(|| {
                let idx = src_item_or_slot.checked_sub(1)? as usize;
                (idx < EQUIP_SLOT_COUNT && self.equipped[idx].is_some()).then_some(idx)
            });
        let Some(eq_idx) = eq_idx else {
            return false;
        };
        let equip_slot_num = (eq_idx + 1) as u8;
        if let Some(bag_item) = &self.bag[bag_idx]
            && bag_item.equip_slot != Some(equip_slot_num)
        {
            return false;
        }
        std::mem::swap(&mut self.equipped[eq_idx], &mut self.bag[bag_idx]);
        self.dirty = true;
        true
    }

    /// Delete the item in a 1-based bag slot.
    pub fn destroy_bag_slot(&mut self, bag_slot: u32) -> bool {
        let Some(bag_idx) = bag_slot.checked_sub(1).map(|i| i as usize) else {
            return false;
        };
        if bag_idx >= BAG_SLOT_COUNT || self.bag[bag_idx].is_none() {
            return false;
        }
        self.bag[bag_idx] = None;
        self.dirty = true;
        true
    }

    /// Right-click / use an item by its `ItemEntry::id`.
    pub fn use_item_by_id(&mut self, item_id: u32) -> UseItemOutcome {
        if let Some(bag_idx) = self
            .bag
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|it| it.id == item_id))
        {
            let item = self.bag[bag_idx].as_ref().unwrap();
            if item.is_consumable {
                let name = item.name.clone();
                let slot_mut = self.bag[bag_idx].as_mut().unwrap();
                if slot_mut.stack_count > 1 {
                    slot_mut.stack_count -= 1;
                } else {
                    self.bag[bag_idx] = None;
                }
                self.dirty = true;
                return UseItemOutcome::ConsumedHeal {
                    item_name: name,
                    heal_percent: 35,
                };
            }
            if let Some(eq_slot) = item.equip_slot {
                let eq_idx = (eq_slot as usize).saturating_sub(1);
                if eq_idx < EQUIP_SLOT_COUNT {
                    let name = item.name.clone();
                    std::mem::swap(&mut self.bag[bag_idx], &mut self.equipped[eq_idx]);
                    self.dirty = true;
                    return UseItemOutcome::Equipped {
                        item_name: name,
                        slot: eq_slot,
                    };
                }
            }
            return UseItemOutcome::None;
        }

        if let Some(eq_idx) = self
            .equipped
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|it| it.id == item_id))
            && let Some(free_bag) = self.bag.iter().position(Option::is_none)
        {
            let name = self.equipped[eq_idx].as_ref().unwrap().name.clone();
            self.bag[free_bag] = self.equipped[eq_idx].take();
            self.dirty = true;
            return UseItemOutcome::Unequipped {
                item_name: name,
                bag_slot: (free_bag + 1) as u8,
            };
        }

        UseItemOutcome::None
    }

    /// Average item rating across currently equipped slots.
    pub fn average_item_rating(&self) -> u32 {
        let mut sum = 0u32;
        let mut count = 0u32;
        for item in self.equipped.iter().flatten() {
            sum += item.item_rating;
            count += 1;
        }
        sum.checked_div(count).unwrap_or(0)
    }

    /// Sum of armor rating across all currently equipped items.
    pub fn total_armor_rating(&self) -> u32 {
        self.equipped
            .iter()
            .flatten()
            .map(|it| it.armor_rating)
            .sum()
    }

    /// Snapshot of currently equipped `(1-based slot_num, ItemEntry)` pairs for
    /// `getsPlayerEquipmentSlots`.
    pub fn equipped_snapshot(&self) -> Vec<(u8, ItemEntry)> {
        self.equipped
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| slot.as_ref().map(|it| ((idx + 1) as u8, it.clone())))
            .collect()
    }

    /// Look up an equipped item by its `ItemEntry::id` (what `SlotPanel.onPlayerSlotPress`
    /// passes to `cmdDragIconBegin`) or by 1-based equipment slot index `1..=15`.
    pub fn find_equipped(&self, item_id_or_slot: u32) -> Option<&ItemEntry> {
        self.equipped
            .iter()
            .flatten()
            .find(|it| it.id == item_id_or_slot)
            .or_else(|| {
                let idx = item_id_or_slot.checked_sub(1)? as usize;
                self.equipped.get(idx)?.as_ref()
            })
    }

    /// Look up a backpack item by 1-based bag slot index `1..=80` (or by `ItemEntry::id`).
    pub fn find_bag(&self, slot_or_item_id: u32) -> Option<&ItemEntry> {
        if let Some(idx) = slot_or_item_id.checked_sub(1).map(|i| i as usize)
            && let Some(Some(it)) = self.bag.get(idx)
        {
            return Some(it);
        }
        self.bag
            .iter()
            .flatten()
            .find(|it| it.id == slot_or_item_id)
    }

    /// Build the 9-element argument list for `Dragger.setDragger` (sprite 20646):
    /// `[ICON_TYPE_ITEM, itemID, name, icon, qty, quality, 0, 0, 0]`.
    pub fn dragger_args_for_item(item: &ItemEntry) -> Vec<Value> {
        let mut tuple = item_slot_tuple(0, item).to_vec();
        tuple.remove(0); // `setDragger` takes `[iconType, ...updateArgs]` with no leading slotNum.
        tuple
    }

    /// Sync Character Sheet header (`as.VariablesPlayer`), stat blocks,
    /// `getsPlayerEquipmentSlots` backing store, live equipment/inventory
    /// slots, and vanity flags to `HudThread`.
    pub fn sync_character_sheet(
        &mut self,
        thread: &HudThread,
        player_name: &str,
        combat_style: &str,
        level: u32,
        char_sheet: &CharacterSheetInfo,
    ) {
        // 1. Update `as.VariablesPlayer` via `as.InvokeFunctions` (sprite 21619)
        //    so `GearPanel.setName`, `GearPanel.setInfo`, and `CharacterSheetHeader`
        //    read live player name, level, and class.
        thread.invoke_function(
            "setPlayerName",
            vec![Value::String(player_name.to_string())],
        );
        thread.invoke_function(
            "setPlayerLevel",
            vec![
                Value::Number(f64::from(level)),
                Value::Bool(false),
                Value::Bool(false),
                Value::Number(0.0),
                Value::Number(0.0),
                Value::Number(0.0),
                Value::Number(0.0),
                Value::Number(f64::from(level)),
            ],
        );
        thread.invoke_function(
            "setPlayerClass",
            vec![
                Value::String(combat_style.to_string()),
                Value::Number(1.0),
                Value::Number(0.0),
            ],
        );

        // 2. Push the 4 GearPanel summary stat blocks (sprite 20607).
        thread.invoke(
            "onChangedPlayerDamageStat",
            vec![
                Value::String("DAMAGE".into()),
                Value::String(char_sheet.damage_stat.clone()),
            ],
        );
        thread.invoke(
            "onChangedPlayerSurvivabilityStat",
            vec![
                Value::String("SURVIVABILITY".into()),
                Value::String(char_sheet.survivability_stat.clone()),
            ],
        );
        thread.invoke(
            "onChangedPlayerSupportStat",
            vec![
                Value::String("SUPPORT".into()),
                Value::String(char_sheet.support_stat.clone()),
            ],
        );
        thread.invoke(
            "onChangedPlayerItemRankStat",
            vec![
                Value::String("ITEM RATING".into()),
                Value::String(char_sheet.item_rating_stat.clone()),
            ],
        );

        // 3. Push live equipped gear snapshot for `getsPlayerEquipmentSlots`
        //    plus per-slot change events for open `GearPanel` and `Inventory`.
        self.push_slots_and_vanity(thread);
    }

    /// Push equipped gear, occupied/changed inventory slots, and vanity flags to `HudThread`.
    pub fn push_slots_and_vanity(&mut self, thread: &HudThread) {
        thread.set_equipped_slots(self.equipped_snapshot());

        for (idx, maybe_item) in self.equipped.iter().enumerate() {
            let slot_num = (idx + 1) as u8;
            if let Some(item) = maybe_item {
                thread.set_item(item.clone());
                thread.invoke(
                    "onChangedPlayerEquipmentSlot",
                    item_slot_tuple(slot_num, item).to_vec(),
                );
            } else {
                thread.invoke(
                    "onChangedPlayerEquipmentSlot",
                    vec![Value::Number(f64::from(slot_num)), Value::Null],
                );
            }
        }
        for (idx, maybe_item) in self.bag.iter().enumerate() {
            let slot_num = (idx + 1) as u8;
            if let Some(item) = maybe_item {
                thread.set_item(item.clone());
                thread.invoke(
                    "onChangedInventorySlot",
                    item_slot_tuple(slot_num, item).to_vec(),
                );
                self.last_occupied_bag[idx] = true;
            } else if self.last_occupied_bag[idx] {
                thread.invoke(
                    "onChangedInventorySlot",
                    vec![Value::Number(f64::from(slot_num)), Value::Null],
                );
                self.last_occupied_bag[idx] = false;
            }
        }

        // `SlotPanel.setHideHelmet(canUseHideHelmet, hideHelmet)` takes 2 booleans.
        thread.invoke("setVanityHideHelmetPaidPermission", vec![Value::Bool(true)]);
        thread.invoke(
            "setPlayerHideHelmet",
            vec![Value::Bool(true), Value::Bool(self.hide_helmet)],
        );
        thread.invoke(
            "setPlayerDarkSideCorruptionVisibility",
            vec![Value::Bool(self.dark_side_corruption)],
        );
        let mut color_flags = Vec::with_capacity(EQUIP_SLOT_COUNT);
        for _ in 0..EQUIP_SLOT_COUNT {
            color_flags.push(Value::Bool(self.unify_colors));
        }
        thread.invoke("setPlayerColorMatchFlags", color_flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_in_bag_fills_the_first_free_slot_and_numbers_items() {
        let mut inv = PlayerInventory::default();
        inv.ensure_seeded("Jedi Knight", 1, None, None);
        let item = ItemEntry {
            name: "Flesh Raider Key".into(),
            ..Default::default()
        };
        assert_eq!(inv.put_in_bag(item.clone(), Some("itm.test.key")), Some(7));
        let first = inv.bag[6].as_ref().unwrap().id;
        assert!(first >= FIRST_RUNTIME_ITEM_ID);
        assert_eq!(inv.item_records[&first], "itm.test.key");
        // A second copy gets its own number; a taken number is replaced.
        let taken = ItemEntry { id: 9101, ..item };
        assert_eq!(inv.put_in_bag(taken, None), Some(8));
        assert_ne!(inv.bag[7].as_ref().unwrap().id, 9101);
        assert_ne!(inv.bag[7].as_ref().unwrap().id, first);
        // A full bag takes nothing.
        for slot in inv.bag.iter_mut() {
            slot.get_or_insert_with(ItemEntry::default);
        }
        assert_eq!(inv.put_in_bag(ItemEntry::default(), None), None);
    }

    #[test]
    fn con_slots_map_to_sheet_slots() {
        assert_eq!(equip_slot_for_con_slot(7), Some(SLOT_CHEST));
        assert_eq!(equip_slot_for_con_slot(3), Some(SLOT_MAIN_HAND));
        assert_eq!(equip_slot_for_con_slot(9), Some(SLOT_HEAD));
        assert_eq!(equip_slot_for_con_slot(1), None); // inventory
        assert_eq!(equip_slot_for_con_slot(67), None); // any
    }

    #[test]
    fn seeds_six_requested_test_items_and_supports_binary_drag_flows() {
        let mut inv = PlayerInventory::default();
        inv.ensure_seeded("Jedi Consular", 5, None, None);

        // Verify the 6 requested test items are in bag slots 1..=6.
        let bag_names: Vec<&str> = (0..6)
            .map(|i| inv.bag[i].as_ref().unwrap().name.as_str())
            .collect();
        assert_eq!(
            bag_names,
            vec![
                "Guardian's Lightsaber",
                "Battlelord's Chestpiece",
                "Battlelord's Pants",
                "Battlelord's Gloves",
                "Battlelord's Boots",
                "Battlelord's Helmet",
            ]
        );

        // Equip Helmet from bag slot 6 into Head slot 14.
        assert!(!inv.equip_from_bag(6, 13)); // wrong slot rejected
        assert!(inv.equip_from_bag(6, 14));
        assert_eq!(inv.equipped[13].as_ref().unwrap().id, 9106);
        assert!(inv.bag[5].is_none());

        // `SlotPanel.onPlayerSlotDragOut` sends `item.id` (9106), NOT slot 14.
        assert!(inv.unequip_to_bag(9106, 10));
        assert!(inv.equipped[13].is_none());
        assert_eq!(inv.bag[9].as_ref().unwrap().id, 9106);

        // Right-click lightsaber (9101) swaps with equipped Training Lightsaber (9001).
        let before = inv.average_item_rating();
        assert_eq!(
            inv.use_item_by_id(9101),
            UseItemOutcome::Equipped {
                item_name: "Guardian's Lightsaber".to_string(),
                slot: SLOT_MAIN_HAND,
            }
        );
        assert_eq!(inv.equipped[6].as_ref().unwrap().id, 9101);
        assert_eq!(inv.bag[0].as_ref().unwrap().id, 9001);
        assert!(inv.average_item_rating() >= before);

        // `equipped_snapshot` returns all occupied 1-based slots for `getsPlayerEquipmentSlots`.
        let snap = inv.equipped_snapshot();
        assert_eq!(snap.len(), 7);
        assert!(snap.iter().any(|(s, it)| *s == 7 && it.id == 9101));
    }
}
