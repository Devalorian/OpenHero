// Lightsaber blade shader for OpenHero, matching the three-ramp Plasma group
// from the community HeroEngine shader graphs.
//
// Evaluates eased core, plasma, and halo ramps over the cylinder silhouette
// profile |N · V| and outputs additive HDR emission that fades smoothly to
// zero at the blade edge.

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
    let v = clamp(abs(dot(N, V)), 0.0, 1.0);

    // Three eased curves tuned over the capsule profile |N · V| so the white
    // core stays tight with a crisp boundary into the saturated plasma edge:
    // - Core:   0.62 -> 0.0, 0.82 -> 1.0
    // - Plasma: 0.0 -> 0.0, 0.35 -> 1.0, 0.78 -> 0.0
    // - Halo:   0.0 -> 1.0, 0.45 -> 0.0
    let ramp0 = ease(0.62, 0.82, v);
    let ramp1 = select(
        1.0 - ease(0.35, 0.78, v),
        ease(0.0, 0.35, v),
        v <= 0.35,
    );
    let ramp2 = 1.0 - ease(0.0, 0.45, v);

    let colour = saber_ext.core.rgb * ramp0
        + saber_ext.plasma.rgb * ramp1
        + saber_ext.halo.rgb * ramp2;

    // Fade the additive emission smoothly to zero at the silhouette edge.
    let edge_fade = ease(0.0, 0.30, v);
    let emission = colour * saber_ext.strength * edge_fade;

    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = vec4<f32>(emission, edge_fade);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
