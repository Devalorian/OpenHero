//! `tor probe`: every headless check a session at the machine needs, in one
//! command and one folder, so the session is short.
//!
//! The area, the conversation, the head and the whole look come from a
//! preset (`data/demo/ship.txt` by default), so the one command that starts
//! the demo checks the files behind it too. Each check runs `tor` itself, so its
//! report is exactly the one the same command prints by hand, and each report
//! lands in `<out>/<check>.json` — or `.txt` for the reports that print lines
//! — beside an `index.json` that names each file, its exit status and the
//! first line of anything it said on stderr.
//!
//! Without a game install the folder is still written, with every check's
//! failure in it: that is how the runner is tested before a session.

use std::path::{Path, PathBuf};
use std::process::Command;

use swtor_world::clips;
use swtor_world::preset::{self, Preset};

use crate::json;

/// What to probe: the preset that names the area and conversation, where the
/// reports go, and what overrides the preset.
pub struct Ask {
    pub preset: PathBuf,
    pub out: PathBuf,
    pub area: Option<String>,
    pub conversation: Option<String>,
    pub names: Option<String>,
}

/// One check: the name it is reported under, the file it writes, and the
/// `tor` arguments that make it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub name: String,
    pub file: String,
    pub args: Vec<String>,
}

/// The checks, in the order a session wants them: the area's own files first,
/// then its materials and what the frame hides, then its collision and the
/// content on it, then the conversation, the head and the whole look.
/// `--names` is passed to every check that takes it, so the reports name what
/// they find.
pub fn plan(
    area: &str,
    conversation: Option<&str>,
    face: Option<&str>,
    outfit: Option<&str>,
    names: Option<&str>,
    clips: &[(String, String)],
) -> Vec<Probe> {
    let one = |name: &str, file: &str, args: &[&str]| Probe {
        name: name.into(),
        file: file.into(),
        args: args
            .iter()
            .map(|arg| (*arg).to_string())
            .chain(
                names
                    .into_iter()
                    .flat_map(|names| ["--names".to_string(), names.to_string()]),
            )
            .collect(),
    };
    let mut probes = vec![
        one("area", "area.txt", &["area", area]),
        one("lights", "lights.json", &["lights", area, "--json"]),
        one(
            "materials",
            "materials.json",
            &["materials", area, "--json"],
        ),
        one(
            "occlusion",
            "occlusion.json",
            &["occlusion", area, "--sweep", "--json"],
        ),
        one("walk", "walk.json", &["walk", area, "--json"]),
        one("spawners", "spawners.json", &["spawners", area, "--json"]),
        one("coverage", "coverage.json", &["coverage", area, "--json"]),
        one("palette", "palette.txt", &["palette", "--area", area]),
    ];
    if let Some(conversation) = conversation {
        probes.push(one(
            "conversation",
            "conversation.txt",
            &["cnv", conversation, "--text"],
        ));
    }
    if let Some(face) = face {
        probes.push(one("face", "face.json", &["face", face, "--json"]));
    }
    // The demo's clips, measured against the humanoid skeleton: what the
    // viewer will play, and whether each is a humanoid clip that loops.
    for (name, path) in clips {
        probes.push(Probe {
            name: format!("{name}-clip"),
            file: format!("{name}-clip.json"),
            args: vec!["clip".into(), path.clone(), "--json".into()],
        });
    }
    if let Some(outfit) = outfit {
        probes.push(one("outfit", "outfit.json", &["outfit", outfit, "--json"]));
    }
    probes
}

/// What one check did: its report, whether the check passed, and what it said
/// on stderr (kept in a file of its own, with the first line in the index).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub name: String,
    pub file: String,
    pub ok: bool,
    pub bytes: usize,
    pub error: Option<String>,
    pub stderr_file: Option<String>,
}

/// Runs the session's checks and writes the folder. Returns the exit status:
/// zero when every check passed, one when any did not, two when the request
/// itself cannot run (no preset, no area, no folder).
pub fn run(ask: Ask) -> i32 {
    let preset = match Preset::read(&preset::beside_program(ask.preset.clone())) {
        Ok(preset) => preset,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let Some(area) = ask
        .area
        .clone()
        .or_else(|| preset.get("area").map(str::to_string))
    else {
        eprintln!(
            "probe: no area: give one (`tor probe <area id>`) or set `area` in {}",
            ask.preset.display()
        );
        return 2;
    };
    let conversation = ask
        .conversation
        .clone()
        .or_else(|| preset.get("conversation").map(str::to_string));
    let face = preset.get("face").map(str::to_string);
    let (clips_json, clip_lines, clip_paths) = clip_index(&preset, ask.names.as_deref());
    // The look the session assembles: its own preset key, else the record the
    // face check already names.
    let outfit = preset
        .get("outfit")
        .map(str::to_string)
        .or_else(|| face.clone());
    if let Err(error) = std::fs::create_dir_all(&ask.out) {
        eprintln!("{}: {error}", ask.out.display());
        return 2;
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            eprintln!("probe: this binary's own path: {error}");
            return 2;
        }
    };
    let probes = plan(
        &area,
        conversation.as_deref(),
        face.as_deref(),
        outfit.as_deref(),
        ask.names.as_deref(),
        &clip_paths,
    );
    let outcomes: Vec<Outcome> = probes
        .iter()
        .map(|probe| run_one(&exe, &ask.out, probe))
        .collect();
    let index_path = ask.out.join("index.json");
    let index = index(
        &ask,
        &area,
        conversation.as_deref(),
        face.as_deref(),
        &clips_json,
        &outcomes,
    );
    if let Err(error) = std::fs::write(&index_path, index) {
        eprintln!("{}: {error}", index_path.display());
        return 2;
    }
    println!(
        "probe: {} checks into {}",
        outcomes.len(),
        ask.out.display()
    );
    for outcome in &outcomes {
        println!(
            "  {}  {:<13} {} ({} bytes)",
            if outcome.ok { "ok  " } else { "FAIL" },
            outcome.name,
            outcome.file,
            outcome.bytes
        );
        if let Some(error) = &outcome.error {
            println!("        {error}");
        }
    }
    for line in &clip_lines {
        println!("  {line}");
    }
    if let Some(hint) = names_hint(&preset, ask.names.as_deref(), &ask.preset) {
        println!("  {hint}");
    }
    println!("  viewer: {}", viewer_command(&ask));
    if let Some(names) = &ask.names {
        println!("  names: {names}");
    }
    let failed = outcomes.iter().filter(|outcome| !outcome.ok).count();
    if failed == 0 {
        0
    } else {
        println!(
            "{failed} of {} checks failed; the reports and their stderr are in {}",
            outcomes.len(),
            ask.out.display()
        );
        1
    }
}

/// One check, run as this binary with the check's own arguments: the report
/// is the same text `tor` prints by hand.
fn run_one(exe: &Path, out: &Path, probe: &Probe) -> Outcome {
    let path = out.join(&probe.file);
    match Command::new(exe).args(&probe.args).output() {
        Ok(output) => {
            let wrote = std::fs::write(&path, &output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stderr = stderr.trim();
            let stderr_file = if stderr.is_empty() {
                None
            } else {
                let file = format!(
                    "{}.err",
                    path.file_stem().unwrap_or_default().to_string_lossy()
                );
                std::fs::write(out.join(&file), stderr.as_bytes())
                    .ok()
                    .map(|()| file)
            };
            let failed = |why: String| Outcome {
                name: probe.name.clone(),
                file: probe.file.clone(),
                ok: false,
                bytes: output.stdout.len(),
                error: Some(why),
                stderr_file: stderr_file.clone(),
            };
            if let Err(error) = wrote {
                return failed(format!("{}: {error}", path.display()));
            }
            if output.status.success() {
                Outcome {
                    name: probe.name.clone(),
                    file: probe.file.clone(),
                    ok: true,
                    bytes: output.stdout.len(),
                    error: None,
                    stderr_file,
                }
            } else if stderr.is_empty() {
                failed(format!("exited {}", output.status))
            } else {
                failed(first_line(stderr))
            }
        }
        Err(error) => Outcome {
            name: probe.name.clone(),
            file: probe.file.clone(),
            ok: false,
            bytes: 0,
            error: Some(error.to_string()),
            stderr_file: None,
        },
    }
}

/// The first line that says something, for the index's one-line error.
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// The demo's clips, resolved the way `--demo-ship` resolves them, so the
/// folder says which files the viewer will animate before it opens. Returns
/// the index's JSON and the lines the terminal shows.
fn clip_index(
    preset: &Preset,
    names: Option<&str>,
) -> (String, Vec<String>, Vec<(String, String)>) {
    let dictionary = clips::dictionary(names.or(preset.get("names")));
    let values = [
        (
            "idle",
            preset
                .get("idle_clip")
                .map(str::to_string)
                .or_else(|| std::env::var("OPENHERO_IDLE_CLIP").ok()),
        ),
        (
            "walk",
            preset
                .get("walk_clip")
                .map(str::to_string)
                .or_else(|| std::env::var("OPENHERO_WALK_CLIP").ok()),
        ),
    ];
    let mut lines = Vec::new();
    let searched = values
        .iter()
        .any(|(_, value)| value.as_deref().is_some_and(clips::searches));
    let mut names_error: Option<String> = None;
    let named = if searched {
        match dictionary.as_deref() {
            // Without a dictionary, the install's own animation lists name
            // its clips.
            None => match clips::Names::from_game() {
                Ok(named) => Some(named),
                Err(error) => {
                    names_error = Some(error);
                    None
                }
            },
            Some(path) => match clips::Names::open(path) {
                Ok(named) => Some(named),
                Err(error) => {
                    names_error = Some(error);
                    None
                }
            },
        }
    } else {
        None
    };
    if named.is_some() {
        lines.push(match dictionary.as_deref() {
            Some(path) => format!("clips: names from {}", path.display()),
            None => "clips: names from the install's own animation lists".to_string(),
        });
    }
    let mut fields = vec![
        format!(
            "\"dictionary\":{}",
            dictionary.as_ref().map_or_else(
                || "null".to_string(),
                |path| json::str(&path.display().to_string())
            )
        ),
        format!(
            "\"error\":{}",
            names_error
                .as_deref()
                .map_or_else(|| "null".to_string(), json::str)
        ),
    ];
    let mut found = 0;
    let mut resolved_paths = Vec::new();
    for (name, value) in &values {
        let Some(value) = value else { continue };
        found += 1;
        let answer = if let Some(named) = &named {
            clips::resolve(&[value.as_str()], |query| named.find(query))
                .pop()
                .unwrap_or_else(|| Ok(value.clone()))
        } else if clips::searches(value) {
            Err(format!(
                "{}; {}",
                names_error
                    .as_deref()
                    .unwrap_or("no names dictionary found"),
                clips::HINT
            ))
        } else {
            Ok(value.clone())
        };
        match &answer {
            Ok(path) => {
                if clips::searches(value) {
                    lines.push(format!("clips: {name} {value} -> {path}"));
                } else {
                    lines.push(format!("clips: {name} {path}"));
                }
                resolved_paths.push(((*name).to_string(), path.clone()));
            }
            Err(error) => lines.push(format!("clips: {name} {value}: {error}")),
        }
        fields.push(format!(
            "\"{name}\":{{\"value\":{},\"path\":{},\"error\":{}}}",
            json::str(value),
            match &answer {
                Ok(path) => json::str(path),
                Err(_) => "null".to_string(),
            },
            match &answer {
                Ok(_) => "null".to_string(),
                Err(error) => json::str(error),
            },
        ));
    }
    if found == 0 {
        fields.push("\"note\":\"the preset names no clips\"".to_string());
    }
    (format!("{{{}}}", fields.join(",")), lines, resolved_paths)
}

/// What to add to the preset when only `--names` gave the checks a
/// dictionary, so `--demo-ship` reads the same one: the probe's flag lives
/// only as long as its run, the preset line does not.
fn names_hint(preset: &Preset, names: Option<&str>, preset_path: &Path) -> Option<String> {
    let names = names?;
    if preset.get("names").is_some() {
        return None;
    }
    let searched = ["idle_clip", "walk_clip"]
        .iter()
        .any(|key| preset.get(key).is_some_and(clips::searches));
    searched.then(|| {
        format!(
            "clips: add `names {names}` to {} so --demo-ship reads this dictionary too",
            preset_path.display()
        )
    })
}

/// The folder's index: the preset, what it named, the demo's clips and
/// command, and every check with its file and status.
fn index(
    ask: &Ask,
    area: &str,
    conversation: Option<&str>,
    face: Option<&str>,
    clips: &str,
    outcomes: &[Outcome],
) -> String {
    let optional = |value: Option<&str>| value.map_or_else(|| "null".to_string(), json::str);
    let rows: Vec<String> = outcomes
        .iter()
        .map(|outcome| {
            format!(
                "{{\"name\":{},\"file\":{},\"ok\":{},\"bytes\":{},\"error\":{},\"stderr_file\":{}}}",
                json::str(&outcome.name),
                json::str(&outcome.file),
                outcome.ok,
                outcome.bytes,
                optional(outcome.error.as_deref()),
                optional(outcome.stderr_file.as_deref()),
            )
        })
        .collect();
    format!(
        "{{\"preset\":{},\"area\":{},\"conversation\":{},\"face\":{},\"clips\":{},\"viewer\":{},\"probes\":[{}]}}",
        json::str(&ask.preset.display().to_string()),
        json::str(area),
        optional(conversation),
        optional(face),
        clips,
        json::str(&viewer_command(ask)),
        rows.join(",")
    )
}

/// The one command that starts the demo this folder checks.
fn viewer_command(ask: &Ask) -> String {
    if ask.preset == preset::path(preset::SHIP) {
        "./openhero --demo-ship".to_string()
    } else {
        format!("./openhero --demo-ship --preset {}", ask.preset.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(probes: &[Probe]) -> Vec<&str> {
        probes.iter().map(|probe| probe.name.as_str()).collect()
    }

    #[test]
    fn the_session_checks_the_ship_and_writes_json_where_it_has_it() {
        let probes = plan(
            "4611686051284476033",
            Some("cnv.droid.c2n2"),
            Some("npc.droid"),
            Some("npc.droid"),
            None,
            &[],
        );
        assert_eq!(
            names(&probes),
            [
                "area",
                "lights",
                "materials",
                "occlusion",
                "walk",
                "spawners",
                "coverage",
                "palette",
                "conversation",
                "face",
                "outfit"
            ]
        );
        let occlusion = &probes[3];
        assert_eq!(
            occlusion.args,
            ["occlusion", "4611686051284476033", "--sweep", "--json"]
        );
        assert_eq!(occlusion.file, "occlusion.json");
        // The report that prints lines keeps its text; the rest are JSON.
        assert_eq!(probes[0].file, "area.txt");
        assert_eq!(probes[7].file, "palette.txt");
        assert_eq!(probes[8].file, "conversation.txt");
        assert_eq!(probes[9].file, "face.json");
        assert_eq!(probes[10].file, "outfit.json");
        assert_eq!(probes[10].args, ["outfit", "npc.droid", "--json"]);
    }

    #[test]
    fn without_a_conversation_face_or_look_those_checks_are_left_out() {
        let probes = plan("1", None, None, None, None, &[]);
        assert_eq!(probes.len(), 8);
        assert!(!names(&probes).contains(&"conversation"));
        assert!(!names(&probes).contains(&"face"));
        assert!(!names(&probes).contains(&"outfit"));
    }

    #[test]
    fn the_look_can_be_its_own_record_or_omitted_with_no_face() {
        let probes = plan("1", None, None, Some("npp.look"), None, &[]);
        assert_eq!(names(&probes).last(), Some(&"outfit"));
        assert_eq!(
            probes.last().unwrap().args,
            ["outfit", "npp.look", "--json"]
        );
    }

    #[test]
    fn a_names_dictionary_reaches_every_check() {
        let probes = plan("1", None, None, Some("npp.look"), Some("dict.txt"), &[]);
        for probe in &probes {
            let tail = &probe.args[probe.args.len() - 2..];
            assert_eq!(tail, ["--names", "dict.txt"], "{:?}", probe.args);
        }
    }

    #[test]
    fn the_demo_s_clips_are_measured_after_the_area_s_own_checks() {
        let clips = [("idle".to_string(), "/anim/idle.jba".to_string())];
        let probes = plan("1", None, None, None, None, &clips);
        let last = probes.last().expect("a clip check");
        assert_eq!(last.name, "idle-clip");
        assert_eq!(last.file, "idle-clip.json");
        assert_eq!(last.args, ["clip", "/anim/idle.jba", "--json"]);
    }

    #[test]
    fn the_index_names_every_file_and_what_failed() {
        let ask = Ask {
            preset: preset::path(preset::SHIP),
            out: PathBuf::from("tor-artifacts/demo"),
            area: None,
            conversation: None,
            names: None,
        };
        let outcomes = [
            Outcome {
                name: "area".into(),
                file: "area.txt".into(),
                ok: true,
                bytes: 12,
                error: None,
                stderr_file: None,
            },
            Outcome {
                name: "walk".into(),
                file: "walk.json".into(),
                ok: false,
                bytes: 0,
                error: Some("no game install found".into()),
                stderr_file: Some("walk.err".into()),
            },
        ];
        let index = index(
            &ask,
            "4611686051284476033",
            Some("cnv.droid.c2n2"),
            None,
            r#"{"dictionary":null,"error":null}"#,
            &outcomes,
        );
        assert!(
            index.starts_with(r#"{"preset":"data/demo/ship.txt","area":"4611686051284476033","conversation":"cnv.droid.c2n2","face":null,"clips":{"dictionary":null,"error":null},"viewer":"./openhero --demo-ship""#),
            "{index}"
        );
        assert!(
            index.contains(r#"{"name":"walk","file":"walk.json","ok":false,"bytes":0,"error":"no game install found","stderr_file":"walk.err"}"#),
            "{index}"
        );
        assert!(
            index.ends_with(r#"{"name":"walk","file":"walk.json","ok":false,"bytes":0,"error":"no game install found","stderr_file":"walk.err"}]}"#),
            "{index}"
        );
    }

    #[test]
    fn the_index_says_which_clips_the_demo_will_play() {
        // Literal clips, so the answer does not depend on an install being
        // present: the shape is what this checks, not the search.
        let preset =
            Preset::parse("idle_clip /clips/idle.jba\nwalk_clip /clips/walk.jba\n").unwrap();
        let (json, lines, resolved) = clip_index(&preset, Some("/nonexistent/dict.txt"));
        assert!(
            json.contains(r#""dictionary":"/nonexistent/dict.txt""#),
            "{json}"
        );
        assert!(json.contains(r#""error":null"#), "{json}");
        assert!(
            json.contains(
                r#""idle":{"value":"/clips/idle.jba","path":"/clips/idle.jba","error":null}"#
            ),
            "{json}"
        );
        assert!(
            json.contains(
                r#""walk":{"value":"/clips/walk.jba","path":"/clips/walk.jba","error":null}"#
            ),
            "{json}"
        );
        assert!(
            lines.iter().all(|line| !line.contains("names <path>")),
            "{lines:?}"
        );
        // Both literal clips are checked as they are.
        assert_eq!(
            resolved,
            [
                ("idle".to_string(), "/clips/idle.jba".to_string()),
                ("walk".to_string(), "/clips/walk.jba".to_string()),
            ]
        );
    }

    #[test]
    fn a_preset_without_clips_says_so() {
        let preset = Preset::parse("area 1\n").unwrap();
        let (json, lines, resolved) = clip_index(&preset, None);
        assert!(
            json.contains(r#""note":"the preset names no clips""#),
            "{json}"
        );
        assert!(lines.is_empty(), "{lines:?}");
        assert!(resolved.is_empty(), "{resolved:?}");
    }

    #[test]
    fn a_dictionary_only_the_flag_named_is_offered_to_the_preset() {
        let preset =
            Preset::parse("idle_clip find:ps_stand_reference\nwalk_clip /clips/walk.jba\n")
                .unwrap();
        let hint = names_hint(&preset, Some("dict.txt"), Path::new("data/demo/ship.txt"))
            .expect("the preset does not name one yet");
        assert!(hint.contains("`names dict.txt`"), "{hint}");
        assert!(hint.contains("data/demo/ship.txt"), "{hint}");
        // Named already, or no search to resolve: nothing to add.
        let named = Preset::parse("names hashes.txt\nidle_clip find:x\n").unwrap();
        assert_eq!(
            names_hint(&named, Some("dict.txt"), Path::new("ship.txt")),
            None
        );
        let literal = Preset::parse("idle_clip /clips/idle.jba\n").unwrap();
        assert_eq!(
            names_hint(&literal, Some("dict.txt"), Path::new("ship.txt")),
            None
        );
        assert_eq!(names_hint(&preset, None, Path::new("ship.txt")), None);
    }

    #[test]
    fn another_preset_is_named_in_the_demo_command() {
        let ask = Ask {
            preset: PathBuf::from("my-ship.txt"),
            out: PathBuf::from("tor-artifacts/demo"),
            area: None,
            conversation: None,
            names: None,
        };
        assert_eq!(
            viewer_command(&ask),
            "./openhero --demo-ship --preset my-ship.txt"
        );
    }

    #[test]
    fn the_first_useful_line_names_a_failure() {
        assert_eq!(
            first_line("\n  \nno game install found; set OPENHERO_GAME_DIR\n"),
            "no game install found; set OPENHERO_GAME_DIR"
        );
        assert_eq!(first_line(""), "");
    }
}
