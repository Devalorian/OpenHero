// Depth-buffer soft particle extension shader for OpenHero FX billboards.
//
// Fades transparent particle fragments smoothly when they approach opaque
// scene geometry (terrain, walls, props, characters) using Bevy's depth prepass.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
    view_transformations::depth_ndc_to_view_z,
}

#ifdef DEPTH_PREPASS
#import bevy_pbr::prepass_utils::prepass_depth
#endif

struct SoftParticleUniform {
    max_depth: f32,
    is_additive: u32,
    sharpness: f32,
    _pad2: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> soft_ext: SoftParticleUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = pbr_input.material.base_color;
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);

#ifdef DEPTH_PREPASS
    if soft_ext.max_depth > 0.0001 {
        let scene_ndc = prepass_depth(vertex_output.position, 0u);
        let scene_z = depth_ndc_to_view_z(scene_ndc);
        let frag_z = depth_ndc_to_view_z(vertex_output.position.z);
        // View-space Z is negative in front of the camera, so a surface behind
        // the particle has a more negative Z (`frag_z > scene_z`).
        let depth_diff = max(frag_z - scene_z, 0.0);
        let raw_fade = clamp(depth_diff / soft_ext.max_depth, 0.0, 1.0);
        let fade = pow(raw_fade, max(soft_ext.sharpness, 0.05));
        if soft_ext.is_additive != 0u {
            out.color = vec4<f32>(out.color.rgb * fade, out.color.a * fade);
        } else {
            out.color.a *= fade;
        }
    }
#endif

    return out;
}
