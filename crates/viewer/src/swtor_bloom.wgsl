// SWTOR 3-tier BloomBlurPass + BloomComposite post-processing shader.
//
// Implements the exact 7-tap separable blur and 3-tier composite kernels
// (4-tap box tier 1, 7-tap cross tier 2, 12-tap wide Gaussian tier 3)
// documented in `docs/SHADER-LIGHTING-MATH-SPEC.md` §6.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct BloomPassUniform {
    // x = texel_step.x, y = texel_step.y, z = cutoff, w = intensity
    step_and_cutoff: vec4<f32>,
    // xyz = layer0/1/2 weights (defaults 0.4, 0.7, 1.0), w = unused
    layer_weights: vec4<f32>,
    // xy = tier1 inv size, zw = tier2 inv size
    tier12_inv: vec4<f32>,
    // xy = tier3 inv size, zw = unused
    tier3_inv: vec4<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> params: BloomPassUniform;

// Additional bindings used only by the final `fs_composite` pipeline layout.
@group(0) @binding(3) var tier1_tex: texture_2d<f32>;
@group(0) @binding(4) var tier2_tex: texture_2d<f32>;
@group(0) @binding(5) var tier3_tex: texture_2d<f32>;

fn luma_rec601(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

/// Extracts bright specular and HDR emissive energy into the 1/4-res tier-1 buffer.
@fragment
fn fs_extract(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let step = params.step_and_cutoff.xy;
    let cutoff = params.step_and_cutoff.z;

    // 4-tap box downsample from full-res scene to avoid single-pixel shimmer.
    let c0 = textureSampleLevel(src_tex, linear_sampler, in.uv + vec2<f32>(-step.x, -step.y), 0.0).rgb;
    let c1 = textureSampleLevel(src_tex, linear_sampler, in.uv + vec2<f32>( step.x, -step.y), 0.0).rgb;
    let c2 = textureSampleLevel(src_tex, linear_sampler, in.uv + vec2<f32>(-step.x,  step.y), 0.0).rgb;
    let c3 = textureSampleLevel(src_tex, linear_sampler, in.uv + vec2<f32>( step.x,  step.y), 0.0).rgb;
    let avg = max((c0 + c1 + c2 + c3) * 0.25, vec3<f32>(0.0));

    // Preserve full HDR emissive energy above 1.0 (lightsabers, consoles, VFX)
    // and softly extract specular/sky highlights above `cutoff`.
    let hdr_excess = max(avg - vec3<f32>(1.0), vec3<f32>(0.0));
    let ldr = min(avg, vec3<f32>(1.0));
    let luma = luma_rec601(ldr);
    let soft = smoothstep(cutoff, cutoff + 0.35, luma);
    let spec_bloom = ldr * soft * 0.35;

    return vec4<f32>(hdr_excess + spec_bloom, 1.0);
}

/// SWTOR `BloomBlurPass`: 7-tap separable weighted blur along `step_and_cutoff.xy`.
@fragment
fn fs_blur(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let step = params.step_and_cutoff.xy;
    var acc = textureSampleLevel(src_tex, linear_sampler, in.uv - step * 3.0, 0.0).rgb * 0.035714;
    acc = acc + textureSampleLevel(src_tex, linear_sampler, in.uv - step * 2.0, 0.0).rgb * 0.107142;
    acc = acc + textureSampleLevel(src_tex, linear_sampler, in.uv - step * 1.0, 0.0).rgb * 0.214286;
    acc = acc + textureSampleLevel(src_tex, linear_sampler, in.uv,              0.0).rgb * 0.285716;
    acc = acc + textureSampleLevel(src_tex, linear_sampler, in.uv + step * 1.0, 0.0).rgb * 0.214286;
    acc = acc + textureSampleLevel(src_tex, linear_sampler, in.uv + step * 2.0, 0.0).rgb * 0.107142;
    acc = acc + textureSampleLevel(src_tex, linear_sampler, in.uv + step * 3.0, 0.0).rgb * 0.035714;
    return vec4<f32>(acc, 1.0);
}

/// SWTOR `BloomComposite`: combines main scene with the 3 bloom tiers using
/// the exact 4-tap, 7-tap, and 12-tap filter weights from `BloomComposite`.
@fragment
fn fs_composite(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let scene = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0);
    let intensity = params.step_and_cutoff.w;
    let w0 = params.layer_weights.x * intensity;
    let w1 = params.layer_weights.y * intensity;
    let w2 = params.layer_weights.z * intensity;

    // Tier 1: 4-tap box average (0.25 x 4).
    let d1 = params.tier12_inv.xy * 0.5;
    let t1 = (
        textureSampleLevel(tier1_tex, linear_sampler, in.uv + vec2<f32>(-d1.x, -d1.y), 0.0).rgb
        + textureSampleLevel(tier1_tex, linear_sampler, in.uv + vec2<f32>( d1.x, -d1.y), 0.0).rgb
        + textureSampleLevel(tier1_tex, linear_sampler, in.uv + vec2<f32>(-d1.x,  d1.y), 0.0).rgb
        + textureSampleLevel(tier1_tex, linear_sampler, in.uv + vec2<f32>( d1.x,  d1.y), 0.0).rgb
    ) * 0.25;

    // Tier 2: 7-tap weighted kernel [0.30, 0.15, 0.15, 0.10, 0.10, 0.10, 0.10].
    let d2 = params.tier12_inv.zw;
    var t2 = textureSampleLevel(tier2_tex, linear_sampler, in.uv, 0.0).rgb * 0.30;
    t2 = t2 + textureSampleLevel(tier2_tex, linear_sampler, in.uv + vec2<f32>(-d2.x,  0.0),  0.0).rgb * 0.15;
    t2 = t2 + textureSampleLevel(tier2_tex, linear_sampler, in.uv + vec2<f32>( d2.x,  0.0),  0.0).rgb * 0.15;
    t2 = t2 + textureSampleLevel(tier2_tex, linear_sampler, in.uv + vec2<f32>( 0.0,  -d2.y), 0.0).rgb * 0.10;
    t2 = t2 + textureSampleLevel(tier2_tex, linear_sampler, in.uv + vec2<f32>( 0.0,   d2.y), 0.0).rgb * 0.10;
    t2 = t2 + textureSampleLevel(tier2_tex, linear_sampler, in.uv + vec2<f32>(-d2.x, -d2.y), 0.0).rgb * 0.10;
    t2 = t2 + textureSampleLevel(tier2_tex, linear_sampler, in.uv + vec2<f32>( d2.x,  d2.y), 0.0).rgb * 0.10;

    // Tier 3: 12-tap wide Gaussian [0.035714, 0.035714, 0.107142, 0.178574, 0.107142, 0.035714] x 2.
    let d3 = params.tier3_inv.xy;
    let dy = d3.y * 0.75;
    var t3 = vec3<f32>(0.0);
    for (var row: i32 = 0; row < 2; row = row + 1) {
        let oy = select(-dy, dy, row == 1);
        t3 = t3 + textureSampleLevel(tier3_tex, linear_sampler, in.uv + vec2<f32>(-2.5 * d3.x, oy), 0.0).rgb * 0.035714;
        t3 = t3 + textureSampleLevel(tier3_tex, linear_sampler, in.uv + vec2<f32>(-1.5 * d3.x, oy), 0.0).rgb * 0.035714;
        t3 = t3 + textureSampleLevel(tier3_tex, linear_sampler, in.uv + vec2<f32>(-0.75 * d3.x, oy), 0.0).rgb * 0.107142;
        t3 = t3 + textureSampleLevel(tier3_tex, linear_sampler, in.uv + vec2<f32>( 0.0,         oy), 0.0).rgb * 0.178574;
        t3 = t3 + textureSampleLevel(tier3_tex, linear_sampler, in.uv + vec2<f32>( 0.75 * d3.x, oy), 0.0).rgb * 0.107142;
        t3 = t3 + textureSampleLevel(tier3_tex, linear_sampler, in.uv + vec2<f32>( 1.5 * d3.x, oy), 0.0).rgb * 0.035714;
    }

    let bloom = t1 * w0 + t2 * w1 + t3 * w2;
    return vec4<f32>(scene.rgb + bloom, scene.a);
}
