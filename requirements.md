# Theia Requirements

## Purpose and Scope

Theia is for browsing, comparing and inspecting HDR screenshots from PC games.
The main input is the NVIDIA app's HDR capture: JPEG XR files holding 4K
floating-point scRGB, about 33 MB each. A library holds roughly 10 GB per game.

### Components

| Component | Crate | Platforms | Phase |
| --- | --- | --- | --- |
| Converter: batch conversion and export | `theia-cli` | Windows, Linux | 1 |
| Viewer: one desktop app for browsing, comparing and inspecting | `theia-gui` | Windows, Linux | 2 |
| Shared color math | `theia-core` | any | 1 |
| Shared decoding, later encoding | `theia-codecs` | any | 1 |
| Shared GPU resources | `theia-render-wgpu` | Windows, Linux | 1 |

The viewer is a single application with three views:

* **Library view:** a thumbnail grid of a folder (section 4).
* **Image view:** one image with zoom, pan, metadata and the pixel inspector
  (sections 3 and 5).
* **Compare view:** two images side by side with a split divider (section 6).

The viewer and converter share decoding, color description, transfer math and
thumbnail generation through the library crates. Each tool checks the other:
a converted file opened in the viewer is compared against its original.

### Phases

1. **Converter.** Converts JPEG XR captures to HDR AVIF and to SDR images.
   This is the daily need: it shrinks the library and produces shareable files.
   Until the viewer exists, outputs are checked in the operating system's own
   viewer and with a headless comparison against the source.
2. **Viewer.** Browses, compares and inspects a local folder, starting with
   HDR AVIF and SDR images. JPEG XR display comes from the shared decoder. No
   network access.
3. **Later.** Remote distribution, DLSS pairing and other items in "Deferred".

### Out of Scope for Now

* **Android.** It needs its own HDR display path, file access model and touch
  controls.
* **Web app and cloud storage.** Deferred to phase 3.
* **Zonerama as storage.** It has no API, and its terms forbid scripted access.
  Its help page also says 10-bit AVIF is converted to JPEG on free accounts.

---

## Functional Requirements (FR)

### 1. Decoding (shared, `theia-codecs`)

* **FR-1.1 (JPEG XR):** Decode NVIDIA and Windows HDR JPEG XR captures,
  including floating-point scRGB, with one cross-platform decoder used on both
  Windows and Linux. Do not depend on the Windows imaging codecs.
* **FR-1.2 (HDR AVIF):** Decode 10-bit and 12-bit AVIF with CICP signaling,
  including PQ and HLG transfers and Rec.2020 primaries.
* **FR-1.3 (HDR PNG):** Decode 16-bit PNG that signals PQ or HLG through a
  `cICP` chunk.
* **FR-1.4 (SDR Formats):** Decode PNG, JPEG and WebP so SDR images can be
  viewed and used as references.
* **FR-1.5 (Native-Depth Image Model):** Keep decoded samples at their native
  depth, as 16-bit float or 16-bit integer, together with the image's color
  description. Do not keep a second full-size linear copy.
* **FR-1.6 (Headless Decoding):** Decoding must work without a window or GPU,
  so the converter and tests can use it.

### 2. Color Management (shared, `theia-core`)

* **FR-2.1 (Single Color Description):** Describe each image with its
  primaries and one transfer function from a single model: sRGB, gamma,
  Rec.709/Rec.2020, PQ, HLG, linear scRGB, ICC tone curves, or unknown.
* **FR-2.2 (Untagged Files):** Track files without color metadata as untagged.
  Apply a format-defined default such as sRGB only when the format specifies
  one, and label it as assumed.
* **FR-2.3 (ICC Profiles):** Apply matrix and tone-curve ICC profiles embedded
  in SDR images. Lower priority than the HDR formats.
* **FR-2.4 (CPU Reference):** Implement all color math on the CPU in
  `theia-core`. The GPU shader mirrors it, and tests check that both give the
  same results on sample pixels.
* **FR-2.5 (Absolute Luminance):** Treat PQ and scRGB values as absolute
  luminance. Viewing adjustments must never change reported source luminance.

### 3. Display (viewer)

* **FR-3.1 (HDR Output):** Present through a floating-point scRGB surface
  wherever the platform offers one. On Linux that depends on the driver and
  compositor, for example a Wayland session on KDE Plasma 6.
* **FR-3.2 (SDR Fallback):** Fall back to an SDR surface automatically when HDR
  output is unavailable, and show the active mode in the UI.
* **FR-3.3 (GPU Transforms):** Apply transfer decoding and gamut conversion on
  the GPU.
* **FR-3.4 (Viewing Adjustments):** Allow real-time adjustment of SDR
  reference white and an explicit exposure offset without re-decoding. PQ and
  scRGB content displays at its absolute luminance unless an exposure offset is
  set, and the UI shows when one is.
* **FR-3.5 (SDR Preview):** Provide a toggle that limits output to SDR
  brightness to preview how an image looks on a non-HDR display.
* **FR-3.6 (Viewport):** Preserve aspect ratio and provide fit-to-window, 1:1,
  smooth zoom and pan.

### 4. Library View (viewer)

* **FR-4.1 (Library Folder):** Open a folder, such as the NVIDIA screenshots
  folder, and list supported images sorted by name or capture time.
* **FR-4.2 (Thumbnail Grid):** Show a thumbnail grid backed by an on-disk
  thumbnail cache. Invalidate a cache entry when its source file's path, size or
  modification time changes.
* **FR-4.3 (Stepping):** Step to the next and previous image quickly, using
  background preloading within a memory budget.
* **FR-4.4 (Opening Files):** Open files and folders by drag-and-drop, file
  dialog and command-line arguments.

### 5. Inspection (viewer, image view)

* **FR-5.1 (Metadata Panel):** Show format, dimensions, bit depth and color
  description, and distinguish tagged color from assumed color.
* **FR-5.2 (Pixel Inspector):** Show the encoded value, linear value and
  luminance in nits for the pixel under the cursor, correct at any zoom and pan.

### 6. Comparison (viewer, compare view)

* **FR-6.1 (Split View):** Compare two images, or two renderings of one image,
  with an interactive split divider.
* **FR-6.2 (Synchronized Viewport):** Lock zoom and pan across both sides.
* **FR-6.3 (Conversion Check):** Compare a converted file against its original
  to confirm conversion kept brightness and color.

### 7. Conversion (converter, phase 1)

* **FR-7.1 (HDR Conversion):** Convert JPEG XR captures to 10-bit PQ Rec.2020
  AVIF, with high quality and optional 4:4:4 chroma so fine detail survives for
  comparisons. Evaluate JPEG XL as a second output format.
* **FR-7.2 (SDR Export):** Export tone-mapped SDR images with selectable
  tone-mapping operators and embedded standard color metadata.
* **FR-7.3 (Thumbnails):** Generate thumbnails with the same shared function the
  viewer's cache uses.
* **FR-7.4 (Batch Processing):** Convert many files in parallel in the
  background, with progress reporting.

---

## Non-Functional Requirements (NFR)

### 1. Performance and Responsiveness

* **NFR-1.1 (GPU Offloading):** Do per-pixel color math for display on the GPU.
* **NFR-1.2 (Smooth Interaction):** Keep zoom, pan and slider changes smooth on
  4K and larger images.
* **NFR-1.3 (Non-Blocking I/O):** Read, decode and convert on background
  threads so the UI never waits on a file.
* **NFR-1.4 (Idle Efficiency):** Redraw only when something changes, not every
  frame.

### 2. Resource Management

* **NFR-2.1 (Bounded Memory):** Enforce a memory budget for preloaded images in
  RAM and VRAM, with eviction.
* **NFR-2.2 (Non-Destructive):** Never overwrite or modify source files without
  explicit confirmation.

### 3. Licensing

* **NFR-3.1 (Permissive Licenses):** Use only permissively licensed
  dependencies such as MIT, Apache-2.0, BSD and zlib. No GPL or AGPL.

### 4. Architecture and Portability

* **NFR-4.1 (Library/UI Separation):** `theia-core` and `theia-codecs` must not
  depend on windowing, UI or GPU crates.
* **NFR-4.2 (Cross-Platform):** Build and run on Windows and Linux from the
  start. The only platform-specific behavior allowed is HDR surface selection.
  Test on Linux early.
* **NFR-4.3 (Extensibility):** Adding a format or transfer function must not
  require changes outside the decoder and the color model.

### 5. Testing and Documentation

* **NFR-5.1 (Format Tests):** Keep a decoding test for every supported format
  using files in `test_assets`, including an NVIDIA JPEG XR capture.
* **NFR-5.2 (Layout Tests):** Check GPU uniform layouts with size and offset
  tests rather than prose tables.
* **NFR-5.3 (Authoritative Sources):** Code and tests are authoritative. Keep
  explanatory notes about concepts, and do not restate field names, enum values
  or file paths in documentation.

---

## Deferred (Phase 3 and Later)

* **Remote distribution:** Upload converted files to object storage, such as
  Cloudflare R2 with a read-only bucket token or Google Drive through its
  official API. A manifest lists the library and its thumbnail, preview and
  full-size tiers.
* **Web gallery:** Browse the remote library in a browser with native HDR AVIF
  display.
* **DLSS 5 pairing:** Pair on and off shots by capture time, then confirm with
  a lighting-robust structural comparison. Mark which side uses DLSS 5 by
  capture order or a small classifier.
* **Gain-map images:** Decode Ultra HDR and ISO 21496-1 gain-map JPEG and AVIF.
* **Android viewer.**

---

## Known Gaps in the Current Code

The first two block the converter. The rest block the viewer.

* The AVIF decoder (`zenavif`, with `rav1d-safe`) is AGPL-3.0 or commercial.
  This violates NFR-3.1.
* There is no JPEG XR decoder, so FR-1.1 is unmet.
* The HDR multiplier is applied to PQ content and to its nits readout, which
  breaks FR-2.5.
* Decoding keeps a full-size linear float copy that only tests read, which
  breaks FR-1.5.
* Decoding blocks the UI thread and the window redraws every frame, which
  breaks NFR-1.3 and NFR-1.4.
* Images stretch to fill the window with no zoom or pan, which breaks FR-3.6.
