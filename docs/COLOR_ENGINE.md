# Theia Color Engine

## Why use CIE 1931 XYZ as the RCS?

An RGB triplet is not meaningful by itself. Its channels only acquire a color
meaning from the chromaticities of the red, green, and blue primaries, the
reference white, and the transfer function used to encode the values.

CIE 1931 XYZ provides a device-independent Reference Connection Space (RCS).
Its tristimulus coordinates describe a color relative to a standard observer
model rather than relative to one display's RGB primaries. That gives the
pipeline a common intermediate space:

```text
source RGB -> source XYZ -> destination RGB
```

The XYZ intermediate is not a request to clamp colors into the visible gamut.
Values can remain outside the destination RGB range while the transform is
being calculated. This matters for wide-gamut and HDR work: negative or
above-one destination channel values can carry information that a later gamut
mapping or display stage must decide how to handle.

Every image carries one color description: its primaries, one transfer
function from a single model, and where that description came from. Decoders
keep the file's encoded samples at their native depth. The viewer uploads
those samples and the shader decodes them, while the pixel inspector decodes
one pixel on the CPU with the same functions, so the image is never linearized
twice and never stored twice.

When an image contains an ICC profile, the decoder uses `moxcms` to parse the
binary `rXYZ`, `gXYZ`, `bXYZ`, `wtpt`, `chad` and `rTRC/gTRC/bTRC` tags. ICC
matrix colorants are stored adapted to the D50 PCS white, so the decoder
undoes that adaptation to recover the device's own primaries and white. A
`chad` tag records the adaptation; version 4 display profiles always carry
one, because their media white point is D50 as well. Without `chad`, the
media white point is the device's white, and Bradford adaptation from D50 to
it stands in. The three TRCs become a 4096-entry per-channel lookup table,
preserving arbitrary parametric and sampled ICC curves instead of reducing
them to a named gamma. Custom camera and display profiles therefore keep
their measured values.

Primaries read from any file must describe a real RGB space: finite
chromaticities, three primaries that span a triangle, and a white inside it.
Primaries that fail this, such as a damaged `cHRM` chunk, are dropped and
the image is displayed with sRGB primaries.

Without an ICC profile, the decoder follows each format's own rules. PNG
chunks apply in its specification's order: `cICP`, then `iCCP`, then `sRGB`,
then `gAMA` with `cHRM`. A `gAMA` chunk alone gives a power curve with unknown
primaries. An untagged JPEG, PNG or WebP is sRGB by its format's default and
is labeled as assumed. When nothing describes an image, it is labeled
untagged and displayed as sRGB, the convention every browser follows.

This is the matrix/TRC portion of ICC color management. `moxcms` also parses
profile connection-space LUT tags such as `A2B0` and `B2A0`, but the current
viewer does not execute those full device-link or gamut-mapping pipelines. A
profile that requires those tags is therefore not claimed to be fully managed;
the viewer applies only the matrix and curves it can represent and keeps the
unsupported remainder explicit.

## Primaries and white points

The fixed standard profiles use these CIE 1931 2-degree chromaticities. Each
primary is represented by its $(x,y)$ coordinate and the standard definitions
use a D65 reference white:

| Profile | Red $(x,y)$ | Green $(x,y)$ | Blue $(x,y)$ | White |
| --- | --- | --- | --- | --- |
| sRGB / Rec.709 | (0.640, 0.330) | (0.300, 0.600) | (0.150, 0.060) | D65 (0.3127, 0.3290) |
| Display P3 | (0.680, 0.320) | (0.265, 0.690) | (0.150, 0.060) | D65 (0.3127, 0.3290) |
| Adobe RGB (1998) | (0.640, 0.330) | (0.210, 0.710) | (0.150, 0.060) | D65 (0.3127, 0.3290) |
| Rec.2020 | (0.708, 0.292) | (0.170, 0.797) | (0.131, 0.046) | D65 (0.3127, 0.3290) |

ICC-loaded images carry their complete parsed primaries, including the white
point, and the viewer uses them by default. The viewer also offers the fixed
profiles above as explicit overrides. An override replaces the primaries, and
the transfer of SDR content. PQ, HLG and linear scRGB content keeps its own
transfer, because no preset offers one and an SDR curve would show HDR
content as SDR.

## Transfer functions

The decoder and shader use the same transfer selection for encoded RGB values
when a named preset is explicitly selected:

| Preset | Transfer function used by the implementation |
| --- | --- |
| sRGB / Rec.709 | sRGB inverse transfer function |
| Display P3 | sRGB inverse transfer function |
| Adobe RGB (1998) | Power function with gamma $563/256$ |
| Rec.2020 | ITU-R BT.2020 inverse OETF constants |

For sRGB and Display P3, the inverse transfer function is:

$$
L = \begin{cases}
C/12.92, & C \le 0.04045 \\
((C+0.055)/1.055)^{2.4}, & C > 0.04045
\end{cases}
$$

Each transfer also says how its linear values relate to brightness. PQ and
linear scRGB are absolute: their values are nits. Every other transfer is
relative to SDR white, which the viewer chooses. See "Brightness" below.

## AVIF bit depth and CICP

AVIF items are decoded with `rav1d`, the Rust port of dav1d, through a small
container reader adapted from hdrshot. The decoder converts YUV to RGB with
the matrix coefficients and range the file declares, at the image's own
depth: 8-bit images stay 8-bit, and 10 and 12-bit images are scaled to the
full 16-bit range, so the maximum code (1023 or 4095) becomes 65535. Reading
divides by 255 or 65535 and recovers the native code's value exactly.

The color description comes from the item's `colr` boxes. The code points
come from the `nclx` box, or without one from the AV1 sequence header. An ICC
profile with usable primaries wins over them, except when they say PQ or HLG:
an ICC profile can't express those curves. H.273 maps the codes:

| Code | Primaries | Transfer |
| --- | --- | --- |
| 1 | sRGB / Rec.709 | BT.709 camera curve |
| 9 | Rec.2020 | |
| 12 | Display P3 | |
| 4, 5 | | Gamma 2.2, 2.8 |
| 6, 14, 15 | BT.601 (6) | BT.709 camera curve |
| 8 | | Linear |
| 13 | | sRGB |
| 16 | | PQ |
| 18 | | HLG |

Unspecified or unsupported codes leave that part unknown. Matrix
coefficients 1 (BT.709), 2 and 5 to 6 (BT.601; unspecified is taken as BT.601,
as libavif does), 4, 7, 9 and 10 (BT.2020; constant luminance is decoded as
non-constant) and 12 (derived from the primaries) are supported, as is 0
(identity, RGB stored directly). Others, such as YCgCo and ICtCp, fail with
an "unsupported" error rather than decoding to wrong colors. The code points,
chroma subsampling, content light level (`clli`) and mastering display
(`mdcv`) are kept as metadata for the inspector.

## From chromaticity to XYZ

Chromaticity gives only ratios. To construct a normalized XYZ vector for one
primary, set its luminance component to $Y=1$:

$$
X = \frac{x}{y}, \qquad Y = 1, \qquad Z = \frac{1-x-y}{y}
$$

For a profile with red, green, and blue primaries, put those three vectors in
columns:

$$
P =
\begin{bmatrix}
X_R & X_G & X_B \\
Y_R & Y_G & Y_B \\
Z_R & Z_G & Z_B
\end{bmatrix}
$$

The same conversion applied to the reference white gives the target white
vector:

$$
W =
\begin{bmatrix}
 x_W/y_W \\
 1 \\
 (1-x_W-y_W)/y_W
\end{bmatrix}
$$

The columns in $P$ are not yet scaled to produce the desired white. Solve for
three primary scale factors:

$$
S = P^{-1}W
$$

Then the profile's linear RGB-to-XYZ matrix is:

$$
M_{RGB\rightarrow XYZ} = P\,diag(S_R,S_G,S_B)
$$

For an RGB column vector $c$, the XYZ value is:

$$
xyz = M_{RGB\rightarrow XYZ}c
$$

The implementation follows this sequence in `Primaries::to_scrgb_matrix`:
build the unscaled primary matrix, invert it, multiply by the white vector,
and scale each primary column.

## Inverse matrix

The inverse conversion is the ordinary matrix inverse:

$$
M_{XYZ\rightarrow RGB} = M_{RGB\rightarrow XYZ}^{-1}
$$

For a matrix

$$
A =
\begin{bmatrix}
a & b & c \\
d & e & f \\
g & h & i
\end{bmatrix}
$$

its determinant is:

$$
det(A) = a(ei-fh)-b(di-fg)+c(dh-eg)
$$

If the determinant is zero, the primary set cannot define an invertible RGB
space. The implementation returns `None` for a singular `Matrix3`.
`Primaries::is_usable` also requires each white scale $S$ to be positive,
which holds only when the white lies inside the primaries' triangle; file
primaries that fail are dropped before any matrix is built.

## Conversion into linear scRGB

Linear scRGB uses the sRGB primaries and D65 white point, but stores values in
floating-point form so values outside the SDR range $[0,1]$ can be carried into
an HDR-capable surface.

For a selected source profile:

$$
M_{final} = M_{XYZ\rightarrow scRGB}\,A_{W\rightarrow D65}\,M_{source\rightarrow XYZ}
$$

$A_{W\rightarrow D65}$ is the Bradford chromatic adaptation from the source
white $W$ to D65, the identity when $W$ is D65. Without it, a source white
such as D50 would not land on scRGB's white: D50 white would show as about
$(1.18, 0.98, 0.72)$, a yellow cast. With it, RGB $(1,1,1)$ always becomes
scRGB $(1,1,1)$.

Since scRGB uses the sRGB chromaticities in this implementation:

$$
M_{XYZ\rightarrow scRGB} =
M_{XYZ\rightarrow sRGB}
$$

The source sample is transformed with:

$$
scRGB = M_{final}\,sourceRGB
$$

The matrix does not clip. If the result contains a
negative channel or a channel above 1.0, that value remains in the linear
floating-point result. The eventual surface and display path determine how it
is presented.

## Approximate numeric matrices

The following values are calculated from the coordinates above. They are
rounded for documentation; the implementation calculates them as `f64` and
converts to `f32` only when uploading to the GPU.

### sRGB / Rec.709 to XYZ

```text
[ 0.412390799   0.357584339   0.180480788 ]
[ 0.212639006   0.715168679   0.072192315 ]
[ 0.019330819   0.119194780   0.950532152 ]
```

### Display P3 to XYZ

```text
[ 0.486570949   0.265667693   0.198217285 ]
[ 0.228974564   0.691738522   0.079286914 ]
[ 0.000000000   0.045113382   1.043944369 ]
```

### Rec.2020 to XYZ

```text
[ 0.636958048   0.144616904   0.168880975 ]
[ 0.262700212   0.677998072   0.059301716 ]
[ 0.000000000   0.028072693   1.060985058 ]
```

### XYZ to linear scRGB

```text
[ 3.240969942  -1.537383178  -0.498610760 ]
[-0.969243636   1.875967502   0.041555057 ]
[ 0.055630080  -0.203976959   1.056971514 ]
```

### Final source-to-scRGB matrices

For sRGB, the source and destination primaries are the same, so the result is
identity apart from floating-point roundoff:

```text
sRGB -> scRGB
[ 1.000000000   0.000000000   0.000000000 ]
[ 0.000000000   1.000000000   0.000000000 ]
[ 0.000000000   0.000000000   1.000000000 ]
```

Display P3 and Rec.2020 are wider gamuts, so their transforms can produce
values outside the sRGB/scRGB channel range:

```text
Display P3 -> scRGB
[ 1.224940176  -0.224940176   0.000000000 ]
[-0.042056955   1.042056955   0.000000000 ]
[-0.019637555  -0.078636046   1.098273600 ]
```

Adobe RGB shares sRGB red and blue primaries but has a different green
primary, so its transform is also computed from the XYZ construction:

```text
Adobe RGB (1998) -> scRGB
[ 1.398355744  -0.398355744   0.000000000 ]
[ 0.000000000   1.000000000   0.000000000 ]
[ 0.000000000   0.000000000   1.000000000 ]
```

```text
Rec.2020 -> scRGB
[ 1.660491002  -0.587641139  -0.072849863 ]
[-0.124550475   1.132899897  -0.008349423 ]
[-0.018150763  -0.100578898   1.118729661 ]
```

## CPU reference and shader

The CPU functions in `theia-core` are the reference for all of this math. The
shader mirrors them step by step: decode the transfer, apply the gamut
matrix, then scale for brightness. A test renders sample pixels for every
transfer on the GPU and compares them with the CPU result. When primaries are
unknown, both use sRGB primaries, so the matrix is identity.

The shader alone has one step more: it can show a share of the finished
light, which dims previews in the strip under the top bar. It changes no
color, and nothing is read from a dimmed preview, so the CPU has no use for
it.

## HDR EOTFs and scRGB units

The shader and CPU path use the same PQ and HLG equations. Let $E$ be the
normalized encoded channel. PQ uses the SMPTE ST 2084 constants:

$$
L_{10000} = \left(\frac{\max(E^{1/m_2}-c_1,0)}
{c_2-c_3E^{1/m_2}}\right)^{1/m_1}
$$

where

$$
m_1=\frac{2610}{16384},\quad m_2=\frac{2523}{32},\quad
c_1=\frac{3424}{4096},\quad c_2=\frac{2413}{128},\quad
c_3=\frac{2392}{128}.
$$

$L_{10000}$ is normalized luminance from zero to 10,000 nits. Linear scRGB
uses 1.0 for the SDR reference white of 80 nits, so the conversion is:

$$
scRGB = 125L_{10000} = \frac{nits}{80}, \qquad
nits = 10000L_{10000}
$$

Consequently, PQ code value `1.0` becomes `125.0` scRGB and 10,000 nits.

HLG is relative. Its inverse OETF gives scene light from 0 to 1:

$$
L_{HLG} = \begin{cases}
E^2/3, & E \le 1/2 \\
\left(\exp((E-c)/a)+b\right)/12, & E > 1/2
\end{cases}
$$

with $a=0.17883277$, $b=0.28466892$, and $c=0.55991073$. BT.2100 then applies
a system gamma of 1.2 to the luminance $Y_s$ of that scene light, which needs
the source primaries' luminance weights:

$$
L_{display} = Y_s^{0.2}\,L_{HLG}
$$

Theia divides the result by the display light of HLG reference white (a 75%
signal), so reference white becomes 1.0 and lands on SDR white like any other
relative content. With SDR white at 203 nits this matches BT.2100 on its
nominal 1000-nit display: peak signal reaches about 1000 nits.

## Brightness

Absolute and relative content are scaled differently on the way to the
screen:

* **Absolute** (PQ, linear scRGB): $nits = 80 \times scRGB$, and the image
  displays at its encoded luminance.
* **Relative** (everything else): 1.0 lands on the viewer's SDR white, so
  $nits = linear \times W_{SDR}$.

An exposure offset of $s$ stops multiplies both by $2^s$, and the viewer shows
when one is set. On an scRGB surface the output unit is 80 nits; on an SDR
surface it is SDR white, so SDR white maps to the display's white. Light
above it gets the SDR look or clips, as below. The pixel inspector reports
source luminance without the exposure offset.

## Gain maps

An Ultra HDR or ISO 21496-1 JPEG holds a base image, normally the SDR one,
and a gain map: 8-bit values $v$ that say, per pixel, how many stops
brighter the other rendition is. The file's metadata gives, per channel,
the least and most gain in stops, $G_{min}$ and $G_{max}$, the map's gamma
$\gamma$, and two small offsets, $k_{base}$ and $k_{alt}$, so black needs no
endless gain:

$$
G = G_{min} + (G_{max} - G_{min})\,v^{1/\gamma}
$$

$$
HDR = (base + k_{base})\,2^{G \cdot w} - k_{alt}
$$

$base$ is the base image's linear light, after its own transfer (or its
ICC profile's curves), in its own primaries, with 1.0 at SDR white. The
gain applies there, before the matrix to scRGB. A result below 0 is
clipped to 0. hdrshot's least gain is often a little below 0 stops, and
where the map's lossy JPEG puts a black pixel at that least gain, the
offsets leave a sliver of negative light, which the statistics would
count as outside sRGB.

The weight $w$ says how much of the map applies. The file names two
headrooms in stops above SDR white: the base's, $H_{base}$ (0 for an SDR
base), and the one the other rendition needs to show in full, $H_{alt}$.
For a display with headroom $H = \log_2(peak / W_{SDR})$:

$$
w = \mathrm{clamp}\left(\frac{H - H_{base}}{H_{alt} - H_{base}},\ 0,\ 1\right)
$$

$w = 0$ gives back the base as stored. hdrshot sets $H_{alt}$ to the
content's most gain, 5.6 stops on the test chart. A 1000-nit display at
$W_{SDR} = 203$ has 2.3 stops, so $w = 0.41$, and the chart's 1000-nit word
shows at about 391 nits. Viewing's Full gain map sets $w = 1$, also in SDR, where the
HDR picture then gets the SDR look; otherwise SDR preview and an SDR
output set $w = 0$, which shows the SDR image. The inspector,
the statistics and the thumbnails always use the full HDR picture: $w = 1$
over an SDR base, $w = 0$ over an HDR one.

A map is often smaller than the image. Both the CPU and the GPU read it
between its pixels, at each image pixel's center, so they agree.
`GainMapParams::apply` in `theia-core` is the reference; the shader's
`apply_gain` mirrors it.

## The SDR look

In SDR preview and on an SDR display, HDR light above SDR white either
clips or gets Theia's SDR look (FR-3.8), as Viewing's Highlights in SDR
says. The look is the one chosen in
[research/HDR_FINDINGS.md](research/HDR_FINDINGS.md) (The Chosen Look),
and the SDR JPEG plugin writes the same. SDR images, and gain-map images
showing their SDR base, clip; their light rarely passes SDR white.

Light $x$ is in Rec. 2020 primaries with 1.0 at SDR white, after exposure,
and below 0 counts as 0. With $h$ mpv's Hable curve,

$$
h(v) = \frac{v(0.15v + 0.05) + 0.004}{v(0.15v + 0.5) + 0.06} - \frac{0.02}{0.3}
$$

each pixel's mean $n = (R + G + B) / 3$ drives the curve, so every channel
scales alike and hues hold:

$$
s = x \cdot \frac{h(n)}{h(P)\,n}
$$

Then bright colors fade toward the curve applied per channel, Zonerama's
step, which turns a saturated highlight toward white:

$$
f = \mathrm{clamp}(0.285\,(\max(s) - 0.289),\ 0,\ 1)^{0.903}, \qquad
out = \mathrm{clamp}\left((1 - f)\,s + f\,\frac{h(x)}{h(P)},\ 0,\ 1\right)
$$

$out$ goes back to sRGB primaries and is clipped to 0 to 1, then scaled to
SDR white on the surface.

$P$, the image's white, is where its brightest 0.1% starts: the 99.9th
percentile of $n$ over the image, in nits, from the statistics. It is
capped at 800 nits, so a few very bright lights don't darken everything,
and it is never below SDR white. With exposure $e$ stops and SDR white
$W$:

$$
P = \max\left(1,\ \min(top,\ 800) \cdot 2^{e} / W\right)
$$

The statistics take a moment after the image decodes; until then
highlights clip. `SdrLook` in `theia-core` is the reference; the shader's
`sdr_look` mirrors it, and a test checks the chart's PQ PNG against the
plugin's JPEG of it, `test_assets/hdr-chart-pq-sdr-look.jpg`, within
JPEG's error.

## How different two colors look

Difference in the compare view (FR-6.4) measures $\Delta E_{ITP}$ (ITU-R
BT.2124), which was made for HDR: 1 is about the least difference an eye
can see. It compares the light in the two files, so exposure, SDR preview
and the display don't count. A gain-map image is its HDR picture in full,
and light that is relative to SDR white is read at the one set in Viewing.

1. The light goes to Rec. 2020 primaries, in nits, from 0 to 10,000.
2. Each pixel is averaged with its neighbors, 3 by 3. A conversion changes
   the noise of single pixels, which nobody sees.
3. Every channel gets 0.5 nits more, for the stray light on any screen in
   a room. Without it, near-blacks that look the same count as very
   different.
4. Then BT.2100's $IC_TC_P$ for PQ, with $L'$, $M'$ and $S'$ the PQ codes:

$$
\begin{aligned}
L &= (1688R + 2146G + 262B) / 4096 & I &= 0.5L' + 0.5M' \\
M &= (683R + 2951G + 462B) / 4096 & C_T &= (6610L' - 13613M' + 7003S') / 4096 \\
S &= (99R + 309G + 3688B) / 4096 & C_P &= (17933L' - 17390M' - 543S') / 4096
\end{aligned}
$$

$$
\Delta E_{ITP} = 720 \sqrt{\Delta I^2 + (0.5\,\Delta C_T)^2 + \Delta C_P^2}
$$

A map shows steps of it, which start at 2, 4, 8 and 16. Zoomed out, a
screen pixel covers several map pixels, each with an area $a$ and a
difference $d$, and shows the step of their fourth-power mean:

$$
\left(\frac{\sum a\,d^4}{\sum a}\right)^{1/4}
$$

`Itp`, `DifferenceStep` and `map_light` in `theia-core` are the reference.
`Pair::measure` in `theia-codecs` goes over whole images, with a table for
PQ, and the map's shader mirrors `map_light`. The strip's previews draw a
smaller copy of the map, whose pixels are such means too (`map_together`).
