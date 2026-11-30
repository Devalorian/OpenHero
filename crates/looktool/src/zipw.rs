//! A zip, written by hand, holding the files uncompressed.
//!
//! A mod is a zip of a few hundred bytes per NPC: a manifest and one node
//! file each. Writing it here rather than through a zip crate keeps the
//! tool's dependencies to the ones the project already builds, and a stored
//! entry is what the format calls a file kept as it is, which is all a
//! handful of small files needs.

/// A zip being built.
#[derive(Default)]
pub struct Zip {
    entries: Vec<(String, Vec<u8>)>,
}

impl Zip {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file. Names are as they are stored, with `/` between folders.
    pub fn add(&mut self, name: impl Into<String>, data: Vec<u8>) {
        self.entries.push((name.into(), data));
    }

    /// The archive's bytes.
    pub fn bytes(self) -> Vec<u8> {
        // A date the DOS format can hold: 1980-01-01, the earliest it has.
        // A mod's files are read by their names, never by their dates.
        const DATE: u16 = (1 << 5) | 1;
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for (name, data) in &self.entries {
            let Some(offset) = u32::try_from(out.len()).ok() else {
                continue;
            };
            let crc = crc32(data);
            let size = data.len() as u32;
            let name_bytes = name.as_bytes();
            let name_len = name_bytes.len() as u16;
            // Local file header.
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
            out.extend_from_slice(&0u16.to_le_bytes()); // stored
            out.extend_from_slice(&0u16.to_le_bytes()); // time
            out.extend_from_slice(&DATE.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // no extra field
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(data);
            // Central directory entry.
            directory.extend_from_slice(b"PK\x01\x02");
            directory.extend_from_slice(&20u16.to_le_bytes()); // made by
            directory.extend_from_slice(&20u16.to_le_bytes()); // needed
            directory.extend_from_slice(&0x0800u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&DATE.to_le_bytes());
            directory.extend_from_slice(&crc.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(&size.to_le_bytes());
            directory.extend_from_slice(&name_len.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes()); // extra
            directory.extend_from_slice(&0u16.to_le_bytes()); // comment
            directory.extend_from_slice(&0u16.to_le_bytes()); // disk
            directory.extend_from_slice(&0u16.to_le_bytes()); // internal
            directory.extend_from_slice(&0u32.to_le_bytes()); // external
            directory.extend_from_slice(&offset.to_le_bytes());
            directory.extend_from_slice(name_bytes);
        }
        let directory_at = out.len() as u32;
        out.extend_from_slice(&directory);
        let count = self.entries.len() as u16;
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes()); // this disk
        out.extend_from_slice(&0u16.to_le_bytes()); // where it starts
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
        out.extend_from_slice(&directory_at.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // no comment
        out
    }
}

/// The usual CRC-32, as zip stores it.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zip_starts_with_a_local_header_and_ends_with_its_directory() {
        let mut zip = Zip::new();
        zip.add("settings.txt", b"replacenode npp.a b.node\r\n".to_vec());
        zip.add("b.node", vec![1, 2, 3]);
        let bytes = zip.bytes();
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert_eq!(&bytes[bytes.len() - 22..bytes.len() - 18], b"PK\x05\x06");
        let count = u16::from_le_bytes(
            bytes[bytes.len() - 14..bytes.len() - 12]
                .try_into()
                .unwrap(),
        );
        assert_eq!(count, 2);
        let name = b"settings.txt";
        assert!(bytes.windows(name.len()).any(|w| w == name));
    }

    #[test]
    fn the_checksum_is_the_usual_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
