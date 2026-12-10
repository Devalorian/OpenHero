// SWTOR `OpacityFade` shader for OpenHero: the diffuse, unlit, with an
// opacity that follows the distance from the camera to the fragment,
// `mix(minOpacity, maxOpacity, saturate((d - minDistance) / (maxDistance - minDistance)))`.

#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
}

struct OpacityFadeUniform {
    // min distance, max distance, opacity at the min, opacity at the max
    fade: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> fade_ext: OpacityFadeUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    let d = distance(view.world_position, vertex_output.world_position.xyz);
    let span = max(fade_ext.fade.y - fade_ext.fade.x, 0.0001);
    let t = clamp((d - fade_ext.fade.x) / span, 0.0, 1.0);
    let opacity = mix(fade_ext.fade.z, fade_ext.fade.w, t);
    var out: FragmentOutput;
    out.color = vec4<f32>(pbr_input.material.base_color.rgb, opacity);
    return out;
}
