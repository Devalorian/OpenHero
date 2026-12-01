//! Run SWTOR's HUD from the install with no window and save one frame.
//!
//! usage: flash_hud_shot <out.png> [width] [height] [seconds]
//!
//! The HUD gets the player and target from the reference picture: a level 2
//! Jedi Guardian named Thronefulx, and a level 1 Flesh Raider Hunter 8.66 m
//! away. The install is $OPENHERO_GAME_DIR or the usual Steam folder.

use std::time::Duration;

use flash_hud::{FlashHud, Stage, Value};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let out = args
        .get(1)
        .ok_or("usage: flash_hud_shot <out.png> [width] [height] [seconds]")?;
    let width: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1920);
    let height: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1080);
    let seconds: f32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(6.0);

    let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let mut hud = FlashHud::new(install, width, height)?;

    let n = |v: f64| Value::Number(v);
    let s = |v: &str| Value::String(v.into());
    let (player, target) = (1001.0, 2002.0);
    hud.invoke("setPlayerId", vec![n(player)]);
    for (name, args) in [
        ("setCharacterName", vec![n(player), s("Thronefulx")]),
        ("setCharacterLevel", vec![n(player), n(2.0)]),
        ("setCharacterMaxHealth", vec![n(player), n(520.0)]),
        ("setCharacterHealth", vec![n(player), n(520.0)]),
        ("setCharacterMaxResource", vec![n(player), n(12.0)]),
        ("setCharacterResource", vec![n(player), n(12.0)]),
        ("setCharacterResourceStyle", vec![n(player), n(2.0)]),
        ("setCharacterClass", vec![n(player), s("Jedi Guardian")]),
    ] {
        hud.invoke(name, args);
    }
    hud.invoke("onChangedPlayerEnergyStyle", vec![n(2.0)]);
    hud.invoke("onChangedTargetId", vec![n(target)]);
    for (name, args) in [
        (
            "setCharacterName",
            vec![n(target), s("Flesh Raider Hunter")],
        ),
        ("setCharacterLevel", vec![n(target), n(1.0)]),
        ("setCharacterMaxHealth", vec![n(target), n(300.0)]),
        ("setCharacterHealth", vec![n(target), n(300.0)]),
        ("setCharacterIsNPC", vec![n(target), Value::Bool(true)]),
        ("setCharacterClass", vec![n(target), s("Ranged")]),
    ] {
        hud.invoke(name, args);
    }
    hud.invoke("onChangedTargetRange", vec![n(8.66)]);

    let step = Duration::from_secs_f32(1.0 / 60.0);
    let frames = (seconds * 60.0) as u32;
    let started = std::time::Instant::now();
    for frame in 0..frames {
        hud.tick(step);
        if frame % 60 == 0 {
            eprintln!("{:5.2}s {:?}", frame as f32 / 60.0, hud.stage());
        }
    }
    eprintln!(
        "{frames} frames in {:.2?}; {:?}",
        started.elapsed(),
        hud.stage()
    );
    if hud.stage() != Stage::Ready {
        eprintln!("the HUD never got ready");
    }
    eprintln!(
        "colour table: {} entries",
        hud.game().colour_table().len() / 2
    );
    let mut last = None;
    for i in 0..5 {
        let tick_started = std::time::Instant::now();
        for _ in 0..60 {
            hud.tick(step);
        }
        let ticks = tick_started.elapsed() / 60;
        let render_started = std::time::Instant::now();
        last = hud.render();
        eprintln!(
            "pass {i}: tick {ticks:.2?} each, render and read-back {:.2?}",
            render_started.elapsed()
        );
    }
    let (w, h, rgba) = last.ok_or("the HUD did not render")?;
    image::save_buffer(out, &rgba, w, h, image::ColorType::Rgba8).map_err(|e| e.to_string())?;
    eprintln!("wrote {out} ({w}x{h})");
    Ok(())
}
