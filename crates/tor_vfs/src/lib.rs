//! A SWTOR install as one read-only file system, read in place.
//!
//! - **Nothing is extracted.** Each `.tor` is memory-mapped. Opening an
//!   install reads only the archives' file tables. A stored file is handed
//!   out as a slice of the map (no copy); a compressed one is inflated in
//!   memory when asked for, that file alone, and never written to disk.
//! - **Update-aware.** Every archive has a fingerprint, so a game patch is
//!   seen at start-up (`changes_since`) and anything cached from the old
//!   files (converted models, shader caches) is keyed by content, not by
//!   where an entry sat in an archive (`ContentKey`).
//!
//! - **Override folder for mods** (as KOTOR's `Override`): a loose file
//!   there wins over every archive. It lives in OpenHero's own data folder,
//!   never inside the game's install, which stays read-only. See `overrides`.
//!
//! Modelled on kjk's `vfs` crate: find the install, index archives, resolve.

pub mod hash;
pub mod known;
pub mod myp;
pub mod overrides;

use memmap2::Mmap;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

/// Where a hash lives.
#[derive(Debug, Clone)]
pub struct Located {
    pub archive: usize,
    pub entry: myp::Entry,
}

/// What an entry holds, independent of which archive or offset it is at.
/// Key derived caches by this: a patch that only moves files keeps them,
/// and one that changes a file invalidates exactly that file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentKey {
    pub hash: u64,
    pub crc: u32,
    pub size: u32,
}

impl Located {
    pub fn content_key(&self) -> ContentKey {
        ContentKey {
            hash: self.entry.hash,
            crc: self.entry.crc,
            size: self.entry.size,
        }
    }
}

/// An archive's identity on disk: changes whenever the game patches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint {
    pub len: u64,
    pub modified: u64,
    pub tables: u64,
}

/// Something about the install this reader has not been checked against.
/// Reported, never fatal, so an update degrades instead of breaking.
#[derive(Debug, Clone)]
pub enum Notice {
    UnknownArchiveVersion {
        archive: PathBuf,
        version: u32,
    },
    Unreadable {
        archive: PathBuf,
        error: String,
    },
    /// An archive whose file table points past its end: the launcher was
    /// interrupted, or is patching it now. Skipped: finish the patch (with
    /// OpenHero closed) and start again.
    Incomplete {
        archive: PathBuf,
        short_by: u64,
    },
    /// A flat override file whose name matches several game files: move it
    /// into the folders of the one it replaces.
    OverrideAmbiguous {
        file: PathBuf,
        candidates: Vec<String>,
    },
    /// A flat override file that matches no known game file (or no hash
    /// dictionary is loaded yet). It is ignored.
    OverrideUnmatched {
        file: PathBuf,
    },
}

pub struct Archive {
    pub path: PathBuf,
    pub name: String,
    pub fingerprint: Fingerprint,
    pub header: myp::Header,
    map: Mmap,
}

pub struct Install {
    pub root: PathBuf,
    pub archives: Vec<Archive>,
    pub notices: Vec<Notice>,
    index: HashMap<u64, Located>,
    names: HashMap<u64, String>,
    /// The mod folder, if any, and what it replaces (by name hash).
    pub override_dir: Option<PathBuf>,
    overrides: HashMap<u64, overrides::Loose>,
    override_notices: Vec<Notice>,
}

/// FNV-1a: stable across Rust versions and platforms, unlike std's hasher.
fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

impl Install {
    /// The install named by `OPENHERO_GAME_DIR` (or the older `SWTOR_DIR`),
    /// else the usual Steam / EA folders.
    pub fn find() -> Option<PathBuf> {
        for var in ["OPENHERO_GAME_DIR", "SWTOR_DIR"] {
            if let Ok(p) = std::env::var(var) {
                return Some(PathBuf::from(p));
            }
        }
        let home = std::env::var("HOME").unwrap_or_default();
        [
            r"C:\Program Files (x86)\Steam\steamapps\common\Star Wars - The Old Republic",
            r"C:\Program Files\EA Games\Star Wars The Old Republic",
            r"C:\Program Files (x86)\Electronic Arts\BioWare\Star Wars - The Old Republic",
            &format!("{home}/.steam/steam/steamapps/common/Star Wars - The Old Republic"),
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.join("Assets").is_dir())
    }

    /// Maps every `.tor` in `root/Assets` and reads their file tables.
    /// When two archives hold the same name, the later one (by file name)
    /// wins; confirm against the game's own order.
    pub fn open(root: &Path) -> std::io::Result<Self> {
        // Most archives are in Assets; the client keeps a few of its own
        // (main_gfx_1.tor, for one) in swtor/retailclient.
        let mut paths = vec![];
        for dir in ["Assets", "swtor/retailclient"] {
            let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
                continue;
            };
            paths.extend(
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("tor"))),
            );
        }
        if paths.is_empty() && !root.join("Assets").is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{}: no Assets folder", root.display()),
            ));
        }
        paths.sort();
        let mut me = Install {
            root: root.into(),
            archives: vec![],
            notices: vec![],
            index: HashMap::new(),
            names: HashMap::new(),
            override_dir: overrides::default_dir(),
            overrides: HashMap::new(),
            override_notices: vec![],
        };
        for p in paths {
            match Self::map(&p) {
                Ok((archive, entries)) => {
                    if !myp::KNOWN_VERSIONS.contains(&archive.header.version) {
                        me.notices.push(Notice::UnknownArchiveVersion {
                            archive: p.clone(),
                            version: archive.header.version,
                        });
                    }
                    let i = me.archives.len();
                    for entry in entries {
                        me.index.insert(entry.hash, Located { archive: i, entry });
                    }
                    me.archives.push(archive);
                }
                Err(MapError::Incomplete(short_by)) => me.notices.push(Notice::Incomplete {
                    archive: p,
                    short_by,
                }),
                Err(MapError::Other(error)) => {
                    me.notices.push(Notice::Unreadable { archive: p, error })
                }
            }
        }
        me.rescan_overrides();
        Ok(me)
    }

    /// Uses `dir` as the mod folder (or none), and scans it.
    pub fn set_override_dir(&mut self, dir: Option<PathBuf>) {
        self.override_dir = dir;
        self.rescan_overrides();
    }

    /// Reads the mod folder again: after a player adds or removes mods, or
    /// after loading names (flat files are matched by name). Cheap enough
    /// to call whenever the folder changes.
    pub fn rescan_overrides(&mut self) {
        self.notices.retain(|n| {
            !matches!(
                n,
                Notice::OverrideAmbiguous { .. } | Notice::OverrideUnmatched { .. }
            )
        });
        let (map, notices) = match &self.override_dir {
            Some(d) => overrides::scan(d, &self.names),
            None => (HashMap::new(), vec![]),
        };
        self.overrides = map;
        self.override_notices = notices.clone();
        self.notices.extend(notices);
    }

    /// Every file the mod folder replaces or adds: (hash, the loose file).
    pub fn overridden(&self) -> impl Iterator<Item = (&u64, &overrides::Loose)> {
        self.overrides.iter()
    }

    /// What a hash holds, from the mod folder if a mod replaces it. Key
    /// caches by this, so removing a mod brings the original back.
    pub fn content_key(&self, h: u64) -> Option<ContentKey> {
        if let Some(o) = self.overrides.get(&h) {
            return Some(ContentKey {
                hash: h,
                crc: o.checksum,
                size: o.size,
            });
        }
        self.index.get(&h).map(Located::content_key)
    }

    fn map(p: &Path) -> Result<(Archive, Vec<myp::Entry>), MapError> {
        let other = |e: &dyn std::fmt::Display| MapError::Other(e.to_string());
        let file = File::open(p).map_err(|e| other(&e))?;
        let meta = file.metadata().map_err(|e| other(&e))?;
        // SAFETY: the map is read-only. Another program changing the file
        // while it is mapped is what could make a read fault:
        // - Windows refuses to shrink or replace a mapped file, so the
        //   launcher's patch fails rather than us (close OpenHero to patch).
        // - Unix lets it; `changed_on_disk` is how the game notices and
        //   stops reading before it touches a shortened file.
        // An archive cut short before we open it is caught below.
        let map = unsafe { Mmap::map(&file) }.map_err(|e| other(&e))?;
        let (header, entries) = myp::open(&map).map_err(|e| other(&e))?;
        let end = entries
            .iter()
            .map(|e| e.offset + e.header_size as u64 + e.stored_size as u64)
            .max()
            .unwrap_or(0);
        if end > map.len() as u64 {
            return Err(MapError::Incomplete(end - map.len() as u64));
        }
        let mut tables = fnv(0xcbf2_9ce4_8422_2325, &map[..map.len().min(64)]);
        for e in &entries {
            tables = fnv(tables, &e.hash.to_le_bytes());
            tables = fnv(tables, &e.crc.to_le_bytes());
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let fingerprint = Fingerprint {
            len: meta.len(),
            modified,
            tables,
        };
        Ok((
            Archive {
                path: p.into(),
                name,
                fingerprint,
                header,
                map,
            },
            entries,
        ))
    }

    /// Archives whose size or modification time changed since they were
    /// opened: the launcher is patching. The game should check this before
    /// loading an area and every few seconds, and if anything is listed,
    /// stop reading those archives and ask the player to restart.
    pub fn changed_on_disk(&self) -> Vec<&Path> {
        self.archives
            .iter()
            .filter(|a| {
                let Ok(meta) = std::fs::metadata(&a.path) else {
                    return true;
                };
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                meta.len() != a.fingerprint.len || modified != a.fingerprint.modified
            })
            .map(|a| a.path.as_path())
            .collect()
    }

    /// Archives added, removed or changed since a saved manifest
    /// (`manifest()` from an earlier run). Empty means nothing patched.
    pub fn changes_since(&self, old: &str) -> Vec<String> {
        let parse = |t: &str| -> HashMap<String, String> {
            t.lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        let (before, now) = (parse(old), parse(&self.manifest()));
        let mut out: Vec<String> = now
            .iter()
            .filter_map(|(name, f)| match before.get(name) {
                None => Some(format!("added {name}")),
                Some(g) if g != f => Some(format!("changed {name}")),
                _ => None,
            })
            .collect();
        out.extend(
            before
                .keys()
                .filter(|n| !now.contains_key(*n))
                .map(|n| format!("removed {n}")),
        );
        out.sort();
        out
    }

    /// One line per archive (and one for the mod folder, if it holds
    /// anything): name, tab, fingerprint. Save it after a run.
    pub fn manifest(&self) -> String {
        let mut out: String = self
            .archives
            .iter()
            .map(|a| format!("{}\t{}\n", a.name, fingerprint_text(&a.fingerprint)))
            .collect();
        // Mods change what the game reads too: co-op peers and caches must see it.
        if !self.overrides.is_empty() {
            out += &format!(
                "override\t{:016x}\n",
                overrides::fingerprint(&self.overrides)
            );
        }
        out
    }

    /// Loads a hash dictionary: one path per line (a `#` line is a comment).
    /// The common community format is `ph#sh#path#crc`; both are accepted.
    /// Names are only ever looked up by hash, so a dictionary from an older
    /// patch still names every file that kept its path.
    pub fn load_names(&mut self, text: &str) -> usize {
        let mut n = 0;
        for line in text.lines() {
            let path = match line.split('#').collect::<Vec<_>>().as_slice() {
                [_, _, path, ..] => *path,
                [path] if !path.is_empty() => *path,
                _ => continue,
            };
            self.names.insert(hash::file_hash(path), path.to_string());
            n += 1;
        }
        self.rescan_overrides();
        n
    }

    /// Hashes in the archives that no loaded name accounts for: what a new
    /// patch added, or what the dictionary is missing.
    pub fn unnamed(&self) -> impl Iterator<Item = u64> + '_ {
        self.index
            .keys()
            .copied()
            .filter(|h| !self.names.contains_key(h))
    }

    /// Files in the game's archives (mods that only add files not counted).
    pub fn len(&self) -> usize {
        self.index.len()
    }
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }
    pub fn name(&self, h: u64) -> Option<&str> {
        self.names.get(&h).map(|s| s.as_str())
    }
    pub fn archive_path(&self, i: usize) -> &Path {
        &self.archives[i].path
    }
    pub fn iter(&self) -> impl Iterator<Item = (&u64, &Located)> {
        self.index.iter()
    }
    pub fn locate(&self, path: &str) -> Option<&Located> {
        self.index.get(&hash::file_hash(path))
    }

    /// A file's contents: the mod folder's copy if there is one, else the
    /// archives', read in place.
    pub fn read_hash(&self, h: u64) -> Option<Result<Cow<'_, [u8]>, myp::Error>> {
        if let Some(o) = self.overrides.get(&h) {
            return Some(o.read().map(Cow::Owned));
        }
        let l = self.index.get(&h)?;
        Some(myp::read(&self.archives[l.archive].map, &l.entry))
    }
    pub fn read(&self, path: &str) -> Option<Result<Cow<'_, [u8]>, myp::Error>> {
        self.read_hash(hash::file_hash(path))
    }
    /// The first `n` bytes of a file by hash (the mod folder's copy first).
    pub fn read_hash_prefix(&self, h: u64, n: usize) -> Option<Result<Cow<'_, [u8]>, myp::Error>> {
        if let Some(o) = self.overrides.get(&h) {
            return Some(o.read().map(|mut v| {
                v.truncate(n);
                Cow::Owned(v)
            }));
        }
        let l = self.index.get(&h)?;
        Some(myp::read_prefix(&self.archives[l.archive].map, &l.entry, n))
    }

    /// The first `n` bytes only: for checking a file's magic and version.
    pub fn read_prefix(&self, path: &str, n: usize) -> Option<Result<Cow<'_, [u8]>, myp::Error>> {
        let h = hash::file_hash(path);
        if let Some(o) = self.overrides.get(&h) {
            return Some(o.read().map(|mut v| {
                v.truncate(n);
                Cow::Owned(v)
            }));
        }
        let l = self.index.get(&h)?;
        Some(myp::read_prefix(&self.archives[l.archive].map, &l.entry, n))
    }
}

enum MapError {
    Incomplete(u64),
    Other(String),
}

fn fingerprint_text(f: &Fingerprint) -> String {
    format!("{}:{}:{:016x}", f.len, f.modified, f.tables)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn install(files: &[(&str, &[u8], bool)]) -> (tempdir::Dir, Install) {
        let dir = tempdir::Dir::new();
        std::fs::create_dir_all(dir.0.join("Assets")).unwrap();
        let built: Vec<_> = files
            .iter()
            .map(|(p, d, z)| (hash::file_hash(p), *d, *z))
            .collect();
        std::fs::write(dir.0.join("Assets/main_test_1.tor"), myp::build(&built)).unwrap();
        let mut i = Install::open(&dir.0).unwrap();
        i.set_override_dir(None);
        (dir, i)
    }

    #[test]
    fn reads_in_place() {
        let (_d, i) = install(&[
            ("/resources/a.stb", b"stored", false),
            ("/resources/b.mat", &[1u8; 500], true),
        ]);
        assert!(matches!(
            i.read("/resources/A.stb").unwrap().unwrap(),
            Cow::Borrowed(b"stored")
        ));
        assert_eq!(i.read("/resources/b.mat").unwrap().unwrap().len(), 500);
        assert!(i.read("/resources/missing").is_none());
        assert!(i.notices.is_empty());
    }

    #[test]
    fn sees_a_patch() {
        let (_d, a) = install(&[("/x", b"one", false)]);
        let (_e, b) = install(&[("/x", b"two", false)]);
        let (_f, c) = install(&[("/x", b"one", false)]);
        assert!(c.changes_since(&a.manifest()).is_empty());
        assert_eq!(
            b.changes_since(&a.manifest()),
            vec!["changed main_test_1.tor"]
        );
        let key = |i: &Install| i.locate("/x").unwrap().content_key();
        assert_eq!(key(&a), key(&c));
        assert_ne!(key(&a), key(&b));
        assert_eq!(
            a.changes_since("main_test_1.tor\t0:0:0\nold.tor\t1:1:1\n"),
            vec!["changed main_test_1.tor", "removed old.tor"]
        );
    }

    #[test]
    fn override_folder_wins() {
        let (d, mut i) = install(&[
            ("/resources/art/a.dds", b"original a", false),
            ("/resources/art/x/same.mat", b"x", false),
            ("/resources/art/y/same.mat", b"y", true),
            ("/resources/gfx/b.stb", b"original b", true),
        ]);
        let ov = d.0.join("override");
        std::fs::create_dir_all(ov.join("resources/art/y")).unwrap();
        std::fs::write(ov.join("a.dds"), b"modded a").unwrap(); // flat, KOTOR style
        std::fs::write(ov.join("same.mat"), b"?").unwrap(); // flat but ambiguous
        std::fs::write(ov.join("resources/art/y/same.mat"), b"modded y").unwrap(); // nested
        std::fs::write(
            ov.join(format!(
                "{:016x}.stb",
                hash::file_hash("/resources/gfx/b.stb")
            )),
            b"modded b",
        )
        .unwrap(); // by hash
        std::fs::write(ov.join("nothing.txt"), b"").unwrap();
        let before = i.manifest();
        i.load_names(
            "/resources/art/a.dds\n/resources/art/x/same.mat\n/resources/art/y/same.mat\n",
        );
        i.set_override_dir(Some(ov.clone()));
        let read = |i: &Install, p: &str| i.read(p).unwrap().unwrap().into_owned();
        assert_eq!(read(&i, "/resources/art/a.dds"), b"modded a");
        assert_eq!(
            read(&i, "/resources/art/x/same.mat"),
            b"x",
            "ambiguous flat file replaces neither"
        );
        assert_eq!(read(&i, "/resources/art/y/same.mat"), b"modded y");
        assert_eq!(read(&i, "/resources/gfx/b.stb"), b"modded b");
        assert_eq!(
            &*i.read_prefix("/resources/art/a.dds", 5).unwrap().unwrap(),
            b"modde"
        );
        assert!(i.notices.iter().any(
            |n| matches!(n, Notice::OverrideAmbiguous { candidates, .. } if candidates.len() == 2)
        ));
        assert!(i.notices.iter().any(
            |n| matches!(n, Notice::OverrideUnmatched { file } if file.ends_with("nothing.txt"))
        ));
        assert!(
            i.changes_since(&before)
                .contains(&"added override".to_string())
        );
        let modded = i.content_key(hash::file_hash("/resources/art/a.dds"));
        // Removing the mod brings the original back, with its own cache key.
        std::fs::remove_file(ov.join("a.dds")).unwrap();
        i.rescan_overrides();
        assert_eq!(read(&i, "/resources/art/a.dds"), b"original a");
        assert_ne!(
            modded,
            i.content_key(hash::file_hash("/resources/art/a.dds"))
        );
    }

    #[test]
    fn half_patched_archive_is_skipped() {
        let dir = tempdir::Dir::new();
        std::fs::create_dir_all(dir.0.join("Assets")).unwrap();
        let whole = myp::build(&[(hash::file_hash("/a"), &[9u8; 1000], false)]);
        std::fs::write(dir.0.join("Assets/a.tor"), &whole[..whole.len() - 100]).unwrap();
        let i = Install::open(&dir.0).unwrap();
        assert!(i.is_empty());
        assert!(matches!(
            i.notices[..],
            [Notice::Incomplete { short_by: 100, .. }]
        ));
    }

    // Windows won't let another program grow a mapped file this way either,
    // which is the protection there; the check matters on Unix.
    #[cfg(unix)]
    #[test]
    fn notices_a_patch_while_running() {
        let (d, i) = install(&[("/x", b"one", false)]);
        assert!(i.changed_on_disk().is_empty());
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(d.0.join("Assets/main_test_1.tor"))
            .unwrap();
        f.write_all(b"more").unwrap();
        assert_eq!(i.changed_on_disk().len(), 1);
    }

    /// A temporary folder without a dependency.
    pub(crate) mod tempdir {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                use std::sync::atomic::{AtomicU32, Ordering};
                static N: AtomicU32 = AtomicU32::new(0);
                let p = std::env::temp_dir().join(format!(
                    "tor_vfs_test_{}_{}",
                    std::process::id(),
                    N.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
