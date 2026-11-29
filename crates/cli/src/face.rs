//! `tor face <npc.… | model>`: what a head's own skeleton carries for FaceFX,
//! read without a window — and, for a loose model or a copied `.tor`, without a
//! game install.
//!
//! The question it settles is whether a head model drawn from the game's files
//! has the bones a FaceFX actor moves (`fc_jaw`, `fc_brow`, …). A head without
//! them cannot be lip synced whatever an `.fxe` says, so this prints the
//! skeleton's face bones, how many of its vertices are weighted to a bone at
//! all, and, when an actor is read, which of the actor's own bones the head
//! lacks. Nothing is guessed at: a head that names no face bone is reported as
//! one, and an actor that cannot be read is named with its reason.
//!
//! A `.tor` keeps no names, only a hash of each path, so a bundle is named
//! either by the path of the file inside it (`swtor_main_art_dynamic_1.tor:/resources/...gr2`)
//! or whole, in which case every entry small enough to be a model is read and
//! the ones with a skeleton are reported. Without a game install a loose
//! `.gr2` and a loose `.fxa` are all a check needs.

use std::path::{Path, PathBuf};

use fmt_swtor::facefx::{self, Actor};
use fmt_swtor::gr2;
use swtor_world::catalog::PrototypeCatalog;
use swtor_world::face::{self, Bones};
use tor_vfs::Install;
use tor_vfs::hash;
use tor_vfs::myp;

use crate::json;

/// The biggest entry a bundle scan inflates looking for a model. A head is
/// small; a texture or a movie is not, and inflating a whole archive to look
/// at a film is minutes wasted.
const SCAN_LIMIT: u32 = 64 << 20;

/// The four bytes every `.gr2` starts with (`GAWB`), and what `gr2::read`
/// checks first.
const GR2_MAGIC: &[u8; 4] = b"GAWB";

/// What the command was asked.
pub struct Ask {
    /// An `npc.…`/`npp.…` record, a `.gr2`, a copied `.tor`, or a body type.
    pub what: String,
    /// An actor: a body type (`bmaf`), an `.fxa`, or an entry in a `.tor`.
    pub actor: Option<String>,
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

/// What the first argument names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    /// An `npc.…`/`npp.…` record: the install resolves it to a head.
    Record(String),
    /// A model or actor file on disk.
    File(PathBuf),
    /// A file inside a copied `.tor`, by its path in the archive.
    Entry { bundle: PathBuf, path: String },
    /// A whole copied `.tor`: scanned for models.
    Bundle(PathBuf),
    /// A body type (`bmaf`): names an actor, not a head.
    Body(String),
}

fn parse(what: &str) -> Source {
    if let Some((bundle, inside)) = what.split_once(".tor:") {
        let path = if inside.starts_with('/') {
            inside.to_string()
        } else {
            format!("/{inside}")
        };
        return Source::Entry {
            bundle: PathBuf::from(format!("{bundle}.tor")),
            path,
        };
    }
    if what.ends_with(".tor") {
        return Source::Bundle(PathBuf::from(what));
    }
    if what.ends_with(".gr2") || what.ends_with(".fxa") || what.contains('/') || what.contains('\\')
    {
        return Source::File(PathBuf::from(what));
    }
    if what.starts_with("npc.") || what.starts_with("npp.") {
        return Source::Record(what.to_string());
    }
    Source::Body(what.to_string())
}

/// One head: where it came from and what its skeleton carries.
#[derive(Debug)]
struct Head {
    label: String,
    bones: Bones,
}

/// One head, or every head a bundle holds, and the actor they were read with.
#[derive(Debug)]
struct Report {
    source: String,
    body_type: Option<String>,
    /// Entries in a scanned bundle, and how many were too big to try.
    scanned: Option<(usize, usize)>,
    heads: Vec<Head>,
    /// The actor read and the bones it names.
    actor: Option<(String, Vec<String>)>,
    /// Why no actor was read, when one was wanted.
    actor_problem: Option<String>,
    /// A source that is not a head (a body type), and how to check one.
    note: Option<String>,
}

fn run(install: Option<&Install>, ask: &Ask) -> Result<Report, String> {
    let source = parse(&ask.what);
    if let Source::Body(body) = &source {
        let (actor, actor_problem) = read_actor(ask.actor.as_deref(), install, Some(body));
        return Ok(Report {
            source: format!("{body}: a body type, not a head model"),
            body_type: Some(body.clone()),
            scanned: None,
            heads: Vec::new(),
            actor: count(actor),
            actor_problem,
            note: Some(
                "a body type names a FaceFX actor, not a head: pass a head to check its own bones — \
                 `tor face <npc.… | head.gr2 | bundle.tor[:/path/inside.gr2]>`"
                    .into(),
            ),
        });
    }

    // A single model first, so a record can name the body type its actor
    // comes from; a bundle is scanned after, by `--actor` alone.
    let loaded = match &source {
        Source::Bundle(_) => None,
        _ => Some(load(&source, install)?),
    };
    let body_type = loaded.as_ref().and_then(|l| l.body_type.clone());
    let (actor, actor_problem) = read_actor(ask.actor.as_deref(), install, body_type.as_deref());

    match loaded {
        Some(loaded) => {
            let bones = face::bones(&loaded.model, actor.as_ref().map(|(_, a)| a));
            Ok(Report {
                source: loaded.label.clone(),
                body_type,
                scanned: None,
                heads: vec![Head {
                    label: loaded.label,
                    bones,
                }],
                actor: count(actor),
                actor_problem,
                note: None,
            })
        }
        None => {
            let Source::Bundle(bundle) = &source else {
                unreachable!("only a bundle has no loaded model");
            };
            let mut heads = Vec::new();
            let (entries, skipped) = scan(bundle, actor.as_ref().map(|(_, a)| a), &mut heads)?;
            Ok(Report {
                source: bundle.display().to_string(),
                body_type: None,
                scanned: Some((entries, skipped)),
                heads,
                actor: count(actor),
                actor_problem,
                note: None,
            })
        }
    }
}

/// A model read from wherever the source names.
struct Loaded {
    label: String,
    body_type: Option<String>,
    model: gr2::Model,
}

fn load(source: &Source, install: Option<&Install>) -> Result<Loaded, String> {
    match source {
        Source::Record(name) => {
            let install = install.ok_or_else(|| {
                format!(
                    "{name}: a record is resolved through a game install; set OPENHERO_GAME_DIR, \
                     or pass the head's .gr2 (or bundle.tor:/path/inside.gr2) instead"
                )
            })?;
            let catalog = PrototypeCatalog::new(install);
            let head = swtor_world::appearance::head_for_record(install, &catalog, name)?;
            let bytes = read_install(install, &head.mesh)?;
            Ok(Loaded {
                label: head.mesh.clone(),
                body_type: Some(head.body_type),
                model: read_gr2(&head.mesh, &bytes)?,
            })
        }
        Source::File(path) => {
            let label = path.display().to_string();
            let bytes = std::fs::read(path).map_err(|e| format!("{label}: {e}"))?;
            let model = read_gr2(&label, &bytes)?;
            Ok(Loaded {
                label,
                body_type: None,
                model,
            })
        }
        Source::Entry { bundle, path } => {
            let label = format!("{}:{path}", bundle.display());
            let bytes = read_entry(bundle, path)?;
            let model = read_gr2(&label, &bytes)?;
            Ok(Loaded {
                label,
                body_type: None,
                model,
            })
        }
        Source::Bundle(_) | Source::Body(_) => {
            Err("a bundle or a body type is not a single model".into())
        }
    }
}

/// An actor's path and the bones it names.
fn count(actor: Option<(String, Actor)>) -> Option<(String, Vec<String>)> {
    actor.map(|(path, read)| {
        (
            path,
            read.bones
                .iter()
                .map(|b| b.reference.name.clone())
                .collect(),
        )
    })
}

fn read_gr2(label: &str, bytes: &[u8]) -> Result<gr2::Model, String> {
    gr2::read(bytes).map_err(|e| format!("{label}: {e}"))
}

/// Every model with a skeleton in a copied `.tor`, and the archive's entry
/// count with how many entries were too big to try.
fn scan(
    bundle: &Path,
    actor: Option<&Actor>,
    heads: &mut Vec<Head>,
) -> Result<(usize, usize), String> {
    let label = bundle.display().to_string();
    let bytes = std::fs::read(bundle).map_err(|e| format!("{label}: {e}"))?;
    let (_, entries) = myp::open(&bytes).map_err(|e| format!("{label}: {e}"))?;
    let mut skipped = 0usize;
    for entry in &entries {
        if entry.size > SCAN_LIMIT {
            skipped += 1;
            continue;
        }
        let Ok(data) = myp::read(&bytes, entry) else {
            continue;
        };
        if !data.starts_with(GR2_MAGIC) {
            continue;
        }
        let Ok(model) = gr2::read(&data) else {
            // A model this reader does not know, or not a model at all: named
            // as skipped rather than passed over in silence.
            skipped += 1;
            continue;
        };
        if model.skeleton.is_empty() {
            continue;
        }
        heads.push(Head {
            label: format!("{label}:{:016x}", entry.hash),
            bones: face::bones(&model, actor),
        });
    }
    Ok((entries.len(), skipped))
}

/// `read_actor(--actor | the head's body type)`, and why not when it is not.
fn read_actor(
    ask: Option<&str>,
    install: Option<&Install>,
    body_type: Option<&str>,
) -> (Option<(String, Actor)>, Option<String>) {
    let read = match (ask, body_type) {
        // What was asked for, read where it says it lives.
        (Some(name), _) => actor_bytes(name, install),
        // Nothing asked: a body type's own actor, an install path by
        // definition, so it is never looked for on disk.
        (None, Some(body)) => {
            let path = facefx::actor_path(body);
            match install {
                Some(install) => read_install(install, &path).map(|bytes| (path, bytes)),
                None => Err(format!(
                    "{body}: a body type whose actor is {path} in a game install, and there is \
                     no game install here (set OPENHERO_GAME_DIR) — or pass the .fxa \
                     (or bundle.tor:/path) by path"
                )),
            }
        }
        (None, None) => Err("no body type to name one from; pass --actor body|.fxa".into()),
    };
    match read {
        Ok((label, bytes)) => match facefx::read_actor(&bytes) {
            Ok(actor) => (Some((label, actor)), None),
            Err(e) => (None, Some(format!("{label}: {e}"))),
        },
        Err(e) => (None, Some(e)),
    }
}

/// An actor's bytes from wherever its name says: a body type, a file, or an
/// entry in a copied `.tor`. A path that is not on disk is looked for in the
/// install, so an install path can be pasted as it is.
fn actor_bytes(name: &str, install: Option<&Install>) -> Result<(String, Vec<u8>), String> {
    match parse(name) {
        Source::Body(body) => {
            let path = facefx::actor_path(&body);
            match install {
                Some(install) => read_install(install, &path).map(|bytes| (path, bytes)),
                None => Err(format!(
                    "{body}: a body type whose actor is {path} in a game install, and there is \
                     no game install here (set OPENHERO_GAME_DIR) — or pass the .fxa \
                     (or bundle.tor:/path) by path"
                )),
            }
        }
        Source::Entry { bundle, path } => {
            read_entry(&bundle, &path).map(|bytes| (format!("{}:{path}", bundle.display()), bytes))
        }
        Source::File(path) => {
            let label = path.display().to_string();
            match std::fs::read(&path) {
                Ok(bytes) => Ok((label, bytes)),
                Err(disk) => match install {
                    Some(install) => {
                        read_install(install, &label).map(|bytes| (label.clone(), bytes))
                    }
                    None => Err(format!("{label}: {disk}")),
                },
            }
        }
        Source::Record(_) => Err(format!(
            "{name}: an actor is an .fxa, a bundle.tor:/path/inside.fxa, or a body type"
        )),
        Source::Bundle(path) => Err(format!(
            "{}: give the actor's path inside the bundle, {}:/path/inside.fxa",
            path.display(),
            path.display()
        )),
    }
}

fn read_install(install: &Install, path: &str) -> Result<Vec<u8>, String> {
    match install.read(path) {
        Some(Ok(bytes)) => Ok(bytes.into_owned()),
        Some(Err(e)) => Err(format!("{path}: {e}")),
        None => Err(format!("{path}: not in the install")),
    }
}

/// A file's bytes out of a copied `.tor`, by its path in the game.
fn read_entry(bundle: &Path, path: &str) -> Result<Vec<u8>, String> {
    let label = bundle.display();
    let bytes = std::fs::read(bundle).map_err(|e| format!("{label}: {e}"))?;
    let (_, entries) = myp::open(&bytes).map_err(|e| format!("{label}: {e}"))?;
    let wanted = hash::file_hash(path);
    let entry = entries.iter().find(|e| e.hash == wanted).ok_or_else(|| {
        format!(
            "{label}: no entry for {path} (a .tor keeps hashes, not names: check the path's spelling)"
        )
    })?;
    myp::read(&bytes, entry)
        .map(std::borrow::Cow::into_owned)
        .map_err(|e| format!("{label}: {path}: {e}"))
}

fn verdict(bones: &Bones) -> String {
    if !bones.carries_face() {
        "the head carries no fc_* bone, so FaceFX has nothing to move: lip sync needs another way in"
            .into()
    } else if !bones.actor.is_empty() && !bones.missing.is_empty() {
        format!(
            "the head carries face bones, but its actor names {} it does not have",
            bones.missing.len()
        )
    } else if bones.actor.is_empty() {
        "the head carries fc_* bones; pass --actor to compare them with an actor's own names".into()
    } else {
        "the head carries every bone its actor names: its face can be posed".into()
    }
}

impl Report {
    fn lines(&self) -> Vec<String> {
        let mut out = match &self.note {
            Some(note) => vec![self.source.clone(), note.clone()],
            None => vec![format!("source: {}", self.source)],
        };
        if let Some(body_type) = &self.body_type {
            out.push(format!("body type: {body_type}"));
        }
        if let Some((entries, skipped)) = self.scanned {
            let skipped = if skipped == 0 {
                String::new()
            } else {
                format!(", {skipped} skipped")
            };
            out.push(format!(
                "bundle: {entries} {}; {} {} with a skeleton{skipped}",
                if entries == 1 { "entry" } else { "entries" },
                self.heads.len(),
                if self.heads.len() == 1 {
                    "model"
                } else {
                    "models"
                },
            ));
        }
        match (&self.actor, &self.actor_problem) {
            (Some((actor, bones)), _) => {
                out.push(format!("actor: {actor} ({} bones)", bones.len()));
                if self.note.is_some() {
                    let face_bones: Vec<&str> = bones
                        .iter()
                        .filter(|name| name.starts_with(face::FACE_PREFIX))
                        .map(String::as_str)
                        .collect();
                    out.push(format!(
                        "actor face bones ({}*): {}",
                        face::FACE_PREFIX,
                        if face_bones.is_empty() {
                            format!(
                                "none — the actor itself names no {} bone",
                                face::FACE_PREFIX
                            )
                        } else {
                            format!("{} — {}", face_bones.len(), face_bones.join(", "))
                        }
                    ));
                }
            }
            (None, Some(why)) => out.push(format!("actor: not read: {why}")),
            (None, None) => {}
        }
        for head in &self.heads {
            let bones = &head.bones;
            if self.heads.len() > 1 || self.note.is_none() {
                out.push(format!("model: {}", head.label));
            }
            let pad = if self.heads.len() > 1 { "  " } else { "" };
            out.push(format!("{pad}bones: {}", bones.all.len()));
            out.push(format!(
                "{pad}face bones ({}*): {}",
                face::FACE_PREFIX,
                if bones.face.is_empty() {
                    "none".to_string()
                } else {
                    format!("{} — {}", bones.face.len(), bones.face.join(", "))
                }
            ));
            out.push(format!(
                "{pad}skinned vertices: {} of {}",
                bones.skinned, bones.vertices
            ));
            if !bones.actor.is_empty() {
                out.push(format!(
                    "{pad}missing from the head: {}",
                    if bones.missing.is_empty() {
                        "none".to_string()
                    } else {
                        bones.missing.join(", ")
                    }
                ));
            }
            out.push(format!("{pad}verdict: {}", verdict(bones)));
        }
        if self.heads.is_empty() && self.note.is_none() {
            out.push(
                "no model with a skeleton in this bundle: pass one entry's path as \
                 bundle.tor:/path/inside.gr2 (a head model ends .gr2)"
                    .into(),
            );
        }
        out
    }

    fn json(&self) -> String {
        let strings = |items: &[String]| -> String {
            let parts: Vec<String> = items.iter().map(|s| json::str(s)).collect();
            format!("[{}]", parts.join(","))
        };
        let heads: Vec<String> = self
            .heads
            .iter()
            .map(|head| {
                let bones = &head.bones;
                format!(
                    "{{\"model\":{},\"bones\":{},\"face_bones\":{},\"skinned\":{},\"vertices\":{},\"missing\":{},\"can_be_posed\":{}}}",
                    json::str(&head.label),
                    bones.all.len(),
                    strings(&bones.face),
                    bones.skinned,
                    bones.vertices,
                    strings(&bones.missing),
                    bones.can_be_posed(),
                )
            })
            .collect();
        let models = format!("[{}]", heads.join(","));
        let body_type = self
            .body_type
            .as_ref()
            .map_or_else(|| "null".to_string(), |t| json::str(t));
        let entries = self
            .scanned
            .map_or_else(|| "null".to_string(), |(entries, _)| entries.to_string());
        let actor = self
            .actor
            .as_ref()
            .map_or_else(|| "null".to_string(), |(a, _)| json::str(a));
        let face_bones = self.actor.as_ref().map_or_else(
            || "[]".to_string(),
            |(_, bones)| {
                let face: Vec<String> = bones
                    .iter()
                    .filter(|name| name.starts_with(face::FACE_PREFIX))
                    .cloned()
                    .collect();
                strings(&face)
            },
        );
        let note = self
            .note
            .as_ref()
            .map_or_else(|| "null".to_string(), |n| json::str(n));
        format!(
            "{{\"source\":{},\"body_type\":{body_type},\"entries\":{entries},\"models\":{models},\"actor\":{actor},\"actor_face_bones\":{face_bones},\"note\":{note}}}",
            json::str(&self.source),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_read_from_what_it_looks_like() {
        assert_eq!(
            parse("npc.ship.droid"),
            Source::Record("npc.ship.droid".into())
        );
        assert_eq!(parse("/tmp/head.gr2"), Source::File("/tmp/head.gr2".into()));
        assert_eq!(
            parse("heads/head.gr2"),
            Source::File("heads/head.gr2".into())
        );
        assert_eq!(parse("a.tor"), Source::Bundle("a.tor".into()));
        assert_eq!(
            parse("a.tor:/resources/art/head.gr2"),
            Source::Entry {
                bundle: "a.tor".into(),
                path: "/resources/art/head.gr2".into()
            }
        );
        // The path inside a bundle is a game path whether it was written with
        // its leading slash or not.
        assert_eq!(
            parse("a.tor:resources/art/head.gr2"),
            Source::Entry {
                bundle: "a.tor".into(),
                path: "/resources/art/head.gr2".into()
            }
        );
        assert_eq!(parse("bmaf"), Source::Body("bmaf".into()));
    }

    fn bundle(files: &[(&str, &[u8])]) -> Vec<u8> {
        let built: Vec<(u64, &[u8], bool)> = files
            .iter()
            .map(|(path, data)| (hash::file_hash(path), *data, false))
            .collect();
        myp::build(&built)
    }

    fn temp(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openhero-face-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn an_entry_is_read_out_of_a_copied_bundle() {
        let head = [b"GAWB".as_slice(), &[0u8; 12]].concat();
        let path = temp(
            "bundle.tor",
            &bundle(&[
                ("/resources/art/head.gr2", &head),
                ("/resources/art/other.dds", b"DDS "),
            ]),
        );
        assert_eq!(read_entry(&path, "/resources/art/head.gr2").unwrap(), head);
        let err = read_entry(&path, "/resources/art/missing.gr2").unwrap_err();
        assert!(err.contains("no entry"), "{err}");
        assert!(err.contains("keeps hashes"), "{err}");
    }

    #[test]
    fn a_bundle_names_what_is_not_a_model() {
        let path = temp(
            "bundle.tor",
            &bundle(&[
                ("/a.dds", b"DDS "),
                // Model magic and nothing else: skipped, not a panic.
                ("/b.gr2", b"GAWB"),
                ("/c.gr2", &[0u8; 8]),
            ]),
        );
        let mut heads = Vec::new();
        let (entries, skipped) = scan(&path, None, &mut heads).unwrap();
        assert_eq!(entries, 3);
        assert!(heads.is_empty(), "nothing in there is a model");
        assert_eq!(skipped, 1, "the bad .gr2 is named, not passed over");
    }

    fn head(label: &str, face: &[&str], missing: &[&str]) -> Head {
        let mut all: Vec<String> = face.iter().map(|s| s.to_string()).collect();
        all.extend(missing.iter().map(|s| format!("actor_{s}")));
        Head {
            label: label.into(),
            bones: Bones {
                all,
                face: face.iter().map(|s| (*s).to_string()).collect(),
                skinned: 12,
                vertices: 12,
                actor: face.iter().map(|s| (*s).to_string()).collect(),
                missing: missing.iter().map(|s| (*s).to_string()).collect(),
            },
        }
    }

    #[test]
    fn a_loose_model_is_read_without_an_install() {
        let path = temp("head.gr2", b"not a model");
        let err = run(
            None,
            &Ask {
                what: path.display().to_string(),
                actor: None,
                json: false,
            },
        )
        .unwrap_err();
        assert!(err.contains("head.gr2"), "{err}");
        assert!(!err.contains("install"), "no install is asked for: {err}");
    }

    #[test]
    fn every_head_a_bundle_holds_is_printed() {
        let report = Report {
            source: "a.tor".into(),
            body_type: None,
            scanned: Some((9, 1)),
            heads: vec![
                head("a.tor:aa", &["fc_jaw", "fc_brow"], &[]),
                head("a.tor:bb", &[], &["fc_jaw"]),
            ],
            actor: Some(("bmaf_base.fxa".into(), vec!["fc_jaw".into()])),
            actor_problem: None,
            note: None,
        };
        let text = report.lines().join("\n");
        assert!(
            text.contains("9 entries; 2 models with a skeleton, 1 skipped"),
            "{text}"
        );
        assert!(text.contains("model: a.tor:aa"), "{text}");
        assert!(text.contains("model: a.tor:bb"), "{text}");
        assert!(text.contains("its face can be posed"), "{text}");
        assert!(text.contains("carries no fc_* bone"), "{text}");
        // One JSON object for the whole scan, its models in an array.
        let json = report.json();
        assert!(
            json.contains("\"models\":[{\"model\":\"a.tor:aa\""),
            "{json}"
        );
        assert!(json.contains("\"actor_face_bones\":[\"fc_jaw\"]"), "{json}");
    }

    #[test]
    fn a_bare_body_type_is_reported_as_an_actor_not_a_head() {
        let report = run(
            None,
            &Ask {
                what: "bmaf".into(),
                actor: None,
                json: false,
            },
        )
        .unwrap();
        let text = report.lines().join("\n");
        assert!(text.contains("a body type, not a head model"), "{text}");
        assert!(text.contains("no game install"), "{text}");
        assert!(text.contains("facefx/bmaf_base.fxa"), "{text}");
        assert!(text.contains("tor face <npc.…"), "{text}");
        assert!(report.heads.is_empty());
    }

    #[test]
    fn a_missing_install_is_named_for_a_record() {
        let err = run(
            None,
            &Ask {
                what: "npc.ship.droid".into(),
                actor: None,
                json: false,
            },
        )
        .unwrap_err();
        assert!(err.contains("is resolved through a game install"), "{err}");
        assert!(err.contains(".gr2"), "{err}");
    }
}
