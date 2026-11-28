//! Reports a conversation stage's camera and actor marks, what they settle
//! about SWTOR's mark conventions, and the shots and pans they give.
//!
//! ```bash
//! cargo run -p swtor_prep --example stage_check -- [name part] [--move <seconds>]
//! ```
//!
//! The install is `OPENHERO_GAME_DIR` (or the usual folders), read-only. With
//! no name it reports every stage it finds; with one, the stages whose names
//! contain it. When a stage's marks are not recognised by shape, its fields
//! are printed instead, so `fmt_swtor::stg`'s shapes can be corrected.
//!
//! `--move 2.5` films a pan from each camera mark to the next over that many
//! seconds. A conversation's own camera instructions give the real marks and
//! seconds (`cnv_cameras` plays those).

use fmt_swtor::gom::{
    Node, bucket,
    fields::{self, Fields},
    prototype,
};
use fmt_swtor::stg;
use swtor_prep::camera::{self, Easing};
use swtor_prep::conventions;
use swtor_prep::math::{Transform, V3};

fn main() {
    let mut want: Option<String> = None;
    let mut move_seconds: Option<f32> = None;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--move" => {
                i += 1;
                move_seconds = args.get(i).and_then(|v| v.parse().ok());
            }
            "-h" | "--help" => {
                println!(
                    "usage: stage_check [name part] [--move <seconds>]\n\
                     install: OPENHERO_GAME_DIR or the usual SWTOR folders"
                );
                return;
            }
            value => want = Some(value.to_string()),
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

    let mut found = 0;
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
        let nodes = if is_prototype {
            prototype::read(&bytes).map(|n| vec![n]).unwrap_or_default()
        } else {
            bucket::read(&bytes).unwrap_or_default()
        };
        for node in nodes {
            if node.kind() != "stg" {
                continue;
            }
            if want
                .as_ref()
                .is_some_and(|want| !node.name.contains(want.as_str()))
            {
                continue;
            }
            match node.decode() {
                Ok(fields) => {
                    found += 1;
                    report(&node, &fields, move_seconds);
                }
                Err(e) => println!("{}: {e}", node.name),
            }
        }
    }
    if found == 0 {
        let named = want.map_or(String::new(), |want| format!(" matching {want:?}"));
        println!("no stage found{named}");
    }
}

fn report(node: &Node, fields: &Fields, move_seconds: Option<f32>) {
    let stage = stg::read(fields);
    println!(
        "\n{} ({:016x}): {} marks ({} cameras, {} actors, {} AUTO), {} stage floats",
        node.name,
        node.id,
        stage.marks.len(),
        stage.cameras().count(),
        stage.actors().count(),
        stage.autos().count(),
        stage.numbers.len()
    );
    if !stage.numbers.is_empty() {
        println!("  stage numbers {:?}", stage.numbers);
    }
    for mark in &stage.marks {
        println!(
            "  {:<8} {:?} place {} at {} angles {}{} fov {}{}{}",
            mark.name,
            mark.kind,
            shape(mark.place),
            v3(V3::from_array(mark.position)),
            mark.angles
                .map_or("-".into(), |a| v3(V3::new(a[0], a[1], a[2]))),
            match mark.angle_shape {
                Some(s) => format!(" ({})", shape(s)),
                None => String::new(),
            },
            mark.field_of_view
                .map_or("-".into(), |f| format!("{f:.1}°")),
            if mark.frames.is_empty() {
                String::new()
            } else {
                format!(" frames [{}]", mark.frames.join(", "))
            },
            if mark.numbers.is_empty() {
                String::new()
            } else {
                format!(" numbers {:?}", mark.numbers)
            },
        );
    }
    if stage.is_empty() {
        println!("  no mark found by shape; the stage's fields:");
        print!("{}", fields::sketch(&fields.fields));
        return;
    }

    let Some((conventions, findings)) = conventions::stage_conventions(&stage) else {
        println!("  no camera framed an actor the stage has: nothing to settle");
        return;
    };
    print!("{}", findings.report());
    let Some(best) = findings.best() else {
        return;
    };
    let known = conventions::Stage::from_stage(&stage);
    // The stage's own origin. Where it sits in its area is
    // `camera::stage_origin`'s job, from a body whose spawn is known.
    let origin = Transform::IDENTITY;
    println!(
        "\nshots filmed from the stage's own origin (frame: Y_UP, to check against the rooms):"
    );
    for camera_mark in &known.cameras {
        let mark = conventions::reading_mark(&camera_mark.mark, best);
        let pose = camera::camera_pose(&origin, &mark, &conventions);
        let roll = camera::roll_of(&pose);
        println!(
            "  {:<8} eye {} looking {} fov {:>5.1}°{}",
            camera_mark.name,
            v3(pose.eye),
            v3(pose.forward()),
            pose.field_of_view,
            if roll.abs() > 0.5 {
                format!(", rolled {roll:.1}°")
            } else {
                String::new()
            }
        );
    }

    if let Some(seconds) = move_seconds {
        println!("\npans from each camera mark to the next, over {seconds} s:");
        for (i, pair) in known.cameras.windows(2).enumerate() {
            let from = conventions::reading_mark(&pair[0].mark, best);
            let to = conventions::reading_mark(&pair[1].mark, best);
            match camera::move_between(
                i,
                &origin,
                &from,
                &to,
                &conventions,
                seconds,
                Easing::Smooth,
                30.0,
            ) {
                Some(clip) => println!(
                    "  {} -> {}: {} ({} keys, {} s)",
                    pair[0].name,
                    pair[1].name,
                    clip.name,
                    clip.positions.len(),
                    clip.length
                ),
                None => println!(
                    "  {} -> {}: past the last clip number",
                    pair[0].name, pair[1].name
                ),
            }
        }
    } else {
        println!(
            "\nmovement: a line's camera instructions name the marks and the pan's seconds.\n\
             cnv_cameras plays those from a conversation; --move <seconds> films the pan\n\
             between consecutive cameras here instead."
        );
    }
}

fn shape(shape: stg::Shape) -> &'static str {
    match shape {
        stg::Shape::Vector => "vector",
        stg::Shape::Floats => "floats",
    }
}

fn v3(v: V3) -> String {
    format!("({:+.2}, {:+.2}, {:+.2})", v.x, v.y, v.z)
}
