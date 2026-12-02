//! Window mode, safe fullscreen handling, frame pacing, and crash-safe display
//! trial recovery.
//!
//! Adapted from KJK (`kjk-engine/kjk`, MIT).
//!
//! - Exclusive fullscreen is enabled only on Linux (`exclusive_on`). On
//!   Windows and macOS, fullscreen uses borderless fullscreen instead, which
//!   avoids winit panics on macOS and Vulkan NVIDIA device-lost freezes on
//!   Windows.
//! - `SMALLEST_WINDOW` (320 x 240 points) keeps Bevy's SSAO and bloom
//!   textures inside GPU limits when the player resizes the window.
//! - Non-default display settings write a `display.trial` marker until the
//!   viewer runs cleanly for a few seconds. If the viewer crashes before then,
//!   the next start resets back to windowed mode (`recover`), as does
//!   `--reset-display`.
//! - Alt+Enter toggles between windowed and borderless fullscreen.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use bevy::window::{
    MonitorSelection, PresentMode, PrimaryWindow, VideoModeSelection, WindowMode,
    WindowResizeConstraints,
};

/// Minimum window size in points. Smaller windows can ask Bevy's SSAO or
/// bloom passes for textures outside GPU limits.
pub const SMALLEST_WINDOW: Vec2 = Vec2::new(320.0, 240.0);

/// Resize constraints enforcing `SMALLEST_WINDOW`.
pub fn window_limits() -> WindowResizeConstraints {
    WindowResizeConstraints {
        min_width: SMALLEST_WINDOW.x,
        min_height: SMALLEST_WINDOW.y,
        ..default()
    }
}

/// Whether exclusive fullscreen modes are used on this OS.
pub fn exclusive_on() -> bool {
    cfg!(target_os = "linux")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    Window,
    Borderless,
    Fullscreen,
}

impl DisplayMode {
    pub fn named(name: &str) -> DisplayMode {
        match name.trim() {
            "borderless" => DisplayMode::Borderless,
            "fullscreen" => DisplayMode::Fullscreen,
            _ => DisplayMode::Window,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DisplayMode::Window => "window",
            DisplayMode::Borderless => "borderless",
            DisplayMode::Fullscreen => "fullscreen",
        }
    }
}

/// Saved and live window settings.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub mode: DisplayMode,
    pub size: Option<UVec2>,
    pub vsync: bool,
    pub frame_limit: Option<u32>,
}

impl Default for Display {
    fn default() -> Display {
        Display {
            mode: DisplayMode::Window,
            size: None,
            vsync: true,
            frame_limit: None,
        }
    }
}

/// Parses `<width>x<height>` (such as `1920x1080`).
pub fn size_named(name: &str) -> Option<UVec2> {
    let (width, height) = name.split_once('x')?;
    let size = UVec2::new(width.trim().parse().ok()?, height.trim().parse().ok()?);
    (size.x > 0 && size.y > 0).then_some(size)
}

fn size_name(size: UVec2) -> String {
    format!("{}x{}", size.x, size.y)
}

/// Recorded when a previous display trial crashed or `--reset-display` ran.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct DisplayReset {
    pub manual: bool,
}

impl DisplayReset {
    pub fn notice(&self) -> &'static str {
        if self.manual {
            "Display settings were reset to a window."
        } else {
            "The last display mode did not finish starting, so OpenHero opened in a window."
        }
    }
}

const SETTINGS_FILE: &str = "display.txt";
const TRIAL_FILE: &str = "display.trial";
const SETTLE_FRAMES: u32 = 120;
const SETTLE_SECONDS: u64 = 5;

fn settings_path() -> Option<PathBuf> {
    input::settings_dir().map(|dir| dir.join(SETTINGS_FILE))
}

fn trial_path() -> Option<PathBuf> {
    input::settings_dir().map(|dir| dir.join(TRIAL_FILE))
}

impl Display {
    /// Parses key=value lines from `display.txt`.
    pub fn parse(text: &str) -> Display {
        let mut display = Display::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "mode" => display.mode = DisplayMode::named(value),
                "size" => display.size = size_named(value),
                "vsync" => display.vsync = value != "0" && value != "false",
                "frame_limit" => {
                    display.frame_limit = value.parse::<u32>().ok().filter(|&v| v > 0);
                }
                _ => {}
            }
        }
        display
    }

    /// Formats `self` as key=value lines for `display.txt`.
    pub fn format(&self) -> String {
        let mut out = format!(
            "mode={}\nvsync={}\n",
            self.mode.name(),
            if self.vsync { 1 } else { 0 }
        );
        if let Some(size) = self.size {
            out.push_str(&format!("size={}\n", size_name(size)));
        }
        if let Some(limit) = self.frame_limit {
            out.push_str(&format!("frame_limit={limit}\n"));
        }
        out
    }

    /// Loads `display.txt`, recovering to windowed mode if `reset` is true or
    /// if a previous trial marker is still on disk.
    pub fn load(reset: bool) -> (Display, Option<DisplayReset>) {
        let mut display = settings_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|text| Display::parse(&text))
            .unwrap_or_default();

        let crashed_trial = trial_path().is_some_and(|p| p.exists());
        if reset || crashed_trial {
            if let Some(trial) = trial_path() {
                let _ = std::fs::remove_file(trial);
            }
            display.mode = DisplayMode::Window;
            display.size = None;
            display.save();
            return (display, Some(DisplayReset { manual: reset }));
        }
        (display, None)
    }

    /// Saves `self` atomically to `display.txt`.
    pub fn save(&self) {
        if let Some(path) = settings_path() {
            let _ = store::write_atomically(&path, self.format().as_bytes());
        }
    }

    /// Converts `self.mode` into a Bevy `WindowMode`, respecting `exclusive_on`.
    pub fn window_mode(&self) -> WindowMode {
        match self.mode {
            DisplayMode::Window => WindowMode::Windowed,
            DisplayMode::Borderless => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            DisplayMode::Fullscreen if exclusive_on() => {
                WindowMode::Fullscreen(MonitorSelection::Current, VideoModeSelection::Current)
            }
            DisplayMode::Fullscreen => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
        }
    }

    /// Converts `self.vsync` into a Bevy `PresentMode`.
    pub fn present_mode(&self) -> PresentMode {
        if self.vsync {
            PresentMode::AutoVsync
        } else {
            PresentMode::AutoNoVsync
        }
    }
}

/// Schedule that sleeps at the end of a frame when `Display::frame_limit` is set.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct Pace;

#[derive(Resource)]
struct Trial {
    path: Option<PathBuf>,
    started: Instant,
    frames: u32,
    active: bool,
}

#[derive(Resource, Default)]
struct LastFrame(Option<Instant>);

/// Applies `Display` changes, toggles borderless with Alt+Enter, paces the
/// frame rate, and clears `display.trial` once the window has settled.
pub struct DisplayPlugin;

impl Plugin for DisplayPlugin {
    fn build(&self, app: &mut App) {
        let trial = trial_path();
        let active = app
            .world()
            .get_resource::<Display>()
            .is_some_and(|d| d.mode != DisplayMode::Window);
        if active && let Some(path) = &trial {
            let _ = store::write_atomically(path, b"trial");
        }
        app.insert_resource(Trial {
            path: trial,
            started: Instant::now(),
            frames: 0,
            active,
        })
        .init_resource::<LastFrame>()
        .add_systems(
            Update,
            (alt_enter, apply_display, settle_trial)
                .chain()
                .in_set(crate::Stage::Window),
        )
        .add_systems(Pace, pace);

        let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
        order.insert_after(Last, Pace);
    }
}

fn alt_enter(keys: Res<ButtonInput<KeyCode>>, mut display: ResMut<Display>) {
    let alt = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
    if alt && keys.just_pressed(KeyCode::Enter) {
        display.mode = match display.mode {
            DisplayMode::Window => DisplayMode::Borderless,
            DisplayMode::Borderless | DisplayMode::Fullscreen => DisplayMode::Window,
        };
        display.save();
    }
}

fn apply_display(display: Res<Display>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if !display.is_changed() {
        return;
    }
    for mut window in &mut windows {
        window.mode = display.window_mode();
        window.present_mode = display.present_mode();
        if display.mode == DisplayMode::Window
            && let Some(size) = display.size
        {
            window.resolution.set_physical_resolution(size.x, size.y);
        }
    }
}

fn settle_trial(mut trial: ResMut<Trial>) {
    if !trial.active {
        return;
    }
    trial.frames += 1;
    if trial.frames >= SETTLE_FRAMES
        && trial.started.elapsed() >= Duration::from_secs(SETTLE_SECONDS)
    {
        if let Some(path) = &trial.path {
            remove_trial(path);
        }
        trial.active = false;
    }
}

fn remove_trial(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn pace(display: Res<Display>, mut last: ResMut<LastFrame>) {
    let Some(limit) = display.frame_limit.filter(|&v| v > 0) else {
        last.0 = Some(Instant::now());
        return;
    };
    let budget = Duration::from_secs_f64(1.0 / f64::from(limit));
    let now = Instant::now();
    if let Some(prev) = last.0 {
        let elapsed = now.saturating_duration_since(prev);
        if let Some(remaining) = budget.checked_sub(elapsed) {
            std::thread::sleep(remaining);
        }
    }
    last.0 = Some(Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_format_and_parse_round_trip() {
        let original = Display {
            mode: DisplayMode::Borderless,
            size: Some(UVec2::new(1920, 1080)),
            vsync: false,
            frame_limit: Some(120),
        };
        let parsed = Display::parse(&original.format());
        assert_eq!(parsed, original);
    }

    #[test]
    fn size_named_rejects_zero_or_invalid() {
        assert_eq!(size_named("1280x720"), Some(UVec2::new(1280, 720)));
        assert_eq!(size_named("0x720"), None);
        assert_eq!(size_named("wide"), None);
    }
}
