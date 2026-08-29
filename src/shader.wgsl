// This shader writes linear extended-sRGB values directly to the selected
// surface. On the FP16 scRGB path, values greater than 1.0 can use display HDR
// headroom above the 80-nit SDR reference white. An SDR fallback may clamp them.

struct HdrUniform {
    // A vec4 keeps the Rust and WGSL uniform layouts at exactly 16 bytes.
    hdr_multiplier: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> hdr: HdrUniform;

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

    // 3.0, 5.0, or 10.0 are deliberately above reference white. On a display
    // configured for ExtendedSrgbLinear, these values exercise HDR headroom.
    return vec4<f32>(sdr_white.rgb * hdr.hdr_multiplier.x, 1.0);
}