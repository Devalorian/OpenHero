//! Animation lists (`AMX ` files): the clips an animation set uses, by name
//! and folder.
//!
//! A clip's file is `/resources/anim/<folder>/<name>.jba`, with the folder's
//! backslashes as slashes. That is what makes these lists useful: the game's
//! archives name a file only by the hash of its path, and these lists give
//! the paths of the clips they hold, with no outside hash dictionary.
//!
//! ```text
//! "AMX " | u8 1 (version)
//! clip records, each: u8 3 | u8 length, name | u8 length, folder | u32 value
//! a byte other than 3 ends the list, and another section follows
//! ```
//!
//! A folder is written with backslashes and ends with one
//! (`humanoid\bfnnew\`). The value after it is 0 or 1 in most records, and
//! up to 46 in a few; what it means is not known yet ([verify]). The
//! section after the list starts with bone names (`Master`) and is not
//! read here.
//!
//! Checked on all 15,208 AMX files of a 2026 install. Every file is version
//! 1, and every list parses up to its end marker. The lists hold 70,491
//! distinct name and folder pairs, which name 18,635 distinct clip files the
//! install has. Kira Carsen's body type (`humanoid\bfnnew\`) alone has 3,045,
//! among them `mv_walk_forward` and `cc_stand_idle_1`.

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadMagic,
    Version(u8),
    Short { at: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadMagic => write!(f, "not an AMX file"),
            Error::Version(v) => write!(f, "AMX version {v}, which this reader has not seen"),
            Error::Short { at } => write!(f, "the file ends at byte {at}, inside a clip record"),
        }
    }
}

impl std::error::Error for Error {}

pub const MAGIC: &[u8; 4] = b"AMX ";

/// One clip an animation list names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// The clip's name, as written (`mv_walk_forward`).
    pub name: String,
    /// Its folder under `/resources/anim`, as written (`humanoid\bfnnew\`).
    pub folder: String,
    /// The number after the folder; its meaning is not known yet.
    pub value: u32,
}

impl Clip {
    /// The clip file's install path, in the form the archives hash it:
    /// `/resources/anim/humanoid/bfnnew/mv_walk_forward.jba`.
    pub fn path(&self) -> String {
        let folder = self.folder.replace('\\', "/");
        let folder = folder.trim_matches('/');
        let name = self.name.trim();
        let path = if folder.is_empty() {
            format!("/resources/anim/{name}.jba")
        } else {
            format!("/resources/anim/{folder}/{name}.jba")
        };
        path.to_ascii_lowercase()
    }
}

/// The clip list at the start of an AMX file.
pub fn clips(file: &[u8]) -> Result<Vec<Clip>, Error> {
    if file.get(..4) != Some(MAGIC.as_slice()) {
        return Err(Error::BadMagic);
    }
    let version = *file.get(4).ok_or(Error::Short { at: 4 })?;
    if version != 1 {
        return Err(Error::Version(version));
    }
    let mut at = 5;
    let mut out = Vec::new();
    while file.get(at) == Some(&3) {
        let (name, next) = text(file, at + 1)?;
        let (folder, next) = text(file, next)?;
        let value = file
            .get(next..next + 4)
            .ok_or(Error::Short { at: file.len() })?;
        out.push(Clip {
            name,
            folder,
            value: u32::from_le_bytes(value.try_into().unwrap()),
        });
        at = next + 4;
    }
    Ok(out)
}

/// A string with a one-byte length in front, and where the next field starts.
fn text(file: &[u8], at: usize) -> Result<(String, usize), Error> {
    let length = *file.get(at).ok_or(Error::Short { at: file.len() })? as usize;
    let bytes = file
        .get(at + 1..at + 1 + length)
        .ok_or(Error::Short { at: file.len() })?;
    Ok((String::from_utf8_lossy(bytes).into_owned(), at + 1 + length))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, folder: &str, value: u32) -> Vec<u8> {
        let mut out = vec![3, name.len() as u8];
        out.extend(name.as_bytes());
        out.push(folder.len() as u8);
        out.extend(folder.as_bytes());
        out.extend(value.to_le_bytes());
        out
    }

    #[test]
    fn reads_the_clip_list_up_to_the_next_section() {
        let mut file = b"AMX \x01".to_vec();
        file.extend(record("as_mount_turret_enter", "humanoid\\bmnnew\\", 1));
        file.extend(record("mv_walk_forward", "humanoid\\bfnnew\\", 0));
        // The next section: a zero byte, then bone data.
        file.extend([0, 0x53, 0, 0, 0, 0x66, 0, 0, 0, 6]);
        file.extend(b"Master");
        let list = clips(&file).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "as_mount_turret_enter");
        assert_eq!(list[0].value, 1);
        assert_eq!(
            list[1].path(),
            "/resources/anim/humanoid/bfnnew/mv_walk_forward.jba"
        );
    }

    #[test]
    fn a_file_with_no_list_has_no_clips() {
        assert_eq!(clips(b"AMX \x01\x00rest").unwrap(), vec![]);
    }

    #[test]
    fn rejects_other_files_and_cut_records() {
        assert_eq!(clips(b"JAWB\x01"), Err(Error::BadMagic));
        assert_eq!(clips(b"AMX \x02"), Err(Error::Version(2)));
        let mut file = b"AMX \x01".to_vec();
        file.extend(&record("mv_walk_forward", "humanoid\\bfnnew\\", 0)[..10]);
        assert!(matches!(clips(&file), Err(Error::Short { .. })));
    }
}
