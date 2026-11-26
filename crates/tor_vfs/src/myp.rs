//! The `.tor` container (MYP). Layout as community tools document it; the
//! field order below is unverified against a real install until checked
//! against the slice-1 reader:
//!
//! ```text
//! header   u32 magic "MYP\0" | u32 version | u32 bom | u64 first_table_offset | ...
//! table    u32 capacity | u64 next_table_offset (0 = last) | capacity x entry
//! entry    u64 offset | u32 header_size | u32 stored_size | u32 size
//!          | u32 secondary_hash | u32 primary_hash | u32 crc | u16 compression
//! data     at offset + header_size; compression 0 = stored, 1 = zlib
//! ```
//! An entry with offset 0 is an empty slot.

use std::borrow::Cow;
use std::fmt;

pub const MAGIC: u32 = u32::from_le_bytes(*b"MYP\0");
const ENTRY_LEN: usize = 34;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    Stored,
    Zlib,
    Other(u16),
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub hash: u64,
    pub offset: u64,
    pub header_size: u32,
    pub stored_size: u32,
    pub size: u32,
    pub crc: u32,
    pub compression: Compression,
}

#[derive(Debug)]
pub enum Error {
    BadMagic(u32),
    Truncated {
        at: u64,
        want: usize,
    },
    TableLoop(u64),
    Unsupported(u16),
    Inflate(String),
    SizeMismatch {
        want: u32,
        got: usize,
    },
    /// An override file could not be read from disk.
    Io(String),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

fn get<const N: usize>(b: &[u8], at: u64) -> Result<[u8; N], Error> {
    let s = at as usize;
    b.get(s..s + N)
        .map(|x| x.try_into().unwrap())
        .ok_or(Error::Truncated { at, want: N })
}
fn u16_at(b: &[u8], at: u64) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(get(b, at)?))
}
fn u32_at(b: &[u8], at: u64) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(get(b, at)?))
}
fn u64_at(b: &[u8], at: u64) -> Result<u64, Error> {
    Ok(u64::from_le_bytes(get(b, at)?))
}

/// Every non-empty entry of an archive. Parses bytes only; `bytes` may be a
/// memory map of the whole file.
pub fn entries(bytes: &[u8]) -> Result<Vec<Entry>, Error> {
    Ok(open(bytes)?.1)
}

/// Versions this reader has been checked against. Any other version is
/// still read (the layout has been stable), but reported, so a game update
/// that changes it is noticed instead of misread silently.
pub const KNOWN_VERSIONS: &[u32] = &[5];

#[derive(Debug, Clone, Copy)]
pub struct Header {
    pub version: u32,
    pub bom: u32,
}

/// The header and every non-empty entry.
pub fn open(bytes: &[u8]) -> Result<(Header, Vec<Entry>), Error> {
    let magic = u32_at(bytes, 0)?;
    if magic != MAGIC {
        return Err(Error::BadMagic(magic));
    }
    let header = Header {
        version: u32_at(bytes, 4)?,
        bom: u32_at(bytes, 8)?,
    };
    let mut table = u64_at(bytes, 12)?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    while table != 0 {
        if !seen.insert(table) {
            return Err(Error::TableLoop(table));
        }
        let capacity = u32_at(bytes, table)?;
        let next = u64_at(bytes, table + 4)?;
        for i in 0..capacity as u64 {
            let e = table + 12 + i * ENTRY_LEN as u64;
            let offset = u64_at(bytes, e)?;
            if offset == 0 {
                continue;
            }
            let sh = u32_at(bytes, e + 20)?;
            let ph = u32_at(bytes, e + 24)?;
            out.push(Entry {
                hash: ((ph as u64) << 32) | sh as u64,
                offset,
                header_size: u32_at(bytes, e + 8)?,
                stored_size: u32_at(bytes, e + 12)?,
                size: u32_at(bytes, e + 16)?,
                crc: u32_at(bytes, e + 28)?,
                compression: match u16_at(bytes, e + 32)? {
                    0 => Compression::Stored,
                    1 => Compression::Zlib,
                    n => Compression::Other(n),
                },
            });
        }
        table = next;
    }
    Ok((header, out))
}

/// One entry's contents, straight from the archive bytes (a memory map).
/// A stored entry is borrowed: no copy, nothing decompressed, nothing
/// written to disk. A zlib entry is inflated in memory, that entry alone.
pub fn read<'a>(bytes: &'a [u8], e: &Entry) -> Result<Cow<'a, [u8]>, Error> {
    let raw = stored(bytes, e)?;
    let data: Cow<[u8]> = match e.compression {
        Compression::Stored => Cow::Borrowed(raw),
        Compression::Zlib => Cow::Owned(
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(raw, e.size as usize)
                .map_err(|err| Error::Inflate(format!("{err:?}")))?,
        ),
        Compression::Other(n) => return Err(Error::Unsupported(n)),
    };
    if data.len() != e.size as usize {
        return Err(Error::SizeMismatch {
            want: e.size,
            got: data.len(),
        });
    }
    Ok(data)
}

/// An entry's bytes as the archive holds them (still compressed if it is).
/// For callers that only need a prefix of a stored file, or a checksum.
pub fn stored<'a>(bytes: &'a [u8], e: &Entry) -> Result<&'a [u8], Error> {
    let start = e.offset + e.header_size as u64;
    bytes
        .get(start as usize..(start as usize).saturating_add(e.stored_size as usize))
        .ok_or(Error::Truncated {
            at: start,
            want: e.stored_size as usize,
        })
}

/// Reads only the first `n` bytes of an entry: free for a stored entry, and
/// for a zlib entry it inflates just enough. For sniffing a file's magic and
/// version without decoding all of it.
pub fn read_prefix<'a>(bytes: &'a [u8], e: &Entry, n: usize) -> Result<Cow<'a, [u8]>, Error> {
    let raw = stored(bytes, e)?;
    match e.compression {
        Compression::Stored => Ok(Cow::Borrowed(&raw[..n.min(raw.len())])),
        Compression::Zlib => {
            use miniz_oxide::inflate::{
                TINFLStatus,
                core::{DecompressorOxide, decompress, inflate_flags::*},
            };
            let want = n.min(e.size as usize);
            let mut out = vec![0u8; want];
            let mut d = DecompressorOxide::new();
            let flags = TINFL_FLAG_PARSE_ZLIB_HEADER
                | TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF
                | TINFL_FLAG_HAS_MORE_INPUT;
            let (status, _, written) = decompress(&mut d, raw, &mut out, 0, flags);
            match status {
                TINFLStatus::Done | TINFLStatus::HasMoreOutput | TINFLStatus::NeedsMoreInput => {
                    out.truncate(written);
                    Ok(Cow::Owned(out))
                }
                other => Err(Error::Inflate(format!("{other:?}"))),
            }
        }
        Compression::Other(n) => Err(Error::Unsupported(n)),
    }
}

/// Builds a small archive in memory, for tests and fixtures. Never used on
/// real installs (they are only ever read).
pub fn build(files: &[(u64, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(MAGIC.to_le_bytes());
    out.extend(5u32.to_le_bytes());
    out.extend(0xFD23_EC43u32.to_le_bytes());
    let table_at = 28u64;
    out.extend(table_at.to_le_bytes());
    out.resize(table_at as usize, 0);
    let cap = files.len() as u32 + 1; // one empty slot on purpose
    out.extend(cap.to_le_bytes());
    out.extend(0u64.to_le_bytes());
    let entries_at = out.len();
    out.resize(entries_at + cap as usize * ENTRY_LEN, 0);
    for (i, (hash, data, zlib)) in files.iter().enumerate() {
        let stored = if *zlib {
            miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
        } else {
            data.to_vec()
        };
        let offset = out.len() as u64;
        out.extend(&stored);
        let mut e = Vec::with_capacity(ENTRY_LEN);
        e.extend(offset.to_le_bytes());
        e.extend(0u32.to_le_bytes());
        e.extend((stored.len() as u32).to_le_bytes());
        e.extend((data.len() as u32).to_le_bytes());
        e.extend((*hash as u32).to_le_bytes());
        e.extend(((*hash >> 32) as u32).to_le_bytes());
        // A stand-in checksum (not SWTOR's), so fixtures differ when content does.
        e.extend(
            data.iter()
                .fold(0x811c_9dc5u32, |h, b| {
                    (h ^ *b as u32).wrapping_mul(0x0100_0193)
                })
                .to_le_bytes(),
        );
        e.extend((*zlib as u16).to_le_bytes());
        let at = entries_at + i * ENTRY_LEN;
        out[at..at + ENTRY_LEN].copy_from_slice(&e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::file_hash;

    #[test]
    fn round_trip() {
        let a = file_hash("/resources/en-us/str/gui.stb");
        let b = file_hash("/resources/art/x.dds");
        let bytes = build(&[(a, b"hello", false), (b, &[7u8; 4000], true)]);
        let es = entries(&bytes).unwrap();
        assert_eq!(es.len(), 2);
        assert!(matches!(
            read(&bytes, &es[0]).unwrap(),
            Cow::Borrowed(b"hello")
        ));
        assert_eq!(es[1].compression, Compression::Zlib);
        assert_eq!(&*read(&bytes, &es[1]).unwrap(), &[7u8; 4000][..]);
        assert_eq!(&*read_prefix(&bytes, &es[1], 16).unwrap(), &[7u8; 16][..]);
        assert_eq!(&*read_prefix(&bytes, &es[0], 3).unwrap(), b"hel");
        assert_eq!(es[1].hash, b);
    }

    #[test]
    fn rejects_other_files() {
        assert!(matches!(
            entries(b"BIFFV1  ......"),
            Err(Error::BadMagic(_))
        ));
    }
}
