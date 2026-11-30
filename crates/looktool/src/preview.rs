//! The draft as an OpenHero look, so the viewer can wear it while it is
//! still being edited.
//!
//! The viewer reads `OPENHERO_LOOK=<file>` and lays this record over the
//! appearance `OPENHERO_APPEARANCE` names, drawing the result beside the
//! mannequin. It reads the file again whenever it changes, so pressing
//! Apply in this window redraws the viewer in front of you.
//!
//! A look record names slots and their model, material and attachment
//! indices. The tool's own window draws a garment in the colours the record
//! names, but this file has room only for the slots, so a dye change shows
//! in the game once the mod is imported, not in the viewer.

use std::path::{Path, PathBuf};

/// The file the viewer follows, beside the tool's own settings.
pub fn path() -> Option<PathBuf> {
    Some(crate::settings::path()?.with_file_name("look-preview.txt"))
}

/// Writes `payload`'s look to the file the viewer follows, and answers it.
///
/// Only the slots this tool reads are named, so a slot it does not
/// understand is left as the record's own.
pub fn write(npc: &str, payload: &[u8]) -> Result<PathBuf, String> {
    let path = path().ok_or("there is no settings folder to keep the preview in")?;
    write_to(&path, npc, payload)?;
    Ok(path)
}

/// Writes the look to `path`, making its folder when it is not there yet.
pub fn write_to(path: &Path, npc: &str, payload: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let record = record(npc, payload);
    std::fs::write(path, record.write()).map_err(|e| format!("{}: {e}", path.display()))
}

/// The look record `payload` makes: the NPC's name as the key, and every
/// slot the tool reads.
fn record(npc: &str, payload: &[u8]) -> fmt_swtor::appearance::Record {
    fmt_swtor::appearance::Record {
        key: Some(npc.to_string()),
        body: None,
        slots: crate::record::slots(payload)
            .into_iter()
            .filter(|slot| !slot.extra)
            .map(|slot| fmt_swtor::appearance::Slot {
                slot: crate::record::slot_name(slot.number),
                model: slot.model,
                material: slot.material,
                attachments: slot.attachments,
                hues: slot.hues,
            })
            .collect(),
        removals: vec![],
    }
}
