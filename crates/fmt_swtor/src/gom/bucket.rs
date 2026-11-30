//! Buckets (`PBUK`): many game objects in one file.
//!
//! ```text
//! "PBUK" u16 2 u16 5 u32 12 | "DBLB" u32 2 u32 0 u32 length | "DBLB" u32 2 | records
//! record: u32 length | u32 0 | u64 id | u16 flags | u16 data offset | u16 name offset | ...
//!         | u16 at +36: how many ids the decoded fields' header carries
//!         name (zero-terminated) | the fields to the record's end
//! ```
//!
//! The flag's lowest bit says whether the fields are compressed; most are
//! (zstd in the 64-bit client, zlib before it), and a few are stored as
//! they are. Reading every record as compressed loses those: in the 2026
//! install, 907 of the 15,134 `npp.` records are stored, and every one of
//! them failed with an inflate error before this flag was read.
//!
//! Records are 8-byte aligned counting from where they start (36), not from
//! the file's start. Offsets are from the record's start. In a real bucket of 1,294 records,
//! all 1,093 named ones fit this, and 1,091 of their fields inflate.

use super::{Error, Node, cstr, records, u16_at, u64_at};

pub const MAGIC: &[u8; 4] = b"PBUK";
/// Where the records start: after the bucket header and two `DBLB` headers.
pub const RECORDS_AT: usize = 36;

/// The named objects in a bucket, dotted (`abl.`...) or not (tables such
/// as `cbtStandardDamageInfo`). Records without a name are skipped.
pub fn read(file: &[u8]) -> Result<Vec<Node<'_>>, Error> {
    if file.get(..4) != Some(MAGIC) {
        return Err(Error::BadMagic("PBUK"));
    }
    if file.get(12..16) != Some(b"DBLB") || file.get(28..32) != Some(b"DBLB") {
        return Err(Error::BadMagic("DBLB"));
    }
    let mut out = vec![];
    for r in records(file, RECORDS_AT)? {
        let (data, name) = (u16_at(r.bytes, 18)? as usize, u16_at(r.bytes, 20)? as usize);
        let compressed = u16_at(r.bytes, 16)? & 1 != 0;
        if name == 0 || name >= r.bytes.len() || data > r.bytes.len() || data < name {
            continue;
        }
        let Ok(name) = cstr(r.bytes, name) else {
            continue;
        };
        // Most names are dotted (`abl.`, `npc.`); tables such as
        // `cbtStandardDamageInfo` are not. Skip only empty names.
        if name.is_empty() {
            continue;
        }
        out.push(Node {
            id: u64_at(r.bytes, 8)?,
            name,
            raw: &r.bytes[data..],
            compressed,
            layout: Some((data, u16_at(r.bytes, 36)? as usize)),
        });
    }
    Ok(out)
}
