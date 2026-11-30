//! The look tool's own settings, in the same folder the viewer keeps
//! OpenHero's: the folder a mod was last saved in, so a restart opens where
//! the last save went rather than back at the manager's own folder.
//!
//! One key a line, `#` to the end of the line is a comment, the same shape
//! as the project's other text files. A file that cannot be read or written
//! is reported, never fatal: the tool falls back to the folder it would
//! have guessed.

use std::path::{Path, PathBuf};

/// The file these settings live in, beside the viewer's own settings.
pub fn path() -> Option<PathBuf> {
    Some(input::settings_dir()?.join("look-tool.txt"))
}

/// The folder named in a settings file's text.
fn parse(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some(rest) = line.strip_prefix("folder") else {
            continue;
        };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let folder = rest.trim();
        if !folder.is_empty() {
            return Some(folder.to_string());
        }
    }
    None
}

/// The folder the tool last saved a mod in, when one was saved.
pub fn folder() -> Option<String> {
    parse(&std::fs::read_to_string(path()?).ok()?)
}

/// Remembers `folder` for the next run, making the settings folder when it
/// is not there yet.
pub fn remember(folder: &str) -> Result<(), String> {
    let Some(path) = path() else {
        return Err("there is no settings folder to remember it in".to_string());
    };
    write(&path, folder)
}

fn write(path: &Path, folder: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = format!(
        "# The OpenHero look tool's own settings.\nfolder {}\n",
        folder.trim()
    );
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_read_from_its_line() {
        assert_eq!(
            parse("# a comment\nfolder /run/media/x/Games/SWTOR Mod Manager\n"),
            Some("/run/media/x/Games/SWTOR Mod Manager".to_string())
        );
        assert_eq!(parse("folders nowhere\n"), None);
        assert_eq!(parse("folder\n"), None);
        assert_eq!(parse("# folder /somewhere/else\n"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn a_folder_that_is_remembered_is_read_back() {
        let path = std::env::temp_dir().join(format!(
            "looktool-settings-{}/look-tool.txt",
            std::process::id()
        ));
        write(&path, "/run/media/x/SWTOR Mod Manager").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            parse(&text),
            Some("/run/media/x/SWTOR Mod Manager".to_string())
        );
        assert!(text.starts_with("# The OpenHero look tool"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
