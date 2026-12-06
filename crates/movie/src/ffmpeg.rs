//! Converts any movie `ffmpeg` reads (such as Bink `.bik`) into OpenHero's
//! `Movie` format.
//!
//! `ffprobe` reads the size and frame rate, and `ffmpeg` writes the frames as
//! JPEGs and the sound as MP3 (or FLAC if `libmp3lame` is absent). Both tools
//! are located on `PATH` (and in Homebrew's folders on macOS).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Coding, Movie};

/// JPEG quality as `ffmpeg`'s `-q:v` (2 best to 31 worst).
const QUALITY: &str = "6";
/// MP3 quality as `-q:a` (LAME VBR, 0 best to 9 worst).
const MP3_QUALITY: &str = "2";
/// Store format tag for movies built with the settings above.
pub const FORMAT: &str = "openhero-movie-v1-q6";

/// Homebrew binary folders on macOS (for apps launched from Finder).
const HOMEBREW_BINS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// Locates `ffmpeg` or `ffprobe` on `PATH` (and Homebrew on macOS).
pub fn program(name: &str) -> PathBuf {
    if cfg!(target_os = "macos") {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let on_path: Vec<PathBuf> = std::env::split_paths(&path).collect();
        first_existing(name, &on_path, |file| file.is_file())
    } else {
        PathBuf::from(name)
    }
}

fn first_existing(name: &str, on_path: &[PathBuf], exists: impl Fn(&Path) -> bool) -> PathBuf {
    if on_path.iter().any(|folder| exists(&folder.join(name))) {
        return PathBuf::from(name);
    }
    HOMEBREW_BINS
        .iter()
        .map(|folder| Path::new(folder).join(name))
        .find(|file| exists(file))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Discovered `ffmpeg` and `ffprobe` capabilities.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    mp3: bool,
}

impl Ffmpeg {
    /// Checks that `ffmpeg` and `ffprobe` are available on `PATH`.
    pub fn find() -> Result<Ffmpeg, String> {
        let encoders = run(Command::new(program("ffmpeg")).args(["-hide_banner", "-encoders"]))
            .map_err(|error| format!("no ffmpeg ({error})"))?;
        run(Command::new(program("ffprobe")).arg("-version"))
            .map_err(|error| format!("no ffprobe ({error})"))?;
        Ok(Ffmpeg {
            mp3: String::from_utf8_lossy(&encoders).contains("libmp3lame"),
        })
    }

    /// Transcodes the movie at `input` into a `Movie` byte stream.
    pub fn transcode(&self, input: &Path) -> Result<Vec<u8>, String> {
        let streams = probe(input)?;
        let video = streams
            .iter()
            .find(|s| s.get("codec_type") == Some("video"))
            .ok_or("no picture")?;
        let size = (number(video, "width")?, number(video, "height")?);
        let rate = video
            .get("r_frame_rate")
            .and_then(|rate| rate.split_once('/'))
            .and_then(|(n, d)| Some((n.parse().ok()?, d.parse().ok()?)))
            .filter(|(n, d): &(u32, u32)| *n > 0 && *d > 0)
            .ok_or("no frame rate")?;
        let pictures = run(Command::new(program("ffmpeg"))
            .args(["-v", "error", "-i"])
            .arg(input)
            .args(["-map", "0:v:0", "-an", "-f", "image2pipe", "-c:v", "mjpeg"])
            .args(["-q:v", QUALITY, "-"]))?;
        let frames = crate::split_jpegs(&pictures)?;
        let has_sound = streams.iter().any(|s| s.get("codec_type") == Some("audio"));
        let sound = if has_sound {
            let (coding, codec, format): (Coding, &[&str], &str) = if self.mp3 {
                (Coding::Mp3, &["libmp3lame", "-q:a", MP3_QUALITY], "mp3")
            } else {
                (Coding::Flac, &["flac"], "flac")
            };
            let bytes = run(Command::new(program("ffmpeg"))
                .args(["-v", "error", "-i"])
                .arg(input)
                .args(["-map", "0:a:0", "-vn", "-c:a"])
                .args(codec)
                .args(["-f", format, "-"]))?;
            Some((coding, bytes))
        } else {
            None
        };
        Ok(Movie::encode(
            size,
            rate,
            &frames,
            sound
                .as_ref()
                .map(|(coding, bytes)| (*coding, bytes.as_slice())),
        ))
    }
}

struct Stream(Vec<(String, String)>);

impl Stream {
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value.as_str())
    }
}

fn number(stream: &Stream, key: &str) -> Result<u32, String> {
    stream
        .get(key)
        .and_then(|value| value.parse().ok())
        .ok_or(format!("no {key}"))
}

/// Probes `input` with `ffprobe` and returns `(width, height, (rate_num, rate_den))`.
pub(crate) fn probe_video(input: &Path) -> Result<(u32, u32, (u32, u32)), String> {
    let streams = probe(input)?;
    let video = streams
        .iter()
        .find(|s| s.get("codec_type") == Some("video"))
        .ok_or("no picture")?;
    let (w, h) = (number(video, "width")?, number(video, "height")?);
    let rate = video
        .get("r_frame_rate")
        .and_then(|rate| rate.split_once('/'))
        .and_then(|(n, d)| Some((n.parse().ok()?, d.parse().ok()?)))
        .filter(|(n, d): &(u32, u32)| *n > 0 && *d > 0)
        .ok_or("no frame rate")?;
    Ok((w, h, rate))
}

fn probe(input: &Path) -> Result<Vec<Stream>, String> {
    let out = run(Command::new(program("ffprobe"))
        .args(["-v", "error", "-show_entries"])
        .arg("stream=codec_type,width,height,r_frame_rate")
        .arg(input))?;
    let mut streams = Vec::new();
    for line in String::from_utf8_lossy(&out).lines() {
        match line.trim() {
            "[STREAM]" => streams.push(Stream(Vec::new())),
            line => {
                if let (Some(stream), Some((key, value))) =
                    (streams.last_mut(), line.split_once('='))
                {
                    stream.0.push((key.to_string(), value.to_string()));
                }
            }
        }
    }
    Ok(streams)
}

fn run(command: &mut Command) -> Result<Vec<u8>, String> {
    let out = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "{:?} failed: {}",
            command.get_program(),
            said.lines().next().unwrap_or("(nothing said)")
        ));
    }
    Ok(out.stdout)
}
