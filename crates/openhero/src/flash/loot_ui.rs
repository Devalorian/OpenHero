//! SWTOR's loot window and the inventory's MISSION ITEMS tab.
//!
//! The loot window is `ui_hud`'s `as.UI.Window.LootWindow.LootWindow`
//! (window id `LootWindow`, loads `bwaui_loot_window`, opens at the mouse).
//! The game fills it with `setLootName(name)` and one
//! `onChangedLootSlot(slot, type, ...)` per item (the slot counted from 0,
//! then an icon id's type and its values, as an inventory slot's), then
//! `showLootWindow(show, masterLooter)`: `true` wakes it, `false` puts it to
//! sleep; a master looter's window hides TAKE ALL. Clicking an item sends
//! `cmdUseItem(id, shift, alt)`, TAKE ALL `cmdLootTakeAll()`, and the window
//! closing (its X, Escape, or our `showLootWindow(false)`) `cmdCloseLootWindow()`.
//!
//! The MISSION ITEMS tab is `MissionInventoryPanel`, whose data
//! (`MissionInventoryData`, an `InventoryData`) takes `onChangedInventoryQuestSlot`
//! as the bag takes `onChangedInventorySlot`: the slot counted from 1 and an
//! item's values, or the slot and no type to empty it. It shows the items the
//! player's held missions hold ([`swtor_world::quests::Missions::held_items`])
//! whose slot list names the quest container; an item leaves when its
//! mission takes it back or ends.

use std::collections::HashMap;

use bevy::prelude::*;
use flash_hud::Value;
use flash_hud::panels::{ItemEntry, item_slot_tuple};
use play::EntityId;
use swtor_world::quests::Drop;

use super::Overlay;
use crate::loot::{CorpseLoot, ItemInfo, item_info};

/// How far from a corpse the window stays open: the interact reach and a
/// little more (estimate of the client's rule).
const KEEP_OPEN_M: f32 = play::interact::DEFAULT_INTERACT_REACH_M + 1.0;
/// The HUD's panels finish loading a little after its first frame.
const SETTLE_SECS: f32 = 3.0;
/// After the inventory opens, its tabs are sent their slots again this long
/// later, once its panels exist to take them.
const TAB_RESEND_SECS: f32 = 0.4;

/// A loot window slot's item id: kept apart from the bag's ids.
fn loot_item_id(corpse: EntityId, slot: usize) -> u32 {
    0x7000_0000 | (corpse.0 & 0xf_ffff) << 4 | (slot as u32 & 0xf)
}

/// A mission item's id in the MISSION ITEMS tab.
fn mission_item_id(item: u64) -> u32 {
    0x6000_0000 | (item as u32 & 0x0fff_ffff)
}

/// One item's slot values (`item_slot_tuple`'s layout).
fn slot_args(slot: u8, id: u32, info: &ItemInfo, count: u32) -> Vec<Value> {
    item_slot_tuple(
        slot,
        &ItemEntry {
            id,
            name: info.name.clone(),
            icon: info.icon.clone(),
            quality: info.quality,
            stack_count: count,
            owner_id: super::PLAYER_ID as u32,
            ..Default::default()
        },
    )
    .to_vec()
}

/// What the loot window shows.
#[derive(Default)]
pub(super) struct Window {
    corpse: Option<EntityId>,
    /// Each slot's item (by slot), emptied as it is taken.
    slots: Vec<Option<Drop>>,
}

/// Opens, fills and answers the loot window, and keeps the MISSION ITEMS tab
/// up to date.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync(
    overlay: Option<ResMut<Overlay>>,
    mut game: ResMut<crate::Game>,
    mut index: ResMut<crate::QuestIndex>,
    mut loot: ResMut<CorpseLoot>,
    time: Res<Time>,
    install: Option<Res<viewer::SharedInstall>>,
    catalog: Option<Res<viewer::SharedCatalog>>,
    mut items: Local<HashMap<u64, ItemInfo>>,
    mut window: Local<Window>,
    mut tab: Local<Option<Vec<(u64, i64)>>>,
    mut shown_for: Local<f32>,
    mut resend_at: Local<Option<f32>>,
    mut inventory_was_open: Local<bool>,
) {
    let Some(mut o) = overlay else { return };
    let (Some(install), Some(catalog)) = (install, catalog) else {
        return;
    };
    let mut info = |item: u64| {
        items
            .entry(item)
            .or_insert_with(|| item_info(&install.0, &catalog.0, item))
            .clone()
    };
    let commands = std::mem::take(&mut o.loot_commands);
    let request = game.loot_request.take();
    let Some(missions) = index.loaded() else {
        return;
    };
    let g = &mut *game;

    // The window's buttons and clicks.
    for (name, id) in commands {
        let Some(corpse) = window.corpse else {
            continue;
        };
        let wanted: Vec<usize> = match (name.as_str(), id) {
            ("take", Some(id)) => (0..window.slots.len())
                .filter(|&s| loot_item_id(corpse, s) == id)
                .collect(),
            ("cmdLootTakeAll", _) => (0..window.slots.len()).collect(),
            ("cmdCloseLootWindow", _) => {
                *window = Window::default();
                o.loot_window_items.clear();
                continue;
            }
            _ => continue,
        };
        for slot in wanted {
            let Some(drop) = window.slots[slot].take() else {
                continue;
            };
            let item = info(drop.item);
            if crate::loot::take(g, missions, &mut loot, corpse, drop, &item.name) {
                o.thread.invoke(
                    "onChangedLootSlot",
                    vec![Value::Number(slot as f64), Value::Null],
                );
            }
        }
        if window.slots.iter().all(Option::is_none) {
            o.thread.invoke(
                "showLootWindow",
                vec![Value::Bool(false), Value::Bool(false)],
            );
            *window = Window::default();
            o.loot_window_items.clear();
        }
    }

    // A right-click on a corpse in reach opens it.
    if let Some(corpse) = request {
        let held = loot.corpses.get(&corpse).cloned().unwrap_or_default();
        if !held.is_empty() {
            let name = g
                .foe_names
                .get(&corpse)
                .cloned()
                .unwrap_or_else(|| format!("#{}", corpse.0));
            let before = window.slots.len();
            o.thread
                .invoke("setLootName", vec![Value::String(name.clone())]);
            o.loot_window_items.clear();
            for (slot, drop) in held.iter().enumerate() {
                let id = loot_item_id(corpse, slot);
                let mut args = slot_args(slot as u8, id, &info(drop.item), 1);
                args[0] = Value::Number(slot as f64);
                o.thread.invoke("onChangedLootSlot", args);
                o.loot_window_items.push(id);
            }
            for slot in held.len()..before {
                o.thread.invoke(
                    "onChangedLootSlot",
                    vec![Value::Number(slot as f64), Value::Null],
                );
            }
            o.thread.invoke(
                "showLootWindow",
                vec![Value::Bool(true), Value::Bool(false)],
            );
            info!("loot window: {name}, {} item(s)", held.len());
            *window = Window {
                corpse: Some(corpse),
                slots: held.into_iter().map(Some).collect(),
            };
        }
    }

    // Walking away closes it.
    if let Some(corpse) = window.corpse {
        let far = match (g.world.unit(corpse), g.world.unit(crate::PLAYER)) {
            (Some(c), Some(p)) => {
                crate::to_bevy(c.position).distance(crate::to_bevy(p.position)) > KEEP_OPEN_M
            }
            _ => true,
        };
        if far {
            o.thread.invoke(
                "showLootWindow",
                vec![Value::Bool(false), Value::Bool(false)],
            );
            *window = Window::default();
            o.loot_window_items.clear();
        }
    }

    // The MISSION ITEMS tab.
    if !o.shown {
        return;
    }
    *shown_for += time.delta_secs();
    if *shown_for < SETTLE_SECS {
        return;
    }
    if o.inventory_open && !*inventory_was_open {
        *resend_at = Some(*shown_for + TAB_RESEND_SECS);
    }
    *inventory_was_open = o.inventory_open;
    let held: Vec<(u64, i64)> = missions
        .held_items(&g.world.quests)
        .into_iter()
        .filter(|h| info(h.item).mission)
        .map(|h| (h.item, h.count))
        .collect();
    let resend = resend_at.is_some_and(|at| *shown_for >= at);
    if tab.as_ref() == Some(&held) && !resend {
        return;
    }
    if resend {
        *resend_at = None;
    }
    let before = tab.as_ref().map_or(0, Vec::len);
    for (i, (item, count)) in held.iter().enumerate() {
        let slot = (i + 1) as u8;
        o.thread.invoke(
            "onChangedInventoryQuestSlot",
            slot_args(slot, mission_item_id(*item), &info(*item), *count as u32),
        );
    }
    for slot in held.len()..before {
        o.thread.invoke(
            "onChangedInventoryQuestSlot",
            vec![Value::Number((slot + 1) as f64), Value::Null],
        );
    }
    if tab.as_ref() != Some(&held) {
        info!("mission items: {} held", held.len());
    }
    *tab = Some(held);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_and_mission_item_ids_stay_out_of_the_bag_s() {
        // The bag's items are 9001.. and 9101..; the window's and the tab's
        // have their own high bits.
        let id = loot_item_id(EntityId(42), 3);
        assert_eq!(id >> 28, 0x7);
        assert_ne!(loot_item_id(EntityId(42), 2), id);
        assert_ne!(loot_item_id(EntityId(43), 3), id);
        assert_eq!(mission_item_id(0xe000_6576_ff76_6533) >> 28, 0x6);
    }

    #[test]
    fn a_slot_is_an_inventory_slot_s_ten_values() {
        let info = ItemInfo {
            name: "Flesh Raider Lieutenant's Key".into(),
            icon: "bonekey".into(),
            quality: 3,
            mission: true,
        };
        let args = slot_args(1, 0x6000_0001, &info, 1);
        assert_eq!(args.len(), 10);
        assert_eq!(args[0], Value::Number(1.0));
        assert_eq!(args[1], Value::Number(flash_hud::panels::ICON_TYPE_ITEM));
        assert_eq!(
            args[3],
            Value::String("Flesh Raider Lieutenant's Key".into())
        );
        assert_eq!(args[4], Value::String("bonekey".into()));
    }
}
