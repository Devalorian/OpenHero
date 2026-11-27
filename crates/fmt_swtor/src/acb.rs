//! `.acb` audio containers (`/resources/<language>/bnk2/*.acb`): one per
//! conversation, holding that conversation's voice lines as whole `.wem`
//! files. Worked out from the 32-bit client's archives:
//!
//! ```text
//! u64 count
//! count x { name (bytes, then a zero byte) | u64 size | u64 offset }
//! the sounds, each a `.wem` (RIFF), packed one after another to the end
//! ```
//!
//! Offsets are from the start of the file. In every file looked at, the
//! first sound begins right after the table and the last ends at the end of
//! the file; the reader checks only that each sound lies inside the file.
//! Each sound comes back as a slice of the input: nothing is copied. The
//! `.wem` itself is read by `wwise::read_wem`.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sound<'a> {
    /// The voice line's file name, e.g. `cnv_..._3_m.wem`.
    pub name: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Short {
        at: usize,
    },
    /// A count no file of this kind could hold.
    Count(u64),
    Name {
        at: usize,
    },
    Outside {
        name: String,
        offset: u64,
        size: u64,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

fn u64_at(b: &[u8], at: usize) -> Result<u64, Error> {
    b.get(at..at + 8)
        .map(|x| u64::from_le_bytes(x.try_into().unwrap()))
        .ok_or(Error::Short { at })
}

/// Every sound in an `.acb`, in the order its table lists them.
pub fn read(file: &[u8]) -> Result<Vec<Sound<'_>>, Error> {
    let count = u64_at(file, 0)?;
    // Each table row is at least a one-byte name, its zero and two u64s.
    if count > (file.len() as u64) / 18 {
        return Err(Error::Count(count));
    }
    let mut at = 8;
    let mut out = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let len = file
            .get(at..)
            .and_then(|r| r.iter().position(|b| *b == 0))
            .ok_or(Error::Short { at })?;
        let name = std::str::from_utf8(&file[at..at + len]).map_err(|_| Error::Name { at })?;
        at += len + 1;
        let size = u64_at(file, at)?;
        let offset = u64_at(file, at + 8)?;
        at += 16;
        let end = offset.checked_add(size).filter(|e| *e <= file.len() as u64);
        let Some(end) = end else {
            return Err(Error::Outside {
                name: name.into(),
                offset,
                size,
            });
        };
        out.push(Sound {
            name,
            bytes: &file[offset as usize..end as usize],
        });
    }
    Ok(out)
}

/// Builds an `.acb` from (name, sound) pairs, for tests and tools.
pub fn build(sounds: &[(&str, &[u8])]) -> Vec<u8> {
    let table: usize = 8 + sounds.iter().map(|(n, _)| n.len() + 17).sum::<usize>();
    let mut out = (sounds.len() as u64).to_le_bytes().to_vec();
    let mut offset = table as u64;
    for (name, bytes) in sounds {
        out.extend(name.as_bytes());
        out.push(0);
        out.extend((bytes.len() as u64).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += bytes.len() as u64;
    }
    for (_, bytes) in sounds {
        out.extend(*bytes);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let a = b"RIFF....WAVEfmt one";
        let b = b"RIFF....WAVEfmt two!";
        let file = build(&[("line_1_m.wem", a), ("line_2_f.wem", b)]);
        let s = read(&file).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "line_1_m.wem");
        assert_eq!(s[1].bytes, b);
        // The sounds are slices of the file, not copies.
        assert!(std::ptr::eq(
            s[0].bytes.as_ptr(),
            file[8 + 2 * 29..].as_ptr()
        ));
    }

    #[test]
    fn rejects_damage() {
        let mut file = build(&[("line.wem", b"RIFFdata")]);
        assert!(matches!(read(&file[..20]), Err(Error::Short { .. })));
        // Point the sound past the end.
        let at = 8 + 9 + 8;
        file[at..at + 8].copy_from_slice(&1000u64.to_le_bytes());
        assert!(matches!(read(&file), Err(Error::Outside { .. })));
        assert!(matches!(
            read(&u64::MAX.to_le_bytes()),
            Err(Error::Count(_))
        ));
    }
}
