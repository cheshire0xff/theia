# Phase 1

Phase 1 of [requirements.md](../requirements.md) was done on 2026-12-12,
with every step built and tried on Windows and on KDE Plasma on Linux.
This file was its plan and is now its record: what each step built, and
the choices made along the way. Code comments and other docs cite its
steps by number, such as "step 8". It is no longer updated. What phase 1
left for later is in requirements.md, under Known Gaps in the Current
Code.

## Progress

* Done: Rust 1.100, the HDR test chart in `test_assets` (PQ PNG, AVIF q98 and
  Ultra HDR, every level a known number of nits), the `cargo deny check
  licenses` allowlist for NFR-3.1, and steps 1 and 2. `cargo deny check
  licenses` passes.
* The UI design ([design/README.md](design/README.md)) was approved on
  2026-12-03, and step 3 was done the same day: on an HDR display the PNG
  and AVIF charts show the word and circles, and comparison folders flip
  without waiting. The Ultra HDR chart waits for gain maps (step 9).
* Step 4 was done on 2026-12-03: the NVIDIA capture matches the Windows
  decode, and decodes in about 0.15 s.
* Step 5 was done on 2026-12-04, with the display-peak override in the
  Viewing tab as the user chose.
* Step 6 was done on 2026-12-04.
* Step 7 was done on 2026-12-05, after a try in a real window. It found a
  flickering mark circle, HDR highlights outshining badges and names, and
  the window lagging while dragged, all fixed.
* Go to folder was designed and approved on 2026-12-05, because reaching a
  folder took several clicks, and built the same day (step 7b). A try in a
  real window found its field running into the title bar, because the top
  bar's contents sat at its top. They are now centered, and on Windows 11
  the title bar takes the page tone.
* HDR was first tried on Linux on 2026-12-05 (see Linux below). It works
  on a KDE Plasma 6 Wayland session with an NVIDIA card, through a PQ
  surface, and the label follows the display under the window. Theia
  sends HDR metadata so KWin doesn't tone-map its window a second time.
* Step 9 was done on 2026-12-05, before step 8, because step 8's hdrshot
  Ultra HDR preset opens its outputs in the compare view, and checking
  them there needs gain maps. It was done on Linux.
* Step 10, a tone-curve SDR preview, was added on 2026-12-05 as the last
  step, because clipping shows what an SDR screen loses but not what an
  SDR copy looks like.
* Step 8 was designed and its mockup approved on 2026-12-06: a tool is a
  command line in a file, and anything more complex goes in a script.
  Settings, new with it, is a view of its own behind the gear.
* Step 8 was built and tried in a real window on Windows on
  2026-12-06. The try found hdrshot refusing a `--name` without `{name}`
  and a problem's warning icon over its text, both fixed.
* Move to Recycle Bin (step 8b) was designed, approved and built on
  2026-12-06, because tool experiments leave images to throw away. It
  was tried in a real window on Windows the same day. The try found a
  thumbnail that still said the file was missing after Undo, fixed. A
  review on 2026-12-10 found five problems worth fixing, all fixed: a
  held Del, Undo where a file of the same name came back, Undo leaving
  All folders, thumbnails made again after a decoder crash, and a notice
  naming two images in different folders as one. It was tried on KDE
  on 2026-12-12 and works there (see Linux below).
* Plugins (step 8c) were built on 2026-12-10, because comparing hdrshot
  at several SDR whites meant editing the tools file each time, and each
  run overwrote the last. The plugin was tried on Windows the same day.
  Its try on KDE was dropped: the Python plugins went in step 10b.
* On 2026-12-11 an SDR look was chosen for Theia, after recreating
  Zonerama's SDR and comparing curves on captures from several games (the
  SDR Tone Mapping section of
  [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md)). hdrshot's SDR
  curve lost to it, so step 10 now uses the chosen look, and step 8d, a
  plugin that writes SDR JPEGs with it, comes first.
* Step 8d, the SDR JPEG plugin, was built on 2026-12-11, with the
  shared settings form and CI for the plugins (ruff, mypy and pytest on
  Windows and Linux). Its try from Theia's Tools menu was dropped: step
  10b replaced it with a Rust one.
* On 2026-12-11 the built-in plugins were planned to move inside Theia,
  in Rust, after step 10 (step 10b): the look then exists once, in
  `theia-core`, and settings are asked in a dialog in Theia rather than
  in a terminal.
* Step 10 was designed and its mockup approved on 2026-12-11, and built
  the same day: SDR preview, and SDR displays, roll HDR highlights off
  with Theia's SDR look by default, and Viewing's Highlights in SDR
  switches to clipping. It was tried in a real window on KDE on
  2026-12-12 and works.
* Step 10b was designed and its mockup approved on 2026-12-12, and built
  the same day: SDR JPEG and Ultra HDR are part of Theia, in Rust, with a
  settings dialog, and `theia-cli` converts folders with them. The same
  day the user tried the dialogs on Windows and found the Rust and Python
  SDR JPEGs alike by eye, and the Python plugins were removed. The same
  day it was tried on KDE, with step 10c's Ultra HDR, and works.
* Step 10c, approved on 2026-12-12 as the step after 10b, was built the
  same day: Theia writes Ultra HDR files itself, with the SDR JPEG as
  the base and a gain map with a channel per color, and no longer runs
  hdrshot for them. The same day the user tried it on Windows and found
  its files right in Theia, in Google Photos in Chrome and in Google
  Photos on Android, in HDR; Windows Photos shows the SDR image.

## Decisions

1. **AVIF decoder: adapt hdrshot's reader.** hdrshot-core (Apache-2.0) has a
   small ISOBMFF parser, an AVIF reader and a wrapper around `rav1d` (BSD-2,
   pure Rust). Copy and adapt those modules, keeping their license notice. They
   already read hdrshot's own files, and its gain-map reader serves step 9.
   Depending on hdrshot-core directly would pull in screen capture, audio, an
   AV1 encoder and several other codecs.
   The alternative, `avif-decode` (BSD-3) with `avif-parse` (MPL-2.0), exposes
   neither CICP nor ICC from the container, so that part would still need
   writing, and MPL-2.0 is outside the NFR-3.1 list.
2. **`rav1d` without assembly at first,** as hdrshot builds it, so no NASM is
   needed. Measure a 4K decode; if stepping feels slow, enable the assembly
   feature, which then needs NASM on every build machine.
3. **8-bit sources stay 8-bit.** That halves their memory (FR-1.5).

## Steps

### 1. Color Model and Image Model (Done)

FR-1.5, FR-1.6, FR-2.1, FR-2.2, FR-2.5, FR-2.4, NFR-5.2

* One transfer model. Each transfer knows whether it is absolute (PQ, scRGB)
  or relative to SDR white.
* The color description records where it came from: embedded, a format
  default, a viewer override, or unknown.
* Samples stay at native depth, with no linear copy.
* One CPU function gives the displayed value of a sample, another its source
  light and nits for the inspector. SDR white and exposure replace the HDR
  multiplier.
* Tests: the shader's uniform layout and constants against the Rust side,
  CPU against GPU for every transfer, and the chart's levels from PNG and
  AVIF.

### 2. Permissive AVIF (Done)

FR-1.2, FR-1.3, NFR-3.1

* The AVIF reader is adapted from hdrshot and decodes with `rav1d`; the
  AGPL `zenavif` is gone.
* It reads CICP and ICC from the container, plus content light level,
  mastering display, bit depth, chroma subsampling and range. Without a
  `colr` box it uses the AV1 sequence header.
* Tests: the chart's PQ levels within 1%, and each at the nearest 10-bit
  code, which `zenavif` missed by about one code. The existing AVIF assets
  (8, 10 and 12-bit, 4:2:0 limited range, 4:4:4) decode. Alpha is
  implemented but untested: no asset has an alpha plane linked to its still
  image. The alpha plane is turned upright by its own `irot`/`imir`; a file
  that puts them on the color item only would fail to load or misplace its
  alpha (libavif applies the color item's to both).
* A 4K release decode takes 0.4 to 0.5 s at q90 to q98, 0.85 s at q100 and
  1.15 s for 12-bit, without assembly. Fast enough for now (decision 2).

### UI Design, Before Step 3 (Done)

Approved on 2026-12-03 in [design/README.md](design/README.md) with mockups:
wallpaper_py's look; a dense, tabbed details sidebar, hidden by default,
with a histogram, statistics and pinned pixels (step 5); wheel zoom; compare
as a split with Space flipping A and B; and folders as a thumbnail grid.
Compare was redesigned and approved on 2026-12-04, before step 6: up to 8
marked images, up to 4 at once in a split, side by side or a grid, and no
pins. The library and a top bar were redesigned and approved later the same
day, before step 7: tabs (Library, Image, Compare) replace the navigation
sidebar and Back, folders open as tiles with a path to climb back up,
images are marked as in Microsoft Photos, and the marks are the comparison.
Go to folder (Ctrl+P, and a field after the tabs) was approved on
2026-12-05, after step 7.

### 3. A Usable Viewer (Done)

FR-3.4 to FR-3.6, FR-4.3 (folder stepping), FR-4.4, FR-5.1, FR-5.2,
NFR-1.3, NFR-1.4

* The look, the image view and the start page of
  [design/README.md](design/README.md).
* Decode on a worker thread, show progress, redraw only on change.
* Fit, 1:1, zoom at the cursor and pan. The pixel inspector maps the cursor
  through the viewport.
* Arrow keys step through the folder's images in name order, with neighbors
  preloaded. This makes `NNa`/`NNb` comparison folders flippable.
* The details sidebar's tabs: the pixel table, tagged versus assumed color,
  file facts, and controls for SDR white and exposure and the SDR preview
  toggle. SDR white starts at Windows' own
  SDR white level where it can be read, otherwise 203 nits.
* Open from command-line arguments, drag-and-drop and the file dialog. The
  `test_assets` dropdown goes.
* Done when the chart shows its hidden word and distinct circles up to the
  panel's peak, and the comparison folders flip without waiting.
* Left from the step 2 review: catch a decoder panic on the worker and show
  it as that file's error; shared formatting of light level and mastering
  display for the panel and CLI; build the shader uniform only on change;
  a placeholder that isn't labeled tagged; the stored bit depth of 1 to
  4-bit PNGs.

### 4. JPEG XR (Done)

FR-1.1, NFR-5.1

* Decode with `jxr`, store 16-bit float, mark it linear scRGB (absolute).
* Test against WIC: commit a small file of pixel values sampled from the WIC
  decode (`research/scripts/jxr_dump_wic.ps1`) and compare within a
  tolerance. Full-image comparison stays a research script.
* Measure decode time of the 34 MB capture. It bounds stepping speed.
* Result: 0.14 to 0.15 s for the 34 MB 4K capture in a release build, so
  stepping through captures is not held back by decoding. 577 pixels sampled
  from WIC's decode and the mean luminance (95.48 nits) match within
  half-float rounding (`jpeg_xr_capture_matches_windows_decode`).

### 5. Histogram, Statistics and Pins (Done)

FR-3.7, FR-5.3 to FR-5.5

* Read the display's peak luminance from the system (DXGI on Windows), with
  a setting to override it. Step 9's gain-map headroom uses it too.
* After decoding, one pass on the worker fills the histograms and the
  statistics: minimum, average and maximum, samples outside sRGB (a channel
  below zero in scRGB) and NaN or infinite samples. The shares above SDR
  white and above the display's peak come from a fine luminance histogram,
  so moving SDR white needs no new pass.
* The Inspect tab draws them, and the pins with their markers. Pins are kept
  in image pixels while stepping through images of the same size.
* Measure the pass on the 4K JPEG XR capture. It must not delay showing the
  image.
* Tests: the chart's statistics (its brightest level as the maximum, and
  shares above known levels), NaN and infinity counted in a small float
  image, and a pin showing the pixel inspector's values at its pixel.
* Result: the pass takes about 12 ms on the 4K capture, on its own thread
  after the image is shown. Its mean luminance and brightest pixel match
  WIC's decode. The histogram has 128 bins per doubling, read off the
  float's bits, so the shares need no transcendental math and luminance
  within 1% of a level counts as at it. DXGI reports 993.5 nits on the
  user's calibrated HDR display. `theia-cli inspect` prints the
  statistics too.
* Follow-up after review: the histogram shows the pixel under the cursor
  live, as a stem per channel up to its curve; pin rows list linear R, G
  and B; and the Encoded row shows integer codes at the file's depth.

### 6. Compare View (Done)

FR-6.1 to FR-6.3

The compare view of [design/README.md](design/README.md).

* Mark images in the image view (M) and compare them (C). With nothing
  marked, C compares the image with its other format or the next image.
* A comparison holds up to 8 images. Up to 4 candidates show in a split, side
  by side or a 2×2 grid, with one shared zoom and pan, and Space flips
  through them. Each image has a bar above it with its letter, a drop-down
  of the candidates and its options: a label, and scale and offset to line
  it up.
* The inspector lists the pixel under the cursor in every image on screen,
  in linear scRGB, and shows the histogram and statistics of the one
  picked. The analysis runs once per image, as in step 5. No pins.
* The Images tab lists the comparison: reorder, leave out, remove, add from
  the folder, a file or a drop.
* Keep a comparison's state in one plain structure (paths, order,
  candidates, labels, alignment, layout), so saving it as JSON later is a
  serialization.
* Result: the state is `Comparison` in `theia-gui/src/compare.rs`. The image
  pipeline keeps a uniform buffer per image, so each pane draws in its own
  color with its own scissor. While comparing, the viewer keeps every image
  of the comparison loaded, the ones on screen first, so flipping and
  changing candidates don't wait.
* An ignored test renders the views through the real renderer, without a
  window, into `target/screenshots`:
  `cargo test -p theia-gui screenshots -- --ignored`.

### 7. Library View (Done)

FR-4.1, FR-4.2, FR-6.1, NFR-2.1

The library and top bar of [design/README.md](design/README.md).

* **Top bar:** the Library, Image and Compare tabs replace the start page's
  navigation sidebar and the Back buttons. The output and Settings
  sit at its right end.
* **Places:** All folders (every folder opened, most recent first), a
  folder of folders as folder tiles, and a folder of images, with the path
  under the tabs to climb back up.
* **Grid:** image tiles fitted, never cropped, with the format and the HDR
  peak badge, sorted by name or capture time, filtered by name and by HDR
  or SDR. Names show on hover, in the focus ring, while filtering, or with
  Names on.
* **Marking:** the circle, Ctrl+click or M marks a tile, up to 8, and the
  floating bar compares them. Marks and the comparison become one list in
  the session, kept when the folder changes.
* **Thumbnail cache** in [ARCHITECTURE.md](ARCHITECTURE.md): keyed by path,
  size and modification time, packed 10-bit PQ with the peak stored, and
  capped on disk. Thumbnails decode on the workers after the visible image
  and its neighbors.
* **Memory:** a RAM and VRAM budget for images and thumbnails, with
  least-recently-used eviction.
* **Watching:** the open folder is watched, so new captures appear without
  reopening it.
* Tests: a cache entry made again when its file's size or modification time
  changes, a version mismatch rejected, the stored peak matching the
  statistics pass, and marks kept across a folder change.
* Result: a 4K JPEG XR capture's thumbnail takes about 10 ms after its
  144 ms decode, and its entry is 385 KB; a cached one reads back without
  decoding. Thumbnails are drawn by the image pipeline, beneath the UI,
  which leaves their rectangles uncovered. The library is in
  `theia-gui/src/library.rs`, the cache in `thumbs.rs`, the watcher in
  `watcher.rs`, and the view in `views/library.rs`. Headless screenshots
  of the library are `cargo test -p theia-gui library_screenshots --
  --ignored`.
* Choices made while building it:
  * Settings at the top bar's right end waits for step 8, which gives it
    something to set.
  * The watcher polls the place every two seconds instead of using file
    system notifications: no new dependency, and nothing to miss on network
    drives.
  * Capture time is the file's modification time. Reading the capture date
    from every file would mean opening each one.
  * Stepping in the image view follows the library's sort and filter, so
    the next image is the next tile.
  * The mouse's back button goes up a folder.
  * An opened folder's tile at All folders has "Remove from All folders" in
    its menu; its files stay.
  * Opening a single image adds its folder to All folders.

### 7b. Go to Folder (Done)

FR-4.1, FR-4.4

Go to Folder in [design/README.md](design/README.md).

* **Folder index:** every folder with images under the opened folders, at
  any depth, read on a worker at start and again whenever Go to folder
  opens. It skips the folders the library hides and doesn't follow links
  or junctions. Each entry keeps its path, image and folder counts and
  cover.
* **Recent folders:** the last visits at any depth, saved in the library
  file with the opened folders.
* **Matching and order** as the design describes, in `library.rs`, away
  from the UI so it can be tested.
* **Labels for opened folders with the same name,** used by Go to folder
  and the library's path.
* **The field and its list** in the library's top bar, the icon in the
  image and compare views, Ctrl+P everywhere, and a pasted path that opens
  a new folder. The filter's icon becomes a funnel, and the no-matches
  state gets Find folders named "…".
* Icons: Lucide's folder-search, folder-plus and funnel, with their
  license.
* Tests: matching in the name, in the path and spread out ("tlou"); the
  order; labels for two opened NVIDIA folders; a pasted path inside the
  library and outside it; recent folders kept between runs and the current
  one left out; and an index that skips hidden folders and doesn't loop on
  a junction.
* Result: the index and matching are in `theia-gui/src/library.rs`, its
  thread in `indexer.rs`, and the field, icon and list in
  `views/go_to.rs`. Headless screenshots of it are in
  `library_screenshots`: `library-go-to*.png` and `image-go-to.png`.
* Choices made while building it:
  * The list's covers are SDR pictures of the thumbnails, clipped at SDR
    white. Thumbnails are drawn beneath the UI, so they can't show in a
    list that floats over the library.
  * Where the bar has no room for the field, as in the narrowest window
    while thumbnails are being made, the library shows the icon instead,
    and "Making thumbnails · 268 of 312" shortens to "268 of 312". In the
    narrowest compare view, the zoom percent hides to make room for the
    icon.
  * An opened folder is also found by its parent on disk, so "nvidia old"
    finds the old PC's NVIDIA itself, not only its games.
  * Quotes around a pasted path, as Explorer's Copy as path adds them, are
    dropped.
  * Accented Latin letters, Polish ł included, match their base letter.
  * With nothing typed and nothing visited yet, the list shows the opened
    folders under "All folders".
  * Clicking a row goes there, as Enter does, and a click outside the list
    closes it.
  * In full screen, where the top bar hides, the list hangs from the top of
    the window and has its own field.

### 8. External Tools (Done)

FR-7.1 to FR-7.4

Designed and approved on 2026-12-06 (the design README has the screens),
then built and tried in a real window the same day. A tool is one command
line in a file the user edits. Anything more complex, such as settings to
ask for, several steps or temporary files, goes in a script the command
runs. Theia then needs no parameter forms, pipelines or template logic.

* **The tools file:** `tools.toml` in the config folder, next to
  `library.txt` (`%APPDATA%\Theia`, `~/.config/theia`). Each machine keeps
  its own, so Windows and Linux each name their own programs. A tool has a
  name, a command, an optional output, and `detached`:

  ```toml
  [[tool]]
  name = "Ultra HDR to share"
  command = "hdrshot-cli --hdr --format ultrahdr --sdr-white 203 --overwrite -o ${output.dir} --name {name} ${input}"
  output = "${input.dir}/conversions-ultra-hdr/${input.stem}.jpg"

  [[tool]]
  name = "DLSS 5, keeping HDR"
  command = 'cmd /c start "" /wait python C:/Users/me/scripts/dlss5_hdr.py ${input} ${output}'
  output = "${input.dir}/dlss5/${input.stem}.avif"

  [[tool]]
  name = "Open in Krita"
  command = "krita --nosplash ${input}"
  detached = true
  ```

* **Placeholders:** `${input}` is the image's full path, with its parts
  `${input.dir}`, `${input.name}`, `${input.stem}` and `${input.ext}`
  (without the dot). `${output}` and the same parts come from the tool's
  `output`. `${plugins}`, added in step 8c, is the folder of Theia's
  plugins. `$$` is a literal `$`. The `$` leaves hdrshot's own `--name`
  pattern, `{name}`, alone. A tool that works on the folder passes
  `${input.dir}`. There is nothing else: no parameters, steps, conditions
  or arithmetic.
* **Scripts and terminals:** a script asks for its own settings, in a
  terminal or a window of its own. To give it a terminal, the command opens
  one, and Theia doesn't know: `cmd /c start "" /wait python …` on
  Windows, `konsole --separate -e python3 …` on KDE. Both wait for the
  script, so Theia still knows when it ends. `wt.exe` returns at once, so a
  tool started through it must be `detached`. Since step 10b a tool can
  also ask for whole numbers in Theia's own dialog.
* **No shell:** Theia splits the command into arguments by its quotes
  first, then fills in each placeholder inside its own argument. A path
  with spaces, `'` or `&` stays one argument and can't add more. Backslashes
  are kept as written, so Windows paths work; shell-style splitters treat
  `\` as an escape, so the splitter is Theia's own. The first word is the
  program: a full path, or a name found on PATH.
* **Running:** on a worker thread, several at once if started so, in the
  image's folder. Theia makes the output's folder first, so a script can
  write straight into it, and sets `PYTHONUNBUFFERED=1` and
  `PYTHONIOENCODING=utf-8`, so a script's lines arrive as it prints them
  and a non-English name doesn't stop its `print`. The last line shows
  while it runs; hdrshot prints one line, when it is done.
* **Detached tools** start and are left alone: no waiting, no output read,
  no compare. On Linux they start in their own session, so closing the
  terminal Theia was started from doesn't close them.
* **The output:** before running, Theia resolves the output path and
  refuses to run if it is the source. It compares paths after resolving `/`
  and `\` and `..`, and ignores letter case on Windows (FR-7.2). It can't
  stop a tool from touching files it wasn't given: hdrshot's
  `--trash-originals` moves the source to the Recycle Bin.
* **Success** is exit code 0 and the output written. A terminal command
  passes on its own exit code, not the script's: `cmd /c start "" /wait`
  returned 0 for a script that exited with 3 (measured on 2026-12-06). So
  the output decides: exit 0 without writing it says "Finished without
  writing …", which also covers a script that was cancelled. A non-zero
  code shows the end of the error output. Written means the output's size,
  modified time or change time differs from before the run. hdrshot gives
  its file the input's modified time, so only the change time, which every
  write moves (`ctime` on Linux, NTFS's change time on Windows), tells a
  rerun that wrote the same size. A FAT drive has no change time, so there
  such a rerun reads as not written. A tool that names its files in the
  result file (step 8c) is judged by those instead.
* **Compare** (FR-7.3) is a button on the finished notice. It marks the
  image and its output and splits them, the output on the right. Once both
  are read, the smaller is scaled up by a whole multiple, such as an
  upscale's, unless its alignment was already changed. When the comparison
  has room for only one of the two, it marks neither.
* **Ready-made tools** (FR-7.4): started without a tools file, Theia writes
  one with the two hdrshot commands from
  [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md): AVIF q98 to keep,
  Ultra HDR with white 203 to share. They run `hdrshot-cli` from PATH;
  otherwise its full path is the one thing to change. They pass
  `--overwrite`, because hdrshot skips an output that exists and still
  exits with 0. They write into `conversions-avif` and
  `conversions-ultra-hdr` next to the image, which the user can change.
  hdrshot reads every HDR format Theia does, AVIF and Ultra HDR included,
  so they work on more than JPEG XR captures. Since step 10b the file has
  only the AVIF one: Ultra HDR is one of Theia's plugins.
* **On screen,** as the design README shows: Tools (T) in the image view's
  top bar and in the library's right-click menu, a notice for each run at
  the bottom right, and Settings, a view of its own behind the gear, with
  the tools as Theia read them.
* **Tests:** splitting, filling in and the output checks; problems in the
  file; real runs through the system's shell (`cmd`, `sh`) that write,
  fail, stop and outlive the window; and the menu, the notices and
  Settings, headlessly.
* **Choices made while building:**
  * `toml_edit` reads the file, in place of `toml`: it was already in the
    build (MIT or Apache-2.0), and it keeps each table's place, so a
    problem names its line.
  * A Windows path in `"…"` is TOML's trap: a `\` starts a code, so
    `"C:\Tools"` breaks the file and `"C:\tools"` holds a tab. Theia says so
    in plain words, in place of TOML's message for the first, and as the
    tool's problem for the second: any code other than `\\` and `\"` in a
    command or an output. The ready-made file says to write paths in
    `'…'`, or with `\\` or `/`.
  * A tool with a problem is listed with it but doesn't run, from the
    menu, its number key or the library's menu.
  * Stop ends the tool and everything it started: on Windows the tool
    runs in a job object, which Stop ends; on Linux in a process group of
    its own, sent SIGTERM, then SIGKILL after 2 s. The SIGKILL also goes
    to what is left when the tool itself ended of SIGTERM but a program it
    started ignored it, so that program can't go on writing the output.
  * Theia is a console program on Windows, so a captured tool starts
    without a window (`CREATE_NO_WINDOW`), and a detached one with a
    console window of its own (`CREATE_NEW_CONSOLE`). That window stays
    empty: a detached tool's input and output are empty, so a console
    program that needs a terminal opens one in its command. On Linux a
    detached tool calls `setsid`.
  * `conhost.exe python …`, which the design gave for a terminal, doesn't
    work from Theia. When its input and output aren't a console, conhost
    serves them as a pseudo console: it reads the end of Theia's empty
    input and closes within 80 ms, before the script has run (tried on
    2026-12-06). `cmd /c start "" /wait python …` opens a console window
    and waits for it; the empty `""` is the window's title.
  * When a run is done, the app forgets what it read of the output: the
    decoded image and the thumbnail, the stored one included, so Compare,
    Open and the library show the new file. The output's folder is often
    not the library's, whose watch would catch the change.
  * Tools still running when Theia's window closes are left to finish:
    Theia's process stays, without its window, reading what they print
    until they end. Ended at once, it would end them at their next line,
    half done: SIGPIPE on Linux, a broken pipe on Windows.
  * Theia looks at the tools file at most once a second, as it draws,
    and reads it again when its time changed. Settings asks for a frame
    each second, so it follows the file while it shows. It writes the
    ready-made file only at start, or when Edit tools file finds none:
    deleting the file takes the tools away, and an editor that saves by
    deleting and writing again never finds Theia's file in its place.
  * Edit tools file opens the file with the system's app for it; on
    Windows a `.toml` with no app opens in Notepad, and on Linux
    `xdg-open` picks the editor. On Windows it sets up COM on its thread
    first, as the shell's documentation asks.
  * Compare opened from Settings goes back to the page Settings was
    opened from. Otherwise, with Settings opened from Compare, going back
    would bounce between the two and never reach the library.
* **Left out:** parameters drawn by Theia, steps, several images in one
  run, and tools in the compare view. Scripts cover the first three.
  Step 10b added the parameters.

### 8b. Move to Recycle Bin

FR-4.5, NFR-2.2

Designed and approved on 2026-12-06 (the design README has it), built
and tried on Windows the same day, and on KDE on 2026-12-12. Tool
experiments leave images that didn't work out, so they can go from Theia,
but only to the system's trash, never for good.

* **On screen:** Del or the bin after Mark in the image view; Move to
  Recycle Bin (Del) in a library tile's menu and in the marking bar. A
  notice offers Undo, and Also move for the image with the same name in
  another format. On Linux it says Trash.
* **Code:** `recycle.rs` moves images and puts them back through the
  `trash` crate (MIT), one job after another on a thread of its own;
  `views/recycle.rs` draws the bin and the notice, below the run notices.
* **Tests:** a real move to the system's trash and back, with the other
  format offered and Also move joining the move; a missing file; the
  session stepping on and leaving the comparison; Del in the image view;
  the notice in each state.
* **Choices made while building:**
  * The `trash` crate covers both systems: Windows' own file operation,
    and the freedesktop Trash that Dolphin shows. Its `jiff` feature
    stays, so a Linux entry keeps its deletion date.
  * On Windows only files on fixed drives go: network and removable
    drives have no Recycle Bin, and Windows would delete their files for
    good. On Linux a drive without a Trash of its own sends files to the
    home Trash, copying them if need be.
  * The image view steps on once the move is done, not before, so a
    failed move leaves the image where it was. A second Del on an image
    still on its way does nothing.
  * Undo puts back each image from its newest entry in the trash, found
    by its name and folder, and the image view opens it again.
  * Also move is offered only after a single image went: after several,
    which other format it meant would be unclear.
  * Holding Del moves one image: egui's repeats of a held key are used
    up but move nothing, since Undo brings back only the last move.
  * If a file of the same name is where an image was, Undo leaves the
    image in the trash and says so, rather than count the new file as put
    back.
  * In the image view, Undo puts the image back into the images being
    stepped through, where it was, instead of opening it again, which
    would send the library to its folder and clear its filter.
  * A thumbnail that failed because its file was missing is made again
    once the folder lists the file. The library can ask for a thumbnail
    in the moment between a move and the folder being read again, and
    without this the failure stayed after Undo until a restart. A decoder
    crash keeps the file's stamp, so its thumbnail is made again only
    when the file changes.
  * Left as they are after the review: an Undo racing a later move's
    notice, the marking bar moving marks in other folders (Undo puts them
    all back), and a file the Linux Trash copied from another drive,
    which Undo can't put back with a rename. Dolphin can.

### 8c. Plugins

FR-7.5

Built on 2026-12-10 and tried on Windows the same day. Step 10b put its
plugins in Rust, and the Python ones below were removed on 2026-12-12;
the result file and `${plugins}` stay. [PLUGINS.md](PLUGINS.md) says how
to write a plugin and how a tool names its files.

* **Plugins** are Python scripts in `crates/theia-gui/plugins`, built
  into Theia and written to `plugins` in the config folder at start. A
  tool's command finds them as `${plugins}`. They run with uv
  (`uv run --script`), which reads the packages each needs from the
  script's top, so a later plugin with torch needs no setup from Theia.
  `theia_plugin` is their shared code, with only the standard library.
* **The first plugin,** `hdrshot_ultra_hdr.py`, asks for the SDR white in
  a terminal, with the arrow keys or typed, starting at the last value.
  It finds hdrshot-cli on PATH, or asks for its path once. It writes
  `<name> white<N>.jpg` into `conversions-ultra-hdr`, so each setting
  keeps its own file. The ready-made tools file runs it as its third
  tool. On 2026-12-10 it gained the base image's quality and the gain
  map's quality and scale, for choosing smaller Ultra HDR files, in one
  form with the SDR white (↑/↓ pick a line). It asks for them only when
  hdrshot's `--help` lists `--gain-map-scale`, which came after hdrshot
  2.10.0, and then names files `<name> white<N> q<Q> gm<G> s<S>.jpg`.
* **Choices** are kept in `plugins.toml` in the config folder, one
  section per plugin, and one per program that several plugins run, such
  as `[hdrshot]` with its path.
* **The result file:** each run gets an empty file, named in
  `THEIA_RESULT`, where the tool writes `output=<path>` lines, as GitHub
  Actions' `$GITHUB_OUTPUT` does. Named files take the place of the
  tool's `output`, for Compare and for success: exit 0, every named file
  there, and none of them the image. A tool that doesn't know the file
  keeps its `output`.
* **On screen:** nothing new in Theia. The plugin's terminal window is
  the plugin's own, and the run notice shows the file it named.
* **Tests:** the result file read in UTF-8 and UTF-16, its paths trimmed
  and taken from the image's folder; real runs that name a file, a
  missing file and the image itself; `${plugins}` filled in; every
  plugin file built in, and written only when it differs. The plugin
  itself was tried by sending keys to its console window on Windows and
  through a pseudo terminal on Linux (WSL).
* **Choices made while building:**
  * A plugin is a script, not a feature of the tools file: the file
    stays one command line per tool (step 8), and settings, terminals
    and file names are the script's business.
  * uv in place of plain Python: plugins to come, such as upscaling and
    SDR to HDR, need torch, and uv keeps each script's packages apart
    without an environment the user makes.
  * The plugin opens its own terminal, rather than the command opening
    one (`cmd /c start /wait`, as step 8 has it). Theia then sees the
    plugin's own output and exit code, where a terminal command passes
    on only its own. Run by Theia, with no terminal, the plugin starts
    itself again in a new terminal window, which asks and writes the
    answer to a file. The first process then runs hdrshot. On Windows
    "no terminal" is found through the console, since Windows counts
    Theia's empty input, `NUL`, as a terminal.
  * Keys are read with `msvcrt` and `termios`, not curses, which isn't
    part of Python on Windows. A form redraws its lines in place with
    escape codes, which curses would do by taking over the whole screen.
  * Files named after the setting, rather than one fixed output, so
    results can be compared. This is why tools can now name their files:
    Theia can't know a name before the tool asks for the setting.
  * Through a file named in an environment variable, not printed lines,
    so a tool's log can't pretend to be a result, as `$GITHUB_OUTPUT`
    works. The file is read as UTF-8, or UTF-16 with a byte order mark,
    which Windows PowerShell 5.1's `>>` writes. Spaces around a path go,
    as cmd's `echo ... >>` leaves one. On Linux the temporary folder is
    shared, so the file has a random name and is only ever opened new.
  * Theia doesn't check that a named file is new, only that it is
    there: checking its time would fail tools that copy a file with its
    old time. A tool names only what it wrote; the plugin passes
    hdrshot `--overwrite`.
  * When a run that named its files is done, Theia also forgets the
    tool's own `output`, in case it wrote that too.
  * Plugins are written over at each start when they differ, so they
    follow Theia's version; a user who wants changes copies one under
    another name. Files Theia doesn't know stay.
  * The log now keeps the last lines of a tool that failed or didn't
    write its output; before, only the notice showed them.
  * A running tool's clock no longer asks for a frame each second: the
    spinner beside it asks for every frame, and the extra request made
    the repaint loop's watch report egui as spinning.
* **Left out:** turning the two hdrshot tools into plugins, and the
  torch plugins, with their models in the cache folder.
* **For the next plugin:** done in step 8d as `form.ask`. Move the
  generic part of the Ultra HDR plugin's `questions()` into
  `theia_plugin`, as one function, such as
  `ask(title, settings, programs=..., action=...)`. It finds each program
  or asks for its path, loads the saved values, shows the form with the
  usual hints and keys (P for a program's path), and saves the values. A
  plugin then only lists its settings, and all plugins look and behave
  the same. Settings that depend on the program, as the Ultra HDR
  plugin's gain map settings do, come from a function given the
  program's path, since P can change it. Only number settings at first;
  add choices or text when a plugin needs them. Left until then on
  2026-12-10, so the function is shaped by two plugins, not one.
  * Keep the settings plain data that can be written out as JSON, with
    the terminal form as one way of showing them. Then a later step can
    show them in Theia: `--describe` prints a plugin's settings and saved
    values, Theia draws the form in egui and passes the answers back in
    an environment variable, and the plugin skips its terminal. Run
    outside Theia, it still asks in the terminal. That gives no terminal
    window, so no question of which terminal KDE opens, and one form for
    several images, which Theia then runs at once (hdrshot's own
    start costs about 13 ms against about 440 ms per 4K Ultra HDR file).
    Open points: `--describe` has to run the plugin's program check
    again when a program's path changes; changing a path becomes a file
    picker, and Theia then writes plugins.toml; each describe costs a
    uv start, so Theia might keep the answer until the plugin or path
    changes; and the form is new UI, so it goes to the user as a mockup
    first.

### 8d. SDR JPEG Plugin (Done)

FR-3.8, FR-7.5

Built on 2026-12-11. Step 10b wrote it again in Rust, and this Python
plugin was removed on 2026-12-12, once the user found the two versions'
JPEGs alike by eye.

* **Why:** hdrshot's SDR JPEG, and the SDR base of its Ultra HDR files,
  use hdrshot's curve, which lost to the look chosen on 2026-12-11 (The
  Chosen Look in [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md)).
  This plugin writes SDR JPEGs with that look. It comes before step 10,
  so the look is settled in Python, where variants are cheap to try,
  before it goes into Rust and the shader.
* **The plugin,** `sdr_jpeg.py`, runs hdrshot to decode the image to a
  16-bit PQ PNG in a temporary folder, applies the look with numpy, and
  saves an sRGB JPEG, 4:4:4, with OpenCV. hdrshot reads every HDR format
  Theia does, so AVIF and Ultra HDR files work too, not only JPEG XR. A
  4K capture takes about 3 seconds. The ready-made tools file runs it as
  its fourth tool, "SDR JPEG".
* **The form** asks for SDR white (203 nits), the peak cap (800 nits)
  and the JPEG quality (95). The file is
  `<name> white<W> peak<P> q<Q>.jpg` in `conversions-sdr-jpeg`, with
  the input's modified time, as hdrshot's files have.
* **Flags:** every form setting is also a flag, and flags reach what the
  form leaves out: `--curve` (hable, zonerama, reinhard, mobius, bt2390,
  aces), `--drive` (mean, luminance, max, channels), `--fade-strength`,
  `--fade-start` and `--exposure` in stops. A flag that differs from the
  look adds itself to the file name, such as `reinhard`. `--no-form`
  asks nothing, `--name` sets the name from `{name}` and `{settings}`,
  and several inputs can be given at once, so an agent can write a
  folder of variants with the plugin itself.
* **Shared form:** `theia_plugin/form.py`, as step 8c planned. A plugin
  lists `Setting`s in a `Page`, or gives a function of the program's
  path that returns one; `form.ask` finds the program or asks for it,
  starts each setting at its last value, shows the form and saves the
  values, and gives an `Answer`. The Ultra HDR plugin uses it and looks
  as before.
* **Checks:** `pyproject.toml` at the root holds ruff, strict mypy and
  pytest, locked in `uv.lock`, and `scripts/check_plugins.py` runs them,
  as wallpaper_py's `check.py` does. CI runs it on Windows and Linux.
  The tests, in `crates/theia-gui/plugin_tests`, check the look (18%
  grey at a peak of 1 comes out at 22.1%, light above the cap doesn't
  set the peak, the fade adds blue to orange, every curve and drive
  keeps black and reaches white), the file names, and the form driven
  by keys.
* **Result:** on the Uncharted sunset in `..\tonemap-curves-test`, the
  plugin's JPEG is within 0.30 codes RMS of the cap-800 render the look
  was chosen from, and with `--curve zonerama` within 0.33 of the
  Zonerama render: JPEG noise.
* **Choices made while building:**
  * OpenCV in place of Pillow: Pillow reads a 16-bit RGB PNG as 8 bits.
    OpenCV reads it whole and writes 4:4:4 JPEGs too, so one package
    does both. The headless build, without GUI libraries.
  * The peak is the 99.9th percentile over all pixels; the research
    scripts used every seventh.
  * Zonerama's fitted curve peaks at its white, about 3,700 nits, and
    bends down a little above it, to 99.2% at 10,000 nits. Light above
    its white now stays white.
  * Zonerama's curve and ACES ignore the peak, so their file names leave
    out the peak cap. Zonerama's curve takes SDR white as an exposure
    against the 203 nits it was fitted at.
  * Ruff in place of black and pylint, which wallpaper_py uses: one tool
    for format and lint, and black's format. The typographic characters
    the forms show are allowed (RUF001 off). mypy checks against Python
    3.11, the oldest the plugins ask for.
  * The plugins stay in this repository rather than their own or a
    submodule: Theia builds them in, a test checks that every plugin
    file is, and changes to the result file or `${plugins}` touch both
    sides. A separate repository is worth it once plugins have their
    own releases, such as torch plugins, or outside authors.
* **Left out:** running the look without hdrshot. Theia's decoder would
  need an export first (Deferred in [requirements.md](../requirements.md)).
  Step 10b does it by moving the plugin into Theia, in Rust.

### 9. Ultra HDR Gain Maps (Done)

FR-1.7

* Adapt hdrshot's gain-map reader, but decode the base image through its ICC
  profile, which hdrshot ignores (see the Zonerama section in
  [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md)).
* Apply the gain map in the shader, weighted by the display's headroom: its
  peak (step 5) divided by SDR white.
* Tests: the chart's Ultra HDR file shows its 1000-nit word near 1000 nits
  when the headroom allows, and Zonerama's file `02c` decodes as well as
  hdrshot's own.
* Result: the reader is in `theia-codecs/src/decoder/gain_map.rs`,
  adapted from hdrshot 2.7.0's. The math is in
  `theia-core/src/color/gain_map.rs`, and the shader mirrors it. On a
  10,000-nit display the chart's 1000-nit word reads 994.5 nits on the GPU.
  The chart's full HDR picture matches the PQ chart: half its pixels are
  within 3% from 1 nit up, and within 1% from 250 nits up. Zonerama's
  `02c`, whose base is Rec.2020 through an ICC profile, is within 3.4% of
  the AVIF in half its pixels, and hdrshot's own file within 3.3%. That
  test needs the files, so it is ignored; it runs with
  `THEIA_ULTRA_HDR_SAMPLES` set to their folder. The Color section shows
  the map's strength, its HDR capacity (the headroom at which all of it
  applies) and how much of it is on screen; the Viewing tab has the Full
  gain map switch. `theia-cli inspect` prints the map. Headless
  screenshots of the chart are in `gain_map_screenshots`.
* Choices made while building it:
  * How much of the map applies follows ISO 21496-1, as other viewers do:
    none at the base's headroom, all of it at the headroom the file names,
    and in between in stops. hdrshot names the content's most gain, 5.6
    stops on the chart, so on a 1000-nit display at SDR white 203 only 41%
    applies, and the 1000-nit word shows at about 391 nits. The Full gain
    map switch in Viewing applies all of it, clipped at the display's
    peak, to see the picture as captured. It is off by default.
  * SDR preview and an SDR output show the base, the SDR image the file
    holds, rather than the HDR picture clipped. With Full gain map on, an
    SDR output shows the HDR picture clipped at SDR white. With the
    display's peak unknown, all of the map applies. Changed in step 10:
    Full gain map wins over SDR preview too, and the HDR picture gets the
    SDR look unless Highlights in SDR is at Clip.
  * The histogram, the statistics, the pixel table's linear row and the
    library's thumbnails read the full HDR picture, whatever the display.
    The pixel table's On screen row shows what is applied, and its code
    row is called Base.
  * The gain is applied in linear light in the base's primaries, before
    the matrix to scRGB, as the standard asks.
  * The map is kept as stored, one channel or RGBA at 8 bits, often
    smaller than the image. The CPU and the GPU both read it between its
    pixels at each image pixel's center, so they agree.
  * ISO 21496-1 metadata wins over `hdrgm` XMP when a file has both.
  * A file that announces a map it doesn't hold, as Zonerama's AVIF to
    JPEG conversion makes, shows as SDR, and the Color section says so.
  * The image cache counts the map's bytes with the image's.
  * Gain-map files count as HDR files, so their tiles get the HDR badge
    with their peak. The thumbnail cache went to version 2, so thumbnails
    made before step 9, without the map's light, are made again.
  * Light below 0 after the gain is clipped. hdrshot's least gain is a
    little below 0 stops, and black pixels at it came out just below 0,
    which the statistics counted as outside sRGB.
  * A map larger than its image is refused, and the image shows as SDR;
    otherwise it could exceed the GPU's texture limit, which the image
    is checked against.
  * Left out: Apple's own gain maps, gain-map AVIF (a later feature in
    [requirements.md](../requirements.md)), and ISO maps meant for the
    other rendition's primaries, which are applied in the base's. An
    iPhone's XMP doesn't count as announcing a map, so its files show as
    plain SDR JPEGs rather than broken ones.
  * Maps over an HDR base are applied right, but the Color section's
    Gain map and Applied rows are worded for an SDR base. JPEGs with an
    HDR base are rare; fix the wording with gain-map AVIF, where they
    are common.

### 10. Tone-Curve SDR Preview (Done)

FR-3.8

* SDR preview clips at SDR white (FR-3.5). That shows which highlights an
  SDR screen loses, but not how an SDR copy of the capture looks, since an
  SDR copy rolls highlights off toward white.
* Add a choice to SDR preview: Clip or Tone curve. Tone curve uses the
  look chosen on 2026-12-11 (The Chosen Look in
  [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md)), the one the SDR
  JPEG plugin (step 8d) writes: mpv's Hable curve driven by each pixel's
  mean RGB, brought to the image's peak, then Zonerama's fade toward white
  for bright colors. The viewer's SDR white is the plugin's SDR white, and
  the peak cap is 800 nits, as in the plugin.
* The peak is the 99.9th percentile of each pixel's mean RGB, new to the
  statistics, which run in the background. Until they are ready the
  preview clips.
* Until 2026-12-11 this step was to use hdrshot's SDR curve, which lost
  to the chosen look. hdrshot's SDR JPEGs and the bases of its Ultra HDR
  files therefore won't match the preview.
* Mockup first: where the choice sits in the Viewing tab and on the image
  view's SDR preview control, and how the compare view shows it.
* Decide in the mockup whether gain-map files keep showing their base, the
  SDR image the file holds, or the tone-mapped HDR picture.
* The curve lives in `theia-core` as the CPU reference, and the shader
  mirrors it. Tests: a parity test against the CPU, and the chart's PQ
  file previewed with Tone curve matches the SDR JPEG plugin's output of
  it, kept in `test_assets`, within JPEG's error.
* It can't show how a game looks with HDR off. The game renders that image
  itself, with its own curve and often its own grade.
* **Mockup:** approved on 2026-12-11. Highlights in SDR, Tone curve or
  Clip, sits under SDR preview in the Viewing tab and in compare's, with
  a note saying where white is for the image. The chip says "SDR preview,
  clipped" with Clip, and Shift+S switches, as the SDR preview toggle's
  tooltip says.
* **Built** on 2026-12-11:
  * `SdrLook` in `theia-core` (`color/sdr_look.rs`) is the CPU reference,
    and `sdr_look_peak` puts the image's white. `Viewing` gained
    `sdr_highlights`, and `Viewing::sdr_look` says when the look applies.
  * The statistics gained a histogram of each pixel's mean RGB in
    Rec. 2020; `Analysis::sdr_look_top` reads its 99.9th percentile,
    interpolated within a bin.
  * The shader gets the look's white and matrices in the image uniform,
    and applies `sdr_look` where SDR preview clipped.
  * `inspect::sdr_look` decides the look for an image as drawn, so the
    image view, compare's panes, the pixel table's On screen row and the
    headless screenshots agree. `inspect::sdr_look_note` writes the note.
* **Tests:** the look against the plugin's Python on five pixels, within
  0.0001; the GPU against the CPU on a PQ ramp, in SDR preview and SDR
  output (at worst 0.02% apart on an RTX 5090); the chart's PQ PNG
  through Theia's decoder, statistics and look against
  `test_assets/hdr-chart-pq-sdr-look.jpg`, the plugin's JPEG of it at
  quality 100 (0.38 codes RMS, at most 1.5 codes); the note in each case;
  and headlessly, the row, Shift+S in both views and the chip.
* **Choices made while building:**
  * Tone curve is the default, and it applies on SDR displays as well as
    in SDR preview: an SDR display shows an HDR capture as its SDR copy
    looks.
  * The look is for HDR light. SDR images show as they are, and so do
    gain-map images showing their SDR base, as an SDR screen shows the
    file.
  * Full gain map wins over SDR preview: with both on, the HDR picture
    shows, tone-mapped. Before, SDR preview showed the base whatever Full
    gain map said.
  * Compare shares the choice, and each image gets its own white, as its
    note says.
  * Until the statistics arrive, highlights clip, and the note says so.
  * When exposure puts the image's white at or below SDR white, white is
    SDR white. The mockup had no note for that; the note says so.
  * The note says "Gain-map images" where the mockup said "Ultra HDR
    images", as the Full gain map switch does.
  * Highlights in SDR isn't kept between runs, like the rest of Viewing.
  * The top bar's chips came on with 640 points of room on the bar's
    right side, set before Tools, Move to Recycle Bin and Mark joined it.
    Since then they had covered the tabs at widths from 900 to about 1400
    points, and "SDR preview, clipped" is longer still. They now show
    only when the tabs, Go to folder and 120 points of file name keep
    their room: from 1400 points with both chips and three images
    marked. A test sweeps windows from 720 to 1920 points.
  * Found, not fixed: the narrowest windows' image view top bar is
    overfull without any chips. At 720 points Previous and Next sit over
    the Compare tab and Go to folder's icon, and the cut-off file name
    under Fit. What a narrow bar leaves out needs a mockup.
    Measured again on 2026-12-12: the bar overlaps below 820 points, fits
    from 820 to 910, overlaps again from 920 to about 950, where the tabs
    get their words back, and fits from 960, with the file name cut to
    "C…" at 1000. A larger minimum window alone doesn't fix it, so it
    goes to phase 2 with the mockup.
  * The README's screenshots were made again: the HDR sunset now has the
    SDR look, and the bar its newer buttons.

### 10b. Plugins Inside Theia (Done)

FR-7.5

Planned on 2026-12-11. The dialog is new UI, so it goes to the user as a
mockup first.

* **Why:**
  * After step 10 the look lives in `theia-core` and the shader. A Python
    SDR JPEG plugin would be a third copy, and every change to the look
    would be made three times. In Rust the plugin reuses `theia-core`'s
    copy, so the JPEG and the preview can't drift apart. It also decodes
    through `theia-codecs`, so it needs no hdrshot, reads every format
    Theia opens, and skips the 16-bit PNG in between.
  * The terminal forms were where the plugins' bugs were: keys like '²',
    narrow terminals, keys read differently on Windows and Linux, and a
    terminal window to open in Windows Terminal, conhost or Konsole. A
    dialog in Theia has none of that, and looks like the rest of Theia.
  * The built-in plugins need neither uv nor Python, and their first run
    downloads nothing.
* **Step 8's choice changes:** on 2026-12-06 step 8 kept parameter forms
  out of Theia, so that scripts would ask for their own settings. On
  2026-12-11 that changed for the reasons above.
* **Three layers:**
  * The work: a new library crate, `crates/theia-plugins`, with no UI.
    Each plugin is a function that takes an input, its settings and a
    progress callback, and returns the files it wrote. SDR JPEG reuses
    `theia-core`'s look and `theia-codecs`' decoding; Ultra HDR still
    runs hdrshot. The crate may use `theia-core` and `theia-codecs`, but
    no GPU, windowing or UI crates.
  * The settings page, as data: each field's label, range, unit and
    steps, the notes, and the program the plugin needs. A plugin can give
    a different page for the program it finds, as the Ultra HDR plugin
    does for an older hdrshot.
  * The front ends, which call the same functions: Theia's settings
    dialog, and `theia-cli` subcommands with the flags of step 8d
    (`theia-cli sdr-jpeg`), for scripts and agents. `theia-cli` already
    runs without a display, so no second program ships.
* **Inside Theia:** the Tools menu lists the built-in plugins next to the
  tools in `tools.toml`. Choosing one opens the dialog, which starts from
  the last values in `plugins.toml`. The plugin runs on the worker thread
  tools use, its progress shows as a tool's last line does, and what it
  wrote opens in compare, as a tool's result does. A program the plugin
  needs, such as hdrshot, is a path field in the dialog.
* **Batches from the command line:** settings are chosen in Theia, by
  trying them and comparing the files, then a whole folder is converted
  with `theia-cli`:
  * It starts from fixed defaults, the chosen look at SDR white 203, a
    peak cap of 800 nits and quality 95, never from saved values.
    Anything else is a flag, so the command says what it does and gives
    the same files every time, for a person, a script or an agent.
    Starting from the values last chosen in Theia was considered and
    turned down on 2026-12-11: each try in Theia would change what a
    later batch does, unseen.
  * The dialog has a Copy command button that copies the `theia-cli`
    line for its current values. Settings go from Theia to a batch by
    pasting that line and adding the folder.
  * Maybe later, `--same-as <file>`: the SDR JPEG plugin would store its
    settings in the JPEG, and a batch would reuse those of a file picked
    in a comparison, flag-only ones included. It can't work for Ultra
    HDR, whose file hdrshot writes, and adding data to it could break
    the gain map. Left out unless Copy command proves too much copying.
  * It takes files, folders and patterns such as `*.jxr`, and expands
    them itself, because Windows shells don't.
  * It skips images whose output already exists, so running it again on
    a growing captures folder converts only the new ones. `--overwrite`
    converts them again.
  * It converts several images at once, as many as memory allows, keeps
    going when one fails, and ends with a summary. The exit code says
    whether any failed.
* **External tools with settings:** a tool in `tools.toml` can declare
  settings. Theia shows the same dialog, keeps the answers in
  `plugins.toml` under the tool's own section, and adds them to the
  command as `--key value` flags, so the placeholders stay as they are.
  Decided with the mockup: a tool declares them in `tools.toml`, as
  `[[tool.setting]]` tables, rather than printing them when asked.
* **What goes away:** the terminal form (`form`, `prompt` and `terminal`
  in `theia_plugin`), the Python built-in plugins, and the copying of
  plugin files into the config folder once nothing uses it. A Python
  script still reports its files through `THEIA_RESULT`. The Python
  checks stay only while Python code stays in the repository.
* **Existing tools files:** Theia writes its ready-made tools only when
  there is no tools file, so old entries that run `sdr_jpeg.py` or
  `hdrshot_ultra_hdr.py` need a fix: Theia drops its own ready-made
  lines, now that the built-ins come from Theia, or the scripts stay a
  while as stubs. Decided with the mockup: Theia leaves those lines out
  of the Tools menu, and Settings says why beside them.
* **Tests:** the chart's PQ file through the Rust plugin matches the
  Python plugin's JPEG of it, kept in `test_assets` for step 10, within
  JPEG's error. The dialog is tested headlessly, as the views are. The
  flags are tested as in step 8d. A batch over a test folder ignores
  saved values, expands a pattern, skips a file already converted, and
  goes on past a broken file. Copy command's line, run, gives the same
  file as the dialog.
* The decoder and the JPEG encoder change, so check one comparison set
  by eye before removing the Python plugins.
* Cost: about as much code as a terminal form in Rust would have been,
  but in egui, with no terminals to try by hand. Each later plugin is a
  function and a page.
* When built: FR-7.5 says plugins that ask for their settings in Theia,
  rather than scripts; step 8's Scripts and terminals bullet,
  [PLUGINS.md](PLUGINS.md), ARCHITECTURE.md and the design README change;
  and the image export item in the Deferred list of
  [requirements.md](../requirements.md) loses its reason, as
  `theia-cli` reads every format itself.
* **Mockup:** approved on 2026-12-12, with these choices:
  * Theia's plugins come first in the Tools menu, keys 1 and 2, and the
    tools file's tools follow from 3.
  * A tool declares its settings in `tools.toml`.
  * Lines of an old tools file that run the Python plugins are left out
    of the menu, with a note in Settings.
  * The Python plugin's other looks, `--curve`, `--drive`,
    `--fade-strength` and `--fade-start`, stay, in `theia-cli` only. The
    dialog never had them.
  * The Python plugins go after the by-eye check.
  * Theia's own Ultra HDR writer comes next (step 10c).
* **Built** on 2026-12-12:
  * `theia-plugins`: `page` (a page of whole-number settings, whose keys
    are the flags), `sdr_jpeg`, `ultra_hdr`, `looks` (the other curves
    and drives, for the command line), `batch` and `programs` (finding
    hdrshot). SDR JPEG decodes with `theia-codecs`, measures the 99.9th
    percentile of mean RGB as the statistics do, applies `theia-core`'s
    `SdrLook`, and writes a 4:4:4 JPEG with `jpeg-encoder`. An Ultra HDR
    file converts from its HDR picture, not its base. A 4K JPEG XR
    capture takes 0.35 s in a release build.
  * `theia-cli sdr-jpeg` and `theia-cli ultra-hdr`, with the batch
    behavior above: `--folder`, `--name`, `--overwrite` and `--jobs`.
  * In the viewer: `builtins.rs` (the plugins, finding hdrshot and Copy
    command's line), `remembered.rs` (`plugins.toml`), `views/dialog.rs`
    (the dialog), and `[[tool.setting]]` in `tools.rs`. `runs.rs` runs a
    plugin as a function on a thread, so its notice, Stop and Compare
    are a tool's.
* **Tests:**
  * The chart's PQ PNG through the Rust plugin gives the same pixels as
    the Python plugin's JPEG of it, at quality 100 (0 codes apart). The
    other looks match the Python plugin's curves at six levels; their
    JPEGs of the chart, made by hand for each flag, were the same, but
    for BT.2390 at most 1 code apart.
  * Copy command's flags, run through `theia-cli`, write the same bytes
    as the dialog's settings. A batch expands folders and patterns, skips
    what is done, goes on past a broken file, and refuses a setting out
    of range.
  * Headlessly: the menu's keys, the dialogs, typed values, Enter and
    Esc, keys kept from the page, Ultra HDR without hdrshot, a tool's
    settings and flags, the old lines left out, and Settings.
  * `plugins.toml` as the Python plugins wrote it reads, and is written
    back the same way. Copy command quotes for PowerShell and sh. A
    plugin runs, stops and fails as a tool does.
* **Choices made while building:**
  * A new tools file holds only "AVIF to keep". "Ultra HDR to share" and
    the plugin lines went, as Theia has them built in.
  * A setting the command places itself, with `${key}`, gets no flag.
    `${key}` in the output gives each value its own file.
  * `plugins.toml` is written as the Python plugins wrote it, the whole
    file each time, so each reads what the other wrote while both exist.
    Only the dialog reads it.
  * Copy command starts with `theia-cli` when it is on PATH, or else the
    one next to Theia, by its full path. It quotes for PowerShell on
    Windows, the default shell of Windows Terminal, and for sh elsewhere.
    It adds `--hdrshot` only when a path was given, since `theia-cli`
    looks on PATH too. It quotes a comma, which PowerShell reads as a
    list, and PowerShell's typographic quotes (“ ” ‘ ’) (2026-12-12,
    after review).
  * Fixed on 2026-12-12, after review: each write goes through its own
    temporary file, so two runs writing one output can't mix their
    bytes. A batch counts `a.jxr` and `./a.jxr` as one file, and on
    Windows ignores letter case. A path that is there is taken as it is,
    even with `*` or `?` in it. The progress counts only the images that
    run. A NaN pixel no longer gives its gain map block the least gain.
  * Enter converts unless Convert is greyed; Esc, ✕ and Cancel close.
  * The dialog's settings scroll in a short window, and the buttons stay
    under them.
  * At its defaults the SDR JPEG goes through `SdrLook`, the preview's
    code. The other looks take a path of their own, which matches it
    within 1 code at the defaults, as a test checks.
  * Debug builds compile `theia-core` and `theia-plugins` optimized, so a
    conversion in a debug build doesn't take minutes.
  * `jpeg-encoder`'s DCT is the Independent JPEG Group's, under the IJG
    license. It asks only that the docs say so, so `deny.toml` allows it
    for that crate, and the README says so.
  * Whether an hdrshot has gain map settings is asked once per path. A
    newer hdrshot put at the same path is asked again only after Theia
    restarts.
  * The requirements' image export item was dropped: the plugins decode
    with Theia's own decoders now.
  * AVIF stays a line in the tools file. A built-in AVIF plugin was
    considered on 2026-12-12 and left out: it has nothing to ask for, and
    the user's batches call hdrshot directly.
* **Tried** on 2026-12-12: the user found the dialogs pleasant on
  Windows, and the Rust and the Python SDR JPEGs of six captures alike
  by eye, in `tonemap-curves-test/rust-vs-python-sdr-jpeg` beside the
  repository. The Python plugins then went: `crates/theia-gui/plugins`,
  `plugin_tests`, `pyproject.toml`, `uv.lock`,
  `scripts/check_plugins.py`, their CI job and `plugins.rs`. Theia no
  longer writes them to the config folder, and leaves the copies there
  alone. `${plugins}` still names that folder, so a tools file of that
  time keeps working; it can go later.
* **Tried on KDE** on 2026-12-12: the dialogs, SDR JPEG and Ultra HDR
  work as on Windows.

### 10c. Theia's Own Ultra HDR Writer (Done)

FR-7.5

Approved on 2026-12-12 as the step after 10b, when the user asked
whether the SDR look could reach Ultra HDR files too.

* **Why:** hdrshot makes an Ultra HDR file's base with its own tone
  curve, so the SDR image most viewers show doesn't match SDR preview or
  Theia's SDR JPEG. Written by Theia, the base is the SDR JPEG, and the
  Ultra HDR plugin no longer needs hdrshot. AVIF still comes from
  hdrshot, through the tools file.
* **The file:** the base is the SDR JPEG plugin's image. The gain map
  holds, for each pixel, how much brighter the HDR picture is than the
  base. It needs three channels, one per color: the fade toward white
  changes colors, which a single brightness channel can't undo. The
  metadata are those hdrshot writes, MPF, `hdrgm` XMP and ISO 21496-1;
  adapt its Apache-2.0 writer, keeping its notice, as decision 1 did
  for the AVIF reader.
* **Settings:** SDR white, the peak cap, the base's quality, and the
  gain map's quality and scale. The dialog loses its hdrshot field. The
  approved dialog covers that, so no mockup is needed.
* **Tests:** Theia's own reader reads the file back: its base matches the
  SDR JPEG, and its HDR picture matches the original within the gain
  map's error. The user checks it in other viewers.
* **Built** on 2026-12-12:
  * `ultra_hdr` in `theia-plugins` makes the file in one pass over the
    image: each pixel's light goes through the SDR JPEG plugin's look for
    the base, and its ratio to the base's light, as viewers decode the
    base, goes into the gain map in stops, from each block's mean light
    at a larger scale. Each channel gets its own range.
  * `ultra_hdr/container.rs` is hdrshot's writer, adapted, with its
    notice and license beside it: the XMP lists a range per channel, and
    the ISO 21496-1 metadata says three channels.
  * The dialog asks for SDR white, the peak cap, the base's quality, and
    the gain map's quality and scale. Its hdrshot field, the hdrshot
    probe and `--hdrshot` went. `theia-cli ultra-hdr` takes the same five
    flags.
  * A 4K JPEG XR capture takes 0.47 s in a release build.
* **Tests:**
  * The chart's file, read back with Theia's reader: its base is the SDR
    JPEG's, pixel for pixel, and its HDR picture is 0.01 stops from the
    original on average, with 99% of samples within 0.08 stops (about
    6%). At scale 4, 0.03 stops on average. hdrshot's Ultra HDR chart
    converts again, from its HDR picture, and an SDR image is refused.
  * On the six captures of the by-eye check, with Theia's reader, the HDR
    picture is as close to the original as in hdrshot's files at the
    same SDR white and qualities: 0.02 to 0.06 stops on average for both,
    each ahead on three. Theia's files are 5 to 40% larger, for the gain
    map's three channels. They are in
    `tonemap-curves-test/ultra-hdr-theia-vs-hdrshot` beside the
    repository, with hdrshot's and the originals.
  * One channel was tried on the same captures, with one gain for all
    three colors: the HDR picture came out 0.05 to 0.16 stops from the
    original on average, against 0.02 to 0.06: up to four times as far,
    and about the same only in the overcast capture, which has almost
    nothing above SDR white. In one capture, 1%
    of the samples above SDR white were more than 1.2 stops off, against
    0.14 with three channels. Bright, saturated colors came
    back washed out, as faded as in the base. hdrshot gets by with one
    channel because its base doesn't fade toward white. The files were
    4 to 11% smaller. The set is in
    `tonemap-curves-test/ultra-hdr-one-vs-three-channels`.
  * The file's layout: MPF finds the gain map, the XMP has a range per
    channel, and the ISO 21496-1 metadata has three channels in the
    base's colors.
  * `theia-cli ultra-hdr`'s flags write the same bytes as the dialog's
    settings. Headlessly, the Ultra HDR dialog converts at its defaults.
* **Choices made while building:**
  * The gain map works in the base's sRGB primaries, as hdrshot's does,
    so colors outside sRGB come back clipped to it. A wider space would
    need the HDR picture's colors described in the file as well, which
    fewer viewers read.
  * Light above 10,000 nits, PQ's most, counts as 10,000, so a broken
    float pixel can't stretch the map's range.
  * As in hdrshot, the least gain is at most 0, each range is at least
    1/64 stop, and the offsets are 1/64.
  * The plugin's section in `plugins.toml` is `ultra-hdr`, its command's
    name. The `[hdrshot-ultra-hdr]` and `[hdrshot]` sections of step 10b
    stay in the file, unread.
  * The mockups keep the Ultra HDR dialog as step 10b approved it, with
    the hdrshot field; the design README says what changed.
* **Tried** on 2026-12-12 on Windows: converting and the dialog's sliders
  work. The files look right in Theia, in Google Photos in Chrome and in
  Google Photos on Android, in HDR; on the phone the HDR only shows once
  the screen's brightness is turned up. Windows Photos doesn't read the
  gain map and shows the SDR image, which looks right.

## Linux

NFR-4.2 asks for Linux testing early. Build and run the tests on Linux (WSL
works for that) after step 2. Try the HDR surface on a KDE Plasma 6 Wayland
session once a Linux machine with an HDR display is available.

Tried on 2026-12-05: Arch Linux, KDE Plasma 6.8 (KWin 6.8.3) on Wayland, an
RTX 5090 with NVIDIA's 620 driver, a 4K HDR display and two SDR ones.

* **Closing crashed.** On Wayland egui's clipboard has a thread that uses
  winit's display connection. The app was dropped after `run_app` returned,
  when the connection was closed, and the thread crashed. The app now
  drops its window and everything tied to it in winit's `exiting`.
* **scRGB clipped.** The PQ PNG chart showed neither word nor circles. The
  driver describes an scRGB surface to KWin as reaching 80 nits, below its
  own 203-nit white, and KWin showed everything above SDR white as one
  tone. Linux now uses a 10-bit PQ surface, which the driver describes
  plainly. The composite pass converts to it, so the image pipeline is
  unchanged. Windows keeps scRGB.
* **"HDR on" everywhere.** Nothing was read about the display on Linux, so
  any HDR-capable surface counted as HDR, and the driver offers one on
  every display. Theia now reads the display through Wayland's color
  management (`wp_color_management_v1`), a standard protocol KWin and other
  compositors offer: SDR white from the reference white, the peak from the
  target, and HDR when the peak is above SDR white. Where the compositor
  says there is no room, Linux gets an SDR surface. Without the protocol,
  the readings are unknown and Theia asks for PQ as on any HDR display.
  Where the driver offers scRGB but not PQ, it takes scRGB.
* **A dimmed SDR display counts as HDR.** KWin reported an SDR display at
  half brightness as 102 nits white with a 200-nit peak: it keeps the rest
  for highlights, and shows them. The user saw the chart's circles there.
  So Theia counts any room above SDR white as HDR, as with Apple's EDR.
* **Moving the window changed nothing until hovered.** KWin said at once
  that the window's display changed, but winit doesn't wake the app for
  messages on another queue, so Theia saw it only at the next input. A
  thread of its own now waits on Theia's queue and wakes the app.
* **KWin tone-mapped the whole window.** The driver described the PQ
  surface without HDR metadata, so KWin 6.8 took PQ's 10,000-nit limit as
  the content's peak and ran its tone curve over everything, SDR white
  included: a white SDR image showed at about half a browser's white, and
  a 500-nit highlight would have shown near 116 nits. Theia now sends HDR
  metadata (`vkSetHdrMetadataEXT`) saying its content peaks at the
  display's peak, in PQ nits (peak x 203 / SDR white), and KWin leaves
  the window alone. wgpu doesn't send it, but its `as_hal` escape hatch
  turns the extension on and reaches the swapchain, so no patch was
  needed. A throwaway probe showed first that the NVIDIA driver passes the
  values on to KWin (`set_max_cll`, `set_mastering_luminance`). The user
  confirmed the whites match.
* **KDE's screenshots dim Theia.** Spectacle renders into plain sRGB with
  no room above white, so KWin tone-maps any window that declares HDR
  content, Theia's included, while SDR windows come out right. A capture
  shows Theia's white at about half; the screen doesn't.
* **The window broke with the display peak at 4000.** The peak sent to
  KWin is in PQ nits, and with SDR white at 81 nits a 4000-nit peak is
  10,024 of them, past PQ's 10,000. The protocol lets a compositor refuse
  a mastering range beyond the surface's own, and the window stopped
  showing right between 3990 and 4000 (2026-12-05). Theia now sends no
  more than 10,000.
* Left for phase 2: other compositors' handling of the PQ reference white
  (the protocol says to anchor it, but only KWin was tried), and Mesa's
  drivers. The Ultra HDR chart shows right on KDE since step 9 (tried on
  2026-12-12).

Tried again on 2026-12-12, on the same machine, for the steps built since,
which closed phase 1:

* **Works as on Windows:** Move to Trash with Undo and Also move (step 8b),
  the tone-curve SDR preview (step 10), the plugins' dialogs with SDR JPEG
  and Ultra HDR (steps 10b and 10c), and the library's folder watch.
* **External tools (step 8)** were tried with test tools: a script in
  `konsole --separate -e python3 …`, a captured script whose child
  ignores SIGTERM, a tool naming two files in the result file, a detached
  Konsole, and Edit tools file. All work. Stop ends the child too, so the
  SIGKILL after 2 s reaches it; a tool still running when the window
  closes finishes its output; a detached tool outlives the terminal
  Theia was started from; `xdg-open` opens the tools file in an editor.
  * Konsole, like `cmd /c start "" /wait`, doesn't pass on the script's
    exit code: a script that exited with 3 without writing read as
    "Finished without writing". That is why the output decides success.
  * A tool that names two files opens only the first in Compare, as
    [PLUGINS.md](PLUGINS.md) says. Left as it is for now.
* **Drag and drop does nothing on Wayland.** winit 0.30 has no file drop
  on Wayland, only on X11, Windows and macOS. XWayland would bring it
  back but lose the color management HDR needs, so on Wayland images
  open from the file dialog, Go to folder or the command line.
* **The window has no icon on Wayland.** winit 0.30 ignores the window
  icon there. wallpaper_py's Qt window has one because Qt sends it
  through the `xdg-toplevel-icon-v1` protocol, which KWin supports.
  Theia can't send it itself: the request needs the window's
  `xdg_toplevel`, which winit keeps private. winit added the protocol in
  PR 4288 (issue 3859), merged on 2025-06-22, and it is in the 0.31
  betas only. egui-winit is on winit 0.30, even on egui's main branch on
  2026-12-12, so the icon waits for egui to move to winit 0.31. Until
  then the other way is an app id (`with_name`) and a desktop file with
  the icon installed, which would also list Theia in the launcher and in
  Dolphin's Open with. Not done for now.
