//! Real game-state snapshots for SWTOR's Mission Tracker / Mission Log,
//! World Map / Minimap, Character Sheet, and Inventory panels.

use crate::Value;

/// One active quest shown in `MissionTracker` and `LogWindow`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MissionEntry {
    pub id: u32,
    pub title: String,
    pub category: String,
    pub level: u32,
    pub is_tracked: bool,
    pub is_repeatable: bool,
    pub is_class_quest: bool,
    pub journal_entry: String,
    /// `(task_label, is_complete)`.
    pub tasks: Vec<(String, bool)>,
}

impl MissionEntry {
    /// Build the exact array `MissionsDataProvider.parseJournalDetails` expects
    /// as the return value of `getsQuestJournalDetails(missionId, ownerId)`.
    pub fn journal_details_value(&self) -> Value {
        let mut out = Vec::with_capacity(23 + self.tasks.len() * 2);
        out.push(Value::String(self.title.clone())); // 0: label
        out.push(Value::Bool(self.is_tracked)); // 1: isTracked
        out.push(Value::Bool(true)); // 2: isTrackable
        out.push(Value::Bool(false)); // 3: isPlayButtonVisible
        out.push(Value::Bool(self.is_repeatable)); // 4: isRepeatable
        out.push(Value::Number(0.0)); // 5: repeatsRemaining
        out.push(Value::Number(0.0)); // 6: gmMappedId
        out.push(Value::Number(0.0)); // 7: resetTime
        out.push(Value::Number(0.0)); // 8: timeSpan
        out.push(Value::Bool(false)); // 9: isEpisode
        out.push(Value::Bool(true)); // 10: showTaskOutline
        out.push(Value::Bool(false)); // 11: isShareable
        out.push(Value::Bool(false)); // 12: isAbleToBeReset
        out.push(Value::Bool(false)); // 13: canDifficultyScale
        out.push(Value::Bool(false)); // 14: isCCDelivered
        out.push(Value::Number(f64::from(self.level))); // 15: level
        out.push(Value::Number(0.0)); // 16: difficulty
        out.push(Value::String(String::new())); // 17: questImg
        out.push(Value::Number(0.0)); // 18: groupMembersOnQuestBitfield
        out.push(Value::String(self.journal_entry.clone())); // 19: journalEntry
        out.push(Value::String(self.category.clone())); // 20: categoryName
        out.push(Value::Number(self.tasks.len() as f64)); // 21: taskCount
        for (label, complete) in &self.tasks {
            out.push(Value::String(label.clone()));
            out.push(Value::Bool(*complete));
        }
        out.push(Value::Undefined); // rewards
        Value::List(out)
    }
}

/// Build the invoke argument list for `onAddQuests` (`MissionsDataProvider.onAddQuests`).
pub fn build_add_quests_args(owner_id: f64, missions: &[MissionEntry]) -> Vec<Value> {
    let mut args = Vec::with_capacity(1 + missions.len() * 8);
    args.push(Value::Number(owner_id));
    for m in missions {
        args.push(Value::Number(f64::from(m.id))); // missionId
        args.push(Value::String(m.category.clone())); // categoryName
        args.push(Value::String(m.title.clone())); // label
        args.push(Value::Number(0.0)); // parentId
        args.push(Value::Number(f64::from(m.level))); // level
        args.push(Value::Bool(true)); // isTrackable
        args.push(Value::Bool(m.is_tracked)); // isTracked
        args.push(Value::Number(if m.is_class_quest { 1.0 } else { 0.0 })); // type
    }
    args
}

/// Current area metadata for `HudWorldMap` (`getsDebugCurrentMapInfo` and `getsRequestMapBounds`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapInfo {
    pub area_name: String,
    pub area_id: String,
    pub map_name: String,
    /// Real world-space area bounds `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    pub bounds: Option<[f64; 6]>,
}

/// Real player summary tooltips and stats for `CharacterSheet` and `CharacterPortrait`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterSheetInfo {
    pub level_tooltip: String,
    pub damage_tooltip: String,
    pub survivability_tooltip: String,
    pub support_tooltip: String,
    pub item_rating_tooltip: String,
    pub damage_stat: String,
    pub survivability_stat: String,
    pub support_stat: String,
    pub item_rating_stat: String,
    pub hide_helmet: bool,
    pub unify_colors: bool,
    pub dark_side_corruption: bool,
}

/// One item in inventory or equipment, answered via `as.GetsItem`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemEntry {
    pub id: u32,
    pub name: String,
    pub icon: String,
    pub quality: u32,
    pub item_rating: u32,
    pub armor_rating: u32,
    pub owner_id: u32,
    /// Target 1-based equipment slot (`1..=15`) when this item can be equipped.
    pub equip_slot: Option<u8>,
    pub stack_count: u32,
    pub is_consumable: bool,
}

/// `IconButtonId` type constant for items (`ICONBUTTONID_TYPE_ITEM`).
pub const ICON_TYPE_ITEM: f64 = 6.0;

/// Build the 10-element argument list for `onChangedPlayerEquipmentSlot`,
/// `onChangedInventorySlot`, and `getsPlayerEquipmentSlots` entries, matching
/// `SlotPanel.setupSlotValues` and `IconButtonIdItem.update`.
pub fn item_slot_tuple(slot_num: u8, item: &ItemEntry) -> [Value; 10] {
    [
        Value::Number(f64::from(slot_num)),
        Value::Number(ICON_TYPE_ITEM),
        Value::Number(f64::from(item.id)),
        Value::String(item.name.clone()),
        Value::String(item.icon.clone()),
        Value::Number(f64::from(item.stack_count.max(1))),
        Value::Number(f64::from(item.quality)),
        Value::Number(0.0),
        Value::Number(0.0),
        Value::Number(0.0),
    ]
}

/// One Codex category row for `getsCodexCategories` (stride 4).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CodexCategoryEntry {
    pub fqn: String,
    pub name: String,
    pub unlocked: u32,
    pub total: u32,
}

/// One Codex entry for `getsCodexCategoryCodices` and `getsCodexDetails`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CodexEntry {
    pub id: u32,
    pub category_fqn: String,
    pub title: String,
    pub body: String,
    pub image: String,
}

/// One Discipline choice for `getsDisciplineChoices`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DisciplineEntry {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub role: String,
}

/// One Currency row for `Inventory.Currency.updateCurrency` (`getsGuiCurrency`,
/// sprite 21365): 9-element `IconButtonIdItem` payload + 4 numeric fields = 13 elements.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CurrencyEntry {
    pub id: u32,
    pub name: String,
    pub icon: String,
    pub amount: u32,
    pub quality: u32,
    pub max_allowed: u32,
    pub max_weekly: u32,
    pub current_weekly: u32,
    pub order: u32,
}

impl CurrencyEntry {
    /// Pack into the exact 13-element flat layout expected by `Inventory.Currency.updateCurrency`.
    pub fn push_values(&self, out: &mut Vec<Value>) {
        out.push(Value::Number(ICON_TYPE_ITEM));
        out.push(Value::Number(f64::from(self.id)));
        out.push(Value::String(self.name.clone()));
        out.push(Value::String(self.icon.clone()));
        out.push(Value::Number(f64::from(self.amount)));
        out.push(Value::Number(f64::from(self.quality)));
        out.push(Value::Number(0.0)); // containerID
        out.push(Value::Number(0.0)); // timerID
        out.push(Value::Number(0.0)); // rangeEnum
        out.push(Value::Number(f64::from(self.max_allowed)));
        out.push(Value::Number(f64::from(self.max_weekly)));
        out.push(Value::Number(f64::from(self.current_weekly)));
        out.push(Value::Number(f64::from(self.order)));
    }
}

/// One Ability Window tab and its ordered ability IDs for `getsAbilityTabNames`
/// and `getsAbilityListByTab` (`AbilitiesList`, sprite 20769).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AbilityTabEntry {
    pub id: u32,
    pub label: String,
    pub ability_ids: Vec<u32>,
}
