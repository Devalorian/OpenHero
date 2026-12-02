//! `data/demo/<name>.txt`: a demo's settings in one file, so a milestone is
//! one command rather than a screenful of environment variables.
//!
//! Each line is `<key> <value>`; a `#` at the start comments a line out, and
//! a value keeps any spaces inside it (a Windows path may have one). The keys
//! the viewer understands fill its own `OPENHERO_*` variables, and a variable
//! the run already sets wins over the file, so a one-off change stays a
//! prefix away. The other keys are the headless probes' (`tor probe`): `face`
//! names the head to ask `tor face` about, and `outfit` the record whose whole
//! look it assembles (the face's, when it is not set).
//!
//! The ship demo is [`SHIP`]: the Republic ship's area, the droid's
//! conversation, the Jedi Knight class, and the quest step that starts that
//! conversation where the droid has something to say — milestones 1 and 2
//! together. Its clips are named by search rather than by path, because a
//! path inside the archives is only a hash until a dictionary names it:
//! `swtor_world::clips` resolves `find:` values through the install's names,
//! which the `names` key (or `OPENHERO_NAMES`) points a dictionary at.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The first two milestones' demo.
pub const SHIP: &str = "ship";

/// A preset key, and the viewer variable it fills.
pub const VIEWER_KEYS: [(&str, &str); 13] = [
    ("area", "OPENHERO_AREA"),
    ("conversation", "OPENHERO_CNV"),
    ("class", "OPENHERO_CLASS"),
    ("quest_step", "OPENHERO_QUEST_STEP"),
    ("conversation_text", "OPENHERO_CNV_TEXT"),
    ("idle_clip", "OPENHERO_IDLE_CLIP"),
    ("walk_clip", "OPENHERO_WALK_CLIP"),
    ("names", "OPENHERO_NAMES"),
    ("appearance", "OPENHERO_APPEARANCE"),
    ("player", "OPENHERO_PLAYER"),
    ("skeleton", "OPENHERO_SKELETON"),
    ("occlusion", "OPENHERO_OCCLUSION"),
    ("clips_32bit", "OPENHERO_CLIPS_32BIT"),
];

/// Keys only the headless probes read.
pub const PROBE_KEYS: [&str; 2] = ["face", "outfit"];

/// Where a demo's preset lives, from the repository's root or from the
/// folder a release was unzipped into. The path is written with forward
/// slashes, which Windows also accepts, so it prints the same everywhere.
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(format!("data/demo/{name}.txt"))
}

/// A relative path that is not found from the current folder is looked
/// for beside the running program instead. A release is often started
/// from a desktop shortcut or a file manager, whose current folder is not
/// the one the release was unzipped into. The path is returned unchanged
/// when neither place has it, so the error names what was asked for.
pub fn beside_program(path: PathBuf) -> PathBuf {
    if path.is_absolute() || path.exists() {
        return path;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&path)))
        .filter(|found| found.exists())
        .unwrap_or(path)
}

/// The preset a run reads: `--preset <path>` from its arguments, else the
/// `OPENHERO_PRESET` value, else the named demo's own file.
pub fn chosen(args: &[String], env: Option<&str>, name: &str) -> PathBuf {
    let flag = args
        .iter()
        .position(|arg| arg == "--preset")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    flag.or_else(|| env.map(PathBuf::from))
        .unwrap_or_else(|| path(name))
}

/// A demo's settings, parsed and checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preset {
    values: BTreeMap<String, String>,
}

impl Preset {
    /// Reads `<key> <value>` lines. Every bad line is reported at once, with
    /// its number, rather than the first: a file is fixed in one pass.
    pub fn parse(text: &str) -> Result<Self, Vec<String>> {
        let known: Vec<&str> = VIEWER_KEYS
            .iter()
            .map(|(key, _)| *key)
            .chain(PROBE_KEYS)
            .collect();
        let mut values = BTreeMap::new();
        let mut errors = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once(char::is_whitespace) else {
                errors.push(format!(
                    "line {}: expected `<key> <value>`, not {line:?}",
                    i + 1
                ));
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if !known.contains(&key) {
                errors.push(format!(
                    "line {}: unknown key `{key}` (known: {})",
                    i + 1,
                    known.join(", ")
                ));
                continue;
            }
            if values.contains_key(key) {
                errors.push(format!("line {}: `{key}` is set twice", i + 1));
                continue;
            }
            values.insert(key.to_string(), value.to_string());
        }
        if errors.is_empty() {
            Ok(Self { values })
        } else {
            Err(errors)
        }
    }

    /// A preset file, with its path on every problem.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|errors| {
            let mut message = format!("{}: {} problem(s)", path.display(), errors.len());
            for error in errors {
                message.push_str("\n  ");
                message.push_str(&error);
            }
            message
        })
    }

    /// A key's value, exactly as the file holds it.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// The viewer variables this preset would fill, skipping those `has` says
    /// are already set. The environment is the process's own, so this keeps
    /// the decision testable and [`Self::fill_environment`] does the setting.
    pub fn fillable(&self, mut has: impl FnMut(&str) -> bool) -> Vec<(&'static str, &str)> {
        VIEWER_KEYS
            .iter()
            .filter(|(_, var)| !has(var))
            .filter_map(|(key, var)| self.get(key).map(|value| (*var, value)))
            .collect()
    }

    /// Fills every viewer variable the run has not set itself, and says what
    /// it set, so the viewer's log can name the preset's hand.
    pub fn fill_environment(&self) -> Vec<(&'static str, String)> {
        let fill = self.fillable(|var| std::env::var_os(var).is_some());
        // SAFETY: the viewer calls this at the top of `main`, before it starts
        // a thread or builds the app, so no other thread reads the
        // environment here.
        for (var, value) in &fill {
            unsafe { std::env::set_var(var, value) };
        }
        fill.into_iter()
            .map(|(var, value)| (var, value.to_string()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(text: &str) -> Vec<String> {
        Preset::parse(text).expect_err("the file should not parse")
    }

    #[test]
    fn a_line_sets_a_key_and_comments_and_blanks_are_skipped() {
        let preset =
            Preset::parse("# the ship\n\narea 4611686051284476033\nconversation  cnv.droid.c2n2\n")
                .unwrap();
        assert_eq!(preset.get("area"), Some("4611686051284476033"));
        assert_eq!(preset.get("conversation"), Some("cnv.droid.c2n2"));
        assert_eq!(preset.get("class"), None);
    }

    #[test]
    fn a_value_keeps_its_spaces() {
        let preset = Preset::parse("idle_clip C:\\SWTOR clips\\idle one.jba\n").unwrap();
        assert_eq!(
            preset.get("idle_clip"),
            Some(r"C:\SWTOR clips\idle one.jba")
        );
    }

    #[test]
    fn every_bad_line_is_reported_with_its_number() {
        let errors = problems("area\nnonsense value\narea 1\narea 2\n");
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(
            errors[0].contains("line 1") && errors[0].contains("expected"),
            "{errors:?}"
        );
        assert!(errors[1].contains("unknown key `nonsense`"), "{errors:?}");
        assert!(
            errors[2].contains("line 4") && errors[2].contains("`area` is set twice"),
            "{errors:?}"
        );
    }

    #[test]
    fn the_probe_keys_are_accepted() {
        // `data/demo/ship.txt` tells a reader to name one with an `outfit`
        // line, so the parser has to know the key.
        let preset = Preset::parse("face npc.droid\noutfit npc.droid\n").unwrap();
        assert_eq!(preset.get("face"), Some("npc.droid"));
        assert_eq!(preset.get("outfit"), Some("npc.droid"));
    }

    #[test]
    fn a_preset_fills_only_what_the_environment_has_not() {
        let preset = Preset::parse(
            "area 4611686051284476033\nclass jedi_knight\nquest_step 11\nface npc.droid\n",
        )
        .unwrap();
        // `class` and `face`: one is already set, one is not a viewer variable.
        let filled = preset.fillable(|var| var == "OPENHERO_CLASS");
        assert_eq!(
            filled,
            vec![
                ("OPENHERO_AREA", "4611686051284476033"),
                ("OPENHERO_QUEST_STEP", "11"),
            ]
        );
    }

    #[test]
    fn the_ship_preset_is_the_first_two_milestones() {
        let preset = Preset::parse(include_str!("../../../data/demo/ship.txt"))
            .expect("the shipped ship preset parses");
        assert_eq!(preset.get("area"), Some("4611686051284476033"));
        assert_eq!(
            preset.get("conversation"),
            Some("cnv.location.companion_characters.multi.republic.c2n2.c2n2")
        );
        assert_eq!(preset.get("class"), Some("jedi_knight"));
        assert_eq!(preset.get("quest_step"), Some("1"));
        assert_eq!(
            preset.get("face"),
            Some("npc.companion.jedi_knight.kira_carsen")
        );
        // The saved character when there is one, Kira until then.
        assert_eq!(
            preset.get("player"),
            Some("character,npc.companion.jedi_knight.kira_carsen")
        );
        // Named, not hashed: the clips are found through the install's own
        // names, with a second name in case a patch renames the first.
        for key in ["idle_clip", "walk_clip"] {
            let value = preset.get(key).unwrap_or_else(|| panic!("{key}"));
            assert!(crate::clips::searches(value), "{key}: {value}");
            assert!(crate::clips::queries(value).len() > 1, "{key}: {value}");
        }
    }

    #[test]
    fn the_run_chooses_a_preset_by_flag_then_environment_then_name() {
        let args = |extra: &[&str]| -> Vec<String> {
            ["openhero"]
                .iter()
                .chain(extra)
                .map(|arg| (*arg).to_string())
                .collect()
        };
        assert_eq!(
            chosen(
                &args(&["--demo-ship", "--preset", "my-ship.txt"]),
                Some("other.txt"),
                SHIP
            ),
            PathBuf::from("my-ship.txt")
        );
        assert_eq!(
            chosen(&args(&["--demo-ship"]), Some("other.txt"), SHIP),
            PathBuf::from("other.txt")
        );
        assert_eq!(
            chosen(&args(&["--demo-ship"]), None, SHIP),
            PathBuf::from("data/demo/ship.txt")
        );
        // A flag with no value falls through rather than reading the next
        // run's arguments.
        assert_eq!(
            chosen(&args(&["--preset"]), None, SHIP),
            PathBuf::from("data/demo/ship.txt")
        );
    }

    #[test]
    fn a_missing_file_names_the_path() {
        let error = Preset::read(Path::new("data/demo/no-such-demo.txt")).unwrap_err();
        assert!(error.starts_with("data/demo/no-such-demo.txt:"), "{error}");
    }

    #[test]
    fn a_path_found_nowhere_is_left_as_asked() {
        let asked = PathBuf::from("data/demo/no-such-demo.txt");
        assert_eq!(beside_program(asked.clone()), asked);
        // The default is written the same way on every platform.
        assert_eq!(path(SHIP).to_string_lossy(), "data/demo/ship.txt");
    }
}
