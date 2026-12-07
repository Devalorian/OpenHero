// Screen-space heat-haze / shockwave distortion shader (`Distortion`).
//
// Samples primary and optional secondary distortion maps (`diffuseMapSampler`,
// `mask_tex`), pans/rotates UVs using `pan_rot_uvscale`, and computes Fresnel
// shimmer and refractive tint modulation.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{globals, view},
}

struct DistortionUniform {
    pan_xy_rot_z_scale_w: vec4<f32>,
    strength_alpha_max: vec4<f32>,
    fresnel_hue0: vec4<f32>,
    has_second_map: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> dist_ext: DistortionUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var dist_map2_tex: texture_2d<f32>;

@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var dist_map2_sampler: sampler;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    let base = pbr_input.material.base_color;
    let t = globals.time;
    let scale = max(dist_ext.pan_xy_rot_z_scale_w.w, 0.01);
    let ang = dist_ext.pan_xy_rot_z_scale_w.z * t;
    let ca = cos(ang);
    let sa = sin(ang);
    let centered = (vertex_output.uv - vec2<f32>(0.5, 0.5)) * scale;
    let rot_uv = vec2<f32>(
        centered.x * ca - centered.y * sa,
        centered.x * sa + centered.y * ca,
    ) + vec2<f32>(0.5, 0.5) + dist_ext.pan_xy_rot_z_scale_w.xy * t;

    var mask_val = 1.0;
    if dist_ext.has_second_map != 0u {
        mask_val = textureSample(dist_map2_tex, dist_map2_sampler, rot_uv).a;
    }

    let n = normalize(vertex_output.world_normal);
    let v = normalize(view.world_position - vertex_output.world_position.xyz);
    let fresnel = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 2.0);
    let alpha = clamp(base.a * mask_val * dist_ext.strength_alpha_max.y * (0.35 + 0.65 * fresnel), 0.0, 1.0);
    if alpha < 0.0078125 {
        discard;
    }
    let shimmer = (base.rgb * 2.0 - vec3<f32>(1.0)) * dist_ext.strength_alpha_max.x;
    let tint = dist_ext.fresnel_hue0.rgb * (0.5 + 0.5 * fresnel) + abs(shimmer) * 0.35;
    out.color = vec4<f32>(tint, alpha);
    return out;
}
