//! A cache of the archives' file tables.
//!
//! Opening the install reads every archive's table, which on a full install
//! is 800,000 entries and takes tens of seconds. The entries only change
//! when the game patches an archive, so their parse is saved beside the
//! player's other caches and reused while each archive keeps its size and
//! modification time.
//!
//! The cache is never trusted over the files. Every archive it holds is
//! checked against the file on disk first, and a single mismatch throws the
//! whole cache away and parses again. A corrupt or truncated cache reads as
//! a miss, never as an error.
//!
//! Set `OPENHERO_NO_CACHE=1` to skip it entirely, and `OPENHERO_CACHE` to
//! put it somewhere else.

use crate::myp;
use std::path::{Path, PathBuf};

/// Bumped whenever the record layout below changes.
const MAGIC: &[u8; 8] = b"OHIDXC01";

/// What reading one archive came to.
#[derive(Debug, Clone)]
pub enum Record {
    Read {
        rel: String,
        len: u64,
        modified: u64,
        version: u32,
        bom: u32,
        /// The fingerprint of the entry table, as `Archive` keeps it.
        tables: u64,
        entries: Vec<myp::Entry>,
    },
    /// A table that points past the end of its archive. The launcher was
    /// interrupted, or is patching the file now.
    Incomplete {
        rel: String,
        len: u64,
        modified: u64,
        short_by: u64,
    },
    /// An archive that could not be mapped or parsed at all.
    Unreadable {
        rel: String,
        len: u64,
        modified: u64,
        error: String,
    },
}

impl Record {
    pub fn rel(&self) -> &str {
        match self {
            Record::Read { rel, .. }
            | Record::Incomplete { rel, .. }
            | Record::Unreadable { rel, .. } => rel,
        }
    }

    /// The size and modification time the record was made from.
    pub fn stamp(&self) -> (u64, u64) {
        match self {
            Record::Read { len, modified, .. }
            | Record::Incomplete { len, modified, .. }
            | Record::Unreadable { len, modified, .. } => (*len, *modified),
        }
    }
}

/// Where the cache lives. `OPENHERO_CACHE` wins, then the platform's cache
/// folder, and `None` when there is no home to put it in.
pub fn dir() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("OPENHERO_CACHE") {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| home.clone())
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(".cache")))
    }?;
    Some(base.join("OpenHero"))
}

fn file(root: &Path) -> Option<PathBuf> {
    let dir = dir()?;
    let key = crate::fnv(0xcbf2_9ce4_8422_2325, root.to_string_lossy().as_bytes());
    Some(dir.join(format!("index-{key:016x}.bin")))
}

fn stat(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some((meta.len(), modified))
}

/// Reads one archive and describes it. The mapping is dropped here; the
/// caller maps the file again for the archives that read, which is cheap.
pub fn parse(root: &Path, path: &Path) -> Record {
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let Some((len, modified)) = stat(path) else {
        return Record::Unreadable {
            rel,
            len: 0,
            modified: 0,
            error: "cannot stat the archive".into(),
        };
    };
    let map = match myp::map(path) {
        Ok(m) => m,
        Err(e) => {
            return Record::Unreadable {
                rel,
                len,
                modified,
                error: e.to_string(),
            };
        }
    };
    let (header, entries) = match myp::open(&map) {
        Ok(v) => v,
        Err(e) => {
            return Record::Unreadable {
                rel,
                len,
                modified,
                error: e.to_string(),
            };
        }
    };
    let end = entries
        .iter()
        .map(|e| e.offset + e.header_size as u64 + e.stored_size as u64)
        .max()
        .unwrap_or(0);
    if end > map.len() as u64 {
        return Record::Incomplete {
            rel,
            len,
            modified,
            short_by: end - map.len() as u64,
        };
    }
    let mut tables = crate::fnv(0xcbf2_9ce4_8422_2325, &map[..map.len().min(64)]);
    for e in &entries {
        tables = crate::fnv(tables, &e.hash.to_le_bytes());
        tables = crate::fnv(tables, &e.crc.to_le_bytes());
    }
    Record::Read {
        rel,
        len,
        modified,
        version: header.version,
        bom: header.bom,
        tables,
        entries,
    }
}

/// The cached records for these paths, or `None` when the cache is off,
/// missing, unreadable, or made from different files.
pub fn load(root: &Path, paths: &[PathBuf]) -> Option<Vec<Record>> {
    if std::env::var_os("OPENHERO_NO_CACHE").is_some() {
        return None;
    }
    let text = std::fs::read(file(root)?).ok()?;
    let mut r = Reader(&text);
    if r.take(8)? != MAGIC {
        return None;
    }
    if r.text()? != root.to_string_lossy() {
        return None;
    }
    let count = r.u32()? as usize;
    // One record per archive, and never a huge allocation from a bad count.
    if count != paths.len() || count > 100_000 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for path in paths {
        let record = r.record()?;
        let relative = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
        if record.rel().replace('/', std::path::MAIN_SEPARATOR_STR) != relative.as_ref() {
            return None;
        }
        // The one thing that matters: the file is the one the record was
        // made from.
        if stat(path)? != record.stamp() {
            return None;
        }
        out.push(record);
    }
    Some(out)
}

/// Writes the records for the next run. Best effort: a read-only cache
/// folder is not a reason to fail a command.
pub fn save(root: &Path, records: &[Record]) {
    if std::env::var_os("OPENHERO_NO_CACHE").is_some() {
        return;
    }
    let Some(path) = file(root) else { return };
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut out: Vec<u8> = Vec::with_capacity(64 + records.len() * 4096);
    out.extend_from_slice(MAGIC);
    put_text(&mut out, &root.to_string_lossy());
    put_u32(&mut out, records.len() as u32);
    for r in records {
        put_text(&mut out, r.rel());
        let (len, modified) = r.stamp();
        put_u64(&mut out, len);
        put_u64(&mut out, modified);
        match r {
            Record::Read {
                version,
                bom,
                tables,
                entries,
                ..
            } => {
                out.push(0);
                put_u32(&mut out, *version);
                put_u32(&mut out, *bom);
                put_u64(&mut out, *tables);
                put_u32(&mut out, entries.len() as u32);
                for e in entries {
                    put_u64(&mut out, e.hash);
                    put_u64(&mut out, e.offset);
                    put_u32(&mut out, e.header_size);
                    put_u32(&mut out, e.stored_size);
                    put_u32(&mut out, e.size);
                    put_u32(&mut out, e.crc);
                    put_u16(&mut out, e.compression.code());
                }
            }
            Record::Incomplete { short_by, .. } => {
                out.push(1);
                put_u64(&mut out, *short_by);
            }
            Record::Unreadable { error, .. } => {
                out.push(2);
                put_text(&mut out, error);
            }
        }
    }
    // Written beside the real file and renamed, so a command killed
    // mid-write leaves the old cache intact.
    let tmp = path.with_extension(format!("bin.{}", std::process::id()));
    if std::fs::write(&tmp, &out).is_err() {
        return;
    }
    let _ = std::fs::rename(&tmp, &path);
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_text(out: &mut Vec<u8>, s: &str) {
    put_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

/// A reader that returns `None` at the first short count, so a truncated
/// cache is a miss rather than a panic.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn record(&mut self) -> Option<Record> {
        let rel = self.text()?;
        let len = self.u64()?;
        let modified = self.u64()?;
        match self.take(1)?[0] {
            0 => {
                let version = self.u32()?;
                let bom = self.u32()?;
                let tables = self.u64()?;
                let n = self.u32()? as usize;
                let mut entries = Vec::with_capacity(n.min(1 << 20));
                for _ in 0..n {
                    entries.push(myp::Entry {
                        hash: self.u64()?,
                        offset: self.u64()?,
                        header_size: self.u32()?,
                        stored_size: self.u32()?,
                        size: self.u32()?,
                        crc: self.u32()?,
                        compression: match self.u16()? {
                            0 => myp::Compression::Stored,
                            1 => myp::Compression::Zlib,
                            n => myp::Compression::Other(n),
                        },
                    });
                }
                Some(Record::Read {
                    rel,
                    len,
                    modified,
                    version,
                    bom,
                    tables,
                    entries,
                })
            }
            1 => Some(Record::Incomplete {
                rel,
                len,
                modified,
                short_by: self.u64()?,
            }),
            2 => Some(Record::Unreadable {
                rel,
                len,
                modified,
                error: self.text()?,
            }),
            _ => None,
        }
    }
}
