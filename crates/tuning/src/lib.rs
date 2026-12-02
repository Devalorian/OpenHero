//! Values the viewer reads from text files and reads again while it runs.
//!
//! Each set of values (lighting, animation, conversations, music) is one
//! struct, declared with [`tunables!`], and one file in `data/tuning`. A file
//! has one setting per line, written as its name and its value, and a line
//! that starts with `#` is a comment:
//!
//! ```text
//! # How bright a placed lamp is.
//! lamp_lumens 900000
//! ```
//!
//! The struct's defaults are what the viewer uses when a file or a line is
//! missing, so a file only has to name what it changes. The viewer checks the
//! files twice a second. When one changes, it is read again from the
//! defaults up, the new values replace the old ones, and the viewer logs each
//! value that changed. A line that cannot be read is logged with its line
//! number and left at its default, and the rest of the file still applies.
//!
//! Code that runs outside a Bevy system reads the newest values with
//! [`Tunable::current`].

pub mod sets;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// A type a setting can hold, read from the text after the setting's name.
pub trait Value: Sized + Clone + PartialEq + std::fmt::Display {
    fn parse(text: &str) -> Result<Self, String>;
}

impl Value for f32 {
    fn parse(text: &str) -> Result<Self, String> {
        let value: f32 = text
            .parse()
            .map_err(|_| format!("`{text}` is not a number"))?;
        if value.is_finite() {
            Ok(value)
        } else {
            Err(format!("`{text}` is not a finite number"))
        }
    }
}

impl Value for usize {
    fn parse(text: &str) -> Result<Self, String> {
        text.parse()
            .map_err(|_| format!("`{text}` is not a whole number of zero or more"))
    }
}

impl Value for bool {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "1" | "true" | "on" | "yes" => Ok(true),
            "0" | "false" | "off" | "no" => Ok(false),
            _ => Err(format!("`{text}` is not on or off")),
        }
    }
}

/// A set of settings that lives in one file. [`tunables!`] writes this.
pub trait Tunable: Default + Clone + PartialEq + Send + Sync + 'static {
    /// The file's name inside the tuning folder.
    const FILE: &'static str;
    /// Every setting's name, in the order the struct declares them.
    const KEYS: &'static [&'static str];
    /// Sets one value from its text.
    fn set(&mut self, key: &str, value: &str) -> Result<(), String>;
    /// One value as text, for the log.
    fn get(&self, key: &str) -> Option<String>;
    /// The newest values, for code that does not run as a Bevy system.
    fn current() -> Arc<Self>;
    /// Makes these values the ones [`Tunable::current`] returns.
    fn publish(value: Self);
}

/// Declares a set of settings, its file and its defaults.
///
/// Each field's doc comment says what the setting does. The checked-in file
/// in `data/tuning` repeats those comments, so the file reads on its own.
#[macro_export]
macro_rules! tunables {
    (
        $(#[$meta:meta])*
        pub struct $name:ident in $file:literal {
            $( $(#[$fmeta:meta])* $field:ident : $ty:ty = $default:expr, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            $( $(#[$fmeta])* pub $field: $ty, )*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $( $field: $default, )* }
            }
        }

        impl $crate::Tunable for $name {
            const FILE: &'static str = $file;
            const KEYS: &'static [&'static str] = &[ $( stringify!($field), )* ];

            fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
                match key {
                    $( stringify!($field) => {
                        self.$field = <$ty as $crate::Value>::parse(value)?;
                        Ok(())
                    } )*
                    _ => Err(format!("`{key}` is not a setting in {}", $file)),
                }
            }

            fn get(&self, key: &str) -> Option<String> {
                match key {
                    $( stringify!($field) => Some(self.$field.to_string()), )*
                    _ => None,
                }
            }

            fn current() -> std::sync::Arc<Self> {
                Self::slot()
                    .read()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone()
            }

            fn publish(value: Self) {
                *Self::slot()
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = std::sync::Arc::new(value);
            }
        }

        impl $name {
            fn slot() -> &'static std::sync::RwLock<std::sync::Arc<$name>> {
                static SLOT: std::sync::LazyLock<std::sync::RwLock<std::sync::Arc<$name>>> =
                    std::sync::LazyLock::new(|| {
                        std::sync::RwLock::new(std::sync::Arc::new($name::default()))
                    });
                &SLOT
            }
        }
    };
}

/// A line of a file that could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The line's number, counted from 1.
    pub line: usize,
    pub message: String,
}

/// Reads a file's text over the defaults. Lines that cannot be read are
/// returned as problems and leave their setting at its default.
pub fn parse<T: Tunable>(text: &str) -> (T, Vec<Problem>) {
    let mut values = T::default();
    let mut problems = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let content = raw.trim();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        // A comment may also follow the value on the same line.
        let content = content
            .split_once(" #")
            .map_or(content, |(before, _)| before)
            .trim();
        let Some((key, value)) = content.split_once(char::is_whitespace) else {
            problems.push(Problem {
                line,
                message: format!("`{content}` has no value after its name"),
            });
            continue;
        };
        let value = value.trim();
        if seen.contains(&key) {
            problems.push(Problem {
                line,
                message: format!("`{key}` is set more than once; this later line is used"),
            });
        }
        seen.push(key);
        if let Err(message) = values.set(key, value) {
            problems.push(Problem { line, message });
        }
    }
    (values, problems)
}

/// One setting whose value changed when a file was read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub key: &'static str,
    pub was: String,
    pub now: String,
}

/// The settings whose values differ between two reads.
pub fn changes<T: Tunable>(old: &T, new: &T) -> Vec<Change> {
    T::KEYS
        .iter()
        .filter_map(|&key| {
            let was = old.get(key)?;
            let now = new.get(key)?;
            (was != now).then_some(Change { key, was, now })
        })
        .collect()
}

/// What one read of a file found, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub path: PathBuf,
    /// The file could not be read, so the defaults are in use.
    pub missing: bool,
    pub problems: Vec<Problem>,
    pub changes: Vec<Change>,
}

impl Report {
    /// The report as log lines, one fact per line.
    pub fn lines(&self) -> Vec<String> {
        let name = self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut out = Vec::new();
        if self.missing {
            out.push(format!(
                "tuning: {} was not found, so the built-in values are used",
                self.path.display()
            ));
        }
        for problem in &self.problems {
            out.push(format!(
                "tuning: {name} line {}: {}",
                problem.line, problem.message
            ));
        }
        for change in &self.changes {
            out.push(format!(
                "tuning: {name}: {} changed from {} to {}",
                change.key, change.was, change.now
            ));
        }
        out
    }
}

/// The tuning folder: `OPENHERO_TUNING` when it is set, else `data/tuning`
/// under the working folder, else `data/tuning` beside the program, which is
/// where a release keeps it.
pub fn folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("OPENHERO_TUNING") {
        return PathBuf::from(dir);
    }
    let here = PathBuf::from("data/tuning");
    if here.is_dir() {
        return here;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("data/tuning")))
        .filter(|dir| dir.is_dir())
        .unwrap_or(here)
}

/// When a file was last written and how long it is. A different stamp means
/// the file has to be read again.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// One set of settings and the file it comes from.
pub struct Watched<T: Tunable> {
    path: PathBuf,
    stamp: Stamp,
    value: T,
}

impl<T: Tunable> Watched<T> {
    /// Reads the set's file from `dir`. The report lists every problem; its
    /// changes are the values that differ from the defaults.
    pub fn load(dir: &Path) -> (Self, Report) {
        let mut watched = Self {
            path: dir.join(T::FILE),
            stamp: None,
            value: T::default(),
        };
        let report = watched.read();
        (watched, report)
    }

    /// Reads the file again if it changed since the last read. Returns the
    /// report when it did, and `None` when nothing changed.
    pub fn poll(&mut self) -> Option<Report> {
        if stamp(&self.path) == self.stamp {
            return None;
        }
        Some(self.read())
    }

    pub fn value(&self) -> &T {
        &self.value
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read(&mut self) -> Report {
        self.stamp = stamp(&self.path);
        let (value, problems, missing) = match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                let (value, problems) = parse::<T>(&text);
                (value, problems, false)
            }
            Err(_) => (T::default(), Vec::new(), true),
        };
        let changes = changes(&self.value, &value);
        self.value = value;
        Report {
            path: self.path.clone(),
            missing,
            problems,
            changes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    tunables! {
        /// A small set for the tests.
        pub struct Sample in "sample.txt" {
            /// A number.
            speed: f32 = 1.5,
            /// A count.
            count: usize = 3,
            /// A switch.
            shown: bool = true,
        }
    }

    #[test]
    fn an_empty_file_keeps_every_default() {
        let (values, problems) = parse::<Sample>("# only a comment\n\n");
        assert_eq!(values, Sample::default());
        assert!(problems.is_empty());
    }

    #[test]
    fn a_file_sets_only_what_it_names() {
        let (values, problems) = parse::<Sample>("speed 2.25\ncount 7 # seven\n");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(values.speed, 2.25);
        assert_eq!(values.count, 7);
        assert!(values.shown, "an unnamed setting keeps its default");
    }

    #[test]
    fn a_bad_line_is_reported_and_the_rest_still_applies() {
        let text = "speed fast\nwidth 3\ncount\nshown off\nspeed 4\n";
        let (values, problems) = parse::<Sample>(text);
        assert_eq!(values.speed, 4.0, "the later good line wins");
        assert!(!values.shown);
        let lines: Vec<usize> = problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![1, 2, 3, 5]);
        assert!(problems[0].message.contains("not a number"));
        assert!(problems[1].message.contains("not a setting"));
        assert!(problems[2].message.contains("no value"));
        assert!(problems[3].message.contains("more than once"));
    }

    #[test]
    fn infinite_and_negative_counts_are_refused() {
        let (values, problems) = parse::<Sample>("speed inf\ncount -1\n");
        assert_eq!(values, Sample::default());
        assert_eq!(problems.len(), 2);
    }

    #[test]
    fn changes_name_only_the_values_that_moved() {
        let old = Sample::default();
        let new = Sample {
            count: 9,
            ..Sample::default()
        };
        let moved = changes(&old, &new);
        assert_eq!(
            moved,
            vec![Change {
                key: "count",
                was: "3".into(),
                now: "9".into()
            }]
        );
    }

    #[test]
    fn publish_replaces_what_current_returns() {
        assert_eq!(*Sample::current(), Sample::default());
        Sample::publish(Sample {
            speed: 8.0,
            ..Sample::default()
        });
        assert_eq!(Sample::current().speed, 8.0);
        Sample::publish(Sample::default());
    }

    #[test]
    fn a_watched_file_is_read_again_only_when_it_changes() {
        let dir = std::env::temp_dir().join(format!("openhero-tuning-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.txt");
        let _ = std::fs::remove_file(&path);

        let (mut watched, report) = Watched::<Sample>::load(&dir);
        assert!(report.missing);
        assert!(watched.poll().is_none(), "a missing file stays missing");

        std::fs::write(&path, "speed 3\n").unwrap();
        let report = watched.poll().expect("a new file is read");
        assert!(!report.missing);
        assert_eq!(report.changes.len(), 1);
        assert_eq!(watched.value().speed, 3.0);
        assert!(
            watched.poll().is_none(),
            "an unchanged file is not read again"
        );

        // A longer file has a different stamp even inside one mtime tick.
        std::fs::write(&path, "speed 3\ncount 5\n").unwrap();
        let report = watched.poll().expect("a changed file is read again");
        assert_eq!(report.changes[0].key, "count");
        assert!(report.lines()[0].contains("count changed from 3 to 5"));

        std::fs::remove_file(&path).unwrap();
        let report = watched
            .poll()
            .expect("a removed file goes back to defaults");
        assert!(report.missing);
        assert_eq!(*watched.value(), Sample::default());
        let _ = std::fs::remove_dir(&dir);
    }
}
