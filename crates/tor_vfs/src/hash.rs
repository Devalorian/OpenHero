//! File-name hashing. A `.tor` archive stores no names, only a 64-bit hash
//! of each lower-cased path; names come back from a hash dictionary.
//!
//! The hash is Bob Jenkins' lookup3 `hashlittle2` (public domain), seeded
//! with zero. An entry's key is the second result (`b`) in the high half
//! and the first (`c`) in the low half, matching the file table's two words
//! (the word at +24 high, at +20 low).
//!
//! Verified against a real archive: `file_hash` of
//! `/resources/en-us/bnk2/cnv_qtr_1x2_event_imperial_announcer.acb` is the
//! key of an entry in `swtor_en-us_qtr_1.tor` whose contents name that
//! conversation's voice lines (see the test below).

/// Seed passed as both initial values.
pub const SEED: u32 = 0;

#[inline]
fn mix(a: &mut u32, b: &mut u32, c: &mut u32) {
    *a = a.wrapping_sub(*c);
    *a ^= c.rotate_left(4);
    *c = c.wrapping_add(*b);
    *b = b.wrapping_sub(*a);
    *b ^= a.rotate_left(6);
    *a = a.wrapping_add(*c);
    *c = c.wrapping_sub(*b);
    *c ^= b.rotate_left(8);
    *b = b.wrapping_add(*a);
    *a = a.wrapping_sub(*c);
    *a ^= c.rotate_left(16);
    *c = c.wrapping_add(*b);
    *b = b.wrapping_sub(*a);
    *b ^= a.rotate_left(19);
    *a = a.wrapping_add(*c);
    *c = c.wrapping_sub(*b);
    *c ^= b.rotate_left(4);
    *b = b.wrapping_add(*a);
}

#[inline]
fn finish(a: &mut u32, b: &mut u32, c: &mut u32) {
    *c ^= *b;
    *c = c.wrapping_sub(b.rotate_left(14));
    *a ^= *c;
    *a = a.wrapping_sub(c.rotate_left(11));
    *b ^= *a;
    *b = b.wrapping_sub(a.rotate_left(25));
    *c ^= *b;
    *c = c.wrapping_sub(b.rotate_left(16));
    *a ^= *c;
    *a = a.wrapping_sub(c.rotate_left(4));
    *b ^= *a;
    *b = b.wrapping_sub(a.rotate_left(14));
    *c ^= *b;
    *c = c.wrapping_sub(b.rotate_left(24));
}

/// lookup3 `hashlittle2`: returns `(pc, pb)` (primary, secondary).
pub fn hashlittle2(key: &[u8], pc: u32, pb: u32) -> (u32, u32) {
    let len = key.len() as u32;
    let mut a = 0xDEAD_BEEFu32.wrapping_add(len).wrapping_add(pc);
    let mut b = a;
    let mut c = a.wrapping_add(pb);
    if key.is_empty() {
        return (c, b);
    }
    let word = |k: &[u8]| {
        let mut w = [0u8; 4];
        w[..k.len()].copy_from_slice(k);
        u32::from_le_bytes(w)
    };
    let mut k = key;
    while k.len() > 12 {
        a = a.wrapping_add(word(&k[0..4]));
        b = b.wrapping_add(word(&k[4..8]));
        c = c.wrapping_add(word(&k[8..12]));
        mix(&mut a, &mut b, &mut c);
        k = &k[12..];
    }
    // Last 1..=12 bytes, zero-padded.
    let mut tail = [0u8; 12];
    tail[..k.len()].copy_from_slice(k);
    a = a.wrapping_add(word(&tail[0..4]));
    b = b.wrapping_add(word(&tail[4..8]));
    c = c.wrapping_add(word(&tail[8..12]));
    finish(&mut a, &mut b, &mut c);
    (c, b)
}

/// A path in the form the game's archives hash it: a leading slash,
/// forward slashes, lower case (`/resources/art/...`). The hash covers the
/// whole string, so `resources/art/x.mat` and `\resources\art\x.mat` would
/// otherwise miss a file the install has. A path already in that form is
/// returned unchanged.
pub fn game_path(path: &str) -> String {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    if path.starts_with('/') {
        path
    } else {
        format!("/{path}")
    }
}

/// Identity hasher for already-uniform 64-bit `lookup3` file hashes.
/// Eliminates SipHash-1-3 overhead across 800,000+ archive index entries.
#[derive(Default)]
pub struct IdentityU64Hasher(u64);

impl std::hash::Hasher for IdentityU64Hasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut buf = [0u8; 8];
        let len = bytes.len().min(8);
        buf[..len].copy_from_slice(&bytes[..len]);
        self.0 = u64::from_le_bytes(buf);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
}

/// A `HashMap<u64, V>` keyed by pre-hashed 64-bit archive hashes with no
/// redundant SipHash pass.
pub type U64Map<V> =
    std::collections::HashMap<u64, V, std::hash::BuildHasherDefault<IdentityU64Hasher>>;

/// The 64-bit key an archive entry is filed under: primary in the high half.
pub fn file_hash(path: &str) -> u64 {
    let bytes = path.as_bytes();
    if bytes.len() <= 512 {
        let mut buf = [0u8; 512];
        for (dst, &b) in buf[..bytes.len()].iter_mut().zip(bytes) {
            *dst = b.to_ascii_lowercase();
        }
        let (c, b) = hashlittle2(&buf[..bytes.len()], SEED, SEED);
        return ((b as u64) << 32) | c as u64;
    }
    let lower = path.to_ascii_lowercase();
    let (c, b) = hashlittle2(lower.as_bytes(), SEED, SEED);
    ((b as u64) << 32) | c as u64
}

/// Normalizes `path` (leading `/`, forward slashes, ASCII lowercase) and hashes
/// it without heap allocation for paths up to 512 bytes.
pub fn game_path_hash(path: &str) -> u64 {
    let bytes = path.as_bytes();
    let needs_slash = !matches!(bytes.first(), Some(b'/' | b'\\'));
    let len = bytes.len() + usize::from(needs_slash);
    if len <= 512 {
        let mut buf = [0u8; 512];
        let mut at = 0usize;
        if needs_slash {
            buf[0] = b'/';
            at = 1;
        }
        for &b in bytes {
            buf[at] = if b == b'\\' {
                b'/'
            } else {
                b.to_ascii_lowercase()
            };
            at += 1;
        }
        let (c, b) = hashlittle2(&buf[..at], SEED, SEED);
        return ((b as u64) << 32) | c as u64;
    }
    file_hash(&game_path(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Published lookup3 self-test vectors (hashlittle2 on "Four score and seven years ago").
    #[test]
    fn lookup3_vectors() {
        let s = b"Four score and seven years ago";
        assert_eq!(hashlittle2(s, 0, 0), (0x1777_0551, 0xce72_26e6));
        assert_eq!(hashlittle2(b"", 0, 0), (0xdead_beef, 0xdead_beef));
    }

    /// A key read from a real archive's file table (the 32-bit client's
    /// `swtor_en-us_qtr_1.tor`), whose entry lists this conversation's
    /// voice lines.
    #[test]
    fn a_path_is_put_in_the_form_the_game_hashes() {
        let game = "/resources/art/shaders/materials/x.mat";
        assert_eq!(game_path(game), game);
        assert_eq!(game_path("resources/art/shaders/materials/X.mat"), game);
        assert_eq!(
            game_path("\\resources\\art\\shaders\\materials\\x.mat"),
            game
        );
    }

    #[test]
    fn matches_the_game() {
        assert_eq!(
            file_hash("/resources/en-us/bnk2/cnv_qtr_1x2_event_imperial_announcer.acb"),
            0xe18c_c407_6d7d_1a04
        );
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(file_hash("/resources/A.stb"), file_hash("/resources/a.stb"));
    }
}
