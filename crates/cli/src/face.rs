//! `tor face <npc.… | model>`: what a head's own skeleton carries for FaceFX,
//! read from the install without a window.
//!
//! The question it settles is whether a head model drawn from the game's files
//! has the bones a FaceFX actor moves (`fc_jaw`, `fc_brow`, …). A head without
//! them cannot be lip synced whatever an `.fxe` says, so this prints the
//! skeleton's face bones, how many of its vertices are weighted to a bone at
//! all, and, when an actor is read, which of the actor's own bones the head
//! lacks. Nothing is guessed at: a head that names no face bone is reported as
//! one, and an actor that cannot be read is named with its reason.

use fmt_swtor::{facefx, gr2};
use swtor_world::catalog::PrototypeCatalog;
use swtor_world::face::{self, Bones};
use tor_vfs::Install;

use crate::json;

/// What the command was asked.
pub struct Ask {
    /// An `npc.…`/`npp.…` record, or a model path (in the install, or a file).
    pub what: String,
    /// An actor: a body type (`bmaf`) or an `.fxa` path. Defaults to the body
    /// type of the head an NPC record resolves to.
    pub actor: Option<String>,
    pub json: bool,
}

pub fn show(install: &Install, ask: &Ask) {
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

/// One head, and what its skeleton carries.
struct Report {
    model: String,
    body_type: Option<String>,
    bones: Bones,
    /// The actor read, by path.
    actor: Option<String>,
    /// Why no actor was read, when one was wanted.
    actor_problem: Option<String>,
}

fn run(install: &Install, ask: &Ask) -> Result<Report, String> {
    let (model_path, body_type) = resolve(install, &ask.what)?;
    let model =
        gr2::read(&read(install, &model_path)?).map_err(|e| format!("{model_path}: {e}"))?;

    let wanted = ask
        .actor
        .clone()
        .or_else(|| body_type.as_deref().map(actor_file));
    let mut actor = None;
    let mut actor_path = None;
    let mut actor_problem = None;
    match wanted {
        None => actor_problem = Some("no body type to name one from; pass --actor".into()),
        Some(name) => {
            let path = actor_file(&name);
            match read(install, &path)
                .and_then(|bytes| facefx::read_actor(&bytes).map_err(|e| format!("{path}: {e}")))
            {
                Ok(read) => {
                    actor = Some(read);
                    actor_path = Some(path);
                }
                Err(e) => actor_problem = Some(e),
            }
        }
    }
    let bones = face::bones(&model, actor.as_ref());
    Ok(Report {
        model: model_path,
        body_type,
        bones,
        actor: actor_path,
        actor_problem,
    })
}

/// The model a command names: a `.gr2` path as given, or an `npc.…`/`npp.…`
/// record resolved to its head through the install.
fn resolve(install: &Install, what: &str) -> Result<(String, Option<String>), String> {
    if what.ends_with(".gr2") || what.contains('/') {
        return Ok((what.to_string(), None));
    }
    if what.starts_with("npc.") || what.starts_with("npp.") {
        let catalog = PrototypeCatalog::new(install);
        let head = swtor_world::appearance::head_for_record(install, &catalog, what)?;
        return Ok((head.mesh, Some(head.body_type)));
    }
    Err(format!(
        "{what}: name an npc.… record or a .gr2 path (a head model)"
    ))
}

/// An actor's path: a body type becomes its `.fxa` in the install, and a path
/// is taken as given.
fn actor_file(name: &str) -> String {
    if name.contains('/') || name.ends_with(".fxa") {
        name.to_string()
    } else {
        facefx::actor_path(name)
    }
}

fn read(install: &Install, path: &str) -> Result<Vec<u8>, String> {
    if path.starts_with("/resources/") {
        match install.read(path) {
            Some(Ok(bytes)) => Ok(bytes.into_owned()),
            Some(Err(e)) => Err(format!("{path}: {e}")),
            None => Err(format!("{path}: not in the install")),
        }
    } else {
        std::fs::read(path).map_err(|e| format!("{path}: {e}"))
    }
}

impl Report {
    fn lines(&self) -> Vec<String> {
        let bones = &self.bones;
        let mut out = vec![format!("model: {}", self.model)];
        if let Some(body_type) = &self.body_type {
            out.push(format!("body type: {body_type}"));
        }
        out.push(format!("bones: {}", bones.all.len()));
        out.push(format!(
            "face bones ({}*): {}",
            face::FACE_PREFIX,
            if bones.face.is_empty() {
                "none".to_string()
            } else {
                format!("{} — {}", bones.face.len(), bones.face.join(", "))
            }
        ));
        out.push(format!(
            "skinned vertices: {} of {}",
            bones.skinned, bones.vertices
        ));
        match (&self.actor, &self.actor_problem) {
            (Some(actor), _) => out.push(format!("actor: {actor} ({} bones)", bones.actor.len())),
            (None, Some(why)) => out.push(format!("actor: not read: {why}")),
            (None, None) => {}
        }
        if !bones.actor.is_empty() {
            out.push(format!(
                "missing from the head: {}",
                if bones.missing.is_empty() {
                    "none".to_string()
                } else {
                    bones.missing.join(", ")
                }
            ));
        }
        out.push(format!("verdict: {}", self.verdict()));
        out
    }

    fn verdict(&self) -> String {
        let bones = &self.bones;
        if !bones.carries_face() {
            "the head carries no fc_* bone, so FaceFX has nothing to move: lip sync needs another way in"
                .into()
        } else if !bones.actor.is_empty() && !bones.missing.is_empty() {
            format!(
                "the head carries face bones, but its actor names {} it does not have",
                bones.missing.len()
            )
        } else if bones.actor.is_empty() {
            "the head carries fc_* bones; pass --actor to compare them with an actor's own names"
                .into()
        } else {
            "the head carries every bone its actor names: its face can be posed".into()
        }
    }

    fn json(&self) -> String {
        let strings = |items: &[String]| {
            let parts: Vec<String> = items.iter().map(|s| json::str(s)).collect();
            format!("[{}]", parts.join(","))
        };
        format!(
            "{{\"model\":{},\"body_type\":{},\"bones\":{},\"face_bones\":{},\"skinned\":{},\"vertices\":{},\"actor\":{},\"actor_bones\":{},\"missing\":{},\"can_be_posed\":{}}}",
            json::str(&self.model),
            self.body_type
                .as_ref()
                .map_or_else(|| "null".to_string(), |t| json::str(t)),
            self.bones.all.len(),
            strings(&self.bones.face),
            self.bones.skinned,
            self.bones.vertices,
            self.actor
                .as_ref()
                .map_or_else(|| "null".to_string(), |a| json::str(a)),
            strings(&self.bones.actor),
            strings(&self.bones.missing),
            self.bones.can_be_posed(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_path_is_taken_as_given() {
        let root = std::env::temp_dir().join(format!(
            "openhero-face-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        let install = Install::open(&root).unwrap();
        assert_eq!(
            resolve(&install, "/resources/art/head.gr2").unwrap(),
            ("/resources/art/head.gr2".to_string(), None)
        );
        assert_eq!(
            resolve(&install, "heads/test.gr2").unwrap(),
            ("heads/test.gr2".to_string(), None)
        );
        assert!(
            resolve(&install, "npc.something").is_err(),
            "no such record"
        );
        assert!(
            resolve(&install, "bmaf").is_err(),
            "a body type is not a head"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_actor_is_a_body_type_or_a_path() {
        assert_eq!(actor_file("bmaf"), "/resources/server/facefx/bmaf_base.fxa");
        assert_eq!(
            actor_file("/resources/server/facefx/bmaf_base.fxa"),
            "/resources/server/facefx/bmaf_base.fxa"
        );
        assert_eq!(actor_file("local/actor.fxa"), "local/actor.fxa");
    }

    #[test]
    fn the_verdict_names_what_is_missing() {
        let report = |face: &[&str], actor: &[&str], missing: &[&str]| Report {
            model: "head.gr2".into(),
            body_type: None,
            bones: Bones {
                face: face.iter().map(|s| (*s).to_string()).collect(),
                actor: actor.iter().map(|s| (*s).to_string()).collect(),
                missing: missing.iter().map(|s| (*s).to_string()).collect(),
                ..Bones::default()
            },
            actor: None,
            actor_problem: None,
        };
        assert!(report(&[], &[], &[]).verdict().contains("no fc_* bone"));
        assert!(
            report(&["fc_jaw"], &[], &[])
                .verdict()
                .contains("pass --actor")
        );
        assert!(
            report(&["fc_jaw"], &["fc_jaw", "fc_tongue"], &["fc_tongue"])
                .verdict()
                .contains("1 it does not have")
        );
        assert!(
            report(&["fc_jaw"], &["fc_jaw"], &[])
                .verdict()
                .contains("can be posed")
        );
    }
}
