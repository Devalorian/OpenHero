//! SWTOR cloth files (`.clo`, magic `OLCB`): the particle bones that drive
//! hair, skirts, capes and lekku. The bones are not in any skeleton; the mesh
//! that wears them is a `.gr2` of kind `Cloth` with the same path, and its
//! weights name these bones. Nothing animates them in a `.jba`, so the game
//! moves them with its own solver.
//!
//! Worked out from real files (version 3, the 2026 install). The file header
//! is 16 bytes and every offset inside it is relative to the end of that
//! header, so a stored offset plus 16 is the place in the file:
//!
//! ```text
//! 0x00 "OLCB" | u32 version (3) | u32 data offset (16) | u32 data size
//! 0x10 f32 gravity (0, -0.3, 0)     0x24 f32 drag
//! 0x38 u32 bone names               0x3C u32 cloth bones
//! 0x40 u32 cloth bones again        0x48 u32 strands
//! 0x58 u64 names | 0x60 u64 bone records | 0x68 u64 per-bone body
//! 0x80 u64 strand table
//! ```
//!
//! A name is 32 bytes. A cloth bone is 96 bytes: a rest rotation, the rest
//! place, the bone's direction, a twist limit, and the record's bone index
//! with the skeleton bone it hangs from. A strand is 28 bytes: two bone
//! records, the length at rest, the length it may stretch to, and a
//! stiffness. The `newtonparticle*` names are this format's, not the
//! skeleton's.
//!
//! The places are stored with every axis negated from the mesh's own space
//! (all three, not a mirror), then turned by the bone's rest rotation, which
//! is the third quaternion a record carries at +32. A hair or a lekku leaves
//! that turn at the identity, which is why the negation alone read those
//! files. A cape's bones hang from the shoulders, and their turn is what
//! brings their places back to the model: with it, all 32 particles of
//! `chest_capetight_bms_archetype` lie inside the cape's own box. `rest`
//! here is turned back, still in the `.gr2` unit of a tenth of a metre.
//! Checked on a hair and a skirt from the live install: every hair particle
//! lies within 3 mm of a hair vertex.
//!
//! Unverified: what the twist limit, the per-bone body block (four floats and
//! an index) and the first two integers of a cloth bone mean. The strand
//! lengths are in the same `.gr2` unit as the places.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadMagic,
    Version(u32),
    Short { at: usize },
    Bone { record: usize, index: u32 },
    Name { record: usize, index: u32 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadMagic => write!(f, "not an OLCB file"),
            Error::Version(v) => write!(f, "cloth version {v}, only 3 is read"),
            Error::Short { at } => write!(f, "the file ends at {at}"),
            Error::Bone { record, index } => {
                write!(
                    f,
                    "bone record {record} names bone {index}, which is not in it"
                )
            }
            Error::Name { record, index } => {
                write!(
                    f,
                    "bone record {record} names parent {index}, which is not in it"
                )
            }
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, PartialEq)]
pub struct Cloth {
    /// The pull the game gives this cloth, as the file stores it (x, y, z).
    pub gravity: [f32; 3],
    /// How quickly motion dies away; the file's own number.
    pub drag: f32,
    /// Every cloth (particle) bone, in the file's record order.
    pub bones: Vec<Bone>,
    /// Strands a root and a tip are tied into.
    pub strands: Vec<Strand>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// The skeleton bone this particle hangs from (`Head`, `RightKnee`).
    pub parent: String,
    /// Where the particle sits at rest, in the mesh's own space, `.gr2`
    /// units (a tenth of a metre).
    pub rest: [f32; 3],
    /// The bone's own axis at rest, in the same space and unit.
    pub direction: [f32; 3],
    /// A limit the file stores beside the direction; its meaning is not known.
    pub twist: f32,
    /// The record's own first integer, or -1. Its meaning is not known.
    pub link: i32,
    /// Per-bone hold weight from the `0x68` block (`+12`, 0 = free, 1 = pinned).
    pub hold: Option<f32>,
    /// True when the `0x68` block's pin flag (`+16`, bit 0) is set.
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strand {
    /// Into [`Cloth::bones`]; both are record numbers from the file.
    pub root: usize,
    pub tip: usize,
    /// The two particles' distance at rest, in `.gr2` units.
    pub rest_length: f32,
    /// The longest the strand may stretch to, in `.gr2` units.
    pub stretch: f32,
    /// How hard the strand pulls, as the file stores it.
    pub stiffness: f32,
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Error> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or(Error::Short { at })
}

fn u64_at(bytes: &[u8], at: usize) -> Result<u64, Error> {
    bytes
        .get(at..at + 8)
        .and_then(|b| b.try_into().ok())
        .map(u64::from_le_bytes)
        .ok_or(Error::Short { at })
}

fn f32_at(bytes: &[u8], at: usize) -> Result<f32, Error> {
    Ok(f32::from_bits(u32_at(bytes, at)?))
}

/// The quaternion at `at`, as (x, y, z, w). A record that stores no turn
/// writes zeros.
fn turn_at(bytes: &[u8], at: usize) -> Result<[f32; 4], Error> {
    Ok([
        f32_at(bytes, at)?,
        f32_at(bytes, at + 4)?,
        f32_at(bytes, at + 8)?,
        f32_at(bytes, at + 12)?,
    ])
}

/// `v` turned by the quaternion `q`; a q with no length leaves it alone.
fn turned(v: [f32; 3], q: [f32; 4]) -> [f32; 3] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n < 1e-6 {
        return v;
    }
    let (x, y, z, w) = (q[0] / n, q[1] / n, q[2] / n, q[3] / n);
    let (vx, vy, vz) = (v[0], v[1], v[2]);
    let (cx, cy, cz) = (y * vz - z * vy, z * vx - x * vz, x * vy - y * vx);
    let (ccx, ccy, ccz) = (y * cz - z * cy, z * cx - x * cz, x * cy - y * cx);
    [
        vx + 2.0 * (w * cx + ccx),
        vy + 2.0 * (w * cy + ccy),
        vz + 2.0 * (w * cz + ccz),
    ]
}

/// A stored offset, from the end of the 16-byte file header.
fn place(bytes: &[u8], at: usize) -> Result<usize, Error> {
    let stored = usize::try_from(u64_at(bytes, at)?).map_err(|_| Error::Short { at })?;
    Ok(stored + 16)
}

/// A name at `at`, which runs to its zero byte inside a 32-byte slot.
fn name(bytes: &[u8], at: usize) -> Result<String, Error> {
    let slot = bytes.get(at..at + 32).ok_or(Error::Short { at })?;
    let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
    Ok(String::from_utf8_lossy(&slot[..end]).into_owned())
}

pub fn read(bytes: &[u8]) -> Result<Cloth, Error> {
    if bytes.get(..4) != Some(b"OLCB") {
        return Err(Error::BadMagic);
    }
    let version = u32_at(bytes, 4)?;
    if version != 3 {
        return Err(Error::Version(version));
    }
    let gravity = [
        f32_at(bytes, 0x10)?,
        f32_at(bytes, 0x14)?,
        f32_at(bytes, 0x18)?,
    ];
    let drag = f32_at(bytes, 0x24)?;
    let names = u32_at(bytes, 0x38)? as usize;
    let cloth = u32_at(bytes, 0x3C)? as usize;
    let strands = u32_at(bytes, 0x48)? as usize;
    let names_at = place(bytes, 0x58)?;
    let bones_at = place(bytes, 0x60)?;
    let body_raw = u64_at(bytes, 0x68)?;
    let body_at = (body_raw > 0).then(|| body_raw as usize + 16);
    let strands_at = place(bytes, 0x80)?;

    let mut list = Vec::with_capacity(names);
    for i in 0..names {
        list.push(name(bytes, names_at + i * 32)?);
    }

    let mut bones = Vec::with_capacity(cloth);
    for i in 0..cloth {
        let at = bones_at + i * 96;
        // The place and the direction are stored with all three axes turned
        // round from the mesh's own space; turn them back. A particle on the
        // model's centre line is the exception: it is stored as (height, 0,
        // depth) instead, which is how a skirt's middle and wrapper bones are
        // written. Its sideways offset is then no more than the zero it
        // carries.
        let (a, b, c) = (
            f32_at(bytes, at + 48)?,
            f32_at(bytes, at + 52)?,
            f32_at(bytes, at + 56)?,
        );
        // The zero a centre-line particle carries is not exact: the files
        // write about 4e-6 either side of it, where a real sideways offset
        // is at least a thousandth.
        // The stored place is in the cloth bone's own rest frame; turn it
        // back into the model's. A hair or a lekku stores no turn at all.
        let turn = turn_at(bytes, at + 32)?;
        let unturn = [-turn[0], -turn[1], -turn[2], turn[3]];
        let no_turn = turn[0].abs() < 1e-4 && turn[1].abs() < 1e-4 && turn[2].abs() < 1e-4;
        // A centre-line particle is written as (height, 0, depth) instead of
        // a negated place. A turned bone keeps its zero as a real sideways
        // offset: a cape's middle row sits on the centre line and its second
        // number is a true zero.
        let flat = if no_turn && b.abs() < 1e-3 {
            [0.0, a, c]
        } else {
            [-a, -b, -c]
        };
        let rest = turned(flat, unturn);
        let direction = turned(
            [
                -f32_at(bytes, at + 64)?,
                -f32_at(bytes, at + 68)?,
                -f32_at(bytes, at + 72)?,
            ],
            unturn,
        );
        let index = u32_at(bytes, at + 88)?;
        let parent = u32_at(bytes, at + 92)?;
        let bone = |index: u32| {
            list.get(index as usize)
                .cloned()
                .ok_or(Error::Bone { record: i, index })
        };
        let own = bone(index)?;
        let parent = list.get(parent as usize).cloned().ok_or(Error::Name {
            record: i,
            index: parent,
        })?;
        let (hold, pinned) = match body_at {
            Some(base) if base + (i + 1) * 36 <= bytes.len() => {
                let bat = base + i * 36;
                let w = f32_at(bytes, bat + 12)?;
                let flags = u32_at(bytes, bat + 16)?;
                (Some(w.clamp(0.0, 1.0)), (flags & 1) != 0)
            }
            _ => (None, false),
        };
        bones.push(Bone {
            name: own,
            parent,
            rest,
            direction,
            twist: f32_at(bytes, at + 76)?,
            link: u32_at(bytes, at + 80)? as i32,
            hold,
            pinned,
        });
    }

    let mut ties = Vec::with_capacity(strands);
    for i in 0..strands {
        let at = strands_at + i * 28;
        let root = u32_at(bytes, at)? as usize;
        let tip = u32_at(bytes, at + 4)? as usize;
        if root >= cloth || tip >= cloth {
            continue;
        }
        ties.push(Strand {
            root,
            tip,
            rest_length: f32_at(bytes, at + 8)?,
            stretch: f32_at(bytes, at + 12)?,
            stiffness: f32_at(bytes, at + 16)?,
        });
    }

    Ok(Cloth {
        gravity,
        drag,
        bones,
        strands: ties,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put_u64(b: &mut [u8], at: usize, v: u64) {
        b[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn put_f32(b: &mut [u8], at: usize, v: f32) {
        put_u32(b, at, v.to_bits());
    }

    fn put_name(b: &mut [u8], at: usize, name: &str) {
        b[at..at + name.len()].copy_from_slice(name.as_bytes());
    }

    /// One cloth bone, `newtonparticle_root`, hanging from `Head`, with a
    /// rest place of (0.1, -0.2, 0.3) as the file stores it.
    fn one_bone() -> Vec<u8> {
        let mut b = vec![0u8; 0x1A0];
        b[..4].copy_from_slice(b"OLCB");
        put_u32(&mut b, 4, 3);
        put_u32(&mut b, 8, 16);
        let size = (b.len() - 16) as u32;
        put_u32(&mut b, 0x0C, size);
        put_f32(&mut b, 0x14, -0.3);
        put_f32(&mut b, 0x24, 0.0002);
        put_u32(&mut b, 0x38, 2);
        put_u32(&mut b, 0x3C, 1);
        put_u32(&mut b, 0x40, 1);
        put_u64(&mut b, 0x58, 0xA0);
        put_u64(&mut b, 0x60, 0x100 - 16);
        put_name(&mut b, 0xB0, "newtonparticle_root");
        put_name(&mut b, 0xD0, "Head");
        // Record 0: rest place and direction are negated from the mesh.
        put_f32(&mut b, 0x100 + 48, -0.1);
        put_f32(&mut b, 0x100 + 52, 0.2);
        put_f32(&mut b, 0x100 + 56, -0.3);
        put_f32(&mut b, 0x100 + 64, -0.0);
        put_f32(&mut b, 0x100 + 68, 1.0);
        put_f32(&mut b, 0x100 + 72, -0.0);
        put_f32(&mut b, 0x100 + 76, -5.0);
        put_u32(&mut b, 0x100 + 80, 7);
        put_u32(&mut b, 0x100 + 88, 0);
        put_u32(&mut b, 0x100 + 92, 1);
        b
    }

    #[test]
    fn a_bone_names_its_parent_and_its_rest_place() {
        let c = read(&one_bone()).unwrap();
        assert_eq!(c.gravity, [0.0, -0.3, 0.0]);
        assert!((c.drag - 0.0002).abs() < 1e-9);
        assert_eq!(c.bones.len(), 1);
        let b = &c.bones[0];
        assert_eq!(b.name, "newtonparticle_root");
        assert_eq!(b.parent, "Head");
        // Stored (-0.1, 0.2, -0.3): read back as the mesh's own (0.1, -0.2, 0.3).
        assert!((b.rest[0] - 0.1).abs() < 1e-6, "{:?}", b.rest);
        assert!((b.rest[1] + 0.2).abs() < 1e-6, "{:?}", b.rest);
        assert!((b.rest[2] - 0.3).abs() < 1e-6, "{:?}", b.rest);
        assert!((b.direction[1] + 1.0).abs() < 1e-6, "{:?}", b.direction);
        assert_eq!(b.link, 7);
        assert_eq!(b.twist, -5.0);
        assert!(c.strands.is_empty());
    }

    /// A bone whose record stores a rest rotation, as a cape's do.
    fn turned_bone(turn: [f32; 4]) -> Vec<u8> {
        let mut b = one_bone();
        for (i, v) in turn.iter().enumerate() {
            put_f32(&mut b, 0x100 + 32 + i * 4, *v);
        }
        b
    }

    #[test]
    fn a_turned_bone_turns_its_place_back_into_the_model() {
        // A half turn about z: the stored (-0.1, 0.2, -0.3) is turned back
        // to the mesh's (-0.1, 0.2, 0.3), the way a cape's shoulders do.
        let b = turned_bone([0.0, 0.0, 1.0, 0.0]);
        let bone = read(&b).unwrap().bones.remove(0);
        assert!((bone.rest[0] + 0.1).abs() < 1e-6, "{:?}", bone.rest);
        assert!((bone.rest[1] - 0.2).abs() < 1e-6, "{:?}", bone.rest);
        assert!((bone.rest[2] - 0.3).abs() < 1e-6, "{:?}", bone.rest);
        // The direction is turned with the place: it pointed down the model
        // before the half turn and up after it.
        assert!(
            (bone.direction[1] - 1.0).abs() < 1e-6,
            "{:?}",
            bone.direction
        );
    }

    #[test]
    fn a_turned_bone_keeps_a_zero_sideways_offset() {
        // A cape's middle row sits on the centre line with a true zero, not
        // the skirt's (height, 0, depth) shorthand.
        let mut b = turned_bone([0.0, 0.0, 1.0, 0.0]);
        put_f32(&mut b, 0x100 + 48, 0.03);
        put_f32(&mut b, 0x100 + 52, 0.0);
        put_f32(&mut b, 0x100 + 56, -0.01);
        let bone = read(&b).unwrap().bones.remove(0);
        assert!((bone.rest[0] - 0.03).abs() < 1e-6, "{:?}", bone.rest);
        assert!(bone.rest[1].abs() < 1e-6, "{:?}", bone.rest);
        assert!((bone.rest[2] - 0.01).abs() < 1e-6, "{:?}", bone.rest);
    }

    #[test]
    fn a_particle_on_the_centre_line_reads_height_and_depth() {
        // Stored (0.03, 0, -0.01): a metre up the body and 0.1 m behind it,
        // with no sideways offset at all.
        let mut b = one_bone();
        put_f32(&mut b, 0x100 + 48, 0.03);
        put_f32(&mut b, 0x100 + 52, 0.0);
        put_f32(&mut b, 0x100 + 56, -0.01);
        let bone = read(&b).unwrap().bones.remove(0);
        assert_eq!(bone.rest, [0.0, 0.03, -0.01]);
    }

    #[test]
    fn a_file_that_is_not_cloth_is_refused() {
        assert_eq!(read(b"NOPE"), Err(Error::BadMagic));
        let mut b = one_bone();
        put_u32(&mut b, 4, 2);
        assert_eq!(read(&b), Err(Error::Version(2)));
    }

    #[test]
    fn a_record_that_names_a_bone_the_file_lacks_is_refused() {
        let mut b = one_bone();
        put_u32(&mut b, 0x100 + 88, 9);
        assert_eq!(
            read(&b),
            Err(Error::Bone {
                record: 0,
                index: 9
            })
        );
    }
}
