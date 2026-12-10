// Hologram shader for OpenHero holocall actors and props.
//
// Drawn in the main pass, alpha blended over the scene, the way SWTOR's
// `Holo` pixel shader draws a projected speaker: the surface's brightness
// picks a colour on the three-stop projector ramp (`projectorHue3`, dark,
// through `projectorHue1` to `projectorHue0`, bright), screen-space
// horizontal scanlines move through it, the silhouette edge glows, and the
// whole image flickers a little. The hues are gamma-space values, converted
// to linear once at the end.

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
    projector_hue3: vec4<f32>,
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

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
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

    // The surface's brightness, shaded a little by how it faces the viewer so
    // faces and armour edges stay readable, and lifted onto the ramp's middle
    // stop so dark cloth reads as well as the face: a projected speaker is lit
    // by its projector, not by the room.
    let facing = mix(0.45, 1.0, ndotv);
    let lum = clamp(0.55 + 0.45 * max(base.r, max(base.g, base.b)) * facing, 0.0, 1.0);

    // Three-stop projector hue ramp driven by that brightness.
    let t0 = clamp(lum * 3.0, 0.0, 1.0);
    let t1 = clamp((lum - 0.3333) * 3.0, 0.0, 1.0);
    let t2 = clamp((lum - 0.6666) * 3.0, 0.0, 1.0);
    let h_lo = mix(holo_ext.projector_hue3.rgb * 0.5, holo_ext.projector_hue3.rgb, t0);
    let h_mid = mix(h_lo, holo_ext.projector_hue1.rgb, t1);
    var hue = mix(h_mid, holo_ext.projector_hue0.rgb, t2);

    // The silhouette edge glows brighter.
    let rim = pow(1.0 - ndotv, max(holo_ext.rim_power, 0.1));
    hue = hue * (1.0 + 2.0 * rim);

    // Screen-space horizontal scanlines that drift upward.
    let t = globals.time;
    let y_px = vertex_output.position.y;
    let scan_phase = fract((y_px + t * holo_ext.scanline_speed * 10.0) / max(holo_ext.scanline_density * 0.1, 1.0));
    let scan = 0.55 + 0.45 * pow(abs(sin(scan_phase * TAU * 0.5)), 2.0);

    // A slight overall flicker.
    let flicker = 1.0 - holo_ext.flicker_amount * (0.5 + 0.5 * sin(t * 37.0) * sin(t * 11.0));

    let core = mix(hue, hue + vec3<f32>(lum) * 0.25, holo_ext.core_intensity);
    let rgb = core * scan * flicker * (1.0 + holo_ext.intensity * 0.35);
    // One opacity over every piece: a texture's alpha channel carries masks
    // on garments and skin, so only the cut-out test above reads it.
    let alpha = clamp((0.6 + 0.3 * rim) * flicker, 0.0, 1.0);

    var out: FragmentOutput;
    out.color = vec4<f32>(srgb_to_linear(rgb), alpha);
    return out;
}
