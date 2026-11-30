//! `tor skin <npc.… | head.gr2>`: a head's vertices mapped onto the body
//! skeleton it hangs from, read without a window.
//!
//! A SWTOR head carries no skeleton of its own: its meshes name the bones they
//! are skinned to, and those bones belong to the body type's skeleton. This
//! prints the mapping — how many vertices, how many of the skeleton's joints
//! they use, the bones the head names that the skeleton lacks, and the worst
//! distance a vertex moves when the rest pose is skinned back — so the data is
//! checked before a renderer is asked to draw it.

use fmt_swtor::gr2;
use swtor_world::clips::SKELETON;
use swtor_world::skin;
use tor_vfs::Install;

use crate::face::{load, parse, read_install};
use crate::json;

/// What the command was asked.
pub struct Ask {
    /// An `npc.…`/`npp.…` record or a head's `.gr2`.
    pub what: String,
    pub json: bool,
}

pub fn show(install: Option<&Install>, ask: &Ask) {
    match run(install, ask) {
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
        Ok(report) => {
            if ask.json {
                println!("{}", report.json());
            } else {
                for line in report.lines() {
                    println!("{line}");
                }
            }
        }
    }
}

struct Report {
    source: String,
    body_type: Option<String>,
    /// How many bones the skeleton has.
    bones: usize,
    vertices: usize,
    joints_used: Vec<String>,
    unweighted: usize,
    missing: Vec<String>,
    /// The worst distance, in metres, between a stored vertex and the same
    /// vertex skinned in the rest pose.
    rest_error: f32,
}

fn run(install: Option<&Install>, ask: &Ask) -> Result<Report, String> {
    let source = parse(&ask.what);
    let loaded = load(&source, install)?;
    let install = install.ok_or_else(|| {
        format!(
            "{}: a body skeleton is read from a game install; set OPENHERO_GAME_DIR",
            loaded.label
        )
    })?;
    let bytes = read_install(install, SKELETON)?;
    let skeleton = gr2::read(&bytes).map_err(|e| format!("{SKELETON}: {e}"))?;
    let skin = skin::skin_of(&loaded.model, &skeleton);
    let stored = skin.positions.clone();
    let drawn = skin::skinned(&skin, &skin::rest_world(&skeleton));
    let rest_error = drawn
        .iter()
        .zip(&stored)
        .flat_map(|(drawn, stored)| [0, 1, 2].map(|k| (drawn[k] - stored[k]).abs()))
        .fold(0.0f32, f32::max);
    let joints_used = skin
        .used()
        .into_iter()
        .filter_map(|i| skin.joints.get(i).cloned())
        .collect();
    Ok(Report {
        source: loaded.label,
        body_type: loaded.body_type,
        bones: skeleton.skeleton.len(),
        vertices: skin.vertices(),
        joints_used,
        unweighted: skin::unweighted(&skin),
        missing: skin.missing,
        rest_error,
    })
}

impl Report {
    fn lines(&self) -> Vec<String> {
        let mut out = vec![format!("source: {}", self.source)];
        if let Some(body_type) = &self.body_type {
            out.push(format!("body type: {body_type}"));
        }
        out.push(format!("skeleton: {SKELETON} ({} bones)", self.bones));
        out.push(format!(
            "skin: {} vertices on {} of the skeleton's {} bones",
            self.vertices,
            self.joints_used.len(),
            self.bones
        ));
        out.push(format!("joints used: {}", self.joints_used.join(", ")));
        out.push(format!("skin: {} vertices name no bone", self.unweighted));
        out.push(if self.missing.is_empty() {
            "skin: every bone the head names is in the skeleton".into()
        } else {
            format!(
                "skin: {} bones the skeleton lacks: {}",
                self.missing.len(),
                self.missing.join(", ")
            )
        });
        out.push(format!(
            "skin: at rest the worst vertex moves {:.3} m",
            self.rest_error
        ));
        out
    }

    fn json(&self) -> String {
        let joints: Vec<String> = self.joints_used.iter().map(|j| json::str(j)).collect();
        let missing: Vec<String> = self.missing.iter().map(|j| json::str(j)).collect();
        let fields = [
            ("source", json::str(&self.source)),
            (
                "body_type",
                self.body_type
                    .as_deref()
                    .map_or_else(|| "null".to_string(), json::str),
            ),
            ("bones", self.bones.to_string()),
            ("vertices", self.vertices.to_string()),
            ("joints_used", format!("[{}]", joints.join(","))),
            ("unweighted", self.unweighted.to_string()),
            ("missing", format!("[{}]", missing.join(","))),
            ("rest_error", format!("{:.6}", self.rest_error)),
        ];
        let parts: Vec<String> = fields
            .iter()
            .map(|(name, value)| format!("{}:{value}", json::str(name)))
            .collect();
        format!("{{{}}}", parts.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(rest_error: f32, missing: Vec<String>) -> Report {
        Report {
            source: "/tmp/head.gr2".into(),
            body_type: Some("bmn".into()),
            bones: 140,
            vertices: 2,
            joints_used: vec!["Head".into(), "fc_jaw".into()],
            unweighted: 0,
            missing,
            rest_error,
        }
    }

    #[test]
    fn a_report_says_how_far_the_rest_pose_moves_a_vertex() {
        let lines = report(0.0, Vec::new()).lines();
        assert_eq!(
            lines[2],
            "skeleton: /resources/art/dynamic/spec/bmanew_skeleton.gr2 (140 bones)"
        );
        assert_eq!(
            lines[3],
            "skin: 2 vertices on 2 of the skeleton's 140 bones"
        );
        assert_eq!(lines[4], "joints used: Head, fc_jaw");
        assert_eq!(lines[5], "skin: 0 vertices name no bone");
        assert_eq!(
            lines[6],
            "skin: every bone the head names is in the skeleton"
        );
        assert_eq!(lines[7], "skin: at rest the worst vertex moves 0.000 m");
    }

    #[test]
    fn a_bone_the_skeleton_lacks_is_named() {
        let lines = report(0.0, vec!["fc_wrinkle4".into()]).lines();
        assert_eq!(lines[6], "skin: 1 bones the skeleton lacks: fc_wrinkle4");
    }

    #[test]
    fn the_json_names_the_numbers() {
        let json = report(0.0004, vec!["gone".into()]).json();
        assert!(
            json.contains(r#""joints_used":["Head","fc_jaw"]"#),
            "{json}"
        );
        assert!(json.contains(r#""missing":["gone"]"#), "{json}");
        assert!(json.contains(r#""rest_error":0.000400"#), "{json}");
    }
}
