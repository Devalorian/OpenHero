//! The animation networks (`.mph`): which of a skeleton's bones each of a
//! clip's tracks is.
//!
//! A 64-bit client's clip stores its keys by track number and no names, so a
//! clip on its own does not say which bone a track moves. The network in the
//! clip's own folder (`anim_library.mph`) does: it holds rigs, each rig's
//! bones in order, a track map, and a record for every clip that names the
//! map it uses. The layout comes from the SWTOR-Model-Viewer source
//! (`tools/native-rig.mjs`), written here in our own words and checked
//! against the install's own networks:
//!
//! - The file starts with `MAWB`, the version 2, then chunks. A chunk is its
//!   kind, its id, a 64-bit size and its bytes, and the next chunk starts at
//!   the next 16-byte boundary counted from eight bytes into the file. Kind
//!   2 is a rig, 3 a track map, and 1 a folder's clips.
//! - A rig gives every bone's name in one string table, and its parent, its
//!   bind translation and its bind turn, each 16 bytes a bone (the turn is
//!   stored x, y, z, w).
//! - A track map is a list of (rig bone, track) pairs, in any order.
//! - A folder's clip chunk names each clip, and names the rig and the map
//!   its tracks use. A clip whose tracks the map fills completely is the
//!   one this reader keeps; a lower-detail network leaves tracks out, and a
//!   half-filled map is not the clip.
//!
//! Every pointer is an offset from the start of the bytes it lives in, and
//! every read is bounds checked, because a wrong number in a network would
//! otherwise run off the file.

use std::collections::BTreeMap;

use crate::math::{Quat, V3};

/// Why a network could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// It does not start with the magic and version this reader knows.
    BadMagic,
    Version(u32),
    /// It ended `needed` bytes short at `at`.
    Short {
        at: usize,
        needed: usize,
    },
    /// A count or offset is not one a network can hold.
    Bad(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadMagic => write!(f, "not a MAWB version 2 animation network"),
            Error::Version(v) => write!(f, "MAWB version {v}, which this reader has not seen"),
            Error::Short { at, needed } => {
                write!(f, "the network ends {needed} bytes short at offset {at}")
            }
            Error::Bad(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

pub const MAGIC: &[u8; 4] = b"MAWB";
pub const VERSION: u32 = 2;

/// The kinds of chunk this reader uses.
const RIGS: u32 = 2;
const MAPS: u32 = 3;
const CLIPS: u32 = 1;

/// One bone of a rig: its name, its parent, and its bind transform.
#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Its parent's index, or −1 for a root.
    pub parent: i32,
    pub translation: V3,
    pub rotation: Quat,
}

/// A rig: its bones, in the order the bones' own lists use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rig {
    pub bones: Vec<Bone>,
}

/// One clip of a folder: the names of the bones its tracks drive, in track
/// order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    /// The clip's file name, with `.jba` on the end.
    pub name: String,
    pub rig: u32,
    pub map: u32,
    pub bones: Vec<String>,
}

/// A whole network.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Network {
    pub rigs: BTreeMap<u32, Rig>,
    pub clips: Vec<Clip>,
}

impl Network {
    /// The bones a clip's tracks drive, by its name with or without `.jba`.
    pub fn bones_for(&self, clip: &str) -> Option<&[String]> {
        // The network holds the name without the clip's extension, and a
        // caller may pass it either way.
        let wanted = clip.trim().to_ascii_lowercase();
        let wanted = wanted.strip_suffix(".jba").unwrap_or(&wanted);
        self.clips
            .iter()
            .find(|clip| clip.name.to_ascii_lowercase() == wanted)
            .map(|clip| clip.bones.as_slice())
    }
}

/// A 32-bit number at `at`.
fn word(data: &[u8], at: usize) -> Result<u32, Error> {
    match data.get(at..at + 4) {
        Some(bytes) => Ok(u32::from_le_bytes(bytes.try_into().unwrap())),
        None => Err(Error::Short {
            at: data.len(),
            needed: at + 4 - data.len(),
        }),
    }
}

/// A 64-bit number at `at`.
fn long(data: &[u8], at: usize) -> Result<u64, Error> {
    match data.get(at..at + 8) {
        Some(bytes) => Ok(u64::from_le_bytes(bytes.try_into().unwrap())),
        None => Err(Error::Short {
            at: data.len(),
            needed: at + 8 - data.len(),
        }),
    }
}

/// A 32-bit float at `at`.
fn float(data: &[u8], at: usize) -> Result<f32, Error> {
    match data.get(at..at + 4) {
        Some(bytes) => Ok(f32::from_le_bytes(bytes.try_into().unwrap())),
        None => Err(Error::Short {
            at: data.len(),
            needed: at + 4 - data.len(),
        }),
    }
}

/// A C string starting at `at`.
fn text(data: &[u8], at: usize) -> Result<String, Error> {
    let rest = data.get(at..).ok_or(Error::Short { at, needed: 1 })?;
    let end = rest
        .iter()
        .position(|byte| *byte == 0)
        .ok_or_else(|| Error::Bad("a name runs off the network".into()))?;
    Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
}

/// An offset read at `at` and taken from `base`, bounds checked.
fn pointer(data: &[u8], at: usize, base: usize) -> Result<usize, Error> {
    let offset = usize::try_from(long(data, at)?)
        .map_err(|_| Error::Bad(format!("an offset at {at} does not fit")))?;
    let at = base
        .checked_add(offset)
        .filter(|at| *at < data.len())
        .ok_or_else(|| Error::Bad(format!("an offset at {at} points outside the network")))?;
    Ok(at)
}

/// Reads a network.
pub fn read(file: &[u8]) -> Result<Network, Error> {
    if file.get(..4) != Some(MAGIC.as_slice()) {
        return Err(Error::BadMagic);
    }
    let version = word(file, 4)?;
    if version != VERSION {
        return Err(Error::Version(version));
    }
    const ORIGIN: usize = 8;
    let mut chunks = Vec::new();
    let mut at = ORIGIN;
    while at + 16 <= file.len() {
        let kind = word(file, at)?;
        let id = word(file, at + 4)?;
        let size = usize::try_from(long(file, at + 8)?)
            .map_err(|_| Error::Bad(format!("the chunk at {at} is too big to be real")))?;
        let start = at + 16;
        let end = start
            .checked_add(size)
            .ok_or_else(|| Error::Bad(format!("the chunk at {at} is too big to be real")))?;
        if end > file.len() {
            return Err(Error::Short {
                at: file.len(),
                needed: end - file.len(),
            });
        }
        chunks.push((kind, id, &file[start..end]));
        at = ORIGIN + (end - ORIGIN).div_ceil(16) * 16;
    }
    if chunks.is_empty() {
        return Err(Error::Bad(
            "the network holds no chunks, so nothing in it can be named".into(),
        ));
    }
    // Each chunk is padded out to 16 bytes, so a tail of real bytes is a chunk
    // that was cut short rather than padding.
    if at < file.len() && file[at..].iter().any(|byte| *byte != 0) {
        return Err(Error::Short {
            at: file.len(),
            needed: 16 - (file.len() - at),
        });
    }

    let mut network = Network::default();
    for (kind, id, data) in &chunks {
        if *kind == RIGS
            && let Ok(rig) = rig(data)
        {
            network.rigs.insert(*id, rig);
        }
    }
    let mut maps = BTreeMap::new();
    for (kind, id, data) in &chunks {
        if *kind == MAPS {
            maps.insert(*id, map(data)?);
        }
    }
    for (kind, _, data) in &chunks {
        if *kind == CLIPS {
            clips(data, &network.rigs, &maps, &mut network.clips)?;
        }
    }
    Ok(network)
}

/// One rig's bones.
fn rig(data: &[u8]) -> Result<Rig, Error> {
    let count = word(data, 64)? as usize;
    if count == 0 || count > 4096 {
        return Err(Error::Bad(format!("a rig of {count} bones")));
    }
    let table = pointer(data, 32, 0)?;
    if word(data, table)? as usize != count {
        return Err(Error::Bad(format!(
            "a rig's table names {} bones, its header {count}",
            word(data, table)?
        )));
    }
    let rotations = pointer(data, 40, 0)?;
    let translations = pointer(data, 48, 0)?;
    let offsets = pointer(data, table + 16, table)?;
    let strings = pointer(data, table + 24, table)?;
    let mut bones = Vec::with_capacity(count);
    for i in 0..count {
        let name = text(data, strings + word(data, offsets + 4 * i)? as usize)?;
        let at = translations + 16 * i;
        let translation = V3::new(float(data, at)?, float(data, at + 4)?, float(data, at + 8)?);
        let at = rotations + 16 * i;
        let rotation = Quat {
            x: float(data, at)?,
            y: float(data, at + 4)?,
            z: float(data, at + 8)?,
            w: float(data, at + 12)?,
        };
        let parent = i32::from_le_bytes(
            data.get(80 + 4 * i..84 + 4 * i)
                .ok_or_else(|| Error::Short {
                    at: data.len(),
                    needed: (84 + 4 * i).saturating_sub(data.len()),
                })?
                .try_into()
                .unwrap(),
        );
        if !(translation.x.is_finite()
            && translation.y.is_finite()
            && translation.z.is_finite()
            && rotation.x.is_finite()
            && rotation.y.is_finite()
            && rotation.z.is_finite()
            && rotation.w.is_finite())
        {
            return Err(Error::Bad(format!(
                "bone {i}'s bind transform is not a number"
            )));
        }
        bones.push(Bone {
            name,
            parent,
            translation,
            rotation,
        });
    }
    Ok(Rig { bones })
}

/// A track map: (rig bone, track) pairs.
fn map(data: &[u8]) -> Result<Vec<(u16, u16)>, Error> {
    let count = word(data, 0)? as usize;
    if count == 0 || count > 4096 {
        return Err(Error::Bad(format!("a track map of {count} pairs")));
    }
    let start = pointer(data, 8, 0)?;
    if start + 4 * count > data.len() {
        return Err(Error::Short {
            at: data.len(),
            needed: start + 4 * count - data.len(),
        });
    }
    let mut pairs = Vec::with_capacity(count);
    for i in 0..count {
        let at = start + 4 * i;
        let rig = u16::from_le_bytes([data[at], data[at + 1]]);
        let track = u16::from_le_bytes([data[at + 2], data[at + 3]]);
        pairs.push((rig, track));
    }
    Ok(pairs)
}

/// A folder's clip records, each resolved to the names of the bones its
/// tracks drive.
fn clips(
    data: &[u8],
    rigs: &BTreeMap<u32, Rig>,
    maps: &BTreeMap<u32, Vec<(u16, u16)>>,
    out: &mut Vec<Clip>,
) -> Result<(), Error> {
    let names = names(data)?;
    let rig_count = word(data, 0)? as usize;
    if rig_count == 0 || rig_count > 1024 {
        return Err(Error::Bad(format!("a clip list of {rig_count} rigs")));
    }
    let table = pointer(data, 8, 0)?;
    for i in 0..rig_count {
        // The group offsets are taken from the chunk's own start, not from
        // the table that holds them.
        let group = pointer(data, table + 8 * i, 0)?;
        let rig_id = word(data, group)?;
        let count = word(data, group + 16)? as usize;
        if count > 100_000 {
            return Err(Error::Bad(format!("{count} clips on one rig")));
        }
        let records = pointer(data, group + 24, group)?;
        let stride = 88;
        if records + count * stride > data.len() {
            return Err(Error::Short {
                at: data.len(),
                needed: records + count * stride - data.len(),
            });
        }
        for j in 0..count {
            let record = records + j * stride;
            let Some(name) = names.get(&word(data, record + 80)?) else {
                continue;
            };
            let Some(map) = maps.get(&word(data, record + 84)?) else {
                continue;
            };
            let Some(rig) = rigs.get(&rig_id) else {
                continue;
            };
            // A map that leaves a track out is a lower detail's, not a clip.
            let mut bones: Vec<Option<String>> = vec![None; map.len()];
            let mut filled = 0;
            for &(bone, track) in map {
                let track = track as usize;
                if let Some(slot) = bones.get_mut(track)
                    && slot.is_none()
                    && let Some(bone) = rig.bones.get(bone as usize)
                {
                    *slot = Some(bone.name.clone());
                    filled += 1;
                }
            }
            // A map with a hole in it belongs to a lower detail's skeleton,
            // not to a clip. One that covers fewer bones than the rig holds is
            // still a clip: it drives those bones and leaves the rest alone.
            if filled != map.len() {
                continue;
            }
            out.push(Clip {
                name: name.clone(),
                rig: rig_id,
                map: word(data, record + 84)?,
                bones: bones.into_iter().flatten().collect(),
            });
        }
    }
    Ok(())
}

/// The clip names of a folder's chunk, by id.
fn names(data: &[u8]) -> Result<BTreeMap<u32, String>, Error> {
    let table = pointer(data, 16, 0)?;
    let count = word(data, table)? as usize;
    if count == 0 || count > 100_000 {
        return Err(Error::Bad(format!("{count} clip names")));
    }
    let ids = pointer(data, table + 8, table)?;
    let offsets = pointer(data, table + 16, table)?;
    let strings = pointer(data, table + 24, table)?;
    let mut names = BTreeMap::new();
    for i in 0..count {
        let name = text(data, strings + word(data, offsets + 4 * i)? as usize)?;
        names.insert(word(data, ids + 4 * i)?, name);
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u32(out: &mut [u8], at: usize, value: u32) {
        out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(out: &mut [u8], at: usize, value: u64) {
        out[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn put_text(out: &mut Vec<u8>, value: &str) {
        out.extend(value.as_bytes());
        out.push(0);
    }

    /// A chunk with its header, padded so the next one starts on the
    /// network's 16-byte boundary.
    fn chunk(file: &mut Vec<u8>, kind: u32, id: u32, data: &[u8]) {
        file.extend(kind.to_le_bytes());
        file.extend(id.to_le_bytes());
        file.extend((data.len() as u64).to_le_bytes());
        file.extend(data);
        while !(file.len() - 8).is_multiple_of(16) {
            file.push(0);
        }
    }

    /// One rig of `names`, each bone a step further along x than the last.
    fn rig_chunk(names: &[&str]) -> Vec<u8> {
        let n = names.len();
        let mut data = vec![0u8; 0x40 + 16 + 4 * n];
        let table = 0x40 + 16 + 4 * n;
        let offsets = table + 40;
        let strings = offsets + 4 * n;
        let rotations = strings + names.iter().map(|n| n.len() + 1).sum::<usize>();
        let translations = rotations + 16 * n;
        data.resize(translations + 16 * n, 0);
        put_u32(&mut data, 64, n as u32);
        for i in 0..n {
            put_u32(&mut data, 80 + 4 * i, if i == 0 { -1i32 as u32 } else { 0 });
        }
        put_u64(&mut data, 32, table as u64);
        put_u64(&mut data, 40, rotations as u64);
        put_u64(&mut data, 48, translations as u64);
        put_u32(&mut data, table, n as u32);
        put_u64(&mut data, table + 16, 40);
        put_u64(&mut data, table + 24, (40 + 4 * n) as u64);
        let mut name_at = 0;
        for (i, name) in names.iter().enumerate() {
            put_u32(&mut data, offsets + 4 * i, name_at as u32);
            name_at += name.len() + 1;
            let at = translations + 16 * i;
            for (j, value) in [0.1 * i as f32, 0.2, 0.3].iter().enumerate() {
                data[at + 4 * j..at + 4 * j + 4].copy_from_slice(&value.to_le_bytes());
            }
            let at = rotations + 16 * i;
            for (j, value) in [0.0f32, 0.0, 0.0, 1.0].iter().enumerate() {
                data[at + 4 * j..at + 4 * j + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let mut at = strings;
        for name in names {
            data[at..at + name.len()].copy_from_slice(name.as_bytes());
            at += name.len() + 1;
        }
        data
    }

    /// A map chunk pairing rig bone `i` with track `i`.
    fn map_chunk(n: usize) -> Vec<u8> {
        let pairs: Vec<(u16, u16)> = (0..n).map(|i| (i as u16, i as u16)).collect();
        map_pairs(&pairs)
    }

    /// A map chunk from explicit bone and track pairs.
    fn map_pairs(pairs: &[(u16, u16)]) -> Vec<u8> {
        let mut data = vec![0u8; 0x20 + 4 * pairs.len()];
        put_u32(&mut data, 0, pairs.len() as u32);
        put_u64(&mut data, 8, 0x20);
        for (i, (bone, track)) in pairs.iter().enumerate() {
            data[0x20 + 4 * i..0x22 + 4 * i].copy_from_slice(&bone.to_le_bytes());
            data[0x22 + 4 * i..0x24 + 4 * i].copy_from_slice(&track.to_le_bytes());
        }
        data
    }

    /// A clips chunk with one clip on `rig`, on `map`, called `name`.
    fn clips_chunk(name: &str, rig: u32, map: u32) -> Vec<u8> {
        // The rig table, its one group, and that group's one record; the
        // names table sits after all of them, at 0xd0.
        let table = 0xd0usize;
        let mut data = vec![0u8; table + 0x28];
        put_u32(&mut data, 0, 1);
        put_u64(&mut data, 8, 0x40);
        put_u64(&mut data, 16, table as u64);
        // One rig, whose group starts at 0x50.
        put_u64(&mut data, 0x40, 0x50);
        put_u32(&mut data, 0x50, rig);
        put_u32(&mut data, 0x50 + 16, 1);
        put_u64(&mut data, 0x50 + 24, 0x20);
        // The record, 88 bytes from the group's start, at 0x70.
        put_u32(&mut data, 0x70 + 80, 7);
        put_u32(&mut data, 0x70 + 84, map);
        // The names table: one name, id 7.
        put_u32(&mut data, table, 1);
        put_u64(&mut data, table + 8, 0x20);
        put_u64(&mut data, table + 16, 0x24);
        put_u64(&mut data, table + 24, 0x28);
        put_u32(&mut data, table + 0x20, 7);
        put_u32(&mut data, table + 0x24, 0);
        data.resize(table + 0x28, 0);
        put_text(&mut data, name);
        data
    }

    fn network() -> Vec<u8> {
        let mut file = Vec::new();
        file.extend(MAGIC);
        file.extend(VERSION.to_le_bytes());
        chunk(
            &mut file,
            RIGS,
            1,
            &rig_chunk(&["Bip01", "Root", "RightHip"]),
        );
        chunk(&mut file, MAPS, 2, &map_chunk(3));
        // Real networks hold the clip's name without its extension.
        chunk(&mut file, CLIPS, 3, &clips_chunk("mv_walk_forward", 1, 2));
        file
    }

    #[test]
    fn names_a_clips_tracks_from_its_rig_and_map() {
        let network = read(&network()).unwrap();
        assert_eq!(network.rigs.len(), 1);
        let bones = network.bones_for("mv_walk_forward").unwrap();
        assert_eq!(bones, ["Bip01", "Root", "RightHip"]);
        assert!(network.bones_for("mv_walk_forward.jba").is_some());
        assert!(network.bones_for("something_else").is_none());
        let rig = &network.rigs[&1];
        assert_eq!(rig.bones[0].parent, -1);
        assert!(crate::math::close_v3(
            rig.bones[2].translation,
            V3::new(0.2, 0.2, 0.3),
            1e-6
        ));
        assert!(rig.bones[2].rotation.same_turn(Quat::IDENTITY, 1e-6));
    }

    #[test]
    fn a_map_that_leaves_a_track_out_is_not_a_clip() {
        let mut file = Vec::new();
        file.extend(MAGIC);
        file.extend(VERSION.to_le_bytes());
        chunk(
            &mut file,
            RIGS,
            1,
            &rig_chunk(&["Bip01", "Root", "RightHip"]),
        );
        // Tracks 0 and 2 are placed and track 1 is missed, so the map cannot
        // be the whole of a clip: it is a lower detail's.
        chunk(&mut file, MAPS, 2, &map_pairs(&[(0, 0), (1, 2)]));
        chunk(
            &mut file,
            CLIPS,
            3,
            &clips_chunk("cc_stand_idle_1.jba", 1, 2),
        );
        let network = read(&file).unwrap();
        assert!(network.clips.is_empty());
        assert!(network.bones_for("cc_stand_idle_1").is_none());
    }

    #[test]
    fn other_files_and_cut_files_are_refused() {
        assert_eq!(read(b"JAWB\x02\0\0\0"), Err(Error::BadMagic));
        let mut newer = network();
        newer[4..8].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(read(&newer), Err(Error::Version(3)));
        let file = network();
        for cut in [12, 40, file.len() / 2, file.len() - 20] {
            assert!(read(&file[..cut]).is_err(), "{cut} bytes should not read");
        }
    }
}
