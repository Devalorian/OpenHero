// Extended particle shader for OpenHero FX billboards.
//
// Supports:
// - Depth-buffer soft particle intersection fading (`.SoftParticle_MaxDepth` & `.SoftParticle_Sharpness`)
// - Radial blur feathering (`.BlurFactor`)
// - Volumetric hemisphere normal curvature shading (`.NormalCurvature`)
// - Fresnel environment reflection highlight (`.Reflect`)
// - GPU second mask texture with independent flipbook atlas UV (`.Texture2Atlassed`)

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
    blur_factor: f32,
    normal_curvature: f32,
    reflect_strength: f32,
    has_mask: u32,
    tex2_atlassed: u32,
    mask_uv_scale: vec2<f32>,
    mask_uv_offset: vec2<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> soft_ext: SoftParticleUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var mask_texture: texture_2d<f32>;

@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var mask_sampler: sampler;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = pbr_input.material.base_color;

    // GPU second mask texture sampling (atlassed or full-frame).
    if soft_ext.has_mask != 0u {
        let mask_uv = select(
            vertex_output.uv,
            vertex_output.uv * soft_ext.mask_uv_scale + soft_ext.mask_uv_offset,
            soft_ext.tex2_atlassed != 0u,
        );
        let m = textureSample(mask_texture, mask_sampler, mask_uv);
        let mask_val = clamp(max(m.a, max(m.r, max(m.g, m.b))), 0.0, 1.0);
        if soft_ext.is_additive != 0u {
            out.color = vec4<f32>(out.color.rgb * mask_val, out.color.a * mask_val);
        } else {
            out.color.a *= mask_val;
        }
    }

    // Volumetric hemisphere normal curvature shading for smoke and explosions.
    if soft_ext.normal_curvature > 0.001 {
        let centered = (vertex_output.uv - vec2<f32>(0.5, 0.5)) * 2.0;
        let curved_n = normalize(vec3<f32>(
            centered.x * soft_ext.normal_curvature,
            -centered.y * soft_ext.normal_curvature,
            1.0,
        ));
        let key_dir = normalize(vec3<f32>(0.25, 0.85, 0.45));
        let ndl = clamp(dot(curved_n, key_dir) * 0.55 + 0.60, 0.35, 1.30);
        let weight = clamp(soft_ext.normal_curvature, 0.0, 1.0);
        out.color = vec4<f32>(out.color.rgb * mix(1.0, ndl, weight), out.color.a);
    }

    // Subtle Fresnel sky reflection sheen when `.Reflect=true`.
    if soft_ext.reflect_strength > 0.001 {
        let centered = (vertex_output.uv - vec2<f32>(0.5, 0.5)) * 2.0;
        let rim = clamp(length(centered), 0.0, 1.0);
        let fresnel = pow(rim, 2.2) * soft_ext.reflect_strength;
        out.color = vec4<f32>(
            out.color.rgb + vec3<f32>(0.28, 0.34, 0.45) * fresnel * out.color.a,
            out.color.a,
        );
    }

    out.color = main_pass_post_lighting_processing(pbr_input, out.color);

    // Radial edge feathering when `.BlurFactor > 0`.
    if soft_ext.blur_factor > 0.001 {
        let d = length(vertex_output.uv - vec2<f32>(0.5, 0.5));
        let inner = max(0.5 - clamp(soft_ext.blur_factor * 0.06, 0.05, 0.44), 0.05);
        let blur_fade = 1.0 - smoothstep(inner, 0.5, d);
        if soft_ext.is_additive != 0u {
            out.color = vec4<f32>(out.color.rgb * blur_fade, out.color.a * blur_fade);
        } else {
            out.color.a *= blur_fade;
        }
    }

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
