// This shader samples normalized image data, converts it to linear source RGB,
// and routes it through the CIE XYZ-derived matrix into linear scRGB. On the
// FP16 scRGB path, values greater than 1.0 can use display HDR headroom above
// the 80-nit SDR reference white. An SDR fallback may clamp them.

struct ColorUniform {
    // A vec4 keeps the Rust and WGSL uniform layouts at exactly 16 bytes.
    hdr_multiplier: vec4<f32>,
    // x selects sRGB/P3 = 0, Adobe RGB = 1, or Rec.2020 = 2.
    source_transfer: vec4<f32>,
    // WGSL gives each mat3x3 column a 16-byte stride, matching the three
    // padded vec4 columns in the Rust [f32; 12] payload.
    color_matrix: mat3x3<f32>,
};

@group(0) @binding(0)
var<uniform> color: ColorUniform;

@group(1) @binding(0)
var image_texture: texture_2d<f32>;

@group(1) @binding(1)
var image_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    // Interpolated normalized device-coordinate x tells the fragment shader
    // where the sampled image is being drawn.
    @location(0) ndc_x: f32,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    // A single oversized triangle covers the viewport. The corresponding UV
    // triangle keeps texture coordinates normalized over the visible region.
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );

    let position = positions[vertex_index];
    let uv = vec2<f32>(
        (position.x + 1.0) * 0.5,
        (1.0 - position.y) * 0.5,
    );
    return VertexOutput(
        vec4<f32>(position, 0.0, 1.0),
        position.x,
        uv,
    );
}

fn linearize_srgb(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        return encoded / 12.92;
    }
    return pow((encoded + 0.055) / 1.055, 2.4);
}

fn linearize_channel(encoded: f32, transfer: f32) -> f32 {
    if transfer < 0.5 {
        return linearize_srgb(encoded);
    }
    if transfer < 1.5 {
        return pow(encoded, 563.0 / 256.0);
    }

    // ITU-R BT.2020 inverse OETF constants.
    let alpha = 1.09929682680944;
    let beta = 0.018053968510807;
    if encoded < beta * 4.5 {
        return encoded / 4.5;
    }
    return pow((encoded + alpha - 1.0) / alpha, 1.0 / 0.45);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let sample = textureSample(image_texture, image_sampler, input.uv);
    let source_rgb = vec3<f32>(
        linearize_channel(sample.r, color.source_transfer.x),
        linearize_channel(sample.g, color.source_transfer.x),
        linearize_channel(sample.b, color.source_transfer.x),
    ) * color.hdr_multiplier.x;
    let scrgb_rgb = color.color_matrix * source_rgb;
    return vec4<f32>(scrgb_rgb, sample.a);
}