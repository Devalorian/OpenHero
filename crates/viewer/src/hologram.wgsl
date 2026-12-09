// Hologram 3D capture shader for OpenHero holocall actors and props.
//
// Renders the actor into the offscreen hologram capture target with alpha
// blending (`AlphaMode::Blend`), outputting gamma-space albedo and opacity so
// `hologram_post.wgsl` can run screen-space silhouette edge detection,
// `frag_coord.y` scanlines, and three-stop projector hue compositing.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, calculate_view, main_pass_post_lighting_processing, prepare_world_normal},
    mesh_view_bindings::{globals, view},
}

struct HologramMaterialUniform {
    tint: vec4<f32>,
    projector_hue0: vec4<f32>,
    projector_hue1: vec4<f32>,
    projector_hue3: vec4<f32>,
    scanline_density: f32,
    scanline_speed: f32,
    rim_power: f32,
    intensity: f32,
    core_intensity: f32,
    flicker_amount: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> holo_ext: HologramMaterialUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    let base = alpha_discard(pbr_input.material, pbr_input.material.base_color);

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let V = calculate_view(vertex_output.world_position, is_ortho);
    let N = normalize(prepare_world_normal(vertex_output.world_normal, false, is_front));
    let ndotv = clamp(abs(dot(N, V)), 0.0, 1.0);

    // Preserve character surface luminance with subtle facing shade so facial
    // features and armor edges remain crisp in the screen-space composite pass.
    let facing = mix(0.45, 1.0, ndotv);
    let rgb = clamp(base.rgb * facing, vec3<f32>(0.0), vec3<f32>(1.0));
    let alpha = clamp(base.a, 0.0, 1.0);

    var out: FragmentOutput;
    out.color = vec4<f32>(rgb, alpha);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
