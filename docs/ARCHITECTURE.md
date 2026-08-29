# Theia Architecture

## Scope

Theia is a Rust application using `winit` for the native window, `wgpu` for GPU
rendering, and `egui` for the inspector UI. The current implementation is a
Step 3 color-engine prototype. It renders a procedural test color rather than
loading an image file yet; the future decoder fits at the input boundary shown
below.

## High-level data flow

```text
+---------------------+
| Image file bytes    |  future input path
| PNG / JPEG / ...    |
+----------+----------+
           |
           v
+---------------------+
| CPU image decoder   |
| decode pixels       |
| read profile        |
+----------+----------+
           | linear source RGB + ColorProfile metadata
           v
+---------------------+       +-------------------------+
| Color engine        |       | egui inspector          |
| RGB -> XYZ          |<------| profile + HDR controls  |
| XYZ -> scRGB        |       | matrix + stage readout  |
+----------+----------+       +------------+------------+
           | source-to-scRGB matrix                 |
           | [f32; 12]                               | HDR multiplier
           +------------------+---------------------+
                              v
                    +---------------------+
                    | wgpu Queue          |
                    | write_buffer        |
                    +----------+----------+
                               |
                               v
                    +---------------------+
                    | GPU ColorUniform    |
                    | vec4 HDR multiplier  |
                    | mat3x3 color matrix |
                    +----------+----------+
                               |
                               v
                    +---------------------+
                    | WGSL fragment       |
                    | linear source RGB   |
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

The current procedural source is the `TEST_SOURCE_RGB` constant in
[src/gfx/mod.rs](../src/gfx/mod.rs). It is currently defined as the linear test
sample `[1.0, 0.35, 0.1]` in the shader and mirrored in the UI for inspection.
A future decoder should replace that shader constant with a texture or buffer
containing decoded linear pixels.

## Runtime modules

```text
src/main.rs
    |
    +--> src/app.rs
    |       winit ApplicationHandler
    |       creates the native window
    |       forwards WindowEvent values
    |
    +--> src/color/mod.rs
    |       ColorProfile enum
    |       primaries and D65 white points
    |       RGB/XYZ matrix construction
    |
    +--> src/gfx/mod.rs
            RenderState
            egui integration
            surface selection and reconfiguration
            per-frame uniform update
            |
            +--> src/gfx/pipeline.rs
            |       ColorUniform
            |       bind group and fullscreen pipeline
            |
            +--> src/gfx/swapchain.rs
                    FP16 scRGB selection
                    SDR fallback selection
```

## Frame sequence

1. `App::resumed` creates the native window and constructs `RenderState`.
2. `RenderState::new` creates the `wgpu` instance, surface, adapter, device,
   queue, surface configuration, egui renderer, and fullscreen test pipeline.
3. `App::about_to_wait` requests a redraw.
4. `RenderState::render` gathers egui input and builds the inspector UI.
5. The UI edits the selected `ColorProfile` and HDR multiplier on local copies.
6. Those values are copied back into `RenderState`.
7. The selected matrix is converted to the padded `[f32; 12]` representation.
8. `HdrPipeline::update_uniform` uploads the multiplier and matrix with
   `Queue::write_buffer`.
9. The fullscreen WGSL pass produces the test color.
10. egui draws its inspector on top of that pass.
11. The command encoder is submitted and the surface texture is presented.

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

- `App` owns the winit lifecycle and event-loop decisions.
- `RenderState` owns the window handle, GPU resources, UI state, and current
  rendering settings.
- `ColorProfile` is value-like metadata. Copying it into the UI closure avoids
  borrowing the whole renderer while egui builds a frame.
- `HdrPipeline` owns the GPU uniform buffer and bind group. Updating values does
  not rebuild the render pipeline.
- The surface configuration is negotiated at runtime because capabilities can
  differ between adapters, backends, and monitors.
