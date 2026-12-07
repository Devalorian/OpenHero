//! Run SWTOR's character creator (`bwaui_character_create`) from the install
//! with no window, answer what it asks with sample data, and save a frame of
//! one of its pages, listing the calls and commands it made.
//!
//! usage: flash_cc_shot <out.png> [state 1-3] [seconds]
//!
//! `CC_CLICK=x,y;x,y`: clicks (HUD pixels, 1920x1080) made one second apart
//! once the page is up, to follow a step to the next page.

use std::time::Duration;

use flash_hud::{CHARACTER_CREATE_ROOT, FlashHud, Mouse, Value, set_answer};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let out = args
        .get(1)
        .ok_or("usage: flash_cc_shot <out.png> [state] [seconds]")?;
    let mut state: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let seconds: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(6.0);
    // `CC_SIZE=<w>x<h>`: another HUD size.
    let (width, height) = std::env::var("CC_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((1920, 1080));

    let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    sample_answers();
    let mut hud = FlashHud::new_root(install, width, height, None, CHARACTER_CREATE_ROOT)?;

    let step = Duration::from_secs_f32(1.0 / 60.0);
    let mut sent = false;
    for frame in 0..(seconds * 60.0) as u32 {
        hud.tick(step);
        for (name, args) in hud.take_commands() {
            eprintln!("{:5.2}s command {name} {args:?}", frame as f32 / 60.0);
            if name == "ccsGuiOnIsReady" && !sent {
                sent = true;
                hud.invoke("ccsSendCurrentState", vec![Value::Number(state)]);
            }
        }
        if frame % 60 == 0 {
            eprintln!("{:5.2}s {:?}", frame as f32 / 60.0, hud.stage());
        }
    }
    if !sent {
        eprintln!("no ccsGuiOnIsReady; sending the state anyway");
        hud.invoke("ccsSendCurrentState", vec![Value::Number(state)]);
        for _ in 0..120 {
            hud.tick(step);
        }
    }
    if let Ok(clicks) = std::env::var("CC_CLICK") {
        for p in clicks.split(';') {
            let p: Vec<f64> = p.split(',').filter_map(|v| v.parse().ok()).collect();
            if p.len() != 2 {
                continue;
            }
            hud.mouse(Mouse::Move { x: p[0], y: p[1] });
            hud.tick(step);
            hud.mouse(Mouse::Down {
                x: p[0],
                y: p[1],
                right: false,
            });
            hud.tick(step);
            hud.mouse(Mouse::Up {
                x: p[0],
                y: p[1],
                right: false,
            });
            pump(&mut hud, 360, &mut state);
        }
    }
    // `CC_HOVER=x,y`: the cursor rests there before the frame is taken.
    if let Ok(at) = std::env::var("CC_HOVER") {
        let p: Vec<f64> = at.split(',').filter_map(|v| v.parse().ok()).collect();
        if p.len() == 2 {
            hud.mouse(Mouse::Move { x: p[0], y: p[1] });
            pump(&mut hud, 120, &mut state);
        }
    }
    // `CC_TYPE=<text>`: typed into the focused field.
    if let Ok(text) = std::env::var("CC_TYPE") {
        for c in text.chars() {
            hud.type_text(flash_hud::Typing::Char(c));
            hud.tick(step);
        }
    }
    pump(&mut hud, 90, &mut state);
    for (address, size) in hud.game().asked_images() {
        eprintln!("image {address} -> {size:?}");
    }
    for (name, count) in hud.calls() {
        eprintln!("call {name} x{count}");
    }
    if let Ok(filter) = std::env::var("CC_UI") {
        for e in hud.inspect_ui(Some(&filter)) {
            eprintln!(
                "ui: {} [{}] {:.0},{:.0} {:.0}x{:.0} {:?}",
                e.path, e.kind, e.x, e.y, e.width, e.height, e.text
            );
        }
    }
    // `CC_GET=path|prop;...`: values to print.
    if let Ok(list) = std::env::var("CC_GET") {
        for item in list.split(';') {
            if let Some((path, prop)) = item.split_once('|') {
                eprintln!("get {path}.{prop} = {:?}", hud.get(path, prop));
            }
        }
    }
    // `CC_POINT=x,y`: every object drawn at that pixel, in order.
    if let Ok(at) = std::env::var("CC_POINT") {
        let p: Vec<f64> = at.split(',').filter_map(|v| v.parse().ok()).collect();
        if p.len() == 2 {
            for line in hud.objects_at(p[0], p[1]) {
                eprintln!("at: {line}");
            }
        }
    }
    let (w, h, rgba) = hud.render().ok_or("no frame")?;
    image::save_buffer(out, &rgba, w, h, image::ColorType::Rgba8).map_err(|e| e.to_string())?;
    eprintln!("saved {out}");
    Ok(())
}

/// Runs `frames` frames, answering the creator's page changes as the game
/// does: on to the next page, or to the one it asks for.
fn pump(hud: &mut FlashHud, frames: u32, state: &mut f64) {
    let step = Duration::from_secs_f32(1.0 / 60.0);
    for _ in 0..frames {
        hud.tick(step);
        for (name, args) in hud.take_commands() {
            if name != "cmdPlaySound" {
                eprintln!("command {name} {args:?}");
            }
            if name == "ccsRequestNextPage" {
                *state += 1.0;
                hud.invoke("ccsSendCurrentState", vec![Value::Number(*state)]);
            }
            if name == "ccsSetCurrentState"
                && let Some(Value::Number(n)) = args.first()
            {
                *state = *n;
                hud.invoke("ccsSendCurrentState", vec![Value::Number(*state)]);
            }
        }
    }
}

/// Sample answers in the formats the movie reads.
fn sample_answers() {
    let n = Value::Number;
    let s = |v: &str| Value::String(v.into());
    let b = Value::Bool;
    // Republic id, enabled, Empire id, enabled.
    set_answer(
        "cmdGetFactionsInfo",
        Value::List(vec![n(1.0), b(true), n(2.0), b(true)]),
    );
    // Selected, then male and female: enum and enabled.
    set_answer(
        "cmdGetGendersInfo",
        Value::List(vec![n(1.0), n(1.0), b(true), n(2.0), b(true)]),
    );
    // Default origin, style, species, gender; then each origin: id, icon,
    // entitled, label, "You are a:...", origin, allegiance, description.
    let mut classes = vec![n(3.0), n(31.0), n(1.0), n(1.0)];
    for (id, icon, label, line) in [
        (1.0, "jediknight", "Jedi Knight", "Jedi Knight"),
        (2.0, "jediconsular", "Jedi Consular", "Jedi Consular"),
        (3.0, "smuggler", "Smuggler", "Smuggler"),
        (4.0, "trooper", "Trooper", "Trooper"),
    ] {
        classes.extend([
            n(id),
            s(icon),
            b(true),
            s(label),
            s("You are a:"),
            s(line),
            s("Freelance Captain for the Republic"),
            s("Quick, clever, and answering to no one."),
        ]);
    }
    set_answer("cmdGetClassesInfo", Value::List(classes));
    // Default origin, style, species; then each style: id, label, icon,
    // description, 12 discipline values, a count and that many values.
    let mut styles = vec![n(3.0), n(31.0), n(1.0)];
    for (id, label, icon) in [
        (11.0, "Gunslinger", "gunslinger"),
        (31.0, "Operative", "operative"),
        (41.0, "Commando", "commando"),
    ] {
        styles.extend([
            n(id),
            s(label),
            s(icon),
            s("Whether ambushing enemies from stealth..."),
        ]);
        for d in 0..3 {
            styles.extend([
                s(&format!("Discipline {d}")),
                s("HEAL + MELEE"),
                s("medicine"),
                s(""),
            ]);
        }
        styles.push(n(0.0));
    }
    set_answer("cmdGetAdvancedClassesInfo", Value::List(styles));
    // Default species, then each: id, name string, picture, lock state
    // (1 unlocked), tooltip.
    let mut species = vec![n(5.0)];
    for (id, image, name) in [
        (5.0, "species_human", "Human"),
        (8.0, "species_twilek", "Twi'lek"),
        (7.0, "species_cyborg", "Cyborg"),
        (9.0, "species_zabrak_republic", "Zabrak"),
        (6.0, "species_mirialan", "Mirialan"),
    ] {
        species.extend([n(id), n(0.0), s(image), n(1.0), s(name)]);
    }
    set_answer("cmdGetBackgroundsInfo", Value::List(species));
    // Each slider: index, label, value, unlocked, one block of ticks.
    let mut sliders = vec![];
    for (i, (label, ticks)) in [
        ("BODY TYPE", 4.0),
        ("HEAD", 9.0),
        ("SKIN COLOR", 12.0),
        ("EYE COLOR", 8.0),
    ]
    .iter()
    .enumerate()
    {
        sliders.extend([n(i as f64), s(label), n(1.0), b(true), n(1.0)]);
        sliders.extend([n(1.0), n(*ticks), b(false), n(16777215.0), n(16777215.0)]);
    }
    set_answer("getsCCSSliderSelections", Value::List(sliders));
}
