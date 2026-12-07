// Extended particle shader for OpenHero FX billboards.
//
// Matches the retail Particle / ParticleHue / ParticleLit* / ParticleSecondTexture contracts:
// - Alpha and luminance discard thresholds (1/128 = 0.0078125)
// - Depth-buffer soft particle fading with far-distance fade-out (150m to 190m)
// - Optional 3-stop GPU hue ramp using (0.33, 0.34, 0.33) luminance weights
// - Optional lit-particle directional shading (`ParticleLit*`)
// - Bloom intensity multiplier
// - Second mask texture supporting both multiply masking and alpha-erosion dissolve
// - Radial blur feathering, volumetric hemisphere normal curvature, and Fresnel reflection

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
    // 0 = none, 1 = multiply mask, 2 = alpha-erosion dissolve (`mask.r < erode_threshold`)
    has_mask: u32,
    tex2_atlassed: u32,
    mask_uv_scale: vec2<f32>,
    mask_uv_offset: vec2<f32>,
    // Optional 3-stop GPU hue ramp (RGB in .xyz, luminance stop position in .w).
    hue0: vec4<f32>,
    hue1: vec4<f32>,
    hue2: vec4<f32>,
    use_hue_ramp: u32,
    bloom_gain: f32,
    erode_threshold: f32,
    lit_intensity: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> soft_ext: SoftParticleUniform;

@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var mask_texture: texture_2d<f32>;

@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var mask_sampler: sampler;

fn eval_particle_hue(rgb: vec3<f32>) -> vec3<f32> {
    let lum = rgb.r * 0.33 + rgb.g * 0.34 + rgb.b * 0.33;
    let span0 = max(soft_ext.hue1.w - soft_ext.hue0.w, 0.0001);
    let span1 = max(soft_ext.hue2.w - soft_ext.hue1.w, 0.0001);
    let t0 = clamp((lum - soft_ext.hue0.w) / span0, 0.0, 1.0);
    let t1 = clamp((lum - soft_ext.hue1.w) / span1, 0.0, 1.0);
    let low = mix(soft_ext.hue0.rgb, soft_ext.hue1.rgb, t0);
    return mix(low, soft_ext.hue2.rgb, t1);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    var out: FragmentOutput;
    out.color = pbr_input.material.base_color;

    // GPU second mask texture sampling (multiply mask or alpha-erosion dissolve).
    if soft_ext.has_mask != 0u {
        let mask_uv = select(
            vertex_output.uv,
            vertex_output.uv * soft_ext.mask_uv_scale + soft_ext.mask_uv_offset,
            soft_ext.tex2_atlassed != 0u,
        );
        let m = textureSample(mask_texture, mask_sampler, mask_uv);
        if soft_ext.has_mask == 2u {
            if m.r < soft_ext.erode_threshold {
                discard;
            }
        } else {
            let mask_val = clamp(max(m.a, max(m.r, max(m.g, m.b))), 0.0, 1.0);
            if soft_ext.is_additive != 0u {
                out.color = vec4<f32>(out.color.rgb * mask_val, out.color.a * mask_val);
            } else {
                out.color.a *= mask_val;
            }
        }
    }

    // Optional GPU 3-stop hue ramp (`ParticleHue` / `ParticleSecondTexture` / `ParticleLitHue`).
    if soft_ext.use_hue_ramp != 0u {
        let ramped = eval_particle_hue(out.color.rgb);
        out.color = vec4<f32>(ramped, out.color.a);
    }

    // Standard Particle alpha and luminance discard (1/128 = 0.0078125).
    if out.color.a < 0.0078125 {
        discard;
    }
    let luma = out.color.r * 0.299 + out.color.g * 0.587 + out.color.b * 0.114;
    if soft_ext.is_additive != 0u && luma < 0.0078125 {
        discard;
    }

    // Lit-particle directional hemisphere lighting (`ParticleLit` / `ParticleLitHue`).
    if soft_ext.lit_intensity > 0.001 {
        let n = normalize(vertex_output.world_normal);
        let sun_dir = normalize(vec3<f32>(0.35, 0.85, 0.40));
        let ndl = clamp(dot(n, sun_dir) * 0.5 + 0.5, 0.25, 1.25);
        out.color = vec4<f32>(out.color.rgb * mix(1.0, ndl * soft_ext.lit_intensity, 0.75), out.color.a);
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

    // Bloom material multiplier.
    out.color = vec4<f32>(out.color.rgb * max(soft_ext.bloom_gain, 0.01), out.color.a);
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
        let soft_fade = pow(raw_fade, max(soft_ext.sharpness, 0.05));
        // Beyond 150m to 190m from camera, blend soft-particle attenuation back to 1.0.
        let view_dist = abs(frag_z);
        let far_relax = clamp((view_dist - 150.0) * 0.025, 0.0, 1.0);
        let fade = mix(soft_fade, 1.0, far_relax);
        if soft_ext.is_additive != 0u {
            out.color = vec4<f32>(out.color.rgb * fade, out.color.a * fade);
        } else {
            out.color.a *= fade;
        }
    }
#endif

    return out;
}
