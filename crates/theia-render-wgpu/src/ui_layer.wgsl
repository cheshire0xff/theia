// Composites the UI over the image. egui draws into an 8-bit texture in
// sRGB-encoded values with premultiplied alpha, as it prefers; this pass
// decodes them to linear light at the UI's brightness and blends them over
// the target.

struct UiUniform {
    // Linear UI values to output surface values: SDR white in scRGB units on
    // an HDR surface, 1 on an SDR one.
    brightness: f32,
    _padding0: u32,
    _padding1: u32,
    _padding2: u32,
};

@group(0) @binding(0)
var<uniform> ui: UiUniform;

@group(0) @binding(1)
var ui_texture: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle covers the target.
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(positions[vertex_index], 0.0, 1.0);
}

fn srgb_eotf(encoded: vec3<f32>) -> vec3<f32> {
    let e = clamp(encoded, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = e / 12.92;
    let high = pow((e + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, e <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let ui_pixel = textureLoad(ui_texture, vec2<i32>(position.xy), 0);
    if ui_pixel.a <= 0.0 {
        return vec4<f32>(0.0);
    }
    let light = srgb_eotf(ui_pixel.rgb / ui_pixel.a) * ui.brightness;
    return vec4<f32>(light * ui_pixel.a, ui_pixel.a);
}
