//! The GOM, SWTOR's game-object database: abilities, effects, NPCs, items,
//! spawns, conversations, and the schema that types them. Worked out from
//! the 32-bit client's archives; what is known so far:
//!
//! - **`DBLB` record blocks** hold everything. A block is `DBLB` and a u32
//!   version (2), then records, each starting at an 8-byte boundary:
//!   `u32 length | u32 | u64 id | ...`; a zero length ends the block.
//! - **The schema** is `/resources/systemgenerated/client.gom`: a `DBLB`
//!   block straight after its header (12,670 records in the 32-bit client).
//!   Records are told apart by the u16 at +16: 146 and 150 are enums (a
//!   name list), 154 and 158 field definitions, 162 and 166 classes (lists
//!   of field ids). Field and class names are not in it; they are known by
//!   their 64-bit ids. See `schema`.
//! - **Buckets** (`PBUK`, in `swtor_main_global_1.tor`) hold ~1,100
//!   objects each, mixed kinds. See `bucket`.
//! - **Prototypes** (`PROT`, same archive) hold one object each, mostly
//!   conversations. See `prototype`.
//! - **An object** has an id, a name (`abl.<...>`, `npc.<...>`) and its
//!   field values, zlib-compressed in buckets. The values are a tagged
//!   stream of field ids, types and values: not yet decoded (`Node::raw`).

pub mod bucket;
pub mod prototype;
pub mod schema;

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadMagic(&'static str),
    Short { at: usize },
    Name { at: usize },
    Inflate(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Result<u16, Error> {
    b.get(at..at + 2)
        .map(|x| u16::from_le_bytes(x.try_into().unwrap()))
        .ok_or(Error::Short { at })
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Result<u32, Error> {
    b.get(at..at + 4)
        .map(|x| u32::from_le_bytes(x.try_into().unwrap()))
        .ok_or(Error::Short { at })
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> Result<u64, Error> {
    b.get(at..at + 8)
        .map(|x| u64::from_le_bytes(x.try_into().unwrap()))
        .ok_or(Error::Short { at })
}

pub(crate) fn cstr(b: &[u8], at: usize) -> Result<&str, Error> {
    let rest = b.get(at..).ok_or(Error::Short { at })?;
    let end = rest
        .iter()
        .position(|x| *x == 0)
        .ok_or(Error::Name { at })?;
    std::str::from_utf8(&rest[..end]).map_err(|_| Error::Name { at })
}

/// One record of a `DBLB` block, as a slice of the block (nothing copied).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record<'a> {
    pub id: u64,
    /// The whole record, from its length field.
    pub bytes: &'a [u8],
}

/// The records of a `DBLB` block whose first record starts at `start`.
/// Records are 8-byte aligned relative to `start`. `Record::id` reads the
/// u64 at +4, where the schema keeps it; buckets keep theirs at +8.
pub fn records(file: &[u8], start: usize) -> Result<Vec<Record<'_>>, Error> {
    let mut at = start;
    let mut out = vec![];
    while at + 16 <= file.len() {
        let len = u32_at(file, at)? as usize;
        if len == 0 {
            break;
        }
        let bytes = file.get(at..at + len).ok_or(Error::Short { at })?;
        out.push(Record {
            id: u64_at(file, at + 4)?,
            bytes,
        });
        at += len.div_ceil(8) * 8; // relative to start: `len` is from `at`
    }
    Ok(out)
}

/// A game object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node<'a> {
    pub id: u64,
    /// Dotted, kind first: `abl.`, `npc.`, `itm.`, `spn.`, `cnv.`...
    pub name: &'a str,
    /// The field values as stored (zlib in buckets).
    pub raw: &'a [u8],
    pub compressed: bool,
}

impl Node<'_> {
    /// The kind, from the name's first part (`abl`, `npc`, ...).
    pub fn kind(&self) -> &str {
        self.name.split('.').next().unwrap_or("")
    }

    /// The field values, decompressed. Their encoding is not yet decoded.
    pub fn fields(&self) -> Result<Vec<u8>, Error> {
        if !self.compressed {
            return Ok(self.raw.to_vec());
        }
        miniz_oxide::inflate::decompress_to_vec_zlib(self.raw)
            .map_err(|e| Error::Inflate(format!("{e:?}")))
    }
}

#[cfg(test)]
mod tests;
