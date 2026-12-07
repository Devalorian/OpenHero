// Character / UVSPACE, planar, cylindrical, and 3D volume projector decal shader for OpenHero FX.
//
// Supports:
// - Fresnel rim-vs-facing intensity modulation and optional two-sided normal test
// - Smooth outer-25% edge falloff:
//   - `box_falloff == 1u`: 2D UV planar bounds (`saturate(abs(local_xy) * -4.0 + 4.0)`)
//   - `box_falloff == 2u`: 3D inverse-projection box (`world_to_proj * world_pos`,
//     feathering X, Y, Z with `saturate(abs(local_xyz) * -4.0 + 4.0)`)
//   - `box_falloff == 3u`: 3D cylindrical volume (`Projection_Cylinder`, feathering
//     radial XZ distance and Y height over the outer 25% of the cylinder)
// - Optional 3-stop GPU hue ramp using (0.33, 0.34, 0.33) luminance weights
// - Single-pass dual-layer compositing (`Projection_Dual_Planar_ADD`, `ALPHABLEND`, `MULT`)
// - Luminance / alpha discard threshold (1/128 = 0.0078125)

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::main_pass_post_lighting_processing,
    mesh_view_bindings::view,
}

struct ProjectorDecalUniform {
    fresnel_edge: f32,
    fresnel_facing: f32,
    is_additive: u32,
    intensity: f32,
    project_two_sided: u32,
    box_falloff: u32,
    use_hue_ramp: u32,
    has_layer1: u32,
    hue0: vec4<f32>,
    hue1: vec4<f32>,
    hue2: vec4<f32>,
    world_to_proj: mat4x4<f32>,
    layer1_blend_mode: u32,
    layer1_use_hue_ramp: u32,
    layer1_intensity: f32,
    _pad1: u32,
    layer1_uv_scale_offset: vec4<f32>,
    layer1_color: vec4<f32>,
    layer1_hue0: vec4<f32>,
    layer1_hue1: vec4<f32>,
    layer1_hue2: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var<uniform> proj_ext: ProjectorDecalUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var layer1_tex: texture_2d<f32>;

@group(#{MATERIAL_BIND_GROUP}) @binding(103)
var layer1_sampler: sampler;

fn eval_hue_3stop(rgb: vec3<f32>, h0: vec4<f32>, h1: vec4<f32>, h2: vec4<f32>) -> vec3<f32> {
    let lum = rgb.r * 0.33 + rgb.g * 0.34 + rgb.b * 0.33;
    let span0 = max(h1.w - h0.w, 0.0001);
    let span1 = max(h2.w - h1.w, 0.0001);
    let t0 = clamp((lum - h0.w) / span0, 0.0, 1.0);
    let t1 = clamp((lum - h1.w) / span1, 0.0, 1.0);
    let low = mix(h0.rgb, h1.rgb, t0);
    return mix(low, h2.rgb, t1);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = pbr_input.material.base_color;

    if proj_ext.use_hue_ramp != 0u {
        out.color = vec4<f32>(
            eval_hue_3stop(out.color.rgb, proj_ext.hue0, proj_ext.hue1, proj_ext.hue2),
            out.color.a,
        );
    }

    if proj_ext.has_layer1 != 0u {
        let uv1 = vertex_output.uv * proj_ext.layer1_uv_scale_offset.xy + proj_ext.layer1_uv_scale_offset.zw;
        var s1 = textureSample(layer1_tex, layer1_sampler, uv1);
        if proj_ext.layer1_use_hue_ramp != 0u {
            s1 = vec4<f32>(
                eval_hue_3stop(s1.rgb, proj_ext.layer1_hue0, proj_ext.layer1_hue1, proj_ext.layer1_hue2),
                s1.a,
            );
        }
        s1 = vec4<f32>(s1.rgb * proj_ext.layer1_color.rgb * proj_ext.layer1_intensity, s1.a * proj_ext.layer1_color.a);
        if proj_ext.layer1_blend_mode == 0u {
            // ADD
            out.color = vec4<f32>(out.color.rgb + s1.rgb * s1.a, max(out.color.a, s1.a));
        } else if proj_ext.layer1_blend_mode == 1u {
            // ALPHABLEND
            out.color = vec4<f32>(mix(out.color.rgb, s1.rgb, s1.a), max(out.color.a, s1.a));
        } else {
            // MULT
            out.color = vec4<f32>(out.color.rgb * s1.rgb, out.color.a * s1.a);
        }
    }

    let n = normalize(vertex_output.world_normal);
    let v = normalize(view.world_position - vertex_output.world_position.xyz);
    let ndv = clamp(abs(dot(n, v)), 0.0, 1.0);
    let fresnel_weight = mix(proj_ext.fresnel_edge, proj_ext.fresnel_facing, ndv);
    // Projector-space surface-normal falloff (`projectTwoSided` toggles `abs(n.z)` vs `n.z`).
    let proj_n = (proj_ext.world_to_proj * vec4<f32>(n, 0.0)).xyz;
    let proj_nz = select(
        clamp(proj_n.z, 0.0, 1.0),
        clamp(abs(proj_n.z), 0.0, 1.0),
        proj_ext.project_two_sided != 0u,
    );
    let surf_falloff = select(1.0, proj_nz, proj_ext.box_falloff >= 2u);
    var gain = clamp(fresnel_weight * surf_falloff * proj_ext.intensity, 0.0, 4.0);

    // Planar, 3D box, or 3D cylinder projector edge falloff.
    if proj_ext.box_falloff == 1u {
        let local_xy = vertex_output.uv * 2.0 - vec2<f32>(1.0, 1.0);
        let edge = clamp(abs(local_xy) * -4.0 + vec2<f32>(4.0, 4.0), vec2<f32>(0.0), vec2<f32>(1.0));
        gain *= edge.x * edge.y;
    } else if proj_ext.box_falloff == 2u {
        let local_p = (proj_ext.world_to_proj * vec4<f32>(vertex_output.world_position.xyz, 1.0)).xyz;
        let edge3 = clamp(abs(local_p) * -4.0 + vec3<f32>(4.0, 4.0, 4.0), vec3<f32>(0.0), vec3<f32>(1.0));
        gain *= edge3.x * edge3.y * edge3.z;
    } else if proj_ext.box_falloff == 3u {
        let local_p = (proj_ext.world_to_proj * vec4<f32>(vertex_output.world_position.xyz, 1.0)).xyz;
        let radial = length(local_p.xz);
        let edge_r = clamp((1.0 - radial) * 4.0, 0.0, 1.0);
        let edge_y = clamp((1.0 - abs(local_p.y)) * 4.0, 0.0, 1.0);
        gain *= edge_r * edge_y;
    }

    if proj_ext.is_additive != 0u {
        out.color = vec4<f32>(out.color.rgb * gain, out.color.a);
        let luma = out.color.r * 0.299 + out.color.g * 0.587 + out.color.b * 0.114;
        if luma < 0.0078125 {
            discard;
        }
    } else {
        out.color = vec4<f32>(out.color.rgb, clamp(out.color.a * gain, 0.0, 1.0));
        if out.color.a < 0.0078125 {
            discard;
        }
    }

    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
