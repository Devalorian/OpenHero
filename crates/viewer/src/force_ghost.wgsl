// Force Ghost & Stealth 3D character shader for OpenHero.
//
// In Force Ghost capture mode (`render_mode == 0`), renders the actor's
// diffuse color into `.rgb` and raw `glossMap.a` mask into `.a` for the
// screen-space separable Gaussian blur + alpha-blended post-composite pass.
// In Stealth mode (`render_mode == 1`), renders translucent stealth directly.

#import bevy_pbr::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, main_pass_post_lighting_processing},
    mesh_view_bindings::view,
}

struct ForceGhostUniform {
    // Spectral tint RGB in .xyz, intensity in .w.
    hue: vec4<f32>,
    blend_control: f32,
    transparency: f32,
    gaussian_sigma: f32,
    sample_count: u32,
    has_gloss_map: u32,
    /// `0` = Force Ghost offscreen capture (`glossMap.a` masking), `1` = direct Stealth translucency.
    render_mode: u32,
    _pad1: u32,
    _pad2: u32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> ghost_ext: ForceGhostUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var gloss_map_tex: texture_2d<f32>;

@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var gloss_map_sampler: sampler;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    let base = alpha_discard(pbr_input.material, pbr_input.material.base_color);
    var out: FragmentOutput;

    var gloss_alpha = base.a;
#ifdef VERTEX_UVS
    if ghost_ext.has_gloss_map != 0u {
        let g = textureSample(gloss_map_tex, gloss_map_sampler, vertex_output.uv);
        // `glossMap.a` masking: preserve a subtle floor so matte cloth does not vanish completely.
        gloss_alpha = clamp(mix(0.35, 1.0, g.a) * base.a, 0.0, 1.0);
    }
#endif

    if ghost_ext.render_mode == 0u {
        // Offscreen Force Ghost capture target: diffuse RGB + `glossMap.a` mask in alpha.
        out.color = vec4<f32>(base.rgb, gloss_alpha);
        out.color = main_pass_post_lighting_processing(pbr_input, out.color);
        return out;
    }

    // Direct stealth translucency on main camera layer.
    let n = normalize(vertex_output.world_normal);
    let v = normalize(view.world_position - vertex_output.world_position.xyz);
    let ndv = clamp(abs(dot(n, v)), 0.0, 1.0);
    let rim = pow(1.0 - ndv, 1.8);
    let lum = dot(base.rgb, vec3<f32>(0.33, 0.34, 0.33));
    let spectral = ghost_ext.hue.rgb * (0.45 + 0.85 * lum + 0.9 * rim) * ghost_ext.hue.w;
    let blended = mix(base.rgb, spectral, clamp(ghost_ext.blend_control, 0.0, 1.0));
    let alpha = clamp(ghost_ext.transparency * (0.35 + 0.65 * rim), 0.05, 0.95) * gloss_alpha;

    out.color = vec4<f32>(blended, alpha);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
