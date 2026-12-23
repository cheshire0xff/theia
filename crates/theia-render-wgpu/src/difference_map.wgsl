// Draws a map of Difference in the compare view into a rectangle of the
// target: the picture in dim gray, with color where a copy differs from its
// original. This mirrors `map_light` in theia-core, and a test checks that
// both agree.

// A map pixel holds its difference on a log scale. Both match theia-core's
// constants; a test checks them.
const MAP_ONE: f32 = 64.0;
const MAP_DOUBLING: f32 = 32.0;

struct MapUniform {
    // Where the map goes, in normalized device coordinates: left, top,
    // right, bottom.
    placement: vec4<f32>,
    // Map pixels per target pixel: above 1 the map is shrunk.
    pixels_per_target: f32,
    // SDR white in output values: the colors' brightest.
    white: f32,
    // The sRGB codes of the grays for black and for the brightest light.
    grays: vec2<f32>,
    // The colored steps, from Slight to Very strong: linear light as a
    // share of SDR white, and the fourth power of the step's least
    // difference.
    steps: array<vec4<f32>, 4>,
};

@group(0) @binding(0)
var<uniform> map: MapUniform;

// A gray's level in red and a difference in green, or 0 in both where
// nothing is compared.
@group(0) @binding(1)
var map_pixels: texture_2d<u32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// A triangle strip of four corners spans the map's rectangle.
@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    let position = mix(map.placement.xy, map.placement.zw, corner);
    return VertexOutput(vec4<f32>(position, 0.0, 1.0), corner);
}

fn srgb_eotf(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        return encoded / 12.92;
    }
    return pow((encoded + 0.055) / 1.055, 2.4);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(map_pixels));
    let center = input.uv * vec2<f32>(size);
    // At 1:1 and when enlarged, each map pixel is a sharp square. Shrunk,
    // the target pixel takes in every map pixel it covers, by its area.
    let shrunk = map.pixels_per_target > 1.001;
    let low = center - vec2<f32>(0.5 * map.pixels_per_target);
    let high = center + vec2<f32>(0.5 * map.pixels_per_target);
    var first = vec2<i32>(floor(center));
    var last = first;
    if shrunk {
        first = vec2<i32>(floor(low));
        last = vec2<i32>(ceil(high)) - vec2<i32>(1);
    }
    first = max(first, vec2<i32>(0));
    last = min(last, size - vec2<i32>(1));

    var area = 0.0;
    var level = 0.0;
    var powers = 0.0;
    for (var y = first.y; y <= last.y; y++) {
        for (var x = first.x; x <= last.x; x++) {
            let pixel = textureLoad(map_pixels, vec2<i32>(x, y), 0).rg;
            if pixel.r == 0u {
                continue;
            }
            var covered = 1.0;
            if shrunk {
                let corner = vec2<f32>(f32(x), f32(y));
                let part = min(high, corner + vec2<f32>(1.0)) - max(low, corner);
                // Less is rounding, which a very strong pixel next to this
                // one would show.
                if min(part.x, part.y) < 0.01 {
                    continue;
                }
                covered = part.x * part.y;
            }
            area += covered;
            level += covered * (f32(pixel.r) - 1.0) / 254.0;
            powers += covered * exp2(4.0 * (f32(pixel.g) + 0.5 - MAP_ONE) / MAP_DOUBLING);
        }
    }
    if area == 0.0 {
        discard;
    }
    var color = vec3<f32>(srgb_eotf(mix(map.grays.x, map.grays.y, level / area)));
    for (var step = 0; step < 4; step++) {
        if powers / area >= map.steps[step].w {
            color = map.steps[step].rgb;
        }
    }
    return vec4<f32>(color * map.white, 1.0);
}
