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
    // On a PQ surface, the nits output value 1.0 is sent as: the result is
    // encoded to BT.2100 PQ. 0 on other surfaces.
    pq_unit_nits: f32,
    _padding0: u32,
    _padding1: u32,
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

// Linear output values (BT.709 primaries) to BT.2100 PQ: BT.2020
// primaries, 1.0 sent as `unit_nits`, and the PQ curve over 0 to 10000 nits.
fn to_pq(linear: vec3<f32>, unit_nits: f32) -> vec3<f32> {
    // BT.709 to BT.2020, from ITU-R BT.2087. WGSL matrices are column-major.
    let to_bt2020 = mat3x3<f32>(
        vec3<f32>(0.627404, 0.069097, 0.016391),
        vec3<f32>(0.329283, 0.919540, 0.088013),
        vec3<f32>(0.043313, 0.011362, 0.895595),
    );
    let nits = max(to_bt2020 * linear, vec3<f32>(0.0)) * unit_nits;
    let y = pow(min(nits / 10000.0, vec3<f32>(1.0)), vec3<f32>(0.1593017578125));
    return pow((0.8359375 + 18.8515625 * y) / (1.0 + 18.6875 * y), vec3<f32>(78.84375));
}

// The pixel in linear output values: the images with the UI over them.
fn composited(pixel: vec2<i32>) -> vec3<f32> {
    let image = textureLoad(image_texture, pixel, 0).rgb;
    let ui_pixel = textureLoad(ui_texture, pixel, 0);
    if ui_pixel.a <= 0.0 {
        return image;
    }
    let light = srgb_eotf(ui_pixel.rgb / ui_pixel.a) * ui.brightness;
    let under = held(image, ui_pixel.a) * (1.0 - ui_pixel.a);
    return light * ui_pixel.a + under;
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let rgb = composited(vec2<i32>(position.xy));
    if ui.pq_unit_nits > 0.0 {
        return vec4<f32>(to_pq(rgb, ui.pq_unit_nits), 1.0);
    }
    return vec4<f32>(rgb, 1.0);
}
