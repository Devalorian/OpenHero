//! Run SWTOR's HUD with no window, send it a player the way the viewer
//! does, and print what the HUD stored for that player.
//!
//! usage: flash_hud_values [class line] [level] [seconds]
//!
//! The HUD keeps each character's data in
//! `as.UI.Managers.CharacterDataManager.m_characterData`, keyed by the id the
//! game gave it. This reads the name, class and level back through their
//! getters, so a value that went missing on the way in shows here as
//! `None` or `Null`. It also puts Force Leap in slot 1 and lists every
//! picture the HUD asked for. The install is $OPENHERO_GAME_DIR or the usual Steam
//! folder.

use std::time::Duration;

use flash_hud::{FlashHud, Value};

const PLAYER: f64 = 1.0;
const DATA: &str = "as.UI.Managers.CharacterDataManager.m_characterData";

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let class = args.get(1).cloned().unwrap_or_else(|| " ".into());
    let level: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let seconds: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8.0);

    let root = tor_vfs::Install::find().ok_or("no SWTOR install found")?;
    let install = tor_vfs::Install::open(&root).map_err(|e| e.to_string())?;
    let mut hud = FlashHud::new(install, 1920, 1080)?;

    let n = Value::Number;
    // The same events, in the same order, as the viewer's first frame.
    hud.invoke("setPlayerId", vec![n(PLAYER)]);
    hud.invoke("onChangedPlayerEnergyStyle", vec![n(2.0)]);
    hud.invoke("setCharacterResourceStyle", vec![n(PLAYER), n(2.0)]);
    hud.invoke(
        "setCharacterName",
        vec![n(PLAYER), Value::String("You".into())],
    );
    hud.invoke(
        "setCharacterClass",
        vec![n(PLAYER), Value::String(class.clone())],
    );
    hud.invoke("setCharacterIsNPC", vec![n(PLAYER), Value::Bool(false)]);
    hud.invoke("setCharacterLevel", vec![n(PLAYER), n(level)]);
    hud.invoke("setCharacterMaxHealth", vec![n(PLAYER), n(850.0)]);
    hud.invoke("setCharacterHealth", vec![n(PLAYER), n(850.0)]);
    // One ability in slot 1, as the viewer sends its bar.
    hud.set_ability(
        7,
        flash_hud::game::Ability {
            icon: "forceleap".into(),
            name: "Force Leap".into(),
            gcd: 1.5,
            ..Default::default()
        },
    );
    hud.invoke("onChangedQuickSlot", vec![n(0.0), Value::Null]);
    hud.invoke(
        "onChangedQuickSlot",
        vec![
            n(1.0),
            n(1.0),
            n(7.0),
            n(0.0),
            Value::Bool(false),
            n(7.0),
            n(0.0),
            n(0.0),
            n(0.0),
            n(0.0),
            n(1.0),
            Value::Bool(false),
            Value::Bool(false),
            n(PLAYER),
        ],
    );

    let step = Duration::from_secs_f32(1.0 / 60.0);
    for _ in 0..(seconds * 60.0) as u32 {
        hud.tick(step);
    }
    // Press slot 1 and start its 15 s cooldown and a 1.5 s global cooldown,
    // as the viewer does when the ability fires.
    let now = std::time::Instant::now();
    hud.invoke(
        "onPlayerQuickslotInputEvent",
        vec![n(1.0), n(1.0), Value::Bool(true)],
    );
    hud.game().set_timer(
        7,
        Some(flash_hud::game::Timer {
            ends: now + Duration::from_secs(15),
            duration: 15.0,
        }),
    );
    hud.game().set_gcd(Some(flash_hud::game::Timer {
        ends: now + Duration::from_millis(1500),
        duration: 1.5,
    }));
    hud.invoke("setGlobalCooldownTime", vec![n(1.5)]);
    // The game tells the HUD's timers that a cooldown started (type 2 is
    // an ability cooldown), with its time left and whole length.
    hud.invoke_function(
        "updatePlayerAbilityTimers",
        vec![n(7.0), n(2.0), n(15.0), n(15.0)],
    );
    for _ in 0..30 {
        hud.tick(step);
    }
    hud.invoke(
        "onPlayerQuickslotInputEvent",
        vec![n(1.0), n(1.0), Value::Bool(false)],
    );
    for _ in 0..30 {
        hud.tick(step);
    }
    println!("stage after {seconds} s: {:?}", hud.stage());
    println!("sent class {class:?} and level {level}");
    let path = format!("{DATA}.{PLAYER}");
    for getter in [
        "__get__name",
        "__get__className",
        "__get__level",
        "__get__maxHealth",
    ] {
        println!("{getter}: {:?}", hud.call(&path, getter, vec![]));
    }
    // Whether slot 1's timer has a listener, and what the HUD's timer
    // function returned when called directly.
    println!(
        "listeners for timer 7: {:?}",
        hud.get("as.Timers.m_abilityListeners.7.2", "length")
    );
    println!(
        "direct call: {:?}",
        hud.call(
            "api.invokes.invokeFunctions",
            "updatePlayerAbilityTimers",
            vec![n(7.0), n(2.0), n(14.0), n(15.0)]
        )
    );
    for (name, count) in hud.calls() {
        if name.contains("ooldown")
            || name.contains("GCD")
            || name.starts_with("cmd")
                && !name.starts_with("cmdGui")
                && !name.starts_with("cmdLocal")
        {
            println!("call {name}: {count}");
        }
    }
    for (address, size) in hud.game().asked_images() {
        println!("asked for {address}: {size:?}");
    }
    Ok(())
}
