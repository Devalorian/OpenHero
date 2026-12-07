// Full-screen motion trail accumulation blend shader (`PostAccumBlend`).
//
// Samples the accumulated trail texture (`diffuseMapSampler`) and blends it
// over the current frame using the active decay factor.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
}

struct PostAccumBlendUniform {
    decay_rate: f32,
    enabled: u32,
    _pad0: u32,
    _pad1: u32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> accum_ext: PostAccumBlendUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    if accum_ext.enabled == 0u {
        discard;
    }
    let tex = pbr_input.material.base_color;
    let w = clamp(accum_ext.decay_rate, 0.0, 0.99);
    out.color = vec4<f32>(tex.rgb * w, tex.a * w);
    return out;
}
