# HDR Conversion Findings (December 2026)

Experiments on NVIDIA app captures, to decide what Theia should build and
what existing tools already cover. The main test image is the Forza Horizon 6
JPEG XR in `test_assets` (3840x2160, Rgba128Float scRGB, mean 95.5 nits, peak
881 nits; the peak is the game's HDR peak setting, so highlights are clipped
there). The Ultra HDR comparison and the Zonerama AVIF test used Last of Us
captures with much brighter highlights.

All numbers were measured against the original decoded by the Windows imaging
codec (WIC), which is the reference here. Unless a section names other images,
they hold for the Forza image only.

## How Measurements Were Made

* `scripts/jxr_dump_wic.ps1` decodes a JPEG XR with WIC and writes raw linear
  Rec.709 RGB in nits (scRGB value x 80) as a reference file. Windows only.
* `scripts/hdrprobe` decodes AVIF or PNG with `theia-codecs`, applies PQ and a
  Rec.2020 to Rec.709 matrix, and compares every pixel with the reference:
  luminance statistics, per-pixel relative luminance error, chromaticity
  distance, and container metadata (CICP, CLLI, av1C chroma subsampling).
  It assumes the input is PQ Rec.2020.
* SDR images were compared in sRGB code values (0 to 255) after converting
  embedded ICC profiles to sRGB. Blurring both images slightly (Gaussian,
  radius 2) before comparing removes JPEG noise and shows tone differences.

The Forza comparison folder lives outside the repo at `..\hdrshot-forza-test`.
It holds numbered pairs (`NN <conversion>.<ext>` next to `NN orig.jxr`) and
Zonerama groups (`1NNa`, `1NNb`, `1NNc`); every `orig.jxr` is a hard link to
one original.

## Existing Tools

| Tool | License | What it covers |
| --- | --- | --- |
| hdrshot (snaketech-tu) | Apache-2.0, Rust | JPEG XR to HDR PNG, HDR AVIF, Ultra HDR and SDR. Batch, watch folder. Windows, Linux, macOS. Uses the pure-Rust `jxr` crate. |
| JXRConverter (zmz125000) | MIT code, GPL-3.0 apps | Many HDR targets, several SDR tone mappers, Qt GUI. |
| jxr_to_avif (ledoge) | GPL-3.0 | 12-bit 4:4:4 PQ AVIF, one file per run. |
| hdrfix (brion) | MIT | Rust. JPEG XR to SDR only, several tone mappers, uses `jpegxr`. |
| HDRView (wkjarosz) | BSD-3 | HDR viewer with true HDR output on Windows, macOS and Wayland. Reads AVIF and PNG cICP, not JPEG XR. |
| tev (Tom94) | GPL-3.0 since 1.31 | HDR viewer, reads JPEG XR and AVIF. |

Nothing found combines a library view, split comparison and DLSS pairing,
which is what Theia's viewer is for.

## hdrshot 2.5.0 Results

| Output | Size | Time | Median luminance error | Max |
| --- | --- | --- | --- | --- |
| Original JPEG XR | 34.2 MB | | | 881 nits |
| HDR PNG, 16-bit PQ | 22.9 MB | 4.4 s | 0.35% | 883 |
| AVIF q100 | 10.9 MB | 8.2 s | 0.37% | 897 |
| AVIF q98 | 4.7 MB | 5.3 s | 0.96% | 921 |
| AVIF q90 (default) | 1.5 MB | 3.8 s | 4.5% | 1153 (overshoot) |
| jxr_to_avif, 12-bit 4:4:4 | 19.6 MB | | 0.08% | 881 |

* AVIF numbers come from Theia's own AVIF decoder (`rav1d`). The first
  measurements used `zenavif`, which read each level about one 10-bit code
  too bright and made every AVIF error look slightly larger.
* AVIF output is 10-bit, 4:4:4, full range, CICP 9/16/9, with CLLI and mDCV.
  MaxCLL 881 and MaxFALL 101 match the source.
* Error falls steadily with quality, so it is compression, not a color bug.
* `--avif-speed 4` saved 2% of size for 6x the time. Not worth it.
* SDR: one tone mapper with `--sdr-white` and `--sdr-peak`. The default white
  of 80 nits washes out highlights; 203 looks clearly better.
* hdrshot's decode of this NVIDIA file is correct. Its `jxr` crate (pure Rust,
  MIT or Apache-2.0) is therefore Theia's JPEG XR decoder.

Decision: Theia does not build its own converter. hdrshot covers conversion,
and the viewer runs it as an external tool.

Chosen arrangement: AVIF q98 for keeping, Ultra HDR JPEG with white 203 for
sharing (see "Ultra HDR Against AVIF" below). hdrshot writes one HDR format per
run, so it takes two commands:

```text
hdrshot-cli --hdr --format avif --avif-quality 98 -o <out>\avif <folder>
hdrshot-cli --hdr --format ultrahdr --sdr-white 203 -o <out>\ultrahdr <folder>
```

## Zonerama and Google Photos

Files uploaded and downloaded again:

| Upload | Service | Download |
| --- | --- | --- |
| Ultra HDR JPEG from hdrshot | Zonerama, Google Photos | Byte-identical to the upload |
| 10-bit PQ AVIF from hdrshot, q98 (Last of Us) | Zonerama | Converted to a complete Ultra HDR JPEG |
| 12-bit PQ AVIF from jxr_to_avif (Forza) | Zonerama | A JPEG whose XMP announces a gain map that is missing: SDR only |

Zonerama's Ultra HDR made from AVIF:

* The base image is 8-bit 4:2:0, tagged with a **Rec.2020** ICC profile whose
  curve is the BT.709 camera curve, not sRGB. The gain map is full resolution,
  three channels, with a gamma of about 0.19.
* Decoded at full HDR it matches the original: SDR white about 205 nits, mean
  and peak luminance match, median per-pixel error 3.5% (hdrshot's own Ultra
  HDR: 3.1%), 99th percentile 32% (hdrshot: 21%). It is 6.3 MB, against 4.3 MB
  from hdrshot and 5.2 MB for the AVIF.
* hdrshot 2.5.0 misreads these files (45% median error) because it decodes the
  base as sRGB and ignores its ICC profile.
* Why the Forza download lost its gain map is unknown. Its segments were
  reordered and its multi-picture index removed, so something rewrote it.

The Forza download's SDR tone curve, fitted against the original
(`zonerama_curve.txt`, source nits to output relative luminance where 1.0 is
SDR white):

| Source | 10 | 100 | 203 | 400 | 881 nits |
| --- | --- | --- | --- | --- | --- |
| Output | 0.047 | 0.35 | 0.55 | 0.75 | 0.92 |

* Shadows are linear with white near 210 nits; rolloff starts around 20 nits.
* Applying the curve as a luminance ratio matched best; per-channel was nearly
  as good.
* Fitted curve vs Zonerama after blur: median 1.0 code, mean 1.8.
  Best hdrshot setting (`--sdr-white 250`): median 3.3, mean 4.9.
* This was fitted on one image. A fit on 243 images later found one fixed
  curve for all of them, not one adapted to each image's peak. See "SDR
  Tone Mapping" below.

## Ultra HDR Behaviour

* Ultra HDR stores brightness relative to SDR white, not absolute nits. The
  viewer places SDR white at its own level. On Windows that is the "SDR content
  brightness" slider, stored per monitor as `SDRWhiteLevel` under
  `HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers\MonitorDataStore`
  (1000 = 80 nits). The test PC uses 2000, so 160 nits.
* An Ultra HDR file made with `--sdr-white X` matches the original only when
  the viewer's SDR white is X. Raising the slider brightens everything,
  including shadows, and leaves less headroom so the gain map is only partly
  applied, which looks flat.
* hdrshot's Ultra HDR output is valid: rebuilding HDR from base plus gain map
  matched the original within 2.4% median, with white at the chosen level.
* Conclusion: PQ AVIF for archiving and comparison; Ultra HDR for sharing,
  made with white 203.

### Ultra HDR Against AVIF

Four Last of Us captures with highlights from 1,557 to 10,000 nits, each
converted to Ultra HDR (white 203) and AVIF q98. HDR was rebuilt from the
Ultra HDR files with hdrshot (`--input-white 203`) and compared with the
original:

| | Ultra HDR | AVIF q98 |
| --- | --- | --- |
| Mean and peak luminance | Match, including 10,000-nit lights | Match |
| Median per-pixel luminance error | 2.3 to 3.4% | 0.95 to 1.15% |
| 99th percentile error | 17 to 21% | 4.3 to 4.9% |
| Chromaticity error | About twice AVIF's | Lower |
| Size | 3.6 to 5.2 MB | 4.5 to 5.9 MB |

* Ultra HDR keeps the full range. Its errors are local, likely from the
  lower-resolution gain map at fine detail and edges.
* A side-by-side look in Light Matter found them equal, but it was done at a
  100% SDR slider (little headroom) and Light Matter may not output HDR at all,
  so it proves nothing. `scripts/hdr_test_chart.py` makes a chart that shows
  whether an app displays HDR. The choice rests on the measurements.
* The pairs are in `..\hdr-ultra-vs-avif-test`, one `a` (Ultra HDR) and `b`
  (AVIF) file per capture. Group 01 is Forza, the rest Last of Us; `02c` is
  Zonerama's Ultra HDR made from the `02b` AVIF.

## SDR Tone Mapping

Done on 2026-12-10 and 2026-12-11. hdrshot's SDR images, and the SDR base of
its Ultra HDR files, often looked worse than Zonerama's or than a plain clip.
This section explains why, recreates Zonerama's tone map, and records the
look chosen for Theia.

The scripts and fit data are outside the repo, in `..\tonemap-research`
(its README.txt says what each script does). The comparison folders are
`..\zonerama-tonemap-test`, `..\tonemap-looks-test` and
`..\tonemap-curves-test`. Errors below are RMS in sRGB codes (0 to 255).
"Smooth blocks" are 8x8 blocks with little detail, where JPEG noise is
small.

### hdrshot's SDR Curve

* The curve (`ToneCurve` and `tone_map_sdr` in hdrshot-core's `color.rs`)
  is the identity up to 75% of SDR white. Above that, an extended Reinhard
  curve brings the peak to white. The peak is `--sdr-peak`, or by default
  the image's 99.9th percentile, and never less than white.
* It is driven by each pixel's brightest channel and scales all three
  channels by the same factor, so hue and saturation are kept. Bright
  saturated colors therefore stop getting brighter once their brightest
  channel reaches white. In a Where Winds Meet sunset, the sky's brightest
  channel was about 3 times its luminance, so the sky's luminance stopped
  near 0.32 of white: a flat orange sky.
* `--sdr-peak` equal to `--sdr-white` clips, but still keeps hue. It doesn't
  give the look of a per-channel clip, where bright colors turn yellow,
  then white, as in the game's own SDR.
* The Ultra HDR base is 4:4:4, with a one-channel gain map.

### Zonerama's SDR, Recreated

Input: 300 Where Winds Meet captures downloaded from Zonerama, 243 of them
matched to their JPEG XR originals. Like the Forza download above, these
hold only the SDR base: their XMP announces a gain map that isn't there. A
download from 2026-12-10 does have one: three channels, full size,
Rec.2020.

Zonerama's tone map, from linear Rec.2020 nits:

1. `n = mean(R, G, B)`: the mean of the channels, not luminance.
2. Scale all channels by `T(n) / n`. T is a Hable-family curve,
   `hab(x) = (x(Ax + CB) + DE) / (x(Ax + B) + DF) - E/F` with x = nits /
   scale, divided by `hab(white)`. The free fit gave A 5.90e-3, B 9.66e-2,
   C 1.1452, D 0.411, E 2.31e-2, F 0.6109, scale 88.45, white 42.16. These
   aren't unique. Hable's standard constants (Uncharted 2: 0.15, 0.50,
   0.10, 0.20, 0.02, 0.30) with x = nits / 74 and white near 1,220 nits do
   nearly as well.
3. Fade to white: `top` = the largest channel after step 2,
   `w = clip(0.285 * (top - 0.289), 0, 1) ^ 0.903`, and
   `out = (1 - w) * scaled + w * T(each channel)`, clipped to 0 to 1.
   Bright colors move toward the per-channel result, so they go yellow and
   white instead of staying saturated.
4. Encode with the BT.709 camera curve, tag the Rec.2020 ICC profile, and
   save as JPEG 4:2:0 with Zonerama's own quantization tables.

How close it is:

* Smooth blocks over all 243 images: RMS 0.70 codes. Per image, the median
  is 0.61, the worst is 1.73.
* JPEGs made with the model and Zonerama's quantization tables differ from
  Zonerama's by 1.10 to 2.82 RMS. JPEG noise alone accounts for 0.88 to
  2.33, so the model is about 1.1 to 1.3 times the noise floor.
* The curve is the same for every image. It doesn't adapt to the peak.

What didn't fit, on smooth blocks:

| Candidate | RMS |
| --- | --- |
| Driven by luminance instead of mean RGB | 3.19 |
| Driven by the brightest channel | 9.3 |
| Mean RGB, clipped, no fade | 1.95 |
| Reinhard, extended Reinhard, BT.2390 | 4.0, 1.6, 2.6 on the median curve |
| ACES (Narkowicz), BT.2446 method A | 16, 12 to 17 |
| Working in Rec.709 instead of Rec.2020 | worse |

The fewest settings that reproduce it (`knobs.py`):

| Settings | RMS | Worst image |
| --- | --- | --- |
| Hable with standard constants: exposure 74 nits per unit, white 1,220 nits; fade strength 0.32, start 0.26 | 0.81 | 2.01 |
| The same without the fade | 1.98 | 8.46 |
| The same driven by luminance | 1.41 | 4.19 |
| Reinhard (mid, white) instead of Hable, with the fade | 1.81 | 6.62 |

So 4 numbers, the mean-RGB drive and a Rec.2020 working space describe
Zonerama. The drive and the fade decide the look more than the curve
family does. Hable is also one of the curves MPC-BE and mpv offer.

### The Game's Own SDR

Two Where Winds Meet captures of the same view, with the game's HDR on and
off, compared on 16x16 blocks smooth in both:

* The game's SDR is its own grade. Midtones are brighter (SDR white near
  155 to 170 nits) and bright colors fade hard to white: saturation 0.49 in
  HDR fell to 0.04 at 300 to 500 nits.
* The best fit was Zonerama's model with 1.87 times the exposure, at 12
  codes RMS. hdrshot with white 187 was 17.8, a clip at 205 nits 19.4.
* Matching a game would take capture pairs for every game and still not be
  exact, since the SDR image isn't made from the HDR one. Not pursued.

### The Chosen Look

Picked by flipping through rendered variants, not by tuning settings per
image:

1. `..\tonemap-looks-test`: 10 scenes from 9 games, each as hdrshot white
   203, Zonerama, Zonerama 1.87 times brighter, Zonerama without the fade,
   ACES and a clip at 203 nits. Zonerama won 4 of the 5 scenes judged, by a
   wide margin on a sunset. hdrshot won only a dim overcast scene
   (The Last of Us, almost nothing above 203 nits), narrowly.
2. `..\tonemap-curves-test`: Reinhard, Mobius, BT.2390, Hable and ACES, with
   mpv's formulas, each inside Zonerama's method (mean RGB and the fade),
   each brought to the image's own peak. Hable won. Zonerama won only an
   Uncharted sunset with a 1,422-nit peak, where the sun set the peak and
   darkened the whole scene.
3. Group 07 there: Hable with no cap, a cap of 1,000 nits and a cap of 800
   nits. 800 won.

Hable came out darker than Zonerama in most scenes (median luminance about
half), and was still preferred: it keeps midtones near their real level
and compresses only highlights, so it looks closer to the HDR original.
Zonerama lifts midtones to make the image look bright in SDR.

The look, from linear Rec.2020 nits:

1. `x = nits / 203`, so 1 is SDR white.
2. `n = mean(R, G, B)` per pixel. `peak` = the 99.9th percentile of n over
   the image, kept between 1 and 800 / 203.
3. `h(v) = (v(0.15v + 0.05) + 0.004) / (v(0.15v + 0.5) + 0.06) - 0.02 / 0.3`
   and `T(v) = h(v) / h(peak)`: mpv's Hable.
4. `scaled = x * T(n) / n`.
5. Zonerama's fade: `w = clip(0.285 * (max(scaled) - 0.289), 0, 1) ^ 0.903`
   and `out = (1 - w) * scaled + w * T(each channel of x)`, clipped to 0
   to 1.
6. Convert Rec.2020 to Rec.709, clip, and encode with the sRGB curve.

In a dim scene, with its peak at 203 nits or below, the curve puts 203 nits
at white and lifts the rest a little (18% grey comes out at 22%). In the
dim overcast scene this came out slightly brighter than Zonerama. No
highlight above 800 nits can set the peak.

This look is meant for an SDR JPEG plugin (step 8d of [phase 1](../PHASE1.md))
and Theia's SDR preview (step 10). HDR AVIF is unaffected, since nothing
there is tone mapped.

## Visual Enhancer and DLSS 5

Visual Enhancer v27.5 (Merserk, Windows, RTX, not open source) runs "DLSS
Neural Rendering" on single images through `VE_CLI.exe render`.

* It reads HDR AVIF (dry run reports `"hdr": true`) but always writes sRGB
  SDR: AVIF 8-bit 4:2:0, and 16-bit PNG, TIFF and JPEG XL all carry sRGB.
  No HDR output option in the CLI.
* With HDR input it first applies its own flat, dark HDR to SDR conversion.
  That step accounts for most of the visible change (about 30 codes mean
  difference from a white-203 SDR). The model itself changes an SDR input by
  about 7 codes at default strength and 14 at `--strength 2`. Strength 0 is
  identity for SDR input.

### HDR Workaround

`scripts/dlss_hdr_transfer.py` keeps HDR:

1. Make a good SDR version (hdrshot, white 203) and run `VE_CLI render` on it.
2. Per pixel and channel, in linear light:
   `ratio = (dlss_sdr + 0.004) / (sdr_in + 0.004)`.
3. Where the SDR input was clipped (max channel > 0.98), use ratio 1, since
   DLSS saw no detail there.
4. `hdr_out = hdr_original * ratio`, write a 16-bit PQ Rec.2020 PNG with cICP,
   then encode AVIF q98 with hdrshot.

Result: a valid PQ AVIF (MaxCLL 881), mean 92.9 nits versus 95.5, median
per-pixel change 12%, no visible artifacts. Limitation: DLSS never sees the
HDR data, so its changes to highlights that were compressed in SDR carry over
only approximately. This is a natural candidate for a Theia custom command
(FR-7.1), and became one on 2026-12-22: see The Tool below.

### The Tool

Done on 2026-12-22 with Visual Enhancer v27.5 on an RTX 5090, driver
621.47. `scripts/dlss5_hdr.py` is the workaround as a tool for Theia's
tools file ([PLUGINS.md](../PLUGINS.md) shows its entry). Measured on the
Last of Us, Ghost of Tsushima and Uncharted captures in
`experiments\tonemap-looks-test`:

* **VE_CLI's defaults** are Preset B, Style 0 and strength 1, whatever the
  app is set to (it was at Style 2 here). The styles have only numbers.
  On the Last of Us image they differ from each other by 5 to 6 codes on
  average, presets A and B by 3, strength 2 from 1 by 4, and 0.5 from 1
  by 2. So the tool names the preset, style and strength each time.
* **Passes:** Visual Enhancer can run DLSS 5 up to four times in a row,
  each time on the last result. VE_CLI has no flag for it, only `nr_passes`
  in a preset file (`--preset`). The file is JSON with `format`
  `dlss5-visual-enhancer-settings-preset`, a `name`, a `schema_version`
  (v27.5 reads 1 to 50, and the list of steps counts from 9 on) and
  `settings`. Those need `image_enabled_stages: ["neural_model"]`, as a
  preset turns off every step it doesn't name. The strength and style
  flags still count. One pass by preset is the same, pixel for pixel, as
  VE_CLI without one, although the app was at 2 here. Each pass changes
  the image about as much as the first: a 4K JPEG by 4.9, 10.3, 15.6 and
  20.0 codes on average for one to four, each in about 2.4 seconds, and
  the Horizon capture by a median of 7.6% for one, 14.7% for two and 26.9%
  for four.
* **Bit depth:** `--bit-depth 16` writes 8-bit values; every value is a
  multiple of 257.
* **Overwriting:** VE_CLI refuses to write over an existing file ("Output
  already exists"), so the tool renders into a new temporary folder.
* **Time:** the first render after a while took 14 seconds for a 4K image,
  the next ones 2. The whole tool takes 10 to 16 seconds for a 4K image.
* **What DLSS 5 does to light** (Style 0, the median change of each
  pixel's brightest channel, by its SDR level): in the two sunlit images
  it lifts the darkest levels (below 5% of white) by 4 and 16%, and dims
  everything above half of white by 4 to 9%. On Uncharted that dimming is
  even: above 85% of white, eight pixels in ten dim by 5 to 8%. The dark
  Last of Us image has almost nothing above half of white; its darkest
  levels dim by 4%, and white that is blown out in the SDR image (all
  above 203 nits there) dims by 29%.

How the tool differs from the workaround:

1. **Its own SDR image,** made with hdrshot's curve (identity up to 75% of
   white, an extended Reinhard curve bringing the 99.9th percentile of the
   brightest channel to white, all three channels scaled alike). Making it
   itself lets it know which pixels the curve squeezed.
2. **The plain factor, also above the knee.** Undoing the curve for
   DLSS 5's change would make the SDR of the result match DLSS 5's output
   there too, but it would multiply the even 4 to 9% dimming by up to four
   in the highlights and dull them. Carried over as a factor, the dimming
   is even in the HDR image too.
3. **A smooth fade** from 0.90 to 0.99 of white (brightest channel, linear)
   instead of a hard cut at 0.98, so no edge shows where it starts. About 1%
   of a sunlit image is kept as it was, and 7 to 17% fades.
4. **Colors outside Rec.709,** whose channel the SDR image clipped, keep
   that channel; only the change goes back to Rec.2020, so a pixel DLSS 5
   left alone keeps its light exactly.
5. **A limit on the factor,** four times up or down for each pass. One
   pass hardly ever reaches it (0.02% of the Horizon image). At four
   passes a limit that didn't grow would cut 4 to 15% of the pixels, one
   channel more than the others, and leave dark areas yellow or green
   where DLSS 5 made them grey. Growing, it leaves those pixels 7 to 10
   codes from DLSS 5's output instead of 14 to 16.

Checked by making the result SDR again with the same curve: below the
knee, where 75 to 100% of the pixels are, it is 1 to 2 codes from
DLSS 5's output on average, mostly from the damping near black (the 0.004
added before dividing). Between the knee and the fade it is 3 to 4 codes
off, as the curve isn't undone. The AVIF is within 1.3% (median
luminance) of the image the tool computed, as AVIF at quality 98 is.

The comparison folder is `experiments\dlss5-test`: four scenes with
people (Horizon, Where Winds Meet, Cyberpunk neon, the FF7 sunset), each
through the tool at Styles 0, 1 and 2, strength 100%, then the original
as AVIF q98, so flipping shows only what DLSS 5 changed. Style 1 darkens
most: Horizon's average light went from 64.7 to 51.3 nits, against 62.2
and 61.2 for Styles 0 and 2. Crops showed no edge where the fade starts
and no broken pixels; on faces DLSS 5 adds skin texture and darkens them.
Style 0, Visual Enhancer's own, stays the tool's default: the owner's
choice on 2026-12-22.

## Scripts

| File | Purpose |
| --- | --- |
| `scripts/jxr_dump_wic.ps1` | WIC JPEG XR decode to raw nits reference |
| `scripts/jxr_sample_wic.py` | Sample a WIC dump into the small reference file a test reads (`test_assets/forza-jxr-wic-samples.txt`) |
| `scripts/hdrprobe` | Compare PQ AVIF or PNG against the reference |
| `scripts/fit_sdr_curve.py` | Fit an SDR tone curve, score hdrshot settings, build a matched SDR. Modes `curve`, `grid`, `match`; set `WORK` and `TEST` folders |
| `scripts/dlss_hdr_transfer.py` | Move a DLSS SDR change onto the HDR original |
| `scripts/hdr_test_chart.py` | PQ test chart: a hidden word and highlight steps that show only in HDR |
| `scripts/sdr_to_pq.py` | Show an SDR file at any SDR white, such as 1000 nits, by baking the display step into a PQ PNG |

These are research scripts, not product code. They need Python with NumPy
and Pillow.
