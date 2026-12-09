// Screen-space `Holo` post-composite shader.
//
// Reads the offscreen hologram actor capture buffer (`overlay_tex`) and
// composites over the scene using hardware alpha blending:
// - Horizontal scanline glitch jitter driven by `clock` and `frag_coord.y`.
// - Silhouette edge detection via horizontal alpha-neighbor XOR (`3.0x` boost).
// - Three-stop projector hue ramp (`projector_hue3 -> projector_hue1 -> projector_hue0`).
// - Screen-space `frag_coord.y` sine scanlines (`vPos.y * 0.0795775`).
// - Output alpha `overlay.a * 0.6`.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct HologramPostUniform {
    projector_hue0: vec4<f32>,
    projector_hue1: vec4<f32>,
    projector_hue3: vec4<f32>,
    /// `.x` = clock (seconds), `.y` = 1.0 / width, `.z` = 1.0 / height, `.w` = scanline sharpness.
    timing_and_inv_size: vec4<f32>,
    /// `.x` = intensity boost, `.y` = flicker amount, `.z` = core intensity, `.w` = active flag.
    visual_params: vec4<f32>,
}

@group(0) @binding(0) var overlay_tex: texture_2d<f32>;
@group(0) @binding(1) var overlay_sampler: sampler;
@group(0) @binding(2) var<uniform> params: HologramPostUniform;

const TAU: f32 = 6.28318530718;
const PI: f32 = 3.14159265359;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = max(c, vec3<f32>(0.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let clock = params.timing_and_inv_size.x;
    let inv_w = params.timing_and_inv_size.y;
    let scan_sharpness = max(params.timing_and_inv_size.w, 0.5);
    let y_px = in.position.y;

    // Horizontal glitch jitter & occasional bright static band from `frag_coord.y`.
    let p_a = fract((clock - y_px * 0.02) * 0.397887 + 0.5) * TAU - PI;
    let p_b = fract((clock - y_px * 6.0) * 0.159155 + 0.5) * TAU - PI;
    let s_a = sin(p_a);
    let s_b = sin(p_b);
    let jitter_gate = select(0.0, 1.0, s_a >= 0.99937);
    let jitter_u = jitter_gate * (s_a * 0.02 - 0.01) * params.visual_params.y;
    let static_band = select(vec3<f32>(0.0), vec3<f32>(0.35), s_b >= 0.99937);

    let uv = vec2<f32>(clamp(in.uv.x + jitter_u, 0.0, 1.0), in.uv.y);
    let src = textureSample(overlay_tex, overlay_sampler, uv);

    // Discard empty background pixels.
    let avg_rgb = dot(src.rgb, vec3<f32>(0.3333));
    if avg_rgb < 0.0001 && src.a < 0.0001 {
        discard;
    }

    // Screen-space silhouette edge detection: XOR of left and right alpha neighbors.
    let dx = inv_w * 1.5;
    let left_a = textureSample(overlay_tex, overlay_sampler, vec2<f32>(clamp(uv.x - dx, 0.0, 1.0), uv.y)).a;
    let right_a = textureSample(overlay_tex, overlay_sampler, vec2<f32>(clamp(uv.x + dx, 0.0, 1.0), uv.y)).a;
    let left_empty = select(0.0, 1.0, left_a <= 0.001);
    let right_empty = select(0.0, 1.0, right_a <= 0.001);
    let is_silhouette_edge = abs(left_empty + right_empty - 1.0) < 0.001;
    let edge_mult = select(1.0, 3.0, is_silhouette_edge);

    // Three-stop projector hue ramp driven by max RGB channel.
    let max_c = max(src.r, max(src.g, src.b));
    let t0 = clamp(max_c * 3.0, 0.0, 1.0);
    let t1 = clamp((max_c - 0.3333) * 3.0, 0.0, 1.0);
    let t2 = clamp((max_c - 0.6666) * 3.0, 0.0, 1.0);
    let h_lo = mix(params.projector_hue3.rgb * 0.5, params.projector_hue3.rgb, t0);
    let h_mid = mix(h_lo, params.projector_hue1.rgb, t1);
    let hue = mix(h_mid, params.projector_hue0.rgb, t2) * edge_mult + static_band;

    // Screen-space `frag_coord.y` horizontal scanlines (`vPos.y * 0.0795775`).
    let scan_phase = fract(y_px * 0.0795775 + 0.5) * TAU - PI;
    let scan = pow(abs(sin(scan_phase)), scan_sharpness) * 2.0;

    let scanned = hue * scan;
    let blended = mix(scanned, src.rgb, 0.5 * params.visual_params.z);
    let boosted = blended * (1.0 + params.visual_params.x * 0.35);
    let out_alpha = clamp(src.a * 0.6, 0.0, 1.0);

    return vec4<f32>(srgb_to_linear(boosted), out_alpha);
}
