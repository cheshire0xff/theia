# HDR and SDR: A Practical Primer

This is tutorial material about brightness: how SDR and HDR images describe
it, how screens show it, and what really changes when you convert between
them. [COLOR_ENGINE.md](COLOR_ENGINE.md) covers the other half of color
science: primaries, white points and gamut matrices. The measurements quoted
here come from [research/HDR_FINDINGS.md](research/HDR_FINDINGS.md).

## 1. Nits and Linear Light

A **nit** (candela per square meter) measures how bright a screen area is.
Rough reference points:

| Thing | Nits |
| --- | --- |
| Dark room black on an OLED | close to 0 |
| Typical office SDR white | 100 to 250 |
| Bright laptop or phone at maximum | 500 to 1000 |
| HDR highlight on a good monitor | 1000 and above |
| PQ format maximum | 10000 |

**Linear light** means numbers proportional to the actual amount of light:
doubling the value doubles the photons. All brightness math in this document
(scaling, dividing, mixing) happens in linear light. File formats rarely store
linear values directly; they store them through a **transfer curve** that
spends more code values on dark tones, where eyes are more sensitive.

Eyes judge brightness roughly on a log scale. Each doubling is one **stop**.
881 versus 480 nits is less than one stop apart, which is why it can look like
a small difference even though one number is nearly twice the other.

## 2. SDR Is Relative

An SDR file (sRGB JPEG, PNG and so on) stores values from 0 to 1 through the
sRGB curve. **It never says how many nits 1.0 is.** Code 255 just means "as
white as this screen's white". The screen decides:

* An SDR monitor shows white at whatever its brightness setting gives.
* Windows in HDR mode shows SDR white at the "SDR content brightness" slider,
  80 to about 480 nits. (Stored per monitor as `SDRWhiteLevel`; 1000 = 80 nits.)
* KDE Plasma in HDR mode shows it at the display's "SDR brightness". Through
  Wayland's color management, the compositor tells apps this as the
  display's reference white. On 2026-12-05 KWin reported 81 nits for a
  display set to 100: apps should use what the compositor reports.

Turning the brightness up multiplies **every** pixel by the same factor:
mid-tones, shadows and highlights together. The ratio between a highlight and
a mid-tone never changes, so after your eyes adapt the image looks the same,
only brighter.

## 3. HDR (PQ) Is Absolute

A PQ file (HDR AVIF, HDR PNG with `cICP`) maps each code value to an exact
number of nits, from 0 to 10000. A pixel that says 881 nits should be shown at
881 nits, whatever the system's SDR slider is. The PQ curve spaces its code
steps to match human contrast sensitivity, so 10 to 12 bits are enough to
avoid visible banding across that whole range.

Windows' own HDR format, **scRGB**, is linear instead of curved: 1.0 means
80 nits, and values above 1.0 are brighter. The NVIDIA app saves captures in
scRGB as floating-point JPEG XR, so `nits = value x 80`.

The consequence: in an HDR image, mid-tones can stay at 50 to 100 nits while a
lamp sits at 2000. The image itself says which pixels are highlights.

## 4. Converting HDR to SDR

Converting needs one decision, **SDR white W**: how many nits of the HDR image
become SDR white. hdrshot calls it `--sdr-white`. Then, per pixel:

1. **Divide by W** (linear light). Every pixel is scaled by the same factor,
   exactly like camera exposure. Larger W means a darker file overall.
2. **Roll off the top.** Values near and above 1.0 are compressed smoothly
   toward white instead of clipping. This is the tone curve, and it only
   changes the shape of the brightest part.
3. **Encode** with the standard sRGB curve and round to 8 bits.

Worked example, a 95-nit road pixel:

| | W = 203 | W = 500 |
| --- | --- | --- |
| 95 / W | 0.47 | 0.19 |
| sRGB code | 182 | 121 |

The gamma curve is never changed. Changing gamma would alter the balance
between shadows and mid-tones and change the look of the image; dividing by W
keeps every ratio below the rolloff intact.

**Choosing W.** 203 nits is the broadcast reference for SDR white and looks
right on typical screens. 80 nits (Windows' scRGB 1.0) is too low for game
captures and washes out highlights. Larger values make darker files that
assume a brighter screen.

**In Theia.** SDR preview, and an SDR display, show an HDR image as this
conversion would, with the viewer's SDR white as W. Viewing's Highlights
in SDR chooses step 2: Tone curve, the default, rolls the top off with
Theia's own curve, the one its SDR JPEG plugin writes, so the preview is
the plugin's file; Clip leaves step 2 out, so everything above W shows as
white and you see which highlights SDR loses. The curve and its white
are in [COLOR_ENGINE.md](COLOR_ENGINE.md) (The SDR look).

## 5. Showing SDR at a Chosen Brightness

Displaying an SDR file on an HDR surface is the reverse:

1. Decode the sRGB curve to linear 0 to 1.
2. Multiply by the chosen SDR white X. On a scRGB surface the value written is
   `linear x X / 80`.

Windows does this for every SDR app, with X from the slider. Theia's viewer
does it with its own SDR white setting.

On Linux the compositor anchors SDR white instead of taking nits as they
are. A PQ surface's 203 nits, the reference white, shows at the display's
SDR white, whatever that is. So Theia's PQ output sends the display's SDR
white D at 203 nits, and every other level in the same ratio: X nits of
the image are sent as `X x 203 / D`.

## 6. The Round Trip, or "SDR That Looks Like HDR"

Make the file with W, show it with X:

```text
95 nits -> / W=500 -> 0.19 -> code 121 -> decode 0.19 -> x X=480 -> 91 nits
```

When X is close to W, the two factors cancel and every pixel below the rolloff
returns at nearly its original brightness. This is the trick of a darker
exposure in the file plus a brighter white on the screen. With the Windows
slider maxed (about 480 nits) and a file made with W = 500, an SDR JPEG of a
daylight game capture looked almost identical to the HDR original.

Its limits:

* **One screen only.** The same file looks dark and murky where SDR white is
  100 to 250 nits, which is most screens.
* **Capped at X.** Everything brighter than about 480 nits is squeezed into the
  top of SDR. Fine for flat, clipped glare; visibly worse for small, very
  bright lights.
* **8 bits.** A darker exposure uses fewer code values for the mid-tones, so
  banding shows sooner in skies and shadows. At W = 1000, more than half the
  pixels of a dark Last of Us capture fell into codes 0 to 10.
* **Desktop brightness.** The slider brightens all SDR content, including
  every window and UI, not just the image.

HDR does the same mapping automatically, per image, at any brightness the
display can reach, without touching the rest of the desktop.

## 7. When HDR Looks Much Better, and When It Doesn't

With the same black and the same peak on screen, HDR differs from carefully
exposed SDR in only three ways: its curve is absolute, it has more bits, and it
can carry wider colors (which matters only if the content uses them).

So the visible gain depends on the scene:

* **Little gain:** daylight scenes with mostly mid-tones and highlights that the
  game already clipped flat. The Forza test image: mean 95 nits, the brightest
  8% clipped at 881 nits, no colors outside sRGB.
* **Large gain:** dark scenes with small, very bright details: lamps, neon, sun
  discs, sparks, glints on wet surfaces, a bright sky with cloud detail above a
  dark foreground. Some Last of Us captures have medians of 1.5 to 12 nits with
  lights at 1500 to 10000 nits.

Those are the exceptions. Of 246 Last of Us captures, about half never exceed
500 nits, and in only 9% is even the brightest 0.1% of the image above 1000
nits. For the dim ones, well-exposed SDR loses almost nothing.

Wider color is rarely the difference either. In four measured Last of Us
captures at most 0.03% of pixels lie outside sRGB, and in the Forza capture
none do. Most games render with sRGB primaries and only re-encode into
Rec.2020 for HDR output. What HDR does add is brightness for saturated colors:
a red lamp at 800 nits stays red in HDR, while SDR has to dim it or push it
toward white.

## 8. The Display Matters

Brightness alone does not make HDR. What matters is being bright and dark in
different places at the same time:

* A normal LCD has a fixed contrast of about 1000:1 for the whole screen. Turn
  its backlight to 450 nits and black rises to about 0.45 nits. You gain
  highlights and lose blacks.
* Local dimming (mini-LED zones) and OLED (each pixel makes its own light)
  keep blacks near zero while small areas get very bright.
* Many HDR monitors, especially OLEDs, dim when a large part of the screen is
  bright. A highlight covering 8% of the screen may never reach the monitor's
  peak rating. It works the other way too: when bright highlights go, the
  monitor brightens everything else. In compare, full screen, turning on SDR
  preview made the SDR image beside an HDR one look different, though Theia
  sent it the same values. In a smaller window it didn't change (seen
  2026-12-12). Judge side-by-side tones in a window, or one image at a time.
* Picture modes trade peak for overall brightness. Some "bright" HDR modes
  lift mid-tones and large areas but lower the peak. If the peak ends up near
  the SDR slider's white (about 480 nits at maximum), HDR has no room left
  above SDR and the two look the same. After switching modes, run the Windows
  HDR Calibration app again so Windows and games know the real peak.

Software "HDR effect" modes on SDR monitors either boost contrast and
saturation (a look, not more range) or use the backlight trick from section 6.
Apple's EDR does the backlight trick system-wide on bright non-HDR screens.

## 9. Gain-Map Images (Ultra HDR)

An Ultra HDR JPEG holds a normal SDR image plus a **gain map**: a second image
saying how much brighter each pixel should be in HDR, relative to SDR white.

* Viewers without support, or on SDR screens, show the SDR image.
* Viewers with support multiply by the gain map, scaled to the display's
  headroom (peak divided by SDR white).

Because it is relative, its brightness follows the viewer's SDR white. A file
made with W = 160 matches the original only where SDR white is 160 nits.
Raising the slider brightens everything, shadows included, and leaves less
headroom, so the gain map is applied only partly and the image looks flat.

How much is "partly" is up to the file. It names the headroom at which the
whole map applies, and below it the map is scaled down in stops. hdrshot
names the content's brightest gain, so a capture with 10,000-nit lights
needs about 5.6 stops of headroom at W = 203 to show in full. A 1000-nit
display has 2.3, so it shows 41% of the map, in stops: a 1000-nit sign
shows at about 391 nits, and everything bright is compressed alike. Theia
does the same by default, as other viewers do; its Full gain map switch in
Viewing applies all of the map and clips at the display's peak instead, to
see the capture as it was.
That suits phones and sharing; for exact comparison, PQ is the right format.
Measured on game captures, Ultra HDR keeps the full brightness range, even
10,000-nit lights, with small local errors where AVIF q98 has almost none.

Gain maps can also be lost when a service rewrites a file. Zonerama and Google
Photos returned uploaded Ultra HDR JPEGs unchanged, but when Zonerama converted
one AVIF upload to JPEG, it kept only the SDR image while the metadata still
announced a gain map.

## 10. Choosing a Format

| Goal | Format |
| --- | --- |
| Archive, exact comparison | PQ AVIF, 10-bit, 4:4:4, quality 98 |
| Share, HDR where supported and SDR elsewhere | Ultra HDR with W = 203 |
| Share as plain SDR, any screen | sRGB JPEG with W around 203 to 275 |
| SDR for your own maxed-slider screen | sRGB JPEG with W near your slider value |
