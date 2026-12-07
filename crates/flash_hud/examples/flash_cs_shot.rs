//! Run SWTOR's character select (`bwaui_character_select`) from the install
//! with no window, give it a few characters and save one frame, listing the
//! calls it made on the game.
//!
//! usage: flash_cs_shot <out.png> [width] [height] [seconds]

use std::time::Duration;

use flash_hud::{FlashHud, Value, CHARACTER_SELECT_ROOT};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).ok_or("usage: flash_cs_shot <out.png> [width] [height] [seconds]")?;
    let width: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1920);
    let height: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1080);
    let seconds: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(6.0);

    let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let mut hud = FlashHud::new_root(install, width, height, None, CHARACTER_SELECT_ROOT)?;

    flash_hud::set_front_end(flash_hud::FrontEnd {
        legacy: "Thronefulx".into(),
        characters: 2,
        max_characters: 16,
        stories: ["jediknight", "jediconsular", "trooper", "smuggler", "sithwarrior", "sorcerer", "bountyhunter", "spy"]
            .iter()
            .enumerate()
            .map(|(i, icon)| (icon.to_string(), i == 0))
            .collect(),
    });
    let n = |v: f64| Value::Number(v);
    let s = |v: &str| Value::String(v.into());
    let b = Value::Bool;
    // name, id, isRepublic, planet, class icon, level, "Level n Class",
    // refundable, boosted, nameChange, originShard, active, pending,
    // originSeason
    let toon = |name: &str, id: f64, rep: bool, planet: &str, icon: &str, level: f64, line: &str| {
        vec![
            s(name), n(id), b(rep), s(planet), s(icon), n(level), s(line),
            b(false), b(false), b(false), s(""), b(true), b(false), b(false),
        ]
    };
    let mut list = Vec::new();
    list.extend(toon("Thronefulx", 1.0, true, "Tython", "larger/guardian", 2.0, "Level 2 Jedi Knight"));
    list.extend(toon("Vekra", 2.0, false, "Hutta", "larger/mercenary", 10.0, "Level 10 Bounty Hunter"));
    hud.invoke("createCharacterButtons", list);
    hud.invoke("setSelectedCharacter", vec![n(1.0)]);

    let step = Duration::from_secs_f32(1.0 / 60.0);
    for frame in 0..(seconds * 60.0) as u32 {
        hud.tick(step);
        if frame % 60 == 0 {
            eprintln!("{:5.2}s {:?}", frame as f32 / 60.0, hud.stage());
        }
    }
    // The server's name goes to the loader's `_global.setShardName`, and the
    // banner and title fill once the game says its strings are loaded.
    let shard = hud.call("_global", "setShardName", vec![Value::String("OpenHero".into())]);
    eprintln!("setShardName -> {shard:?}");
    hud.invoke("guiLocaleStringTableLoaded", vec![]);
    for _ in 0..30 {
        hud.tick(step);
    }
    // The selected row's layout, as the movie measures it.
    let slot = "_global.CharacterSelect.SelectionPanel.m_selectionPanelInstance.m_currentSlot";
    let status = format!("{slot}.m_statusWindow");
    let play = format!("{status}.m_btnTxtStatus");
    eprintln!("status window getWidth -> {:?}", hud.call(&status, "getWidth", vec![]));
    eprintln!("play button getWidth -> {:?}", hud.call(&play, "getWidth", vec![]));
    eprintln!("play button getBackgroundWidth -> {:?}", hud.call(&play, "getBackgroundWidth", vec![]));
    for name in ["_x", "_width", "_xscale"] {
        eprintln!("endcap {name} = {:?}", hud.get(&format!("{slot}.m_endcap"), name));
    }
    eprintln!("status clip _width = {:?}", hud.get(&format!("{status}.m_movieClip"), "_width"));
    for (name, count) in hud.calls() {
        eprintln!("call {name} x{count}");
    }
    for (name, args) in hud.take_commands() {
        eprintln!("command {name} {args:?}");
    }
    let (w, h, rgba) = hud.render().ok_or("no frame")?;
    image::save_buffer(out, &rgba, w, h, image::ColorType::Rgba8).map_err(|e| e.to_string())?;
    eprintln!("saved {out}");
    Ok(())
}
