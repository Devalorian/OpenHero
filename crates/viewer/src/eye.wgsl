// Eye material extension shader for OpenHero.
//
// Adapted from HumanShaders/eye_shader.gdshader by MatMADNESS (MIT License):
// https://github.com/matmadness/HumanShaders
//
// Key techniques ported to Bevy PBR:
// 1. Corneal Fresnel + tangent-space parallax refraction of the iris behind
//    the curved cornea.
// 2. Split normals: a concave bowl normal on the iris for diffuse caustic
//    illumination, and an unperturbed smooth spherical cornea normal for
//    sharp Schlick-GGX specular catchlights.

#import bevy_pbr::{
    pbr_types,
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

// Build an orthonormal tangent frame from world position and UV derivatives so
// parallax refraction and concave iris normals work even without vertex tangents.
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

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(in.world_position, is_ortho);
    let smooth_N = normalize(pbr_functions::prepare_world_normal(in.world_normal, false, is_front));

#ifdef VERTEX_UVS
    let base_uv = in.uv;
    let uv_center = vec2<f32>(0.5, 0.5);
    let offset = base_uv - uv_center;
    let r = length(offset);

    // SWTOR eye textures place the iris around (0.5, 0.5) with pupil radius ~0.06
    // and outer limbal radius ~0.175.
    let iris_alpha = 1.0 - smoothstep(0.155, 0.185, r);
    let iris_depth = (1.0 - smoothstep(0.05, 0.175, r)) * iris_alpha;

    // Corneal Fresnel factor and parallax refraction (from HumanShaders eye_shader.gdshader).
    let ndotv = clamp(dot(smooth_N, V), 0.0, 1.0);
    let fresnel = clamp(pow(1.0 - ndotv + 0.32, 7.0), 0.0, 1.0) + 1.0;

    let TBN = cotangent_frame(smooth_N, in.world_position.xyz, base_uv);
    let view_tangent = normalize(vec3<f32>(
        dot(V, TBN[0]),
        dot(V, TBN[1]),
        dot(V, TBN[2]),
    ));
    let parallax_scale = 0.055;
    let parallax_ofs = view_tangent.xy / (max(view_tangent.z, 0.25) * fresnel) * iris_depth * parallax_scale;
    let refracted_uv = clamp(base_uv - parallax_ofs, vec2<f32>(0.0), vec2<f32>(1.0));
    in.uv = mix(base_uv, refracted_uv, iris_alpha);
#else
    let iris_alpha = 0.0;
    let offset = vec2<f32>(0.0);
    let r = 1.0;
    let TBN = mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), smooth_N);
#endif

    // Sample StandardMaterial textures at the parallax-refracted UV.
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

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

    // Pass 1: Diffuse lighting with a concave iris normal (for caustic focus across
    // the iris bowl) and no specular, so the diffuse layer never washes out.
    var diffuse_input = pbr_input;
    let radial = select(vec2<f32>(0.0), offset / max(r, 1e-4), r > 1e-4);
    let bowl_tilt = -radial * smoothstep(0.04, 0.17, r) * 0.65;
    let concave_N = normalize(smooth_N + TBN[0] * bowl_tilt.x + TBN[1] * bowl_tilt.y);
    // Blend concave normal over the iris as in HumanShaders (mix(DIFFUSE_NORMAL, NORMAL, 0.3)).
    diffuse_input.N = normalize(mix(smooth_N, concave_N, iris_alpha * 0.7));
    diffuse_input.material.reflectance = vec3<f32>(0.0);
    diffuse_input.material.clearcoat = 0.0;
    diffuse_input.material.perceptual_roughness = 0.85;
    let diffuse_lit = apply_pbr_lighting(diffuse_input);

    // Pass 2: Wet corneal specular + catchlights on the smooth convex cornea normal.
    var cornea_input = pbr_input;
    cornea_input.N = smooth_N;
    cornea_input.world_normal = smooth_N;
    cornea_input.clearcoat_N = smooth_N;
    cornea_input.material.base_color = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    cornea_input.material.emissive = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    cornea_input.material.metallic = 0.0;
    cornea_input.material.perceptual_roughness = 0.05;
    cornea_input.material.reflectance = vec3<f32>(0.85);
    cornea_input.material.clearcoat = 1.0;
    cornea_input.material.clearcoat_perceptual_roughness = 0.03;
    let cornea_spec = apply_pbr_lighting(cornea_input);

    out.color = vec4<f32>(diffuse_lit.rgb * 0.8 + cornea_spec.rgb, pbr_input.material.base_color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
