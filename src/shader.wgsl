// This shader samples normalized image data, converts it to linear source RGB,
// and routes it through the CIE XYZ-derived matrix into linear scRGB. On the
// FP16 scRGB path, values greater than 1.0 can use display HDR headroom above
// the 80-nit SDR reference white. An SDR fallback may clamp them.

struct ColorUniform {
    // A vec4 keeps the Rust and WGSL uniform layouts at exactly 16 bytes.
    hdr_multiplier: vec4<f32>,
    // x selects linear/sRGB = 0, PQ = 1, or HLG = 2.
    eotf_type: vec4<f32>,
    // x selects the SDR transfer: sRGB = 0, Adobe RGB = 1, Rec.2020 = 2,
    // linear = 3, unknown passthrough = 4, or an ICC LUT = 5.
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

@group(1) @binding(2)
var transfer_lut: texture_2d<f32>;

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
    if transfer > 2.5 {
        return encoded;
    }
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

// SMPTE ST 2084 maps normalized code values to normalized 10,000-nit
// luminance. Multiplying by 125 converts that luminance to linear scRGB,
// whose SDR reference white is 80 nits.
fn eotf_pq(encoded: f32) -> f32 {
    let m1 = 2610.0 / 16384.0;
    let m2 = 2523.0 / 32.0;
    let c1 = 3424.0 / 4096.0;
    let c2 = 2413.0 / 128.0;
    let c3 = 2392.0 / 128.0;
    let powered = pow(max(encoded, 0.0), 1.0 / m2);
    let numerator = max(powered - c1, 0.0);
    let denominator = max(c2 - c3 * powered, 0.000001);
    return pow(numerator / denominator, 1.0 / m1) * 125.0;
}

// HLG is scene-referred rather than absolute. Its inverse OETF returns a
// relative linear value, so 1.0 remains the 80-nit scRGB reference white.
fn eotf_hlg(encoded: f32) -> f32 {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    if encoded <= 0.5 {
        return encoded * encoded / 3.0;
    }
    return (exp((encoded - c) / a) + b) / 12.0;
}

fn eotf_channel(encoded: f32, eotf_type: f32, source_transfer: f32) -> f32 {
    if eotf_type < 0.5 {
        return linearize_channel(encoded, source_transfer);
    }
    if eotf_type < 1.5 {
        return eotf_pq(encoded);
    }
    return eotf_hlg(encoded);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let sample = textureSample(image_texture, image_sampler, input.uv);
    var source_rgb: vec3<f32>;
    if color.eotf_type.x < 0.5 {
        if color.source_transfer.x > 4.5 {
            source_rgb = vec3<f32>(
                textureSample(transfer_lut, image_sampler, vec2<f32>(sample.r, 0.5)).r,
                textureSample(transfer_lut, image_sampler, vec2<f32>(sample.g, 0.5)).g,
                textureSample(transfer_lut, image_sampler, vec2<f32>(sample.b, 0.5)).b,
            );
        } else {
            source_rgb = vec3<f32>(
                eotf_channel(sample.r, color.eotf_type.x, color.source_transfer.x),
                eotf_channel(sample.g, color.eotf_type.x, color.source_transfer.x),
                eotf_channel(sample.b, color.eotf_type.x, color.source_transfer.x),
            );
        }
    } else {
        source_rgb = vec3<f32>(
            eotf_channel(sample.r, color.eotf_type.x, color.source_transfer.x),
            eotf_channel(sample.g, color.eotf_type.x, color.source_transfer.x),
            eotf_channel(sample.b, color.eotf_type.x, color.source_transfer.x),
        );
    }
    source_rgb *= color.hdr_multiplier.x;
    let scrgb_rgb = color.color_matrix * source_rgb;
    return vec4<f32>(scrgb_rgb, sample.a);
}