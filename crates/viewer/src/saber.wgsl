// Lightsaber blade shader for OpenHero, matching the `Plasma` node group
// from `Lightsaber Blades - Plasma Bolts.blend`.
//
// Evaluates a radial glow profile matching `dynamic_saber_with_alpha.dds`
// from the blade's screen-space radial distance `d = sqrt(1 - |N · V|^2)`,
// then runs the three exact Blender eased colour ramps (Core, Plasma peaking
// at 0.1955, and Halo fading out at 0.3045) with additive HDR emission.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{calculate_view, main_pass_post_lighting_processing, prepare_world_normal},
    mesh_view_bindings::view,
}

struct SaberMaterialUniform {
    core: vec4<f32>,
    plasma: vec4<f32>,
    halo: vec4<f32>,
    strength: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> saber_ext: SaberMaterialUniform;

fn ease(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = calculate_view(vertex_output.world_position, is_ortho);
    let N = normalize(prepare_world_normal(vertex_output.world_normal, false, is_front));
    let v_3d = clamp(abs(dot(N, V)), 0.0, 1.0);

#ifdef VERTEX_TANGENTS
    // Project N and V into the plane perpendicular to the blade axis so the
    // straight shaft stays at full brightness even when viewed from steep
    // overhead or end-on angles. On the hemispherical caps (|dot(N, A)| > 0),
    // blend smoothly to `v_3d` and fade the radial term near `v_3d == 0` so
    // the rounded tip silhouette fades smoothly to zero with no dark ring or
    // hard outer crescent.
    let A = normalize(vertex_output.world_tangent.xyz);
    let cap = abs(dot(N, A));
    let N_perp = N - A * dot(N, A);
    let V_perp = V - A * dot(V, A);
    let n_perp_len = length(N_perp);
    let v_perp_len = length(V_perp);
    let v_radial = select(
        0.0,
        clamp(abs(dot(N_perp / n_perp_len, V_perp / v_perp_len)), 0.0, 1.0),
        n_perp_len > 1e-4 && v_perp_len > 1e-4,
    );
    let shaft_weight = 1.0 - ease(0.0, 0.20, cap);
    let v_shaft = v_radial * select(1.0, ease(0.0, 0.15, v_3d), cap > 0.005);
    let v = mix(v_3d, max(v_3d, v_shaft), shaft_weight);
#else
    let v = v_3d;
#endif

    // Normalized screen-space radial distance from blade centerline (0.0) to
    // outer halo silhouette edge (1.0).
    let d = sqrt(max(0.0, 1.0 - v * v));

    // Radial falloff matching `dynamic_saber_with_alpha.dds`: solid white core
    // across the inner 24% of the envelope, then a smooth power falloff to 0
    // at the outer silhouette edge.
    let radial = clamp((1.0 - d) / (1.0 - 0.24), 0.0, 1.0);
    let srgb_profile = pow(radial, 1.65);
    let tex = pow(srgb_profile, 2.2);
    let alpha = srgb_profile;

    // Exact eased colour ramps from `Lightsaber Blades - Plasma Bolts.blend`:
    // - Color Ramp     (Core):   0.0 -> 0.0, 1.0 -> 1.0
    // - Color Ramp.001 (Plasma): 0.0 -> 0.0, 0.1955 -> 1.0, 1.0 -> 0.0
    // - Color Ramp.002 (Halo):   0.0 -> 1.0, 0.3045 -> 0.0
    let ramp_core = ease(0.0, 1.0, tex);
    let ramp_plasma = select(
        1.0 - ease(0.1955, 1.0, tex),
        ease(0.0, 0.1955, tex),
        tex <= 0.1955,
    );
    let ramp_halo = 1.0 - ease(0.0, 0.3045, tex);

    let colour = saber_ext.core.rgb * ramp_core
        + saber_ext.plasma.rgb * ramp_plasma
        + saber_ext.halo.rgb * ramp_halo;

    let emission = colour * saber_ext.strength * alpha;

    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = vec4<f32>(emission, alpha);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
