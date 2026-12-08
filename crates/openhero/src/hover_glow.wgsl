// SWTOR's hover glow: a thin rim just outside the hovered body's silhouette,
// from the mask its camera drew (`hover_glow.rs`).
#import bevy_ui::ui_vertex_output::UiVertexOutput

@group(1) @binding(0) var mask: texture_2d<f32>;
@group(1) @binding(1) var mask_sampler: sampler;
@group(1) @binding(2) var<uniform> color: vec4<f32>;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(mask));
    let here = textureSample(mask, mask_sampler, in.uv).a;
    var near = 0.0;
    for (var i = 0; i < 12; i = i + 1) {
        let a = f32(i) * 0.5235988;
        let o = vec2<f32>(cos(a), sin(a)) * texel;
        near = max(near, textureSample(mask, mask_sampler, in.uv + o * 1.5).a);
        near = max(near, 0.5 * textureSample(mask, mask_sampler, in.uv + o * 3.0).a);
    }
    let rim = clamp(near - here, 0.0, 1.0);
    return vec4<f32>(color.rgb, color.a * rim);
}
