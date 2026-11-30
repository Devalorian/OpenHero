//! Every `npp.` appearance record an install holds, and the bytes of one.
//!
//! The game keeps objects in buckets (`swtor_main_global_1.tor`,
//! `/resources/systemgenerated/buckets/<n>.bkt`), each holding a thousand
//! mixed records. A bucket's own bytes carry each record's name, so the
//! list of NPCs needs no hash dictionary and no sweep of every archive:
//! the tool asks for the bucket paths by hash, reads the ones that are
//! there, and keeps the offset of every `npp.` record's fields.
//!
//! The offsets are kept rather than the bytes, because the buckets are
//! re-read on demand: one NPC's look is a few hundred bytes out of a
//! bucket that is a few hundred kilobytes, and the tool only ever opens
//! the NPC in front of the player.

use std::collections::HashSet;

use fmt_swtor::appearance::{Colours, Index};
use fmt_swtor::gom::{self, Node};
use tor_vfs::{Install, hash};

/// How many buckets to look for. The 2026 install has 700 and the rest are
/// misses; a patch that adds buckets is read without a change here.
pub const BUCKETS: usize = 1000;

/// One appearance record: its name and where its bytes sit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Npc {
    pub name: String,
    /// The archive holding the bucket, by the hash its table uses.
    bucket: u64,
    raw_at: u32,
    raw_len: u32,
    /// Where the field stream starts, in the record, and where the record's
    /// data starts; their difference is the header's padding and ids.
    stream_at: u16,
    data_at: u16,
    header_ids: u16,
    compressed: bool,
}

impl Npc {
    /// The record's field stream from its first field, without the pad and
    /// the ids its header carries: exactly what a `replacenode` node file
    /// holds.
    pub fn payload(&self, install: &Install) -> Result<Vec<u8>, String> {
        let bytes = install
            .read_hash(self.bucket)
            .ok_or_else(|| "its bucket is not in the install".to_string())?
            .map_err(|e| e.to_string())?;
        let start = self.raw_at as usize;
        let end = start + self.raw_len as usize;
        let raw = bytes
            .get(start..end)
            .ok_or_else(|| "its record runs past its bucket".to_string())?;
        let node = Node {
            id: 0,
            name: "",
            raw,
            compressed: self.compressed,
            layout: Some((self.data_at as usize, self.header_ids as usize)),
        };
        let stream = node
            .stream()
            .map_err(|e| format!("its fields do not open: {e}"))?;
        let skip = self.stream_offset()?;
        stream
            .get(skip..)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "its field stream is shorter than its header".to_string())
    }

    /// How far into the record's stream its first field is.
    pub fn stream_offset(&self) -> Result<usize, String> {
        (self.stream_at as usize)
            .checked_sub(self.data_at as usize)
            .ok_or_else(|| "its stream starts before its data".to_string())
    }

    /// The same number worked out from the layout the decoder uses, which
    /// is how the two can be checked against each other.
    pub fn header_len(&self) -> usize {
        (8 - self.data_at as usize % 8) % 8 + 8 * self.header_ids as usize
    }

    pub fn compressed(&self) -> bool {
        self.compressed
    }
}

/// Every `npp.` record in the install, sorted by name.
pub fn index(install: &Install) -> Vec<Npc> {
    let mut out = vec![];
    for number in 0..BUCKETS {
        out.extend(bucket(install, number));
    }
    finish(out)
}

/// The `npp.` records one bucket holds. One bucket at a time is what lets a
/// window read the install over several frames instead of freezing on it.
pub fn bucket(install: &Install, number: usize) -> Vec<Npc> {
    let path = format!("/resources/systemgenerated/buckets/{number}.bkt");
    let key = hash::file_hash(&path);
    let Some(Ok(bytes)) = install.read_hash(key) else {
        return vec![];
    };
    bucket_npcs(&bytes, key)
}

/// A list gathered bucket by bucket, sorted by name with one record per
/// name.
pub fn finish(mut npcs: Vec<Npc>) -> Vec<Npc> {
    npcs.sort_by(|a, b| a.name.cmp(&b.name));
    let mut seen = HashSet::new();
    npcs.retain(|npc| seen.insert(npc.name.clone()));
    npcs
}

/// The `npp.` records in one bucket's bytes.
fn bucket_npcs(bytes: &[u8], key: u64) -> Vec<Npc> {
    let mut out = vec![];
    if bytes.get(..4) != Some(gom::bucket::MAGIC) {
        return out;
    }
    let Ok(records) = gom::records(bytes, gom::bucket::RECORDS_AT) else {
        return out;
    };
    let base = bytes.as_ptr() as usize;
    for record in records {
        let b = record.bytes;
        let (Ok(data_at), Ok(name_at)) = (u16_at(b, 18), u16_at(b, 20)) else {
            continue;
        };
        let Ok(name) = cstr(b, name_at as usize) else {
            continue;
        };
        if !name.starts_with("npp.") {
            continue;
        }
        let Ok(stream_at) = u16_at(b, 0x2c) else {
            continue;
        };
        let Ok(header_ids) = u16_at(b, 36) else {
            continue;
        };
        let Ok(compressed) = u16_at(b, 16).map(|flags| flags & 1 != 0) else {
            continue;
        };
        // `b` is the whole record; the fields start `data_at` into it.
        let Some(record_at) = (b.as_ptr() as usize).checked_sub(base) else {
            continue;
        };
        let Some(raw_at) = u32::try_from(record_at + data_at as usize).ok() else {
            continue;
        };
        let Some(raw_len) = b
            .len()
            .checked_sub(data_at as usize)
            .and_then(|len| u32::try_from(len).ok())
        else {
            continue;
        };
        out.push(Npc {
            name: name.to_string(),
            bucket: key,
            raw_at,
            raw_len,
            stream_at,
            data_at,
            header_ids,
            compressed,
        });
    }
    out
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, ()> {
    bytes
        .get(at..at + 2)
        .map(|x| u16::from_le_bytes(x.try_into().unwrap()))
        .ok_or(())
}

fn cstr(bytes: &[u8], at: usize) -> Result<&str, ()> {
    let rest = bytes.get(at..).ok_or(())?;
    let end = rest.iter().position(|x| *x == 0).ok_or(())?;
    std::str::from_utf8(&rest[..end]).map_err(|_| ())
}

/// A slot's `art/dynamic` index from the install: model ids to meshes and
/// the materials each variant can take. A slot with no index (a colour
/// slot names no mesh) comes back as `None`.
pub fn slot_index(install: &Install, slot: &str) -> Option<Index> {
    let folder = format!("resources/art/dynamic/{slot}");
    let xml = install.read(&format!("{folder}/index.xml"))?.ok()?;
    Index::read(&folder, &String::from_utf8_lossy(&xml)).ok()
}

/// A colour slot's table, such as `resources/art/dynamic/skincolor`: the
/// colours a record's colour slot can name, with the colour each paints.
/// The table sits beside the mesh indexes and looks the same, but its assets
/// have no model, so the index reader keeps nothing from them.
pub fn colours(install: &Install, slot: &str) -> Option<Colours> {
    let folder = format!("resources/art/dynamic/{slot}");
    let xml = install.read(&format!("{folder}/index.xml"))?.ok()?;
    Colours::read(&folder, &String::from_utf8_lossy(&xml)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_that_is_not_one_holds_no_npcs() {
        assert!(bucket_npcs(b"nope", 0).is_empty());
    }
}
