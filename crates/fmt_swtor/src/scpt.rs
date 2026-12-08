//! Compiled HeroScript containers (`SCPT`) in `swtor_main_global_1.tor`.
//!
//! Each file holds a 37-byte header (`magic`, `version_major`, `version_minor`,
//! `script_count`, `script_id`, 9-byte flags with XOR obfuscation flag at
//! offset 24, and `payload_len`), followed by a `JInputStream`-encoded payload
//! containing the string constant pool, external FNV-1a function hash table,
//! GOM metadata descriptors, AOT x86-64 machine code blob, and relocations.

use crate::gom::Error;

pub const MAGIC: &[u8; 4] = b"SCPT";
const HEADER_LEN: usize = 37;

/// Parsed `SCPT` header and raw payload slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Script<'a> {
    pub version_major: u16,
    pub version_minor: u16,
    pub script_count: u64,
    pub script_id: u64,
    pub encrypted: bool,
    pub payload_len: u32,
    pub payload: &'a [u8],
}

/// Decoded `SCPT` payload contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedScript {
    pub version_major: u16,
    pub version_minor: u16,
    pub script_count: u64,
    pub script_id: u64,
    pub encrypted: bool,
    pub payload_len: u32,
    pub strings: Vec<String>,
    pub function_hashes: Vec<u32>,
    pub gom_ids: Vec<u64>,
    pub code_offset: Option<usize>,
    pub code_len: usize,
    pub relocation_sites: usize,
}

/// Computes the 32-bit FNV-1a hash of an ASCII name uppercased, matching
/// HeroScript external function hashes.
pub fn fnv1a_upper(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in name.as_bytes() {
        h ^= b.to_ascii_uppercase() as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// De-obfuscates an `SCPT` payload in place when `encrypted` is true:
/// `payload[i] ^= (0x43 + i * 0x0b) & 0xff`.
pub fn decode_payload_bytes(payload: &[u8], encrypted: bool) -> Vec<u8> {
    if !encrypted {
        return payload.to_vec();
    }
    payload
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ ((0x43usize.wrapping_add(i.wrapping_mul(0x0b))) & 0xff) as u8)
        .collect()
}

/// Reads one HeroEngine `JInputStream` big-endian varint at `*pos`.
///
/// Tag layout: `< 0xc0` = literal 1-byte value, `0xc9` = `u16` BE,
/// `0xca` = `u24` BE, `0xcb` = `u32` BE, `0xcf` = `u64` BE.
pub fn read_jvarint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let tag = *buf.get(*pos)?;
    *pos += 1;
    if tag < 0xc0 {
        return Some(tag as u64);
    }
    match tag {
        0xc9 => {
            let s = buf.get(*pos..*pos + 2)?;
            *pos += 2;
            Some(u16::from_be_bytes([s[0], s[1]]) as u64)
        }
        0xca => {
            let s = buf.get(*pos..*pos + 3)?;
            *pos += 3;
            Some(((s[0] as u64) << 16) | ((s[1] as u64) << 8) | (s[2] as u64))
        }
        0xcb => {
            let s = buf.get(*pos..*pos + 4)?;
            *pos += 4;
            Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as u64)
        }
        0xcf => {
            let s = buf.get(*pos..*pos + 8)?;
            *pos += 8;
            Some(u64::from_be_bytes([
                s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            ]))
        }
        _ => None,
    }
}

/// Reads an `SCPT` header and returns its raw payload slice.
pub fn read(file: &[u8]) -> Result<Script<'_>, Error> {
    if file.get(..4) != Some(MAGIC) {
        return Err(Error::BadMagic("SCPT"));
    }
    if file.len() < HEADER_LEN {
        return Err(Error::Short { at: file.len() });
    }
    let version_major = u16::from_le_bytes(file[4..6].try_into().unwrap());
    let version_minor = u16::from_le_bytes(file[6..8].try_into().unwrap());
    let script_count = u64::from_le_bytes(file[8..16].try_into().unwrap());
    let script_id = u64::from_le_bytes(file[16..24].try_into().unwrap());
    let encrypted = file[24] != 0;
    let payload_len = u32::from_le_bytes(file[33..37].try_into().unwrap());
    let raw_payload = &file[HEADER_LEN..];
    let payload = if (payload_len as usize) <= raw_payload.len() {
        &raw_payload[..payload_len as usize]
    } else {
        raw_payload
    };
    Ok(Script {
        version_major,
        version_minor,
        script_count,
        script_id,
        encrypted,
        payload_len,
        payload,
    })
}

/// Decodes an `SCPT` file into its string constant pool, external FNV-1a
/// function hashes, GOM metadata IDs, and AOT native code blob summary.
pub fn decode(file: &[u8]) -> Result<DecodedScript, Error> {
    let hdr = read(file)?;
    let plain = decode_payload_bytes(hdr.payload, hdr.encrypted);
    let mut pos = 0usize;

    // 1. String constant pool: `<count>` followed by `<len><bytes>`.
    let mut strings = Vec::new();
    if let Some(str_count) = read_jvarint(&plain, &mut pos) {
        let count = (str_count as usize).min(65_536);
        let saved = pos;
        let mut ok = true;
        for _ in 0..count {
            let Some(len) = read_jvarint(&plain, &mut pos) else {
                ok = false;
                break;
            };
            let len = len as usize;
            let Some(slice) = plain.get(pos..pos + len) else {
                ok = false;
                break;
            };
            pos += len;
            strings.push(String::from_utf8_lossy(slice).into_owned());
        }
        if !ok {
            strings.clear();
            pos = saved;
        }
    }

    // 2. External FNV-1a function hash table: `<count>` followed by `u32` entries.
    let mut function_hashes = Vec::new();
    let hash_saved = pos;
    if let Some(fn_count) = read_jvarint(&plain, &mut pos) {
        let count = (fn_count as usize).min(32_768);
        let mut ok = true;
        for _ in 0..count {
            let Some(h) = read_jvarint(&plain, &mut pos) else {
                ok = false;
                break;
            };
            if h <= u32::MAX as u64 {
                function_hashes.push(h as u32);
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            function_hashes.clear();
            pos = hash_saved;
        }
    }

    // 3. Scan for `0xcf <u64 BE>` GOM field/class/script IDs in the remaining payload.
    let mut gom_ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut i = pos;
    while i + 9 <= plain.len() {
        if plain[i] == 0xcf {
            let id = u64::from_be_bytes(plain[i + 1..i + 9].try_into().unwrap());
            // GOM node/field/class IDs occupy the upper 16-bit namespace tags (0x4000.. / 0xd000.. / 0x0000_0011..).
            if id >= 0x0000_0001_0000_0000 && seen.insert(id) {
                gom_ids.push(id);
            }
            i += 9;
        } else {
            i += 1;
        }
    }

    // 4. Locate AOT x86-64 machine code prologues and `movabs reg, 0; call reg` relocation sites.
    let code_offset = plain
        .windows(4)
        .position(|w| w == [0x55, 0x48, 0x89, 0xe5])
        .or_else(|| {
            plain
                .windows(9)
                .position(|w| w == [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x53])
        });
    let mut relocation_sites = 0usize;
    let code_len = if let Some(start) = code_offset {
        let tail = &plain[start..];
        // Count `48 b8 00..00 ff d0` (`movabs rax, 0; call rax`) or `49 b8..bf 00..00 41 ff d0..d7`.
        let mut k = 0usize;
        while k + 12 <= tail.len() {
            let is_movabs_zero_rax = tail[k] == 0x48
                && (0xb8..=0xbf).contains(&tail[k + 1])
                && tail[k + 2..k + 10] == [0; 8]
                && tail[k + 10] == 0xff
                && (0xd0..=0xd7).contains(&tail[k + 11]);
            let is_movabs_zero_r8 = k + 13 <= tail.len()
                && tail[k] == 0x49
                && (0xb8..=0xbf).contains(&tail[k + 1])
                && tail[k + 2..k + 10] == [0; 8]
                && tail[k + 10] == 0x41
                && tail[k + 11] == 0xff
                && (0xd0..=0xd7).contains(&tail[k + 12]);
            if is_movabs_zero_rax {
                relocation_sites += 1;
                k += 12;
            } else if is_movabs_zero_r8 {
                relocation_sites += 1;
                k += 13;
            } else {
                k += 1;
            }
        }
        tail.len()
    } else {
        0
    };

    Ok(DecodedScript {
        version_major: hdr.version_major,
        version_minor: hdr.version_minor,
        script_count: hdr.script_count,
        script_id: hdr.script_id,
        encrypted: hdr.encrypted,
        payload_len: hdr.payload_len,
        strings,
        function_hashes,
        gom_ids,
        code_offset,
        code_len,
        relocation_sites,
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
        b[8..16].copy_from_slice(&1u64.to_le_bytes());
        b[16..24].copy_from_slice(&0xd000_0a2c_00ad_6235u64.to_le_bytes());
        b[24] = 1;
        b[33..37].copy_from_slice(&4u32.to_le_bytes());
        let s = read(&b).unwrap();
        assert_eq!(s.version_major, 6);
        assert_eq!(s.version_minor, 5);
        assert_eq!(s.script_count, 1);
        assert_eq!(s.script_id, 0xd000_0a2c_00ad_6235);
        assert!(s.encrypted);
        assert_eq!(s.payload_len, 4);
        assert_eq!(s.payload.len(), 4);
    }

    #[test]
    fn fnv1a_upper_matches_known_heroscript_hash() {
        assert_eq!(fnv1a_upper("StartCameraShake"), 0xf8b2_0fb6);
    }

    #[test]
    fn decodes_encrypted_scpt_payload_strings_hashes_gom_and_code() {
        let mut plain = Vec::new();
        // String pool: 2 strings ("Missing return.", "StartCameraShake")
        plain.push(2);
        let s0 = b"Missing return.";
        plain.push(s0.len() as u8);
        plain.extend_from_slice(s0);
        let s1 = b"StartCameraShake";
        plain.push(s1.len() as u8);
        plain.extend_from_slice(s1);
        // Function hash table: 1 entry (0xf8b20fb6)
        plain.push(1);
        plain.push(0xcb);
        plain.extend_from_slice(&0xf8b2_0fb6u32.to_be_bytes());
        // GOM metadata record: 0xd1 + 0xcf <u64 BE>
        plain.push(0xd1);
        plain.push(0xcf);
        plain.extend_from_slice(&0x4000_0006_efa6_aec8u64.to_be_bytes());
        // AOT x86-64 prologue + one `movabs rax, 0; call rax` site
        plain.extend_from_slice(&[0x55, 0x48, 0x89, 0xe5]);
        plain.extend_from_slice(&[0x48, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd0]);

        // Encrypt payload with `(0x43 + i * 0x0b) & 0xff`.
        let enc = decode_payload_bytes(&plain, true);
        let mut file = vec![0u8; HEADER_LEN];
        file[..4].copy_from_slice(MAGIC);
        file[4..6].copy_from_slice(&6u16.to_le_bytes());
        file[6..8].copy_from_slice(&5u16.to_le_bytes());
        file[8..16].copy_from_slice(&1u64.to_le_bytes());
        file[16..24].copy_from_slice(&0xd000_f534_bd0c_832du64.to_le_bytes());
        file[24] = 1;
        file[33..37].copy_from_slice(&(enc.len() as u32).to_le_bytes());
        file.extend_from_slice(&enc);

        let dec = decode(&file).unwrap();
        assert_eq!(dec.script_id, 0xd000_f534_bd0c_832d);
        assert_eq!(dec.strings, vec!["Missing return.", "StartCameraShake"]);
        assert_eq!(dec.function_hashes, vec![0xf8b2_0fb6]);
        assert_eq!(dec.gom_ids, vec![0x4000_0006_efa6_aec8]);
        assert!(dec.code_offset.is_some());
        assert_eq!(dec.relocation_sites, 1);
    }
}
