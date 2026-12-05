// Hologram material extension shader for OpenHero holocall actors and props.
//
// Renders a translucent Star Wars holocall projection: luminance from the
// character's diffuse map tinted blue-cyan, Fresnel rim glow, scrolling
// horizontal scanlines, and subtle signal flicker.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, calculate_view, main_pass_post_lighting_processing, prepare_world_normal},
    mesh_view_bindings::{globals, view},
}

struct HologramMaterialUniform {
    tint: vec4<f32>,
    scanline_density: f32,
    scanline_speed: f32,
    rim_power: f32,
    intensity: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> holo_ext: HologramMaterialUniform;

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

    // Keep facial features and armour detail readable through luminance.
    let luma = dot(base.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let detail = mix(0.28, 1.0, clamp(luma, 0.0, 1.0));

    // Strong Fresnel silhouette glow characteristic of holoprojections.
    let fresnel = pow(1.0 - ndotv, holo_ext.rim_power);

    // Horizontal scanlines drifting gently upward in world space.
    let t = globals.time;
    let scan_phase = vertex_output.world_position.y * holo_ext.scanline_density - t * holo_ext.scanline_speed;
    let scan = 0.72 + 0.28 * sin(scan_phase);

    // Subtle high-frequency holo signal shimmer.
    let flicker = 0.92 + 0.08 * sin(t * 23.0 + sin(t * 7.3) * 2.0);

    let glow = (detail * 0.55 + fresnel * 1.45) * scan * flicker * holo_ext.intensity;
    let alpha = clamp((0.25 + fresnel * 0.65) * scan * base.a, 0.0, 1.0);

    var out: FragmentOutput;
    out.color = vec4<f32>(holo_ext.tint.rgb * glow * alpha, alpha);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
