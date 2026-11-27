//! The schema, `client.gom`: what is decoded so far are its enums.

use super::{Error, Record, records, u16_at};

pub const MAGIC: &[u8; 4] = b"DBLB";

/// Record types, by the u16 at +16 of each record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Enum,
    Field,
    Class,
    Other(u16),
}

pub fn kind(r: &Record) -> Kind {
    match u16_at(r.bytes, 16) {
        Ok(146 | 150) => Kind::Enum,
        Ok(154 | 158) => Kind::Field,
        Ok(162 | 166) => Kind::Class,
        Ok(n) => Kind::Other(n),
        Err(_) => Kind::Other(0),
    }
}

/// Every record of a schema file.
pub fn read(file: &[u8]) -> Result<Vec<Record<'_>>, Error> {
    if file.get(..4) != Some(MAGIC) {
        return Err(Error::BadMagic("DBLB"));
    }
    records(file, 8)
}

/// An enum's value names, in order. Layout: u16 count at +24, u16 offset
/// of a table of u16 name offsets at +26, the names zero-terminated.
pub fn enum_values<'a>(r: &Record<'a>) -> Result<Vec<&'a str>, Error> {
    let count = u16_at(r.bytes, 24)? as usize;
    let table = u16_at(r.bytes, 26)? as usize;
    (0..count)
        .map(|i| super::cstr(r.bytes, u16_at(r.bytes, table + i * 2)? as usize))
        .collect()
}

/// A field definition's type byte: the type its values are stored as
/// (`fields`). At +32 in the 32-bit client's schema.
pub fn field_type(r: &Record) -> Option<u8> {
    (kind(r) == Kind::Field)
        .then(|| r.bytes.get(32).copied())
        .flatten()
}
