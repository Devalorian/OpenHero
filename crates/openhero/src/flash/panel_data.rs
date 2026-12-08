//! Live install-backed panel data for Codex, Disciplines, and Minimap / World Map markers.

use std::collections::BTreeMap;

use bevy::prelude::Vec3;
use flash_hud::Value;
use flash_hud::panels::{CodexCategoryEntry, CodexEntry, DisciplineEntry};

/// Maximum number of map markers sent in one `onSetMapNotes` / `onSetMiniMapNotes` batch.
const MAX_MAP_MARKERS: usize = 64;

/// Maximum number of Codex entries per category surfaced to the HUD.
const MAX_CODEX_PER_CATEGORY: usize = 48;

/// Build the Discipline choices list for a base class loadout index (`0..8`).
pub(crate) fn build_discipline_entries(loadout_idx: usize) -> Vec<DisciplineEntry> {
    let Some(list) = input::options::DISCIPLINES.get(loadout_idx) else {
        return Vec::new();
    };
    list.iter()
        .enumerate()
        .map(|(idx, d)| DisciplineEntry {
            id: (idx + 1) as u32,
            name: format!("{} ({})", d.name, d.advanced_name),
            description: format!("{} discipline for {}.", d.name, d.advanced_name),
            icon: format!("dis_{}", d.key),
            role: d.advanced_name.to_string(),
        })
        .collect()
}

/// Format an FQN snake_case segment into a readable title (e.g. `persons_of_note` -> `Persons Of Note`).
fn humanize_segment(raw: &str) -> String {
    raw.split('_')
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_uppercase().to_string();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Normalize an area name into a lowercase token for matching `cdx.*` FQNs.
fn area_token(area_name: &str) -> String {
    area_name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Group real `cdx.*` record names from `SharedCatalog` into Codex categories and entries.
///
/// Entries matching the active area name are surfaced first so the Codex tab
/// immediately displays relevant lore, locations, bestiary, and persons of note
/// for the area the player is exploring.
pub(crate) fn build_codex_from_names(
    cdx_names: &[String],
    active_area_name: &str,
) -> (Vec<CodexCategoryEntry>, Vec<CodexEntry>) {
    let token = area_token(active_area_name);
    let mut grouped: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for fqn in cdx_names {
        let mut parts = fqn.split('.');
        let Some("cdx") = parts.next() else {
            continue;
        };
        let Some(cat) = parts.next() else {
            continue;
        };
        if cat.is_empty() || cat == "test" || cat == "support" {
            continue;
        }
        grouped
            .entry(cat.to_string())
            .or_default()
            .push(fqn.as_str());
    }

    let mut categories = Vec::with_capacity(grouped.len());
    let mut entries = Vec::new();
    let mut next_id = 1u32;

    for (cat_key, mut fqns) in grouped {
        let total = fqns.len() as u32;
        // Prioritize entries matching the active area name.
        fqns.sort_by_key(|fqn| {
            let area_match = !token.is_empty() && fqn.to_ascii_lowercase().contains(&token);
            (!area_match, *fqn)
        });

        let cat_fqn = format!("cdx.{cat_key}");
        let cat_name = humanize_segment(&cat_key);
        let take_count = fqns.len().min(MAX_CODEX_PER_CATEGORY);

        for fqn in fqns.into_iter().take(take_count) {
            let leaf = fqn.rsplit('.').next().unwrap_or(fqn);
            let title = humanize_segment(leaf);
            let region = fqn
                .split('.')
                .nth(2)
                .map(humanize_segment)
                .unwrap_or_default();
            let body = if region.is_empty() || region == title {
                format!("Codex record {fqn}.")
            } else {
                format!("{title} — {region} ({cat_name}).\n\nCatalog record: {fqn}")
            };
            entries.push(CodexEntry {
                id: next_id,
                category_fqn: cat_fqn.clone(),
                title,
                body,
                image: fqn.to_string(),
            });
            next_id = next_id.saturating_add(1);
        }

        categories.push(CodexCategoryEntry {
            fqn: cat_fqn,
            name: cat_name,
            unlocked: take_count as u32,
            total,
        });
    }

    (categories, entries)
}

/// One world-space marker to pack into `onSetMapNotes` / `onSetMiniMapNotes`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MapMarker {
    pub id: u32,
    /// Bevy world position (`x` = map X, `z` = map Y, `y` = depth).
    pub pos: Vec3,
    pub icon_frame: &'static str,
    pub arrow_if_offscreen: bool,
    pub note_type: u32,
}

/// Pack map markers into the flat 12-field argument list expected by
/// `MapDataProvider.parseMapNote` (`onSetMapNotes` and `onSetMiniMapNotes`).
pub(crate) fn build_map_notes_args(markers: &[MapMarker]) -> Vec<Value> {
    let count = markers.len().min(MAX_MAP_MARKERS);
    let mut out = Vec::with_capacity(count * 12);
    for m in markers.iter().take(count) {
        out.push(Value::Number(f64::from(m.id))); // 0: m_noteId
        out.push(Value::Number(f64::from(m.pos.x))); // 1: m_worldPositionX
        out.push(Value::Number(f64::from(m.pos.z))); // 2: m_worldPositionY
        out.push(Value::Number(f64::from(m.pos.y))); // 3: m_worldPositionDepth
        out.push(Value::String(m.icon_frame.to_string())); // 4: m_iconFrameName
        out.push(Value::Bool(m.arrow_if_offscreen)); // 5: m_arrowIfOffScreen
        out.push(Value::Number(f64::from(m.note_type))); // 6: m_note_type
        out.push(Value::Number(0.0)); // 7: deIndex
        out.push(Value::Bool(false)); // 8: m_isGhost
        out.push(Value::Number(0.0)); // 9: m_worldRotation
        out.push(Value::Bool(false)); // 10: m_huntingArea
        out.push(Value::Number(0.0)); // 11: quest_count (0 quest IDs follow)
    }
    out
}

/// Collect live map markers from area `mapnotes.not`, conversation NPCs, and live combat units.
pub(crate) fn collect_live_map_markers(
    area_notes: &[fmt_swtor::mapnotes::MapNote],
    npcs: &[viewer::Npc],
    units: &[sim::Unit],
    player_id: play::EntityId,
) -> Vec<MapMarker> {
    let mut markers = Vec::new();
    let mut next_id = 1000u32;

    // 1. Static area POIs and taxi pads from `mapnotes.not`.
    // Frame names match `MapUtility.getMapNoteFrameName` in `ui_hud.swf` (sprite 21125)
    // with `m_note_type = 0` for unlocked POIs.
    for note in area_notes {
        if markers.len() >= MAX_MAP_MARKERS {
            break;
        }
        let Some([x, y, z]) = note.position else {
            continue;
        };
        let lower = note
            .template_fqn
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let icon_frame = if lower.contains("taxi") || lower.contains("speeder") {
            "Taxi"
        } else if lower.contains("bind") || lower.contains("quicktravel") {
            "BindPoint"
        } else if lower.contains("trainer") {
            "Trainer"
        } else if lower.contains("vendor") || lower.contains("med") {
            "Vendor"
        } else if lower.contains("mail") {
            "Mail"
        } else if lower.contains("bank") || lower.contains("cargo") {
            "Bank"
        } else {
            "DefaultMapLink"
        };
        markers.push(MapMarker {
            id: next_id,
            pos: Vec3::new(x, y, z),
            icon_frame,
            arrow_if_offscreen: note.show_offmap_arrow,
            note_type: 0,
        });
        next_id += 1;
    }

    // 2. Conversation / mission NPCs from the loaded area.
    for npc in npcs {
        if markers.len() >= MAX_MAP_MARKERS {
            break;
        }
        if npc.conversation.is_none() {
            continue;
        }
        markers.push(MapMarker {
            id: next_id,
            pos: crate::to_bevy(npc.position),
            icon_frame: "QuestNpcEnd",
            arrow_if_offscreen: true,
            note_type: 0,
        });
        next_id += 1;
    }

    // 3. Living non-player combatants.
    for u in units {
        if markers.len() >= MAX_MAP_MARKERS {
            break;
        }
        if u.id == player_id || !u.alive() {
            continue;
        }
        markers.push(MapMarker {
            id: 50_000 + u.id.0,
            pos: crate::to_bevy(u.position),
            icon_frame: if u.hostile {
                "QuestArea"
            } else {
                "DefaultMapLink"
            },
            arrow_if_offscreen: false,
            note_type: 0,
        });
    }

    markers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_disciplines_for_jedi_knight() {
        let list = build_discipline_entries(0);
        assert_eq!(list.len(), 6);
        assert_eq!(list[0].id, 1);
        assert!(list[0].name.contains("Defense"));
    }

    #[test]
    fn groups_codex_and_prioritizes_active_area() {
        let names = vec![
            "cdx.locations.coruscant.senate_tower".to_string(),
            "cdx.locations.tython.jedi_temple".to_string(),
            "cdx.bestiary.tython.flesh_raider".to_string(),
            "cdx.test.ignored".to_string(),
        ];
        let (cats, entries) = build_codex_from_names(&names, "Tython");
        assert_eq!(cats.len(), 2);
        assert_eq!(cats[0].fqn, "cdx.bestiary");
        assert_eq!(cats[1].fqn, "cdx.locations");
        // Tython location should sort ahead of Coruscant.
        let loc_entries: Vec<&CodexEntry> = entries
            .iter()
            .filter(|e| e.category_fqn == "cdx.locations")
            .collect();
        assert_eq!(loc_entries.len(), 2);
        assert_eq!(loc_entries[0].title, "Jedi Temple");
    }

    #[test]
    fn packs_map_notes_with_12_fields_per_marker() {
        let markers = vec![MapMarker {
            id: 1001,
            pos: Vec3::new(12.0, 3.0, -45.0),
            icon_frame: "Taxi",
            arrow_if_offscreen: true,
            note_type: 0,
        }];
        let args = build_map_notes_args(&markers);
        assert_eq!(args.len(), 12);
        assert_eq!(args[0], Value::Number(1001.0));
        assert_eq!(args[1], Value::Number(12.0));
        assert_eq!(args[2], Value::Number(-45.0));
        assert_eq!(args[3], Value::Number(3.0));
        assert_eq!(args[4], Value::String("Taxi".into()));
        assert_eq!(args[5], Value::Bool(true));
        assert_eq!(args[11], Value::Number(0.0));
    }
}
