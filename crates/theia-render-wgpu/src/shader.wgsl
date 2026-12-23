// Draws one image into a rectangle of the target: decodes its samples to
// linear light, applies its gain map if it has one, converts them to linear
// scRGB with the gamut matrix, and scales them for the output surface. In
// SDR it then applies Theia's SDR look, or clips at SDR white. This mirrors
// `ColorDescription::display_with_gain` in theia-core, and a test checks
// that both agree. Filtering happens after decoding, in linear light.

// Transfer selectors. The Rust side uses the same values (see pipeline.rs).
const TRANSFER_SRGB: u32 = 0u;
const TRANSFER_GAMMA: u32 = 1u;
const TRANSFER_BT709: u32 = 2u;
const TRANSFER_LINEAR: u32 = 3u;
const TRANSFER_PQ: u32 = 4u;
const TRANSFER_HLG: u32 = 5u;
const TRANSFER_ICC: u32 = 6u;

// Both match theia-core's constants; a test checks them.
const HLG_SYSTEM_GAMMA: f32 = 1.2;
// PQ decodes to a fraction of 10,000 nits; scRGB's 1.0 is 80 nits.
const PQ_SCRGB_SCALE: f32 = 125.0;
// Theia's SDR look: Zonerama's fade toward white, and the mean below which
// a pixel is black. These match theia-core's too.
const SDR_LOOK_FADE_STRENGTH: f32 = 0.285;
const SDR_LOOK_FADE_START: f32 = 0.289;
const SDR_LOOK_FADE_EXPONENT: f32 = 0.903;
const SDR_LOOK_BLACK: f32 = 1e-9;

struct ImageUniform {
    // Source primaries to linear scRGB.
    to_scrgb: mat3x3<f32>,
    // The source primaries' contributions to luminance, for HLG. w unused.
    luminance_weights: vec4<f32>,
    transfer: u32,
    // The exponent for TRANSFER_GAMMA.
    gamma: f32,
    // Linear content to output surface values: SDR white, exposure and the
    // surface's own unit together.
    scale: f32,
    // SDR preview's limit in output values, or 0 for none.
    output_limit: f32,
    // Where the image goes, in normalized device coordinates: left, top,
    // right, bottom.
    placement: vec4<f32>,
    // Image texels per target pixel: above 1 the image is shrunk.
    texels_per_pixel: f32,
    // How much of the gain map applies; 0 for none, or no map.
    gain_weight: f32,
    // 1 when the gain map has one channel for all three.
    gain_one_channel: u32,
    // The share of the image's finished light to show: 1 for all of it.
    light: f32,
    // The gain map's numbers per channel (w unused): the gain in stops at
    // map values 0 and 1, one over its gamma, and the offsets.
    gain_min: vec4<f32>,
    gain_max: vec4<f32>,
    gain_inverse_gamma: vec4<f32>,
    gain_offset_base: vec4<f32>,
    gain_offset_alternate: vec4<f32>,
    // Theia's SDR look: the light that becomes white, in SDR white's units,
    // or 0 for none; one over the curve there; and SDR white in output
    // values. w unused.
    sdr_look: vec4<f32>,
    // Linear sRGB primaries to Rec. 2020 and back, for the look.
    look_to_rec2020: mat3x3<f32>,
    look_from_rec2020: mat3x3<f32>,
};

@group(0) @binding(0)
var<uniform> image: ImageUniform;

@group(1) @binding(0)
var image_texture: texture_2d<f32>;

@group(1) @binding(1)
var image_sampler: sampler;

// ICC tone curves, one row of RGBA texels.
@group(1) @binding(2)
var transfer_lut: texture_2d<f32>;

// The gain map as stored, or one unused texel.
@group(1) @binding(3)
var gain_map: texture_2d<f32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// A triangle strip of four corners spans the image's rectangle.
@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    let position = mix(image.placement.xy, image.placement.zw, corner);
    return VertexOutput(vec4<f32>(position, 0.0, 1.0), corner);
}

fn srgb_eotf(encoded: f32) -> f32 {
    let e = clamp(encoded, 0.0, 1.0);
    if e <= 0.04045 {
        return e / 12.92;
    }
    return pow((e + 0.055) / 1.055, 2.4);
}

fn bt709_inverse_oetf(encoded: f32) -> f32 {
    let alpha = 1.0992968;
    let beta = 0.01805397;
    let e = clamp(encoded, 0.0, 1.0);
    if e < beta * 4.5 {
        return e / 4.5;
    }
    return pow((e + alpha - 1.0) / alpha, 1.0 / 0.45);
}

// SMPTE ST 2084: a code value to a fraction of 10,000 nits.
fn pq_eotf(encoded: f32) -> f32 {
    let m1 = 2610.0 / 16384.0;
    let m2 = 2523.0 / 32.0;
    let c1 = 3424.0 / 4096.0;
    let c2 = 2413.0 / 128.0;
    let c3 = 2392.0 / 128.0;
    let powered = pow(clamp(encoded, 0.0, 1.0), 1.0 / m2);
    return pow(max(powered - c1, 0.0) / (c2 - c3 * powered), 1.0 / m1);
}

// The HLG signal to scene light, 0 to 1.
fn hlg_inverse_oetf(encoded: f32) -> f32 {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.5599107;
    let e = clamp(encoded, 0.0, 1.0);
    if e <= 0.5 {
        return e * e / 3.0;
    }
    return (exp((e - c) / a) + b) / 12.0;
}

// BT.2100 system gamma, then HLG reference white becomes 1.0 (SDR white).
fn hlg_to_relative(scene: vec3<f32>) -> vec3<f32> {
    let luminance = dot(scene, image.luminance_weights.xyz);
    if luminance <= 0.0 {
        return vec3<f32>(0.0);
    }
    let gain = pow(luminance, HLG_SYSTEM_GAMMA - 1.0);
    let reference_white = pow(hlg_inverse_oetf(0.75), HLG_SYSTEM_GAMMA);
    return scene * gain / reference_white;
}

// Entry i holds the value for encoded i / (size - 1), at texel center
// (i + 0.5) / size.
fn icc_lut(encoded: vec3<f32>) -> vec3<f32> {
    let size = f32(textureDimensions(transfer_lut).x);
    let u = (clamp(encoded, vec3<f32>(0.0), vec3<f32>(1.0)) * (size - 1.0) + 0.5) / size;
    return vec3<f32>(
        textureSampleLevel(transfer_lut, image_sampler, vec2<f32>(u.r, 0.5), 0.0).r,
        textureSampleLevel(transfer_lut, image_sampler, vec2<f32>(u.g, 0.5), 0.0).g,
        textureSampleLevel(transfer_lut, image_sampler, vec2<f32>(u.b, 0.5), 0.0).b,
    );
}

// Encoded values to linear light in the source primaries: scRGB units for
// absolute transfers, 1.0 = SDR white for relative ones.
fn decode(e: vec3<f32>) -> vec3<f32> {
    switch image.transfer {
        case TRANSFER_SRGB: {
            return vec3<f32>(srgb_eotf(e.r), srgb_eotf(e.g), srgb_eotf(e.b));
        }
        case TRANSFER_GAMMA: {
            return pow(clamp(e, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(image.gamma));
        }
        case TRANSFER_BT709: {
            return vec3<f32>(bt709_inverse_oetf(e.r), bt709_inverse_oetf(e.g), bt709_inverse_oetf(e.b));
        }
        case TRANSFER_PQ: {
            return vec3<f32>(pq_eotf(e.r), pq_eotf(e.g), pq_eotf(e.b)) * PQ_SCRGB_SCALE;
        }
        case TRANSFER_HLG: {
            return hlg_to_relative(
                vec3<f32>(hlg_inverse_oetf(e.r), hlg_inverse_oetf(e.g), hlg_inverse_oetf(e.b)),
            );
        }
        case TRANSFER_ICC: {
            return icc_lut(e);
        }
        default: {
            // TRANSFER_LINEAR
            return e;
        }
    }
}

// The gain map's part in a texel's light, at `uv` in the image. The map
// is often smaller; the linear filter blends its stored values, as the CPU
// does. This mirrors `GainMapParams::apply` in theia-core.
fn apply_gain(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let stored = textureSampleLevel(gain_map, image_sampler, uv, 0.0);
    var map = stored.rgb;
    if image.gain_one_channel != 0u {
        map = stored.rrr;
    }
    let share = pow(clamp(map, vec3<f32>(0.0), vec3<f32>(1.0)), image.gain_inverse_gamma.xyz);
    let stops = mix(image.gain_min.xyz, image.gain_max.xyz, share);
    // Light below 0, from a map value rounded below black's, is clipped.
    return max((base + image.gain_offset_base.xyz) * exp2(stops * image.gain_weight)
        - image.gain_offset_alternate.xyz, vec3<f32>(0.0));
}

// One texel in linear scRGB, with its alpha.
fn texel(position: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(image_texture));
    let at = clamp(position, vec2<i32>(0), size - vec2<i32>(1));
    let sample = textureLoad(image_texture, at, 0);
    var light = decode(sample.rgb);
    if image.gain_weight > 0.0 {
        light = apply_gain(light, (vec2<f32>(at) + vec2<f32>(0.5)) / vec2<f32>(size));
    }
    return vec4<f32>(image.to_scrgb * light, sample.a);
}

// A texel premultiplied by its alpha, for averaging.
fn weighted(position: vec2<i32>) -> vec4<f32> {
    let light = texel(position);
    return vec4<f32>(light.rgb * light.a, light.a);
}

// Undo the alpha weighting of an average.
fn unweighted(sum: vec4<f32>) -> vec4<f32> {
    if sum.a <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum.rgb / sum.a, sum.a);
}

// The image's light over one target pixel centered at `center`, in texels.
fn filtered(center: vec2<f32>) -> vec4<f32> {
    let footprint = image.texels_per_pixel;
    if footprint > 1.001 {
        // Shrunk: average a grid of texels across the pixel's footprint, up
        // to 8 by 8, as a box filter in linear light.
        let taps = i32(min(ceil(footprint), 8.0));
        let step = footprint / f32(taps);
        let start = center - vec2<f32>(footprint * 0.5) + vec2<f32>(step * 0.5);
        var sum = vec4<f32>(0.0);
        for (var y = 0; y < taps; y++) {
            for (var x = 0; x < taps; x++) {
                let at = start + vec2<f32>(f32(x), f32(y)) * step;
                sum += weighted(vec2<i32>(floor(at)));
            }
        }
        return unweighted(sum / f32(taps * taps));
    }
    if footprint < 0.999 && footprint > 0.5 {
        // Slightly enlarged: bilinear between the four nearest texels.
        let at = center - vec2<f32>(0.5);
        let base = vec2<i32>(floor(at));
        let t = fract(at);
        let top = mix(weighted(base), weighted(base + vec2<i32>(1, 0)), t.x);
        let bottom = mix(weighted(base + vec2<i32>(0, 1)), weighted(base + vec2<i32>(1, 1)), t.x);
        return unweighted(mix(top, bottom, t.y));
    }
    // At 1:1 and when enlarged twice or more, each texel stays a sharp square.
    return texel(vec2<i32>(floor(center)));
}

// John Hable's filmic curve with his Uncharted 2 constants, as mpv writes
// it: 0 at 0, rising ever slower.
fn hable(x: vec3<f32>) -> vec3<f32> {
    let top = x * (0.15 * x + 0.05) + 0.004;
    let bottom = x * (0.15 * x + 0.5) + 0.06;
    return top / bottom - 0.02 / 0.3;
}

// Theia's SDR look (FR-3.8): light in linear sRGB primaries, 1.0 = SDR
// white, to SDR, 0 to 1. Hable's curve, driven by mean RGB in Rec. 2020,
// brings the image's peak to white; bright colors then fade toward the curve
// on each channel, as SDR captures do. This mirrors `SdrLook::apply`.
fn sdr_look(light: vec3<f32>) -> vec3<f32> {
    let x = max(image.look_to_rec2020 * light, vec3<f32>(0.0));
    let mean = (x.r + x.g + x.b) / 3.0;
    let curve_scale = image.sdr_look.y;
    let ratio = hable(vec3<f32>(mean)).x * curve_scale / max(mean, SDR_LOOK_BLACK);
    let scaled = x * ratio;
    let brightest = max(max(scaled.r, scaled.g), scaled.b);
    let reach = clamp(SDR_LOOK_FADE_STRENGTH * (brightest - SDR_LOOK_FADE_START), 0.0, 1.0);
    // pow(0, y) is undefined in WGSL.
    var fade = 0.0;
    if reach > 0.0 {
        fade = pow(reach, SDR_LOOK_FADE_EXPONENT);
    }
    let alone = hable(x) * curve_scale;
    let mapped = clamp(scaled * (1.0 - fade) + alone * fade, vec3<f32>(0.0), vec3<f32>(1.0));
    return clamp(image.look_from_rec2020 * mapped, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let light = filtered(input.uv * vec2<f32>(textureDimensions(image_texture)));
    var rgb = light.rgb * image.scale;
    if image.sdr_look.x > 0.0 {
        let white = image.sdr_look.z;
        rgb = sdr_look(rgb / white) * white;
    } else if image.output_limit > 0.0 {
        rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(image.output_limit));
    }
    return vec4<f32>(rgb * image.light, light.a);
}
