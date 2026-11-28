//! Reports a conversation's camera instructions, the stage it films, and the
//! pan each "Move Camera To Mark" makes from that stage's own marks.
//!
//! ```bash
//! cargo run -p swtor_prep --example cnv_cameras -- [conversation part] [--stage <name part>]
//! ```
//!
//! The install is `OPENHERO_GAME_DIR` (or the usual folders), read-only. With
//! no conversation it reads the Republic ship droid's. `--stage` says which
//! stage to film when the conversation names none.
//!
//! A move names the mark to pan *to*; the pan starts at the mark the
//! conversation last cut to, which is how a line's "Move Camera To Mark"
//! reads. When no instruction is found, the conversation's fields are
//! printed, so `fmt_swtor::cnv`'s shape rule can be corrected.

use fmt_swtor::cnv::{self, CameraActionKind, Conversation};
use fmt_swtor::gom::{
    Node, bucket,
    fields::{self, Fields},
    prototype,
};
use fmt_swtor::stg;
use swtor_prep::camera::{self, Easing};
use swtor_prep::conventions;
use swtor_prep::math::{Transform, V3};

/// A fully voiced conversation on the Jedi Knight's ship, when none is named.
const KNOWN_CONVERSATION: &str = "cnv.location.companion_characters.multi.republic.c2n2.c2n2";

fn main() {
    let mut want = KNOWN_CONVERSATION.to_string();
    let mut stage_want: Option<String> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--stage" => {
                i += 1;
                stage_want = args.get(i).cloned();
            }
            "-h" | "--help" => {
                println!(
                    "usage: cnv_cameras [conversation part] [--stage <name part>]\n\
                     install: OPENHERO_GAME_DIR or the usual SWTOR folders\n\
                     default conversation: {KNOWN_CONVERSATION}"
                );
                return;
            }
            value => want = value.to_string(),
        }
        i += 1;
    }

    let Some(root) = tor_vfs::Install::find() else {
        eprintln!("no game install found; set OPENHERO_GAME_DIR");
        std::process::exit(1);
    };
    let install = match tor_vfs::Install::open(&root) {
        Ok(install) => install,
        Err(e) => {
            eprintln!("{}: {e}", root.display());
            std::process::exit(1);
        }
    };
    println!("install: {}", root.display());

    let Some((name, conversation, decoded)) = find_conversation(&install, &want) else {
        println!("no conversation matching {want:?}");
        return;
    };
    println!(
        "\n{name}: {} nodes, {} camera instructions",
        conversation.nodes.len(),
        conversation.camera_actions().len()
    );
    println!(
        "stage: {}",
        conversation
            .stage
            .as_deref()
            .unwrap_or("the conversation names none (--stage says which)")
    );
    if conversation.camera_actions().is_empty() {
        println!("\nno camera instruction matched the shape rule; the conversation's fields:");
        print!("{}", fields::sketch(&decoded.fields));
        return;
    }

    let wanted_stage = stage_want.or_else(|| conversation.stage.clone());
    let Some((stage_name, stage)) = wanted_stage
        .as_deref()
        .and_then(|want| find_stage(&install, want))
    else {
        let why = wanted_stage.map_or(
            "the conversation names none; --stage says which".into(),
            |want| format!("nothing matching {want:?}"),
        );
        println!("\nno stage ({why}), so the marks cannot be resolved:");
        for (node, action) in conversation.camera_actions() {
            println!("  {}", instruction(node, action));
        }
        return;
    };
    println!(
        "\nstage {stage_name}: {} marks, {} cameras",
        stage.marks.len(),
        stage.cameras().count()
    );
    for mark in stage.cameras() {
        println!(
            "  {:<8} at {} angles {} fov {}",
            mark.name,
            v3(V3::from_array(mark.position)),
            mark.angles
                .map_or("-".into(), |a| v3(V3::new(a[0], a[1], a[2]))),
            mark.field_of_view
                .map_or("-".into(), |f| format!("{f:.1}°"))
        );
    }
    let Some((conventions, findings)) = conventions::stage_conventions(&stage) else {
        println!("\nno camera of the stage framed an actor it has: no reading to film by");
        return;
    };
    print!("\n{}", findings.report());
    let Some(best) = findings.best() else {
        return;
    };
    let known = conventions::Stage::from_stage(&stage);
    // The stage's own origin; where it sits in its area is
    // `camera::stage_origin`'s job, from a body whose spawn is known.
    let origin = Transform::IDENTITY;
    println!("camera instructions, marks resolved against {stage_name}:");
    let mut last: Option<&conventions::FramedCamera> = None;
    let mut pans = 0;
    for (node, action) in conversation.camera_actions() {
        let resolved = action.mark_name().and_then(|name| {
            known
                .cameras
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(name))
        });
        print!("  {}", instruction(node, action));
        if action.kind == CameraActionKind::Move {
            match (resolved, last) {
                (None, _) => print!("  (not a mark of {stage_name})"),
                (Some(_), None) => print!("  (no earlier mark to pan from)"),
                (Some(to), Some(from)) => {
                    if let Some(seconds) = action.seconds {
                        let from_mark = conventions::reading_mark(&from.mark, best);
                        let to_mark = conventions::reading_mark(&to.mark, best);
                        match camera::move_between(
                            pans,
                            &origin,
                            &from_mark,
                            &to_mark,
                            &conventions,
                            seconds,
                            Easing::Smooth,
                            30.0,
                        ) {
                            Some(clip) => {
                                print!(
                                    "  pan {} -> {}: {} ({} keys)",
                                    from.name,
                                    to.name,
                                    clip.name,
                                    clip.positions.len()
                                );
                                pans += 1;
                            }
                            None => print!("  pan: past the last clip number"),
                        }
                    }
                }
            }
        }
        println!();
        if resolved.is_some() {
            last = resolved;
        }
    }
    if pans == 0 {
        println!(
            "\nno pan could be built: a move names the mark to pan to, and needs an earlier\n\
             instruction to cut to the mark it pans from."
        );
    }
}

fn instruction(node: Option<i64>, action: &cnv::CameraAction) -> String {
    let mark = action
        .mark
        .clone()
        .or_else(|| action.mark_ref.map(|r| format!("{r:016x}")))
        .unwrap_or_else(|| "-".into());
    format!(
        "{:<12} {:<4} {}{} (field {:016x})",
        node.map_or("conversation".to_string(), |id| format!("node {id}")),
        format!("{:?}", action.kind),
        mark,
        action
            .seconds
            .map_or(String::new(), |s| format!(" over {s:.2}s")),
        action.field
    )
}

fn v3(v: V3) -> String {
    format!("({:+.2}, {:+.2}, {:+.2})", v.x, v.y, v.z)
}

fn find_conversation(
    install: &tor_vfs::Install,
    want: &str,
) -> Option<(String, Conversation, Fields)> {
    for (hash, _) in install.iter() {
        let Some(Ok(head)) = install.read_hash_prefix(*hash, 4) else {
            continue;
        };
        if &head[..] != prototype::MAGIC {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(*hash) else {
            continue;
        };
        let Ok(node) = prototype::read(&bytes) else {
            continue;
        };
        if node.kind() != "cnv" || !node.name.contains(want) {
            continue;
        }
        let Ok(decoded) = node.decode() else {
            continue;
        };
        let Some(conversation) = cnv::read(&decoded) else {
            continue;
        };
        return Some((node.name.to_string(), conversation, decoded));
    }
    None
}

fn find_stage(install: &tor_vfs::Install, want: &str) -> Option<(String, stg::Stage)> {
    for (hash, _) in install.iter() {
        let Some(Ok(head)) = install.read_hash_prefix(*hash, 4) else {
            continue;
        };
        let is_bucket = &head[..] == b"PBUK";
        let is_prototype = &head[..] == prototype::MAGIC;
        if !is_bucket && !is_prototype {
            continue;
        }
        let Some(Ok(bytes)) = install.read_hash(*hash) else {
            continue;
        };
        let nodes: Vec<Node> = if is_prototype {
            prototype::read(&bytes).map(|n| vec![n]).unwrap_or_default()
        } else {
            bucket::read(&bytes).unwrap_or_default()
        };
        for node in nodes {
            if node.kind() != "stg" {
                continue;
            }
            if node.name != want && !node.name.contains(want) {
                continue;
            }
            let Ok(decoded) = node.decode() else {
                continue;
            };
            let stage = stg::read(&decoded);
            if stage.is_empty() {
                continue;
            }
            return Some((node.name.to_string(), stage));
        }
    }
    None
}
