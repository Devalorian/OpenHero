//! Crash reporting, panic hook, breadcrumbs, and lost render-device handling.
//!
//! Adapted from KJK (`kjk-engine/kjk`, MIT).
//!
//! Each run gets a folder where a panic writes `crash.txt` with the panic
//! message, backtrace, build and machine facts, and gameplay breadcrumbs. A
//! clean exit writes `ended`; an interactive player run writes `player`, so
//! the next launch can detect an unexpected crash or kill once (`seen`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bevy::prelude::*;

/// The panic report written inside a run's folder.
pub const CRASH: &str = "crash.txt";
/// Marker written when a run ends cleanly through the app's exit.
pub const ENDED: &str = "ended";
/// Marker written once the player has been told about a previous crash.
pub const SEEN: &str = "seen";
/// Marker for interactive player runs (windowed and unscripted).
pub const PLAYER: &str = "player";

/// How long crashed runs are kept past normal pruning, and how many of them.
const CRASH_DAYS: u64 = 30;
const CRASHES_KEPT: usize = 10;

/// Whether the current run is an interactive player run (windowed and not
/// driven by `--cmds` or `OPENHERO_SHOT`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerRun(pub bool);

impl PlayerRun {
    pub fn of(scripted: bool) -> Self {
        let forced = std::env::var("OPENHERO_PLAYER_RUN").is_ok_and(|value| value == "1");
        Self(forced || !scripted)
    }
}

/// Where gameplay was at the time of a crash, kept fresh by the viewer.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Breadcrumbs {
    pub tick: u64,
    pub area: String,
    pub conversation: Option<(String, u32)>,
    pub target: Option<String>,
    pub screen: Option<String>,
}

/// Formats a target for breadcrumbs with its name, id/tag, and distance.
pub fn aimed(name: &str, tag: &str, metres: f32) -> String {
    format!("{name} (tag {tag}, {metres:.1} m)")
}

impl std::fmt::Display for Breadcrumbs {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(out, "tick {}", self.tick)?;
        writeln!(out, "area {}", self.area)?;
        match &self.conversation {
            Some((cnv, node)) => writeln!(out, "conversation {cnv} node {node}")?,
            None => writeln!(out, "conversation none")?,
        }
        writeln!(out, "target {}", self.target.as_deref().unwrap_or("none"))?;
        writeln!(out, "screen {}", self.screen.as_deref().unwrap_or("none"))
    }
}

static CRUMBS: Mutex<Breadcrumbs> = Mutex::new(Breadcrumbs {
    tick: 0,
    area: String::new(),
    conversation: None,
    target: None,
    screen: None,
});

/// Run folder and machine facts used by the panic hook.
static HOOKED: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

/// Updates the shared breadcrumbs.
pub fn note(change: impl FnOnce(&mut Breadcrumbs)) {
    if let Ok(mut crumbs) = CRUMBS.lock() {
        change(&mut crumbs);
    }
}

/// Returns a snapshot of the breadcrumbs, or `None` if currently locked.
pub fn crumbs() -> Option<Breadcrumbs> {
    CRUMBS.try_lock().ok().map(|crumbs| crumbs.clone())
}

/// Appends the render adapter name to the crash facts.
pub fn set_adapter(adapter: &str) {
    if let Ok(mut hooked) = HOOKED.lock()
        && let Some((_, facts)) = hooked.as_mut()
    {
        facts.push_str(&format!("render adapter {adapter}\n"));
    }
}

/// Build and platform facts included in `crash.txt`.
pub fn facts() -> String {
    format!(
        "OpenHero {}\nos {} {}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// Folder holding per-run logs and crash markers.
pub fn runs_dir() -> Option<PathBuf> {
    input::settings_dir().map(|dir| dir.join("runs"))
}

/// Creates a fresh timestamped run folder under `runs_dir()`.
pub fn make_run_folder() -> Option<PathBuf> {
    let root = runs_dir()?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let folder = root.join(format!("{secs}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// Installs the panic hook so panics write `crash.txt` into `folder`.
pub fn install_hook(folder: PathBuf, facts: String) {
    let first = {
        let mut hooked = HOOKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let first = hooked.is_none();
        *hooked = Some((folder, facts));
        first
    };
    if !first {
        return;
    }
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let hooked = HOOKED.try_lock().ok().and_then(|hooked| hooked.clone());
        if let Some((folder, facts)) = hooked {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic with no message".into());
            let location = info
                .location()
                .map_or_else(|| "unknown".into(), ToString::to_string);
            let lost = device_lost();
            let message = match &lost {
                Some(reason) => format!("{}\nthen: {message}", lost_line(reason)),
                None => message,
            };
            let thread = std::thread::current();
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let crumbs = crumbs();
            let written = write_crash(
                &folder,
                &message,
                &location,
                thread.name().unwrap_or("unnamed"),
                &backtrace,
                &facts,
                crumbs.as_ref(),
            );
            if let Err(error) = written {
                eprintln!("cannot write {}: {error}", folder.join(CRASH).display());
            }
            if lost.is_some() && cfg!(not(target_os = "macos")) {
                tell_player();
            }
        }
        default(info);
    }));
}

/// Message shown when the graphics driver stops responding.
pub const DRIVER_STOPPED: &str = "The graphics driver stopped responding, so OpenHero had to close. Updating the graphics driver may fix this.";

const LOST_MARK: &str = "the graphics driver stopped responding (render device lost):";

static LOST: Mutex<Option<String>> = Mutex::new(None);
static TOLD: AtomicBool = AtomicBool::new(false);
static PLAYER_DIALOG: AtomicBool = AtomicBool::new(false);

/// Enables the error dialog on a lost render device for interactive runs.
pub fn dialog_on_lost_device(player: PlayerRun) {
    PLAYER_DIALOG.store(player.0, Ordering::Relaxed);
}

/// Records that the render device was lost and why.
pub fn lose_device(reason: String) {
    let mut lost = LOST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    lost.get_or_insert(reason);
}

/// Returns the recorded device-loss reason, if any.
pub fn device_lost() -> Option<String> {
    LOST.try_lock().ok().and_then(|lost| lost.clone())
}

fn lost_line(reason: &str) -> String {
    format!("{LOST_MARK} {reason}")
}

/// Whether `crash.txt` in `folder` was caused by a lost render device.
pub fn lost_device_in(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join(CRASH)).is_ok_and(|text| text.contains(LOST_MARK))
}

fn tell_player() {
    if !PLAYER_DIALOG.load(Ordering::Relaxed) || TOLD.swap(true, Ordering::Relaxed) {
        return;
    }
    rfd::MessageDialog::new()
        .set_title("OpenHero")
        .set_description(DRIVER_STOPPED)
        .set_level(rfd::MessageLevel::Error)
        .show();
}

/// Replaces Bevy's lost-device callback so a GPU driver hang records the
/// reason in `crash.txt` and exits cleanly instead of panicking silently.
pub struct DeviceLostPlugin;

impl Plugin for DeviceLostPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(First, end_on_lost_device)
            .add_systems(Startup, record_adapter);
    }

    fn finish(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render_app.add_systems(bevy::render::RenderStartup, watch_device);
        }
    }
}

fn record_adapter(adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>) {
    if let Some(adapter) = adapter {
        set_adapter(&format!("{} ({:?})", adapter.name, adapter.backend));
    }
}

fn watch_device(device: Res<bevy::render::renderer::RenderDevice>) {
    device
        .wgpu_device()
        .set_device_lost_callback(|reason, text| {
            let text = format!("{reason:?} {text}");
            bevy::log::error!("Caught DeviceLost error: {text}");
            lose_device(text);
        });
}

fn end_on_lost_device(mut exit: MessageWriter<AppExit>, mut ended: Local<bool>) {
    let Some(reason) = device_lost().filter(|_| !*ended) else {
        return;
    };
    *ended = true;
    bevy::log::error!("the render device was lost, so OpenHero ends");
    let hooked = HOOKED.try_lock().ok().and_then(|h| h.clone());
    if let Some((folder, facts)) = hooked
        && !folder.join(CRASH).exists()
    {
        let thread = std::thread::current();
        if let Err(error) = write_crash(
            &folder,
            &lost_line(&reason),
            "the render device",
            thread.name().unwrap_or("unnamed"),
            "",
            &facts,
            crumbs().as_ref(),
        ) {
            bevy::log::error!("cannot write {}: {error}", folder.join(CRASH).display());
        }
    }
    tell_player();
    exit.write(AppExit::error());
}

/// Message shown when only a CPU software renderer is available.
pub const SOFTWARE_ONLY: &str = "OpenHero could not find a graphics card that supports Vulkan or DirectX 12, so it has to close. Set OPENHERO_SOFTWARE_RENDERER=1 to run on a software renderer anyway.";

const ALLOW_SOFTWARE: &str = "OPENHERO_SOFTWARE_RENDERER";

/// Returns whether a windowed player run should refuse a CPU software renderer.
pub fn refuses_adapter(is_cpu: bool, scripted: bool, allowed: bool) -> bool {
    is_cpu && !scripted && !allowed
}

/// Refuses a CPU software renderer on interactive player runs unless
/// `OPENHERO_SOFTWARE_RENDERER=1` is set.
pub fn refuse_software_adapter(
    adapter: Option<Res<bevy::render::renderer::RenderAdapterInfo>>,
    player: Option<Res<PlayerRun>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(adapter) = adapter else { return };
    let is_cpu = format!("{:?}", adapter.device_type) == "Cpu";
    let is_player = player.is_some_and(|p| p.0);
    let allowed = std::env::var(ALLOW_SOFTWARE).is_ok_and(|value| value == "1");
    if !refuses_adapter(is_cpu, !is_player, allowed) {
        return;
    }
    bevy::log::error!(
        adapter = %adapter.name,
        backend = ?adapter.backend,
        "only a software renderer was found ({ALLOW_SOFTWARE}=1 overrides)"
    );
    rfd::MessageDialog::new()
        .set_title("OpenHero")
        .set_description(SOFTWARE_ONLY)
        .set_level(rfd::MessageLevel::Error)
        .show();
    exit.write(AppExit::error());
}

/// Writes (or appends) `crash.txt` inside `folder`.
pub fn write_crash(
    folder: &Path,
    message: &str,
    location: &str,
    thread: &str,
    backtrace: &str,
    facts: &str,
    crumbs: Option<&Breadcrumbs>,
) -> std::io::Result<()> {
    use std::io::Write;
    let crumbs = crumbs.map_or_else(|| "breadcrumbs: unavailable\n".into(), ToString::to_string);
    let text = format!(
        "panic: {message}\nat {location}\nthread {thread}\n\n{facts}\n{crumbs}\nbacktrace:\n{backtrace}\n"
    );
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(CRASH))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Writes an empty marker file (`ENDED`, `SEEN`, `PLAYER`) into `folder`.
pub fn mark(folder: &Path, name: &str) {
    if let Err(error) = std::fs::write(folder.join(name), b"") {
        eprintln!("cannot write {}: {error}", folder.join(name).display());
    }
}

/// Returns the newest interactive run in `runs` (other than `current`) that
/// crashed or never wrote `ENDED` and has not yet been marked `SEEN`.
pub fn unexpected_end(runs: &Path, current: &Path) -> Option<PathBuf> {
    let mut folders = run_folders(runs);
    folders.sort();
    folders.into_iter().rev().find(|folder| {
        folder != current
            && folder.join(PLAYER).exists()
            && !folder.join(SEEN).exists()
            && (folder.join(CRASH).exists() || !folder.join(ENDED).exists())
    })
}

pub fn run_folders(runs: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(runs).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        },
    )
}

/// Keeps the newest `keep` run folders plus up to `CRASHES_KEPT` recent crashes.
pub fn kept(mut folders: Vec<PathBuf>, keep: usize, now: SystemTime) -> Vec<PathBuf> {
    folders.sort();
    let old = folders.len().saturating_sub(keep);
    let recent = |folder: &PathBuf| {
        std::fs::metadata(folder.join(CRASH))
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| {
                now.duration_since(at)
                    .map_or(true, |age| age < Duration::from_secs(CRASH_DAYS * 86_400))
            })
    };
    let mut crashed: Vec<PathBuf> = folders[..old]
        .iter()
        .filter(|folder| recent(folder))
        .cloned()
        .collect();
    crashed.drain(..crashed.len().saturating_sub(CRASHES_KEPT));
    crashed.extend(folders.drain(old..));
    crashed
}

/// Removes old run folders in `runs`, keeping the newest `keep` plus recent crashes.
pub fn prune(runs: &Path, keep: usize) {
    let all = run_folders(runs);
    let keep_set: std::collections::HashSet<PathBuf> = kept(all.clone(), keep, SystemTime::now())
        .into_iter()
        .collect();
    for folder in all {
        if !keep_set.contains(&folder) {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unexpected_end_finds_unseen_crashed_player_run() {
        let root = std::env::temp_dir().join(format!("openhero-crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let clean = root.join("0001");
        let crashed = root.join("0002");
        let current = root.join("0003");
        for dir in [&clean, &crashed, &current] {
            std::fs::create_dir_all(dir).unwrap();
            mark(dir, PLAYER);
        }
        mark(&clean, ENDED);
        assert_eq!(unexpected_end(&root, &current), Some(crashed.clone()));
        mark(&crashed, SEEN);
        assert_eq!(unexpected_end(&root, &current), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_cpu_adapter_for_windowed_player_only() {
        assert!(refuses_adapter(true, false, false));
        assert!(!refuses_adapter(true, true, false));
        assert!(!refuses_adapter(true, false, true));
        assert!(!refuses_adapter(false, false, false));
    }
}
