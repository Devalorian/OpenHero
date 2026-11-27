//! Probes the FaceFX data for one voiced conversation node:
//! `facefx_probe [conversation] [node] [--fxe path] [--actor name|path]`.
//!
//! The install is read-only. Conversation FaceFX is looked up from the FQN
//! (`cnv.a.b` -> `/resources/en-us/fxe/cnv/a/b.fxe`); the actor must be named
//! explicitly with `--actor`, either as a body type or a `.fxa` path. Pass
//! `--fxe` when the conversation mapping is not known. Reports mapping
//! failures instead of guessing. No drawing and no files are written.

use fmt_swtor::facefx::{self, Actor, Anim, AnimSet, FaceSpace};
use tor_vfs::Install;

/// A fully voiced Republic ship droid conversation, used when none is given.
const KNOWN_CONVERSATION: &str = "cnv.location.companion_characters.multi.republic.c2n2.c2n2";

fn main() {
    if let Err(failure) = run() {
        println!("mapping failure: {failure}");
        std::process::exit(1);
    }
}

struct Options {
    conversation: String,
    node: Option<i64>,
    fxe: Option<String>,
    actor: Option<String>,
}

impl Options {
    fn parse() -> Result<Self, String> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut options = Self {
            conversation: KNOWN_CONVERSATION.into(),
            node: None,
            fxe: None,
            actor: None,
        };
        let mut positional = vec![];
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--fxe" => {
                    i += 1;
                    options.fxe = Some(
                        args.get(i)
                            .filter(|v| !v.is_empty())
                            .cloned()
                            .ok_or("--fxe needs a path")?,
                    );
                }
                "--actor" => {
                    i += 1;
                    options.actor = Some(
                        args.get(i)
                            .filter(|v| !v.is_empty())
                            .cloned()
                            .ok_or("--actor needs a body name or path")?,
                    );
                }
                "--node" => {
                    i += 1;
                    options.node = Some(
                        args.get(i)
                            .ok_or("--node needs a number")?
                            .parse()
                            .map_err(|_| "--node needs a number")?,
                    );
                }
                "-h" | "--help" => {
                    println!(
                        "usage: facefx_probe [conversation] [node] --actor name|path [--fxe path]\n\
                         default conversation: {KNOWN_CONVERSATION}\n\
                         --actor is required; body names map to /resources/server/facefx/<body>_base.fxa\n\
                         install: OPENHERO_GAME_DIR or the usual SWTOR folders"
                    );
                    std::process::exit(0);
                }
                value if value.starts_with('-') => {
                    return Err(format!("unknown option {value}"));
                }
                value => positional.push(value.to_string()),
            }
            i += 1;
        }
        if let Some(value) = positional.first() {
            options.conversation = value.clone();
        }
        if let Some(value) = positional.get(1) {
            options.node = Some(
                value
                    .parse()
                    .map_err(|_| format!("node {value:?} is not a number"))?,
            );
        }
        if options.actor.is_none() {
            return Err("--actor is required (a body type such as bmaf, or a .fxa path)".into());
        }
        Ok(options)
    }
}

fn run() -> Result<(), String> {
    let options = Options::parse()?;
    let root = Install::find().ok_or("no game install found; set OPENHERO_GAME_DIR")?;
    let install = Install::open(&root).map_err(|e| format!("install {}: {e}", root.display()))?;
    println!("install: {}", root.display());

    let (name, conversation) = viewer::talk::find_conversation(&install, &options.conversation)
        .map_err(|e| format!("conversation {}: {e}", options.conversation))?;
    println!("conversation: {name}");

    let node = match options.node {
        Some(id) => conversation
            .node(id)
            .ok_or_else(|| format!("conversation {name} has no node {id}"))?,
        None => conversation
            .nodes
            .iter()
            .find(|n| n.sound.is_some())
            .or_else(|| conversation.nodes.iter().find(|n| n.line.is_some()))
            .or_else(|| conversation.nodes.first())
            .ok_or_else(|| format!("conversation {name} has no nodes"))?,
    };
    println!(
        "node: {} sound: {} line: {}",
        node.id,
        node.sound.map_or_else(|| "-".into(), |s| s.to_string()),
        node.line
            .as_ref()
            .map_or("none".into(), |(table, id)| format!("{table}#{id}"))
    );

    let mut failures = vec![];
    let voice = match read_voice(&install, &name, node.id) {
        Ok(voice) => {
            println!("voice: {} ({})", voice.sound, voice.bank);
            Some(voice)
        }
        Err(e) => {
            failures.push(e.clone());
            println!("voice: mapping failure: {e}");
            None
        }
    };

    let fxe = load_anim_set(&install, &options, &name);
    let actor = load_actor(&install, &options);
    let anim = match &fxe {
        Ok((path, set)) => {
            println!("fxe: {path}");
            println!(
                "anim set: {} ({} animations)",
                set.name,
                set.anims().count()
            );
            let sound = voice.as_ref().map_or("", |v| v.sound.as_str());
            let wanted: &[String] = voice.as_ref().map_or(&[], |v| v.wanted.as_slice());
            if voice.is_none() {
                println!("anim match: no voice sound available; matching by node only");
            }
            match match_anim(set, node.id, sound, wanted) {
                Some(anim) => {
                    println!(
                        "animation: {} ({:.3} s, {} curves)",
                        anim.name,
                        anim.end(),
                        anim.curves.len()
                    );
                    Some(anim)
                }
                None => {
                    let names: Vec<&str> = set.anims().map(|a| a.name.as_str()).collect();
                    let by_sound = if sound.is_empty() {
                        String::new()
                    } else {
                        format!(" or sound {sound}")
                    };
                    failures.push(format!(
                        "no animation in {path} matches node {}{by_sound}; available: {}",
                        node.id,
                        if names.is_empty() {
                            "(none)".into()
                        } else {
                            names.join(", ")
                        }
                    ));
                    None
                }
            }
        }
        Err(e) => {
            failures.push(e.clone());
            println!("fxe: mapping failure: {e}");
            None
        }
    };

    match actor {
        Ok((path, actor)) => {
            println!("actor: {path}");
            println!(
                "actor data: name={} bones={} nodes={} phonemes={}",
                actor.name,
                actor.bones.len(),
                actor.nodes.len(),
                actor.phonemes.len()
            );
            let bones: Vec<&str> = actor
                .bones
                .iter()
                .map(|b| b.reference.name.as_str())
                .collect();
            println!("face bones ({}): {}", bones.len(), bones.join(", "));
            if let Some(anim) = anim {
                let tracks = facefx::bake(
                    &actor,
                    anim,
                    30.0,
                    FaceSpace {
                        swap_yz: true,
                        scale: 0.01,
                    },
                );
                println!(
                    "bake: {} face tracks, {} keys at 30 fps",
                    tracks.len(),
                    tracks.first().map_or(0, |t| t.positions.len())
                );
            }
        }
        Err(e) => {
            failures.push(e.clone());
            println!("actor: mapping failure: {e}");
        }
    }

    if failures.is_empty() {
        println!("mapping: ok");
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

struct Voice {
    bank: String,
    sound: String,
    wanted: Vec<String>,
}

/// Reads the conversation's voice bank and resolves this node's sound. The
/// sound is what the probe tries to match against the `.fxe` animation names.
fn read_voice(install: &Install, conversation: &str, node: i64) -> Result<Voice, String> {
    let bank = fmt_swtor::cnv::voice_bank_path("en-us", conversation);
    let bytes = read_install(install, &bank)?;
    let sounds = fmt_swtor::acb::read(&bytes).map_err(|e| format!("{bank}: {e}"))?;
    let class = std::env::var("OPENHERO_CLASS").unwrap_or_else(|_| "jedi_knight".into());
    let wanted = fmt_swtor::cnv::voice_entries(conversation, node, &class, false);
    let Some(sound) = wanted
        .iter()
        .find_map(|w| sounds.iter().find(|s| s.name == *w))
    else {
        return Err(format!(
            "node {node} has no matching sound in {bank}; wanted {}",
            wanted.join(", ")
        ));
    };
    Ok(Voice {
        bank,
        sound: sound.name.to_string(),
        wanted,
    })
}

fn load_anim_set(
    install: &Install,
    options: &Options,
    conversation: &str,
) -> Result<(String, AnimSet), String> {
    let paths = match &options.fxe {
        Some(path) => vec![path.clone()],
        None => anim_set_paths(conversation),
    };
    let mut tried = vec![];
    for path in &paths {
        match read_install_or_file(install, path) {
            Ok(bytes) => {
                let set = facefx::read_anim_set(&bytes).map_err(|e| format!("{path}: {e}"))?;
                return Ok((path.clone(), set));
            }
            Err(e) => tried.push(e),
        }
    }
    Err(format!(
        "no .fxe found for {conversation}; tried {}; pass --fxe <path>",
        tried.join(", ")
    ))
}

fn load_actor(install: &Install, options: &Options) -> Result<(String, Actor), String> {
    let Some(actor) = options.actor.as_deref() else {
        return Err("--actor is required (a body type such as bmaf, or a .fxa path)".into());
    };
    let path = if actor.contains('/') || actor.ends_with(".fxa") {
        actor.to_string()
    } else {
        format!("/resources/server/facefx/{actor}_base.fxa")
    };
    let bytes = read_install_or_file(install, &path)?;
    let actor = facefx::read_actor(&bytes).map_err(|e| format!("{path}: {e}"))?;
    Ok((path, actor))
}

/// `/resources/en-us/fxe/cnv/a/b.fxe` for `cnv.a.b`. Alien voice is a
/// second location, and an explicit `--fxe` skips both.
fn anim_set_paths(conversation: &str) -> Vec<String> {
    let stem = conversation
        .strip_prefix("cnv.")
        .unwrap_or(conversation)
        .replace('.', "/");
    vec![
        format!("/resources/en-us/fxe/cnv/{stem}.fxe"),
        format!("/resources/alien/fxe/cnv/alien_vo/{stem}.fxe"),
    ]
}

/// Matches a line's animation by node number or by the sound/voice-entry
/// stem. A single-animation set is unambiguous and needs no name match.
fn match_anim<'a>(set: &'a AnimSet, node: i64, sound: &str, wanted: &[String]) -> Option<&'a Anim> {
    let mut keys = vec![node.to_string(), file_stem(sound).to_string()];
    keys.extend(wanted.iter().map(|w| file_stem(w).to_string()));
    let anims: Vec<&Anim> = set.anims().collect();
    if anims.len() == 1 {
        return anims.first().copied();
    }
    anims
        .iter()
        .find(|a| {
            keys.iter()
                .any(|key| !key.is_empty() && a.name.contains(key))
        })
        .copied()
}

fn file_stem(name: &str) -> &str {
    name.rsplit('/')
        .next()
        .unwrap_or(name)
        .trim_end_matches(".wem")
}

fn read_install(install: &Install, path: &str) -> Result<Vec<u8>, String> {
    match install.read(path) {
        Some(Ok(bytes)) => Ok(bytes.into_owned()),
        Some(Err(e)) => Err(format!("{path}: {e}")),
        None => Err(format!("{path}: not in install")),
    }
}

/// Reads a game path from the install or an explicit local file for probes.
fn read_install_or_file(install: &Install, path: &str) -> Result<Vec<u8>, String> {
    if path.starts_with("/resources/") {
        read_install(install, path)
    } else {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_fqn_maps_to_fxe_tree() {
        assert_eq!(
            anim_set_paths("cnv.location.companion_characters.multi.republic.c2n2.c2n2"),
            vec![
                "/resources/en-us/fxe/cnv/location/companion_characters/multi/republic/c2n2/c2n2.fxe".to_string(),
                "/resources/alien/fxe/cnv/alien_vo/location/companion_characters/multi/republic/c2n2/c2n2.fxe".to_string(),
            ]
        );
    }

    #[test]
    fn a_sound_stem_is_not_the_wem_extension() {
        assert_eq!(file_stem("cnv.a.b_3_m.wem"), "cnv.a.b_3_m");
        assert_eq!(file_stem("cnv.a.b_3_m"), "cnv.a.b_3_m");
    }

    #[test]
    fn an_animation_matches_its_sound_stem() {
        let set = AnimSet {
            groups: vec![facefx::Group {
                name: "line".into(),
                anims: vec![Anim {
                    name: "cnv.a.b_3_m".into(),
                    ..Default::default()
                }],
            }],
            ..Default::default()
        };
        assert_eq!(
            match_anim(&set, 3, "cnv.a.b_3_m.wem", &[]).map(|a| a.name.as_str()),
            Some("cnv.a.b_3_m")
        );
    }

    #[test]
    fn a_fixture_loads_the_anim_set_and_actor() {
        let root = std::env::temp_dir().join(format!(
            "openhero-facefx-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        let install = Install::open(&root).unwrap();
        let fxe = root.join("line.fxe");
        let fxa = root.join("actor.fxa");
        std::fs::write(&fxe, anim_set_file()).unwrap();
        std::fs::write(&fxa, actor_file()).unwrap();
        let options = Options {
            conversation: "cnv.fixture".into(),
            node: Some(7),
            fxe: Some(fxe.display().to_string()),
            actor: Some(fxa.display().to_string()),
        };

        let (path, set) = load_anim_set(&install, &options, "cnv.fixture").unwrap();
        assert_eq!(path, fxe.display().to_string());
        assert_eq!(set.name, "cnv.fixture.line");
        let anim = match_anim(&set, 7, "cnv.fixture.line_7_m.wem", &[]).unwrap();
        assert_eq!(anim.name, "cnv.fixture.line_7_m");
        assert_eq!(anim.end(), 1.0);

        let (path, actor) = load_actor(&install, &options).unwrap();
        assert_eq!(path, fxa.display().to_string());
        assert_eq!(actor.name, "fixture_actor");
        assert_eq!(actor.bones[0].reference.name, "fc_jaw");
        let tracks = facefx::bake(
            &actor,
            anim,
            30.0,
            FaceSpace {
                swap_yz: false,
                scale: 0.01,
            },
        );
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].positions.len(), 31);

        let no_actor = Options {
            actor: None,
            ..options
        };
        assert!(
            load_actor(&install, &no_actor)
                .unwrap_err()
                .contains("--actor is required")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A minimal synthetic FaceFX writer, mirroring the reader tests. It
    /// keeps the success fixture self-contained and independent of game data.
    #[derive(Default)]
    struct Writer {
        out: Vec<u8>,
        names: Vec<String>,
    }

    impl Writer {
        fn u16(&mut self, v: u16) {
            self.out.extend(v.to_le_bytes());
        }
        fn u32(&mut self, v: u32) {
            self.out.extend(v.to_le_bytes());
        }
        fn f32(&mut self, v: f32) {
            self.out.extend(v.to_le_bytes());
        }
        fn floats(&mut self, v: &[f32]) {
            for f in v {
                self.f32(*f);
            }
        }
        fn string(&mut self, s: &str) {
            self.u32(s.len() as u32);
            self.out.extend(s.as_bytes());
        }
        fn name(&mut self, s: &str) {
            let i = match self.names.iter().position(|n| n == s) {
                Some(i) => i,
                None => {
                    self.names.push(s.to_string());
                    self.names.len() - 1
                }
            };
            self.u32(i as u32);
        }
        fn bone(&mut self, b: &fmt_swtor::facefx::Bone) {
            self.name(&b.name);
            self.floats(&b.position);
            self.floats(&b.rotation);
            self.floats(&b.scale);
        }
        fn group(&mut self, g: &fmt_swtor::facefx::Group) {
            self.name(&g.name);
            self.u32(g.anims.len() as u32);
            for a in &g.anims {
                self.name(&a.name);
                self.u32(a.curves.len() as u32);
                for c in &a.curves {
                    self.name(&c.node);
                    self.u32(c.interpolation);
                }
                let keys: Vec<_> = a.curves.iter().flat_map(|c| c.keys.iter()).collect();
                self.u32(keys.len() as u32);
                for k in keys {
                    self.floats(&[k.time, k.value, k.slope_in, k.slope_out]);
                }
                self.u32(a.curves.len() as u32);
                for c in &a.curves {
                    self.u32(c.keys.len() as u32);
                }
                self.f32(a.blend_in);
                self.f32(a.blend_out);
                self.u32(0);
                self.string("");
                self.string("");
                self.u32(u32::MAX);
            }
        }
        fn finish(self, version: u32, classes: &[(&str, u16)]) -> Vec<u8> {
            let mut h = Writer::default();
            h.out.extend(b"FACE");
            h.u32(version);
            h.string("Bioware Edmonton");
            h.string("swtor");
            h.u32(1);
            h.u16(1);
            h.u32(1);
            h.u32(0xabcd);
            h.u32(classes.len() as u32);
            for (c, v) in classes {
                h.string(c);
                h.u16(*v);
            }
            h.u32(self.names.len() as u32);
            for n in &self.names {
                h.string(n);
            }
            h.out.extend(self.out);
            h.out
        }
    }

    fn anim_set_file() -> Vec<u8> {
        let mut w = Writer::default();
        w.name("cnv.fixture.line");
        w.u32(0);
        w.u32(1);
        w.group(&fmt_swtor::facefx::Group {
            name: "Default".into(),
            anims: vec![Anim {
                name: "cnv.fixture.line_7_m".into(),
                curves: vec![fmt_swtor::facefx::Curve {
                    node: "open".into(),
                    interpolation: 0,
                    keys: vec![
                        fmt_swtor::facefx::Key {
                            time: 0.0,
                            value: 0.0,
                            ..Default::default()
                        },
                        fmt_swtor::facefx::Key {
                            time: 1.0,
                            value: 1.0,
                            ..Default::default()
                        },
                    ],
                }],
                ..Default::default()
            }],
        });
        w.finish(1720, &facefx::ANIM_SET_CLASSES)
    }

    fn actor_file() -> Vec<u8> {
        let identity = [1.0, 0.0, 0.0, 0.0];
        let actor = Actor {
            name: "fixture_actor".into(),
            bones: vec![fmt_swtor::facefx::MasterBone {
                reference: fmt_swtor::facefx::Bone {
                    name: "fc_jaw".into(),
                    position: [0.0, 0.0, 0.0],
                    rotation: identity,
                    scale: [1.0; 3],
                },
                conjugate: identity,
                index: 0,
                weight: 1.0,
                poses: vec![],
            }],
            ..Default::default()
        };
        let mut w = Writer::default();
        w.name(&actor.name);
        w.u32(0);
        w.u32(actor.bones.len() as u32);
        for m in &actor.bones {
            w.bone(&m.reference);
            w.floats(&m.conjugate);
            w.u32(m.index);
            w.f32(m.weight);
            w.u32(m.poses.len() as u32);
        }
        w.u32(actor.nodes.len() as u32);
        w.u32(1);
        w.u32(7);
        w.u32(actor.node_map.len() as u32);
        w.group(&fmt_swtor::facefx::Group {
            name: "Default".into(),
            anims: vec![],
        });
        w.u32(actor.groups.len() as u32);
        w.u32(actor.phonemes.len() as u32);
        w.u32(actor.phoneme_names.len() as u32);
        w.finish(1720, &facefx::ACTOR_CLASSES)
    }
}
