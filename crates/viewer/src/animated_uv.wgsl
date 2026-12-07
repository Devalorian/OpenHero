// SWTOR's layered `AnimatedUV` effects (light fogs, god rays, starry skies),
// following the game's own pixel shader (`AnimatedUV`, ps_3_0, disassembled
// from `swtor/retailclient/shaders/shaders.bin`):
//
//   c      = diffuse(uv0) * animTexTint0
//   c.rgb  = c.rgb * diffuseFlatColorProp + (layer1(uv1).rgb - 0.5) * animTexTint1 * 0.5
//   c.rgb  = lerp(c.rgb, animTexTint2.rgb * layer2(uv2).rgb, layer2.a * animTexTint2.a)
//   hue    = lerp(animFresnelHue0, animFresnelHue1, fresnel((N.V)^2).r)
//   colour = c.rgb * hue.rgb, alpha = c.a * hue.a
//   screen += colour * bloomMaterialParams.x, bloom += colour * bloomMaterialParams.y
//
// The game works in gamma space on the values as stored (layer 1 is centred
// on a mid grey, the colours are used as written), so this does too, and
// turns the result linear at the end. Its second target is its bloom
// buffer, blurred and added over the frame: a light's fog (`0, 2`) shows
// only there. Here both go to the frame, the bloom share weighted by
// BLOOM_SHARE; the camera's bloom and depth of field soften it.
//
// Its distance fog and alpha test are left out.

#import bevy_pbr::{
    pbr_bindings::{base_color_texture, base_color_sampler},
    forward_io::FragmentOutput,
    pbr_functions::calculate_view,
    mesh_view_bindings::{globals, view},
    mesh_functions,
    view_transformations::position_world_to_clip,
}

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
#ifdef AUV_NORMAL
    @location(1) normal: vec3<f32>,
#endif
#ifdef AUV_UV0
    @location(2) uv0: vec2<f32>,
#endif
#ifdef AUV_UV1
    @location(3) uv1: vec2<f32>,
#endif
#ifdef AUV_UV2
    @location(4) uv2: vec2<f32>,
#endif
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv0: vec2<f32>,
    @location(3) uv1: vec2<f32>,
    @location(4) uv2: vec2<f32>,
}

// The game's vertex shader hands each layer its own UV set: the diffuse the
// first, layer 1 the second, layer 2 the third. A set the mesh lacks is the
// first.
@vertex
fn vertex(v: Vertex) -> Varyings {
    var out: Varyings;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(v.position, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
#ifdef AUV_NORMAL
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, v.instance_index);
#endif
    out.uv0 = vec2<f32>(0.5, 0.5);
#ifdef AUV_UV0
    out.uv0 = v.uv0;
#endif
    out.uv1 = out.uv0;
    out.uv2 = out.uv0;
#ifdef AUV_UV1
    out.uv1 = v.uv1;
#endif
#ifdef AUV_UV2
    out.uv2 = v.uv2;
#endif
    return out;
}

struct AnimatedUvUniform {
    tint0: vec4<f32>,
    tint1: vec4<f32>,
    tint2: vec4<f32>,
    hue0: vec4<f32>,
    hue1: vec4<f32>,
    flat_colour: vec4<f32>,
    scroll01: vec4<f32>,
    scroll2: vec4<f32>,
    bloom: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> layers: AnimatedUvUniform;
@group(#{MATERIAL_BIND_GROUP}) @binding(101)
var layer1_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(102)
var layer1_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(103)
var layer2_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(104)
var layer2_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(105)
var fresnel_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(106)
var fresnel_sampler: sampler;

// How much the colour is weighted by its alpha when added.
const ALPHA_WEIGHT: f32 = 1.0;

// How much of the game's bloom target lands on the frame. Measured against
// the game: with 10, the Allegiance page's blue smoke has the brightness of
// a screenshot of SWTOR's, blue channel in linear light within about 20%
// over three patches (ratios 1.12, 1.04, 0.79).
const BLOOM_SHARE: f32 = 10.0;

@fragment
fn fragment(
    in: Varyings,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let t = globals.time;
    // The diffuse map is an sRGB image, decoded as it is sampled: back to
    // the stored values.
    let d = textureSample(base_color_texture, base_color_sampler, in.uv0 + fract(layers.scroll01.xy * t));
    let one = textureSample(layer1_texture, layer1_sampler, in.uv1 + fract(layers.scroll01.zw * t));
    let two = textureSample(layer2_texture, layer2_sampler, in.uv2 + fract(layers.scroll2.xy * t));

    let c = vec4<f32>(pow(d.rgb, vec3<f32>(1.0 / 2.2)), d.a) * layers.tint0;
    var rgb = c.rgb * layers.flat_colour.rgb + (one.rgb - 0.5) * layers.tint1.x * 0.5;
    rgb = mix(rgb, layers.tint2.rgb * two.rgb, two.a * layers.tint2.a);

    let is_ortho = view.clip_from_view[3].w == 1.0;
    let v = calculate_view(in.world_position, is_ortho);
    let facing = dot(normalize(in.world_normal), v);
    let ramp = textureSample(fresnel_texture, fresnel_sampler, vec2<f32>(facing * facing, 0.5)).r
        * layers.scroll2.z;
    let hue = mix(layers.hue0, layers.hue1, ramp);

    let colour = max(rgb * hue.rgb, vec3<f32>(0.0));
    let alpha = clamp(c.a * hue.a, 0.0, 1.0);
    let weight = layers.bloom.x + layers.bloom.y * BLOOM_SHARE;

    var out: FragmentOutput;
    // Added to what is behind, by its alpha.
    out.color = vec4<f32>(pow(colour, vec3<f32>(2.2)) * mix(1.0, alpha, ALPHA_WEIGHT) * weight, 0.0);
    return out;
}
