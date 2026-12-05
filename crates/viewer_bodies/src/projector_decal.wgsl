// Character / UVSPACE projector decal shell shader for OpenHero FX.
//
// Wraps character-targeted projectors (Force shields, hit flashes, elemental
// debuffs) with Fresnel rim-vs-facing intensity modulation and angle falloff.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
    mesh_view_bindings::view,
}

struct ProjectorDecalUniform {
    fresnel_edge: f32,
    fresnel_facing: f32,
    is_additive: u32,
    intensity: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var<uniform> proj_ext: ProjectorDecalUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = pbr_input.material.base_color;

    let n = normalize(vertex_output.world_normal);
    let v = normalize(view.world_position - vertex_output.world_position.xyz);
    let ndv = clamp(abs(dot(n, v)), 0.0, 1.0);
    let fresnel_weight = mix(proj_ext.fresnel_edge, proj_ext.fresnel_facing, ndv);
    let gain = clamp(fresnel_weight * proj_ext.intensity, 0.0, 4.0);

    if proj_ext.is_additive != 0u {
        out.color = vec4<f32>(out.color.rgb * gain, out.color.a);
    } else {
        out.color = vec4<f32>(out.color.rgb, clamp(out.color.a * gain, 0.0, 1.0));
    }

    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
