//! Prototypes (`PROT`): one game object per file.
//!
//! ```text
//! "PROT" u16 2 u16 5 | u64 id | u32 name length (with its zero) | name | fields
//! ```

use super::{Error, Node, u32_at, u64_at};

pub const MAGIC: &[u8; 4] = b"PROT";

/// Bytes between the name and the field stream.
pub const FIELDS_AFTER_NAME: usize = 33;

pub fn read(file: &[u8]) -> Result<Node<'_>, Error> {
    if file.get(..4) != Some(MAGIC) {
        return Err(Error::BadMagic("PROT"));
    }
    let id = u64_at(file, 8)?;
    let len = u32_at(file, 16)? as usize;
    let bytes = file.get(20..20 + len).ok_or(Error::Short { at: 20 })?;
    let name = std::str::from_utf8(bytes)
        .map_err(|_| Error::Name { at: 20 })?
        .trim_end_matches('\0');
    Ok(Node {
        id,
        name,
        raw: file.get(20 + len + FIELDS_AFTER_NAME..).unwrap_or(&[]),
        compressed: false,
        layout: Some((0, 0)),
    })
}
