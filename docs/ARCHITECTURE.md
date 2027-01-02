# Theia Architecture

This document describes Theia's architecture, as built in phase 1 of
[requirements.md](../requirements.md). Current Code Versus Target, near the
end, lists anything built short of its target.

Code and tests are authoritative. This document describes structure and
responsibilities, and deliberately avoids naming individual fields, enum values
or line-level details.

## Overview

Theia is two programs built on shared library crates:

* **The viewer** (`theia-gui`) is one desktop app with a library view, an
  image view and a compare view. It runs on Windows and Linux.
* **The inspector** (`theia-cli`) is a small command-line tool that prints a
  file's metadata and color description, converts images as the viewer's
  plugins do, and keeps a folder's sets, without a GPU or display.

Theia writes SDR JPEGs with its SDR look and Ultra HDR JPEGs itself, and
turns SDR images into Ultra HDR with GMNet. hdrshot writes the AVIF to
keep, and the viewer runs it as a tool (see Conversion below).

```text
                 theia-core
          color math, CPU reference
                     |
                theia-codecs
                  decoding
             /               \
   theia-render-wgpu      theia-plugins
   GPU resources,          conversions
   surface selection      /           \
             \           /             \
               theia-gui            theia-cli
                 viewer        inspector, batches
```

Both programs also use `theia-sets`, which stands by itself: it reads and
writes a folder's sets.

### Dependency rules

* `theia-core` depends on no image, GPU, windowing or UI crates.
* `theia-codecs` depends on `theia-core` and codec libraries only.
* `theia-render-wgpu` adds `wgpu`, and on Linux `ash` (the Vulkan bindings
  wgpu itself uses) for HDR metadata. Never windowing or UI crates.
* `theia-plugins` depends on `theia-core`, `theia-codecs`, a JPEG encoder,
  `jiff` for the local time, `rayon`, and `matrixmultiply` for GMNet's
  convolutions. Never GPU, windowing or UI crates.
* `theia-sets` depends on `toml_edit` only, which keeps the comments of a
  file it changes.
* `theia-gui` is the only crate that uses `winit` and `egui`.
* `theia-cli` never depends on `theia-render-wgpu` or `theia-gui`, so the
  inspector and its batches run without a GPU or display.
* Every dependency must have a permissive license: MIT, Apache-2.0, BSD or
  zlib. No GPL or AGPL. The JPEG encoder's code from the Independent JPEG
  Group is under the IJG license, which asks only for a note in the docs;
  the README has it.

## Crates

| Crate | Responsibility |
| --- | --- |
| `theia-core` | Primaries, white points and gamut matrices. Transfer functions, including sRGB, Rec.2020, PQ and HLG. ICC tone curves. How different two colors look. The CPU reference for all color math. |
| `theia-codecs` | Decoding every supported format into the shared decoded-image model. Reading color metadata such as CICP and ICC, and EXIF. Statistics and histograms of a decoded image. Where and how much a copy differs from its original. Downscaling and thumbnail generation. No encoders. |
| `theia-render-wgpu` | Surface selection, the HDR image pipeline and shader, image textures, and the pipeline that draws Difference's maps. |
| `theia-plugins` | Theia's plugins: each a settings page, as data, and a function that converts one image: an SDR JPEG with the SDR look, an Ultra HDR JPEG with it as the base, and an Ultra HDR JPEG of an SDR image, its gain map from GMNet. Batches of many images. No UI. |
| `theia-sets` | A folder's sets, the images kept together for comparing: the one file they are in, read, and changed one set at a time. |
| `theia-gui` | The window, event loop, views, worker threads, caches, external tools, the plugins' dialog and UI. |
| `theia-cli` | Printing a file's metadata, color description and EXIF. Converting files, folders and patterns with the plugins, their settings given as flags. Adding, listing and removing a folder's sets, for an agent or a script. |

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
* **A gain map,** for Ultra HDR and ISO 21496-1 JPEGs: the map's 8-bit
  values as stored, often smaller than the image, and the numbers that turn
  them into gains.

There is no full-size linear copy. The pixel inspector converts one pixel on
demand, and the viewer uploads the native samples to the GPU and converts them
in the shader.

## Color Pipeline

Linear scRGB is the working space: sRGB primaries with a D65 white, where 1.0
equals 80 nits and values above 1.0 are HDR headroom.

```text
Display (GPU, every pixel):
  native samples -> transfer decode -> gain map -> luminance scaling -> gamut matrix -> SDR look or clip -> scRGB surface

Pixel inspector (CPU, one pixel):
  native sample -> transfer decode -> gain map -> gamut matrix -> linear value and nits
```

The gain map step applies only to images that have one. The display weighs
it by the display's headroom; the inspector, the statistics and the
thumbnails apply all of it, so they read the full HDR picture.

The last step applies only when the window shows SDR: in SDR preview or on
an SDR display (FR-3.5, FR-3.8). With Highlights in SDR at Tone curve, HDR
light gets Theia's SDR look, the one the SDR JPEG plugin writes; with Clip,
or for SDR light, everything above SDR white clips. The look needs the
image's white, the 99.9th percentile of its mean RGB in Rec. 2020, from
the statistics, so highlights clip until they arrive. The pixel
inspector's On screen row goes through the same step.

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
the pixels on screen cannot disagree about what an image means. The color an
image shows in, how much of its gain map and its SDR look are worked out once
for both, by `Appearance` in the GUI's `inspect.rs`.

## Viewer

### Views

* **Library view:** All folders, with Recent, the folders visited last,
  above the library's folders, the ones added and kept between runs. A
  folder opened from outside the library is a visit: it shows under
  Recent until Add to library keeps it. Then the folder you open, as a
  grid of tiles: subfolders first, then
  images, sorted by name or capture time (the file's modification time) and
  filtered by name and by HDR or SDR. New captures appear within two
  seconds. Opening an image switches to the image view, which steps through
  the folder in the library's order, and marking images adds them to the
  comparison. Tabs at the top, Library, Image and Compare, switch between
  the three views. Go to folder (Ctrl+P) finds any folder with images under
  the library's folders and the visits by name or path, from any view.
* **Image view:** one image with fit-to-window, 1:1, zoom and pan, and a
  details sidebar with the pixel inspector, a histogram, statistics, pinned
  pixels, and the image's color and file facts. Under its bar is the strip
  (since 2026-12-23): previews of the folder, or of the versions of the
  shot, the files that show the same thing by their names.
* **Compare view:** up to 8 marked images, up to 4 at once in a split, side
  by side or a grid, with one shared zoom and pan state, and Space flipping
  through them. The marks are the comparison, one list kept when the folder
  changes. Each image can be scaled and offset to line up with the
  others. With nothing marked, it compares an image with its other format,
  such as a converted file against its original. Its strip has previews of
  the comparison's images. Since 2026-12-24 a folder can keep sets, and
  Compare goes from one to the next (see Sets below). Difference (D) turns
  the copies into maps of where they differ from the original, in every
  layout and in the strip, each with its number (`difference.rs`, and
  `views/difference.rs` for what shows).
* **Settings:** a view of its own behind the gear at the top bar's right
  end, under the same top bar, with two tabs: Tools, the tools file, and
  since 2026-12-22 About, the build, the display and graphics card, and
  where Theia keeps its files (`about.rs` gathers them).
* **The plugin dialog:** a plugin's or a tool's settings, over any view,
  with the window dimmed behind it. While it shows, keys go to it alone.

`views/top_bar.rs` draws the bar every view has, with its tabs, and each
view adds its own controls. The image and compare views share the zoom
button and HDR | SDR (`views/controls.rs`). Every control says how wide it
gets before it is drawn, in any state, so a view can choose what fits the
window's width and then hold still. `views/bar_tests.rs` checks both bars
at each width, with the fonts of both systems and the strip open and
folded.

`views/strip.rs` draws the strip: the row, the line it folds into, how the
film moves, and the page tone behind the bar too, as the folded line lies
on the bar's edge. What a film shows, and what a click on it does, comes
from its view through the `Film` trait. The image view's is in the same
file, and Compare's is in `views/compare_strip.rs`. The previews are drawn
beneath the UI, as the library's tiles are, so the page tone is a mesh with
a hole for each. `versions.rs` finds the versions of a shot, with no UI: the
images of its set, or else from the names alone. The session finds them
again when the image, the folder's files or its sets change: about 1 ms in a
folder of 10,000 images (2026-12-23). When each file was written, which puts
renders in order, comes from the watcher's listing, so the UI thread doesn't
ask the disk. Until the first listing, just after an image is opened from
outside, they go by their names.

### Sets

Built on 2026-12-24 (FR-6.5). `theia-sets` says how a folder's file,
`theia-sets.toml`, is written, for both programs. A set is its images: a
change finds it by them, not by its place in the file, so Theia and an
agent can change the same file one after the other. A change reads the file
again, touches its one set and writes the file whole, through another
beside it. There is one of those at a time, so changes made at the same
moment take turns. Of the labels, a change writes only those it changes, so
one that an agent gave meanwhile stays, and a set removed meanwhile isn't
brought back by a label. A file with a mistake in it is never written over.
One that names an image outside its folder has a mistake: just looking for a
file on a server would send that server the user's sign-in.

In the viewer, `sets.rs` has the sets of the folder at hand, as the watcher
last read them, and `views/sets.rs` draws Compare's line and the library's
button. While Compare shows a set, its images are the comparison and the
marks wait beside it, so everything in Compare works on a set as on marks.
An image can be in several sets: the strip and C both take the one last
compared or gone through, which `sets.rs` remembers, or else the first. A
saved set changes in three places only: when it is saved, when a label in it
was typed, and when it is removed. Anything else that changes the images on
screen leaves them different from the set, and Compare then offers to save
them.

### Threading

Built in steps 3, 7, 7b, 8 and 10b, and with Recent and visits.

* **UI thread.** It runs the event loop, egui and GPU submission, and it never
  decodes or reads files.
* **Decode workers.** Two workers take decode requests in priority order:
  the visible image first, then its neighbors in the folder and among its
  versions, the way last stepped first, then thumbnails: with their
  pixels for the tiles and previews on screen or near it, then only the
  facts (size and peak) of the rest of the folder, for its HDR count and
  filter. In a folder of more than 1,000 images that last part waits until
  the HDR or SDR filter is picked (since 2026-12-31), so opening it neither
  reads for minutes nor fills the thumbnail cache. The tiles on screen come
  first, then those nearest to it. While the grid is scrolled by more than
  a screen a second, its thumbnails are only read from the cache: one made
  then would be off the screen again. A new request replaces its queue, and
  a decoder panic becomes that file's error.
  Results return to the UI thread through a channel, and the UI thread
  uploads textures.
* **Watcher thread.** It reads the library's place when it changes, then
  again every two seconds (at All folders, Recent's folders too), and
  sends a listing only when it differs from the last, so an unchanged
  folder never wakes the window. It polls rather than
  using file system notifications: one folder every two seconds costs
  nothing, and it needs no new dependency. It reads the sets of the folder
  at hand the same way. It also writes the changes to them, in order, so
  what it reads is never older than what Theia wrote. Closing Theia waits
  for a change still to be written.
* **Index thread.** It reads Go to folder's index, every folder with images
  under the library's folders at any depth, and the visits themselves, at
  start, when those change and each time Go to folder opens. It skips hidden
  folders, and links and junctions to folders, which could lead it round in
  circles. The library's tiles do show those: they look at most two levels
  down. A linked image counts as the image it leads to in both.
* **Display thread (Linux).** It waits for the Wayland compositor's color
  management messages, on a queue of Theia's over winit's connection, and
  wakes the UI thread when the window's display changes. winit can't do
  it: when it reads only messages for other queues, it goes back to sleep
  without waking the app. The thread stops when the window closes, before
  winit closes the connection.
* **Tool threads.** Each run of an external tool has a thread per output
  stream, reading its lines, and one that waits for the process, checking
  every 100 ms whether Stop was asked. Each new line wakes the UI thread.
  A detached tool gets one thread, which only waits for it to end, so it
  doesn't linger as a zombie on Linux. A tool that takes only some images
  may first need a thread that reads the image, to see whether it is one
  of them (FR-7.7). A plugin runs on one thread of its own; it reports
  each stage as a line, checks Stop between stages, and tone-maps, or runs
  GMNet, on `rayon`'s threads.
* **Inbox thread.** It holds the one-window lock and checks every 250 ms
  for a path that a later Theia handed over, and wakes the UI thread with
  it (see One Window).
* **Recycle thread.** It moves images to the system's trash and puts
  them back, one job after another, and wakes the UI thread when each is
  done (FR-4.5). The shell can take a moment, so the window never waits
  for it.
* **Temporary folder threads.** As Theia starts, one deletes files older
  than a week from the temporary folder (FR-7.6). Keep moves a file from
  there on a thread of its own, which wakes the UI thread when it's done:
  a copy across drives can take a moment. While About shows, a thread
  measures the folder, at most every 2 seconds.
* **Statistics threads.** Once an image is decoded, a thread measures its
  histograms and statistics in one parallel pass, so they never hold the
  image back; a 4K capture takes about 12 ms. Show as measures again in the
  chosen color. Values are kept in the transfer's units, so moving SDR white
  needs no new pass. One histogram, of each pixel's mean RGB in Rec. 2020,
  is there for the SDR look's white.
* **Difference threads** (since 2026-12-23). Once Difference was on, all of
  the comparison's copies are measured against the original (FR-6.4), as
  the strip shows them all, those on screen first. They go one at a time:
  each is a parallel pass on `rayon`'s threads, about 0.1 s for a 4K pair.
  Each has a thread of its own, which wakes the UI thread when it's done.
  While an image is moved by hand, or SDR white changes, the last map shows
  until the next one is ready, and only the newest state is measured, not
  every step on the way.
* **Redraws** happen on input, when a decode, thumbnail, measurement or
  map completes, when the folder changes on disk, and during animations
  only.
  The viewer does not redraw every frame.
* **A big folder costs a frame no more than a small one.** At 240 Hz a
  frame has about 4 ms, and sorting 28,500 images took 58. So the library
  keeps its tiles, sorted and filtered, and its HDR count between frames
  (`Kept` in `library.rs`), and works them out again only when the listing,
  the sort, a filter or what is known of the images changes. The grid
  finds the tiles near the screen without going through the rest. What is
  left to read of the folder is handed to the workers once, and followed
  thumbnail by thumbnail (`ReadAhead`). While a filter reads a big folder,
  the tiles take in what was read twice a second. Nothing drawn each frame
  may go through every image of the folder.
* **Layouts settle.** A frame's layout must not change what it lays out.
  Something whose height shrinks with its width, such as the library's 16:9
  tiles, takes its width from outside its scroll area, leaving the scroll
  bar's column whether the bar shows or not. Laid out inside, a grid that
  only just overflows shows the bar, fits beside it, hides it and overflows
  again, every frame: two layouts at once on screen, never in a screenshot.
  Wrapped text is safe, because narrower makes it taller. When egui asks for
  frame after frame for two seconds with nothing else asking, the app warns
  and names the code that asked (`repaint_loop.rs`).

### Caches

* **Image cache.** The images wanted, the current one and its neighbors,
  two in the folder and two among its versions, or the comparison's and the
  next set's, are always kept, decoded and on the GPU.
  Images stepped away from stay too, so going back is instant, until those
  not wanted pass 1 GiB (as much again on the GPU, where each is uploaded
  at its own depth, with its gain map); then the longest unwanted go first. An image written
  again in the library's folder, seen by its size or modification time, is
  read again.
* **Difference's maps.** Two bytes a pixel on the GPU, 17 MB for a 4K
  image, and none kept in memory. With each goes a copy as small as a
  thumbnail, for the strip: from the large map, the shader would read
  thousands of pixels for each of a preview's. They stay while the compare
  view shows, also with Difference off again, so switching is instant;
  elsewhere they are let go, and made again on the way back.
* **Thumbnail cache.** Thumbnails are stored on disk in the platform's cache
  directory (`%LOCALAPPDATA%\Theia\thumbnails` on Windows), one file per
  image named by a hash of its path. An entry holds the source file's size
  and modification time, and one that no longer matches is made again.
  Thumbnails keep HDR range so highlights show in the grid.
  * **Format:** up to 512 × 288, averaged in linear light, 10-bit PQ
    Rec.2020 packed as RGB10A2: each pixel's difference from the one on its
    left, deflated. A 4K capture's entry is about 385 KB. The file starts
    with a version header, and a new version makes old entries be made
    again. The texture uploads as it is, and the shader draws it as any PQ
    image. Chosen over Ultra HDR JPEG: it needs no image encoder and no gain
    map to read back.
  * **Also stored:** the brightest pixel, matching the statistics pass, for
    the tile's HDR badge and the HDR filter; a flag on sources relative to
    SDR white, so their tiles follow the SDR white setting as their images
    do; whether the file is HDR; and why a file couldn't be read, so a
    broken file isn't decoded again on every visit.
  * **Size cap:** 1 GiB on disk unless `settings.toml` says more (see
    Theia's Own Settings), trimmed when the viewer starts; the least
    recently used entries go first. The trim measures the cache, and each
    entry written since adds to that count, which Settings' About shows.
  * **On the GPU:** about 256 MB of thumbnail textures beyond those on
    screen, the longest unseen let go first. The strip's previews count
    as on screen: in Compare at most 8, and in the image view up to 16 in a
    window 1440 points wide while it is open. Folded, it is one for each
    piece of the line: at most 189, about 110 MB, and at most 589, about
    350 MB, in a window 3840 points wide. The line of a bigger folder has
    no pictures.
  * **Go to folder's covers** are small SDR pictures made from the
    thumbnails, clipped at SDR white: its list floats over the library,
    where thumbnails drawn beneath the UI can't show. 64 are kept beyond
    those shown.
* **Library.** The library's folders, the visits, the last 50 folders
  visited, the place, the sort, Names, the tile size and whether the strip
  is open, in the image view and in Compare, are kept in
  `%APPDATA%\Theia\library.txt`, plain `key=value` lines. A visit stays
  while a recent folder is in it or the place is, so a visit's subfolders
  keep their top; a recent folder outside both is dropped.

### Rendering

The viewer renders with `wgpu`. One image pass draws each visible image; in
the compare view each pane's pass is clipped by a scissor rectangle, and the
split clips its two at the divider. The views only say where images go, and
`draw.rs` says how each is drawn there, for the window and for the headless
screenshots alike. The strip's previews get only a share of their light: in
the image view the less the further they are from the image on screen, and
in Compare those that aren't on screen. The shader takes it off last, after
SDR's limit or look, so white dims as well. The uniform buffer
shared by Rust and WGSL must keep identical layouts on both sides, and a
test checks its size and offsets.

While Difference is on, a copy's map is drawn in place of the copy, at the
same spot. A map pixel holds how different it is, on a log scale, and how
light the copy is there. The shader turns them into a color or a gray, so
zooming out can combine many pixels first. It shows its colors as bright as
the UI does, so they match the ones that explain them. `map_light` in
`theia-core` is the reference, and a test checks that both agree.

The images and the UI are drawn into two offscreen textures, and a last
pass composites them onto the surface:

* **The UI** is egui's sRGB-encoded 8-bit output. The composite decodes it
  to linear light at SDR white, so on an HDR surface it looks as other
  windows do.
* **The images under the UI** are held to SDR white, scaled down as a
  whole so their hue stays. A pill or name band darkens an image so its
  text reads, but HDR highlights many times brighter than white would still
  show through brighter than the text. Held to white, they look as they
  would in SDR, which the UI's tones were chosen for. Faint cover, such as
  a shadow's edge, holds them in proportion.

### Surface and Platforms

Surface selection is the only behavior allowed to differ between platforms.

* **Windows** uses a 16-bit float surface in linear scRGB when the display
  is in HDR mode. Theia asks wgpu for DirectX 12 alone (since 2026-12-22);
  left to pick, wgpu took Vulkan, which it lists first. Measured on
  2026-12-22 with an RTX 5090, a step of a window resize took about
  2.3 ms on DirectX 12 against 8 ms on Vulkan. DirectX 12 keeps its scRGB
  surface when the window moves between an HDR and an SDR display, and
  Windows converts it for the SDR one. NVIDIA's Vulkan driver offers scRGB
  only on HDR displays, so each such move changed the surface's format and
  rebuilt the image pipeline. After many fast moves Vulkan's frames also
  stalled, each waiting about 500 ms in NVIDIA's driver; DirectX 12 never
  did. Where DirectX 12 has no graphics card, as in a virtual machine, it
  offers only WARP, the processor's software renderer, or nothing. Theia
  then asks for every API: wgpu lists the cards one API at a time, Vulkan
  first, then DirectX 12, then OpenGL, and takes the first dedicated card,
  or WARP when there is none.
* **Linux** uses Vulkan with a 10-bit BT.2100 PQ surface when the driver and
  compositor offer it, for example a Wayland session on KDE Plasma 6. Not
  scRGB: the NVIDIA driver describes an scRGB surface to the compositor as
  reaching only 80 nits, below its own 203-nit white, and KWin then shows
  everything above SDR white as one tone. The images are still drawn in
  linear scRGB, into a 16-bit float layer, and the composite pass converts
  to BT.2020 and PQ. It sends Theia's SDR white at 203 nits, the PQ
  reference white, which the compositor shows at the display's SDR white.
  Where the compositor says the display has no room above SDR white, Linux
  gets an SDR surface instead. Where the driver offers scRGB but not PQ,
  Linux takes scRGB rather than SDR. With PQ, Theia also sends HDR
  metadata saying its content peaks at the display's peak; without it
  KWin assumes 10,000 nits and tone-maps the whole window, dimming SDR
  white by about half. The peak goes out in PQ nits and never above
  10,000, PQ's own limit, which a compositor may enforce. wgpu doesn't send it, so `gfx::hdr_metadata`
  turns on `VK_EXT_hdr_metadata` when it creates the device and calls it
  on wgpu's swapchain, through wgpu's `as_hal`.
* **Elsewhere** the viewer falls back to an SDR surface and shows the active
  mode in the UI.

Every surface presents with Fifo: each frame waits for the display's
refresh, without tearing. The mode a surface lists first differs by API,
and on DirectX 12 it is Mailbox, which draws as fast as the card can.

`WGPU_BACKEND`, such as `vulkan` or `dx12`, makes wgpu use the APIs it
names instead, on any system, to compare them; Theia then doesn't fall
back. About and the log name the API in use and what chose it. On Linux
Theia asks for every API, and wgpu picks Vulkan. wgpu starts every API
it is asked for before it picks a card, which costs time: on 2026-12-22,
with an RTX 5090, the first frame showed after about 600 ms with every
API, against 415 ms with DirectX 12 alone and 370 ms with Vulkan alone.
The log says when the first frame reaches the screen, and how long each
image took to decode and to upload.

Selection is renegotiated when the window is resized or moves to another
monitor. Then the viewer also reads the display's SDR white level, whether it
runs in HDR and its peak luminance:

* **Windows** gives them through its display settings, and the peak through
  DXGI, which Windows' HDR calibration sets.
* **Linux** gives them through the Wayland color management protocol
  (`wp_color_management_v1`), where the compositor offers it: the window's
  preferred image description, with the reference white as SDR white and
  the target peak. Any room above SDR white counts as HDR, such as an SDR
  display that KWin dims, keeping the rest for highlights. The compositor
  says when the window's display changes, and the display thread (see
  Threading) wakes the viewer. Without the protocol the readings are
  unknown and the surface alone decides.

On Windows a window that moves to a monitor with another scale goes where
Windows suggests. winit 0.30 nudges it elsewhere, which fights a drag, so
`scale_change.rs` hooks the window's messages; the
[README](../README.md) says more.

On Windows the window stays hidden until its first frame is drawn (since
2026-12-23). Windows would show it at once, and white, for the half
second the graphics card takes to get ready. It asks a hidden window for
no frames, so the app draws the first one by itself, then shows the
window, even if that frame was skipped. WARP finishes a frame later than
a graphics card, so there a short white flash is left.

### External Tools

Built in step 8. A tool is a command line in `tools.toml`, in the config
folder next to `library.txt`, and runs on the image view's image or a
library tile. Anything more complex is a script the command runs.

* `tools.rs` reads the file (with `toml_edit`, so a problem names its
  line), splits a command into words by its quotes, fills in `${input}`,
  `${output}`, their parts, `${plugins}` and a setting's `${key}` inside
  each word, adds the settings the command doesn't place as `--key value`
  flags, and checks the output isn't the image. No shell runs a command,
  so a path with spaces, `'` or `&` stays one argument. It has no UI, so
  tests cover it all.
* `accepts.rs` reads a tool's `accepts` line and says whether an image
  fits it (FR-7.7, 2026-12-28). What Theia knows of an image is a `Kind`:
  whether it is HDR, from the decoded image or its thumbnail's facts, and
  its format, from the extension as in the library. So the answer is yes,
  no or not known yet, and the menus grey a row only on a no.
* `launch.rs` starts what a menu or the dialog asks for, a tool or a
  plugin (see below). It saves what the dialog chose for the next time and
  starts the run, or has a notice say why it can't. When it isn't known
  yet whether a tool takes the image, the run reads the image first. It
  needs no window, so its tests start real runs.
* `runs.rs` starts a prepared tool in the image's folder and follows it on
  the tool threads above. Success is exit 0 with the output written: its
  size, modified time or change time differs from before the run. Stop
  ends the tool and what it started: a job object on Windows, a process
  group on Linux. Tools still running when Theia's window closes are
  left to finish: the process stays, without its window, reading what
  they print until they end. It waits for files Keep is moving too, as a
  move cut short would leave some in the temporary folder, to be deleted
  after a week. Each run gets an empty result file in the
  temporary folder, named in `THEIA_RESULT`, where the tool can write
  `output=<path>` lines; the files named take the place of its output.
  A plugin runs through the same runs, as a function on a thread rather
  than a process, so its notice, Stop and Compare work as a tool's do.
* `views/tools.rs` draws the run notices and the image view's ⋯ menu,
  with what to do with the file above the tools, and `views/settings.rs`
  the Settings view. The app reads the file again when it changes on disk,
  looking at most once a second. A tool's dialog that is open then stays
  with its tool, which it knows by its name (`ToolId`), and closes when
  that has gone. When a run is done, the app forgets the output's decoded
  image and thumbnails, so it is read again.
* A finished run's Compare marks the image and its output and splits
  them. When one is a whole multiple of the other's size, such as an
  upscale, the smaller is scaled up to line them up once both are read.

Started without a tools file, Theia writes one with an hdrshot command
for the AVIF to keep. Other tools, such as an AI enhancer, are added the
same way.

### Plugins

Built in steps 10b and 10c (FR-7.5), and SDR to HDR on 2026-12-19. The
plugins themselves are in
`theia-plugins`: each is a settings page, as data, and a function that
converts one image. [PLUGINS.md](PLUGINS.md) describes them.

* `builtins.rs` lists the plugins for the menus, gives each its page,
  the images it converts, its output and the work to run, and writes Copy
  command's `theia-cli` line, quoted for PowerShell on Windows and for
  sh elsewhere. A plugin also refuses the wrong images itself, once it has
  read one, so it needs no check before it starts.
* `remembered.rs` reads and writes `plugins.toml`: the values last chosen
  for each plugin and each tool that asks. It keeps sections it no
  longer reads, such as hdrshot's path from before step 10c.
* `views/dialog.rs` draws the dialog, for a plugin or for a tool that
  asks for settings, and holds the page's keys back while it shows.
* The Python plugins of steps 8c and 8d were removed on 2026-12-12. Tools
  file lines that run them are left out of the menus, and
  `${plugins}` still names the folder they were written to.

The config folder (`%APPDATA%\Theia`, `~/.config/theia`) holds
`library.txt`, `tools.toml`, `plugins.toml` and `settings.toml`,
`window.lock` and `inbox` (see One Window), and `plugins` when Theia wrote
its Python plugins there before step 10b.

### Theia's Own Settings

Since 2027-01-02, `own_settings.rs` reads and writes `settings.toml` in
the config folder. It holds one setting so far: `thumbnail_limit`, the
thumbnail cache's size cap in GB, 1 without the file.

* **Made when first needed:** Settings' About tab writes it when a limit is
  chosen. Only the value is changed, so comments and other keys stay.
* **Read again** when it changes on disk, as the tools file is. The cache
  is trimmed only at a start, so a lower limit deletes nothing before that.
* **A mistake** in it is shown in About, and leaves no limit to trim by, so
  a typing error never deletes thumbnails. Choosing a limit mends it; a
  file too broken to change one value in is first copied to
  `settings.toml.old`.

### Write to a Temporary Folder

Added on 2026-12-22 (FR-7.6). The dialog's Write to sends a plugin's
file, or a tool's, into Theia's temporary folder instead of next to the
image, for trying settings. `temp_folder.rs` holds what that needs:

* **Where:** `%TEMP%\Theia` on Windows and `/tmp/theia` elsewhere, then
  the image's folder's name, then the file's path from the image's
  folder, as it would be next to the image, so Keep knows where each
  belongs. Images from two folders with the same name share one there:
  see requirements.md's Known Gaps. A run's `Destination` holds its file's
  path and, in the temporary folder, where Keep moves it. No run starts
  when either is the image itself.
* **Remembered** in `plugins.toml`, as `write-to = 'temp'` in the
  plugin's or tool's section, saved with its settings when it runs.
* **Which tools:** only one with a dialog, whose command writes through
  `${output}` and which Theia waits for. `tools::temp_blocked` says why
  another can't, and the dialog shows that in place of the choice.
* **Files a tool names** in its result file can differ from its output in
  name and type. When the run ends, `temp_folder::moves` works out on the
  run's thread where each belongs: the folder of the output stands for
  the folder it would have had next to the image, and a file in it, or in
  a folder inside it, keeps its place and its name.
* **Keep:** a run there knows where its file would have gone. Keep, on
  its notice or K, moves the file there, through a copy when the two are
  on different drives, as `/tmp` often is on Linux. Only the output
  Theia named replaces a file of its name. A name the tool picked can be
  another file's, or the image's own, so when it is taken, the file gets
  a number, "shot (2).png". Of several files, one that can't move doesn't
  hold the others back, and Keep pressed again moves what is left. The
  app then has the session follow each file, in the images stepped
  through and in the comparison, and reads both places again. It does so
  even when the notice was closed while the file moved.
* **Cleaning:** at each start, files older than a week go, then the
  folders that leaves empty. A file's age is its newest time: modified,
  created, and on Linux changed, since hdrshot gives its file the
  image's modified time.

### Move to Recycle Bin

Built in step 8b (FR-4.5). `recycle.rs` moves images to the system's
trash, the Recycle Bin on Windows and the freedesktop Trash on Linux,
through the `trash` crate, on the recycle thread. It keeps the last move
for Undo, which puts each image back from its newest entry there. On
Windows it moves only files on fixed drives, as Windows deletes files on
network and removable drives for good. Once a move is done, the session
steps on and the moved images leave the comparison, the app forgets their
decodes and thumbnails, and the watcher reads the library's place again.
`views/recycle.rs` draws the notice, and the move itself is a row in the
image view's ⋯ menu and in the library's menu and marking bar.

### One Window

Added on 2026-12-21, with Recent and visits. `instance.rs` keeps one
window: the first Theia locks `window.lock` in the config folder, and the
system lets go of the lock when the process ends, however it ends. A
later Theia finds it locked, writes what it was given into `inbox`, as a
`.part` file renamed to `.open` once written, and exits. The request
holds the path and the Wayland activation token its launcher gave it. On
Windows the later Theia first lets any process take the foreground, as
only the process the user started may otherwise.

The running Theia's inbox thread holds the lock from then on. It checks
the folder every 250 ms and wakes the UI thread for each request, which
opens the path and brings the window to the front through `front.rs`:
`focus_window` on Windows and X11, and on Wayland, where winit's
`focus_window` does nothing, `xdg_activation_v1` with the token, or a
request for attention without one. When the window closes, the thread
stops and lets go of the lock, so a Theia started while tools finish
opens a window of its own. A request written in the last look's 250 ms
stays in the inbox and is lost.

A Theia that takes the lock clears requests older than 10 seconds, left
for a window that has closed, and opens the younger ones: Explorer starts
one Theia per file when several are opened at once. `--new-window` skips
all of it, and so does a failed hand-over: then the later Theia opens a
window of its own. Two windows still save the library file over each
other, the last to close winning.

### Version and Build Stamp

Added on 2026-12-22. Every crate takes its version from
`[workspace.package]` in the root `Cargo.toml`: bump it there.
theia-gui's `build.rs` stamps each build with `git describe --always
--dirty --abbrev=7` of the checkout, its branch and the day it was built
(UTC), as `THEIA_VERSION` (such as "0.2.0 (b5a8315-dirty)"),
`THEIA_BRANCH` and `THEIA_BUILT`. `--version`, the "Theia starting" log
line and Settings' About show them. The script runs again when HEAD
moves or a file under `crates/` changes, so "-dirty" and the day stay
right; it doesn't watch git's index, which `describe --dirty` rewrites.
Built outside git, the version shows alone.

About also shows what Theia draws with, read in `about.rs` and kept on
the app: the graphics card from wgpu's adapter info, with its driver's
number, which Vulkan gives and which on DirectX 12 is worked out for
NVIDIA from the file version (32.0.16.2147 is 621.47); the graphics
API and what chose it: `WGPU_BACKEND`, with its value, Theia, or wgpu,
and why where DirectX 12 found no card; the surface; the
display's SDR white and peak as the system reports them, set before each
frame as they can change; the config and cache folders; and the
thumbnail cache's size. Copy details copies the build, the system and
the display as text for a bug report, and leaves the folders out, as
their paths hold the user's name. Open folder opens a folder itself, or
the nearest one above it that exists (`reveal::open_folder`).

### No Console Window on Windows

Added on 2026-12-21. theia.exe is a windowed program on Windows
(`windows_subsystem` at the top of `main.rs`), so Explorer, its menus
and shortcuts start it without a console window. Test builds keep the
console. A windowed program has no console of its own, so `console.rs`
borrows the terminal Theia was started from, before anything prints:
the log, `--help`, `--version` and argument errors still show there,
and output sent to a file or a pipe keeps going there. A terminal
doesn't wait for a windowed program, so the prompt comes back at once
and later log lines print over it; `cargo run` still waits. Ctrl+C
typed at that prompt is meant for the shell, so Theia ignores it, with
a handler rather than by turning Ctrl+C off, which the tools it starts
would inherit.

## Conversion

Theia writes SDR JPEGs itself (`theia-plugins`, step 10b): it decodes with
its own decoders, tone-maps with `theia-core`'s SDR look, the one SDR
preview shows, and encodes with `jpeg-encoder`. The viewer and `theia-cli`
run the same code, so a batch writes the files the dialog would.

Theia writes Ultra HDR JPEGs itself too (step 10c). The base is the SDR
JPEG, made in the same pass, and the gain map, a channel per color, is
the ratio of the HDR light to the base's, in stops, per pixel or per
block. `ultra_hdr/container.rs`, adapted from hdrshot's writer
(Apache-2.0, its notice beside it), puts the two JPEGs in one file with
MPF, `hdrgm` XMP and ISO 21496-1 metadata, which Theia's own reader
reads back in the tests.

SDR to HDR, added on 2026-12-19, writes Ultra HDR the other way, from
an SDR image (`sdr_to_hdr/`). The base is the image itself, in sRGB,
and the gain map is what GMNet predicts, the same in each channel.
GMNet's gain multiplies a pixel's light, so the file's offsets are 0,
not the 1/64 the Ultra HDR plugin writes, and it shows GMNet's HDR
picture exactly: black stays black. Both plugins hand a base and a gain
map in stops to `ultra_hdr::encode_pictures`, which quantizes the map
and writes the two JPEGs and the container, so they share one writer.

GMNet is ported to Rust from its PyTorch code (MIT) and runs on the
processor: convolutions as matrix products with `matrixmultiply`, in
bands of rows on `rayon`'s threads, and the network's weights built into
the binary (7.7 MB). Its features are worked out whole, at a quarter of
the image's width and height, but its last layers, at half and 64 to 256
deep, go in bands of 64 rows, so they never hold more than a band: a
1672 × 941 image takes 0.8 seconds and at most 173 MB. The tests compare
it with GMNet's own code, through data `scripts/gmnet_reference.py`
writes into `test_assets/gmnet/` (see GMNet in PLUGINS.md).

All three plugins' JPEGs say in EXIF how they were made (`exif.rs`):
Software is Theia and its version, and ImageDescription the plugin and its
settings, under the image's own description if it has one, so a file made
in steps lists them. The date (since 2026-12-13) is the image's own
DateTimeOriginal, or without one its modified time, as NVIDIA's JPEG XR
captures carry no date: DateTime, DateTimeOriginal and DateTimeDigitized in
the local time then, and EXIF 2.32's OffsetTime tags. Without it Google
Photos dates an upload by the upload day. The camera and the exposure are
passed on too (since 2026-12-29). The location, the thumbnail, the
Orientation, which is applied already, and the maker's own data are not.
The segment goes right after JFIF, before XMP,
ISO 21496-1 and MPF, as libultrahdr orders them, and the encoder adds it
before MPF's offsets are worked out, so they count it; EXIF added to a
finished file would break them. `jiff`, which theia-gui already built
through `trash`, gives the local time and its offset.

hdrshot (Apache-2.0, Rust) converts JPEG XR captures to 10-bit PQ Rec.2020
AVIF for keeping, on Windows and Linux. Its accuracy and recommended
settings are recorded in [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md).
The viewer runs it as an external tool, and checks its output against the
original in the compare view.

## Format Support

| Format | Use | Status |
| --- | --- | --- |
| JPEG XR, scRGB float | NVIDIA and Windows HDR captures | Implemented with the `jxr` crate (pure Rust, MIT or Apache-2.0), the decoder inside hdrshot. Float files are linear scRGB, stored as 16-bit float (32-bit values beyond its range are clamped); 8-bit RGB files are sRGB or their ICC profile. The file's orientation is applied. Fixed-point, 16-bit integer, gray and RGBE files are reported as unsupported, not damaged. A test checks an NVIDIA capture against the Windows imaging codec's decode. A 4K capture decodes in about 0.15 s. |
| AVIF, 8 to 12-bit, CICP | hdrshot output, other HDR AVIF | Implemented with `rav1d` (BSD-2) and a container reader adapted from hdrshot (Apache-2.0). Reads CICP, ICC, content light level, mastering display, grids, rotation, mirroring and alpha. |
| PNG, 8 and 16-bit | SDR images, HDR with `cICP` | Implemented, including `cICP`, ICC, sRGB and gAMA chunks. EXIF's orientation is applied. |
| JPEG, WebP | SDR images | Implemented. EXIF's orientation is applied. |
| Ultra HDR gain-map JPEG | hdrshot sharing copies, phone HDR photos | Implemented with a reader adapted from hdrshot (Apache-2.0). Reads ISO 21496-1 and `hdrgm` XMP metadata, and the base through its ICC profile. The map stays as stored and the shader applies it, weighted by the display's headroom. Apple's own gain maps are left out. |
| Gain-map AVIF | Phone HDR photos | Deferred. |

EXIF (added on 2026-12-29) is read in all of them by Theia's own reader,
`exif/` in theia-codecs, as part of decoding: it takes microseconds, and
the orientation is needed then. `container.rs` finds it: JPEG's APP1, PNG's
`eXIf`, WebP's `EXIF` chunk, AVIF's `Exif` item, and in JPEG XR, which is
laid out like TIFF itself, the file's own directories, without the tags
that only describe the pixels. A file from anywhere may lie, so every
offset is checked, directories go three deep at most, and the tags and
bytes kept are limited. An AVIF's EXIF orientation isn't applied: the
format says it with `irot` and `imir`. Tests read files Pillow wrote
(`scripts/make_exif_assets.py`) as a second opinion.

## Current Code Versus Target

None since the Python plugins were removed on 2026-12-12. A row goes
here when a feature is built short of its target.

## Related Documents

* [COLOR_ENGINE.md](COLOR_ENGINE.md) explains color science concepts.
* [HDR_AND_SDR.md](HDR_AND_SDR.md) is a primer on brightness: nits, SDR
  white, PQ, HDR to SDR conversion, gain maps and displays.
* [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md) records conversion
  experiments and tool evaluations.
* [GPU_MEMORY.md](GPU_MEMORY.md) explains uniform buffer layout rules.
* [PLUGINS.md](PLUGINS.md) explains Theia's plugins and adding one, tools
  that ask for settings, and the result file a tool writes.

COLOR_ENGINE.md and GPU_MEMORY.md predate this architecture. Where they name
specific fields, file paths or numeric selectors, they may be out of date, and
the code wins.
