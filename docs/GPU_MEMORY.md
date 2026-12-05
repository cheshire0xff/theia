# GPU Uniform Memory

## The CPU/GPU layout is a contract

A `wgpu` uniform buffer is a byte array that the shader reads according to its
WGSL struct declaration. The Rust struct that fills it must therefore match
WGSL's field offsets, alignment and matrix column strides exactly. Rust's
`#[repr(C)]` keeps the declared field order, and `bytemuck` lets the struct be
viewed as raw bytes for `Queue::write_buffer`.

The layout is not written down here. A test parses the shader with `naga`, the
WGSL compiler that `wgpu` uses, and compares every member offset and the struct
size with the Rust side. A second test checks that the shader's transfer
selector constants match the Rust values.

## Alignment rules

| WGSL type | Alignment | Size in a uniform |
| --- | ---: | ---: |
| `f32`, `u32` | 4 bytes | 4 bytes |
| `vec2<f32>` | 8 bytes | 8 bytes |
| `vec3<f32>` | 16 bytes | 12 bytes, but a 16-byte stride in arrays and matrices |
| `vec4<f32>` | 16 bytes | 16 bytes |
| `mat3x3<f32>` | 16 bytes | 3 columns x 16 = 48 bytes |

A struct's size is rounded up to its largest member alignment, so a uniform
that ends with scalars may need explicit padding fields to make both sides the
same size.

## Matrices are padded columns

The CPU color engine keeps matrices as readable row-major values:

```text
[ m00  m01  m02 ]
[ m10  m11  m12 ]
[ m20  m21  m22 ]
```

WGSL matrices are column-major, and each `vec3` column of a `mat3x3<f32>`
occupies 16 bytes. The upload form is therefore three padded columns:

```text
[ m00, m10, m20, 0.0,    // column 0
  m01, m11, m21, 0.0,    // column 1
  m02, m12, m22, 0.0 ]   // column 2
```

Sending nine tightly packed floats would start column 1 at byte 12 instead of
byte 16, and WGSL would read the wrong values for every column after the
first.

## Updating without rebuilding

The uniform buffer is created once with `UNIFORM | COPY_DST`. `COPY_DST` lets
`Queue::write_buffer` replace its bytes without rebuilding the bind group or
the render pipeline, so brightness sliders and color overrides apply in the
next frame. A new image creates a new texture and bind group; the pipeline
stays.

## Practical pitfalls

### Upload encoded samples, never linear ones

Image textures hold the file's encoded samples at their native depth, and the
shader decodes them. The textures use plain normalized or float formats, not
sRGB formats: an sRGB texture format would make the hardware decode the curve
a second time.

### Look-up tables need texel centers

A one-row lookup texture of N entries stores entry i at the texel center
(i + 0.5) / N. Sampling it at the raw encoded value would shift every lookup
by up to half a texel; the coordinate must be mapped to the centers first.

### A smaller texture needs the big one's texel centers

A gain map is often a quarter of the image's size. The shader reads it at
the image texel's center, (x + 0.5) / width, with linear filtering, and the
CPU reference interpolates the same way. Reading it at the fragment's own
position would change the gain inside one image pixel when zoomed in, and
the GPU would no longer match the inspector.

### A uniform value is not a display measurement

The shader writes linear scRGB, where values above 1.0 are HDR headroom. An
SDR surface clips them, and the display's own processing decides what the
brightest values finally look like.

### Large data belongs elsewhere

A uniform suits a few constants. Complete images, tables and readback results
belong in textures or storage buffers, with their own layout rules.
