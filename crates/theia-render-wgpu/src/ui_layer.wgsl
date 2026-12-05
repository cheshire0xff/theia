// Composites the UI over the images. egui draws into an 8-bit texture in
// sRGB-encoded values with premultiplied alpha, as it prefers; this pass
// decodes them to linear light at the UI's brightness and lays them over the
// images, which were drawn into a texture of their own.
//
// Under the UI the images are held to the UI's white. A pill or band that
// darkens an image to make its text readable leaves part of the image
// showing, and HDR highlights many times brighter than white would show
// through brighter than the text. Held to white, they show as they would in
// SDR, which is what the UI's tones were chosen for.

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

@group(0) @binding(2)
var image_texture: texture_2d<f32>;

// From this much cover up the image is held fully to white; below it, in
// proportion, so faint shadows and soft edges hold it only a little.
const FULL_COVER: f32 = 0.25;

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

// Image light under `cover` of UI, scaled down as a whole, keeping its hue,
// so that no channel is above white.
fn held(light: vec3<f32>, cover: f32) -> vec3<f32> {
    let peak = max(max(light.r, light.g), light.b);
    if cover <= 0.0 || peak <= ui.brightness {
        return light;
    }
    let at_white = light * (ui.brightness / peak);
    return mix(light, at_white, min(cover / FULL_COVER, 1.0));
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(position.xy);
    let image = textureLoad(image_texture, pixel, 0).rgb;
    let ui_pixel = textureLoad(ui_texture, pixel, 0);
    if ui_pixel.a <= 0.0 {
        return vec4<f32>(image, 1.0);
    }
    let light = srgb_eotf(ui_pixel.rgb / ui_pixel.a) * ui.brightness;
    let under = held(image, ui_pixel.a) * (1.0 - ui_pixel.a);
    return vec4<f32>(light * ui_pixel.a + under, 1.0);
}
