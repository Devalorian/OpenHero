//! The clips a demo plays, found by name: a preset may name a clip with
//! `find:<text>` instead of a path or a hash, and the search runs over the
//! install's own file names from a hash dictionary.
//!
//! A path inside the archives is only a hash until a dictionary names it, so
//! a clip a demo wants cannot be written down without one. A search is the
//! next best thing: it names the animation (`ps_stand_reference`,
//! `mv_walk_fwd`) and the install says where that file is, which survives a
//! patch that moves it. A value may hold several searches, the first the
//! install answers winning, so one preset covers the names a patch renames.
//!
//! The dictionary is the file `tor ls --names` takes: one path a line, or the
//! community's `ph#sh#path#crc`. `OPENHERO_NAMES` or the preset's `names`
//! key points at one; without either, the usual names a dictionary is saved
//! under are tried ([`DICTIONARIES`]).

use std::path::{Path, PathBuf};

use fmt_swtor::gr2;
use fmt_swtor::jba::{self, Jba};
use fmt_swtor::math::Quat;
use tor_vfs::Install;

/// The prefix that makes a clip value a search rather than a path or hash.
pub const FIND: &str = "find:";

/// Where a run looks for a dictionary when neither `OPENHERO_NAMES` nor the
/// preset's `names` key names one, in the order it tries them.
pub const DICTIONARIES: [&str; 4] = [
    "dict.txt",
    "hashes.txt",
    "tor-artifacts/dict.txt",
    "tor-artifacts/hashes.txt",
];

/// The humanoid skeleton the viewer's bodies stand on unless another is
/// named: the mannequin's own, and the one a clip's bones are checked
/// against.
pub const SKELETON: &str = "/resources/art/dynamic/spec/bmanew_skeleton.gr2";

/// What counts as a loop: the clip's last frame within 3 degrees and 3 cm of
/// its first. Both are reported whatever the verdict, so a near miss can be
/// judged rather than trusted.
pub const LOOP_TURN_DEGREES: f32 = 3.0;
pub const LOOP_MOVE_UNITS: f32 = 30.0;

/// What to do when a `find:` value cannot be answered, said the same way by
/// the viewer and `tor probe`.
pub const HINT: &str = "set `names <path>` in the demo's preset (or OPENHERO_NAMES) to the hash dictionary `--names` takes, or set the value to a clip's path or 16-hex hash (`tor ls <text> --names dict.txt` lists candidates)";

/// The dictionary a run searches: the one it names, else the first of the
/// usual files that exists.
pub fn dictionary(chosen: Option<&str>) -> Option<PathBuf> {
    named(chosen).or_else(|| {
        DICTIONARIES
            .iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
    })
}

/// A dictionary the run named, if it named a non-empty one.
fn named(chosen: Option<&str>) -> Option<PathBuf> {
    chosen
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// Whether a clip value asks for a search rather than naming a file.
pub fn searches(value: &str) -> bool {
    value.trim().starts_with(FIND)
}

/// A value's searches, in the order it lists them. A value that starts with
/// `find:` holds one or more (spaces separate them, and a `find:` on each is
/// allowed); anything else is a literal path or hash, spaces and all.
pub fn queries(value: &str) -> Vec<&str> {
    let value = value.trim();
    if !searches(value) {
        return Vec::new();
    }
    value
        .split_whitespace()
        .map(|word| word.strip_prefix(FIND).unwrap_or(word))
        .filter(|query| !query.is_empty())
        .collect()
}

/// Resolves a run's clip values, in their order: a `find:` value becomes the
/// first of its searches the install answers, and a literal value comes back
/// unchanged. A search nothing answers is an error naming every query it
/// tried, with [`HINT`] to say what to do about it.
pub fn resolve(
    values: &[&str],
    mut find: impl FnMut(&str) -> Option<String>,
) -> Vec<Result<String, String>> {
    values
        .iter()
        .map(|value| {
            let queries = queries(value);
            if queries.is_empty() {
                return if searches(value) {
                    Err(format!("`find:` names nothing; {HINT}"))
                } else {
                    Ok((*value).to_string())
                };
            }
            for query in &queries {
                if let Some(path) = find(query) {
                    return Ok(path);
                }
            }
            Err(format!(
                "no named .jba holds {}; {HINT}",
                queries
                    .iter()
                    .map(|query| format!("`{query}`"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ))
        })
        .collect()
}

/// Every clip path the install's own animation lists name, one per line,
/// keeping only the paths the install has. The game hashes a file's path
/// and keeps only the hash, so a clip cannot be found by name without
/// these lists or an outside dictionary (see [`fmt_swtor::amx`]). On a 2026
/// install this names 18,635 clips.
///
/// Every file is asked for its first four bytes, which the install
/// remembers between runs, and only the animation lists are read whole.
pub fn game_clip_names(install: &Install) -> String {
    let mut paths = std::collections::BTreeSet::new();
    for hash in install.sweep_order() {
        let is_list = matches!(
            install.read_hash_prefix(hash, 4),
            Some(Ok(magic)) if magic.as_ref() == fmt_swtor::amx::MAGIC
        );
        if !is_list {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(hash) else {
            continue;
        };
        let Ok(list) = fmt_swtor::amx::clips(&bytes) else {
            continue;
        };
        for clip in list {
            let path = clip.path();
            if install.locate(&path).is_some() {
                paths.insert(path);
            }
        }
    }
    let mut out = String::new();
    for path in paths {
        out.push_str(&path);
        out.push('\n');
    }
    out
}

/// Loads the install's own clip names ([`game_clip_names`]) and says how
/// many it named. Used when no dictionary file is given or found.
pub fn load_game_names(install: &mut Install) -> usize {
    let text = game_clip_names(install);
    install.load_names(&text)
}

/// An install with a dictionary's names loaded: what a search runs over.
pub struct Names {
    install: Install,
}

impl Names {
    /// The install with its own clip names loaded, for a run that names no
    /// dictionary and finds none of the usual files. It is an error only
    /// when the install's animation lists name no clip at all.
    pub fn from_game() -> Result<Self, String> {
        let root = Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
        let mut install = Install::open(&root).map_err(|error| error.to_string())?;
        if load_game_names(&mut install) == 0 {
            return Err("the install's animation lists name no clip".to_string());
        }
        Ok(Self { install })
    }

    /// Reads `dictionary` and loads it into the install. The dictionary is
    /// read first, so a wrong `names` path is the error said, rather than the
    /// install it would have been searched in. An empty dictionary is an
    /// error too, rather than an install that answers nothing.
    pub fn open(dictionary: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dictionary)
            .map_err(|error| format!("{}: {error}", dictionary.display()))?;
        let root = Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
        let mut install = Install::open(&root).map_err(|error| error.to_string())?;
        load_text(&mut install, dictionary, &text)?;
        Ok(Self { install })
    }

    /// The best named `.jba` holding `query`.
    pub fn find(&self, query: &str) -> Option<String> {
        find_named(&self.install, query)
    }
}

/// Loads a dictionary into an install that is already open, which is what a
/// one-shot command does rather than opening the install twice.
pub fn load(install: &mut Install, dictionary: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(dictionary)
        .map_err(|error| format!("{}: {error}", dictionary.display()))?;
    load_text(install, dictionary, &text)
}

/// [`load`] with the file already read.
fn load_text(install: &mut Install, dictionary: &Path, text: &str) -> Result<(), String> {
    if install.load_names(text) == 0 {
        return Err(format!("{}: no file names", dictionary.display()));
    }
    Ok(())
}

/// The best named path for `query`, in an install whose names are loaded.
pub fn find_named(install: &Install, query: &str) -> Option<String> {
    let names = install.iter().filter_map(|(hash, _)| install.name(*hash));
    choose(names, query).map(str::to_string)
}

/// A resolved clip, measured: its length and rate, how much of the humanoid
/// skeleton it drives, and whether its last frame returns to its first. This
/// is what settles a guessed animation name without opening the viewer.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// The clip that was read: a path or a 16-hex hash.
    pub clip: String,
    pub skeleton: String,
    pub length: f32,
    pub fps: f32,
    pub frames: usize,
    /// Every bone the clip holds.
    pub clip_bones: usize,
    /// The skeleton's bones the clip drives by name.
    pub keyed_bones: usize,
    pub skeleton_bones: usize,
    /// The largest turn and movement between the clip's first and last
    /// frame, in degrees and clip units (a thousandth of the skeleton's
    /// metre).
    pub loop_turn_degrees: f32,
    pub loop_move_units: f32,
    pub loops: bool,
}

impl Check {
    /// Whether the clip drives none of the skeleton's bones: then it is not a
    /// humanoid clip, whatever its name says, and the bodies will not move.
    pub fn drives_nothing(&self) -> bool {
        self.keyed_bones == 0
    }

    /// The report's lines, for a terminal.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "{}: {:.2} s at {} fps, {} frames",
            self.clip, self.length, self.fps, self.frames
        )];
        lines.push(format!(
            "  bones: {} in the clip; {} of the humanoid skeleton's {} are driven by name",
            self.clip_bones, self.keyed_bones, self.skeleton_bones
        ));
        if self.drives_nothing() {
            lines.push(
                "  on the skeleton: none of its bones is driven, so this clip does not \
                 move the viewer's bodies (is it a humanoid clip?)"
                    .to_string(),
            );
        }
        lines.push(format!(
            "  loop: last frame within {:.1} deg and {:.1} units of the first ({LOOP_TURN_DEGREES} deg and {LOOP_MOVE_UNITS} units count as a loop): {}",
            self.loop_turn_degrees,
            self.loop_move_units,
            if self.loops { "loops" } else { "does not loop" }
        ));
        lines
    }
}

/// Reads a clip and the skeleton it should play on, and measures it: the two
/// numbers that say whether a name guessed for a demo is the clip that was
/// meant.
pub fn inspect(install: &Install, clip_spec: &str, skeleton_spec: &str) -> Result<Check, String> {
    let bytes = read_spec(install, clip_spec)?;
    let clip = jba::read(&bytes).map_err(|error| format!("{clip_spec}: {error}"))?;
    let bytes = read_spec(install, skeleton_spec)?;
    let skeleton = gr2::read(&bytes).map_err(|error| format!("{skeleton_spec}: {error}"))?;
    let names: Vec<&str> = skeleton
        .skeleton
        .iter()
        .map(|bone| bone.name.as_str())
        .collect();
    let (loop_turn_degrees, loop_move_units) = loop_gap(&clip);
    Ok(Check {
        clip: clip_spec.to_string(),
        skeleton: skeleton_spec.to_string(),
        length: clip.length,
        fps: clip.fps,
        frames: clip.frames,
        clip_bones: clip.bones.len(),
        keyed_bones: keyed(&clip, &names),
        skeleton_bones: names.len(),
        loop_turn_degrees,
        loop_move_units,
        loops: loops(loop_turn_degrees, loop_move_units),
    })
}

/// A file from the install by path or 16-hex hash, as every `tor` command
/// reads one.
pub fn read_spec(install: &Install, spec: &str) -> Result<Vec<u8>, String> {
    let hash = (spec.len() == 16)
        .then(|| u64::from_str_radix(spec, 16).ok())
        .flatten()
        .unwrap_or_else(|| tor_vfs::hash::file_hash(spec));
    match install.read_hash(hash) {
        Some(Ok(bytes)) => Ok(bytes.to_vec()),
        Some(Err(error)) => Err(format!("{spec}: {error}")),
        None => Err(format!("{spec}: not in the install")),
    }
}

/// How many of the skeleton's bones the clip drives, by name. A clip that
/// does not name its bones (the 64-bit client's) takes them from the
/// skeleton's order first, as the viewer does.
pub fn keyed(clip: &Jba, skeleton: &[&str]) -> usize {
    let named: Vec<&str> = clip
        .bones
        .iter()
        .enumerate()
        .filter_map(|(i, bone)| bone.name.as_deref().or_else(|| skeleton.get(i).copied()))
        .collect();
    skeleton.iter().filter(|bone| named.contains(bone)).count()
}

/// The largest turn and movement between a clip's first and last frame, in
/// degrees and clip units: a loop ends where it started.
pub fn loop_gap(clip: &Jba) -> (f32, f32) {
    let first = clip.pose_at(0.0);
    let last = clip.pose_at(clip.length);
    first
        .iter()
        .zip(&last)
        .fold((0.0f32, 0.0f32), |(turn, moved), ((a, at), (b, bt))| {
            (
                turn.max(turn_between(*a, *b)),
                moved.max((*at - *bt).length()),
            )
        })
}

/// Whether a first-to-last-frame gap counts as a loop, by the thresholds
/// above.
pub fn loops(turn_degrees: f32, move_units: f32) -> bool {
    turn_degrees <= LOOP_TURN_DEGREES && move_units <= LOOP_MOVE_UNITS
}

/// The angle between two turns, in degrees, whichever way each is written.
fn turn_between(a: Quat, b: Quat) -> f32 {
    (2.0 * a.dot(b).abs().min(1.0).acos()).to_degrees()
}

/// Picks the named path a search means: a `.jba` whose path holds `query`
/// (in any case), humanoid ones first because the viewer's bodies stand on
/// that skeleton, then the shortest path, then the first by name, so the
/// same install always answers the same way whatever order it is walked in.
pub fn choose<'a>(names: impl Iterator<Item = &'a str>, query: &str) -> Option<&'a str> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    names
        .filter(|name| holds(name, ".jba") && holds(name, query))
        .min_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)))
}

/// What a match costs: not humanoid, then the path's length.
fn rank(name: &str) -> (u8, usize) {
    (u8::from(!holds(name, "humanoid")), name.len())
}

/// Whether `haystack` holds `needle`, in any case, without allocating.
fn holds(haystack: &str, needle: &str) -> bool {
    let needle = needle.as_bytes();
    haystack.len() >= needle.len()
        && haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fmt_swtor::jba::{BoneKeys, Decoding};
    use fmt_swtor::math::V3;

    /// A 31-frame clip at 30 fps whose last frame is `last` for every bone.
    fn clip(bones: Vec<BoneKeys>) -> Jba {
        Jba {
            length: 1.0,
            fps: 30.0,
            frames: 31,
            bones,
            root_motion: Default::default(),
        }
    }

    fn bone(name: Option<&str>, last: Quat) -> BoneKeys {
        let mut rotations = vec![Quat::IDENTITY; 31];
        rotations[30] = last;
        BoneKeys {
            name: name.map(str::to_string),
            decoding: Decoding::default(),
            rotations,
            translations: vec![V3::new(0.0, 0.0, 0.0); 31],
            moves: false,
        }
    }

    #[test]
    fn a_value_is_a_search_or_a_literal() {
        assert!(searches("find:mv_walk"));
        assert!(searches("  find:mv_walk  "));
        assert!(!searches("/resources/art/anim/mv_walk.jba"));
        assert!(!searches("0123456789abcdef"));
        assert_eq!(queries("find:mv_walk"), ["mv_walk"]);
        assert_eq!(
            queries("find:mv_walk_fwd find:mv_run_fwd"),
            ["mv_walk_fwd", "mv_run_fwd"]
        );
        // A path with spaces stays one literal value.
        assert!(queries("/clips/idle one.jba").is_empty());
    }

    #[test]
    fn a_search_wants_a_jba_and_prefers_the_humanoid_ones() {
        let names = [
            "/resources/art/dynamic/creature/anim/idle.jba",
            "/resources/art/dynamic/humanoid/human/anim/female/hfs/cb_unarmed_idle.jba",
            "/resources/art/dynamic/humanoid/human/anim/male/hms/cb_unarmed_idle.jba",
            "/resources/art/dynamic/humanoid/human/anim/male/hms/cb_unarmed_idle.fbx",
        ];
        assert_eq!(
            choose(names.iter().copied(), "cb_unarmed_idle"),
            Some("/resources/art/dynamic/humanoid/human/anim/male/hms/cb_unarmed_idle.jba")
        );
        // Not a clip at all.
        assert_eq!(choose(names.iter().copied(), ".mat"), None);
        // Any case, and any part of the name.
        assert_eq!(
            choose(names.iter().copied(), "UNARMED"),
            Some("/resources/art/dynamic/humanoid/human/anim/male/hms/cb_unarmed_idle.jba")
        );
    }

    #[test]
    fn the_shortest_path_wins_when_neither_is_humanoid() {
        let names = [
            "/a/very/long/path/to/anim/mv_sneak.jba",
            "/a/mv_sneak.jba",
            "/b/mv_sneak.jba",
        ];
        assert_eq!(
            choose(names.iter().copied(), "mv_sneak"),
            Some("/a/mv_sneak.jba")
        );
    }

    #[test]
    fn the_order_the_install_is_walked_in_does_not_matter() {
        let names = ["/z/mv_walk.jba", "/a/mv_walk.jba"];
        let forward = choose(names.iter().copied(), "mv_walk");
        let backward = choose(names.iter().rev().copied(), "mv_walk");
        assert_eq!(forward, Some("/a/mv_walk.jba"));
        assert_eq!(backward, forward);
    }

    #[test]
    fn an_empty_search_finds_nothing() {
        assert_eq!(choose(["/a/idle.jba"].into_iter(), "  "), None);
    }

    #[test]
    fn keyed_counts_the_skeleton_bones_a_clip_drives() {
        let clip = clip(vec![
            bone(Some("Bip01"), Quat::IDENTITY),
            bone(Some("head"), Quat::IDENTITY),
            // A 64-bit clip names no bones: the skeleton's order supplies them.
            bone(None, Quat::IDENTITY),
        ]);
        assert_eq!(keyed(&clip, &["Bip01", "head", "hand"]), 3);
        assert_eq!(keyed(&clip, &["Bip01", "tail"]), 1);
        assert_eq!(keyed(&clip, &[]), 0);
    }

    #[test]
    fn a_clip_that_ends_where_it_began_loops() {
        let still = clip(vec![bone(None, Quat::IDENTITY)]);
        assert_eq!(loop_gap(&still), (0.0, 0.0));
        assert!(loops(0.0, 0.0));

        let turned = clip(vec![bone(None, Quat::from_axis_degrees(V3::Z, 90.0))]);
        let (turn, moved) = loop_gap(&turned);
        assert!((turn - 90.0).abs() < 0.1, "{turn}");
        assert_eq!(moved, 0.0);
        assert!(!loops(turn, moved));
    }

    #[test]
    fn a_clip_that_walks_away_does_not_loop_even_turning_none_of_its_bones() {
        let mut away = bone(None, Quat::IDENTITY);
        away.translations[30] = V3::new(50.0, 0.0, 0.0);
        let (turn, moved) = loop_gap(&clip(vec![away]));
        assert_eq!(turn, 0.0);
        assert!((moved - 50.0).abs() < 1e-3, "{moved}");
        assert!(!loops(turn, moved), "3 cm is the limit");
        assert!(loops(turn, LOOP_MOVE_UNITS));
    }

    #[test]
    fn the_check_says_what_a_clip_is() {
        let check = Check {
            clip: "/anim/mv_walk_fwd.jba".into(),
            skeleton: SKELETON.into(),
            length: 1.0,
            fps: 30.0,
            frames: 31,
            clip_bones: 102,
            keyed_bones: 102,
            skeleton_bones: 137,
            loop_turn_degrees: 0.4,
            loop_move_units: 1.2,
            loops: true,
        };
        let lines = check.lines();
        assert!(
            lines[0].contains("1.00 s at 30 fps, 31 frames"),
            "{lines:?}"
        );
        assert!(
            lines[1].contains("102 of the humanoid skeleton's 137 are driven"),
            "{lines:?}"
        );
        assert!(lines[2].contains("loops"), "{lines:?}");
        assert!(!check.drives_nothing());

        let nothing = Check {
            keyed_bones: 0,
            ..check
        };
        assert!(nothing.drives_nothing());
        assert!(
            nothing
                .lines()
                .iter()
                .any(|line| line.contains("does not move")),
            "{:?}",
            nothing.lines()
        );
    }

    #[test]
    fn a_run_resolves_each_value_and_keeps_literals() {
        let answers = resolve(
            &[
                "find:cb_unarmed_idle ps_stand_reference",
                "find:mv_walk",
                "/a/fallback.jba",
            ],
            |query| match query {
                "cb_unarmed_idle" => None,
                "ps_stand_reference" => Some("/fonts/ps_stand_reference.jba".to_string()),
                "mv_walk" => Some("/anim/mv_walk.jba".to_string()),
                _ => None,
            },
        );
        assert_eq!(answers[0].as_deref(), Ok("/fonts/ps_stand_reference.jba"));
        assert_eq!(answers[1].as_deref(), Ok("/anim/mv_walk.jba"));
        assert_eq!(answers[2].as_deref(), Ok("/a/fallback.jba"));
    }

    #[test]
    fn a_search_naming_nothing_is_an_error_rather_than_a_path() {
        let answers = resolve(&["find:"], |_| None);
        let error = answers[0].as_ref().expect_err("it names nothing");
        assert!(error.contains("names nothing"), "{error}");
    }

    #[test]
    fn a_search_nothing_answers_says_what_to_do() {
        let answers = resolve(&["find:mv_walk_fwd mv_run_fwd"], |_| None);
        let error = answers[0].as_ref().expect_err("nothing answers it");
        assert!(error.contains("`mv_walk_fwd` or `mv_run_fwd`"), "{error}");
        assert!(error.contains("names <path>"), "{error}");
    }

    #[test]
    fn a_missing_dictionary_is_the_error_said() {
        let Err(error) = Names::open(Path::new("/nonexistent/dict.txt")) else {
            panic!("a missing dictionary opens")
        };
        assert!(error.starts_with("/nonexistent/dict.txt: "), "{error}");
    }

    #[test]
    fn a_named_dictionary_is_the_one_used() {
        assert_eq!(
            named(Some("  my-dict.txt ")),
            Some(PathBuf::from("my-dict.txt"))
        );
        assert_eq!(named(Some("   ")), None);
        assert_eq!(named(None), None);
        assert_eq!(
            dictionary(Some("my-dict.txt")),
            Some(PathBuf::from("my-dict.txt"))
        );
    }
}
