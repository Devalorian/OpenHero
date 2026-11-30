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
//! the ones with a skeleton are reported. The archive is mapped, not read into
//! memory: an art bundle is gigabytes, and only a few entries are looked at.
//! Without a game install a loose `.gr2` and a loose `.fxa` are all a check
//! needs.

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

/// What a body type is told instead of a head check.
const NOT_A_HEAD: &str = "a body type names a FaceFX actor, not a head: pass a head to check its \
                          own bones — `tor face <npc.… | head.gr2 | bundle.tor[:/path/inside.gr2]>`";

/// What an actor file is told instead of a head check.
const AN_ACTOR_NOT_A_HEAD: &str = "an actor names the bones a head must have, not a head: pass a \
                                   head to check its own bones — `tor face <npc.… | head.gr2 | \
                                   bundle.tor[:/path/inside.gr2]>`";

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
pub(crate) enum Source {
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

pub(crate) fn parse(what: &str) -> Source {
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

/// The actor a source names on its own, rather than a head: a loose `.fxa` or
/// one inside a copied `.tor`.
fn actor_named_by(source: &Source) -> Option<String> {
    match source {
        Source::File(path) => {
            let name = path.display().to_string();
            name.ends_with(".fxa").then_some(name)
        }
        Source::Entry { bundle, path } => path
            .ends_with(".fxa")
            .then(|| format!("{}:{path}", bundle.display())),
        Source::Record(_) | Source::Bundle(_) | Source::Body(_) => None,
    }
}

/// One head: where it came from and what its skeleton carries.
#[derive(Debug)]
struct Head {
    label: String,
    bones: Bones,
}

impl Head {
    /// The head's lines, indented when a bundle holds several.
    fn lines(&self, pad: &str) -> Vec<String> {
        let bones = &self.bones;
        let mut out = if bones.skinned_to.is_empty() {
            vec![format!("{pad}bones: {}", bones.all.len())]
        } else {
            vec![format!(
                "{pad}bones: {} in its skeleton, {} its meshes are skinned to",
                bones.all.len(),
                bones.skinned_to.len()
            )]
        };
        out.push(format!(
            "{pad}face bones ({}*): {}",
            face::FACE_PREFIX,
            listed(&bones.face)
        ));
        out.push(format!(
            "{pad}skinned vertices: {} of {}",
            bones.skinned, bones.vertices
        ));
        if !bones.actor.is_empty() {
            out.push(format!(
                "{pad}missing from the head: {}",
                listed(&bones.missing)
            ));
        }
        out.push(format!("{pad}verdict: {}", verdict(bones)));
        out
    }

    fn json(&self) -> String {
        let bones = &self.bones;
        let fields = [
            ("model", json::str(&self.label)),
            ("bones", bones.all.len().to_string()),
            ("face_bones", array(&bones.face)),
            ("skinned", bones.skinned.to_string()),
            ("vertices", bones.vertices.to_string()),
            ("missing", array(&bones.missing)),
            ("can_be_posed", bones.can_be_posed().to_string()),
        ];
        object(&fields)
    }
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
            actor: actor_bones(actor),
            actor_problem,
            note: Some(NOT_A_HEAD.into()),
        });
    }
    // An `.fxa` is an actor, not a model: read it as one, the way a body type
    // is, rather than handing it to the `.gr2` reader.
    if let Some(actor) = actor_named_by(&source) {
        let (read, actor_problem) =
            read_actor(ask.actor.as_deref().or(Some(actor.as_str())), install, None);
        return Ok(Report {
            source: format!("{actor}: an actor, not a head model"),
            body_type: None,
            scanned: None,
            heads: Vec::new(),
            actor: actor_bones(read),
            actor_problem,
            note: Some(AN_ACTOR_NOT_A_HEAD.into()),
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
    let for_bones = actor.as_ref().map(|(_, read)| read);

    let (source, scanned, heads) = match loaded {
        Some(loaded) => (
            loaded.label.clone(),
            None,
            vec![Head {
                bones: face::bones(&loaded.model, for_bones),
                label: loaded.label,
            }],
        ),
        None => {
            let Source::Bundle(bundle) = &source else {
                unreachable!("only a bundle has no loaded model");
            };
            let mut heads = Vec::new();
            let (entries, skipped) = scan(bundle, for_bones, &mut heads)?;
            (
                bundle.display().to_string(),
                Some((entries, skipped)),
                heads,
            )
        }
    };
    Ok(Report {
        source,
        body_type,
        scanned,
        heads,
        actor: actor_bones(actor),
        actor_problem,
        note: None,
    })
}

/// A model read from wherever the source names.
pub(crate) struct Loaded {
    pub(crate) label: String,
    pub(crate) body_type: Option<String>,
    pub(crate) model: gr2::Model,
}

pub(crate) fn load(source: &Source, install: Option<&Install>) -> Result<Loaded, String> {
    let (label, body_type, bytes) = match source {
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
            (head.mesh, Some(head.body_type), bytes)
        }
        Source::File(path) => {
            let label = path.display().to_string();
            let bytes = std::fs::read(path).map_err(|e| format!("{label}: {e}"))?;
            (label, None, bytes)
        }
        Source::Entry { bundle, path } => (
            format!("{}:{path}", bundle.display()),
            None,
            read_entry(bundle, path)?,
        ),
        Source::Bundle(_) | Source::Body(_) => {
            return Err("a bundle or a body type is not a single model".into());
        }
    };
    Ok(Loaded {
        model: read_gr2(&label, &bytes)?,
        label,
        body_type,
    })
}

/// An actor's path and the bones it names.
fn actor_bones(actor: Option<(String, Actor)>) -> Option<(String, Vec<String>)> {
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
    let bytes = myp::map(bundle).map_err(|e| format!("{label}: {e}"))?;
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
        (None, Some(body)) => body_actor(body, install),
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

/// A body type's own actor, which lives in a game install by definition.
fn body_actor(body: &str, install: Option<&Install>) -> Result<(String, Vec<u8>), String> {
    let path = facefx::actor_path(body);
    let Some(install) = install else {
        return Err(format!(
            "{body}: a body type whose actor is {path} in a game install, and there is no game \
             install here (set OPENHERO_GAME_DIR) — or pass the .fxa (or bundle.tor:/path) by \
             path"
        ));
    };
    read_install(install, &path).map(|bytes| (path, bytes))
}

/// An actor's bytes from wherever its name says: a body type, a file, or an
/// entry in a copied `.tor`. A path that is not on disk is looked for in the
/// install, so an install path can be pasted as it is.
fn actor_bytes(name: &str, install: Option<&Install>) -> Result<(String, Vec<u8>), String> {
    match parse(name) {
        Source::Body(body) => body_actor(&body, install),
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

pub(crate) fn read_install(install: &Install, path: &str) -> Result<Vec<u8>, String> {
    match install.read(path) {
        Some(Ok(bytes)) => Ok(bytes.into_owned()),
        Some(Err(e)) => Err(format!("{path}: {e}")),
        None => Err(format!("{path}: not in the install")),
    }
}

/// A file's bytes out of a copied `.tor`, by its path in the game. The archive
/// is mapped, so only the one entry is ever touched.
fn read_entry(bundle: &Path, path: &str) -> Result<Vec<u8>, String> {
    let label = bundle.display();
    let bytes = myp::map(bundle).map_err(|e| format!("{label}: {e}"))?;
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
            "{} of the actor's bones are not in the head's meshes; `tor skin` checks whether \
             its body skeleton has them",
            bones.missing.len()
        )
    } else if bones.actor.is_empty() {
        "the head carries fc_* bones; pass --actor to compare them with an actor's own names".into()
    } else {
        "the head carries every bone its actor names: its face can be posed".into()
    }
}

/// The `fc_*` bones an actor itself names.
fn face_names(names: &[String]) -> Vec<&str> {
    names
        .iter()
        .filter(|name| name.starts_with(face::FACE_PREFIX))
        .map(String::as_str)
        .collect()
}

/// `none`, or how many and which: one wording for a head's and an actor's.
fn listed(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_string()
    } else {
        format!("{} — {}", names.len(), names.join(", "))
    }
}

/// A JSON array of strings, in order.
fn array<S: AsRef<str>>(items: &[S]) -> String {
    let parts: Vec<String> = items.iter().map(|item| json::str(item.as_ref())).collect();
    values(&parts)
}

/// A JSON array of values already written.
fn values(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// A JSON object of `name: value` pairs, the values already JSON.
fn object(fields: &[(&str, String)]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{}:{value}", json::str(name)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// A string when there is one, else JSON `null`.
fn nullable(value: Option<&str>) -> String {
    value.map_or_else(|| "null".to_string(), json::str)
}

/// `one` when the count is one, else `many`.
fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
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
            let skipped = match skipped {
                0 => String::new(),
                n => format!(", {n} skipped"),
            };
            out.push(format!(
                "bundle: {entries} {}; {} {} with a skeleton{skipped}",
                plural(entries, "entry", "entries"),
                self.heads.len(),
                plural(self.heads.len(), "model", "models"),
            ));
        }
        out.extend(self.actor_lines());
        let several = self.heads.len() > 1;
        for head in &self.heads {
            if several || self.note.is_none() {
                out.push(format!("model: {}", head.label));
            }
            out.extend(head.lines(if several { "  " } else { "" }));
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

    /// The actor's line, and the face bones it names when no head is here to
    /// compare them with (a body type asks what the actor itself carries).
    fn actor_lines(&self) -> Vec<String> {
        match (&self.actor, &self.actor_problem) {
            (Some((actor, names)), _) => {
                let mut out = vec![format!("actor: {actor} ({} bones)", names.len())];
                if self.note.is_some() {
                    let face_bones = face_names(names);
                    out.push(if face_bones.is_empty() {
                        format!(
                            "actor face bones ({}*): none — the actor itself names no {} bone",
                            face::FACE_PREFIX,
                            face::FACE_PREFIX
                        )
                    } else {
                        format!(
                            "actor face bones ({}*): {} — {}",
                            face::FACE_PREFIX,
                            face_bones.len(),
                            face_bones.join(", ")
                        )
                    });
                }
                out
            }
            (None, Some(why)) => vec![format!("actor: not read: {why}")],
            (None, None) => Vec::new(),
        }
    }

    fn json(&self) -> String {
        let models: Vec<String> = self.heads.iter().map(Head::json).collect();
        let actor_face = self
            .actor
            .as_ref()
            .map_or_else(Vec::new, |(_, names)| face_names(names));
        let fields = [
            ("source", json::str(&self.source)),
            ("body_type", nullable(self.body_type.as_deref())),
            (
                "entries",
                self.scanned
                    .map_or_else(|| "null".to_string(), |(entries, _)| entries.to_string()),
            ),
            ("models", values(&models)),
            (
                "actor",
                nullable(self.actor.as_ref().map(|(actor, _)| actor.as_str())),
            ),
            ("actor_face_bones", array(&actor_face)),
            ("note", nullable(self.note.as_deref())),
        ];
        object(&fields)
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

    #[test]
    fn an_actor_source_is_recognised_by_its_path() {
        assert_eq!(
            actor_named_by(&parse("/tmp/actor.fxa")).as_deref(),
            Some("/tmp/actor.fxa")
        );
        assert_eq!(
            actor_named_by(&parse("bundle.tor:/resources/server/facefx/bmaf_base.fxa")).as_deref(),
            Some("bundle.tor:/resources/server/facefx/bmaf_base.fxa")
        );
        // A head, a whole bundle and a body type are not actors.
        assert_eq!(actor_named_by(&parse("/tmp/head.gr2")), None);
        assert_eq!(actor_named_by(&parse("bundle.tor")), None);
        assert_eq!(actor_named_by(&parse("bmaf")), None);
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
        // A `.tor` keeps only a hash of each path, so a mistyped path is the
        // one thing to check; the wording says so, exactly.
        assert_eq!(
            read_entry(&path, "/resources/art/missing.gr2").unwrap_err(),
            format!(
                "{}: no entry for /resources/art/missing.gr2 (a .tor keeps hashes, not names: \
                 check the path's spelling)",
                path.display()
            )
        );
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

    /// A skeleton as [`face::bones`] reads one: the `fc_*` names in it are its
    /// face bones, and an actor's names it does not have are what it lacks.
    fn bones(
        all: &[&str],
        skinned: usize,
        vertices: usize,
        actor: &[&str],
        missing: &[&str],
    ) -> Bones {
        let all: Vec<String> = all.iter().map(|b| (*b).to_string()).collect();
        let face = all
            .iter()
            .filter(|b| b.starts_with(face::FACE_PREFIX))
            .cloned()
            .collect();
        Bones {
            all,
            skinned_to: Vec::new(),
            face,
            skinned,
            vertices,
            actor: actor.iter().map(|b| (*b).to_string()).collect(),
            missing: missing.iter().map(|b| (*b).to_string()).collect(),
        }
    }

    fn head(label: &str, bones: Bones) -> Head {
        Head {
            label: label.into(),
            bones,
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

    // The text and JSON below are pinned line for line and field for field: a
    // script that diffs two builds' `tor face` output relies on the shape
    // staying put, so changing one of these strings is changing the report,
    // not refactoring it. Every shape a run can print has a case here.

    #[test]
    fn a_loose_head_prints_exactly_this() {
        let report = Report {
            source: "/tmp/head.gr2".into(),
            body_type: Some("bmaf".into()),
            scanned: None,
            heads: vec![head(
                "/tmp/head.gr2",
                bones(
                    &["root", "fc_jaw", "fc_brow"],
                    5,
                    6,
                    &["fc_jaw", "fc_brow"],
                    &[],
                ),
            )],
            actor: Some((
                "facefx/bmaf_base.fxa".into(),
                vec!["fc_jaw".into(), "fc_brow".into()],
            )),
            actor_problem: None,
            note: None,
        };
        assert_eq!(
            report.lines().join("\n"),
            [
                "source: /tmp/head.gr2",
                "body type: bmaf",
                "actor: facefx/bmaf_base.fxa (2 bones)",
                "model: /tmp/head.gr2",
                "bones: 3",
                "face bones (fc_*): 2 — fc_jaw, fc_brow",
                "skinned vertices: 5 of 6",
                "missing from the head: none",
                "verdict: the head carries every bone its actor names: its face can be posed",
            ]
            .join("\n")
        );
        assert_eq!(
            report.json(),
            concat!(
                r#"{"source":"/tmp/head.gr2","body_type":"bmaf","entries":null,"#,
                r#""models":[{"model":"/tmp/head.gr2","bones":3,"#,
                r#""face_bones":["fc_jaw","fc_brow"],"skinned":5,"vertices":6,"#,
                r#""missing":[],"can_be_posed":true}],"#,
                r#""actor":"facefx/bmaf_base.fxa","actor_face_bones":["fc_jaw","fc_brow"],"#,
                r#""note":null}"#,
            )
        );
    }

    #[test]
    fn a_bundle_scan_prints_exactly_this() {
        let report = Report {
            source: "heads.tor".into(),
            body_type: None,
            scanned: Some((9, 1)),
            heads: vec![
                head(
                    "heads.tor:aa",
                    bones(
                        &["root", "fc_jaw", "fc_brow"],
                        5,
                        6,
                        &["fc_jaw", "fc_brow"],
                        &[],
                    ),
                ),
                head(
                    "heads.tor:bb",
                    bones(&["root", "jaw"], 0, 3, &["fc_jaw"], &["fc_jaw"]),
                ),
            ],
            actor: Some((
                "facefx/bmaf_base.fxa".into(),
                vec!["fc_jaw".into(), "fc_brow".into()],
            )),
            actor_problem: None,
            note: None,
        };
        assert_eq!(
            report.lines().join("\n"),
            [
                "source: heads.tor",
                "bundle: 9 entries; 2 models with a skeleton, 1 skipped",
                "actor: facefx/bmaf_base.fxa (2 bones)",
                "model: heads.tor:aa",
                "  bones: 3",
                "  face bones (fc_*): 2 — fc_jaw, fc_brow",
                "  skinned vertices: 5 of 6",
                "  missing from the head: none",
                "  verdict: the head carries every bone its actor names: its face can be posed",
                "model: heads.tor:bb",
                "  bones: 2",
                "  face bones (fc_*): none",
                "  skinned vertices: 0 of 3",
                "  missing from the head: 1 — fc_jaw",
                "  verdict: the head carries no fc_* bone, so FaceFX has nothing to move: lip sync \
                  needs another way in",
            ]
            .join("\n")
        );
        // One JSON object for the whole scan, its models in an array.
        assert_eq!(
            report.json(),
            concat!(
                r#"{"source":"heads.tor","body_type":null,"entries":9,"#,
                r#""models":[{"model":"heads.tor:aa","bones":3,"#,
                r#""face_bones":["fc_jaw","fc_brow"],"skinned":5,"vertices":6,"#,
                r#""missing":[],"can_be_posed":true},"#,
                r#"{"model":"heads.tor:bb","bones":2,"face_bones":[],"#,
                r#""skinned":0,"vertices":3,"missing":["fc_jaw"],"can_be_posed":false}],"#,
                r#""actor":"facefx/bmaf_base.fxa","actor_face_bones":["fc_jaw","fc_brow"],"#,
                r#""note":null}"#,
            )
        );
    }

    #[test]
    fn a_body_type_prints_exactly_this() {
        let report = run(
            None,
            &Ask {
                what: "bmaf".into(),
                actor: None,
                json: false,
            },
        )
        .unwrap();
        assert_eq!(
            report.lines().join("\n"),
            format!(
                "{}\n{NOT_A_HEAD}\nbody type: bmaf\nactor: not read: bmaf: a body type whose \
                 actor is /resources/server/facefx/bmaf_base.fxa in a game install, and there is \
                 no game install here (set OPENHERO_GAME_DIR) — or pass the .fxa (or \
                 bundle.tor:/path) by path",
                "bmaf: a body type, not a head model"
            )
        );
        assert_eq!(
            report.json(),
            format!(
                concat!(
                    r#"{{"source":"bmaf: a body type, not a head model","body_type":"bmaf","#,
                    r#""entries":null,"models":[],"actor":null,"actor_face_bones":[],"#,
                    r#""note":{}}}"#,
                ),
                json::str(NOT_A_HEAD)
            )
        );
    }

    #[test]
    fn an_actor_file_prints_exactly_this() {
        let report = Report {
            source: "/tmp/actor.fxa: an actor, not a head model".into(),
            body_type: None,
            scanned: None,
            heads: Vec::new(),
            actor: Some((
                "/tmp/actor.fxa".into(),
                vec!["fc_jaw".into(), "fc_brow".into()],
            )),
            actor_problem: None,
            note: Some(AN_ACTOR_NOT_A_HEAD.into()),
        };
        assert_eq!(
            report.lines(),
            [
                "/tmp/actor.fxa: an actor, not a head model",
                AN_ACTOR_NOT_A_HEAD,
                "actor: /tmp/actor.fxa (2 bones)",
                "actor face bones (fc_*): 2 — fc_jaw, fc_brow",
            ]
        );
        assert_eq!(
            report.json(),
            concat!(
                r#"{"source":"/tmp/actor.fxa: an actor, not a head model","body_type":null,"#,
                r#""entries":null,"models":[],"actor":"/tmp/actor.fxa","#,
                r#""actor_face_bones":["fc_jaw","fc_brow"],"#,
                r#""note":"an actor names the bones a head must have, not a head: pass a head "#,
                r#"to check its own bones — `tor face <npc.… | head.gr2 | "#,
                r#"bundle.tor[:/path/inside.gr2]>`"}"#,
            )
        );
    }

    #[test]
    fn an_actor_file_is_read_as_an_actor_not_a_model() {
        let path = temp("actor.fxa", b"not an archive");
        let report = run(
            None,
            &Ask {
                what: path.display().to_string(),
                actor: None,
                json: false,
            },
        )
        .unwrap();
        let label = path.display().to_string();
        assert!(report.heads.is_empty());
        let lines = report.lines();
        assert_eq!(lines[0], format!("{label}: an actor, not a head model"));
        // The FaceFX reader's refusal, not the `.gr2` reader's.
        assert_eq!(
            lines[2],
            format!("actor: not read: {label}: not a FaceFX archive")
        );
    }

    #[test]
    fn an_actor_read_for_a_body_type_prints_exactly_this() {
        let report = |names: &[&str]| Report {
            source: "bmaf: a body type, not a head model".into(),
            body_type: Some("bmaf".into()),
            scanned: None,
            heads: Vec::new(),
            actor: Some((
                "/resources/server/facefx/bmaf_base.fxa".into(),
                names.iter().map(|name| (*name).to_string()).collect(),
            )),
            actor_problem: None,
            note: Some(NOT_A_HEAD.into()),
        };
        assert_eq!(
            report(&["root", "fc_jaw", "fc_brow"]).lines(),
            [
                "bmaf: a body type, not a head model",
                NOT_A_HEAD,
                "body type: bmaf",
                "actor: /resources/server/facefx/bmaf_base.fxa (3 bones)",
                "actor face bones (fc_*): 2 — fc_jaw, fc_brow",
            ]
        );
        assert_eq!(
            report(&["root", "jaw"]).lines(),
            [
                "bmaf: a body type, not a head model",
                NOT_A_HEAD,
                "body type: bmaf",
                "actor: /resources/server/facefx/bmaf_base.fxa (2 bones)",
                "actor face bones (fc_*): none — the actor itself names no fc_ bone",
            ]
        );
        assert_eq!(
            report(&["root", "fc_jaw", "fc_brow"]).json(),
            concat!(
                r#"{"source":"bmaf: a body type, not a head model","body_type":"bmaf","#,
                r#""entries":null,"models":[],"#,
                r#""actor":"/resources/server/facefx/bmaf_base.fxa","#,
                r#""actor_face_bones":["fc_jaw","fc_brow"],"#,
                r#""note":"a body type names a FaceFX actor, not a head: pass a head to check "#,
                r#"its own bones — `tor face <npc.… | head.gr2 | bundle.tor[:/path/inside.gr2]>`"}"#,
            )
        );
    }

    #[test]
    fn a_bundle_holding_no_head_prints_exactly_this() {
        let path = temp("empty.tor", &bundle(&[("/resources/art/a.dds", b"DDS ")]));
        let report = run(
            None,
            &Ask {
                what: path.display().to_string(),
                actor: None,
                json: false,
            },
        )
        .unwrap();
        let label = path.display().to_string();
        assert_eq!(
            report.lines().join("\n"),
            format!(
                "source: {label}\nbundle: 1 entry; 0 models with a skeleton\nactor: not read: no \
                 body type to name one from; pass --actor body|.fxa\nno model with a skeleton \
                 in this bundle: pass one entry's path as bundle.tor:/path/inside.gr2 (a head \
                 model ends .gr2)"
            )
        );
        assert_eq!(
            report.json(),
            format!(
                "{{\"source\":{},\"body_type\":null,\"entries\":1,\"models\":[],\"actor\":null,\"actor_face_bones\":[],\"note\":null}}",
                json::str(&label)
            )
        );
    }

    #[test]
    fn every_verdict_is_worded_exactly() {
        let cases = [
            (
                bones(&["root", "jaw"], 3, 3, &[], &[]),
                "the head carries no fc_* bone, so FaceFX has nothing to move: lip sync needs \
                 another way in",
            ),
            (
                bones(&["root", "fc_jaw"], 3, 3, &[], &[]),
                "the head carries fc_* bones; pass --actor to compare them with an actor's own \
                 names",
            ),
            (
                bones(&["root", "fc_jaw"], 3, 3, &["fc_jaw"], &[]),
                "the head carries every bone its actor names: its face can be posed",
            ),
            (
                bones(
                    &["root", "fc_jaw"],
                    3,
                    3,
                    &["fc_jaw", "fc_tongue"],
                    &["fc_tongue"],
                ),
                "1 of the actor's bones are not in the head's meshes; `tor skin` checks whether \
                 its body skeleton has them",
            ),
        ];
        for (bones, expected) in cases {
            assert_eq!(verdict(&bones), expected);
        }
    }

    // The errors below are what `run` returns, and `show` writes one to stderr
    // unchanged, so an exact comparison here pins stderr byte for byte. Only
    // wording this command chose is pinned: a `.gr2` reader's own message is
    // that reader's to word, and is not compared here.

    #[test]
    fn a_record_without_an_install_prints_exactly_this() {
        assert_eq!(
            run(
                None,
                &Ask {
                    what: "npc.ship.droid".into(),
                    actor: None,
                    json: false,
                },
            )
            .unwrap_err(),
            "npc.ship.droid: a record is resolved through a game install; set \
             OPENHERO_GAME_DIR, or pass the head's .gr2 (or bundle.tor:/path/inside.gr2) instead"
        );
    }

    #[test]
    fn a_bundle_without_the_entry_prints_exactly_this() {
        let path = temp(
            "heads.tor",
            &bundle(&[("/resources/art/head.gr2", b"GAWB")]),
        );
        assert_eq!(
            run(
                None,
                &Ask {
                    what: format!("{}:/resources/art/missing.gr2", path.display()),
                    actor: None,
                    json: false,
                },
            )
            .unwrap_err(),
            format!(
                "{}: no entry for /resources/art/missing.gr2 (a .tor keeps hashes, not names: \
                 check the path's spelling)",
                path.display()
            )
        );
    }

    #[test]
    fn a_missing_actor_names_exactly_what_to_pass() {
        let (actor, problem) = read_actor(None, None, None);
        assert!(actor.is_none());
        // The report prints this after `actor: not read: `.
        assert_eq!(
            problem.as_deref(),
            Some("no body type to name one from; pass --actor body|.fxa")
        );
    }
}
