// This shader converts linear source RGB through CIE XYZ-derived matrix data
// into linear scRGB before writing to the selected surface. On the FP16 scRGB
// path, values greater than 1.0 can use display HDR headroom above the 80-nit
// SDR reference white. An SDR fallback may clamp them.

struct ColorUniform {
    // A vec4 keeps the Rust and WGSL uniform layouts at exactly 16 bytes.
    hdr_multiplier: vec4<f32>,
    // WGSL gives each mat3x3 column a 16-byte stride, matching the three
    // padded vec4 columns in the Rust [f32; 12] payload.
    color_matrix: mat3x3<f32>,
};

@group(0) @binding(0)
var<uniform> color: ColorUniform;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    // Interpolated normalized device-coordinate x tells the fragment shader
    // which half of the viewport it is drawing.
    @location(0) ndc_x: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    // A single oversized triangle covers the viewport. This avoids a vertex
    // buffer for a test visual that has no mesh data.
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );

    let position = positions[vertex_index];
    return VertexOutput(
        vec4<f32>(position, 0.0, 1.0),
        position.x,
    );
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // 1.0 is the linear SDR reference level. The left half remains fixed so
    // the right half can be compared against it on the same surface.
    let sdr_white = vec4<f32>(1.0, 1.0, 1.0, 1.0);

    if input.ndc_x < 0.0 {
        return sdr_white;
    }

    // This saturated test color stands in for a linear source image sample.
    // The selected profile matrix converts it to the linear scRGB primaries.
    let source_rgb = vec3<f32>(1.0, 0.35, 0.1) * color.hdr_multiplier.x;
    let scrgb_rgb = color.color_matrix * source_rgb;
    return vec4<f32>(scrgb_rgb, 1.0);
}