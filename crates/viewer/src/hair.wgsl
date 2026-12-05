// Hair material extension shader for OpenHero (`HairC`).
//
// Adds strand-aligned anisotropic specular sheen and Fresnel rim lighting driven
// by the `.mat` `RimWidth` and `RimStrength` parameters.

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

struct HairMaterialUniform {
    rim_width: f32,
    rim_strength: f32,
    sharpen: f32,
    has_direction_map: u32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> hair_ext: HairMaterialUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var direction_map_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var direction_map_sampler: sampler;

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

fn cotangent_frame(N: vec3<f32>, p: vec3<f32>, uv: vec2<f32>) -> mat3x3<f32> {
    let dp1 = dpdx(p);
    let dp2 = dpdy(p);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);

    let dp2perp = cross(dp2, N);
    let dp1perp = cross(N, dp1);
    let T = dp2perp * duv1.x + dp1perp * duv2.x;
    let B = dp2perp * duv1.y + dp1perp * duv2.y;

    let invmax = inverseSqrt(max(dot(T, T), dot(B, B)) + 1e-8);
    return mat3x3<f32>(T * invmax, B * invmax, N);
}

fn kajiya_kay_spec(T: vec3<f32>, V: vec3<f32>, L: vec3<f32>, exp: f32) -> f32 {
    let H = normalize(L + V);
    let tdoth = dot(T, H);
    let sin_th = sqrt(max(1.0 - tdoth * tdoth, 0.0));
    let dir_atten = smoothstep(-1.0, 0.0, tdoth);
    return dir_atten * pow(sin_th, exp);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(in.world_position, is_ortho);
    let smooth_N = normalize(pbr_functions::prepare_world_normal(in.world_normal, false, is_front));

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

#ifdef VERTEX_UVS
    if hair_ext.sharpen > 0.001
        && (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u
    {
        let sharp = cas_sharpen_base_color(in.uv, hair_ext.sharpen, pbr_input.material.base_color.rgb);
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

    // Replace isotropic clearcoat glare with strand-aligned sheen below.
    pbr_input.material.clearcoat = 0.0;
    pbr_input.material.reflectance = vec3<f32>(0.25);

    let lit = apply_pbr_lighting(pbr_input);

#ifdef VERTEX_UVS
    let TBN = cotangent_frame(smooth_N, in.world_position.xyz, in.uv);
    var strand_dir = TBN[1];
    if hair_ext.has_direction_map != 0u {
        let dir_sample = textureSample(direction_map_texture, direction_map_sampler, in.uv).rg * 2.0 - 1.0;
        let len_sq = dot(dir_sample, dir_sample);
        if len_sq > 0.01 {
            let local_dir = dir_sample * inverseSqrt(len_sq);
            strand_dir = normalize(TBN[0] * local_dir.x + TBN[1] * local_dir.y);
        }
    }
    let strand_T = normalize(strand_dir + pbr_input.N * 0.18);
#else
    let strand_T = normalize(cross(smooth_N, vec3<f32>(1.0, 0.0, 0.0)));
#endif

    // Soft overhead-and-view strand highlight band.
    let key_dir = normalize(vec3<f32>(0.25, 0.85, 0.35));
    let spec_primary = kajiya_kay_spec(strand_T, V, key_dir, 42.0);
    let spec_view = kajiya_kay_spec(strand_T, V, V, 24.0);
    let strand_tint = mix(pbr_input.material.base_color.rgb, vec3<f32>(1.0), 0.30);
    let lit_luma = max(dot(lit.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.06);
    let strand_add = strand_tint * (spec_primary * 0.22 + spec_view * 0.08) * sqrt(lit_luma);

    // Fresnel rim sheen using HairC's RimWidth and RimStrength.
    let ndotv = clamp(dot(smooth_N, V), 0.0, 1.0);
    let rim_pow = clamp(hair_ext.rim_width * 2.2, 1.5, 6.0);
    let rim_str = clamp(hair_ext.rim_strength, 0.2, 1.5);
    let rim = pow(1.0 - ndotv, rim_pow) * rim_str * 0.28;
    let rim_add = (pbr_input.material.base_color.rgb + vec3<f32>(0.08)) * rim * sqrt(lit_luma);

    out.color = vec4<f32>(
        lit.rgb + strand_add + rim_add,
        pbr_input.material.base_color.a,
    );
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
