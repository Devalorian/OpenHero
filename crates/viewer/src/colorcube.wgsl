#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var lut_a: texture_3d<f32>;
@group(0) @binding(3) var lut_b: texture_3d<f32>;
@group(0) @binding(4) var lut_sampler: sampler;

struct ColorCubeParams {
    blend: f32,
    strength: f32,
    _pad0: f32,
    _pad1: f32,
}

@group(0) @binding(5) var<uniform> params: ColorCubeParams;

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
}

fn sample_lut(lut: texture_3d<f32>, srgb: vec3<f32>) -> vec3<f32> {
    let dims = vec3<f32>(textureDimensions(lut));
    let scale = (dims - vec3<f32>(1.0)) / dims;
    let offset = vec3<f32>(0.5) / dims;
    return textureSample(lut, lut_sampler, srgb * scale + offset).rgb;
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let src = textureSample(screen_texture, screen_sampler, in.uv);
    let srgb = linear_to_srgb(src.rgb);
    let blend = clamp(params.blend, 0.0, 1.0);
    var graded: vec3<f32>;
    if blend <= 0.001 {
        graded = sample_lut(lut_a, srgb);
    } else if blend >= 0.999 {
        graded = sample_lut(lut_b, srgb);
    } else {
        let graded_a = sample_lut(lut_a, srgb);
        let graded_b = sample_lut(lut_b, srgb);
        graded = mix(graded_a, graded_b, blend);
    }
    let out_srgb = mix(srgb, graded, clamp(params.strength, 0.0, 1.0));
    return vec4<f32>(srgb_to_linear(out_srgb), src.a);
}
