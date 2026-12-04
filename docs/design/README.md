# Design

How the viewer looks and how it is laid out. Approved on 2026-12-03, before
phase 1 step 3. The mockups (Library, Image view, Image view with details,
Compare, Compare with details, Start) are the "Theia UI mockups" design
canvas; its sources are in [mockups/](mockups/) and need the canvas's
runtime to render.

The look is wallpaper_py's: the NVIDIA app's header bands and flat filled
controls on a near-black page, with images on a slightly lighter panel, as
in Google Photos. Dark only.

## Decisions

1. **Details sidebar:** on the right, hidden by default in both the image
   and compare views. `I` or its button toggles it. Each view keeps its own
   choice between images and sessions, so details opened for a comparison
   don't stay open in the image view. It is dense and tabbed (Inspect,
   Image, Viewing), for technical checks.
2. **Mouse wheel:** zooms at the cursor.
3. **Compare:** a split with a divider first, and Space flips between A and
   B. Side by side is not planned.
4. **Folders:** open as a thumbnail grid. A filmstrip under the image may
   come later.
5. **Look:** wallpaper_py's, described below.
6. **Inspector:** the pixel under the cursor, a histogram, statistics and
   pinned pixels in phase 1. A chromaticity diagram comes later.

## The Look

- **Tones**, the Windows 11 dark palette as wallpaper_py derives it:

  | Tone | Value | Used for |
  | --- | --- | --- |
  | page | `#0b0b0b` | pages, sidebars, top bars |
  | header | `#1c1c1c` | a page's header band |
  | panel | `#151515` | behind images and thumbnails |
  | field | `#1c1c1c` | filled controls, without borders |
  | line | `#212121` | sidebar edges, section dividers |
  | outline | `#2b2b2b` | segmented choices, bar separators |
  | text | `#ffffff` | |
  | muted | `#c4c4c4` | labels, descriptions, numbers' units |
  | accent | system accent made readable; `#40acff` from Windows' default blue | "what you point at" and what is on |
  | accent fill | accent at 14% | a pressed toggle or selected item |
  | ok | `#6ccb5f` | the output status dot |

- **Accent:** the system's accent where it can be read (Windows), lightened
  until readable on the page. A toggle that is on shows an accent icon on the
  accent fill. Solid accent with black text only for a page's main action
  (Open folder).
- **Text:** Segoe UI on Windows, loaded from the system's font folder at
  start (its license forbids bundling it). Elsewhere, Inter, bundled under
  the SIL Open Font License. 14 px body, 13 px muted details, 15 px
  semibold section headings, 24 px semibold page titles.
- **Numbers** in the details sidebar, in tables and readouts, use Cascadia
  Mono at 13 px, bundled under the SIL Open Font License. They are
  right-aligned in columns so they don't jump. Labels stay in the body font.
- **Sizes:** spacing in 8 px steps; corner radius 6 px for panels and 4 px
  for controls; 64 px header bands, 56 px top bars, 34 to 40 px controls,
  20 px icons; navigation sidebar 264 px; details sidebar 420 px, resizable
  by dragging its edge, with a 48 px tab bar.
- **Tabs:** text labels; the selected one is white and semibold, with a
  3 px accent underline, as in wallpaper_py.
- **Charts** sit on the panel tone with a 4 px radius: grid lines `#232323`,
  axis labels 11 px muted. Luminance is a white line over a light fill; R,
  G and B are light tints of red, green and blue (`#ff7b7b`, `#6fdc7e`,
  `#6eb0ff`), also used for the R, G and B column headings. SDR white is a
  dashed white line, and the display's peak an accent line. In compare,
  A is white and B accent, as their badges are, and the peak turns grey.
- **Icons:** a small set of Lucide SVGs (ISC license, kept with them),
  tinted when drawn. They go through egui_extras' SVG loader, so `resvg`
  has to pass `cargo deny`.
- **Controls painted in code**, as egui widgets:
  - segmented choice: outlined; the selected one has an accent border,
    the accent fill and bold accent text;
  - switch: the NVIDIA app's, a knob larger than its track;
  - slider: a 2 px track and an 18 px accent knob. Exposure has a mark at
    0 and fills from it;
  - drop-down: filled, no border, with a small triangle;
  - icon button: 40 px, flat;
  - text button: accent text, for secondary actions (Reset, Copy path).
- **Badges** on images: white text on a dark disc (black at 62%), such as
  HDR, the format, and A and B in compare.
- **Keyboard focus:** a 2 px accent ring, only when focus moved by key.
- **HDR output:** the UI is drawn at the SDR white level, so it looks the
  same as in SDR output and never outshines the image.

## Layout

Two pages, Library and Settings, sit next to a navigation sidebar. The
image and compare views cover the whole window.

### Navigation Sidebar

- "theia", then Library and Settings. Settings arrives with external tools
  in step 8.
- Folders: recently opened folders, the current one in bold, and Open
  folder.
- At the bottom, the output (FR-3.2): a green dot and "HDR output", or a
  grey dot and "SDR output", with the SDR white level under it.

### Library (step 7)

- Header band: the folder's name, its path muted. On the right, the count
  ("312 images · 41 HDR") and the sort order (name or capture time).
- Toolbar: filter by name; All, HDR or SDR; thumbnail size.
- Grid on the panel tone: 16:9 tiles with an HDR badge at the top right and
  the format at the bottom left. The file name sits under each tile, since
  comparison sets (`01a`, `01b`, `01c`) differ only by name. The image last
  viewed has the focus ring.
- With nothing open, the start page: Open folder, Open image, and a note
  that files and folders can be dropped anywhere.
- Until step 7 the start page is the whole library. Opening a file goes to
  the image view, and Esc returns to the start page.

### Image View (step 3)

- **Top bar** on the page tone:
  - on the left, Back, the file name, and muted "format · size · 9 of 312";
  - on the right, the output (● HDR or SDR) and an accent chip with the
    exposure when it isn't 0 EV, which resets it on click (FR-3.4);
  - an "SDR preview" chip while the preview is on;
  - Previous and Next; Fit and 1:1 with the zoom in percent;
  - the SDR preview, Compare and Details toggles;
  - in a narrow window, the file name is cut short with "…", then the
    summary goes, and below 900 points wide the chips go. The window is at
    least 720 by 480 points.
- **Image** on the panel tone. Full screen (F11) hides the top bar.
- **Details sidebar**, hidden by default, in three tabs. The last tab used
  is kept.
  - **Inspect:**
    - **Pixel:** the position, a swatch and Pin. A table of R, G, B and
      nits: the encoded values as integer codes at the file's depth, such
      as 0 to 255 or 0 to 1023 (floating-point files show the stored
      value; codes added on 2026-12-04); the linear values in the file's
      primaries, with the luminance in nits (from the file for PQ and
      scRGB, at the SDR white level for relative content); and the scRGB
      values and nits on screen after exposure and SDR preview. A note
      under it gives the linear scale (1.0 = 80 nits, or 1.0 = SDR white).
    - **Histogram:** luminance and R, G and B over a log axis from 0.01 to
      10,000 nits, with a Linear or Log vertical scale. Marked: SDR white,
      the display's peak, and the range above the peak shaded. SDR and
      HDR brackets name the ranges. Relative content moves with SDR white.
      In SDR output the display's peak is SDR white. The pixel under the
      cursor shows live as a stem for each of R, G, B and luminance, in its
      color, from the bottom up to its curve, with a small mark under the
      plot that shows where a value is even when its stem is short (added
      on 2026-12-04). Pins do not show on the histogram.
    - **Statistics** over the whole image: minimum, average and maximum of
      R, G, B and nits. Then the share of pixels above SDR white, above the
      display's peak and outside sRGB, and for floating-point images the
      count of NaN and infinite samples. Luminance within 1% of a level
      counts as at it, so content mastered at exactly SDR white is not
      above it.
    - **Pinned pixels:** P pins the pixel under the cursor, up to 9, while
      the sidebar is open, so no pin is added unseen (since 2026-12-04).
      Numbered markers show them on the image while the sidebar is open.
      Under a Linear header, each row has the marker, a swatch, linear R,
      G and B, the nits and an unpin button, and hovering it shows the
      position (changed on 2026-12-04: values of up to 7 characters, such
      as `125.000` and `10000.0`, leave no room for the position).
      Clear removes all. Pins stay while stepping
      through images of the same size, so a comparison set (`01a`, `01b`,
      `01c`) shows the same pixels; other sizes hide them, and pinning on
      one starts a new set.
  - **Image:**
    - **Color:** a Tagged or Assumed badge, then primaries, transfer,
      where they came from, light level and mastering display.
    - **File:** format, size and bit depth, the full path, and Copy path.
    - **Chromaticity** (later): a CIE 1931 xy diagram with the image's
      gamut, the display's gamut, sRGB, D65 and the pixel under the
      cursor.
  - **Viewing:** SDR white (starts at Windows' SDR content brightness);
    the display's peak (starts at what Windows reports, from its HDR
    calibration, with Reset back to it; "unknown" until set when Windows
    reports none; added on 2026-12-04); exposure
    with Reset; the SDR preview switch; and Show as (the color override).

### Compare View (step 6)

- **Top bar:**
  - Back and "Compare";
  - A, the image it was opened from;
  - Swap;
  - B, a drop-down: the same name with another extension, the next file in
    the folder, or a chosen file;
  - Split, A or B; Fit and 1:1; Details.
- **Split:** drag the divider to move it; dragging elsewhere pans. Badges
  name A and B in the top corners.
- **Flip:** Space shows A or B whole and alternates between them, and
  Shift+Space returns to the split. A badge at the top says which is shown.
- Zoom and pan are shared by both sides.
- **Details,** hidden by default, so the split gets the whole width. When
  open, they use the image view's tabs, with columns A, B and B − A:
  - **Inspect:** the pixel under the cursor in linear scRGB, B − A in
    percent; both luminance histograms; statistics, with shares differing
    in percentage points; the pins in both images.
  - **Images:** both file names, then color and file facts side by side.
  - **Viewing:** the image view's controls, applied to both sides.

## Keyboard and Mouse

| Input | Image view | Compare | Library |
| --- | --- | --- | --- |
| Wheel | zoom at the cursor | zoom both sides | scroll |
| Ctrl+wheel | | | thumbnail size |
| Drag | pan | pan; the divider moves it | |
| Double-click | Fit, or 1:1 | Fit, or 1:1 | open |
| ← / → | previous, next image | previous, next B | move the selection |
| Home / End | first, last image | | first, last |
| F / 1 / + / − | Fit, 1:1, zoom in, out | same | |
| I | details | details | |
| P | pin the pixel, with details open | same | |
| S | SDR preview | SDR preview | |
| E | exposure back to 0 | same | |
| C | compare | | |
| Space | | flip A and B | |
| Shift+Space | | back to split | |
| Enter | | | open |
| Esc, mouse back | back to the library | back to the image | |
| F11 | full screen | full screen | |
| Ctrl+O / Ctrl+Shift+O | open an image, a folder | same | same |
| Drop files | open | open as B | open |

Esc leaves full screen before it goes back.

## Step 3 Builds

The look (tones, fonts, icons, painted controls), the image view with every
image view input above, and the start page with the navigation sidebar. The
details sidebar gets its three tabs, with the Pixel table, Color, File and
Viewing. The histogram, statistics and pins come in step 5, compare in step
6 and the library grid in step 7, all following this design.
