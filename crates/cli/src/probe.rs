//! `tor probe`: every headless check a session at the machine needs, in one
//! command and one folder, so the session is short.
//!
//! The area, the conversation and the head come from a preset
//! (`data/demo/ship.txt` by default), so the one command that starts the demo
//! checks the files behind it too. Each check runs `tor` itself, so its
//! report is exactly the one the same command prints by hand, and each report
//! lands in `<out>/<check>.json` — or `.txt` for the reports that print lines
//! — beside an `index.json` that names each file, its exit status and the
//! first line of anything it said on stderr.
//!
//! Without a game install the folder is still written, with every check's
//! failure in it: that is how the runner is tested before a session.

use std::path::{Path, PathBuf};
use std::process::Command;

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
/// content on it, then the conversation and the head. `--names` is passed to
/// every check that takes it, so the reports name what they find.
pub fn plan(
    area: &str,
    conversation: Option<&str>,
    face: Option<&str>,
    names: Option<&str>,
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
    let preset = match Preset::read(&ask.preset) {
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
        ask.names.as_deref(),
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

/// The folder's index: the preset, what it named, the demo's one command, and
/// every check with its file and status.
fn index(
    ask: &Ask,
    area: &str,
    conversation: Option<&str>,
    face: Option<&str>,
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
        "{{\"preset\":{},\"area\":{},\"conversation\":{},\"face\":{},\"viewer\":{},\"probes\":[{}]}}",
        json::str(&ask.preset.display().to_string()),
        json::str(area),
        optional(conversation),
        optional(face),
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
            None,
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
                "face"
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
    }

    #[test]
    fn without_a_conversation_or_face_those_checks_are_left_out() {
        let probes = plan("1", None, None, None);
        assert_eq!(probes.len(), 8);
        assert!(!names(&probes).contains(&"conversation"));
        assert!(!names(&probes).contains(&"face"));
    }

    #[test]
    fn a_names_dictionary_reaches_every_check() {
        let probes = plan("1", None, None, Some("dict.txt"));
        for probe in &probes {
            let tail = &probe.args[probe.args.len() - 2..];
            assert_eq!(tail, ["--names", "dict.txt"], "{:?}", probe.args);
        }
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
            &outcomes,
        );
        assert!(
            index.starts_with(r#"{"preset":"data/demo/ship.txt","area":"4611686051284476033","conversation":"cnv.droid.c2n2","face":null,"viewer":"./openhero --demo-ship""#),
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
