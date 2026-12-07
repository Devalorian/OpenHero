//! Particle and FX specification files (`.prt`, `.fxspec`).
//!
//! Text files starting with `!` comment lines (excluding character
//! specifications) that list dotted `.Property=Value` settings and nested
//! `EmitSpec` / `EmitFXSpec` references.

use std::collections::BTreeMap;

/// A parsed particle or FX specification.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FxSpec {
    pub header: Vec<String>,
    pub properties: BTreeMap<String, String>,
    pub nested_specs: Vec<String>,
}

fn decode_utf16_or_utf8(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xff, 0xfe]) || (bytes.len() >= 2 && bytes.len().is_multiple_of(2) && bytes[1] == 0) {
        let body = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
        if !body.len().is_multiple_of(2) {
            return Err("UTF-16 file has an odd length".into());
        }
        let units: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        return String::from_utf16(&units).map_err(|_| "invalid UTF-16 text".into());
    }
    crate::mat::decode_text(bytes).map_err(|e| e.0)
}

/// Reads a particle or FX specification from raw bytes.
pub fn read(bytes: &[u8]) -> Result<FxSpec, String> {
    let text = decode_utf16_or_utf8(bytes)?;
    parse(&text)
}

/// Parses a particle or FX specification from text.
pub fn parse(text: &str) -> Result<FxSpec, String> {
    let mut lines = text.lines().peekable();
    let first = lines
        .peek()
        .map(|l| l.trim())
        .ok_or_else(|| "empty fxspec".to_string())?;
    if !first.starts_with('!') || first.contains("Character Specification for") {
        return Err("not a particle/fx specification".to_string());
    }

    let mut spec = FxSpec::default();
    let mut saw_dot_prop = false;

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('!') {
            spec.header.push(comment.trim().to_string());
            continue;
        }
        if line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key.starts_with('.') {
                saw_dot_prop = true;
            }
            if (key.eq_ignore_ascii_case("EmitSpec")
                || key.eq_ignore_ascii_case("EmitFXSpec")
                || key.eq_ignore_ascii_case(".EmitAtDeathSpec"))
                && !val.is_empty()
                && !spec.nested_specs.iter().any(|s| s == val)
            {
                spec.nested_specs.push(val.to_string());
            }
            spec.properties.insert(key.to_string(), val.to_string());
        }
    }

    if !saw_dot_prop && spec.properties.is_empty() {
        return Err("fxspec has no properties".to_string());
    }
    Ok(spec)
}

/// A HeroEngine numeric range (`<min,max,mid,bias>`) or fixed scalar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub mid: f32,
    pub bias: f32,
}

impl Range {
    /// Returns a constant range with all bounds set to `value`.
    pub const fn fixed(value: f32) -> Self {
        Self {
            min: value,
            max: value,
            mid: value,
            bias: 0.0,
        }
    }

    /// Returns the midpoint `(min + max) * 0.5`.
    pub fn midpoint(&self) -> f32 {
        (self.min + self.max) * 0.5
    }

    /// Samples a value in `[min, max]` for a normalized parameter `u` in `0.0..=1.0`,
    /// applying HeroEngine's `bias` (`-1..1`) skew when non-zero.
    pub fn sample(&self, u: f32) -> f32 {
        if (self.max - self.min).abs() < 1e-6 {
            return self.min;
        }
        let t = u.clamp(0.0, 1.0);
        let b = self.bias.clamp(-0.95, 0.95);
        let skewed = if b.abs() > 1e-4 {
            let exp = ((1.0 - b) / (1.0 + b)).clamp(0.1, 10.0);
            t.powf(exp)
        } else {
            t
        };
        self.min + (self.max - self.min) * skewed
    }

    /// Transforms `min`, `max`, and `mid` by a monotonic mapping function.
    pub fn map(self, f: impl Fn(f32) -> f32) -> Self {
        let a = f(self.min);
        let b = f(self.max);
        let (min, max) = if a <= b { (a, b) } else { (b, a) };
        Self {
            min,
            max,
            mid: f(self.mid),
            bias: self.bias,
        }
    }
}

/// Interpolation mode for a HeroEngine keyframe (`L`, `S`, `I`, `O`, `H`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interp {
    #[default]
    Linear,
    Smooth,
    EaseIn,
    EaseOut,
    Hold,
}

/// Loop mode after the final `]` of a HeroEngine curve (`O`, `L`, `P`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurveLoopMode {
    #[default]
    Once,
    Loop,
    PingPong,
}

/// A single keyframe in a HeroEngine `[t:val:interp]` curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe<T> {
    pub t: f32,
    pub value: T,
    pub interp: Interp,
}

/// A HeroEngine curve over normalised time `0.0..=1.0`, with optional loop
/// mode (`O`/`L`/`P`) and explicit cycle period (`;seconds`).
#[derive(Debug, Clone, PartialEq)]
pub struct Curve<T> {
    pub keys: Vec<Keyframe<T>>,
    pub loop_mode: CurveLoopMode,
    pub cycle_duration: Option<f32>,
}

impl<T> Curve<T> {
    /// Creates a constant single-key curve.
    pub fn constant(value: T) -> Self {
        Self {
            keys: vec![Keyframe {
                t: 0.0,
                value,
                interp: Interp::Linear,
            }],
            loop_mode: CurveLoopMode::Once,
            cycle_duration: None,
        }
    }

    /// Maps an elapsed time in seconds to normalised curve time `0.0..=1.0`,
    /// respecting `cycle_duration` and `loop_mode`.
    pub fn normalized_time(&self, elapsed: f32, fallback_duration: f32) -> f32 {
        let period = self
            .cycle_duration
            .filter(|&d| d > 1e-4)
            .unwrap_or_else(|| fallback_duration.max(1e-4));
        let raw = (elapsed / period).max(0.0);
        match self.loop_mode {
            CurveLoopMode::Once => raw.clamp(0.0, 1.0),
            CurveLoopMode::Loop => raw.fract(),
            CurveLoopMode::PingPong => {
                let phase = raw % 2.0;
                if phase <= 1.0 { phase } else { 2.0 - phase }
            }
        }
    }
}

impl Curve<f32> {
    /// Evaluates the scalar curve at normalised time `t` in `0.0..=1.0`.
    pub fn sample(&self, t: f32) -> f32 {
        sample_curve(&self.keys, t, |a, b, u| a + (b - a) * u).unwrap_or(0.0)
    }

    /// Evaluates the scalar curve at `elapsed` seconds, using `cycle_duration`
    /// and `loop_mode` when present or `fallback_duration` otherwise.
    pub fn sample_at(&self, elapsed: f32, fallback_duration: f32) -> f32 {
        self.sample(self.normalized_time(elapsed, fallback_duration))
    }
}

impl Curve<[f32; 4]> {
    /// Evaluates the RGBA colour curve at normalised time `t` in `0.0..=1.0`.
    pub fn sample(&self, t: f32) -> [f32; 4] {
        sample_curve(&self.keys, t, |a, b, u| {
            [
                a[0] + (b[0] - a[0]) * u,
                a[1] + (b[1] - a[1]) * u,
                a[2] + (b[2] - a[2]) * u,
                a[3] + (b[3] - a[3]) * u,
            ]
        })
        .unwrap_or([1.0, 1.0, 1.0, 1.0])
    }

    /// Evaluates the RGBA curve at `elapsed` seconds.
    pub fn sample_at(&self, elapsed: f32, fallback_duration: f32) -> [f32; 4] {
        self.sample(self.normalized_time(elapsed, fallback_duration))
    }
}

fn sample_curve<T: Copy>(
    keys: &[Keyframe<T>],
    t: f32,
    lerp: impl Fn(T, T, f32) -> T,
) -> Option<T> {
    let first = keys.first()?;
    if keys.len() == 1 || t <= first.t {
        return Some(first.value);
    }
    let last = keys.last()?;
    if t >= last.t {
        return Some(last.value);
    }
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if t <= b.t {
            let span = b.t - a.t;
            if span <= 0.0 || a.interp == Interp::Hold {
                return Some(a.value);
            }
            let raw_u = ((t - a.t) / span).clamp(0.0, 1.0);
            let u = match a.interp {
                Interp::Linear => raw_u,
                Interp::Smooth => raw_u * raw_u * (3.0 - 2.0 * raw_u),
                Interp::EaseIn => raw_u * raw_u,
                Interp::EaseOut => 1.0 - (1.0 - raw_u) * (1.0 - raw_u),
                Interp::Hold => 0.0,
            };
            return Some(lerp(a.value, b.value, u));
        }
    }
    Some(last.value)
}

/// Parses a `(x,y,z)` or bare `x,y,z` vector string.
pub fn parse_vec3(raw: &str) -> Option<[f32; 3]> {
    let s = raw.trim();
    let inner = s
        .strip_prefix('(')
        .and_then(|v| v.strip_suffix(')'))
        .unwrap_or(s);
    let mut parts = inner.split(',').map(|p| p.trim().parse::<f32>().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

impl Curve<[f32; 3]> {
    /// Evaluates the 3D vector curve at normalised time `t` in `0.0..=1.0`.
    pub fn sample(&self, t: f32) -> [f32; 3] {
        sample_curve(&self.keys, t, |a, b, u| {
            [
                a[0] + (b[0] - a[0]) * u,
                a[1] + (b[1] - a[1]) * u,
                a[2] + (b[2] - a[2]) * u,
            ]
        })
        .unwrap_or([1.0, 1.0, 1.0])
    }

    /// Evaluates the 3D vector curve at `elapsed` seconds.
    pub fn sample_at(&self, elapsed: f32, fallback_duration: f32) -> [f32; 3] {
        self.sample(self.normalized_time(elapsed, fallback_duration))
    }
}

/// Parses trailing HeroEngine curve loop mode (`O`/`L`/`P`) and optional
/// `;seconds` cycle duration after the final `]`.
fn parse_curve_tail(raw: &str) -> (CurveLoopMode, Option<f32>) {
    let Some(last_bracket) = raw.rfind(']') else {
        return (CurveLoopMode::Once, None);
    };
    let tail = raw[last_bracket + 1..].trim();
    if tail.is_empty() {
        return (CurveLoopMode::Once, None);
    }
    let (mode_str, dur_str) = match tail.split_once(';') {
        Some((m, d)) => (m.trim(), Some(d.trim())),
        None => (tail, None),
    };
    let loop_mode = match mode_str.chars().next() {
        Some('L' | 'l') => CurveLoopMode::Loop,
        Some('P' | 'p') => CurveLoopMode::PingPong,
        _ => CurveLoopMode::Once,
    };
    let cycle_duration = dur_str.and_then(|d| d.parse::<f32>().ok()).filter(|&d| d > 0.0);
    (loop_mode, cycle_duration)
}

/// Parses a HeroEngine 3D vector curve (`[t:(x,y,z):interp]...`) or plain vector.
pub fn parse_vec3_curve(raw: &str) -> Option<Curve<[f32; 3]>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains('[') {
        let (loop_mode, cycle_duration) = parse_curve_tail(s);
        let mut keys = Vec::new();
        for tok in split_curve_tokens(s) {
            let mut parts = tok.splitn(3, ':');
            let t = parts.next()?.trim().parse::<f32>().ok()?;
            let val = parse_vec3(parts.next()?)?;
            let interp = parts.next().map(parse_interp).unwrap_or_default();
            keys.push(Keyframe {
                t,
                value: val,
                interp,
            });
        }
        if !keys.is_empty() {
            return Some(Curve {
                keys,
                loop_mode,
                cycle_duration,
            });
        }
    }
    let v = parse_vec3(s)?;
    Some(Curve::constant(v))
}

/// Parses a `#r,g,b,a` or `r,g,b,a` colour string.
pub fn parse_color(raw: &str) -> Option<[f32; 4]> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    let mut parts = s.split(',').map(|p| p.trim().parse::<f32>().ok());
    let r = parts.next()??;
    let g = parts.next()??;
    let b = parts.next()??;
    let a = match parts.next() {
        Some(v) => v?,
        None => 1.0,
    };
    Some([r, g, b, a])
}

/// Parses a HeroEngine `H:MM:SS.mmm` duration or plain seconds string.
pub fn parse_duration(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let mut parts = s.split(':');
    let first = parts.next()?;
    let Some(second) = parts.next() else {
        return first.parse::<f32>().ok();
    };
    let hours = first.parse::<f32>().ok()?;
    let mins = second.parse::<f32>().ok()?;
    let secs = parts.next().unwrap_or("0").parse::<f32>().ok()?;
    Some(hours * 3600.0 + mins * 60.0 + secs)
}

/// Parses a `<min,max,mid,bias>` range or plain scalar float.
pub fn parse_range(raw: &str) -> Option<Range> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(inner) = s.strip_prefix('<').and_then(|v| v.strip_suffix('>')) {
        let mut parts = inner.split(',').map(|p| p.trim().parse::<f32>().ok());
        let min = parts.next()??;
        let max = parts.next()??;
        let mid = match parts.next() {
            Some(v) => v?,
            None => (min + max) * 0.5,
        };
        let bias = match parts.next() {
            Some(v) => v?,
            None => 0.0,
        };
        return Some(Range {
            min,
            max,
            mid,
            bias,
        });
    }
    s.parse::<f32>().ok().map(Range::fixed)
}

fn parse_interp(code: &str) -> Interp {
    match code.trim().chars().next() {
        Some('S' | 's') => Interp::Smooth,
        Some('I' | 'i') => Interp::EaseIn,
        Some('O' | 'o') => Interp::EaseOut,
        Some('H' | 'h') => Interp::Hold,
        _ => Interp::Linear,
    }
}

fn split_curve_tokens(raw: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    for (i, ch) in raw.char_indices() {
        match ch {
            '[' => {
                if depth == 0 {
                    start = Some(i + 1);
                }
                depth += 1;
            }
            ']' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0
                        && let Some(s) = start.take()
                    {
                        out.push(&raw[s..i]);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Parses a HeroEngine scalar curve (`[t:val:interp]...`), range, or scalar.
pub fn parse_scalar_curve(raw: &str) -> Option<Curve<f32>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains('[') {
        let (loop_mode, cycle_duration) = parse_curve_tail(s);
        let mut keys = Vec::new();
        for tok in split_curve_tokens(s) {
            let mut parts = tok.splitn(3, ':');
            let t = parts.next()?.trim().parse::<f32>().ok()?;
            let val = parts.next()?.trim().parse::<f32>().ok()?;
            let interp = parts.next().map(parse_interp).unwrap_or_default();
            keys.push(Keyframe {
                t,
                value: val,
                interp,
            });
        }
        if !keys.is_empty() {
            return Some(Curve {
                keys,
                loop_mode,
                cycle_duration,
            });
        }
    }
    let r = parse_range(s)?;
    Some(Curve::constant(r.midpoint()))
}

/// Parses a HeroEngine RGBA colour curve (`[t:#r,g,b,a:interp]...`), nested
/// timeline (`2[0:[0:#...]]`), or flat `#r,g,b,a` colour.
pub fn parse_color_curve(raw: &str) -> Option<Curve<[f32; 4]>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (loop_mode, cycle_duration) = parse_curve_tail(s);
    // Nested particle timelines look like `2[0:[0:#...:O][1:#...:O]O:O]...`.
    let flat = if let Some(idx) = s.find("[[") {
        let inner = &s[idx + 1..];
        inner
    } else if let Some(first_bracket) = s.find('[')
        && s[first_bracket + 1..].contains('[')
    {
        let after = &s[first_bracket + 1..];
        let inner_start = after.find('[')?;
        &after[inner_start..]
    } else {
        s
    };

    if flat.contains('[') {
        let mut keys = Vec::new();
        for tok in split_curve_tokens(flat) {
            if tok.contains('[') {
                continue;
            }
            let mut parts = tok.splitn(3, ':');
            let t = parts.next()?.trim().parse::<f32>().ok()?;
            let val = parse_color(parts.next()?)?;
            let interp = parts.next().map(parse_interp).unwrap_or_default();
            keys.push(Keyframe {
                t,
                value: val,
                interp,
            });
        }
        if !keys.is_empty() {
            return Some(Curve {
                keys,
                loop_mode,
                cycle_duration,
            });
        }
    }
    let c = parse_color(s)?;
    Some(Curve::constant(c))
}

/// Normalises a `.prt` or texture path from HeroEngine specs (`\` -> `/`,
/// stripping leading `/`, `resources/`, or `art/` variants as needed).
pub fn normalize_fx_path(raw: &str, default_dir: &str) -> Option<String> {
    let trimmed = raw.trim().replace('\\', "/");
    let clean = trimmed.trim_start_matches('/').to_ascii_lowercase();
    if clean.is_empty() {
        return None;
    }
    if clean.starts_with("resources/") {
        Some(format!("/{clean}"))
    } else if clean.starts_with("art/") || clean.starts_with("engine/") {
        Some(format!("/resources/{clean}"))
    } else {
        Some(format!(
            "{}/{}",
            default_dir.trim_end_matches('/').to_ascii_lowercase(),
            clean
        ))
    }
}

/// An emitter entry in `_fxEmitterList` inside an `_FxSpec` XML file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxEmitter {
    pub name: String,
    pub owner_name: String,
    pub resource: String,
    pub attach_to: String,
    pub attach_bone: String,
    pub target_name: String,
    pub target_bone_name: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub speed: f32,
    pub offset: [f32; 3],
    pub attach_position: [f32; 3],
    pub start_loc_offset: [f32; 3],
    pub rotation: [f32; 3],
    pub attach_rotation: [f32; 3],
    pub scale: [f32; 3],
    pub start_loc: String,
    pub start_loc_bone: String,
    pub facing: bool,
    pub attach_relative: bool,
    pub tint_color: Option<[f32; 4]>,
    pub use_hue: Option<bool>,
    pub hide_on_stop: bool,
    pub lifespan_modifier: f32,
    pub trail_decay_modifier: f32,
    pub draw_order: i32,
    pub collidable: bool,
    pub tolerance: f32,
    pub offset_scale_influence: f32,
    pub particle_scale_influence: f32,
    pub uniform_particle_scale: bool,
    pub uniform_offset_scale: bool,
    pub use_body_type_scale: bool,
    pub use_group_scale: bool,
    pub slow_z_sort: bool,
    pub is_sortable: bool,
}

/// A point-light entry in `_fxLightList` inside an `_FxSpec` XML file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxLight {
    pub name: String,
    pub owner_name: String,
    pub attach_to: String,
    pub attach_bone: String,
    pub start_loc: String,
    pub start_loc_bone: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub intensity: Option<Curve<f32>>,
    pub range: f32,
    pub color: Option<Curve<[f32; 4]>>,
    pub light_type: String,
    pub inner_angle: f32,
    pub outer_angle: f32,
    pub fade_in: Option<Curve<f32>>,
    pub fade_out: Option<Curve<f32>>,
    pub how_to_start: String,
    pub how_to_stop: String,
    pub do_caster: bool,
    pub do_target: bool,
    pub do_characters: bool,
    pub do_specular: bool,
    pub do_bump: bool,
    pub do_granny: bool,
    pub do_heightmaps: bool,
    pub do_water: bool,
    pub do_speed_tree: bool,
    pub reflect: bool,
    pub falloff_map: String,
    pub illum_map: String,
    pub ramp_map: String,
}

/// A lightning/arc entry in `_fxLightningList` inside an `_FxSpec` XML file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxLightning {
    pub name: String,
    pub owner_name: String,
    pub attach_to: String,
    pub attach_bone: String,
    pub target_name: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub texture: String,
    pub min_width: f32,
    pub max_width: f32,
    pub color: Option<Curve<[f32; 4]>>,
    pub color_ramp_start: Option<Curve<f32>>,
    pub color_range: Option<Curve<f32>>,
    pub dynamic_color: Option<Curve<[f32; 4]>>,
    pub reset_dynamic_color_on_regen: bool,
    pub hue_ramp: Option<Curve<[f32; 4]>>,
    pub use_texture_hueing: bool,
    pub use_alpha_blend: bool,
    pub width_shape: Option<Curve<f32>>,
    pub bloom_mode: String,
    pub tile_texture: bool,
    pub texture_tile_dist: f32,
    pub envelope_min_radius: f32,
    pub envelope_max_radius: f32,
    pub envelope_shape: Option<Curve<f32>>,
    pub envelope_length: f32,
    pub tessellation_dist: f32,
    pub cpoint_spacing: f32,
    pub cpoint_recreate_time: Option<Range>,
    pub cpoint_rise_per_sec: f32,
    pub cpoint_rotate_deg_per_sec: Option<Range>,
    pub cpoint_travel_dist_per_sec: f32,
    pub cpoint_simulation_influence: Option<Curve<f32>>,
    pub cpoint_tension: f32,
    pub random_width_percent: Option<Range>,
    pub random_initial_uv: bool,
    pub animate_texture: bool,
    pub texture_anim_timer: Option<Range>,
    pub envelope_width_amt: f32,
    pub envelope_height_amt: f32,
    pub envelope_depth_amt: f32,
    pub eval_uv_scroll_per_frame: bool,
    pub eval_random_width_per_frame: bool,
    pub eval_cpoint_rotate_per_frame: bool,
    pub light_name: String,
    pub additional_light_size: [f32; 3],
    pub uv_scroll_rate: Option<Range>,
}

/// A 3D `.gr2` model entry in `_fxModelList` inside an `_FxSpec` XML file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxModel {
    pub name: String,
    pub owner_name: String,
    pub resource: String,
    pub attach_to: String,
    pub attach_bone: String,
    pub start_loc: String,
    pub start_loc_bone: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub fade_in_curve: String,
    pub fade_out_curve: String,
    pub how_to_start: String,
    pub how_to_stop: String,
    pub offset: [f32; 3],
    pub attach_position: [f32; 3],
    pub start_loc_offset: [f32; 3],
    pub rotation: [f32; 3],
    pub attach_rotation: [f32; 3],
    pub scale: [f32; 3],
    pub facing: bool,
    pub color: Option<Curve<[f32; 4]>>,
    pub ambient_color: Option<[f32; 4]>,
    pub offset_scale_influence: f32,
    pub uniform_offset_scale: bool,
    pub use_body_type_scale: bool,
    pub use_group_scale: bool,
    pub ignore_external_projectors: bool,
    pub cast_shadows: bool,
}

/// Second decal layer (`_layer1`) on a projector in `_fxProjectorList`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxProjectorLayer {
    pub texture: String,
    pub animated_position: Option<Curve<[f32; 3]>>,
    pub animated_scale: Option<Curve<[f32; 3]>>,
    pub animated_rotation: Option<Curve<f32>>,
    pub animated_full_rotation_deg: Option<Curve<[f32; 3]>>,
    pub color: Option<Curve<[f32; 4]>>,
    pub color_intensity: Option<Curve<f32>>,
    pub hue_ramp: Option<Curve<[f32; 4]>>,
    pub use_hueing: bool,
    pub use_external_hue: bool,
    pub fresnel_edge: Option<Curve<f32>>,
    pub fresnel_facing: Option<Curve<f32>>,
    pub falloff_angle_start: f32,
    pub falloff_angle_stop: f32,
    pub additive: bool,
    pub u_scroll_rate: f32,
    pub v_scroll_rate: f32,
    pub u_tile_rate: f32,
    pub v_tile_rate: f32,
}

/// A projected decal entry in `_fxProjectorList` inside an `_FxSpec` XML file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxProjector {
    pub name: String,
    pub owner_name: String,
    pub texture: String,
    pub attach_to: String,
    pub attach_bone: String,
    pub start_loc: String,
    pub start_loc_bone: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub offset: [f32; 3],
    pub attach_position: [f32; 3],
    pub rotation: [f32; 3],
    pub attach_rotation: [f32; 3],
    pub scale: [f32; 3],
    pub animated_position: Option<Curve<[f32; 3]>>,
    pub animated_scale: Option<Curve<[f32; 3]>>,
    pub animated_rotation: Option<Curve<f32>>,
    pub animated_full_rotation_deg: Option<Curve<[f32; 3]>>,
    pub fade_in: Option<Curve<f32>>,
    pub fade_out: Option<Curve<f32>>,
    pub color: Option<Curve<[f32; 4]>>,
    pub color_intensity: Option<Curve<f32>>,
    pub hue_ramp: Option<Curve<[f32; 4]>>,
    pub use_hueing: bool,
    pub use_external_hue: bool,
    pub fresnel_edge: Option<Curve<f32>>,
    pub fresnel_facing: Option<Curve<f32>>,
    pub falloff_angle_start: f32,
    pub falloff_angle_stop: f32,
    pub additive: bool,
    pub projection_shape: String,
    pub u_scroll_rate: f32,
    pub v_scroll_rate: f32,
    pub u_tile_rate: f32,
    pub v_tile_rate: f32,
    pub project_on_objects: bool,
    pub project_on_heightmaps: bool,
    pub project_on_models_in_fx_only: bool,
    pub project_on_characters: bool,
    pub project_on_caster: bool,
    pub project_on_target: bool,
    pub project_on_speed_tree: bool,
    pub project_on_water: bool,
    pub project_two_sided: bool,
    pub layer1: Option<FxProjectorLayer>,
}

/// An animation transformer in `_fxTransformerList`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxTransformer {
    pub name: String,
    pub owner_name: String,
    pub asset_name: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub start_delay: f32,
    pub duration: f32,
    pub repeat_count: u32,
    pub reverse: bool,
    pub curve_type: String,
    pub use_one_curve_type: bool,
    pub curve_pos: [String; 3],
    pub curve_rot: [String; 3],
    pub curve_scale: [String; 3],
    pub use_one_reverse_curve: bool,
    pub reverse_curve_type: String,
    pub apply_reverse_curve_all: bool,
    pub reverse_curve_pos: [String; 3],
    pub reverse_curve_rot: [String; 3],
    pub reverse_curve_scale: [String; 3],
    pub ignore_position: bool,
    pub use_offset_position: bool,
    pub start_position: [f32; 3],
    pub target_position: [f32; 3],
    pub offset_position: [f32; 3],
    pub ignore_rotation: bool,
    pub use_offset_rotation: bool,
    pub start_rotation: [f32; 3],
    pub target_rotation: [f32; 3],
    pub offset_rotation: [f32; 3],
    pub ignore_scale: bool,
    pub use_offset_scale: bool,
    pub start_scale: [f32; 3],
    pub target_scale: [f32; 3],
    pub offset_scale: [f32; 3],
}

/// A parabolic arc transformer in `_fxTransformArcList`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxTransformArc {
    pub name: String,
    pub owner_name: String,
    pub asset_name: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub start_delay: f32,
    pub duration: f32,
    pub start_loc: String,
    pub start_loc_bone: String,
    pub target_loc: String,
    pub target_loc_bone: String,
    pub offset: [f32; 3],
    pub target_offset: [f32; 3],
    pub arc_size: f32,
    pub rotate_with_arc: bool,
}

/// A dynamic re-parenting action in `_fxAttacherList`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxAttacher {
    pub name: String,
    pub owner_name: String,
    pub attach_this: String,
    pub attach_to: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub start_delay: f32,
    pub attach_position: [f32; 3],
    pub attach_rotation: [f32; 3],
    pub attach_relative: bool,
    pub attach_delay: f32,
}

/// A model alpha-fader action in `_fxModelFaderList`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxModelFader {
    pub name: String,
    pub owner_name: String,
    pub asset_name: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub start_delay: f32,
    pub duration: f32,
    pub start: f32,
    pub target: f32,
    pub repeat_count: u32,
    pub reverse: bool,
    pub curve_type: String,
    pub reverse_curve_type: String,
}

/// A lifecycle group in `_fxList` inside an `_FxSpec` XML file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxGroup {
    pub name: String,
    pub owner_name: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub time_out: f32,
    pub start_if: String,
    pub start_anim_note: String,
    pub start_if_note_interrupted: bool,
    pub stop_anim_note: String,
    pub stop_if_note_interrupted: bool,
    pub collide_event: String,
    pub expire_event: String,
    pub use_expired_position: bool,
    pub position: [f32; 3],
    pub start_offset: [f32; 3],
    pub ambient_type: String,
}

/// A sound entry in `_fx3DSoundList` or `_fxSoundList` inside an `_FxSpec`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxSound {
    pub name: String,
    pub owner_name: String,
    pub resource: String,
    pub audio_start_event: String,
    pub audio_stop_event: String,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub volume: f32,
    pub is_3d: bool,
    pub sound_size: String,
    pub listener: String,
    pub fade_in_length: f32,
    pub fade_out_length: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub cutoff_distance: f32,
    pub fade_sound_in: bool,
    pub fade_sound_out: bool,
    pub volume_outside_cones: f32,
}

/// A homing/lazy follower entry in `_fxFollowerList` inside an `_FxSpec`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxFollower {
    pub name: String,
    pub owner_name: String,
    pub asset_name: String,
    pub attach_to: String,
    pub attach_bone: String,
    pub start_loc: String,
    pub start_loc_bone: String,
    pub target_name: String,
    pub target_bone_name: String,
    pub speed: f32,
    pub move_speed: [f32; 3],
    pub move_mode: [String; 3],
    pub limit_drift: [bool; 3],
    pub max_drift_distance: [f32; 3],
    pub drift_min: [f32; 3],
    pub drift_max: [f32; 3],
    pub rotation_mode: [String; 3],
    pub use_velocity_curve: [bool; 3],
    pub velocity_curve: [String; 3],
    pub velocity_curve_radius: f32,
    pub rotation_speed: f32,
    pub when_to_start: String,
    pub start_fx_name: String,
    pub when_to_stop: String,
    pub stop_fx_name: String,
    pub start_delay: f32,
    pub stop_delay: f32,
    pub start_tick: u32,
    pub stop_tick: u32,
    pub offset: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub facing: bool,
}

/// A parsed HeroEngine `_FxSpec` XML file (`/resources/art/fx/fxspec/*.fxspec`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FxSpecXml {
    pub display_name: String,
    pub master_name: String,
    pub master_timeout: f32,
    pub master_timer_type: String,
    pub master_fire_rate: f32,
    pub master_control_script: String,
    pub master_multi_target_chained: bool,
    pub master_clone_start_delay: f32,
    pub master_clone_start_method: String,
    pub emitters: Vec<FxEmitter>,
    pub lights: Vec<FxLight>,
    pub lightning: Vec<FxLightning>,
    pub models: Vec<FxModel>,
    pub projectors: Vec<FxProjector>,
    pub transformers: Vec<FxTransformer>,
    pub arcs: Vec<FxTransformArc>,
    pub attachers: Vec<FxAttacher>,
    pub model_faders: Vec<FxModelFader>,
    pub followers: Vec<FxFollower>,
    pub groups: Vec<FxGroup>,
    pub sounds: Vec<FxSound>,
    pub animation_cmds: Vec<FxGroup>,
    pub asset_list: Vec<String>,
    pub attach_names: Vec<String>,
    pub flares: Vec<FxGroup>,
    pub mirrors: Vec<FxGroup>,
    pub zaps: Vec<FxGroup>,
}

fn field_map(el: &crate::mat::Element) -> BTreeMap<&str, &str> {
    let mut map = BTreeMap::new();
    for child in &el.children {
        if child.name.eq_ignore_ascii_case("f")
            && let Some(name) = child.attribute("name")
        {
            map.insert(name, child.text.trim());
        }
    }
    map
}

fn str_field(map: &BTreeMap<&str, &str>, key: &str) -> String {
    map.get(key).copied().unwrap_or("").to_string()
}

/// Reads a HeroEngine `_FxSpec` XML file from UTF-8 or UTF-16LE bytes.
pub fn read_fxspec_xml(bytes: &[u8]) -> Result<FxSpecXml, String> {
    let text = decode_utf16_or_utf8(bytes)?;
    let root = crate::mat::read_xml(&text).map_err(|e| e.0)?;
    let node = root
        .child("marshalData")
        .and_then(|m| m.child("node"))
        .ok_or_else(|| "missing marshalData/node in _FxSpec".to_string())?;

    let mut out = FxSpecXml::default();
    for field in &node.children {
        if !field.name.eq_ignore_ascii_case("f") {
            continue;
        }
        let Some(fname) = field.attribute("name") else {
            continue;
        };
        match fname {
            "displayName" => out.display_name = field.text.trim().to_string(),
            "_fxEmitterList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.emitters.push(FxEmitter {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        resource: str_field(&m, "_fxResourceName"),
                        attach_to: str_field(&m, "_fxAttachTo"),
                        attach_bone: str_field(&m, "_fxAttachBone"),
                        target_name: str_field(&m, "_fxTargetName"),
                        target_bone_name: str_field(&m, "_fxTargetBoneName"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        speed: m.get("_fxSpeed").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        offset: m.get("_fxOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_position: m.get("_fxAttachPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        start_loc_offset: m.get("_fxStartLocOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        rotation: m.get("_fxRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_rotation: m.get("_fxAttachRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        scale: m.get("_fxScale").and_then(|s| parse_vec3(s)).unwrap_or([1.0; 3]),
                        start_loc: str_field(&m, "_fxStartLoc"),
                        start_loc_bone: str_field(&m, "_fxStartLocBone"),
                        facing: m.get("_fxFacing").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        attach_relative: m.get("_fxAttachRelative").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        tint_color: m.get("_fxTintColor").and_then(|s| parse_color(s)),
                        use_hue: m.get("_fxUseHue").and_then(|s| {
                            if s.eq_ignore_ascii_case("true") {
                                Some(true)
                            } else if s.eq_ignore_ascii_case("false") {
                                Some(false)
                            } else {
                                None
                            }
                        }),
                        hide_on_stop: m.get("_fxHowToStop").is_some_and(|s| s.eq_ignore_ascii_case("HIDE")),
                        lifespan_modifier: m
                            .get("_fxParticleLifeSpanModifier")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|&v| v > 0.0)
                            .unwrap_or(1.0),
                        trail_decay_modifier: m
                            .get("_fxTrailDecayModifier")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|&v| v > 0.0)
                            .unwrap_or(1.0),
                        draw_order: m.get("_fxDrawOrder").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0),
                        collidable: m
                            .get("_fxCollidable")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        tolerance: m
                            .get("_fxTolerance")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(0.0),
                        offset_scale_influence: m
                            .get("_fxOffsetScaleInfluence")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(1.0),
                        particle_scale_influence: m
                            .get("_fxParticleScaleInfluence")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(1.0),
                        uniform_particle_scale: m
                            .get("_fxUniformParticleScale")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        uniform_offset_scale: m
                            .get("_fxUniformOffsetScale")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_body_type_scale: m
                            .get("_fxUseBodyTypeScale")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_group_scale: m
                            .get("_fxUseGroupScale")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        slow_z_sort: m
                            .get("_fxSlowZSort")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        is_sortable: m
                            .get("_fxIsSortable")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                    });
                }
            }
            "_fxLightList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.lights.push(FxLight {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        attach_to: str_field(&m, "_fxAttachTo"),
                        attach_bone: str_field(&m, "_fxAttachBone"),
                        start_loc: str_field(&m, "_fxStartLoc"),
                        start_loc_bone: str_field(&m, "_fxStartLocBone"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        intensity: m.get("_fxIntensity").and_then(|s| parse_scalar_curve(s)),
                        range: m.get("_fxRange").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                        color: m.get("_fxColor").and_then(|s| parse_color_curve(s)),
                        light_type: str_field(&m, "_fxLightType"),
                        inner_angle: m.get("_fxInnerAngle").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        outer_angle: m.get("_fxOuterAngle").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        fade_in: m.get("_fxFadeIn").and_then(|s| parse_scalar_curve(s)),
                        fade_out: m.get("_fxFadeOut").and_then(|s| parse_scalar_curve(s)),
                        how_to_start: str_field(&m, "_fxHowToStart"),
                        how_to_stop: str_field(&m, "_fxHowToStop"),
                        do_caster: m.get("_fxDoCaster").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_target: m.get("_fxDoTarget").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_characters: m.get("_fxDoCharacters").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_specular: m.get("_fxDoSpecular").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_bump: m.get("_fxDoBump").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_granny: m.get("_fxDoGranny").is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        do_heightmaps: m.get("_fxDoHeightmaps").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_water: m.get("_fxDoWater").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        do_speed_tree: m.get("_fxDoSpeedTree").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        reflect: m.get("_fxReflect").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        falloff_map: str_field(&m, "_fxFalloff"),
                        illum_map: str_field(&m, "_fxIllumMap"),
                        ramp_map: str_field(&m, "_fxRampMap"),
                    });
                }
            }
            "_fxLightningList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.lightning.push(FxLightning {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        attach_to: str_field(&m, "_fxAttachTo"),
                        attach_bone: str_field(&m, "_fxAttachBone"),
                        target_name: str_field(&m, "_fxTargetName"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        texture: str_field(&m, "_fxTextureName"),
                        min_width: m.get("_fxLightningMinWidth").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.1),
                        max_width: m.get("_fxLightningMaxWidth").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.2),
                        color: m.get("_fxLightningLengthColor").and_then(|s| parse_color_curve(s)),
                        color_ramp_start: m
                            .get("_fxLightningLengthColorRampStart")
                            .and_then(|s| parse_scalar_curve(s)),
                        color_range: m
                            .get("_fxLightningLengthColorRange")
                            .and_then(|s| parse_scalar_curve(s)),
                        dynamic_color: m.get("_fxLightningDynamicColor").and_then(|s| parse_color_curve(s)),
                        reset_dynamic_color_on_regen: m
                            .get("_fxResetDynamicColorAtCPointRegenerate")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        hue_ramp: m.get("_fxTextureHueRamp").and_then(|s| parse_color_curve(s)),
                        use_texture_hueing: m
                            .get("_fxUseTextureHueing")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        use_alpha_blend: m
                            .get("_fxUseAlphaBlend")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        width_shape: m.get("_fxLightningShape").and_then(|s| parse_scalar_curve(s)),
                        bloom_mode: str_field(&m, "_fxBloomMode"),
                        tile_texture: m
                            .get("_fxTileTexture")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        texture_tile_dist: m
                            .get("_fxTextureTileDist")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|&v| v > 0.0)
                            .unwrap_or(1.0),
                        envelope_min_radius: m
                            .get("_fxEnvelopeMinRadius")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(0.0),
                        envelope_max_radius: m
                            .get("_fxEnvelopeMaxRadius")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(0.25),
                        envelope_shape: m
                            .get("_fxEnvelopeShape")
                            .and_then(|s| parse_scalar_curve(s)),
                        envelope_length: m
                            .get("_fxEnvelopeLength")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(1.0),
                        tessellation_dist: m
                            .get("_fxTessellationDist")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|&v| v > 0.0)
                            .unwrap_or(0.1),
                        cpoint_spacing: m
                            .get("_fxCPointSpacing")
                            .and_then(|s| s.parse::<f32>().ok())
                            .filter(|&v| v > 0.0)
                            .unwrap_or(0.5),
                        cpoint_recreate_time: m
                            .get("_fxCPointRecreateTime")
                            .and_then(|s| parse_range(s)),
                        cpoint_rise_per_sec: m
                            .get("_fxCPointRisePerSec")
                            .and_then(|s| parse_range(s))
                            .map(|r| r.midpoint())
                            .unwrap_or(0.0),
                        cpoint_rotate_deg_per_sec: m
                            .get("_fxCPointRotateDegPerSec")
                            .and_then(|s| parse_range(s)),
                        cpoint_travel_dist_per_sec: m
                            .get("_fxCPointTravelDistPerSec")
                            .and_then(|s| parse_range(s))
                            .map(|r| r.midpoint())
                            .unwrap_or(0.0),
                        cpoint_simulation_influence: m
                            .get("_fxCPointSimulationInfluence")
                            .and_then(|s| parse_scalar_curve(s)),
                        cpoint_tension: m
                            .get("_fxCPointTension")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(1.0),
                        random_width_percent: m
                            .get("_fxLightningRandomWidthPercent")
                            .and_then(|s| parse_range(s)),
                        random_initial_uv: m
                            .get("_fxRandomInitialUV")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        animate_texture: m
                            .get("_fxAnimateTexture")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        texture_anim_timer: m
                            .get("_fxTextureAnimationTimer")
                            .and_then(|s| parse_range(s)),
                        envelope_width_amt: m
                            .get("_fxEnvelopeWidthAmt")
                            .and_then(|s| parse_scalar_curve(s))
                            .map(|c| c.sample(0.5))
                            .unwrap_or(1.0),
                        envelope_height_amt: m
                            .get("_fxEnvelopeHeightAmt")
                            .and_then(|s| parse_scalar_curve(s))
                            .map(|c| c.sample(0.5))
                            .unwrap_or(1.0),
                        envelope_depth_amt: m
                            .get("_fxEnvelopeDepthAmt")
                            .and_then(|s| parse_scalar_curve(s))
                            .map(|c| c.sample(0.5))
                            .unwrap_or(1.0),
                        eval_uv_scroll_per_frame: m
                            .get("_fxEvalUVScrollRatePerFrame")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        eval_random_width_per_frame: m
                            .get("_fxEvalLightningRandomWidthPerFrame")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        eval_cpoint_rotate_per_frame: m
                            .get("_fxEvalCPointRotatePerFrame")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        light_name: str_field(&m, "_fxLightName"),
                        additional_light_size: [
                            m.get("_fxAdditionalLightWidth")
                                .and_then(|s| s.parse::<f32>().ok())
                                .unwrap_or(0.0),
                            m.get("_fxAdditionalLightHeight")
                                .and_then(|s| s.parse::<f32>().ok())
                                .unwrap_or(0.0),
                            m.get("_fxAdditionalLightLength")
                                .and_then(|s| s.parse::<f32>().ok())
                                .unwrap_or(0.0),
                        ],
                        uv_scroll_rate: m.get("_fxUVScrollRate").and_then(|s| parse_range(s)),
                    });
                }
            }
            "_fxModelList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.models.push(FxModel {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        resource: str_field(&m, "_fxResourceName"),
                        attach_to: str_field(&m, "_fxAttachTo"),
                        attach_bone: str_field(&m, "_fxAttachBone"),
                        start_loc: str_field(&m, "_fxStartLoc"),
                        start_loc_bone: str_field(&m, "_fxStartLocBone"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        fade_in: m.get("_fxFadeInTime").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        fade_out: m.get("_fxFadeOutTime").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        fade_in_curve: str_field(&m, "_fxFadeInCurve"),
                        fade_out_curve: str_field(&m, "_fxFadeOutCurve"),
                        how_to_start: str_field(&m, "_fxHowToStartModel"),
                        how_to_stop: str_field(&m, "_fxHowToStopModel"),
                        offset: m.get("_fxOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_position: m.get("_fxAttachPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        start_loc_offset: m.get("_fxStartLocOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        rotation: m.get("_fxRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_rotation: m.get("_fxAttachRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        scale: m.get("_fxScale").and_then(|s| parse_vec3(s)).unwrap_or([1.0; 3]),
                        facing: m.get("_fxFacing").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        color: m.get("_fxDiffuseColor").and_then(|s| parse_color_curve(s)),
                        ambient_color: m.get("_fxAmbientColor").and_then(|s| parse_color(s)),
                        offset_scale_influence: m
                            .get("_fxOffsetScaleInfluence")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(1.0),
                        uniform_offset_scale: m
                            .get("_fxUniformOffsetScale")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_body_type_scale: m
                            .get("_fxUseBodyTypeScale")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_group_scale: m
                            .get("_fxUseGroupScale")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        ignore_external_projectors: m
                            .get("_fxIgnoreExternalProjectors")
                            .is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        cast_shadows: m
                            .get("_fxDirectionalShadowCastingStyle")
                            .or_else(|| m.get("_fxOmniShadowCastingStyle"))
                            .is_some_and(|s| s.to_ascii_uppercase().contains("ALWAYS")),
                    });
                }
            }
            "_fxMasterGroup" => {
                let m = field_map(field);
                out.master_name = str_field(&m, "_fxName");
                out.master_timeout = m
                    .get("_fxTimeOut")
                    .and_then(|s| parse_duration(s))
                    .unwrap_or(0.0);
                out.master_timer_type = str_field(&m, "_fxTimerType");
                out.master_fire_rate = m
                    .get("_fxFireRate")
                    .and_then(|s| parse_duration(s))
                    .unwrap_or(0.0);
                let ctrl = str_field(&m, "_fxControlScript");
                if !ctrl.is_empty() && !ctrl.eq_ignore_ascii_case("testingSkippyOKtodelete") {
                    out.master_control_script = ctrl;
                }
                out.master_multi_target_chained =
                    str_field(&m, "_fxMultiTargetBehavior").eq_ignore_ascii_case("CHAINED");
                out.master_clone_start_delay = m
                    .get("_fxCloneStartDelay")
                    .and_then(|s| parse_duration(s))
                    .unwrap_or(0.0);
                out.master_clone_start_method = str_field(&m, "_fxCloneStartMethod");
            }
            "_fxProjectorList" => {
                for e in &field.children {
                    let m = field_map(e);
                    let texture = m
                        .get("_fxProjectionTexture")
                        .or_else(|| m.get("_fxTextureName"))
                        .or_else(|| m.get("_fxDiffuseTexture"))
                        .copied()
                        .unwrap_or("")
                        .to_string();
                    let use_hueing = m
                        .get("_fxProjectorUseHueing")
                        .is_some_and(|s| s.eq_ignore_ascii_case("true"));
                    out.projectors.push(FxProjector {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        texture,
                        attach_to: str_field(&m, "_fxAttachTo"),
                        attach_bone: str_field(&m, "_fxAttachBone"),
                        start_loc: str_field(&m, "_fxStartLoc"),
                        start_loc_bone: str_field(&m, "_fxStartLocBone"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        offset: m.get("_fxOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_position: m.get("_fxAttachPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        rotation: m.get("_fxRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_rotation: m.get("_fxAttachRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        scale: m.get("_fxScale").and_then(|s| parse_vec3(s)).unwrap_or([1.0; 3]),
                        animated_position: m.get("_fxAnimatedPosition").and_then(|s| parse_vec3_curve(s)),
                        animated_scale: m.get("_fxAnimatedScale").and_then(|s| parse_vec3_curve(s)),
                        animated_rotation: m.get("_fxAnimatedRotation").and_then(|s| parse_scalar_curve(s)),
                        animated_full_rotation_deg: m
                            .get("_fxAnimatedFullRotationDeg")
                            .and_then(|s| parse_vec3_curve(s)),
                        fade_in: m.get("_fxFadeIn").and_then(|s| parse_scalar_curve(s)),
                        fade_out: m.get("_fxFadeOut").and_then(|s| parse_scalar_curve(s)),
                        color: m
                            .get("_fxProjectionColor")
                            .or_else(|| m.get("_fxDiffuseColor"))
                            .and_then(|s| parse_color_curve(s)),
                        color_intensity: m
                            .get("_fxProjectionColorIntensity")
                            .and_then(|s| parse_scalar_curve(s)),
                        hue_ramp: if use_hueing
                            || m.get("_fxUseExternalHue")
                                .is_some_and(|s| s.eq_ignore_ascii_case("true"))
                        {
                            m.get("_fxProjectorHueRamp").and_then(|s| parse_color_curve(s))
                        } else {
                            None
                        },
                        use_hueing,
                        use_external_hue: m
                            .get("_fxUseExternalHue")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        fresnel_edge: m.get("_fxFresnelEdge").and_then(|s| parse_scalar_curve(s)),
                        fresnel_facing: m.get("_fxFresnelFacing").and_then(|s| parse_scalar_curve(s)),
                        falloff_angle_start: m
                            .get("_fxFalloffAngleStart")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(90.0),
                        falloff_angle_stop: m
                            .get("_fxFalloffAngleStop")
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(90.0),
                        additive: m
                            .get("_fxProjectionType")
                            .is_some_and(|s| s.eq_ignore_ascii_case("ADDITIVE"))
                            || m.get("_fxDestBlend")
                                .is_some_and(|s| s.eq_ignore_ascii_case("D3DBLEND_ONE")),
                        projection_shape: str_field(&m, "_fxProjectionShape"),
                        u_scroll_rate: m.get("_fxUScrollRate").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        v_scroll_rate: m.get("_fxVScrollRate").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        u_tile_rate: m.get("_fxUTileRate").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                        v_tile_rate: m.get("_fxVTileRate").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                        project_on_objects: m
                            .get("_fxProjectOnObjects")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_heightmaps: m
                            .get("_fxProjectOnHeightmaps")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_models_in_fx_only: m
                            .get("_fxProjectOnModelsInFxOnly")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_characters: m
                            .get("_fxProjectOnCharacters")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_caster: m
                            .get("_fxProjectOnCaster")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_target: m
                            .get("_fxProjectOnTarget")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_speed_tree: m
                            .get("_fxProjectOnSpeedTree")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_on_water: m
                            .get("_fxProjectOnWater")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        project_two_sided: m
                            .get("_fxProjectTwoSided")
                            .is_none_or(|s| !s.eq_ignore_ascii_case("false")),
                        layer1: m
                            .get("_fxProjectionTexture_layer1")
                            .map(|s| s.trim())
                            .filter(|s| !s.is_empty())
                            .map(|tex1| {
                                let use_hue1 = m
                                    .get("_fxProjectorUseHueing_layer1")
                                    .is_some_and(|s| s.eq_ignore_ascii_case("true"));
                                let additive1 = m
                                    .get("_fxBlendMode_layer1")
                                    .is_some_and(|s| {
                                        s.eq_ignore_ascii_case("ADD")
                                            || s.eq_ignore_ascii_case("ADDITIVE")
                                    });
                                FxProjectorLayer {
                                    texture: tex1.to_string(),
                                    animated_position: m
                                        .get("_fxAnimatedPosition_layer1")
                                        .and_then(|s| parse_vec3_curve(s)),
                                    animated_scale: m
                                        .get("_fxAnimatedScale_layer1")
                                        .and_then(|s| parse_vec3_curve(s)),
                                    animated_rotation: m
                                        .get("_fxAnimatedRotation_layer1")
                                        .and_then(|s| parse_scalar_curve(s)),
                                    animated_full_rotation_deg: m
                                        .get("_fxAnimatedFullRotationDeg_layer1")
                                        .and_then(|s| parse_vec3_curve(s)),
                                    color: m
                                        .get("_fxProjectionColor_layer1")
                                        .and_then(|s| parse_color_curve(s)),
                                    color_intensity: m
                                        .get("_fxProjectionColorIntensity_layer1")
                                        .and_then(|s| parse_scalar_curve(s)),
                                    hue_ramp: if use_hue1
                                        || m.get("_fxUseExternalHue_layer1")
                                            .is_some_and(|s| s.eq_ignore_ascii_case("true"))
                                    {
                                        m.get("_fxProjectorHueRamp_layer1")
                                            .and_then(|s| parse_color_curve(s))
                                    } else {
                                        None
                                    },
                                    use_hueing: use_hue1,
                                    use_external_hue: m
                                        .get("_fxUseExternalHue_layer1")
                                        .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                                    fresnel_edge: m
                                        .get("_fxFresnelEdge_layer1")
                                        .and_then(|s| parse_scalar_curve(s)),
                                    fresnel_facing: m
                                        .get("_fxFresnelFacing_layer1")
                                        .and_then(|s| parse_scalar_curve(s)),
                                    falloff_angle_start: m
                                        .get("_fxFalloffAngleStart_layer1")
                                        .and_then(|s| s.parse::<f32>().ok())
                                        .unwrap_or(20.0),
                                    falloff_angle_stop: m
                                        .get("_fxFalloffAngleStop_layer1")
                                        .and_then(|s| s.parse::<f32>().ok())
                                        .unwrap_or(60.0),
                                    additive: additive1,
                                    u_scroll_rate: m
                                        .get("_fxUScrollRate_layer1")
                                        .and_then(|s| s.parse::<f32>().ok())
                                        .unwrap_or(0.0),
                                    v_scroll_rate: m
                                        .get("_fxVScrollRate_layer1")
                                        .and_then(|s| s.parse::<f32>().ok())
                                        .unwrap_or(0.0),
                                    u_tile_rate: m
                                        .get("_fxUTileRate_layer1")
                                        .and_then(|s| s.parse::<f32>().ok())
                                        .unwrap_or(1.0),
                                    v_tile_rate: m
                                        .get("_fxVTileRate_layer1")
                                        .and_then(|s| s.parse::<f32>().ok())
                                        .unwrap_or(1.0),
                                }
                            }),
                    });
                }
            }
            "_fxTransformerList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.transformers.push(FxTransformer {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        asset_name: str_field(&m, "_fxAssetName"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        duration: m.get("_trDuration").and_then(|s| parse_duration(s)).unwrap_or(0.5),
                        repeat_count: m.get("_trRepeatCount").and_then(|s| s.parse::<u32>().ok()).unwrap_or(1),
                        reverse: m.get("_trReverse").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        curve_type: str_field(&m, "_trCurveType"),
                        use_one_curve_type: m
                            .get("_trUseOneCurveType")
                            .is_none_or(|s| !s.eq_ignore_ascii_case("false")),
                        curve_pos: [
                            str_field(&m, "_trCurvePosition_X"),
                            str_field(&m, "_trCurvePosition_Y"),
                            str_field(&m, "_trCurvePosition_Z"),
                        ],
                        curve_rot: [
                            str_field(&m, "_trCurveRotation_X"),
                            str_field(&m, "_trCurveRotation_Y"),
                            str_field(&m, "_trCurveRotation_Z"),
                        ],
                        curve_scale: [
                            str_field(&m, "_trCurveScale_X"),
                            str_field(&m, "_trCurveScale_Y"),
                            str_field(&m, "_trCurveScale_Z"),
                        ],
                        use_one_reverse_curve: m
                            .get("_trUseOneReverseCurve")
                            .is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        reverse_curve_type: str_field(&m, "_trReverseCurveType"),
                        apply_reverse_curve_all: m
                            .get("_trApplyReverseCurveToAllAxes")
                            .is_none_or(|s| !s.eq_ignore_ascii_case("false")),
                        reverse_curve_pos: [
                            str_field(&m, "_trReverseCurvePosition_X"),
                            str_field(&m, "_trReverseCurvePosition_Y"),
                            str_field(&m, "_trReverseCurvePosition_Z"),
                        ],
                        reverse_curve_rot: [
                            str_field(&m, "_trReverseCurveRotation_X"),
                            str_field(&m, "_trReverseCurveRotation_Y"),
                            str_field(&m, "_trReverseCurveRotation_Z"),
                        ],
                        reverse_curve_scale: [
                            str_field(&m, "_trReverseCurveScale_X"),
                            str_field(&m, "_trReverseCurveScale_Y"),
                            str_field(&m, "_trReverseCurveScale_Z"),
                        ],
                        ignore_position: m.get("_trIgnorePosition").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_offset_position: m.get("_trUseOffsetPosition").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        start_position: m.get("_trStartPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        target_position: m.get("_trTargetPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        offset_position: m.get("_trOffsetPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        ignore_rotation: m.get("_trIgnoreRotation").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_offset_rotation: m.get("_trUseOffsetRotation").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        start_rotation: m.get("_trStartRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        target_rotation: m.get("_trTargetRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        offset_rotation: m.get("_trOffsetRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        ignore_scale: m.get("_trIgnoreScale").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        use_offset_scale: m.get("_trUseOffsetScale").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        start_scale: m.get("_trStartScale").and_then(|s| parse_vec3(s)).unwrap_or([1.0; 3]),
                        target_scale: m.get("_trTargetScale").and_then(|s| parse_vec3(s)).unwrap_or([1.0; 3]),
                        offset_scale: m.get("_trOffsetScale").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                    });
                }
            }
            "_fxTransformArcList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.arcs.push(FxTransformArc {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        asset_name: str_field(&m, "_fxAssetName"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        duration: m.get("_fxDuration").and_then(|s| parse_duration(s)).unwrap_or(0.5),
                        start_loc: str_field(&m, "_fxStartLoc"),
                        start_loc_bone: str_field(&m, "_fxStartLocBone"),
                        target_loc: str_field(&m, "_fxTargetLoc"),
                        target_loc_bone: str_field(&m, "_fxTargetLocBone"),
                        offset: m.get("_fxOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        target_offset: m.get("_fxTargetOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        arc_size: m.get("_fxArcSize").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        rotate_with_arc: m.get("_fxRotateWithArc").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                    });
                }
            }
            "_fxAttacherList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.attachers.push(FxAttacher {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        attach_this: str_field(&m, "_fxAttachThis"),
                        attach_to: str_field(&m, "_fxAttachTo"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        attach_position: m.get("_fxAttachPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_rotation: m.get("_fxAttachRotation").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        attach_relative: m.get("_fxAttachRelative").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        attach_delay: m.get("_fxAttachDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                    });
                }
            }
            "_fxFollowerList" => {
                for e in &field.children {
                    let m = field_map(e);
                    let mx = m.get("X_Movement_Speed").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    let my = m.get("Y_Movement_Speed").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    let mz = m.get("Z_Movement_Speed").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    let move_spd = mx.max(my).max(mz);
                    let legacy_spd = m.get("_fxSpeed").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                    out.followers.push(FxFollower {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        asset_name: str_field(&m, "_fxAssetName"),
                        attach_to: str_field(&m, "_fxAttachTo"),
                        attach_bone: str_field(&m, "_fxAttachBone"),
                        start_loc: str_field(&m, "_fxStartLoc"),
                        start_loc_bone: str_field(&m, "_fxStartLocBone"),
                        target_name: m
                            .get("Follow_Target")
                            .or_else(|| m.get("_fxTargetName"))
                            .copied()
                            .unwrap_or("")
                            .to_string(),
                        target_bone_name: m
                            .get("Follow_Target_Bone")
                            .or_else(|| m.get("_fxTargetBoneName"))
                            .copied()
                            .unwrap_or("")
                            .to_string(),
                        speed: if move_spd > 0.0 { move_spd } else { legacy_spd },
                        move_speed: [mx, my, mz],
                        move_mode: [
                            str_field(&m, "X_Movement_Mode"),
                            str_field(&m, "Y_Movement_Mode"),
                            str_field(&m, "Z_Movement_Mode"),
                        ],
                        limit_drift: [
                            m.get("X_Limit_Drift").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                            m.get("Y_Limit_Drift").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                            m.get("Z_Limit_Drift").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        ],
                        max_drift_distance: [
                            m.get("X_Max_Drift_Distance").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                            m.get("Y_Max_Drift_Distance").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                            m.get("Z_Max_Drift_Distance").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        ],
                        drift_min: [
                            m.get("X_Drift_Min").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                            m.get("Y_Drift_Min").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                            m.get("Z_Drift_Min").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        ],
                        drift_max: [
                            m.get("X_Drift_Max").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                            m.get("Y_Drift_Max").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                            m.get("Z_Drift_Max").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        ],
                        rotation_mode: [
                            str_field(&m, "X_Rotation_Mode"),
                            str_field(&m, "Y_Rotation_Mode"),
                            str_field(&m, "Z_Rotation_Mode"),
                        ],
                        use_velocity_curve: [
                            m.get("X_Use_Velocity_Curve").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                            m.get("Y_Use_Velocity_Curve").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                            m.get("Z_Use_Velocity_Curve").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        ],
                        velocity_curve: [
                            str_field(&m, "X_Velocity_Curve"),
                            str_field(&m, "Y_Velocity_Curve"),
                            str_field(&m, "Z_Velocity_Curve"),
                        ],
                        velocity_curve_radius: m
                            .get("Y_Velocity_Curve_Radius")
                            .or_else(|| m.get("X_Velocity_Curve_Radius"))
                            .or_else(|| m.get("Z_Velocity_Curve_Radius"))
                            .and_then(|s| s.parse::<f32>().ok())
                            .unwrap_or(0.0),
                        rotation_speed: m.get("Rotation_Speed").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        offset: m
                            .get("Position_Offset")
                            .or_else(|| m.get("_fxOffset"))
                            .and_then(|s| parse_vec3(s))
                            .unwrap_or([0.0; 3]),
                        rotation: m
                            .get("Rotation_Offset")
                            .or_else(|| m.get("_fxRotation"))
                            .and_then(|s| parse_vec3(s))
                            .unwrap_or([0.0; 3]),
                        scale: m.get("_fxScale").and_then(|s| parse_vec3(s)).unwrap_or([1.0; 3]),
                        facing: m.get("_fxFacing").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                    });
                }
            }
            "_fxModelFaderList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.model_faders.push(FxModelFader {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        asset_name: str_field(&m, "_fxAssetName"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        duration: m.get("_mfDuration").and_then(|s| parse_duration(s)).unwrap_or(0.25),
                        start: m.get("_mfStart").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                        target: m.get("_mfTarget").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        repeat_count: m.get("_mfRepeatCount").and_then(|s| s.parse::<u32>().ok()).unwrap_or(1),
                        reverse: m.get("_mfReverse").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        curve_type: str_field(&m, "_mfCurveType"),
                        reverse_curve_type: str_field(&m, "_mfReverseCurve"),
                    });
                }
            }
            "_fxList" | "_fxAnimationCmdList" | "_fxFlareList" | "_fxMirrorList" | "_fxZapList" => {
                let target_vec = match fname {
                    "_fxAnimationCmdList" => &mut out.animation_cmds,
                    "_fxFlareList" => &mut out.flares,
                    "_fxMirrorList" => &mut out.mirrors,
                    "_fxZapList" => &mut out.zaps,
                    _ => &mut out.groups,
                };
                for e in &field.children {
                    let m = field_map(e);
                    target_vec.push(FxGroup {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_tick: m.get("_fxStartTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        stop_tick: m.get("_fxStopTick").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0),
                        time_out: m.get("_fxTimeOut").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        start_if: str_field(&m, "_fxStartIF"),
                        start_anim_note: str_field(&m, "_fxStartAnimNote"),
                        start_if_note_interrupted: m.get("_fxStartIfNoteInterrupted").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        stop_anim_note: str_field(&m, "_fxStopAnimNote"),
                        stop_if_note_interrupted: m.get("_fxStopIfNoteInterrupted").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        collide_event: str_field(&m, "_fxCollideEvent"),
                        expire_event: str_field(&m, "_fxExpireEvent"),
                        use_expired_position: m.get("_fxUseExpiredPosition").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        position: m.get("_fxPosition").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        start_offset: m.get("_fxStartOffset").and_then(|s| parse_vec3(s)).unwrap_or([0.0; 3]),
                        ambient_type: str_field(&m, "_fxAmbientType"),
                    });
                }
            }
            "_fxAssetList" | "_fxAssetList_DEPRECATED" => {
                for e in &field.children {
                    let s = e.text.trim();
                    if !s.is_empty() {
                        out.asset_list.push(s.to_string());
                    }
                }
            }
            "_fxAttachNameList" => {
                for e in &field.children {
                    let s = e.text.trim();
                    if !s.is_empty() {
                        out.attach_names.push(s.to_string());
                    }
                }
            }
            "_fx3DSoundList" | "_fxSoundList" => {
                for e in &field.children {
                    let m = field_map(e);
                    out.sounds.push(FxSound {
                        name: str_field(&m, "_fxName"),
                        owner_name: str_field(&m, "_fxOwnerName"),
                        resource: str_field(&m, "_fxResourceName"),
                        audio_start_event: str_field(&m, "_fxAudioStartEvent"),
                        audio_stop_event: str_field(&m, "_fxAudioStopEvent"),
                        when_to_start: str_field(&m, "_fxWhenToStart"),
                        start_fx_name: str_field(&m, "_fxStartFxName"),
                        when_to_stop: str_field(&m, "_fxWhenToStop"),
                        stop_fx_name: str_field(&m, "_fxStopFxName"),
                        start_delay: m.get("_fxStartDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        stop_delay: m.get("_fxStopDelay").and_then(|s| parse_duration(s)).unwrap_or(0.0),
                        volume: m.get("_fxVolume").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                        is_3d: m.get("_fxIs3D").is_none_or(|s| s.eq_ignore_ascii_case("true")),
                        sound_size: str_field(&m, "_fxSoundSize"),
                        listener: str_field(&m, "_fxListener"),
                        fade_in_length: m.get("_fxFadeInLength").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        fade_out_length: m.get("_fxFadeOutLength").and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0),
                        min_distance: m.get("_fxMinDistance").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                        max_distance: m.get("_fxMaxDistance").and_then(|s| s.parse::<f32>().ok()).unwrap_or(5.0),
                        cutoff_distance: m.get("_fxCutoffDistance").and_then(|s| s.parse::<f32>().ok()).unwrap_or(6.0),
                        fade_sound_in: m.get("_fxFadeSoundIn").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        fade_sound_out: m.get("_fxFadeSoundOut").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                        volume_outside_cones: m.get("_fxVolumeOutsideCones").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
! Particle Specification
!
Version=2
.EmitterRadius=0.5
.EmitFrequency=12.0
.BloomMode=Additive
.EmitAtDeathSpec=fx_sparks_death.prt
EmitSpec=fx_smoke.prt
";

    #[test]
    fn parses_fxspec_properties_and_nested_refs() {
        let s = read(SAMPLE.as_bytes()).unwrap();
        assert_eq!(s.properties.get(".BloomMode").map(String::as_str), Some("Additive"));
        assert_eq!(
            s.nested_specs,
            vec!["fx_sparks_death.prt".to_string(), "fx_smoke.prt".to_string()]
        );
    }

    #[test]
    fn parses_curves_ranges_durations_and_paths() {
        assert!((parse_duration("0:00:00.080").unwrap() - 0.08).abs() < 1e-6);
        let r = parse_range("<0.3,0.7,0.5,0.5>").unwrap();
        assert!((r.min - 0.3).abs() < 1e-6 && (r.max - 0.7).abs() < 1e-6);

        let sc = parse_scalar_curve("[0:1.2:S][1:2.4:L]O").unwrap();
        assert!((sc.sample(0.0) - 1.2).abs() < 1e-6);
        assert!((sc.sample(0.5) - 1.8).abs() < 1e-6);
        assert!((sc.sample(1.0) - 2.4).abs() < 1e-6);

        let cc = parse_color_curve(
            "2[0:[0:#0.5,0.6,0.8,1:L][1:#0,0,0,0:L]O:O][1:[0:#0,0,0,0:L]]O",
        )
        .unwrap();
        let mid = cc.sample(0.5);
        assert!((mid[0] - 0.25).abs() < 1e-5 && (mid[3] - 0.5).abs() < 1e-5);

        assert_eq!(
            normalize_fx_path(r"\art\fx\particles\foo.prt", "/resources/art/fx/particles")
                .as_deref(),
            Some("/resources/art/fx/particles/foo.prt")
        );
        assert_eq!(
            normalize_fx_path("foo.prt", "/resources/art/fx/particles").as_deref(),
            Some("/resources/art/fx/particles/foo.prt")
        );
    }

    #[test]
    fn reads_fxspec_xml_lists() {
        let xml = r#"<nodeWClasses><classes><class>_FxSpec</class></classes><marshalData><node id='0'>
            <f name='displayName'>muzzle_test</f>
            <f name='_fxEmitterList'><e>
                <f name='_fxName'>flash</f>
                <f name='_fxResourceName'>\art\fx\particles\muzzle.prt</f>
                <f name='_fxAttachTo'>TARGET</f>
                <f name='_fxAttachBone'>fx_muzzle</f>
                <f name='_fxWhenToStart'>ONFXSTART</f>
                <f name='_fxWhenToStop'>ONFXSTOP</f>
                <f name='_fxStartDelay'>0:00:00.000</f>
                <f name='_fxStopDelay'>0:00:00.000</f>
                <f name='_fxOffset'>(0,0,0)</f>
                <f name='_fxScale'>(1,1,1)</f>
            </e></f>
            <f name='_fxLightList'><e>
                <f name='_fxName'>NewLight</f>
                <f name='_fxAttachTo'>CASTER</f>
                <f name='_fxAttachBone'>rightweapon</f>
                <f name='_fxWhenToStart'>ONFXSTART</f>
                <f name='_fxWhenToStop'>ONFXSTART</f>
                <f name='_fxStopDelay'>0:00:00.080</f>
                <f name='_fxIntensity'>&lt;1.0,3.0,.5,-1.0&gt;</f>
                <f name='_fxRange'>0.5</f>
            </e></f>
        </node></marshalData></nodeWClasses>"#;
        let parsed = read_fxspec_xml(xml.as_bytes()).unwrap();
        assert_eq!(parsed.display_name, "muzzle_test");
        assert_eq!(parsed.emitters.len(), 1);
        assert_eq!(parsed.emitters[0].attach_bone, "fx_muzzle");
        assert_eq!(parsed.lights.len(), 1);
        assert!((parsed.lights[0].stop_delay - 0.08).abs() < 1e-6);
        assert!((parsed.lights[0].range - 0.5).abs() < 1e-6);

        // UTF-16LE without BOM (as shipped in SWTOR .tor archives).
        let utf16_no_bom: Vec<u8> = xml.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let parsed16 = read_fxspec_xml(&utf16_no_bom).unwrap();
        assert_eq!(parsed16.emitters.len(), 1);
        assert_eq!(parsed16.lights.len(), 1);
    }
}
