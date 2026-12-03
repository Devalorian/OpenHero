// Skin material extension shader for OpenHero (`SkinB`).
//
// Combines Bevy's PBR specular/normal lighting with dual-normal subsurface
// scattering: surface pores and wrinkles stay crisp in specular highlights,
// while diffuse light wraps softly around the terminator and shifts toward
// the material's `FlushTone` blended with the character's skin colour.

#import bevy_pbr::{
    pbr_bindings::{base_color_texture, base_color_sampler},
    pbr_types,
    pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT,
    pbr_functions,
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
    mesh_view_bindings::view,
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

struct SkinMaterialUniform {
    flush_tone: vec4<f32>,
    flesh_brightness: f32,
    sharpen: f32,
    _pad1: f32,
    _pad2: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> skin_ext: SkinMaterialUniform;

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
    var in = vertex_output;

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(in.world_position, is_ortho);
    let geom_N = normalize(pbr_functions::prepare_world_normal(in.world_normal, false, is_front));

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

#ifdef VERTEX_UVS
    if skin_ext.sharpen > 0.001
        && (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u
    {
        let sharp = cas_sharpen_base_color(in.uv, skin_ext.sharpen, pbr_input.material.base_color.rgb);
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

    // Tighten skin roughness so nose bridge, cheekbones, brow and lips catch a
    // soft moist sheen from directional lights without clearcoat reflecting
    // strongly tinted room cubemaps across the forehead and cheeks.
    let base_rough = pbr_input.material.perceptual_roughness;
    pbr_input.material.perceptual_roughness = clamp(base_rough * 0.65, 0.32, 0.72);
    pbr_input.material.reflectance = vec3<f32>(0.32);
    pbr_input.material.clearcoat = 0.0;

    // Primary PBR pass (crisp normal-mapped specular + diffuse).
    let direct_lit = apply_pbr_lighting(pbr_input);

    // Subsurface wrap pass: blend partway toward the geometric surface normal
    // and view vector so light wraps softly past the terminator without
    // washing out sculpted facial features and pore normals.
    var sss_input = pbr_input;
    let wrap_N = normalize(mix(geom_N, V, 0.45));
    sss_input.N = normalize(mix(pbr_input.N, wrap_N, 0.50));
    sss_input.world_normal = sss_input.N;
    sss_input.material.reflectance = vec3<f32>(0.0);
    sss_input.material.clearcoat = 0.0;
    sss_input.material.perceptual_roughness = 0.95;
    let wrapped_lit = apply_pbr_lighting(sss_input);

    let ndotv = clamp(dot(geom_N, V), 0.0, 1.0);
    let direct_luma = dot(direct_lit.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let shadow_blend = 1.0 - smoothstep(0.02, 0.22, direct_luma);
    let strength = clamp(skin_ext.flesh_brightness * 3.5, 0.18, 0.65);

    let sss_tint = mix(vec3<f32>(1.0), skin_ext.flush_tone.rgb, 0.60);
    let wrap_contrib = max(wrapped_lit.rgb - direct_lit.rgb * 0.45, vec3<f32>(0.0)) * sss_tint * strength;
    let fresnel_scatter = pow(1.0 - ndotv, 2.5) * 0.50;
    let rim_scatter = wrapped_lit.rgb * skin_ext.flush_tone.rgb * fresnel_scatter * strength;

    // Subsurface flesh bounce driven by the local incident light luminance keeps
    // skin warm in cool cyan/blue interiors without washing out shadow contrast.
    let base_luma = max(dot(pbr_input.material.base_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.04);
    let incident_luma = dot(wrapped_lit.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)) / base_luma;
    let neutral_flesh = pbr_input.material.base_color.rgb
        * mix(vec3<f32>(1.0), skin_ext.flush_tone.rgb, 0.65);
    let warm_bounce = neutral_flesh
        * incident_luma
        * (0.12 + 0.16 * shadow_blend)
        * clamp(skin_ext.flesh_brightness * 3.0, 0.22, 0.55);

    // Lightly counter extreme cyan/blue cubemaps only in shadowed areas so
    // directional key/fill modeling stays crisp.
    let direct_incident = direct_luma / base_luma;
    let balanced_direct = mix(
        direct_lit.rgb,
        pbr_input.material.base_color.rgb * direct_incident,
        0.15 * shadow_blend,
    );

    out.color = vec4<f32>(
        balanced_direct + wrap_contrib * 0.75 + rim_scatter + warm_bounce,
        pbr_input.material.base_color.a,
    );
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
