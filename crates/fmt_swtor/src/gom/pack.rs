//! The game objects' own index: `PINF` names every object, `PBCK` names
//! the bucket files.
//!
//! Reading the objects used to mean probing the first four bytes of all
//! 812,754 archive entries to find the buckets and prototype files. These
//! two files say where everything is, and both sit in
//! `swtor_main_global_1.tor` beside the data.
//!
//! ```text
//! PINF: "PINF" u16 1 u16 5 u32 (not known) | 726,494 records | one byte
//! record: u8 0xcf | u64 id, big endian | u8 kind
//!
//! PBCK: "PBCK" u16 1 u16 5 u16 ? u8 ? | 997 names | one byte
//! name: u8 length | the characters
//! ```
//!
//! Each record's kind says how the object is stored. Kind 1 is a
//! standalone prototype file, at
//! `/resources/systemgenerated/prototypes/<id in decimal>.node`. Kinds 2
//! and 3 are records inside a bucket file, at
//! `/resources/systemgenerated/buckets/<name>`, where the name is the one
//! `PBCK` lists.
//!
//! Checked against the 2026 install: 726,494 records with 726,494 distinct
//! ids, every id above 0xe000000000000000. The kinds split 10,752 of kind
//! 1, 56,810 of kind 2 and 658,932 of kind 3, and the objects the entries
//! hold are the same 726,494 (725,564 of them decode). All 997 bucket
//! names are `0.bkt` through `996.bkt`, and every one of those paths is in
//! the install. Two prototype paths were checked against entries the
//! archive tables hold under the hash of those paths.
//!
//! Not known: the four bytes after the version in each header, the
//! single byte at each file's end, and why kinds 2 and 3 differ.

use super::Error;

pub const PINF_MAGIC: &[u8; 4] = b"PINF";
pub const PBCK_MAGIC: &[u8; 4] = b"PBCK";
pub const SDEF_MAGIC: &[u8; 4] = b"SDEF";

/// `PINF`'s records start after this many bytes.
const PINF_RECORDS_AT: usize = 12;
/// One record: a marker byte, the id, and the storage kind.
const RECORD_SIZE: usize = 10;
/// The byte that starts every record.
const RECORD_MARKER: u8 = 0xcf;

/// `PBCK` and `SDEF` headers are 11 bytes.
const PBCK_NAMES_AT: usize = 11;
const SDEF_RECORDS_AT: usize = 11;
const SDEF_RECORD_SIZE: usize = 16;

/// The kind of a standalone prototype file.
pub const PROTOTYPE: u8 = 1;

/// One object the index names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Object {
    pub id: u64,
    /// 1 for a prototype file, 2 or 3 for a bucket record.
    pub kind: u8,
}

impl Object {
    /// Whether the object is a file of its own.
    pub fn is_prototype(&self) -> bool {
        self.kind == PROTOTYPE
    }
}

/// Every object the index names, in id order.
pub fn objects(file: &[u8]) -> Result<Vec<Object>, Error> {
    if file.get(..4) != Some(PINF_MAGIC) {
        return Err(Error::BadMagic("PINF"));
    }
    let cap = file.len().saturating_sub(PINF_RECORDS_AT) / RECORD_SIZE;
    let mut out = Vec::with_capacity(cap);
    let mut at = PINF_RECORDS_AT;
    // A record must fit inside the file whole.
    while at + RECORD_SIZE < file.len() {
        let r = &file[at..at + RECORD_SIZE];
        if r[0] != RECORD_MARKER {
            return Err(Error::Short { at });
        }
        let mut id = [0u8; 8];
        id.copy_from_slice(&r[1..9]);
        out.push(Object {
            id: u64::from_be_bytes(id),
            kind: r[9],
        });
        at += RECORD_SIZE;
    }
    Ok(out)
}

/// The bucket names, `0.bkt` through the last.
pub fn buckets(file: &[u8]) -> Result<Vec<String>, Error> {
    if file.get(..4) != Some(PBCK_MAGIC) {
        return Err(Error::BadMagic("PBCK"));
    }
    let mut out = Vec::new();
    let mut at = PBCK_NAMES_AT;
    while at < file.len() {
        let len = file[at] as usize;
        at += 1;
        if len == 0 || at + len > file.len() {
            // The single byte after the last name is the end.
            break;
        }
        let name = std::str::from_utf8(&file[at..at + len]).map_err(|_| Error::Name { at })?;
        out.push(name.to_string());
        at += len;
    }
    Ok(out)
}

/// Where a bucket's file sits.
pub fn bucket_path(name: &str) -> String {
    format!("/resources/systemgenerated/buckets/{name}")
}

/// Where a prototype's own file sits. The name is the id in decimal.
pub fn prototype_path(id: u64) -> String {
    format!("/resources/systemgenerated/prototypes/{id}.node")
}

/// One script definition record from `SDEF`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptDef {
    pub script_id: u64,
    pub hash: u32,
    pub kind: u8,
}

/// Reads all 16-byte script definition records from `SDEF`.
pub fn scripts(file: &[u8]) -> Result<Vec<ScriptDef>, Error> {
    if file.get(..4) != Some(SDEF_MAGIC) {
        return Err(Error::BadMagic("SDEF"));
    }
    let cap = file.len().saturating_sub(SDEF_RECORDS_AT) / SDEF_RECORD_SIZE;
    let mut out = Vec::with_capacity(cap);
    let mut at = SDEF_RECORDS_AT;
    while at + SDEF_RECORD_SIZE <= file.len() {
        let r = &file[at..at + SDEF_RECORD_SIZE];
        if r[0] != RECORD_MARKER {
            break;
        }
        let script_id = u64::from_be_bytes(r[1..9].try_into().unwrap());
        let hash = u32::from_le_bytes(r[11..15].try_into().unwrap());
        out.push(ScriptDef {
            script_id,
            hash,
            kind: r[15],
        });
        at += SDEF_RECORD_SIZE;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pinf(ids: &[(u64, u8)]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(PINF_MAGIC);
        b.extend(1u16.to_le_bytes());
        b.extend(5u16.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        for (id, kind) in ids {
            b.push(RECORD_MARKER);
            b.extend(id.to_be_bytes());
            b.push(*kind);
        }
        b.push(0xd3);
        b
    }

    fn pbck(names: &[&str]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(PBCK_MAGIC);
        b.extend(1u16.to_le_bytes());
        b.extend(5u16.to_le_bytes());
        b.extend([0xc9, 0x03, 0xe5]);
        for n in names {
            b.push(n.len() as u8);
            b.extend(n.as_bytes());
        }
        b.push(0xd3);
        b
    }

    #[test]
    fn the_index_names_every_object_with_its_kind() {
        let b = pinf(&[(0xe000_0000_56c4_ed0b, 1), (0xe000_0000_0208_c02e, 3)]);
        let got = objects(&b).unwrap();
        assert_eq!(
            got,
            vec![
                Object {
                    id: 0xe000_0000_56c4_ed0b,
                    kind: 1
                },
                Object {
                    id: 0xe000_0000_0208_c02e,
                    kind: 3
                },
            ]
        );
        assert!(got[0].is_prototype());
        assert!(!got[1].is_prototype());
    }

    #[test]
    fn a_record_that_does_not_start_with_the_marker_is_an_error() {
        let mut b = pinf(&[(0xe000_0000_56c4_ed0b, 1)]);
        b[PINF_RECORDS_AT] = 0;
        assert!(objects(&b).is_err());
    }

    #[test]
    fn the_index_lists_the_buckets_by_name() {
        let b = pbck(&["0.bkt", "1.bkt", "10.bkt"]);
        assert_eq!(
            buckets(&b).unwrap(),
            vec![
                "0.bkt".to_string(),
                "1.bkt".to_string(),
                "10.bkt".to_string()
            ]
        );
        assert_eq!(
            bucket_path("10.bkt"),
            "/resources/systemgenerated/buckets/10.bkt"
        );
    }

    #[test]
    fn a_prototype_is_filed_under_its_id_in_decimal() {
        assert_eq!(
            prototype_path(0xe000_0000_56c4_ed0b),
            "/resources/systemgenerated/prototypes/16140901065951603979.node"
        );
    }

    #[test]
    fn a_file_of_another_kind_is_refused() {
        assert!(objects(b"PBUK\0\0\0\0\0\0\0\0").is_err());
        assert!(buckets(b"PINF\0\0\0\0\0\0\0\0").is_err());
    }
}
