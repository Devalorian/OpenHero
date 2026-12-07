#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var lut_a: texture_3d<f32>;
@group(0) @binding(3) var lut_b: texture_3d<f32>;
@group(0) @binding(4) var lut_sampler: sampler;

struct ColorCubeParams {
    blend: f32,
    strength: f32,
    colorblind_mode: u32,
    colorblind_strength: f32,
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

fn apply_colorblind(rgb: vec3<f32>, mode: u32, strength: f32) -> vec3<f32> {
    if mode == 0u || strength <= 0.001 {
        return rgb;
    }
    // LMS Daltonization compensation for Protanopia (1), Deuteranopia (2), and Tritanopia (3).
    let l = 17.8824 * rgb.r + 43.5161 * rgb.g + 4.11935 * rgb.b;
    let m = 3.45565 * rgb.r + 27.1554 * rgb.g + 3.86714 * rgb.b;
    let s = 0.0299566 * rgb.r + 0.184309 * rgb.g + 1.46709 * rgb.b;
    var sim_l = l;
    var sim_m = m;
    var sim_s = s;
    if mode == 1u {
        sim_l = 2.02344 * m - 2.52581 * s;
    } else if mode == 2u {
        sim_m = 0.494207 * l + 1.24827 * s;
    } else {
        sim_s = -0.395913 * l + 0.801109 * m;
    }
    let sim_r = 0.0809444479 * sim_l - 0.130504409 * sim_m + 0.116721066 * sim_s;
    let sim_g = -0.0102485335 * sim_l + 0.0540193266 * sim_m - 0.113614708 * sim_s;
    let sim_b = -0.000365296938 * sim_l - 0.00412161469 * sim_m + 0.693511405 * sim_s;
    let err = rgb - vec3<f32>(sim_r, sim_g, sim_b);
    let comp = vec3<f32>(
        0.0,
        err.r * 0.7 + err.g,
        err.r * 0.7 + err.b,
    );
    let corrected = clamp(rgb + comp, vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(rgb, corrected, clamp(strength, 0.0, 1.0));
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
    let final_srgb = apply_colorblind(out_srgb, params.colorblind_mode, params.colorblind_strength);
    return vec4<f32>(srgb_to_linear(final_srgb), src.a);
}
