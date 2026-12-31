# Theia Requirements

## Purpose and Scope

Theia is for browsing, comparing and inspecting HDR screenshots from PC games.
The main input is the NVIDIA app's HDR capture: JPEG XR files holding 4K
floating-point scRGB, about 33 MB each. A library holds roughly 10 GB per game.

### Components

| Component | Crate | Platforms | Phase |
| --- | --- | --- | --- |
| Viewer: one desktop app for browsing, comparing and inspecting | `theia-gui` | Windows, Linux | 1 |
| Inspector: prints a file's metadata and color description | `theia-cli` | Windows, Linux | 1 |
| Shared color math | `theia-core` | any | 1 |
| Shared decoding | `theia-codecs` | any | 1 |
| Shared GPU resources | `theia-render-wgpu` | Windows, Linux | 1 |

The viewer is a single application with three views:

* **Library view:** a thumbnail grid of a folder (section 4).
* **Image view:** one image with zoom, pan and an inspector: metadata, pixel
  values, a histogram and statistics (sections 3 and 5). A strip of previews
  shows what else there is to step to (section 4).
* **Compare view:** up to 8 chosen images, up to 4 at once in a split, side
  by side or a grid (section 6).

### Conversion

hdrshot, an existing Apache-2.0 tool, converts JPEG XR captures to HDR AVIF
for keeping, with measured accuracy good enough for daily use. The
measurements and recommended settings are in
[docs/research/HDR_FINDINGS.md](docs/research/HDR_FINDINGS.md). Theia writes
the copies for sharing itself, an SDR JPEG and an Ultra HDR JPEG, with its own
SDR look, and turns SDR images, such as photos and generated pictures, into
Ultra HDR JPEGs that keep the image as it was and brighten its highlights on
HDR screens (FR-7.5).

Theia's part is to view every kind of file, the JPEG XR original, the HDR
AVIF and the copies, to compare a conversion against its original, to run
hdrshot from the viewer as an external tool, and to write the copies for
sharing (section 7).

### Phases

1. **Viewer.** Browses, compares and inspects a local folder. It starts with
   HDR AVIF and SDR images, the files used daily, then adds JPEG XR originals
   for conversion checks, then Ultra HDR in HDR. No network access. Done on
   2026-12-12; [docs/PHASE1.md](docs/PHASE1.md) records how it was built.
2. **Later.** Remote distribution, DLSS pairing and other items in "Deferred".

### Out of Scope for Now

* **A built-in AVIF encoder.** hdrshot covers AVIF, run as an external
  tool. A built-in AVIF plugin was considered on 2026-12-12 and left out:
  it would have nothing to ask for.
* **An image editor** (curves, levels, color space changes, saving edits).
  Theia views and inspects; edits go through external tools (FR-7), and
  their results open in the compare view.
* **Android.** It needs its own HDR display path, file access model and touch
  controls.
* **Web app and cloud storage.** Deferred to phase 2.
* **Zonerama as storage.** It has no API, and its terms forbid scripted access.
  Its help page also says 10-bit AVIF is converted to JPEG on free accounts.

---

## Functional Requirements (FR)

### 1. Decoding (shared, `theia-codecs`)

* **FR-1.1 (JPEG XR):** Decode NVIDIA and Windows HDR JPEG XR captures,
  including floating-point scRGB, with one cross-platform decoder used on both
  Windows and Linux. Do not depend on the Windows imaging codecs, but verify
  the decoder against their output on an NVIDIA capture.
* **FR-1.2 (AVIF):** Decode 8, 10 and 12-bit AVIF with CICP signaling,
  including PQ and HLG transfers, Rec.2020 primaries, and 4:2:0 and 4:4:4
  chroma. HDR AVIF as hdrshot writes it comes first; 8-bit SDR AVIF, as
  enhancers write it, is also needed.
* **FR-1.3 (HDR PNG):** Decode 16-bit PNG that signals PQ or HLG through a
  `cICP` chunk.
* **FR-1.4 (SDR Formats):** Decode PNG, JPEG and WebP so SDR exports, enhancer
  outputs and other SDR images can be viewed and used as references.
* **FR-1.5 (Native-Depth Image Model):** Keep decoded samples at their native
  depth, as 8 or 16-bit integer or 16-bit float, together with the image's
  color description. Do not keep a second full-size linear copy.
* **FR-1.6 (Headless Decoding):** Decoding must work without a window or GPU,
  so the inspector and tests can use it.
* **FR-1.7 (Gain-Map Images):** Decode Ultra HDR and ISO 21496-1 gain-map
  JPEG, applying the gain map for display at the viewer's SDR white and
  headroom. Honor the base image's ICC profile, which may be wide-gamut with a
  non-sRGB curve. Lowest priority in phase 1; until then these files show as
  SDR.
* **FR-1.8 (Upright Photos):** Turn an image as its file says it lies:
  EXIF's Orientation in JPEG, PNG and WebP, with the gain map, and the
  format's own rotation in AVIF and JPEG XR. (Added on 2026-12-29.)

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
* **FR-3.7 (Display Peak):** Know the display's peak luminance: read it from
  the system where the system reports it, and let the user override it.
* **FR-3.8 (Tone-Curve SDR Preview):** Let SDR preview, and SDR displays,
  roll highlights off toward white with Theia's SDR look, to preview an
  SDR copy of a capture, or clip them, to see which highlights SDR loses.
  The look is the one chosen in
  [docs/research/HDR_FINDINGS.md](docs/research/HDR_FINDINGS.md), and the
  SDR JPEG and Ultra HDR plugins (FR-7.5) write SDR copies with it, the
  Ultra HDR one as its base image. hdrshot's SDR files use their own
  curve, so they won't match the preview.

### 4. Library View (viewer)

* **FR-4.1 (Library Folder):** Open a folder, such as the NVIDIA screenshots
  folder, and list supported images sorted by name or capture time. Links
  to images and folders show as what they lead to (2026-12-31).
* **FR-4.2 (Thumbnail Grid):** Show a thumbnail grid backed by an on-disk
  thumbnail cache. Invalidate a cache entry when its source file's path, size or
  modification time changes.
* **FR-4.3 (Stepping):** Step to the next and previous image quickly, in
  the folder and among a shot's versions (FR-4.6), using background
  preloading within a memory budget.
* **FR-4.4 (Opening Files):** Open files and folders by drag-and-drop, file
  dialog and command-line arguments.
* **FR-4.5 (Removing Images):** Move images to the system's trash (the
  Recycle Bin on Windows, the Trash on Linux), with Undo. Never delete a
  file for good.
* **FR-4.6 (Versions of a Shot, 2026-12-23):** In the image view, step
  through the files of the folder that show the same thing, keeping zoom and
  pan: the variants of a comparison set, one shot in two formats, or the
  same view in other renders, newest first. They are matched by their names
  alone, unless the image is in a set (FR-6.5): then they are the set's
  images. A strip of previews under the top bar shows them, or the whole
  folder, and folds into a thin line.

### 5. Inspection (viewer, image and compare views)

* **FR-5.1 (Metadata Panel):** Show format, dimensions, bit depth and color
  description, and distinguish tagged color from assumed color.
* **FR-5.2 (Pixel Inspector):** Show the encoded value, linear value and
  luminance in nits for the pixel under the cursor, correct at any zoom and pan.
* **FR-5.3 (Histogram):** Show a histogram of luminance and of each channel
  over a logarithmic nits axis, marking SDR white and the display's peak.
* **FR-5.4 (Statistics):** Show the minimum, average and maximum of each
  channel and of luminance over the whole image, the share of pixels above
  SDR white, above the display's peak and outside sRGB, and the number of NaN
  and infinite samples in floating-point images. Compute them in the
  background, once per image.
* **FR-5.5 (Pinned Pixels):** In the image view, pin pixels so their values
  stay listed while the cursor moves. Keep the pins while stepping through
  images of the same size. The compare view has no pins: its pixel inspector
  lists every image on screen.
* **FR-5.6 (EXIF):** Read EXIF in every format. Show what made the file,
  its description, when it was taken and whether it holds a location, and
  every tag on request, in the viewer and in `theia-cli inspect`. The
  plugins write what they did and pass on the capture date, camera and
  exposure, never the location. Theia doesn't edit a file's EXIF. (Added
  on 2026-12-29.)

### 6. Comparison (viewer, compare view)

* **FR-6.1 (Compare Layouts):** Compare up to 8 chosen images, showing up to 4
  at once: two with an interactive split divider, side by side, or in a 2×2
  grid, and flip through them in one place. Let the user choose which images
  are shown, and label and align each one. A strip of previews under the top
  bar has all of them, and a click brings one on screen (2026-12-23).
* **FR-6.2 (Synchronized Viewport):** Lock zoom and pan across all images.
* **FR-6.3 (Conversion Check):** Compare a converted HDR AVIF or Ultra HDR
  JPEG against its JPEG XR original to confirm conversion kept brightness and
  color.
* **FR-6.4 (Difference, 2026-12-23):** Show where copies differ from their
  original, and how much. The original stays a picture, and every other
  image turns into a map: gray where an eye would see no difference, and
  colored in steps where it would, by ΔE ITP on the light in the files.
  Say above each, and on its preview in the strip, what share of it is
  clearly different, and in the details the average, the strongest and the
  difference at the pointer. The original is the only JPEG XR or else the
  first image. Comparing a finished conversion makes it the image that was
  converted, and the user can choose another.
* **FR-6.5 (Sets, 2026-12-24):** Keep a comparison's images, in their order
  and with their labels, as a set of the folder they are in, and go from one
  of the folder's sets to the next in the compare view, with the zoom and the
  layout as they are. A folder's sets are in one small text file beside the
  images, which `theia-cli` reads and writes too, so an agent can make them.
  The images are never moved, copied or changed. A saved set changes only
  when it is saved again, labeled or removed.

### 7. External Tools (viewer)

* **FR-7.1 (Custom Commands):** Let the user configure commands that run on
  the current image or its folder, such as a converter or an AI enhancer. A
  command is a program path and an argument template with placeholders for the
  input file, its folder and its name without extension, plus an output path
  pattern.
* **FR-7.2 (Safe Execution):** Run commands in the background, pass arguments
  without a shell, show progress and errors, and never let a command's output
  path overwrite the source file.
* **FR-7.3 (Result Comparison):** When a command produces an output image,
  optionally open it in the compare view against the source.
* **FR-7.4 (Conversion Presets):** Include a ready-made, editable hdrshot
  command that converts the current JPEG XR capture to HDR AVIF for
  keeping, with the recommended settings. Only the path to hdrshot needs
  setting. The copies for sharing are plugins (FR-7.5).
* **FR-7.5 (Plugins):** Include conversions that come with the viewer and
  ask for their settings in a dialog in Theia, such as SDR white. They
  remember the last choices and name their outputs after the settings,
  so results at different settings can be compared. One plugin writes an
  SDR JPEG with Theia's SDR look (FR-3.8), and another an Ultra HDR JPEG
  whose base is that JPEG and whose gain map brings back the HDR image.
  A third, SDR to HDR (2026-12-19), writes an Ultra HDR JPEG of an SDR
  image: its base is the image, and its gain map, which a neural network
  (GMNet) predicts, brightens the highlights. `theia-cli` runs the same
  conversions with the settings as flags, over files and folders, so a
  script or an agent can write a set of variants to compare, or convert a
  folder with the settings chosen in Theia. A tool in the tools file can
  ask for settings in the same dialog, and a tool can say which files it
  wrote, in place of a fixed output path.
* **FR-7.6 (Temporary Folder, 2026-12-22):** Let a plugin, or a tool
  that asks for settings, write into a temporary folder instead of next
  to the image, to try settings without filling the image's folder. The
  dialog has the choice, and each plugin and tool remembers its own. A
  file there can be kept: moved next to the image, where it would have
  gone, and Compare and Open follow it. Theia deletes files there after
  a week.
* **FR-7.7 (Images a Tool Takes, 2026-12-28):** Let a tool in the tools
  file say which images it takes: SDR or HDR ones, those of a format, or
  both, such as HDR AVIF. The menus grey a tool on an image it doesn't
  take, and say what it is for. It never runs on such an image: one the
  viewer hasn't read yet is read when the tool starts, if that decides
  it. The plugins follow the same rule.

---

## Non-Functional Requirements (NFR)

### 1. Performance and Responsiveness

* **NFR-1.1 (GPU Offloading):** Do per-pixel color math for display on the GPU.
* **NFR-1.2 (Smooth Interaction):** Keep zoom, pan and slider changes smooth on
  4K and larger images.
* **NFR-1.3 (Non-Blocking I/O):** Read and decode on background threads so the
  UI never waits on a file.
* **NFR-1.4 (Idle Efficiency):** Redraw only when something changes, not every
  frame.

### 2. Resource Management

* **NFR-2.1 (Bounded Memory):** Enforce a memory budget for preloaded images in
  RAM and VRAM, with eviction.
* **NFR-2.2 (Non-Destructive):** Never overwrite or modify source files without
  explicit confirmation. Removing an image only moves it to the system's
  trash, at the user's command, and can be undone (FR-4.5).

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

## Deferred (Phase 2 and Later)

* **Remote distribution:** Upload converted files to object storage, such as
  Cloudflare R2 with a read-only bucket token or Google Drive through its
  official API. A manifest lists the library and its thumbnail, preview and
  full-size tiers.
* **Web gallery:** Browse the remote library in a browser with native HDR AVIF
  display.
* **DLSS 5 pairing:** Pair on and off shots by capture time, then confirm with
  a lighting-robust structural comparison. Mark which side uses DLSS 5 by
  capture order or a small classifier. Since 2026-12-24 an agent can do the
  finding outside Theia, and keep each pair as a set (FR-6.5).
* **Gain-map AVIF:** Decode AVIF with an ISO 21496-1 gain map, as some phones
  write it.
* **Chromaticity diagram:** Plot the image's gamut, the display's gamut, sRGB
  and the pixel under the cursor on a CIE 1931 xy diagram in the inspector.
* **Saved comparisons:** done on 2026-12-24, as sets (FR-6.5). They leave out
  the alignment and the layout; see Known Gaps.
* **Own encoders (maybe):** Encode Ultra HDR JPEG, HDR AVIF and SDR JPEG in
  Theia, with `theia-cli` converting with the same code, so the viewer and
  the library scripts make the same files. Worth it only if hdrshot stops
  meeting the need. Done on 2026-12-12 for SDR JPEG and Ultra HDR, below.
  On 2026-12-10 a local build of hdrshot gained settings for the base's
  quality and the gain map's quality and size, not yet in a release, and
  with the Ultra HDR plugin they covered choosing settings.
  No encoding preview: one conversion on its own says little, so settings
  are chosen by writing several files and comparing them against the
  original in the compare view, which a tool run already does (FR-7).
  Since 2026-12-12 the SDR JPEG plugin (FR-3.8, FR-7.5) is part of Theia,
  in Rust, and so is the Ultra HDR plugin, which writes its file itself,
  with that JPEG as its base (steps 10b and 10c of [phase 1](docs/PHASE1.md)).
  HDR AVIF stays with hdrshot.
* **Image export from `theia-cli`:** dropped on 2026-12-12. It was for
  scripts and plugins to read JPEG XR through Theia's decoder rather than
  hdrshot's. The built-in plugins are part of Theia now and decode with
  its own decoders, in the viewer and in `theia-cli`.
* **Android viewer.**

---

## Known Gaps in the Current Code

Left from phase 1 (2026-12-12). None blocked it.

* **Drag and drop on Wayland (FR-4.4).** winit 0.30 has no file drop on
  Wayland. Images open from the file dialog, Go to folder or the command
  line. Waits for egui to move to winit 0.31.
* **The window icon on Wayland.** winit 0.30 ignores it there. winit 0.31
  sends it through `xdg-toplevel-icon-v1` (winit PR 4288), so this also
  waits for egui to move to winit 0.31.
* **HDR on other Linux setups.** Only KWin with NVIDIA's driver was
  tried. Other compositors' handling of the PQ reference white, and
  Mesa's drivers, are untried.

Opened since:

* **Difference's steps aren't checked by eye (FR-6.4, 2026-12-23).** The
  limits between them, 2, 4, 8 and 16 in ΔE ITP, and so what counts as
  clearly different, are a first guess from a few conversions. The user
  has to look at more files with them.
* **SDR to HDR's memory on large images (FR-7.5, 2026-12-19).** GMNet's
  features are worked out whole, at a quarter of the image's width and
  height, so its memory grows with the image: 173 MB at 1.6 megapixels,
  730 MB at 12 and 2.8 GB at 48, which takes 27 seconds. They could go
  in bands as the last layers do: the global branch reads only the
  thumbnail, and each layer of the image's branch looks one pixel around,
  so bands would overlap by about 40 rows of features, a fifth more work
  at bands of 200. `theia-cli` converts up to 4 images at once, so a
  folder of 48-megapixel photos can take 11 GB: give it `--jobs 1` on a
  machine with less memory. On 12 of the gallery's images, 4 at once
  were only 13% faster than one at a time.
* **SDR to HDR's base is encoded again.** The base is a new JPEG of the
  image, at the base quality, even when the image is a JPEG already, so
  a JPEG loses a little more: at 95, about 1 code on average. Keeping its
  bytes would need the map added to the JPEG as it is, with its own
  metadata kept.
* **SDR to HDR leaves out what Ultra HDR can't hold.** Ultra HDR has no
  alpha, so a transparent image's alpha is dropped, and the base is
  sRGB, so colors outside it, in an Adobe RGB or Display P3 image, are
  clipped.
* **SDR to HDR runs on the processor only.** GMNet in Theia has no GPU
  path; at about 0.5 seconds a megapixel, a folder of photos is a batch
  to leave running rather than a wait.
* **Tools without settings can't use the temporary folder (FR-7.6,
  2026-12-22).** Write to is in the dialog, and a tool that runs at once
  has none. Nor can a tool with no `output`, a detached one, or one
  whose command doesn't use `${output}`: Theia can't move what they
  write. A switch for all the tools in the ⋯ menu would cover the first
  kind; it needs a mockup.
* **The temporary folder on Linux is in `/tmp` (FR-7.6).** Many
  distributions put `/tmp` on tmpfs, so files tried there take memory
  until Theia deletes them or the machine restarts. And every account
  on the machine shares `/tmp`: another one could make `/tmp/theia`
  first, then read what Theia writes there or plant links that make it
  overwrite the user's files. A folder of the user's own, such as one
  in `~/.cache/theia`, would end both.
* **A set keeps its images and labels only (FR-6.5, 2026-12-24).** Left out
  to keep sets simple: the alignment, the original chosen for Difference
  and which images are off the screen. So a set of shots that don't line up
  has to be lined up again each time. Nor does a new order alone count as a
  change: remove the set with ✕ and save it again to change its order.
* **A set shows from one folder (FR-6.5, 2026-12-24).** It belongs to the
  folder that holds all its images. When they come from two game folders,
  that is the folder above both, and opening either game shows nothing
  of it.
* **When sets can't be saved (FR-6.5, 2026-12-24).** A program killed half
  way through a change leaves `theia-sets.toml.new` behind. Until it is
  deleted, no set of that folder can be saved: Theia says so and names the
  file, but takes five seconds over each try, also when it closes. It
  doesn't delete the file itself: two changes that wait could both do so,
  and one would be lost. There, and in a folder that can't be written to,
  a label typed in a set goes from the screen again, with only the warning
  in Compare's line to say why.
* **An image deleted outside Theia while its set shows (FR-6.5,
  2026-12-24).** Compare still has the image, so it takes the images for
  others than the set's: it offers Save as set, and labels typed from then
  on aren't kept until that is pressed or the set is opened again.
* **Versions are looked for in one folder (FR-4.6, 2026-12-23).** A
  conversion in its own `conversions-…` folder isn't found as a version of
  its original. The run's notice compares the two.
* **Links are followed in the library, not everywhere (FR-4.1,
  2026-12-31).** Go to folder doesn't look inside linked folders, and a
  `theia-cli` batch over a folder skips linked images.
* **A link can come back from the Trash as a copy (FR-4.1, 2026-12-31).**
  On Linux, a link on a drive whose top folder can't be written to, and
  which has no Trash of its own, goes to the home Trash as a copy of its
  image. Put back then restores the copy, not the link. The image the link
  led to isn't touched.
* **Folders with the same name share a temporary folder (FR-7.6).**
  Theia's temporary folder sorts files by the name of the image's
  folder alone, so two folders with the same name, such as two games'
  `Screenshots`, share one there. Two images with the same file name,
  converted at the same settings, then write one file, and Keep on the
  first one's notice moves the second one's file next to the first
  image. Captures named by date and time rarely meet this. A short hash
  of the folder's whole path in the name would end it, at the cost of a
  longer path in the dialog.
* **The HDR and SDR filters move the page in a big folder (2026-12-31).**
  In a folder of more than 1,000 images, picking one makes the thumbnail
  of every image, as only that tells how bright an image is. The images
  join the page as they are read, each in its sorted place, so those on
  screen are pushed down and the scroll bar moves until the folder is
  read. The start of a file may be enough to tell that an image is SDR,
  which would spare most thumbnails; that isn't tried, nor is how long
  28,500 files would take. Holding the images on screen in place as the
  page grows would end the jumping alone. Left as it is by the user's
  choice.
