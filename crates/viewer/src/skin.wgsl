// SWTOR `SkinB` character skin shader for OpenHero.
//
// Implements the exact decompiled `SkinB#firstPass` math: 3-tap RGB-split
// subsurface ramp lookup, `+0.1125 * saturate(0.35 - NdotL)` shadow lift,
// `0.625` specular scale with `gloss.a * 64 + 1`, `flushTone` and
// `fleshBrightness` velvet sheen, stylized rim, hemisphere sky reflection, and
// additive local lights.

#import bevy_pbr::{
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    pbr_bindings::{base_color_texture, base_color_sampler},
    pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT,
    pbr_functions,
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
    shadows,
}

#ifdef PREPASS_PIPELINE
#import bevy_pbr::{
    prepass_io::{VertexOutput, FragmentOutput},
    pbr_deferred_functions::deferred_output,
}
#else
#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
}
#import viewer::swtor_lighting::{
    SWTOR_MIN_RETURN_COLOR,
    swtor_fetch_directional_shadow,
    swtor_linear_to_srgb,
    swtor_srgb_to_linear,
    swtor_extract_gloss,
    swtor_sample_ramp,
    swtor_read_room_params,
    swtor_read_diffuse_tint,
    swtor_evaluate_local_lights,
    swtor_primary_dir_light_index,
    swtor_apply_fog,
}
#endif

struct SkinMaterialUniform {
    flush_tone: vec4<f32>,
    flesh_brightness: f32,
    sharpen: f32,
    wrinkle_intensity: f32,
    flags: u32,
    wrinkle_mult1: vec4<f32>,
    wrinkle_mult2: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> skin_ext: SkinMaterialUniform;
@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var ramp_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var ramp_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(103)
var age_map_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(104)
var age_map_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(105)
var wrinkle_map_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(106)
var wrinkle_map_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(107)
var wrinkle_mask_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(108)
var wrinkle_mask_sampler: sampler;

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
    return deferred_output(in, pbr_input);
#else
    var out: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        out.color = pbr_input.material.base_color;
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
        return out;
    }

    var N = normalize(pbr_input.N);
#ifdef VERTEX_UVS
    if (skin_ext.flags & 3u) != 0u {
        var delta_xy = vec2<f32>(0.0);
        if (skin_ext.flags & 1u) != 0u {
            // `SkinB#firstPass`: `ageMapSampler` stores tangent-space XY in AG.
            let age_sample = textureSample(age_map_texture, age_map_sampler, in.uv);
            delta_xy = delta_xy + (age_sample.wy * 2.0 - vec2<f32>(1.0));
        }
        if (skin_ext.flags & 2u) != 0u {
            // `SkinB#firstPass`: 4-channel masked expression wrinkle blending.
            let w_tex = textureSample(wrinkle_map_texture, wrinkle_map_sampler, in.uv) * 2.0 - vec4<f32>(1.0);
            let w_mask = textureSample(wrinkle_mask_texture, wrinkle_mask_sampler, in.uv);
            let pos_m = clamp((w_mask - vec4<f32>(0.517742)) * 2.07358, vec4<f32>(0.0), vec4<f32>(1.0));
            let neg_m = clamp((vec4<f32>(0.451613) - w_mask) * 2.21429, vec4<f32>(0.0), vec4<f32>(1.0));
            let w_sum = dot(pos_m, skin_ext.wrinkle_mult1) + dot(neg_m, skin_ext.wrinkle_mult2);
            let w_xy = w_tex.xy * clamp(w_sum, 0.0, 1.0) + w_tex.zw * clamp(-w_sum, 0.0, 1.0);
            delta_xy = delta_xy + w_xy * skin_ext.wrinkle_intensity;
        }
        let TBN = cotangent_frame(geom_N, in.world_position.xyz, in.uv);
        N = normalize(N + TBN[0] * delta_xy.x + TBN[1] * delta_xy.y);
    }
#endif
    let V = normalize(pbr_input.V);
    let diffuse_srgb = swtor_linear_to_srgb(pbr_input.material.base_color.rgb);
    let raw_gloss = swtor_extract_gloss(pbr_input);
    // `SkinB` scales gloss RGB by 0.625.
    let gloss = vec4<f32>(raw_gloss.rgb * 0.625, raw_gloss.a);
    let flush_srgb = swtor_linear_to_srgb(skin_ext.flush_tone.rgb);

    let room_params = swtor_read_room_params(ramp_texture);
    let rim_scale = select(1.0, room_params.x, room_params.w > 0.5);
    let sky_refl_scale = select(0.35, room_params.y, room_params.w > 0.5);

    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z,
    ), pbr_input.world_position);

    let ambient_srgb = swtor_linear_to_srgb(view_bindings::lights.ambient_color.rgb * 0.0012);
    let n_dir = view_bindings::lights.n_directional_lights;

    var lit_srgb = vec3<f32>(0.0);
    if n_dir > 0u {
        let key_idx = swtor_primary_dir_light_index(n_dir);
        let key = &view_bindings::lights.directional_lights[key_idx];
        let L = normalize((*key).direction_to_light);
        var shadow_vis: f32 = 1.0;
        if (pbr_input.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u
                && ((*key).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow_vis = swtor_fetch_directional_shadow(key_idx, pbr_input.world_position, pbr_input.world_normal, view_z, pbr_input.frag_coord.xy);
        }
        let key_col = select(
            clamp(swtor_linear_to_srgb((*key).color.rgb * 0.00025), vec3<f32>(0.05), vec3<f32>(2.0)),
            swtor_read_diffuse_tint(ramp_texture) * max(room_params.z, 0.25),
            room_params.w > 0.5,
        );

        let ndotl = dot(N, L);
        let geom_ndotl = dot(geom_N, L);
        let term = clamp((ndotl + 0.1) * 6.0, 0.0, 1.0);
        // `SkinB` lifts shadow floor by +0.15 for softer facial shadows.
        let shadow_term = clamp(shadow_vis * term + 0.15, 0.0, 1.0);

        // 3-tap RGB-split subsurface ramp lookup (`SkinB#firstPass`).
        let ndotl_red = mix(ndotl, geom_ndotl * 0.5 + 0.5, 0.35);
        let ramp_r = swtor_sample_ramp(ramp_texture, ramp_sampler, ndotl_red, shadow_term).r * 1.05;
        let ramp_gb = swtor_sample_ramp(ramp_texture, ramp_sampler, ndotl, shadow_term).gb * 1.05;
        let boost_r = shadow_term * 0.15 * clamp(ndotl_red, 0.0, 1.0) + 0.925;
        let boost_gb = shadow_term * 0.15 * clamp(ndotl, 0.0, 1.0) + 0.925;
        var ramp_rgb = vec3<f32>(ramp_r * boost_r, ramp_gb.x * boost_gb, ramp_gb.y * boost_gb);

        // Ambient subsurface wrap ramp at v = 0.25 (shadow = 0).
        let wrap_ramp = swtor_sample_ramp(ramp_texture, ramp_sampler, geom_ndotl, 0.0) * 0.97125;
        let wrap_weight = clamp(1.0 - abs(ndotl), 0.0, 1.0) * 0.22;
        ramp_rgb = mix(ramp_rgb, wrap_ramp, wrap_weight);

        let shadow_lift = clamp(0.35 - ndotl, 0.0, 1.0) * 0.1125;
        let base_light = ramp_rgb * key_col;
        let eff_light = base_light + vec3<f32>(shadow_lift);

        // Phong specular (`gloss.a * 64 + 1`).
        let spec_shadow = clamp(shadow_term * 2.0 + 0.333, 0.0, 1.0);
        let R = reflect(-L, N);
        let rdotv = clamp(dot(R, V), 0.0, 1.0);
        let spec_term = pow(rdotv, gloss.a * 64.0 + 1.0);
        let spec = (spec_shadow * gloss.rgb) * spec_term * clamp(ndotl * 6.0, 0.0, 1.0);

        // `SkinB` flesh velvet sheen (`saturate((NdotV - 0.27) * 3.0) * fleshBrightness`).
        let ndotv = dot(N, V);
        let flesh_velvet = clamp((ndotv - 0.27) * 3.0, 0.0, 1.0) * skin_ext.flesh_brightness;
        let surface_col = diffuse_srgb + spec * flush_srgb + diffuse_srgb * flush_srgb * flesh_velvet;
        let eff_ambient = select(ambient_srgb, vec3<f32>(0.0), room_params.w > 0.5);
        lit_srgb = clamp(surface_col * eff_light + diffuse_srgb * eff_ambient, vec3<f32>(0.0), vec3<f32>(1.5));

        // `SkinB` stylized rim light.
        let gloss_sum = min(dot(gloss.rgb, vec3<f32>(1.0)), 0.35);
        let rim_fresnel = clamp((clamp(1.0 - ndotv, 0.0, 1.0) - 0.35) * 1.90476, 0.0, 1.0);
        let rim_back = clamp(clamp(-ndotl * 4.0, 0.0, 1.0) + 0.5, 0.0, 1.0);
        let rim_factor = clamp((0.2 + gloss_sum) * rim_fresnel, 0.0, 1.0) * rim_back;
        lit_srgb = mix(lit_srgb, eff_light * rim_scale, rim_factor);

        // Hemisphere sky reflection.
        let VR = reflect(-V, N);
        let sky_y = normalize(VR).y * 0.5 + 0.5;
        let sky_power = gloss.a * 16.0 + 3.0;
        let gloss_sat = clamp(gloss.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let gloss_att = 1.0 - dot(gloss_sat, vec3<f32>(0.4, 0.5, 0.1)) * 0.6;
        lit_srgb = lit_srgb + base_light * gloss_att * gloss_sat * pow(abs(sky_y), sky_power) * sky_refl_scale;
    } else {
        lit_srgb = diffuse_srgb * max(ambient_srgb, vec3<f32>(0.25));
    }

    // Additive local lights (no contrast gamma curve on SkinB).
    lit_srgb = lit_srgb + swtor_evaluate_local_lights(
        pbr_input, N, V, diffuse_srgb, gloss, view_z,
        64.0, false, ramp_texture, ramp_sampler,
    );

    let fogged = swtor_apply_fog(lit_srgb, pbr_input.world_position.xyz, ramp_texture);
    let final_srgb = clamp(fogged.rgb + SWTOR_MIN_RETURN_COLOR, vec3<f32>(0.0), vec3<f32>(1.0));
    let emissive_atten = clamp(1.4 - fogged.w, 0.0, 1.0);
    out.color = vec4<f32>(
        swtor_srgb_to_linear(final_srgb) + pbr_input.material.emissive.rgb * emissive_atten,
        pbr_input.material.base_color.a,
    );
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
