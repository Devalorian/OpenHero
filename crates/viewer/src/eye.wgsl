// SWTOR `Eye` character eyeball shader for OpenHero.
//
// Implements the exact decompiled `Eye#firstPass` math: ramp lighting with
// `+0.3` diffuse and `+0.2` specular floor lift, `pow(9.0)` iris inner
// highlight, and `pow(25.0)` corneal wet glint with `L_cornea = normalize(V * 0.6 + L * vec3(0.4, 0.2, 0.4))`,
// combined with subtle corneal parallax refraction.

#import bevy_pbr::{
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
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
    swtor_sample_ramp,
    swtor_read_room_params,
    swtor_read_diffuse_tint,
    swtor_primary_dir_light_index,
    swtor_apply_fog,
}
#endif

struct EyeMaterialUniform {
    parallax_scale: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> eye_ext: EyeMaterialUniform;
@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var ramp_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var ramp_sampler: sampler;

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

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;

    let is_ortho = view_bindings::view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(in.world_position, is_ortho);
    let smooth_N = normalize(pbr_functions::prepare_world_normal(in.world_normal, false, is_front));

#ifdef VERTEX_UVS
    let base_uv = in.uv;
    let offset = base_uv - vec2<f32>(0.5, 0.5);
    let r = length(offset);
    let iris_alpha = 1.0 - smoothstep(0.155, 0.185, r);
    let iris_depth = (1.0 - smoothstep(0.05, 0.175, r)) * iris_alpha;

    let ndotv = clamp(dot(smooth_N, V), 0.0, 1.0);
    let fresnel = clamp(pow(1.0 - ndotv + 0.32, 7.0), 0.0, 1.0) + 1.0;
    let TBN = cotangent_frame(smooth_N, in.world_position.xyz, base_uv);
    let view_tangent = normalize(vec3<f32>(
        dot(V, TBN[0]),
        dot(V, TBN[1]),
        dot(V, TBN[2]),
    ));
    let parallax_ofs = view_tangent.xy / (max(view_tangent.z, 0.25) * fresnel) * iris_depth * eye_ext.parallax_scale;
    in.uv = mix(base_uv, clamp(base_uv - parallax_ofs, vec2<f32>(0.0), vec2<f32>(1.0)), iris_alpha);
#else
    let iris_alpha = 0.0;
    let offset = vec2<f32>(0.0);
    let r = 1.0;
    let TBN = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), smooth_N);
#endif

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

#ifdef PREPASS_PIPELINE
    return deferred_output(in, pbr_input);
#else
    var out: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        out.color = pbr_input.material.base_color;
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
        return out;
    }

    let radial = select(vec2<f32>(0.0), offset / max(r, 1e-4), r > 1e-4);
    let bowl_tilt = -radial * smoothstep(0.04, 0.17, r) * 0.55;
    let iris_N = normalize(mix(smooth_N, normalize(smooth_N + TBN[0] * bowl_tilt.x + TBN[1] * bowl_tilt.y), iris_alpha * 0.7));
    let diffuse_srgb = swtor_linear_to_srgb(pbr_input.material.base_color.rgb);

    let room_params = swtor_read_room_params(ramp_texture);
    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z,
    ), pbr_input.world_position);

    let n_dir = view_bindings::lights.n_directional_lights;
    var L = normalize(vec3<f32>(0.25, 0.65, 0.72));
    var shadow_vis: f32 = 1.0;
    var key_col = vec3<f32>(1.0);
    if n_dir > 0u {
        let key_idx = swtor_primary_dir_light_index(n_dir);
        let key = &view_bindings::lights.directional_lights[key_idx];
        L = normalize((*key).direction_to_light);
        if (pbr_input.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u
                && ((*key).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow_vis = swtor_fetch_directional_shadow(key_idx, pbr_input.world_position, pbr_input.world_normal, view_z, pbr_input.frag_coord.xy);
        }
        key_col = select(
            clamp(swtor_linear_to_srgb((*key).color.rgb * 0.00025), vec3<f32>(0.05), vec3<f32>(2.0)),
            swtor_read_diffuse_tint(ramp_texture) * max(room_params.z, 0.25),
            room_params.w > 0.5,
        );
    }

    let ndotl = dot(smooth_N, L);
    let term = clamp((ndotl + 0.1) * 6.0, 0.0, 1.0);
    let shadow_term = shadow_vis * term;
    let ramp_col = swtor_sample_ramp(ramp_texture, ramp_sampler, ndotl, shadow_term);
    let base_light = ramp_col * key_col;

    // `Eye#firstPass`: +0.3 diffuse lift, +0.2 specular lift.
    let diff_light = base_light + vec3<f32>(0.3);
    let spec_light = base_light + vec3<f32>(0.2);

    // Iris inner highlight (`pow(9.0)`).
    let iris_mask = clamp(iris_alpha, 0.0, 1.0);
    let R_iris = reflect(-L, iris_N);
    let iris_spec = diffuse_srgb * 0.35 * 1.2 * (iris_mask * 2.5 + 0.5)
        * pow(clamp(dot(R_iris, V), 0.0, 1.0), 9.0)
        * clamp(dot(iris_N, L) * 6.0, 0.0, 1.0);

    // Corneal wet glint (`pow(25.0)` with `L_cornea = normalize(V * 0.6 + L * vec3(0.4, 0.2, 0.4))`).
    let L_cornea = normalize(V * 0.6 + L * vec3<f32>(0.4, 0.2, 0.4));
    let R_cornea = reflect(-L_cornea, smooth_N);
    let cornea_glint = pow(clamp(dot(R_cornea, V), 0.0, 1.0), 25.0)
        * (iris_mask * 1.1 + 0.25)
        * clamp(mix(ndotl, dot(smooth_N, L_cornea), 0.5) * 6.0, 0.0, 1.0);

    let lit_srgb = diffuse_srgb * diff_light + spec_light * (iris_spec + vec3<f32>(cornea_glint));
    let fogged = swtor_apply_fog(lit_srgb, pbr_input.world_position.xyz, ramp_texture);
    let final_srgb = clamp(fogged.rgb + SWTOR_MIN_RETURN_COLOR, vec3<f32>(0.0), vec3<f32>(1.0));

    out.color = vec4<f32>(swtor_srgb_to_linear(final_srgb), pbr_input.material.base_color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
