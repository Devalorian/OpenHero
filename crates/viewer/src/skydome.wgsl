// SWTOR `Skydome#firstPass` shader for OpenHero.
//
// Outputs the skydome texture unlit and applies SWTOR's skybox bloom boost
// (`saturate(dot(rgb, 0.33333) - bloomSkyboxParams.x) * bloomSkyboxParams.y`)
// so bright stars and suns glow into Bevy's HDR bloom pass.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
}

#ifdef PREPASS_PIPELINE
#import bevy_pbr::{
    prepass_io::{VertexOutput, FragmentOutput},
    pbr_deferred_functions::deferred_output,
}
#else
#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
}
#import viewer::swtor_lighting::{swtor_linear_to_srgb, swtor_srgb_to_linear}
#endif

struct SkydomeMaterialUniform {
    bloom_threshold: f32,
    bloom_scale: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> sky_ext: SkydomeMaterialUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

#ifdef PREPASS_PIPELINE
    return deferred_output(vertex_output, pbr_input);
#else
    var out: FragmentOutput;
    let rgb_srgb = swtor_linear_to_srgb(pbr_input.material.base_color.rgb);
    let luma = dot(vec3<f32>(0.33333), rgb_srgb);
    let bloom_boost = clamp(luma - sky_ext.bloom_threshold, 0.0, 1.0) * sky_ext.bloom_scale;
    let linear_col = swtor_srgb_to_linear(rgb_srgb) * (1.0 + bloom_boost * 1.5);
    out.color = vec4<f32>(linear_col, pbr_input.material.base_color.a);
    return out;
#endif
}
