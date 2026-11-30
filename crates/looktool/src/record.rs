//! One `npp.` record's appearance slots, read and rewritten in the bytes the
//! game stores.
//!
//! A record's field stream is decoded by `fmt_swtor::gom` for reading, but a
//! restyle written back as a mod has to be the game's own bytes: the format
//! is lossy in places the decoder does not keep (list indices, the pad bytes
//! a header carries), and a reader that cannot re-emit them cannot write a
//! node. So this module edits the stream directly, in the one place a look
//! lives.
//!
//! **A slot** is an embedded object whose header carries the slot's type.
//! The layout, checked against the appearance mods this machine already
//! ships and against every `npp.` record in the 2026 install:
//!
//! ```text
//! 0b NN | cf40000003 16c181 xx 05 <slot> | 01 02 <model>
//!       | 01 02 <material>?               | 01 07 02 n n (i <attachment>)*n
//!       | <first> 02 <hue> (01 02 <hue>)*
//! ```
//!
//! `NN` is four more than the number of fields the slot holds. A field is
//! its id's difference from the previous one, a type byte and a value; the
//! numbers are variable length (see [`read_number`]). The first hue's
//! leading byte depends on whether an attachment list came first, which is
//! why the writer follows the slot it replaces rather than inventing a
//! layout.
//!
//! The three bytes `cf 40 00 00 03 16 c1 81` are the slot object's field id.
//! It is what makes a slot findable: a record's slots are found by scanning
//! for it, and one whose fields run past model, material, attachments and
//! hues is marked [`Slot::extra`] and never written, so a slot the tool does
//! not understand is left as the game has it rather than half-edited.

/// The slot types in the order of the game's `appSlot` enum, by our names
/// for them. A slot type stored as a number is a position here, counted
/// from one; the same table `fmt_swtor::appearance` uses.
pub const SLOT_NAMES: [&str; 22] = [
    "age",
    "boot",
    "bracer",
    "chest",
    "complexion",
    "creature",
    "eyecolor",
    "face",
    "facehair",
    "facepaint",
    "hair",
    "haircolor",
    "hand",
    "head",
    "leg",
    "skincolor",
    "waist",
    "unknown",
    "garmenthue",
    "colorscheme",
    "mainhand",
    "offhand",
];

/// The eight bytes a slot object's field id is written as.
const SLOT_ID: [u8; 8] = [0xcf, 0x40, 0x00, 0x00, 0x03, 0x16, 0xc1, 0x81];

/// The slot type's name, from its number. An unknown number keeps its
/// number in the name so a report is still specific.
pub fn slot_name(number: u8) -> String {
    SLOT_NAMES
        .get(number as usize - 1)
        .map(|name| (*name).to_string())
        .unwrap_or_else(|| format!("slot{number}"))
}

/// A slot type's number, from its name: `chest` is 4, `leg` is 15. The
/// plural is accepted too, because a report reads better that way.
pub fn slot_number(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_lowercase();
    let find = |wanted: &str| SLOT_NAMES.iter().position(|slot| *slot == wanted);
    find(&name)
        .or_else(|| name.strip_suffix('s').and_then(find))
        .map(|index| index as u8 + 1)
}

/// One slot as the record stores it: what it wears now, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The game's slot type, counted from one (see [`SLOT_NAMES`]).
    pub number: u8,
    /// Where the slot object starts in the payload.
    pub at: usize,
    pub model: u32,
    pub material: Option<u32>,
    pub attachments: Vec<u32>,
    pub hues: Vec<u32>,
    /// The fields the slot's own header counts, less its first four.
    pub fields: usize,
    /// The slot holds fields this tool does not read. It is shown and never
    /// written, so nothing is lost by opening it.
    pub extra: bool,
}

/// What a slot should hold after an edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub model: u32,
    /// The material index, by the id the slot index gives it. `None` keeps
    /// the material the slot has now, or writes none when it has none.
    pub material: Option<u32>,
    /// The attachments, as indexes in the same slot's index. The list
    /// replaces the slot's own: an empty list keeps a list the slot already
    /// had, empty.
    pub attachments: Vec<u32>,
    pub hues: Hues,
}

/// What an edit does with a slot's two garment hues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hues {
    /// The NPC's own colours, as the game gives them.
    Keep,
    /// No colours: the slot takes the piece's own.
    Clear,
    /// A pair, primary then secondary, from the install's `garmenthue`
    /// table.
    Set(u32, u32),
}

/// Every slot a payload holds, in the order they are stored.
pub fn slots(payload: &[u8]) -> Vec<Slot> {
    let mut out = vec![];
    let mut at = 0;
    while at + 16 <= payload.len() {
        if payload[at..at + 8] != SLOT_ID {
            at += 1;
            continue;
        }
        // The count and the field count sit just before the id.
        if at < 2 || payload[at - 2] != 0x0b {
            at += 1;
            continue;
        }
        let start = at - 2;
        let header = &payload[start + 13..start + 16];
        if payload[start + 11] != 0x05 || header != [0x01, 0x02, 0xca] {
            at += 1;
            continue;
        }
        match read_slot(payload, start, payload[start + 12]) {
            Some(slot) => {
                out.push(slot);
                at = start + 16;
            }
            None => at += 1,
        }
    }
    out
}

/// The slot a payload holds of one type, if it has one.
pub fn slot(payload: &[u8], number: u8) -> Option<Slot> {
    slots(payload)
        .into_iter()
        .find(|slot| slot.number == number)
}

/// One slot, read from `start` (where its `0x0b` is). `None` when the bytes
/// do not follow the layout; a slot with fields beyond the four known ones
/// comes back with [`Slot::extra`] set instead.
fn read_slot(payload: &[u8], start: usize, number: u8) -> Option<Slot> {
    let fields = payload.get(start + 1)?.checked_sub(4)? as usize;
    let mut at = start + 15;
    let model = number_at(payload, &mut at).ok()?;
    let material = if payload.get(at..at + 2) == Some(&[0x01u8, 0x02]) {
        at += 2;
        Some(number_at(payload, &mut at).ok()?)
    } else {
        None
    };
    // The next field's id difference is one after a material and two with
    // no material, so the list and the hues are found by the slot's own
    // shape rather than by a fixed offset.
    let gap = if material.is_some() { 0x01u8 } else { 0x02 };
    let mut attachments = vec![];
    let mut had_list = false;
    if payload.get(at..at + 3) == Some(&[gap, 0x07, 0x02]) {
        had_list = true;
        let count = *payload.get(at + 3)? as usize;
        let mut q = at + 5;
        for _ in 0..count {
            q += 1; // the entry's own index
            attachments.push(number_at(payload, &mut q).ok()?);
        }
        at = q;
    }
    let first = if had_list {
        [0x01, 0x02, 0xca]
    } else {
        [gap + 1, 0x02, 0xca]
    };
    let mut hues = vec![];
    if payload.get(at..at + 3) == Some(&first) {
        let mut q = at + 2;
        hues.push(number_at(payload, &mut q).ok()?);
        while payload.get(q..q + 3) == Some(&[0x01u8, 0x02, 0xca]) {
            q += 2;
            hues.push(number_at(payload, &mut q).ok()?);
        }
    }
    let counted = 1 + material.is_some() as usize + had_list as usize + hues.len();
    Some(Slot {
        number,
        at: start,
        model,
        material,
        attachments,
        hues,
        fields,
        extra: counted != fields,
    })
}

/// A payload with one slot replaced. The slot is the one `slot` describes:
/// pass a slot read from this same payload, because its position is used.
///
/// A slot the tool does not fully understand is refused rather than
/// rewritten, and the slot is read back before the payload is returned, so
/// a restyle cannot leave the record wearing something else than it was
/// asked for. The whole record is checked by the install-backed test, where
/// the game's own decoder reads it (`tests/install.rs`).
pub fn set(payload: &[u8], slot: &Slot, edit: &Edit) -> Result<Vec<u8>, String> {
    if slot.extra {
        return Err(format!(
            "the {} slot has {} fields this tool does not know",
            slot_name(slot.number),
            slot.fields
        ));
    }
    let start = slot.at;
    let mut at = start + 15;
    number_at(payload, &mut at)?;
    let had_material = payload.get(at..at + 2) == Some(&[0x01u8, 0x02]);
    if had_material {
        at += 2;
        number_at(payload, &mut at)?;
    }
    let gap = if had_material { 0x01u8 } else { 0x02 };
    let had_list = payload.get(at..at + 3) == Some(&[gap, 0x07, 0x02]);
    if had_list {
        let count = *payload.get(at + 3).ok_or("the slot's list is cut off")? as usize;
        let mut q = at + 5;
        for _ in 0..count {
            q += 1;
            number_at(payload, &mut q)?;
        }
        at = q;
    }
    let first = if had_list {
        [0x01, 0x02, 0xca]
    } else {
        [gap + 1, 0x02, 0xca]
    };
    let mut kept_hues = vec![];
    if payload.get(at..at + 3) == Some(&first) {
        let mut q = at + 2;
        kept_hues.push(number_at(payload, &mut q)?);
        while payload.get(q..q + 3) == Some(&[0x01u8, 0x02, 0xca]) {
            q += 2;
            kept_hues.push(number_at(payload, &mut q)?);
        }
        at = q;
    }
    let material = edit.material.or(slot.material);
    let hues: Vec<u32> = match edit.hues {
        Hues::Keep => kept_hues,
        Hues::Clear => vec![],
        Hues::Set(primary, secondary) => vec![primary, secondary],
    };
    if hues.len() > 2 {
        return Err(format!(
            "the {} slot has {} hues, not two",
            slot_name(slot.number),
            hues.len()
        ));
    }
    let write_list = had_list || !edit.attachments.is_empty();
    if edit.attachments.len() > 0xff {
        return Err("more attachments than a list holds".into());
    }
    let fields = 1 + material.is_some() as usize + write_list as usize + hues.len();
    if fields + 4 > 0xff {
        return Err("the slot would have too many fields".into());
    }
    // Everything before the model field is kept as it is: the slot's count,
    // its type and its first field's index.
    let mut out = Vec::with_capacity(payload.len() + 16);
    out.extend_from_slice(&payload[..start + 13]);
    out.extend_from_slice(&[0x01, 0x02]);
    write_number(&mut out, edit.model as u64)?;
    if let Some(material) = material {
        out.extend_from_slice(&[0x01, 0x02]);
        write_number(&mut out, material as u64)?;
    }
    // A field's id is written as its difference from the one before, so the
    // list's lead is one after a material and two when it follows the model
    // itself.
    let list_delta = if material.is_some() { 0x01 } else { 0x02 };
    if write_list {
        let count = edit.attachments.len() as u8;
        out.extend_from_slice(&[list_delta, 0x07, 0x02, count, count]);
        for (index, attachment) in edit.attachments.iter().enumerate() {
            out.push(index as u8 + 1);
            write_number(&mut out, *attachment as u64)?;
        }
    }
    // The first hue follows whatever came last: the list, the material or
    // the model; the second and later hues follow one another.
    let next = if write_list {
        0x01
    } else if material.is_some() {
        0x02
    } else {
        0x03
    };
    for (index, hue) in hues.iter().enumerate() {
        out.push(if index == 0 { next } else { 0x01 });
        out.push(0x02);
        write_number(&mut out, *hue as u64)?;
    }
    out[start + 1] = 4 + fields as u8;
    out.extend_from_slice(&payload[at..]);
    // The slot has to read back as it was written: a count left at its old
    // value would reach the game as a slot of the wrong shape.
    let read_back = read_slot(&out, start, slot.number)
        .ok_or_else(|| "the edited slot no longer reads".to_string())?;
    if read_back.extra
        || read_back.fields != fields
        || read_back.model != edit.model
        || read_back.material != material
        || read_back.attachments != edit.attachments
        || read_back.hues != hues
    {
        return Err(format!(
            "the {} slot does not read back as it was written",
            slot_name(slot.number)
        ));
    }
    Ok(out)
}

/// A number as the game writes it: one byte below `0xc0`, else the length
/// in the lead byte and the digits after it, big-endian, as short as the
/// value allows.
fn read_number(payload: &[u8], at: &mut usize) -> Result<u64, String> {
    let lead = *payload
        .get(*at)
        .ok_or_else(|| "a number runs off the record".to_string())?;
    *at += 1;
    let (negative, length) = match lead {
        0..=0xbf => return Ok(lead as u64),
        0xc0..=0xc7 => (true, (lead - 0xbf) as usize),
        0xc8..=0xcf => (false, (lead - 0xc7) as usize),
        other => return Err(format!("the lead byte {other:#04x} starts no number")),
    };
    let digits = payload
        .get(*at..*at + length)
        .ok_or_else(|| "a number runs off the record".to_string())?;
    *at += length;
    let value = digits.iter().fold(0u64, |n, byte| n << 8 | *byte as u64);
    Ok(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

fn number_at(payload: &[u8], at: &mut usize) -> Result<u32, String> {
    let value = read_number(payload, at)?;
    u32::try_from(value).map_err(|_| format!("the number {value} is no id"))
}

fn write_number(out: &mut Vec<u8>, value: u64) -> Result<(), String> {
    if value <= 0xbf {
        out.push(value as u8);
        return Ok(());
    }
    let length = (64 - value.leading_zeros() as usize).div_ceil(8);
    if length > 8 {
        return Err(format!("the number {value} does not fit"));
    }
    out.push(0xc7 + length as u8);
    for index in (0..length).rev() {
        out.push((value >> (8 * index)) as u8);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A payload holding one slot, written the way the game writes one.
    fn one_slot(
        number: u8,
        model: u32,
        material: Option<u32>,
        attachments: &[u32],
        hues: &[u32],
    ) -> Vec<u8> {
        let fields = 1 + material.is_some() as u8 + 1 + hues.len() as u8;
        let mut out = vec![0x0b, 4 + fields];
        out.extend_from_slice(&[0xcf, 0x40, 0x00, 0x00, 0x03, 0x16, 0xc1, 0x81]);
        out.extend_from_slice(&[0x26, 0x05, number, 0x01, 0x02, 0xca]);
        out.extend_from_slice(&model.to_be_bytes()[1..]);
        if let Some(material) = material {
            out.extend_from_slice(&[0x01, 0x02, 0xca]);
            out.extend_from_slice(&material.to_be_bytes()[1..]);
        }
        let count = attachments.len() as u8;
        let gap = if material.is_some() { 0x01 } else { 0x02 };
        out.extend_from_slice(&[gap, 0x07, 0x02, count, count]);
        for (index, attachment) in attachments.iter().enumerate() {
            out.push(index as u8 + 1);
            out.push(0xca);
            out.extend_from_slice(&attachment.to_be_bytes()[1..]);
        }
        for hue in hues {
            out.extend_from_slice(&[0x01, 0x02, 0xca]);
            out.extend_from_slice(&hue.to_be_bytes()[1..]);
        }
        out
    }

    #[test]
    fn a_slot_reads_its_model_material_and_attachments() {
        let payload = one_slot(4, 1_030_066, Some(1_031_017), &[1_029_091], &[]);
        let slots = slots(&payload);
        assert_eq!(slots.len(), 1, "{slots:?}");
        let slot = &slots[0];
        assert_eq!(slot.number, 4);
        assert_eq!(slot_name(slot.number), "chest");
        assert_eq!(slot.model, 1_030_066);
        assert_eq!(slot.material, Some(1_031_017));
        assert_eq!(slot.attachments, [1_029_091]);
        assert!(!slot.extra);
    }

    #[test]
    fn a_slot_without_a_material_is_read_too() {
        let payload = one_slot(14, 1_000_970, None, &[], &[]);
        let slot = &slots(&payload)[0];
        assert_eq!(slot.material, None);
        assert!(slot.attachments.is_empty());
        assert_eq!(slot_name(slot.number), "head");
    }

    #[test]
    fn keeping_every_value_writes_the_same_bytes() {
        for (number, model, material, attachments) in [
            (4u8, 1_030_066u32, Some(1_031_017u32), vec![1_029_091u32]),
            (14, 1_000_970, None, vec![]),
            (10, 3_053_962, Some(3_037_484), vec![]),
        ] {
            let payload = one_slot(number, model, material, &attachments, &[]);
            let slot = slots(&payload)[0].clone();
            let edit = Edit {
                model,
                material,
                attachments: attachments.clone(),
                hues: Hues::Keep,
            };
            assert_eq!(set(&payload, &slot, &edit).unwrap(), payload);
        }
    }

    #[test]
    fn a_new_model_and_material_replace_the_old_ones() {
        let payload = one_slot(4, 1_030_066, Some(1_031_017), &[1_029_091], &[]);
        let slot = slots(&payload)[0].clone();
        let edit = Edit {
            model: 3_037_471,
            material: Some(3_037_484),
            attachments: vec![],
            hues: Hues::Keep,
        };
        let out = set(&payload, &slot, &edit).unwrap();
        let after = &slots(&out)[0];
        assert_eq!(after.model, 3_037_471);
        assert_eq!(after.material, Some(3_037_484));
        assert!(
            after.attachments.is_empty(),
            "the old design's accessories stay off"
        );
        assert!(!after.extra);
    }

    #[test]
    fn hues_can_be_set_and_cleared() {
        let payload = one_slot(4, 1_030_066, Some(1_031_017), &[], &[1_000_268]);
        let slot = slots(&payload)[0].clone();
        assert_eq!(slot.hues, [1_000_268]);
        let set_pair = Edit {
            model: slot.model,
            material: slot.material,
            attachments: vec![],
            hues: Hues::Set(1_002_180, 1_000_730),
        };
        let out = set(&payload, &slot, &set_pair).unwrap();
        assert_eq!(slots(&out)[0].hues, [1_002_180, 1_000_730]);
        let cleared = Edit {
            model: slot.model,
            material: slot.material,
            attachments: vec![],
            hues: Hues::Clear,
        };
        let out = set(&payload, &slot, &cleared).unwrap();
        assert!(slots(&out)[0].hues.is_empty());
    }

    #[test]
    fn a_slot_with_unknown_fields_is_shown_and_left_alone() {
        // A count of six fields is one more than model, material, list and
        // hues account for.
        let mut payload = one_slot(4, 1_030_066, Some(1_031_017), &[], &[]);
        payload[1] += 1;
        payload.extend_from_slice(&[0x01, 0x02, 0x01]);
        let slot = slots(&payload)[0].clone();
        assert!(slot.extra);
        let edit = Edit {
            model: 1,
            material: None,
            attachments: vec![],
            hues: Hues::Keep,
        };
        assert!(set(&payload, &slot, &edit).is_err());
    }

    #[test]
    fn numbers_are_written_as_short_as_they_go() {
        let mut low = vec![];
        write_number(&mut low, 0x30).unwrap();
        assert_eq!(low, [0x30]);
        let mut three = vec![];
        write_number(&mut three, 0x30_605e).unwrap();
        assert_eq!(three, [0xca, 0x30, 0x60, 0x5e]);
        let mut at = 0;
        assert_eq!(read_number(&three, &mut at).unwrap(), 0x30_605e);
        assert_eq!(at, 4);
    }

    #[test]
    fn slot_names_round_trip_and_take_the_plural() {
        assert_eq!(slot_number("chest"), Some(4));
        assert_eq!(slot_number("legs"), Some(15));
        assert_eq!(slot_number("haircolor"), Some(12));
        assert_eq!(slot_name(2), "boot");
        assert_eq!(slot_number("nothing"), None);
    }
}
