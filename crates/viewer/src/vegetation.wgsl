// Foliage and grass material extension shader (`Vegetation` / `Grass`).
//
// Adds backlit leaf subsurface translucency and soft overhead-sun wrap so
// outdoor canopies and grass blades glow naturally against sunlight instead
// of going pitch-black on their shaded side.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, calculate_view, prepare_world_normal},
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
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
}
#import viewer::swtor_lighting::apply_swtor_uber_lighting
#endif

struct VegetationMaterialUniform {
    translucency: f32,
    wrap_strength: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> veg_ext: VegetationMaterialUniform;
@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var ramp_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var ramp_sampler: sampler;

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
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        out.color = pbr_input.material.base_color;
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
        return out;
    }

    let lit = apply_swtor_uber_lighting(
        pbr_input,
        ramp_texture,
        ramp_sampler,
        63.0,
        true,
    );

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = calculate_view(vertex_output.world_position, is_ortho);
    let N = normalize(prepare_world_normal(vertex_output.world_normal, false, is_front));

    // Soft backlit translucency and sky-wrap fill for leaf cards.
    let sun_dir = normalize(vec3<f32>(0.35, 0.85, 0.40));
    let back_dot = pow(clamp(dot(-V, sun_dir), 0.0, 1.0), 3.0);
    let sky_wrap = clamp(N.y * 0.5 + 0.5, 0.0, 1.0);
    let leaf_tint = pbr_input.material.base_color.rgb * vec3<f32>(1.05, 1.15, 0.78);
    let lift = leaf_tint * (back_dot * veg_ext.translucency * 0.25 + sky_wrap * veg_ext.wrap_strength * 0.25);

    out.color = vec4<f32>(clamp(lit.rgb + lift, vec3<f32>(0.0), vec3<f32>(1.0)), pbr_input.material.base_color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
#endif
}
