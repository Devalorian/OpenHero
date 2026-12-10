// Hologram shader for OpenHero holocall actors and props.
//
// Drawn in the main pass, alpha blended over the scene, after SWTOR's `Holo`
// material: its inputs are the surface's own `DiffuseMap`, a `projectorColor`
// and four projector hue stops (`projectorHue0` bright .. `projectorHue3`
// dark), with the renderer's default hologram colours and its
// `holo_lightramp_v04` shading ramp. The surface keeps its detail: the
// texture's own brightness, shaded through the light ramp, picks the colour
// on the four-stop ramp, so faces, hair and cloth read in blue. Screen-space
// scanlines add the scanline colour in moving bands, the silhouette edge
// glows a little and the image flickers. The hues are gamma-space values,
// converted to linear once at the end.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, calculate_view, prepare_world_normal},
    mesh_view_bindings::{globals, view},
}

struct HologramMaterialUniform {
    tint: vec4<f32>,
    projector_hue0: vec4<f32>,
    projector_hue1: vec4<f32>,
    projector_hue2: vec4<f32>,
    projector_hue3: vec4<f32>,
    scanline_color: vec4<f32>,
    scanline_density: f32,
    scanline_speed: f32,
    rim_power: f32,
    intensity: f32,
    core_intensity: f32,
    flicker_amount: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> holo_ext: HologramMaterialUniform;

const TAU: f32 = 6.28318530718;

// `/art/lights/holo_lightramp_v04`: 32 texels, black for the first ten, then
// rising to ~0.96.
const LIGHT_RAMP = array<f32, 32>(
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    0.0078, 0.0353, 0.0627, 0.0980, 0.1373, 0.1882, 0.2353, 0.2863, 0.3373, 0.4000,
    0.4627, 0.5137, 0.5725, 0.6353, 0.6863, 0.7373, 0.7882, 0.8353, 0.8824, 0.9294,
    0.9569, 0.9176,
);

fn light_ramp(x: f32) -> f32 {
    let f = clamp(x, 0.0, 1.0) * 32.0 - 0.5;
    let i = clamp(i32(floor(f)), 0, 31);
    let j = clamp(i + 1, 0, 31);
    let t = clamp(f - floor(f), 0.0, 1.0);
    var ramp = LIGHT_RAMP;
    return mix(ramp[i], ramp[j], t);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
}

// The four-stop projector ramp: `hue3` at 0, `hue2` at 1/3, `hue1` at 2/3,
// `hue0` at 1.
fn hue_ramp(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0) * 3.0;
    let a = mix(holo_ext.projector_hue3.rgb, holo_ext.projector_hue2.rgb, clamp(x, 0.0, 1.0));
    let b = mix(a, holo_ext.projector_hue1.rgb, clamp(x - 1.0, 0.0, 1.0));
    return mix(b, holo_ext.projector_hue0.rgb, clamp(x - 2.0, 0.0, 1.0));
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    let base = alpha_discard(pbr_input.material, pbr_input.material.base_color);

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = calculate_view(vertex_output.world_position, is_ortho);
    let N = normalize(prepare_world_normal(vertex_output.world_normal, false, is_front));
    let ndotv = clamp(abs(dot(N, V)), 0.0, 1.0);

    // The texture's own brightness (in gamma space, as the material stores
    // it) keeps the character's detail: a dark tunic and a lit face land on
    // different stops of the ramp.
    let gamma = pow(clamp(base.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    let lum = dot(gamma, vec3<f32>(0.299, 0.587, 0.114));
    // Spread over the ramp: character textures sit mostly in the upper half,
    // which would all land on the bright stop and read as a flat cutout.
    let lum_c = pow(clamp((lum - 0.15) / 0.6, 0.0, 1.0), 1.4);
    // Shaded through the light ramp by the projector's light, falling from
    // above and a little in front: brows, chins, folds and the undersides of
    // sleeves turn away from it and drop toward the dark stops (the ramp is
    // black for its first ten texels), so the figure keeps its shape.
    let L = normalize(vec3<f32>(0.0, 0.8, 0.0) + 0.6 * V);
    let shade = light_ramp(0.5 + 0.5 * dot(N, L));
    let t = clamp(lum_c * (0.1 + 0.9 * shade) * (0.8 + 0.2 * holo_ext.core_intensity), 0.0, 1.0);
    var rgb = hue_ramp(t) * holo_ext.tint.rgb;

    // The silhouette edge glows a little, toward the bright stop.
    let rim = pow(1.0 - ndotv, max(holo_ext.rim_power, 0.1));
    rgb = mix(rgb, holo_ext.projector_hue0.rgb, 0.35 * rim);

    // Screen-space horizontal scanlines that drift upward, adding the
    // scanline colour in bands.
    let time = globals.time;
    let y_px = vertex_output.position.y;
    let scan_phase = fract((y_px + time * holo_ext.scanline_speed * 10.0) / max(holo_ext.scanline_density * 0.1, 1.0));
    let band = pow(abs(sin(scan_phase * TAU * 0.5)), 8.0);
    rgb = rgb + holo_ext.scanline_color.rgb * band;

    // A slight overall flicker.
    let flicker = 1.0 - holo_ext.flicker_amount * (0.5 + 0.5 * sin(time * 37.0) * sin(time * 11.0));
    rgb = rgb * flicker * (1.0 + holo_ext.intensity * 0.05);

    // Brighter parts of the projection are more solid, so detail reads and
    // the dark ends fade into the room; one rule over every piece (a
    // texture's alpha only cuts out, above).
    let alpha = clamp((0.2 + 0.7 * t + 0.3 * rim) * flicker, 0.0, 1.0);

    var out: FragmentOutput;
    out.color = vec4<f32>(srgb_to_linear(rgb), alpha);
    return out;
}
