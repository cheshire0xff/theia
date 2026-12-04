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
* Fitted on one image. Zonerama may adapt the curve to each image's peak;
  check with a second image with a different peak before relying on it.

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
(FR-7.1).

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
