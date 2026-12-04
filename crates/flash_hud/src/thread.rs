//! The HUD on a thread of its own.
//!
//! The HUD's ActionScript costs about 20 ms a movie frame, and drawing it and
//! reading it back costs 15 to 45 ms at 1920 by 1080. Neither may hold up the
//! game's frame, so the HUD runs here at its own pace. The host sends it
//! events and window sizes, and takes the newest finished frame whenever it
//! draws. A frame the host never took is simply replaced by the next one.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{FlashHud, Stage, Value};

/// One drawn HUD frame: straight RGBA rows.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Counts up by one for each frame drawn.
    pub number: u64,
}

enum Command {
    Invoke(String, Vec<Value>),
    Function(String, Vec<Value>),
    Ability(u32, crate::game::Ability),
    Timer(u32, Option<crate::game::Timer>),
    Gcd(Option<crate::game::Timer>),
    Mouse(crate::Mouse),
    Profile(Option<String>),
    Scale(f64),
    Options(crate::OpenHeroOptions),
    Menubar(crate::menubar::MenubarConfig),
    Resize(u32, u32),
    Inspect(Option<String>, std::sync::mpsc::SyncSender<Vec<crate::UiElement>>),
    Stop,
}

/// What the host keeps: a way to send, and the slot the newest frame lands in.
pub struct HudThread {
    commands: Sender<Command>,
    latest: Arc<Mutex<Option<Frame>>>,
    status: Arc<Mutex<Status>>,
    prefs_dock: Arc<Mutex<crate::PrefsDockState>>,
    /// Commands the HUD sent for the host, oldest first.
    outbox: Arc<Mutex<Vec<(String, Vec<Value>)>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// How the HUD thread is doing, for the host's log and debug text.
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub ready: bool,
    pub failed: Option<String>,
    /// The mean cost of the last second of work, in milliseconds.
    pub tick_ms: f32,
    pub render_ms: f32,
}

/// The longest wait between two drawn frames when nothing asks for more:
/// about 30 frames a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

impl HudThread {
    /// Start the HUD. `open` runs on the new thread and opens the install
    /// there, because the HUD's player cannot move between threads.
    pub fn start(
        open: impl FnOnce() -> Result<tor_vfs::Install, String> + Send + 'static,
        width: u32,
        height: u32,
    ) -> Self {
        let (commands, receiver) = channel();
        let latest = Arc::new(Mutex::new(None));
        let status = Arc::new(Mutex::new(Status::default()));
        let prefs_dock = Arc::new(Mutex::new(crate::PrefsDockState::default()));
        let outbox = Arc::new(Mutex::new(Vec::new()));
        let (slot, report, dock_slot, mail) = (
            latest.clone(),
            status.clone(),
            prefs_dock.clone(),
            outbox.clone(),
        );
        let handle = std::thread::Builder::new()
            .name("flash hud".into())
            .spawn(move || {
                let hud = open().and_then(|install| FlashHud::new(install, width, height));
                match hud {
                    Ok(hud) => run(hud, receiver, slot, report, dock_slot, mail),
                    Err(error) => {
                        eprintln!("flash hud: {error}");
                        if let Ok(mut s) = report.lock() {
                            s.failed = Some(error);
                        }
                    }
                }
            })
            .ok();
        Self {
            commands,
            latest,
            status,
            prefs_dock,
            outbox,
            handle,
        }
    }

    /// Send one game event, such as `setCharacterHealth`.
    pub fn invoke(&self, name: &str, args: Vec<Value>) {
        let _ = self.commands.send(Command::Invoke(name.to_string(), args));
    }

    /// Put an ability on the HUD under `id`, before the event that shows it.
    pub fn set_ability(&self, id: u32, ability: crate::game::Ability) {
        let _ = self.commands.send(Command::Ability(id, ability));
    }

    /// Start, restart or end (`None`) cooldown timer `id`.
    pub fn set_timer(&self, id: u32, timer: Option<crate::game::Timer>) {
        let _ = self.commands.send(Command::Timer(id, timer));
    }

    /// Start or end the player's global cooldown, as the HUD's timers see
    /// it. The `setGlobalCooldownTime` event that starts the sweep is sent
    /// separately.
    pub fn set_gcd(&self, timer: Option<crate::game::Timer>) {
        let _ = self.commands.send(Command::Gcd(timer));
    }

    /// Call one of the HUD's own game functions directly (see
    /// [`FlashHud::invoke_function`]).
    pub fn invoke_function(&self, name: &str, args: Vec<Value>) {
        let _ = self
            .commands
            .send(Command::Function(name.to_string(), args));
    }

    /// Pass mouse input to the HUD.
    pub fn mouse(&self, input: crate::Mouse) {
        let _ = self.commands.send(Command::Mouse(input));
    }

    /// Switch the HUD to `"default"` (`None`) or a saved profile XML (`Some`).
    pub fn set_profile(&self, xml: Option<String>) {
        let _ = self.commands.send(Command::Profile(xml));
    }

    /// Change the HUD's `GlobalScale` (`1.0` = 100%).
    pub fn set_scale(&self, scale: f64) {
        let _ = self.commands.send(Command::Scale(scale));
    }

    /// Update the OpenHero option values shown in `PreferencesWindow`.
    pub fn set_options(&self, options: crate::OpenHeroOptions) {
        let _ = self.commands.send(Command::Options(options));
    }

    /// Apply `config` to `as.Menubar`.
    pub fn set_menubar(&self, config: crate::menubar::MenubarConfig) {
        let _ = self.commands.send(Command::Menubar(config));
    }

    /// Latest `PreferencesWindow` dock state (`OpenHero -> Menubar` page + rect).
    pub fn prefs_dock(&self) -> crate::PrefsDockState {
        self.prefs_dock.lock().map(|d| *d).unwrap_or_default()
    }

    /// The commands the HUD sent for the host since the last call, oldest
    /// first, such as `cmdAbilityActivate` when a slot is clicked.
    pub fn take_commands(&self) -> Vec<(String, Vec<Value>)> {
        self.outbox
            .lock()
            .map(|mut o| std::mem::take(&mut *o))
            .unwrap_or_default()
    }

    /// Lay the HUD out for a new window size.
    pub fn resize(&self, width: u32, height: u32) {
        let _ = self.commands.send(Command::Resize(width, height));
    }

    /// The newest frame, if one was drawn since the last call.
    pub fn take_frame(&self) -> Option<Frame> {
        self.latest.lock().ok()?.take()
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Snapshot visible buttons, text fields, and windows in the Flash HUD.
    pub fn inspect_ui(&self, filter: Option<String>) -> Vec<crate::UiElement> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if self.commands.send(Command::Inspect(filter, tx)).is_err() {
            return Vec::new();
        }
        rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default()
    }
}

impl Drop for HudThread {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run(
    mut hud: FlashHud,
    commands: Receiver<Command>,
    latest: Arc<Mutex<Option<Frame>>>,
    status: Arc<Mutex<Status>>,
    prefs_dock: Arc<Mutex<crate::PrefsDockState>>,
    outbox: Arc<Mutex<Vec<(String, Vec<Value>)>>>,
) {
    let mut last_tick = Instant::now();
    let mut last_frame = Instant::now() - FRAME_INTERVAL;
    let mut number = 0u64;
    let (mut tick_total, mut render_total, mut ticks, mut renders) =
        (Duration::ZERO, Duration::ZERO, 0u32, 0u32);
    let mut window_start = Instant::now();
    let mut pending_menubar: Option<crate::menubar::MenubarConfig> = None;
    loop {
        loop {
            match commands.try_recv() {
                Ok(Command::Invoke(name, args)) => hud.invoke(&name, args),
                Ok(Command::Function(name, args)) => hud.invoke_function(&name, args),
                Ok(Command::Ability(id, ability)) => hud.set_ability(id, ability),
                Ok(Command::Timer(id, timer)) => hud.game().set_timer(id, timer),
                Ok(Command::Gcd(timer)) => hud.game().set_gcd(timer),
                Ok(Command::Mouse(input)) => hud.mouse(input),
                Ok(Command::Profile(xml)) => {
                    hud.apply_profile("default");
                    if let Some(xml) = xml {
                        hud.apply_profile_xml(&xml);
                    }
                }
                Ok(Command::Scale(scale)) => hud.set_global_scale(scale),
                Ok(Command::Options(opts)) => hud.set_options(opts),
                Ok(Command::Menubar(cfg)) => {
                    if !hud.apply_menubar(&cfg) {
                        pending_menubar = Some(cfg);
                    } else {
                        pending_menubar = None;
                    }
                }
                Ok(Command::Resize(w, h)) => hud.resize(w, h),
                Ok(Command::Inspect(filter, tx)) => {
                    let items = hud.inspect_ui(filter.as_deref());
                    let _ = tx.send(items);
                }
                Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }

        let now = Instant::now();
        // A long stall, such as a debugger pause, is not replayed in full.
        let dt = (now - last_tick).min(Duration::from_millis(250));
        last_tick = now;
        hud.tick(dt);
        if hud.stage() == Stage::Ready {
            if let Some(cfg) = pending_menubar.take()
                && !hud.apply_menubar(&cfg)
            {
                pending_menubar = Some(cfg);
            }
            let dock = hud.prefs_dock_state();
            if let Ok(mut d) = prefs_dock.lock() {
                *d = dock;
            }
        }
        let sent = hud.take_commands();
        if !sent.is_empty()
            && let Ok(mut o) = outbox.lock()
        {
            o.extend(sent);
        }
        tick_total += now.elapsed();
        ticks += 1;

        if hud.stage() == Stage::Ready && last_frame.elapsed() >= FRAME_INTERVAL {
            let started = Instant::now();
            if let Some((width, height, rgba)) = hud.render() {
                number += 1;
                if let Ok(mut slot) = latest.lock() {
                    *slot = Some(Frame {
                        width,
                        height,
                        rgba,
                        number,
                    });
                }
            }
            render_total += started.elapsed();
            renders += 1;
            last_frame = Instant::now();
        }

        if window_start.elapsed() >= Duration::from_secs(1) {
            if let Ok(mut s) = status.lock() {
                s.ready = hud.stage() == Stage::Ready;
                s.tick_ms = tick_total.as_secs_f32() * 1000.0 / ticks.max(1) as f32;
                s.render_ms = render_total.as_secs_f32() * 1000.0 / renders.max(1) as f32;
            }
            (tick_total, render_total, ticks, renders) = (Duration::ZERO, Duration::ZERO, 0, 0);
            window_start = Instant::now();
        }

        // Sleep until the next movie frame is due, at most a frame interval.
        let wait = hud.time_til_next_frame().min(FRAME_INTERVAL);
        if wait > Duration::from_millis(1) {
            std::thread::sleep(wait);
        }
    }
}
