# GPU Uniform Memory

## The CPU/GPU layout is a contract

A `wgpu` uniform buffer is a byte array interpreted according to the WGSL
structure declared by the shader. Rust's field order and byte representation
must therefore match WGSL's field offsets, alignment, and matrix column
strides.

The current uniform is declared in Rust as:

```rust
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ColorUniform {
    hdr_multiplier: [f32; 4],
  eotf_type: [f32; 4],
  source_transfer: [f32; 4],
    color_matrix: [f32; 12],
}
```

The matching WGSL declaration is:

```wgsl
struct ColorUniform {
    hdr_multiplier: vec4<f32>,
  eotf_type: vec4<f32>,
  source_transfer: vec4<f32>,
    color_matrix: mat3x3<f32>,
};
```

The uniform bind group exposes that buffer at group 0, binding 0. Group 1 is a
separate image bind group containing the sampled `texture_2d<f32>` at binding 0
and filtering `sampler` at binding 1. The Rust side updates the uniform with
`queue.write_buffer`; image bytes are uploaded with `queue.write_texture`.

## Alignment rules used here

The useful rules for this structure are:

| WGSL type | Alignment | Logical values | Uniform storage used |
| --- | ---: | ---: | ---: |
| `f32` | 4 bytes | 1 | 4 bytes |
| `vec2<f32>` | 8 bytes | 2 | 8 bytes |
| `vec3<f32>` | 16 bytes | 3 | 12 bytes, with a 16-byte stride in arrays/matrices |
| `vec4<f32>` | 16 bytes | 4 | 16 bytes |
| `mat3x3<f32>` | 16 bytes | 3 columns | 3 x 16 = 48 bytes |

A WGSL `mat3x3<f32>` is conceptually three `vec3<f32>` columns. Even though
each column has only three meaningful floats, its array stride is 16 bytes.
The fourth float-sized slot is padding.

## Byte map for `ColorUniform`

The current structure occupies 96 bytes:

```text
Byte offset  Size       Meaning
0            16 bytes   hdr_multiplier = vec4<f32>
16           16 bytes   eotf_type = vec4<f32>
32           16 bytes   source_transfer = vec4<f32>
48           16 bytes   color_matrix column 0: m00, m10, m20, padding
64           16 bytes   color_matrix column 1: m01, m11, m21, padding
80           16 bytes   color_matrix column 2: m02, m12, m22, padding
0..95        96 bytes   complete uniform payload
```

The padding is not optional. Sending only nine tightly packed matrix floats
would make column 1 begin at byte 28 instead of byte 32, so WGSL would read the
wrong values for every column after the first.

## Why Rust uses `[f32; 12]`

The CPU color engine keeps matrices as readable row-major values:

```text
[ m00  m01  m02 ]
[ m10  m11  m12 ]
[ m20  m21  m22 ]
```

WGSL matrix multiplication uses columns. The upload representation is
therefore:

```text
[ m00, m10, m20, 0.0,    // column 0
  m01, m11, m21, 0.0,    // column 1
  m02, m12, m22, 0.0 ]   // column 2
```

That is exactly what `Matrix3::to_wgsl_columns` returns. The three explicit
zero values in the array are padding, not color data.

`#[repr(C)]` makes Rust preserve the declared field order. `bytemuck::Pod`
and `bytemuck::Zeroable` allow the structure to be safely viewed as its raw
bytes for `write_buffer`. In this implementation the array contains its own
per-column padding, and the preceding `hdr_multiplier`, `eotf_type`, and
`source_transfer` fields occupy the first three 16-byte slots.

## Upload sequence

```text
Matrix3 row-major f64 values
          |
          v
Matrix3::to_wgsl_columns()
          |
          v
[f32; 12] with 3 padded columns
          |
          v
ColorUniform = [f32; 4] + [f32; 4] + [f32; 4] + [f32; 12]
          |
          v
bytemuck::bytes_of(&uniform)
          |
          v
queue.write_buffer(&uniform_buffer, 0, bytes)
          |
          v
WGSL color.eotf_type + color.source_transfer + color.color_matrix * source_rgb
```

The buffer is created with `UNIFORM | COPY_DST`. `COPY_DST` is what permits
`Queue::write_buffer` to replace the bytes without rebuilding the bind group or
render pipeline. The matrix, transfer selector, and HDR multiplier can
therefore change as the user changes the inspector controls.

ICC profiles add a separate `Rgba16Float` 4096 x 1 texture at group 1,
binding 2. Its red, green, and blue channels hold the corresponding ICC TRC
linearization tables; the shared sampler interpolates between entries. Images
without a usable ICC transfer curve receive an identity table so the bind-group
layout remains stable, but the shader samples that table only when
`source_transfer.x` is `5`.

## Practical pitfalls

### Do not treat a matrix as nine tightly packed floats

A Rust `[[f32; 3]; 3]` is convenient for CPU math but is not by itself a valid
byte representation of a WGSL uniform `mat3x3<f32>`. Convert it to the padded
column form before uploading.

### Keep struct fields in the same order

The Rust `hdr_multiplier` field begins at byte 0 because WGSL expects the first
member to be a 16-byte `vec4`. `eotf_type` begins at byte 16, `source_transfer`
at byte 32, and the matrix begins at byte 48. Reordering fields would change
those offsets and cause shader validation or incorrect rendering.

### Keep encoded and linear image values distinct

`LoadedImage::pixels` is a normalized linear RGBA buffer when the source
transfer is known, and preserves encoded values when it is unknown.
`LoadedImage::encoded_pixels` is the normalized file representation uploaded to
the FP16 sampled texture. The shader applies the EOTF selected by `eotf_type` and
`source_transfer` before multiplying by the HDR multiplier and matrix. Do not
upload the linear buffer to this shader path or it would be linearized twice.

### Remember that a uniform value is not a display measurement

The matrix produces linear scRGB values in the shader. A value above 1.0 is
valid for the FP16 scRGB path and represents HDR headroom above the SDR
reference white. An SDR surface or later display processing may clamp or map
that value differently.

### Texture layout and row stride

`GfxTexture` uses `Rgba16Float` with four FP16 channels per pixel. The upload
row stride is `width * 4 * 2` bytes, and the texture is bound with a filtering
sampler. A replacement image creates a new texture and bind group while the
render pipeline remains unchanged.

### Prefer a storage buffer for large diagnostic data

The current 96-byte uniform is ideal for a few constants. It is not a good
place for a complete image or readback result. Larger arrays belong in a
storage buffer or sampled texture, with their own layout and synchronization
rules.

## Related implementation

- [src/gfx/pipeline.rs](../src/gfx/pipeline.rs) defines `ColorUniform`, the
  group 0 bind group, and the uniform upload call.
- [src/gfx/texture.rs](../src/gfx/texture.rs) defines the group 1 texture and
  sampler resources and uploads decoded pixels plus the ICC transfer LUT.
- [src/color/mod.rs](../src/color/mod.rs) performs the matrix math, produces
  the padded column array, and owns the shared transfer functions.
- [src/decoder/mod.rs](../src/decoder/mod.rs) expands files to RGBA and keeps
  encoded and linear CPU representations.
- [src/shader.wgsl](../src/shader.wgsl) declares the matching WGSL structure
  and samples, linearizes, scales, and transforms the image.
