//! Compiled HeroScript containers (`SCPT`) in `swtor_main_global_1.tor`.
//!
//! Each file holds a fixed header with the 64-bit `script_id` (`0xd000...`),
//! an encryption flag at `+0x18`, and the bytecode payload (encrypted when
//! the flag is non-zero).

use crate::gom::Error;

pub const MAGIC: &[u8; 4] = b"SCPT";
const HEADER_LEN: usize = 37;

/// Parsed `SCPT` header and payload slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Script<'a> {
    pub version_major: u16,
    pub version_minor: u16,
    pub script_id: u64,
    pub encrypted: bool,
    pub payload_len: u32,
    pub payload: &'a [u8],
}

/// Reads an `SCPT` header and returns its payload slice.
pub fn read(file: &[u8]) -> Result<Script<'_>, Error> {
    if file.get(..4) != Some(MAGIC) {
        return Err(Error::BadMagic("SCPT"));
    }
    if file.len() < HEADER_LEN {
        return Err(Error::Short { at: file.len() });
    }
    let version_major = u16::from_le_bytes(file[4..6].try_into().unwrap());
    let version_minor = u16::from_le_bytes(file[6..8].try_into().unwrap());
    let script_id = u64::from_le_bytes(file[16..24].try_into().unwrap());
    let encrypted = file[24] != 0;
    let payload_len = u32::from_le_bytes(file[33..37].try_into().unwrap());
    Ok(Script {
        version_major,
        version_minor,
        script_id,
        encrypted,
        payload_len,
        payload: &file[HEADER_LEN..],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_scpt_header() {
        let mut b = vec![0u8; 41];
        b[..4].copy_from_slice(MAGIC);
        b[4..6].copy_from_slice(&6u16.to_le_bytes());
        b[6..8].copy_from_slice(&5u16.to_le_bytes());
        b[16..24].copy_from_slice(&0xd000_0a2c_00ad_6235u64.to_le_bytes());
        b[24] = 1;
        b[33..37].copy_from_slice(&4u32.to_le_bytes());
        let s = read(&b).unwrap();
        assert_eq!(s.version_major, 6);
        assert_eq!(s.version_minor, 5);
        assert_eq!(s.script_id, 0xd000_0a2c_00ad_6235);
        assert!(s.encrypted);
        assert_eq!(s.payload_len, 4);
        assert_eq!(s.payload.len(), 4);
    }
}
