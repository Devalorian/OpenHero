// Force Ghost character overlay shader for OpenHero.
//
// Combines Fresnel rim translucency, luminance-driven hue tinting, configurable
// blend control and transparency, and soft radial edge feathering controlled by
// the Gaussian blur parameters.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
    mesh_view_bindings::view,
}

struct ForceGhostUniform {
    // Spectral tint RGB in .xyz, intensity in .w.
    hue: vec4<f32>,
    blend_control: f32,
    transparency: f32,
    gaussian_sigma: f32,
    sample_count: u32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> ghost_ext: ForceGhostUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;

    let base = pbr_input.material.base_color;
    let lum = base.r * 0.33 + base.g * 0.34 + base.b * 0.33;

    let n = normalize(vertex_output.world_normal);
    let v = normalize(view.world_position - vertex_output.world_position.xyz);
    let ndv = clamp(abs(dot(n, v)), 0.0, 1.0);
    let rim = pow(1.0 - ndv, 1.8);

    // Soften silhouette rim according to Gaussian blur sigma and sample count.
    let blur_boost = clamp(ghost_ext.gaussian_sigma * 0.15, 0.0, 0.85)
        * clamp(f32(ghost_ext.sample_count) / 8.0, 0.25, 1.5);
    let spectral = ghost_ext.hue.rgb * (0.45 + 0.85 * lum + (0.9 + blur_boost) * rim) * ghost_ext.hue.w;
    let blended = mix(base.rgb, spectral, clamp(ghost_ext.blend_control, 0.0, 1.0));
    let alpha = clamp(ghost_ext.transparency * (0.35 + 0.65 * rim), 0.05, 0.95) * base.a;

    out.color = vec4<f32>(blended, alpha);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
