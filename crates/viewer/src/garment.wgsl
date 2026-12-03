// Garment/armor material extension shader for OpenHero.
//
// Applies an opt-in 5-tap Contrast Adaptive Sharpening (CAS) pass to character
// clothing and armor diffuse textures during conversations.

#import bevy_pbr::{
    pbr_bindings::{base_color_texture, base_color_sampler},
    pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT,
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
}

#ifdef PREPASS_PIPELINE
#import bevy_pbr::{
    prepass_io::{VertexOutput, FragmentOutput},
    pbr_deferred_functions::deferred_output,
}
#else
#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
}
#endif

struct GarmentMaterialUniform {
    sharpen: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> garment_ext: GarmentMaterialUniform;

fn cas_sharpen_base_color(uv: vec2<f32>, amount: f32, current: vec3<f32>) -> vec3<f32> {
    let dims = textureDimensions(base_color_texture, 0);
    let texel = 1.0 / max(vec2<f32>(dims), vec2<f32>(1.0));
    let n = textureSample(base_color_texture, base_color_sampler, uv + vec2<f32>(0.0, -texel.y)).rgb;
    let s = textureSample(base_color_texture, base_color_sampler, uv + vec2<f32>(0.0, texel.y)).rgb;
    let e = textureSample(base_color_texture, base_color_sampler, uv + vec2<f32>(texel.x, 0.0)).rgb;
    let w = textureSample(base_color_texture, base_color_sampler, uv + vec2<f32>(-texel.x, 0.0)).rgb;

    let min_rgb = min(current, min(min(n, s), min(e, w)));
    let max_rgb = max(current, max(max(n, s), max(e, w)));
    let amp = sqrt(clamp(min(min_rgb, vec3<f32>(1.0) - max_rgb) / max(max_rgb, vec3<f32>(1e-4)), vec3<f32>(0.0), vec3<f32>(1.0)));
    let weight = amp * (-0.125 - 0.075 * amount);
    return clamp((current + (n + s + e + w) * weight) / (vec3<f32>(1.0) + 4.0 * weight), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

#ifdef VERTEX_UVS
    if garment_ext.sharpen > 0.001
        && (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u
    {
        let sharp = cas_sharpen_base_color(in.uv, garment_ext.sharpen, pbr_input.material.base_color.rgb);
        pbr_input.material.base_color = vec4<f32>(sharp, pbr_input.material.base_color.a);
    }
#endif

#ifdef PREPASS_PIPELINE
    let out = deferred_output(in, pbr_input);
    return out;
#else
    var out: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        out.color = pbr_input.material.base_color;
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
        return out;
    }
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
