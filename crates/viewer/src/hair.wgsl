// SWTOR `HairC` character hair shader for OpenHero.
//
// Implements the exact decompiled `HairC#firstPass` math: ramp lighting,
// `+0.1125 * saturate(0.35 - NdotL)` shadow lift, `directionMap` anisotropic
// highlight LUT indexed by `(saturate(NdotL), dot(N, V))` blended with Phong
// specular (`gloss.a * 64 + 1`) tinted by `normalize(albedo + 0.05)`, stylized
// rim light, hemisphere sky reflection, and additive local lights.

#import bevy_pbr::{
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    pbr_bindings::{base_color_texture, base_color_sampler},
    pbr_types::STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT,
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
@group(#{MATERIAL_BIND_GROUP}) @binding(103)
var ramp_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(104)
var ramp_sampler: sampler;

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
    if hair_ext.sharpen > 0.001
        && (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_BASE_COLOR_TEXTURE_BIT) != 0u
    {
        let sharp = cas_sharpen_base_color(in.uv, hair_ext.sharpen, pbr_input.material.base_color.rgb);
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

    let N = normalize(pbr_input.N);
    let V = normalize(pbr_input.V);
    let diffuse_srgb = swtor_linear_to_srgb(pbr_input.material.base_color.rgb);
    let gloss = swtor_extract_gloss(pbr_input);
    let hair_tint = normalize(diffuse_srgb + vec3<f32>(0.05));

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
        let ndotv = dot(N, V);
        let term = clamp((ndotl + 0.1) * 6.0, 0.0, 1.0);
        let shadow_term = shadow_vis * term;

        let ramp_col = swtor_sample_ramp(ramp_texture, ramp_sampler, ndotl, shadow_term) * 1.05;
        let light_boost = shadow_term * 0.15 * clamp(ndotl, 0.0, 1.0) + 0.925;
        let base_light = ramp_col * light_boost * key_col;
        let shadow_lift = clamp(0.35 - ndotl, 0.0, 1.0) * 0.1125;
        let eff_light = base_light + vec3<f32>(shadow_lift);

        // `HairC` anisotropic highlight from `directionMapSampler` at `(sat(NdotL), dot(N, V))`.
        var aniso_spec = vec3<f32>(0.0);
        if hair_ext.has_direction_map != 0u {
            let dir_lut = textureSampleLevel(
                direction_map_texture,
                direction_map_sampler,
                vec2<f32>(clamp(ndotl, 0.0, 1.0), clamp(ndotv, 0.0, 1.0)),
                0.0,
            ).rgb;
            let dir_hi = clamp((clamp(dir_lut * dir_lut - vec3<f32>(0.025), vec3<f32>(0.0), vec3<f32>(1.0))) * 2.0, vec3<f32>(0.0), vec3<f32>(1.0));
            let dir_soft = clamp((hair_tint + gloss.rgb) * dir_lut * 0.3333, vec3<f32>(0.0), vec3<f32>(1.0));
            aniso_spec = dir_hi * gloss.rgb + dir_soft;
        }

        // Standard Phong specular (`gloss.a * 64 + 1`) tinted by `hair_tint`.
        let spec_shadow = clamp(shadow_term * 2.0 + 0.333, 0.0, 1.0);
        let R = reflect(-L, N);
        let rdotv = clamp(dot(R, V), 0.0, 1.0);
        let spec_term = pow(rdotv, gloss.a * 64.0 + 1.0);
        let phong_spec = (spec_shadow * gloss.rgb * hair_tint) * spec_term * clamp(ndotl * 6.0, 0.0, 1.0);

        let spec_total = mix(phong_spec, aniso_spec, select(0.0, 0.45, hair_ext.has_direction_map != 0u));

        // Base diffuse + ambient.
        let eff_ambient = select(ambient_srgb, vec3<f32>(0.0), room_params.w > 0.5);
        var base_col = clamp(diffuse_srgb * eff_light + diffuse_srgb * eff_ambient, vec3<f32>(0.0), vec3<f32>(1.5));

        // `HairC` rim light tinted by `(0.75 + 0.5 * hair_tint) * eff_light`.
        let rim_color = eff_light * (vec3<f32>(0.75) + hair_tint * 0.5) * rim_scale;
        let rim_w = clamp(hair_ext.rim_width, 0.15, 0.9);
        let rim_fresnel = clamp((clamp(1.0 - ndotv, 0.0, 1.0) - (1.0 - rim_w)) / max(rim_w, 0.15), 0.0, 1.0);
        let rim_back = clamp(clamp(-ndotl * 4.0, 0.0, 1.0) + 0.5, 0.0, 1.0);
        let rim_factor = clamp(rim_fresnel * clamp(hair_ext.rim_strength, 0.2, 1.5) * 0.35, 0.0, 0.85) * rim_back;
        base_col = mix(base_col, rim_color, rim_factor);

        lit_srgb = base_col + spec_total * eff_light;

        // Hemisphere sky reflection (`HairC` uses `saturate(gloss^2 * 0.25)`).
        let hair_gloss_sq = clamp(gloss.rgb * gloss.rgb * 0.25, vec3<f32>(0.0), vec3<f32>(1.0));
        let VR = reflect(-V, N);
        let sky_y = normalize(VR).y * 0.5 + 0.5;
        let sky_power = gloss.a * 16.0 + 3.0;
        let gloss_att = 1.0 - dot(hair_gloss_sq, vec3<f32>(0.4, 0.5, 0.1)) * 0.6;
        lit_srgb = lit_srgb + base_light * gloss_att * hair_gloss_sq * pow(abs(sky_y), sky_power) * sky_refl_scale;
    } else {
        lit_srgb = diffuse_srgb * max(ambient_srgb, vec3<f32>(0.25));
    }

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
