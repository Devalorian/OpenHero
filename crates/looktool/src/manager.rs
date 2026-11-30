//! The SWTOR Mod Manager's folder, and the mods already in it.
//!
//! The manager keeps every mod as a zip beside its own program, so that is
//! where a new one belongs: dropping it there is the whole import. The
//! folder is looked for rather than asked for, because the manager is a
//! portable program and lives wherever its owner put it. `OPENHERO_MODS_DIR`
//! names it outright when the search would guess wrong.

use std::path::{Path, PathBuf};

/// A folder that looks like the manager's own: it holds the program, the
/// game folder it was pointed at, or a settings file.
pub fn is_manager(folder: &Path) -> bool {
    ["SWTORModManager.exe", "installfolder.txt", "settings.txt"]
        .iter()
        .any(|name| folder.join(name).is_file())
}

/// Every folder the manager might live in, the likeliest first: the
/// variable, the home folder, then each mounted drive's `Games` folder and
/// its top level.
///
/// Drives mount under the user's own name on one system and under the
/// machine's on another (`/run/media/<user>/<drive>` and
/// `/run/media/<machine>/<drive>`), so both levels are read.
pub fn candidates() -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(dir) = std::env::var("OPENHERO_MODS_DIR") {
        out.push(PathBuf::from(dir));
    }
    if let Some(home) = std::env::var_os("HOME") {
        out.push(PathBuf::from(&home).join("SWTOR Mod Manager"));
    }
    for base in ["/run/media", "/media"] {
        let Ok(level) = std::fs::read_dir(base) else {
            continue;
        };
        for entry in level.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
            let mut drives = vec![entry.clone()];
            if let Ok(children) = std::fs::read_dir(&entry) {
                drives.extend(children.filter_map(|child| child.ok().map(|child| child.path())));
            }
            for drive in drives {
                out.push(drive.join("Games/SWTOR Mod Manager"));
                out.push(drive.join("SWTOR Mod Manager"));
            }
        }
    }
    out
}

/// The manager's folder, when one is found.
pub fn folder() -> Option<PathBuf> {
    candidates().into_iter().find(|path| is_manager(path))
}

/// The mod zips in a folder, by name, so a new mod can be weighed against
/// the ones already imported.
pub fn zips(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name.to_ascii_lowercase().ends_with(".zip"))
        .collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test's own, emptied first.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("looktool-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_is_the_managers_when_it_holds_its_program_or_settings() {
        let dir = scratch("manager");
        assert!(!is_manager(&dir));
        std::fs::write(dir.join("installfolder.txt"), "D:\\Games\\SWTOR").unwrap();
        assert!(is_manager(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_zips_in_a_folder_are_listed_by_name() {
        let dir = scratch("zips");
        std::fs::write(dir.join("Sith Outfits.zip"), b"zip").unwrap();
        std::fs::write(dir.join("readme.txt"), b"text").unwrap();
        std::fs::write(dir.join("jedi robes.zip"), b"zip").unwrap();
        assert_eq!(
            zips(&dir),
            ["jedi robes.zip".to_string(), "Sith Outfits.zip".to_string()]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
