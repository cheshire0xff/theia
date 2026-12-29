# Theia

[![CI](https://github.com/cheshire0xff/theia/actions/workflows/ci.yml/badge.svg)](https://github.com/cheshire0xff/theia/actions/workflows/ci.yml)

Theia is an HDR image viewer for browsing, comparing and inspecting HDR
screenshots from PC games, built with Rust, wgpu and egui. It shows HDR
images in HDR on an HDR display, and maps them to SDR elsewhere. It is a
prototype; its first phase was done on 2026-12-12, and
[PHASE1.md](docs/PHASE1.md) records how it was built.

![The library: a folder of SDR and HDR photos, each HDR one with its peak brightness](docs/screenshots/library.png)

| Image view | Compare view |
| --- | --- |
| ![An HDR sunset with its histogram reaching past SDR white](docs/screenshots/image.png) | ![A photo split against a strongly compressed JPEG copy](docs/screenshots/compare.png) |

* **Library:** a thumbnail grid of folders, filtered by name or by HDR and
  SDR, with each HDR image's peak brightness. It keeps the folders you
  add; one opened from Explorer or a drop only shows under Recent, so
  Theia works as an everyday viewer too.
* **Image view:** zoom and pan, pixel values in nits, a histogram on a nits
  scale, statistics, pinned pixels and the file's EXIF. SDR preview (S)
  shows an HDR image as an SDR copy of it would look, or with everything
  above SDR white clipped, to see what SDR loses.
* **Versions of a shot:** ↑ and ↓ step through the files of the folder that
  show the same thing, by their names: `run4_lake` and `run5_lake`, the
  comparison set `01a …`, `01b …`, or one capture as JPEG XR and AVIF. Zoom
  and pan stay, so differences stand out. A strip of previews above the
  image shows them, or the whole folder, and V folds it into a thin line.
* **Compare view:** up to 8 images, up to 4 at once in a split, side by side
  or a grid, or flipped between in place. The strip has their previews here,
  and a click brings one on screen. Difference (D) colors where the copies
  differ from their original, and says how much of each is clearly
  different.
* **Sets:** images kept together for comparing, such as one view with a
  setting on and off. Save as set (Ctrl+S) in Compare keeps the ones on
  screen, and ↑ and ↓ go through all the sets of a folder, with the zoom
  and the layout as they were. They are in one small text file beside the
  images, `theia-sets.toml`, and an agent or a script can make them too,
  with `theia-cli sets`.
* **Conversions:** SDR JPEG, Ultra HDR and SDR to HDR, from the image
  view's ⋯ menu (T). A dialog asks for their settings, such as SDR white,
  and each file is named after them, so files at different settings can be
  compared. The SDR JPEG has Theia's own SDR look, the one SDR preview
  shows. An Ultra HDR file shows that SDR JPEG in any viewer, and its gain
  map brings back the HDR image where the screen has HDR. SDR to HDR goes
  the other way: it keeps an SDR image, such as a photo, as it is, and
  adds a gain map that GMNet, a neural network, predicts, which brightens
  its highlights on an HDR screen. `theia-cli` converts whole folders with
  the same settings.
* **External tools:** command lines in a file, run on an image from the
  same menu, such as hdrshot converting a capture to AVIF, or
  `scripts/dlss5_hdr.py` running NVIDIA's DLSS 5 on it with Visual
  Enhancer while keeping it HDR. A tool can say which images it takes, such
  as SDR ones only, and ask for numbers in the same dialog. A finished
  conversion's or tool's file opens in the compare view beside the image.
* **Move to Recycle Bin (Del):** images that didn't work out go to the
  Recycle Bin, or the Trash on Linux, with Undo. Theia never deletes a
  file for good.
* **Formats:** JPEG XR (NVIDIA and Windows HDR captures, scRGB), AVIF
  including HDR PQ and HLG, PNG including HDR PQ, Ultra HDR JPEG (gain maps),
  JPEG and WebP.

## Building and Running

Theia builds with stable Rust on Windows and Linux.

```sh
# The viewer, optionally with an image or folder to open.
cargo run --release -p theia-gui -- [path]

# The inspector: a file's metadata, color description and EXIF.
cargo run --release -p theia-cli -- inspect <file>

# SDR JPEGs of a folder of captures, with Theia's SDR look. Run it again
# later and only new captures convert. --help lists the settings.
cargo run --release -p theia-cli -- sdr-jpeg <folder>

# Ultra HDR JPEGs of a folder: that SDR JPEG, with a gain map back to HDR.
cargo run --release -p theia-cli -- ultra-hdr <folder>

# Ultra HDR JPEGs of a folder of SDR images: each image as it is, with
# GMNet's gain map. HDR images in the folder are skipped.
cargo run --release -p theia-cli -- sdr-to-hdr <folder>

# Images kept as a set, which Compare then goes through with the others of
# the folder. sets list prints them, and sets remove takes one out.
cargo run --release -p theia-cli -- sets add <image> <image> --label on --label off

# Both programs, theia and theia-cli, on PATH in ~/.cargo/bin.
cargo install --path crates/theia-gui
cargo install --path crates/theia-cli
```

On Windows the viewer opens no console window. Started from a terminal,
it prints its log there, but the prompt comes back at once.

## Development

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
cargo deny check licenses   # Every dependency permissively licensed.
```

The GPU tests skip themselves when no GPU adapter is available. CI runs all
of the above on Windows and Linux for every push to `main` and every pull
request; on Linux it uses Mesa's software Vulkan driver, so the GPU tests run
there too.

The design notes are in [docs](docs): [ARCHITECTURE.md](docs/ARCHITECTURE.md),
[COLOR_ENGINE.md](docs/COLOR_ENGINE.md), [HDR_AND_SDR.md](docs/HDR_AND_SDR.md)
and the UI design in [docs/design](docs/design/README.md). The requirements
are in [requirements.md](requirements.md).

### Screenshots

The screenshots above are drawn headlessly by the app's own renderer. To make
them again, after a UI change, run:

```sh
python scripts/readme_screenshots.py
```

It downloads the samples into `target/readme-samples` (about 110 MB, once)
and writes `docs/screenshots`. The HDR photos are cut from Poly Haven's HDRIs
and saved as BT.2020 PQ PNGs. The screenshots themselves are SDR, so HDR
shows in them as HDR badges, peaks and histograms rather than as brightness,
and the HDR photos have Theia's SDR look, as on an SDR display.

The samples are all CC0:

* Photos from [Wikimedia Commons](https://commons.wikimedia.org/wiki/Commons:Featured_pictures)
  by Wilfredo Rodríguez:
  [autumn house](https://commons.wikimedia.org/wiki/File:Autumnal_Retreat_in_Old_Quebec-_A_Canvas_of_Fading_Reds_and_Vibrant_Oranges.jpg),
  [Budapest at night](https://commons.wikimedia.org/wiki/File:Sz%C3%A9chenyi_Chain_Bridge_in_Budapest_at_night.jpg),
  [Hong Kong at night](https://commons.wikimedia.org/wiki/File:International_Commerce_Centre_on_Victoria_Harbour.jpg),
  [peacock](https://commons.wikimedia.org/wiki/File:Pavo_Real_Venezolano.jpg),
  [river rapids](https://commons.wikimedia.org/wiki/File:Jacques-Cartier_River_rapids_below_the_Montagne_de_la_Sautauriski.jpg),
  [rose](https://commons.wikimedia.org/wiki/File:Rosa_hybrida_salmon-orange_in_Jardin_universitaire_Roger-Van_den_Hende,_Quebec,_Canada.jpg)
  and [sunset boats](https://commons.wikimedia.org/wiki/File:Juan_Griego_Sunset.jpg);
  and by Julian Lupyan:
  [sailboats](https://commons.wikimedia.org/wiki/File:Sunset_Key_and_Sailboats,_Florida,_2025.jpg).
* HDRIs from [Poly Haven](https://polyhaven.com/hdris):
  [The Sky Is On Fire](https://polyhaven.com/a/the_sky_is_on_fire),
  [Shanghai Bund](https://polyhaven.com/a/shanghai_bund),
  [Spruit Sunrise](https://polyhaven.com/a/spruit_sunrise) and
  [Cobblestone Street Night](https://polyhaven.com/a/cobblestone_street_night).

## Acknowledgements

This software is based in part on the work of the Independent JPEG Group:
the `jpeg-encoder` crate, which writes Theia's JPEGs, uses its DCT.

The SDR to HDR plugin is a port of
[GMNet](https://github.com/qtlark/GMNet) (Yinuo Liao et al., "Learning
Gain Map for Inverse Tone Mapping", ICLR 2025), and builds in its
real-world weights, under its MIT License, Copyright (c) 2025 Yinuo Liao.
The license is in
[crates/theia-plugins/src/sdr_to_hdr/LICENSE-GMNET](crates/theia-plugins/src/sdr_to_hdr/LICENSE-GMNET).

## Dragging between monitors with different scaling on Windows

winit 0.30.13, which Theia uses directly and through `egui-winit 0.36.1`,
places the window its own way when a drag takes it to a monitor with
another scale. It nudges the window until it just counts as on the new
monitor, which leaves it half on each, away from where Windows put it
under the cursor. The next small move flips the scale back, and the
window fights the drag. This is tracked upstream:

- [winit #4041: unexpected resize between mixed-DPI monitors](https://github.com/rust-windowing/winit/issues/4041)
- [winit #4600: mixed-DPI drag still grows windows in 0.30.13](https://github.com/rust-windowing/winit/issues/4600)
- [winit PR #4341: prevent incorrect resizing and shifting](https://github.com/rust-windowing/winit/pull/4341)

The fix, which drops the nudge, is in winit 0.31, not in the 0.30 line
that Theia uses. So on Windows Theia hooks its window's messages
(`crates/theia-gui/src/scale_change.rs`). When the scale changes, the
window goes where Windows suggests, as Microsoft's docs ask, and Windows
is told the size that keeps the window's inside the same in logical
pixels. On 2026-12-22, dragging between a 4K display at 150% and an FHD
one at 100%, the window followed the cursor; at each of 40 scale changes
winit would have put it 12 to 158 px away from Windows' place. Drop the
hook once Theia moves to a winit with the fix.

With `--debug`, the log shows each scale change: the size Theia gave
Windows, and where winit would have put the window.

```powershell
cargo run -p theia-gui -- --debug
```
