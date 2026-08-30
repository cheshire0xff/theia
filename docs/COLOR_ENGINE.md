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

The reusable engine provides transfer-function decoding for sRGB/Rec.709,
Display P3, Adobe RGB (1998), and Rec.2020 through `linearize_channel` and
`linearize_rgb`. The decoder keeps both encoded and linear normalized RGBA
buffers. The CPU `pixels` buffer is linear; the GPU viewer uploads
`encoded_pixels` and applies the selected EOTF in WGSL so the same source data
is not linearized twice.

When an image contains an ICC profile, the decoder uses `moxcms` to parse the
binary `rXYZ`, `gXYZ`, `bXYZ`, and `wtpt` tags. ICC matrix colorants are stored
in the D50 PCS, so the decoder applies Bradford adaptation to the profile media
white point before deriving dynamic `Primaries`. This preserves custom camera
and display profiles instead of reducing them to a name-based guess. Invalid
or incomplete ICC data falls back to sRGB.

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

The values are defined as `SRGB_PRIMARIES`, `DISPLAY_P3_PRIMARIES`,
`ADOBE_RGB_PRIMARIES`, `REC2020_PRIMARIES`, and the corresponding white-point
constants in
[src/color/mod.rs](../src/color/mod.rs).

ICC-loaded images carry a complete `Primaries` value, including the parsed
white point. The viewer uses those dynamic primaries by default. The inspector
also exposes the fixed `ColorProfile` values as an explicit source-profile
override.

## Transfer functions

The decoder and shader use the same profile selection for encoded RGB values:

| Profile | Transfer function used by the implementation |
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

The profile enum also supplies a compact shader identifier: sRGB/P3 is `0`,
Adobe RGB is `1`, and Rec.2020 is `2`. These values are stored in the
`source_transfer` `vec4` in the GPU uniform.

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

The implementation follows this sequence in `rgb_to_xyz_matrix`: build the
unscaled primary matrix, invert it, multiply by the white vector, and scale
each primary column.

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
space. The implementation returns `None` for a singular `Matrix3`; the
profile constructors use known valid primary sets and treat singularity as an
invalid programming configuration.

## Conversion into linear scRGB

Linear scRGB uses the sRGB primaries and D65 white point, but stores values in
floating-point form so values outside the SDR range $[0,1]$ can be carried into
an HDR-capable surface.

For a selected source profile:

$$
M_{final} = M_{XYZ\rightarrow scRGB}\,M_{source\rightarrow XYZ}
$$

Since scRGB uses the sRGB chromaticities in this implementation:

$$
M_{XYZ\rightarrow scRGB} =
M_{XYZ\rightarrow sRGB}
$$

The source sample is transformed with:

$$
scRGB = M_{final}\,sourceRGB
$$

No clipping is performed by `source_to_scrgb_matrix`. If the result contains a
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

## Rust representation

`Matrix3` stores readable row-major CPU values. `to_wgsl_columns` changes the
byte order for WGSL by emitting the matrix column by column, with one padding
`f32` after each three-value column. `ColorProfile` remains an enum for the
fixed transfer functions and manual overrides. `Primaries` carries parsed ICC
chromaticities and white points, so the matrix path can represent profiles
that do not match one of the standard definitions.

The active matrix is calculated on the CPU and uploaded together with the HDR
multiplier and transfer-function selector. The shader applies the selected
EOTF, then performs the final matrix-vector multiplication. The fallback chain
is: parsed ICC primaries, fixed standard classification when the primaries
match, and sRGB when the ICC payload cannot be parsed.
