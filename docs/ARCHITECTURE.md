# Theia Architecture

This document describes the target architecture for phase 1 in
[requirements.md](../requirements.md). Sections marked **Planned** do not exist
in the code yet. The last section maps the current code to the target.

Code and tests are authoritative. This document describes structure and
responsibilities, and deliberately avoids naming individual fields, enum values
or line-level details.

## Overview

Theia is two programs built on shared library crates:

* **The viewer** (`theia-gui`) is one desktop app with a library view, an
  image view and a compare view. It runs on Windows and Linux.
* **The inspector** (`theia-cli`) is a small command-line tool that prints a
  file's metadata and color description without a GPU or display.

Theia does not convert images. hdrshot does that, and the viewer can run it as
an external tool (see Conversion below).

```text
                 theia-core
          color math, CPU reference
                     |
                theia-codecs
                  decoding
             /                  \
   theia-render-wgpu          theia-cli
   GPU resources,             inspector
   surface selection
             |
         theia-gui
          viewer
```

### Dependency rules

* `theia-core` depends on no image, GPU, windowing or UI crates.
* `theia-codecs` depends on `theia-core` and codec libraries only.
* `theia-render-wgpu` adds `wgpu`, and never windowing or UI crates.
* `theia-gui` is the only crate that uses `winit` and `egui`.
* `theia-cli` never depends on `theia-render-wgpu` or `theia-gui`, so the
  inspector runs without a GPU or display.
* Every dependency must have a permissive license: MIT, Apache-2.0, BSD or
  zlib. No GPL or AGPL.

## Crates

| Crate | Responsibility |
| --- | --- |
| `theia-core` | Primaries, white points and gamut matrices. Transfer functions, including sRGB, Rec.2020, PQ and HLG. ICC tone curves. The CPU reference for all color math. |
| `theia-codecs` | Decoding every supported format into the shared decoded-image model. Reading color metadata such as CICP and ICC. Statistics and histograms of a decoded image. Downscaling and thumbnail generation. No encoders. |
| `theia-render-wgpu` | Surface selection, the HDR image pipeline and shader, and image textures. |
| `theia-gui` | The window, event loop, views, worker threads, caches, external tools and UI. |
| `theia-cli` | Printing a file's metadata and color description. |

## Decoded Image Model

Every decoder produces the same model, shared by the viewer, the inspector and
tests:

* **Dimensions and channel layout.**
* **Samples at native depth.** Floating-point sources such as JPEG XR scRGB are
  stored as 16-bit float. 8-bit sources stay 8-bit. Deeper integer sources such
  as 10-bit AVIF or 16-bit PNG are stored as 16-bit integers, normalized when
  read.
* **A color description.** This holds the primaries and one transfer function
  from a single model: sRGB, gamma, Rec.709/Rec.2020, PQ, HLG, linear scRGB,
  ICC tone curves or unknown. It also records where that description came from:
  embedded in the file, a format default, or unknown.
* **Raw source metadata,** such as CICP values and the ICC profile, for display
  in the metadata panel.

There is no full-size linear copy. The pixel inspector converts one pixel on
demand, and the viewer uploads the native samples to the GPU and converts them
in the shader.

## Color Pipeline

Linear scRGB is the working space: sRGB primaries with a D65 white, where 1.0
equals 80 nits and values above 1.0 are HDR headroom.

```text
Display (GPU, every pixel):
  native samples -> transfer decode -> luminance scaling -> gamut matrix -> scRGB surface

Pixel inspector (CPU, one pixel):
  native sample -> transfer decode -> gamut matrix -> linear value and nits
```

Luminance scaling depends on the kind of content:

* **Absolute content,** meaning PQ and scRGB, keeps its encoded luminance. Only
  an explicit exposure offset changes how it displays, and the UI shows when one
  is set.
* **SDR-relative content,** meaning sRGB, gamma and ICC images, is scaled so that
  its white lands on the chosen SDR reference white. HLG counts as relative:
  its reference white lands there too.
* **Untagged content** is displayed as sRGB and labeled untagged.
* **Reported values never change.** The inspector always reports source
  luminance, whatever viewing adjustments are active.

`theia-core` holds the CPU reference for every step. The WGSL shader mirrors
it, and tests check that both give the same results on sample pixels. The
pixel inspector calls the CPU functions directly, so the values it reports and
the pixels on screen cannot disagree about what an image means.

## Viewer

### Views

* **Library view (Planned):** every folder opened, then the folder you open,
  as a grid of tiles: subfolders first, then images, sortable by name or
  capture time. Opening an image switches to the image view, and marking
  images adds them to the comparison. Tabs at the top, Library, Image and
  Compare, switch between the three views.
* **Image view:** one image with fit-to-window, 1:1, zoom and pan, and a
  details sidebar with the pixel inspector, a histogram, statistics, pinned
  pixels, and the image's color and file facts.
* **Compare view:** up to 8 marked images, up to 4 at once in a split, side
  by side or a grid, with one shared zoom and pan state, and Space flipping
  through them. The marks are the comparison, one list kept when the folder
  changes. Each image can be scaled and offset to line up with the
  others. With nothing marked, it compares an image with its other format,
  such as a converted file against its original.

### Threading

Built in step 3, except thumbnails.

* **UI thread.** It runs the event loop, egui and GPU submission, and it never
  decodes or reads files.
* **Decode workers.** Two workers take decode requests in priority order:
  the visible image first, then its neighbors, then thumbnails. A new
  request replaces the queue, and a decoder panic becomes that file's error. Results return
  to the UI thread through a channel, and the UI thread uploads textures.
* **Statistics threads.** Once an image is decoded, a thread measures its
  histograms and statistics in one parallel pass, so they never hold the
  image back; a 4K capture takes about 12 ms. Show as measures again in the
  chosen color. Values are kept in the transfer's units, so moving SDR white
  needs no new pass.
* **Redraws** happen on input, on decode or measurement completion and
  during animations only. The viewer does not redraw every frame.

### Caches

**Planned.** For now the viewer keeps only the current image and its two
neighbors, decoded and on the GPU, or while comparing, the comparison's
images.

* **Image cache.** Decoded images and their GPU textures stay within a RAM and
  VRAM budget, with least-recently-used eviction. Neighbor preloading works
  within that budget.
* **Thumbnail cache.** Thumbnails are stored on disk in the platform's cache
  directory. An entry is keyed by the source file's path, size and modification
  time. Thumbnails keep HDR range so highlights show in the grid.
  * **Format:** 10-bit PQ Rec.2020 packed as RGB10A2, losslessly compressed,
    in Theia's own small file that starts with a version header. A new
    version makes old entries be made again. The texture uploads as it is,
    and the shader draws it as any PQ image. Chosen over Ultra HDR JPEG: it
    needs no image encoder and no gain map to read back.
  * **Also stored:** the brightest pixel in nits, for the tile's HDR badge
    and the HDR filter, and a flag on sources relative to SDR white, so
    their tiles follow the SDR white setting as their images do.
  * **Size cap:** the cache is capped on disk, and the least recently used
    entries go first.

### Rendering

The viewer renders with `wgpu`. One image pass draws each visible image; in
the compare view each pane's pass is clipped by a scissor rectangle, and the
split clips its two at the divider. egui draws on
top in the same frame. The uniform buffer shared by Rust and WGSL must keep
identical layouts on both sides, and a test checks its size and offsets.

### Surface and Platforms

Surface selection is the only behavior allowed to differ between platforms.

* **Windows** uses DirectX 12 with a 16-bit float surface in linear scRGB when
  the display is in HDR mode.
* **Linux** uses Vulkan. It gets the same scRGB surface when the driver and
  compositor offer it, for example a Wayland session on KDE Plasma 6.
* **Elsewhere** the viewer falls back to an SDR surface and shows the active
  mode in the UI.

Selection is renegotiated when the window is resized or moves to another
monitor. Then the viewer also reads the display's SDR white level, whether it
runs in HDR and, through DXGI, its peak luminance, which Windows' HDR
calibration sets. A known Windows issue with dragging between monitors that use
different scaling is documented in the [README](../README.md).

### External Tools

**Planned.** The user configures commands that run on the current image or its
folder. Each run is a child process started on a worker thread, with arguments
passed directly and never through a shell. Before starting, the viewer
resolves the output path and refuses to run if it is the source file. When the
command finishes, its output can open in the compare view against the source.

The default configuration includes two hdrshot commands, one for the AVIF to
keep and one for the Ultra HDR JPEG to share. Other tools, such as an AI
enhancer, are added the same way.

## Conversion

Theia has no converter. hdrshot (Apache-2.0, Rust) converts JPEG XR captures
to 10-bit PQ Rec.2020 AVIF for keeping and to Ultra HDR JPEG for sharing, in
batches, on Windows and Linux. Its accuracy and recommended settings are
recorded in [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md).

The viewer's part is to run hdrshot as an external tool and to check its
output against the JPEG XR original in the compare view. If Theia ever needs
its own converter, it would reuse the shared decoders and the CPU color
reference.

## Format Support

| Format | Use | Status |
| --- | --- | --- |
| JPEG XR, scRGB float | NVIDIA and Windows HDR captures | Implemented with the `jxr` crate (pure Rust, MIT or Apache-2.0), the decoder inside hdrshot. Float files are linear scRGB, stored as 16-bit float (32-bit values beyond its range are clamped); 8-bit RGB files are sRGB or their ICC profile. The file's orientation is applied. Fixed-point, 16-bit integer, gray and RGBE files are reported as unsupported, not damaged. A test checks an NVIDIA capture against the Windows imaging codec's decode. A 4K capture decodes in about 0.15 s. |
| AVIF, 8 to 12-bit, CICP | hdrshot output, other HDR AVIF | Implemented with `rav1d` (BSD-2) and a container reader adapted from hdrshot (Apache-2.0). Reads CICP, ICC, content light level, mastering display, grids, rotation, mirroring and alpha. |
| PNG, 8 and 16-bit | SDR images, HDR with `cICP` | Implemented, including `cICP`, ICC, sRGB and gAMA chunks. |
| JPEG, WebP | SDR images | Implemented. |
| Ultra HDR gain-map JPEG | hdrshot sharing copies, phone HDR photos | Shown as SDR today. Applying the gain map is planned, last in phase 1. |
| Gain-map AVIF | Phone HDR photos | Deferred. |

## Current Code Versus Target

| Area | Current code | Target | Requirement |
| --- | --- | --- | --- |
| Browsing | Arrow keys step through one folder; open from arguments, drag-and-drop or a dialog; a start page and Back | Library view with tabs, folder tiles, marking and a thumbnail cache | FR-4.1 to FR-4.3 |
| Image cache | Current image and its two neighbors | RAM and VRAM budget, LRU | NFR-1.3 |
| External tools | None | Custom commands with an hdrshot preset | FR-7.1 to FR-7.4 |

## Related Documents

* [COLOR_ENGINE.md](COLOR_ENGINE.md) explains color science concepts.
* [HDR_AND_SDR.md](HDR_AND_SDR.md) is a primer on brightness: nits, SDR
  white, PQ, HDR to SDR conversion, gain maps and displays.
* [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md) records conversion
  experiments and tool evaluations.
* [GPU_MEMORY.md](GPU_MEMORY.md) explains uniform buffer layout rules.

COLOR_ENGINE.md and GPU_MEMORY.md predate this architecture. Where they name
specific fields, file paths or numeric selectors, they may be out of date, and
the code wins.
