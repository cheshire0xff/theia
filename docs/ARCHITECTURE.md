# Theia Architecture

## Scope

Theia is a Rust application using `winit` for the native window, `wgpu` for GPU
rendering, and `egui` for the inspector UI. The viewer loads PNG, JPEG, WebP,
and AVIF images, including 16-bit PNG plus 8/10/12-bit AVIF samples, into a
reusable library boundary. The binary owns the native window and UI; the
library exposes image decoding, asset discovery, color math, and GPU
texture/pipeline building blocks for a future headless `theia-cli`.

## High-level data flow

```text
+---------------------+
| Image file bytes    |
| PNG / JPEG / WebP   |
| AVIF                |
+----------+----------+
           |
           v
+---------------------+
| CPU image decoder   |
| RGBA expansion      |
| ICC/CICP metadata   |
| encoded + linear f32|
+----------+----------+
           | LoadedImage
           v
+---------------------+       +-------------------------+
| Color engine        |       | egui inspector          |
| RGB -> XYZ          |<------| profile + HDR controls  |
| XYZ -> scRGB        |       | metadata + pixel sample |
+----------+----------+       +------------+------------+
           | matrix [f32; 12]                    | uniform values
           +------------------+------------------+
                              v
                    +---------------------+
                    | GPU image texture   |
                    | Rgba16Float encoded |
                    | texture + sampler   |
                    +----------+----------+
                               |
                               v
                    +---------------------+
                    | WGSL fragment       |
                    | sample texture      |
                    | apply source EOTF   |
                    | * HDR multiplier    |
                    | * color matrix      |
                    +----------+----------+
                               | linear scRGB fragment output
                               v
                    +---------------------+
                    | FP16 scRGB surface  |
                    | Rgba16Float         |
                    | ExtendedSrgbLinear  |
                    +----------+----------+
                               |
                               v
                    +---------------------+
                    | Windows / display   |
                    | HDR presentation    |
                    +---------------------+
```

`LoadedImage` retains two normalized RGBA buffers. `pixels` contains linear
values when the source transfer is known and otherwise preserves the encoded
source values; `encoded_pixels` is uploaded as FP16 to the GPU so the shader
can apply the selected source transfer function exactly once. AVIF CICP
metadata is retained alongside the decoded pixels, including the color
primaries, transfer characteristics, matrix coefficients, and range. ICC
matrix colorants and per-channel tone curves are retained as well; arbitrary
ICC tone curves use the LUT path rather than being reduced to a named preset.
For 10/12-bit AVIF, zenavif returns high-depth RGB/RGBA samples; Theia recovers
the native integer before dividing by 1023 or 4095. Alpha is expanded and
passed through unchanged. AVIF decoding runs on a dedicated 8 MiB-stack
worker thread to accommodate zenavif's native decoder stack requirements on
Windows. The current GPU path fills the viewport with the sampled image;
aspect-ratio fitting is not yet a separate display mode.

## Runtime modules

```text
src/main.rs
    |
    +--> src/app.rs
    |       winit ApplicationHandler
    |       creates the native window and egui UI
    |       discovers local assets
    |       handles open/drop events
    |       owns RenderState and frame submission
    |
    +--> src/lib.rs
            reusable library boundary
            |
            +--> src/assets.rs
            |       local test-asset discovery
            |
            +--> src/decoder/mod.rs
            |       PNG/JPEG/WebP/AVIF decoding
            |       normalized RGBA buffers and ICC/CICP metadata
            |
            +--> src/color/mod.rs
            |       ProfilePreset and TransferFunction
            |       standard and dynamic primaries
            |       RGB/XYZ matrix construction and EOTFs
            |
            +--> src/gfx/mod.rs
                    reusable wgpu modules only
                    |
                    +--> src/gfx/pipeline.rs
                    |       ColorUniform
                    |       uniform and texture bind groups
                    |       fullscreen image pipeline
                    |
                    +--> src/gfx/texture.rs
                    |       FP16 texture upload and sampler
                    |
                    +--> src/gfx/swapchain.rs
                            FP16 scRGB selection
                            SDR fallback selection
```

## Frame sequence

1. `App::resumed` creates the native window and scans `test_assets/`.
2. The first discovered sample is decoded when available; otherwise a 1x1
   placeholder is used.
3. `RenderState::new` creates the `wgpu` instance, surface, adapter, device,
   queue, surface configuration, egui renderer, image texture, and pipeline.
4. `App::about_to_wait` requests a redraw.
5. `RenderState::render` gathers egui input and builds the inspector UI.
6. The UI edits the optional fixed `ProfilePreset` override and HDR multiplier
  on local copies; detected primaries and transfers are used when no override
  is set.
  The multiplier starts at `3.0` and can be adjusted from `1.0` to `10.0`.
7. The selected matrix, EOTF selector, source transfer identifier, and
  multiplier are uploaded to group 0 with `Queue::write_buffer`.
8. The fullscreen WGSL pass samples the group 1 FP16 texture, applies the
  source EOTF, HDR multiplier, and source-to-scRGB matrix. EOTF `0` is
  linear/sRGB, `1` is PQ, and `2` is HLG.
9. egui draws its inspector on top of the image pass.
10. The command encoder is submitted and the surface texture is presented.

## Input and interaction

The Open dialog accepts PNG, JPEG, WebP, and AVIF files. `DroppedFile` events
use the same decoder and texture replacement path. Files in `test_assets/` are
shown in the local sample picker, including the recursive `test_assets/avif`
fixture corpus. The inspector reports dimensions, source channel count, bit
depth, detected colorimetry, parsed chromaticities, CICP metadata, EOTF, and
whether an ICC payload was present. The profile selector is an explicit manual
override for the shader and CPU pixel readout; loading a new image resets it so
detected primaries and transfers are active again. Unknown colorimetry uses
identity passthrough until an override is selected.
Untagged 8-bit JPEGs and
PNG files without `sRGB`, `gAMA`, or `iCCP` metadata use sRGB as a
format-defined implicit default; the inspector and load log label that choice
as assumed rather than embedded.

## Surface and monitor changes

`swapchain::select_surface` checks the format and color-space pair together.
The preferred path is:

```text
Rgba16Float + ExtendedSrgbLinear -> SurfaceMode::ScRgb
```

If that pair is unavailable, the surface falls back to an sRGB format. A
`Resized` or `ScaleFactorChanged` event asks the surface selector for a new
configuration. If the format changes, format-dependent egui and pipeline
resources are recreated. The known Windows mixed-DPI dragging limitation is
documented in the root README and is intentionally not corrected with an
application-level resize hack.

## Ownership and boundaries

- `App` owns the winit lifecycle, event-loop decisions, asset discovery, and
  initial image loading.
- Binary-only `RenderState` owns the window handle, egui state, GPU resources,
  current image, and rendering settings.
- The public library does not publish winit or egui code. `src/gfx` contains
  only reusable wgpu resources and surface policy.
- `ProfilePreset` is a small set of explicit UI assumptions. Copying it into
  the UI closure avoids borrowing the whole renderer while egui builds a
  frame.
- `HdrPipeline` owns the GPU uniform buffer, image pipeline, and bind groups.
  Updating values or replacing `GfxTexture` does not rebuild the render
  pipeline.
- `LoadedImage` is the decoder/engine boundary. It owns CPU pixel buffers and
  metadata without depending on a window or GPU device.
- The surface configuration is negotiated at runtime because capabilities can
  differ between adapters, backends, and monitors.
