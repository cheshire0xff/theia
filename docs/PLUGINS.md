# Plugins and Tool Results

How Theia's own plugins work and how to add one, how a tool in the tools
file says which images it takes and asks for settings, how any tool tells
Theia which files it wrote, and the DLSS 5 tool. The tools file itself,
with its placeholders, is described in [PHASE1.md](PHASE1.md), step 8, and
in the comments of the `tools.toml` Theia writes.

## Theia's Plugins

A plugin is a conversion built into Theia. It asks for its settings in a
dialog, remembers them, and names its file after them, so files at
different settings sit side by side for comparing. Theia has three:

* **SDR JPEG** writes an sRGB JPEG with Theia's SDR look, the one SDR
  preview shows (The Chosen Look in
  [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md)). It asks for SDR
  white, the peak cap and the JPEG quality, and writes
  `conversions-sdr-jpeg/shot white203 peak800 q95.jpg` next to the image.
  It decodes with Theia's own decoders, so it reads every format Theia
  opens, and refuses SDR images, which have no highlights to roll off.
* **Ultra HDR** writes a JPEG whose image, which every viewer shows, is
  the SDR JPEG at the same settings, with a gain map that viewers with
  HDR (Chrome, Edge, Android, Theia) brighten it by, back to the HDR
  image. Windows Photos doesn't read the gain map and shows the SDR
  image. It asks for SDR white, the peak cap, the base image's quality,
  and the gain map's quality and scale, and writes
  `conversions-ultra-hdr/shot white203 peak800 q95 gm90 s1.jpg`. The
  gain map has a channel per color, as the SDR look's fade toward white
  changes colors, and works in sRGB's colors, so colors outside sRGB
  come back clipped to it.
* **SDR to HDR** goes the other way: from an SDR image, such as a photo
  or a picture made by an image generator, it writes an Ultra HDR JPEG
  whose image is the SDR image itself, so viewers without HDR show it as
  it was. Its gain map, which GMNet predicts (see GMNet below), brightens
  the highlights on an HDR screen, up to 5 times SDR white. It asks for
  the base image's quality and the gain map's quality and scale, and
  writes `conversions-sdr-to-hdr/photo gmnet q95 gm90 s1.jpg`. It refuses
  HDR images, and Ultra HDR files that have a gain map already. An image
  in other colors than sRGB, such as Adobe RGB, is converted to sRGB for
  the base, with colors outside it clipped.

All three files keep the image's modified time, and say in EXIF:

- what made them: "Theia 0.2.0" as Software, and the plugin with its
  settings as ImageDescription, such as "SDR JPEG, white 203, peak 800,
  q95". An image's own description stays, with that line under it, so a
  file made in steps lists them, the first one first.
- when the picture was taken (DateTimeOriginal, with its offset from UTC),
  so photo services such as Google Photos date an uploaded copy by that. It
  is the image's own capture date, or without one its modified time, which
  hdrshot and the NVIDIA app keep at the capture time.
- the image's camera, lens and exposure, if it has them.

They never carry the image's location, so a copy made for sharing doesn't
give it away.

They come before the tools in the image view's ⋯ menu (T) and in the
library's right-click menu. On an image a plugin doesn't convert, its row
is greyed, as a tool's is (see Which Images a Tool Takes).
The dialog shows a slider and a typed value per setting, the file it
will write, and Copy command, which copies the `theia-cli` line for the
same settings. A run shows on a notice as a tool's does, and Compare
opens its file beside the image.

Each plugin lives in the `theia-plugins` crate as two things: its
settings page, as data (each setting's key, label, range, steps, unit
and note), and a function that converts one image. The viewer draws the
page as the dialog and runs the function on a worker thread; `theia-cli`
takes each setting as a flag and runs the function over many images.

## From the Command Line

`theia-cli sdr-jpeg`, `theia-cli ultra-hdr` and `theia-cli sdr-to-hdr`
convert files, folders (their images, not their subfolders') and
patterns such as `*.jxr`, which they expand themselves, as Windows
shells don't:

```sh
theia-cli sdr-jpeg --sdr-white 250 --quality 90 D:/Captures/Cyberpunk
theia-cli ultra-hdr --gain-map-scale 2 *.jxr
theia-cli sdr-to-hdr --folder D:/Gallery/hdr D:/Gallery/images
```

* **Settings** start from fixed defaults, never from those chosen in
  Theia, so a command gives the same files every time. The flags are the
  page's keys (`sdr_white` is `--sdr-white`), and a value out of range is
  refused. The dialog's Copy command gives the line for its settings;
  add a folder to it to convert the whole folder.
* **Done already:** an image whose file is there is skipped, so running
  it again on a growing captures folder converts only the new ones.
  `--overwrite` converts them again. `sdr-to-hdr` skips HDR images too,
  so it can run on a folder that has both.
* **At once:** several images convert at a time (`--jobs`, by default
  half the processor's threads, at most 4). A failed image doesn't stop
  the others; a summary ends the run, and the exit code says whether any
  failed.
* **Where:** `--folder` puts the files elsewhere, and `--name` sets the
  file name, such as `"01b {name} {settings}"`, so a script or an agent
  can write a folder of variants to flip through.
* **Other looks,** for comparing with Theia's: `sdr-jpeg` also takes
  `--curve`, `--drive`, `--fade-strength`, `--fade-start` and
  `--exposure`. Each is named in the file when it differs from Theia's
  look, as `shot white203 peak800 q95 reinhard nofade.jpg`. They are on
  the command line only, not in the dialog.

`--help` on each lists the settings and their ranges.

## plugins.toml

The choices made in the dialog are kept in `plugins.toml` in Theia's
config folder (`%APPDATA%\Theia`, `~/.config/theia`): one section per
plugin, and one per tool that asks for settings:

```toml
[sdr-jpeg]
sdr_white = 203
peak_cap = 800
quality = 95

[ultra-hdr]
sdr_white = 250
peak_cap = 800
quality = 95
gain_map_quality = 90
gain_map_scale = 1

[sdr-to-hdr]
quality = 95
gain_map_quality = 90
gain_map_scale = 1

["tool Upscale"]
scale = 2
write-to = 'temp'
```

`write-to` is where the dialog last wrote: `'temp'` for the temporary
folder, `'next'` next to the image. It is left out until the plugin or
tool first runs after 2026-12-22, and then it is next to the image.

Theia writes the whole file again each time the dialog runs a plugin or
a tool, so comments added to it are lost. Deleting a section forgets
those choices: the dialog starts at the defaults. `theia-cli` never
reads this file. Before step 10c the Ultra HDR plugin ran hdrshot, and
kept its choices under `[hdrshot-ultra-hdr]` and hdrshot's path under
`[hdrshot]`; Theia leaves those sections alone, and they can be deleted.

## GMNet

SDR to HDR's gain map comes from GMNet (Liao et al., "Learning Gain Map
for Inverse Tone Mapping", ICLR 2025, github.com/qtlark/GMNet, MIT
License), with its real-world weights, learned from phone photos. It was
chosen on 2026-12-19 over TrueHDR and the alternatives in the owner's
hdrization comparison: it only brightens what is bright, where TrueHDR
sometimes did more and looked uncanny. Its synthetic weights, learned
from game-engine renders, were tried too, and left out.

* **The port:** `crates/theia-plugins/src/sdr_to_hdr/` holds the network
  in Rust (`gmnet.rs`), its layers (`layers.rs`) and PyTorch's resizes
  (`resize.rs`), and runs on the processor, with no GPU and no Python. It
  works as GMNet's own test does: on the image at half its size, and on a
  256 × 256 thumbnail for the global branch. A 1672 × 941 image takes
  0.8 seconds on a 16-thread processor and at most 173 MB.
* **The weights** are GMNet's `checkpoints/G_realworld.pth`, 1,921,827
  floats, built into Theia from `gmnet-realworld.bin` (7.7 MB).
  `scripts/gmnet_weights.py` writes that file from the checkpoint, with
  the standard library only, and checks the checkpoint's SHA-256 first.
* **The checks:** `scripts/gmnet_reference.py` runs GMNet's own PyTorch
  code and writes what it gives into `test_assets/gmnet/`. The tests
  compare the port with it: the resizes within 1e-6, and the gain map of
  a crop of `kodim23.png` within 1e-5 (it was 5e-7). Run it again, with
  `uv run --with torch --with numpy --with pillow`, after changing the
  network or the weights.
* **No offset:** GMNet's gain multiplies a pixel's light, which is what
  an Ultra HDR gain map does when its offsets are 0. So the file has
  none, and shows GMNet's HDR picture: black stays black. The gain map is
  the same in each channel.
* **License:** GMNet's MIT License is in `LICENSE-GMNET`, next to the
  weights, and the README credits it.

## Adding a Plugin

1. In `crates/theia-plugins`, add a module with the plugin's `Page`, its
   settings, its file name and a `convert` function that takes the input,
   the output, the settings and a `Job`. The `Job` takes progress lines
   and says when Stop was pressed; check it between stages and return
   `Error::Stopped`.
2. In `theia-gui`, add the plugin to `builtins::Plugin`: its name, its
   command, which is both its `theia-cli` subcommand and its section in
   `plugins.toml`, its page, its folder, the images it converts and the
   work it does. The ⋯ menu, the dialog and the library's menu follow
   `Plugin::ALL`.
3. In `theia-cli`, add a subcommand whose flags are the page's keys. A
   test fails when a key has no flag.
4. Test the conversion in `theia-plugins`, the dialog headlessly as the
   other views are, and the flags as `theia-cli`'s tests do.

A plugin whose settings are whole numbers needs no mockup: the approved
dialog draws its page. A program's path, with Browse…, was approved too,
for hdrshot, though no plugin has one since step 10c. A new kind of
control, such as a choice or text, is new UI, so it goes to the user as
a mockup the first time.

## Which Images a Tool Takes

A tool in `tools.toml` takes every image, unless its `accepts` line says
which ones (since 2026-12-28):

```toml
accepts = ["sdr"]               # SDR images
accepts = ["hdr avif"]          # HDR AVIF images
accepts = ["sdr", "hdr avif"]   # both
```

* **An entry** is `sdr` or `hdr`, a format, or both. The formats are `png`,
  `jpeg`, `webp`, `avif` and `jxr`. One entry that fits the image is
  enough.
* **HDR images** are the ones the library marks HDR. An Ultra HDR JPEG is
  one, although viewers without HDR show it as SDR.
* **The format** is the one the file's extension says, as in the library.
* **In the menus** a tool that doesn't take the image is greyed and says
  what it is for, such as "Only for SDR images". A click on it, or its
  number, does nothing. Theia's own plugins go by the same rule: SDR JPEG
  and Ultra HDR are for HDR images, SDR to HDR for SDR ones.
* **An image Theia hasn't read yet,** such as a tile whose thumbnail isn't
  made, may not say whether it is HDR. The row then stays as it is. Theia
  reads the image when the tool starts, and if the tool doesn't take it,
  the notice says why and the tool doesn't run. Nor does it run when Theia
  can't read the image. A tool that takes the image both as SDR and as HDR
  starts at once, even if Theia can't read it: `["png"]` on a PNG, or
  `["sdr", "hdr avif"]` on an AVIF.
* **A mistake,** such as `"tiff"`, is the tool's problem, shown in Settings
  and on its menu row, and the tool doesn't run.

## A Tool That Asks for Settings

A tool in `tools.toml` can ask for whole numbers before it runs, in the
same dialog as Theia's plugins, with a `[[tool.setting]]` under it for
each:

```toml
[[tool]]
name = "Upscale"
command = "python C:/Scripts/upscale.py ${input} ${output}"
output = "${input.dir}/upscaled/${input.stem} x${scale}.png"

[[tool.setting]]
key = "scale"      # --scale, and ${scale}
label = "Scale"    # its name in the dialog
default = 2
min = 1
max = 4
step = 1           # what the arrow keys add; 1 when left out
unit = "×"         # left out for none
note = "How many times wider and taller"   # a line under it, or none
```

* **In the command:** each value goes to the end of the command as
  `--key value`, unless the command puts `${key}` where it wants it.
  The dialog shows the flags it adds.
* **In the output:** `${key}` gives each value its own file, so runs at
  different settings sit side by side.
* **Keys** are lowercase letters, digits and `_`, starting with a
  letter, and can't be `input`, `output` or `plugins`. `min` is below
  `max`, the default between them, and the step from 1 to the range.
  A setting that breaks a rule is the tool's problem, shown in Settings
  and on its menu row, and the tool doesn't run.
* **Remembered** in `plugins.toml`, under the section `tool <name>`.

The menus add "…" to such a tool's name, and Settings lists what
it asks for. A tool that needs more than numbers, such as several steps
or a choice of files, is a script that asks for itself, in a terminal or
a window of its own.

Its dialog can send its file to the temporary folder, for trying
settings, if the command writes through `${output}` (or `${output.dir}`
and the like) and the tool isn't detached: Theia moves the output there
and fills in that path. A tool with no `output` can't go there, as Theia
has no path to send there. One that has an `output` can still name its
files itself, in the result file below.

## The Python Plugins

Before step 10b the first two plugins were Python scripts, run with uv, that
asked for their settings in a terminal. Their SDR JPEGs matched the Rust
plugin's by eye, so they were removed on 2026-12-12.

Theia wrote them to `plugins` in its config folder at start. It no
longer does, and leaves the files that are there alone; the folder can
be deleted. `${plugins}` still names it, so a tools file of that time
keeps working. A tools file written before step 10b has lines that run
`sdr_jpeg.py` or `hdrshot_ultra_hdr.py`: Theia leaves those out of its
menus, as it has them built in, and Settings says so beside them.
They can be deleted.

## The Result File

Any tool can tell Theia which files it wrote. This is for tools whose
file names aren't known before they run, such as a name made from a
setting the tool asks for.

Each run gets an empty file, named in the `THEIA_RESULT` environment
variable. The tool writes `key=value` lines to it, as GitHub Actions'
`$GITHUB_OUTPUT` does. Theia reads it when the tool ends, then deletes
it. Nothing a tool prints is read this way, so its log can't pretend to
be a result.

* **`output=<path>`** names a file the tool wrote. One line per file;
  the first is the one Compare opens. A relative path is taken from the
  image's folder. Spaces around the path are dropped.
* **Other keys** are ignored for now, so new ones can be added later.
* **Encoding:** UTF-8. UTF-16 with a byte order mark, which Windows
  PowerShell 5.1's `>>` writes, is read too.
* **The tool's `output`.** When the tool names files, they take the
  place of its `output` for Compare and for deciding success. A tool
  that doesn't know about the file keeps its `output`, as before.
* **Success** is exit code 0, every named file there, and none of them
  the image itself. Otherwise the notice says the tool finished without
  writing its output, and the log says which file was missing.
* **Keep.** When the dialog sent the tool to the temporary folder, Keep
  moves every named file that is in the folder of the `${output}` it got,
  or in a folder inside that, to the same place next to the image, under
  its own name. A file the tool wrote elsewhere stays there. Only the
  `${output}` itself replaces a file of its name. A name the tool picked
  can be another file's, or the image's own, so when it is taken, the
  file gets a number: `shot (2).png`.
* **Name only what this run wrote.** Theia doesn't check that a named
  file is new, so a file an earlier run left counts as written.

Writing a line from different languages:

```python
with open(os.environ["THEIA_RESULT"], "a", encoding="utf-8") as file:
    file.write(f"output={path}\n")
```

```sh
echo "output=$out" >> "$THEIA_RESULT"
```

```bat
rem cmd writes in the console's code page. Where Windows' UTF-8 option
rem is on, that is UTF-8; elsewhere switch to it for non-ASCII names.
chcp 65001 >nul
echo output=%OUT%>> "%THEIA_RESULT%"
```

```powershell
Add-Content -Path $env:THEIA_RESULT -Value "output=$out" -Encoding UTF8
```

## DLSS 5, Keeping HDR

`scripts/dlss5_hdr.py` runs NVIDIA's DLSS 5 neural rendering on an image
with Visual Enhancer (Merserk; Windows and an NVIDIA RTX card) and keeps
an HDR image HDR. It is a tool, not a plugin: Visual Enhancer isn't part of
Theia, may not be passed on, and runs only on Windows. It needs uv, which
fetches NumPy and OpenCV for it, and hdrshot. Built on 2026-12-22, from the
workaround in [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md), whose
"The Tool" section says why it works as it does.

```toml
[[tool]]
name = "DLSS 5, keeping HDR"
command = 'uv run --script C:/theia/scripts/dlss5_hdr.py ${input} ${output} --ve C:/Tools/VisualEnhancer/VE_CLI.exe --hdrshot C:/Tools/HDRShot/hdrshot-cli.exe'
output = "${input.dir}/conversions-dlss5/${input.stem} strength${strength} style${style} passes${passes}.avif"

[[tool.setting]]
key = "strength"
label = "Strength"
default = 100
min = 0
max = 200
step = 10
unit = "%"
note = "How strongly DLSS 5 changes the image"

[[tool.setting]]
key = "style"
label = "Style"
default = 0
min = 0
max = 2
note = "Visual Enhancer's Style 0, 1 or 2"

[[tool.setting]]
key = "passes"
label = "Passes"
default = 1
min = 1
max = 4
note = "How many times DLSS 5 runs"
```

* **An HDR image** is decoded by hdrshot, made SDR with hdrshot's curve
  (203 nits is white, light below 75% of white stays as it is), and run
  through DLSS 5. The factor DLSS 5 changed each channel's light by is
  then applied to the HDR image, fading out where the SDR image was near
  white, and hdrshot writes an AVIF at quality 98 with the image's
  modified time. A 4K capture takes 10 to 16 seconds.
* **An SDR image,** such as a JPEG or a WebP, goes through DLSS 5 as it
  is, and comes out as a PNG with the AVIF's name, in about 2 seconds.
  hdrshot says which images are HDR, but it doesn't read WebP, which is
  always SDR, so a WebP goes straight to Visual Enhancer.
* **Settings:** Visual Enhancer's strength goes from 0 to 2; the tool asks
  for it in percent, as settings are whole numbers. Its styles have no
  names, only numbers, and change the image more than strength does:
  Style 1 is much darker than 0 and 2. Preset B, Visual Enhancer's
  default, is always used.
* **Passes,** 1 to 4, run DLSS 5 again on its own result. Each pass changes
  the image about as much as the first, so 4 is a heavy look, and they take
  next to no extra time. Visual Enhancer's command line has no flag for
  them, only its preset files do, so the tool writes such a file for it.
* **Its file** is named in `THEIA_RESULT`, so an SDR image's PNG opens in
  Compare and can be kept from the temporary folder too, and a run at the
  same settings counts as written although the file keeps the image's
  modified time. The PNG isn't the `output` above, so one kept again at
  the same settings gets a number and doesn't replace the first.
