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
//! The dictionary is the file `tor --names` takes: one path a line, or the
//! community's `ph#sh#path#crc`. `OPENHERO_NAMES` or the preset's `names`
//! key points at one; without either, the usual names a dictionary is saved
//! under are tried ([`DICTIONARIES`]).

use std::path::{Path, PathBuf};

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

/// What to do when a `find:` value cannot be answered, said the same way by
/// the viewer and `tor probe`.
pub const HINT: &str = "set `names <path>` in the demo's preset (or OPENHERO_NAMES) to the hash dictionary `tor --names` takes, or set the value to a clip's path or 16-hex hash (`tor ls <text> --names dict.txt` lists candidates)";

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

/// An install with a dictionary's names loaded: what a search runs over.
pub struct Names {
    install: Install,
}

impl Names {
    /// Reads `dictionary` and loads it into the install. The dictionary is
    /// read first, so a wrong `names` path is the error said, rather than the
    /// install it would have been searched in. An empty dictionary is an
    /// error too, rather than an install that answers nothing.
    pub fn open(dictionary: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dictionary)
            .map_err(|error| format!("{}: {error}", dictionary.display()))?;
        let root = Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
        let mut install = Install::open(&root).map_err(|error| error.to_string())?;
        if install.load_names(&text) == 0 {
            return Err(format!("{}: no file names", dictionary.display()));
        }
        Ok(Self { install })
    }

    /// The best named `.jba` holding `query`.
    pub fn find(&self, query: &str) -> Option<String> {
        let names = self
            .install
            .iter()
            .filter_map(|(hash, _)| self.install.name(*hash));
        choose(names, query).map(str::to_string)
    }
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
