# Design

How the viewer looks and how it is laid out. Approved on 2026-12-03, before
phase 1 step 3; the compare view was redesigned and approved on 2026-12-04,
and the library and the top bar later the same day, before step 7. Go to
folder was approved on 2026-12-05, and gain maps (step 9) the same day.
External tools and Settings (step 8) were approved on 2026-12-06, and
Move to Recycle Bin the same day. SDR preview's tone curve (step 10) was
approved on 2026-12-11, and the plugin dialog (step 10b) on 2026-12-12.
Recent and visits were approved on 2026-12-21, and Settings' tabs and
its About tab on 2026-12-22, with About's Graphics API row later that day.
The row's note was approved again later still, when DirectX 12 became
Theia's API on Windows. Writing to a temporary folder was approved the
same day, and so was the calmer top bar of the image and compare views.
Difference in the compare view, and the strip, a second row under that bar,
were approved on 2026-12-23, sets on 2026-12-24, and tools that take only
some images on 2026-12-28. The mockups are the "Theia UI mockups" design
canvas:
- Start;
- the image view, with details, and with images marked for comparing;
- the compare view: grid, with details, split, side by side, the Images tab
  and an image's options;
- the library: a game's folder, All folders, the NVIDIA folder, filtering,
  Names on, the right-click menu, thumbnails being made, no matches, and the
  narrowest window;
- Go to folder: nothing typed, typing, and a pasted path;
- gain maps: an Ultra HDR image's Viewing tab with Full gain map, and its
  Color section;
- external tools: the Tools menu, a tool running, done and failed, and
  Settings;
- Move to Recycle Bin: an image just moved from the image view, and the
  library's menu and marking bar;
- SDR preview with a tone curve: Tone curve and Clip in the Viewing tab,
  the Inspect tab's On screen row, and an Ultra HDR image;
- plugins: the Tools menu with Theia's own plugins first, the SDR JPEG
  and Ultra HDR dialogs, Ultra HDR without hdrshot, a tool that asks for
  settings, and Settings with that tool. Since step 10c the Ultra HDR
  dialog has no hdrshot field and asks for the peak cap too, so its two
  boards show it as it was in step 10b.
- recent and visits: All folders with Recent above the library's
  folders, a recent folder's menu, and a visit with Add to library.
- Settings' tabs: the Tools tab, About on Windows, About on KDE from
  a debug build, and About on Windows with WGPU_BACKEND set to vulkan
  (to dx12 until DirectX 12 became the default).
  The About boards were drawn on a canvas of their own,
  "Theia: About in Settings", as the first canvas couldn't be reached
  that day; their sources are here with the others. The step 8 Settings
  boards show Settings as it was before its tabs.
- writing to a temporary folder: the SDR JPEG dialog writing next to the
  image and to the temporary folder, the Tools menu with SDR JPEG set to
  it, its done notice with Keep, a tool that names its own files, and
  About's Temporary folder row on Windows and on KDE. They were drawn on
  a canvas of their own, "Theia: Write to a temporary folder"; their
  sources are here with the others.
- a calmer top bar: the image and compare views' bars as they were, then
  the image view's bar, its ⋯ menu and the compare view's bar as
  approved, a window moved between an HDR and an SDR monitor, and
  windows 1152 to 720 points wide. They were drawn on a canvas of their
  own, "Theia: A calmer top bar", which also has the two directions not
  chosen; the approved boards' sources are here with the others. The
  older boards of both views show the bars as they were.
- Difference in the compare view: off and on in Split, the grid with the
  details open, side by side, Flip, choosing the original, images it
  can't compare, maps being worked out, full screen and narrow windows;
  and close up, what stands above an image, the colors and the details'
  section. Two boards more show it in the strip's row, approved later the
  same day. They were drawn on a canvas of their own, "Theia: Difference
  in Compare"; their sources are here with the others.
- the strip: open and folded in the image and compare views, beside the
  library's row, what it shows for a comparison set, for one shot in two
  formats, for a shot with no other version and while previews are made,
  the line close up, and the smallest window. They were drawn on a canvas
  of their own, "Theia: Versions of a shot", which also has the first
  drawing, not chosen; the approved boards' sources are here with the
  others. The boards drawn before don't have it.
- sets: Compare's row with images that aren't a set yet and with a saved
  one, the image view's row, the library's button, and the file. The user
  approved them on a page to click through, made from real captures; the
  board here is drawn after it, without the captures. The boards of
  Compare drawn before have no line for the sets, and show Difference
  where it was.
- tools that take only some images: the ⋯ menu on an HDR and on an SDR
  image, a tile's menu in the library, Settings, and the notice when a
  tool didn't run. They were drawn on a canvas of their own, "Theia: Tools
  that take only some images"; their sources are here with the others.
  The menus drawn before have no greyed rows.
- EXIF in the details: an upscaled image, with the list closed and open, a
  phone photo with all its tags, and the section for other files, damaged
  EXIF too. They were drawn on a canvas of their own, "Theia: EXIF in
  Details"; their sources are here with the others. The Image tabs drawn
  before end with File.

An earlier calmer image view top bar is on the canvas too, parked on
2026-12-06; the one approved on 2026-12-22 took its place. So is Recent
below the library's folders, not chosen on 2026-12-21.

Its sources are in [mockups/](mockups/) and need the canvas's runtime to
render.

The look is wallpaper_py's: flat filled controls and underlined tabs on a
near-black page, with images on a slightly lighter panel, as in Google
Photos. Dark only.

## Decisions

1. **Details sidebar:** on the right, hidden by default in both the image
   and compare views. `I` or its button toggles it. Each view keeps its own
   choice between images and sessions, so details opened for a comparison
   don't stay open in the image view. It is dense and tabbed (Inspect,
   Image, Viewing), for technical checks.
2. **Mouse wheel:** zooms at the cursor.
3. **Compare:** up to 8 chosen images, such as a capture and its
   conversions, with up to 4 on screen at once: a split with a divider,
   side by side, or a 2×2 grid. Space flips through them in one place.
   Names sit above the images, never on them, and compare has no pins
   (changed on 2026-12-04 from a two-image split).
4. **Folders:** open as a thumbnail grid. The filmstrip that was to come
   later is the strip, above the image (since 2026-12-23, decision 13).
5. **Look:** wallpaper_py's, described below.
6. **Inspector:** the pixel under the cursor, a histogram, statistics and
   pinned pixels in phase 1. A chromaticity diagram comes later.
7. **Navigation:** tabs at the top of every view, Library, Image and
   Compare, show where you are and replace Back. There is no navigation
   sidebar. The library's folders are tiles in All folders, with a
   path to climb back up (changed on 2026-12-04 from a sidebar).
8. **Marks are the comparison:** marking an image adds it to the
   comparison, and unmarking removes it. They are one list, kept when the
   folder changes (changed on 2026-12-04 from marks that each comparison
   was built from).
9. **Go to folder:** Ctrl+P, or the field after the tabs, finds any folder
   in the library by typing part of its name or path, at any depth, from
   any view (added on 2026-12-05). A folder tree in a sidebar was
   considered and dropped: with dozens of game folders it would need a
   filter too.
10. **Visits:** a folder opened from outside the library, from Explorer,
    the command line, Ctrl+O, a drop or a pasted path, is a visit and
    isn't kept. It shows under Recent until Add to library keeps it
    (added on 2026-12-21: Theia had become the viewer for every
    comparison, and All folders filled with test folders). A Recents
    tab beside Library, Image and Compare was considered and dropped:
    the tabs hold what you're working on, and the image view's top bar
    has no room for a fourth.
11. **The top bar holds still:** in the image and compare views it refits
    only when the window's width changes (added on 2026-12-22). Moving the
    window between an HDR and an SDR monitor, SDR preview, an exposure or
    the next image moves none of its controls: a bar that rearranges
    itself in the middle of a drag would get annoying. So a width shows
    only what has room in every state. Folding or opening the strip
    (decision 13) is the one other thing that changes it, as the user asks
    for that: what belongs in the strip's row goes there and comes back.
12. **Difference is a switch, not a layout:** it works in Split, Side by
    side, Grid and Flip, and switching it off brings the pictures back at
    the same spot (added on 2026-12-23, to check a conversion without
    searching for what changed). Its button says the word, as no icon
    alone said clearly what it does.
13. **The bar is Theia's, and the row under it is the view's** (added on
    2026-12-23). The top bar holds what is the same everywhere, and each
    view has one row under it for its own things. The library has had one
    since 2026-12-04; in the image and compare views it is the strip, which
    can fold. A new control for a view goes into its row, and the previews
    there get less room, so the bar stops filling up. Two smaller ideas
    were drawn first and dropped: a label with a list beside the file name,
    which took room in the bar, and a bar 8 px taller with a second line of
    text, which gained too little.
14. **A saved set changes only when you say so** (added on 2026-12-24): by
    saving it again, labeling an image in it or removing it. Nothing else
    does, whatever is marked, converted or looked at meanwhile. What would
    need a rule of its own is left out.

## The Look

- **Tones**, the Windows 11 dark palette as wallpaper_py derives it:

  | Tone | Value | Used for |
  | --- | --- | --- |
  | page | `#0b0b0b` | pages, sidebars, top bars, the library grid |
  | panel | `#151515` | behind images and thumbnails |
  | field | `#1c1c1c` | filled controls, without borders; floating bars |
  | line | `#212121` | sidebar edges, section dividers, the library's top bar edge |
  | outline | `#2b2b2b` | segmented and joined choices, the zoom button, bar separators |
  | text | `#ffffff` | |
  | muted | `#c4c4c4` | labels, descriptions, numbers' units, the top bar's icons |
  | greyed | `#8f8f8f` | a menu's plugin or tool that doesn't take the image |
  | faint | `#6a6a6a` | disabled tabs, HDR on an SDR screen, path separators, the thumbnail spinner, a greyed row's key |
  | accent | system accent made readable; `#40acff` from Windows' default blue | "what you point at" and what is on |
  | accent fill | accent at 14% | a pressed toggle or selected item |
  | ok | `#6ccb5f` | the output status dot, a finished tool |
  | warning | `#ffb86b` | the Assumed color badge, a tool's problem |
  | error | `#ff99a4` | a file that can't be read, a failed tool |

- **Accent:** the system's accent where it can be read (Windows), lightened
  until readable on the page. A toggle that is on shows an accent icon on the
  accent fill. Solid accent with black text only for a page's main action
  (Add folder… on the start page, Compare in the marking bar and on a finished tool's
  notice, Edit tools file), the Compare tab's count and the letters of
  marked images.
- **Text:** Segoe UI on Windows, loaded from the system's font folder at
  start (its license forbids bundling it). Elsewhere, Inter, bundled under
  the SIL Open Font License. 14 px body, 13 px muted details, 15 px
  semibold section headings and the current folder, 15 px tabs, 20 px
  semibold for the start page's heading.
- **Numbers** in the details sidebar, in tables and readouts, use Cascadia
  Mono at 13 px, bundled under the SIL Open Font License. They are
  right-aligned in columns so they don't jump. Labels stay in the body font.
- **Sizes:** spacing in 8 px steps; corner radius 6 px for panels and 4 px
  for controls, 8 px for floating bars; 56 px top bars, 34 to 40 px
  controls, 20 px icons; details sidebar 420 px, resizable by dragging its
  edge, with a 48 px tab bar.
- **Tabs:** text labels; the selected one is white and semibold, with a
  3 px accent underline along the bar's bottom edge, the others muted, as
  in wallpaper_py. A tab that can't be used yet is faint.
- **Charts** sit on the panel tone with a 4 px radius: grid lines `#232323`,
  axis labels 11 px muted. Luminance is a white line over a light fill; R,
  G and B are light tints of red, green and blue (`#ff7b7b`, `#6fdc7e`,
  `#6eb0ff`), also used for the R, G and B column headings. SDR white is a
  dashed white line, and the display's peak an accent line.
- **Icons:** a small set of Lucide SVGs (ISC license, kept with them),
  tinted when drawn. They go through egui_extras' SVG loader, so `resvg`
  has to pass `cargo deny`.
- **Controls painted in code**, as egui widgets:
  - segmented choice: outlined; the selected one has an accent border,
    the accent fill and bold accent text;
  - joined choices (since 2026-12-22): HDR | SDR and the compare view's
    layouts. One outlined group, 34 px high with 6 px corners, with the
    choices side by side in it. The chosen one is on the accent at 18%,
    with bold accent text or an accent icon; the others are muted;
  - outlined button (since 2026-12-22): the zoom button, 34 px high. In
    both, text is centered by its capitals, in line with the dot and the
    icons;
  - switch: the NVIDIA app's, a knob larger than its track;
  - slider: a 2 px track and an 18 px accent knob. Exposure has a mark at
    0 and fills from it;
  - drop-down: filled, no border, with a small triangle;
  - icon button: 40 px, flat, its icon muted until pointed at (white
    until 2026-12-22);
  - text button: accent text, for secondary actions (Reset, Copy path);
  - scroll bar, wallpaper_py's: a 6 px rounded track in the field tone,
    centred in a 16 px column, with a muted handle at least 36 px long. Pointed
    at or dragged, it is 8 px wide with a white handle. It shows whenever
    there is something to scroll, and pressing the track jumps there.
- **Badges** on images: white text on a dark pill (black at 72%), such as
  HDR and the format.
- **Letters** name the images in a comparison: in the compare view, a
  20 px white disc with black text, accent for the image the details show.
  Where an image is marked (a library tile, the image view's Mark button),
  its letter sits on an accent disc.
- **Keyboard focus:** a 2 px accent ring, only when focus moved by key. The
  library's focus ring is different: it marks the current image and always
  shows.
- **HDR output:** the UI is drawn at the SDR white level, so it looks the
  same as in SDR output and never outshines the image.

## Layout

Three views, Library, Image and Compare, each fill the window under the same
top bar, with a row of their own under it (since 2026-12-23, decision 13).
Settings, opened by the gear at the bar's right end, fills it too (since
2026-12-06).

### Top Bar

Changed on 2026-12-04: it replaces the navigation sidebar and the Back
buttons.

- **56 px on the page tone,** its contents centered in it. On Windows 11
  the window's title bar takes the page tone too, so the two read as one
  band; on Linux the desktop colors the title bar. The tabs come first,
  from its left edge:
  - **Library:** the folder last open.
  - **Image:** the image last viewed.
  - **Compare:** the comparison, with its image count on an accent badge.
    With nothing marked, it opens the set the current image is in, or
    compares it with its other format or the next image, as C does.
  - Image is faint until an image has been opened. Compare is faint
    whenever a click would do nothing (since 2026-12-06): in the library's
    Home, which has no images, with no image focused, or with an image
    that has nothing to compare with. Its tooltip says what is missing.
- **Go to folder follows the tabs** (since 2026-12-05): a field in the
  library, a 40 px icon in the image and compare views. See Go to Folder
  below.
- **Then what the view shows:**
  - in the image view, the file name;
  - in compare, the image count.
  - In the library it is the folder's path, on the row below.
- **At the right end:**
  - the output (FR-3.2): a green dot and "HDR", or a grey dot and "SDR",
    with the SDR white level in its tooltip. In the image and compare
    views HDR | SDR shows it instead (since 2026-12-22, see Image View
    below);
  - then Settings, a gear, lit while Settings shows. See Settings below.
- **Below 930 points** (920 before Compare had Difference) the tabs show
  only their icons (the library stack, an image, a split square), Go to
  folder's field narrows, becoming its icon where there is no room for it,
  and the output shows only its dot.
- **Esc and mouse back still step back:** from compare to the image, and
  from the image to the library.
- **Under it is the view's own row:** in the library the path and the
  filter, see Library below, and in the image and compare views the strip,
  see The Strip below.

### Go to Folder

Approved on 2026-12-05.

- **Opening it:** Ctrl+P in any view; the field after the tabs in the
  library, in the field tone, with Lucide's folder-search icon, "Go to
  folder…" and a Ctrl+P hint; or the icon after the tabs in the image and
  compare views. Opened, the field takes the text, with the focus ring
  when Ctrl+P opened it.
- **The list** drops from the field, or from the icon, 560 px wide (less
  in a narrow window), in the field tone with the floating bars' border,
  shadow and 8 px radius.
- **What it searches:** every folder with images, at any depth, under
  every library folder, and the visits in Recent (since 2026-12-21). It skips the folders the library hides, and
  links and junctions to folders. The list is read in the background at start
  and read again each time it opens.
- **Rows,** 52 px:
  - the folder's cover, its newest capture, 64 × 36, in SDR: thumbnails
    are drawn beneath the UI, so the list shows SDR pictures of them;
  - its name, with the match in bold;
  - under it, where it is, muted: its library folder and any folders
    between, such as "Converted"; for a library folder or a visit, its
    parent on disk, such as "D:\Pictures";
  - on the right, its count ("88 images", "2 folders · 40 images"), or
    "Current folder" for the one open now;
  - the full path on hover. The row picked by the arrows or the pointer
    has the accent fill.
- **Nothing typed:** "Recent", the last 8 folders visited, at any depth
  and in the library or not, newest first, without the one open now. The
  library keeps them between runs. Before any visit, "All folders": the
  library's folders.
- **Matching:**
  - Case and accents don't count. Each word typed must be in the folder's
    name, or else in its path within the library (for a library folder,
    its parent on disk; a visit is found by its name only), so "conv cyb" finds Converted › Cyberpunk 2077.
  - A word matches as a run of letters or spread out, so "tlou" finds The
    Last of Us Part II.
  - Order: the whole name, then a match at the name's start, at a word's
    start, inside a word, spread out, and in the path only. Recent visits
    break ties, then the name.
- **Folders with the same name** are told apart by where they are: a
  folder is found by its path, never its name. When two library folders
  share a name, each shows the nearest part of its path where they
  differ, "NVIDIA (D:)" and "NVIDIA (Old PC)", here and in the library's
  path.
- **A pasted path:** on Windows, text that starts with a drive (`D:` alone
  or followed by a separator) or `\\` is a path; on Linux, text that
  starts with `/`. Any quotes around it are dropped. A folder in the
  library is the one row. A folder outside it is "Open folder", which
  opens it as a visit, "Shows it under Recent" (since 2026-12-21; it
  used to join All folders).
- **Keys:** ↑ and ↓ move, Enter goes there, Esc closes. Enter shows the
  folder in the library, from any view, and the marks stay. Nothing on
  screen spells these keys out; they work as in any such list.
- **No match:** "No folder matches “zzz”" and a note that it looks at
  folder names and their paths, not file names. With nothing in the
  library: "Paste a folder's path to open it."

### The Strip

Approved on 2026-12-23, and built the same day. A row under the top bar of
the image and compare views: the pictures at hand as a film of small
previews, and the controls that go with them (decision 13). It folds into a
thin line on the bar's edge. In the image view it is where the versions of a
shot are: the same view in other renders, the variants of a comparison set,
one shot in two formats.

- **Open,** as it starts, it is 72 px high on the page tone, with no line
  between it and the bar.
  - Its controls are at the left end, under the tabs. The film follows, from
    296 px on (184 where the tabs are only icons), up to ⌃, which folds the
    strip and stands under the gear.
  - **Previews** are the library's thumbnails, in HDR: 34 px high, at least
    60 wide and 10 apart, with their lower edges in line. The one on screen
    is 42 px high, in a 2 px ring with a 1 px gap. They show as captured:
    SDR preview and an exposure change only the picture. Those still being
    made show the library's spinner, and one that can't be read its
    warning, with the reason in the tooltip.
  - **Captions** stand under them, 12 px and muted, white and semibold for
    the one on screen. A caption longer than its preview widens it, up to
    190 px, and the preview then shows the middle of the picture in its
    true shape.
  - Pointed at, a dimmed preview gets its full brightness, and its tooltip
    is the file's name.
- **In the image view:**
  - **Two lines at the left end** are the two ways to step, 28 px each:
    "← → coast 179 of 312" for the folder and "↑ ↓ lake 12 of 42" for the
    versions of this shot. The arrows are buttons, with their keys in the
    tooltips. Previous, "9 of 312" and Next leave the bar while the strip
    is open. Where the tabs are only icons, the lines have no names, only
    the numbers.
  - **The film shows the lit line,** in accent text on the accent fill: the
    versions when there are any. An image of a set has its set there
    instead (see Sets below). A click on the other line switches, and
    that holds while stepping. When there is no other version, the second
    line says so, faint ("1 of 1" where it has only numbers), and the film
    shows the folder, so the row is never empty.
  - **The one on screen,** in the accent ring, is right above the middle of
    the picture, and the film moves under it. Near the film's ends, or when
    all of it fits, the film stays and the ring moves. The others get
    dimmer the further they are from it: 75% of their brightness beside it,
    then 5% less with each step, down to 42%. Where the film goes on, its
    end fades out over 36 px.
  - **Captions** leave out what the versions share: "run31", "b lake SDR
    peak800", "JPEG XR". In the folder it is the name without its
    extension, or just the time of a capture named by date and time. Where
    a shot is beside itself in another format, the format follows:
    "20.17.42 · AVIF".
  - A marked image has its letter on an accent disc, as its tile does.
  - A click on a preview shows that image.
- **Versions** are files of the open folder, matched by name alone. The
  first rule that finds another file counts:
  - the same number at the start, then a letter, as in `01a …` and
    `01b …`. They go by letter. With one letter only, as in `4K_lake` and
    `4K_bridge`, they aren't a set;
  - the same whole name in another format, `shot.jxr` and `shot.png`;
  - the same text after the first `_`, as in `run4_lake` and `run5_lake`.
    They go by when they were written, the newest first. A bare number
    after a date and time doesn't count, as Steam ends every capture in
    one: `20261218201742_1`. Nor does anything after a game's name and a
    time: `Game 2026-12-18 20-17-42_original`.

  ↑ goes to the one on the left, so to a newer render, and ↓ to the right.
  Both stop at the ends, as ← and → do, and zoom and pan stay between
  images of the same size. The line says what matched ("lake", "01", "Same
  name"), and its tooltip says how: "Versions of this shot: names that end
  in “_lake”". While you go from one version to another they stay the same
  ones, so ↑ leads back where ↓ came from, also past a render in two
  formats. A wrong match does nothing until ↑ or ↓ is pressed, so there
  is no setting for it. That setting, a list of the versions, and looking
  for conversions in their own `conversions-…` folders were drawn first and
  left out, to keep this small.
- **In Compare:**
  - **At the left end** are the layouts and Flip, then Difference, which
    leave the bar while the strip is open. So does the count, as the images
    are right there. Since 2026-12-24 they are 30 px high, over a line for
    the sets (see Sets below). Where the tabs are only icons, the button
    says "Diff", and the film starts at 250 px.
  - **The film** is the comparison's images in their order, each with its
    letter, and stays still. Those on screen are in white rings, with white
    discs, as above the images. The others are at half brightness, with
    grey discs. All of them are always there: where they don't fit, the
    widest previews give way first.
  - **Captions** are the labels, or else the names, as short as in the
    folder's film. Where two images have the same name, the format or the
    folder follows: "shot · PNG (Run 2)".
  - **A click** in Split puts an image on the right. The split then stays,
    also where it only followed the two candidates. In Side by side and
    Grid it takes one off the screen or brings it back, as the eye in the
    Images tab does. In Flip it shows that one. The tooltip has the letter,
    the file's name and what a click does: "C: run19_lake.png", "Click to
    show it on the right".
  - **While Difference is on,** the copies' previews are their maps, each
    with its number, and what the colors mean stands at the row's right end
    (see Difference in Compare below).
  - **With four candidates,** an image left out takes the last one's place
    in Split and Flip, but not the split's left one's. In Side by side and
    Grid one has to go off the screen first, and the tooltip says so.
  - **Last is +,** while there are fewer than 8 images. It adds one, as Add
    in the Images tab does.
- **Folded,** it takes no height, and the bar has the pager, or Compare's
  buttons, again. What is left is a line 3 px high on the bar's own lower
  edge, from where the film starts to the right margin.
  - Each image has a piece of the line, cut from its preview, under a grey
    veil. That leaves about half of its brightness, keeps a dark one
    visible and holds HDR highlights back. The one on screen is all accent;
    in Compare those on screen are all white, as a blue one looked like a
    second tab underline.
  - A few pieces lie where their previews stand when it is open. Many
    share the whole line, 2 px apart. Where each would get less than 4 px,
    as in a big folder, it is a plain line with the place lit.
  - Pointed at, it grows to 9 px, and its tooltip says what it is:
    "Versions of this shot: 12 of 42. Click to open the strip (V)", or
    "The 4 images compared. …".
- **V** folds and opens it, and so do ⌃ and a click on the line. The image
  view and Compare each keep their own choice, also when Theia starts
  again, as the library keeps its thumbnail size.
- **Opening** takes a quarter of a second. Each piece of the line grows
  into its preview, starting with the one on screen and spreading outward,
  while the picture makes room. In Compare they grow together. Folding is
  the same, backwards.
- **What it costs:** 72 px of height while open. At 100% scale, the picture
  in a maximized window gets 5.5% smaller on a 2560 × 1440 screen, and 7.6%
  on a 1920 × 1080 one.
- **Narrower windows:** the bar has more room while the strip is open, so
  its steps come later. In the image view the percent stays down to 1079
  points, and the whole HDR | SDR switch down to 957. Once the tabs are
  icons, the switch is whole again down to 797. In Compare the tabs turn
  into icons and nothing else goes, down to 720. So from 1243 points
  up, and in Compare from 1132, folding or opening moves nothing from the
  zoom button on, and in narrower windows opening only brings pieces back.
  These widths are for Segoe UI, as in the image view's steps.
- **Full screen** (F11) hides it with the bar, the line too. ↑ and ↓ still
  step, and V does nothing there.

### Library (step 7)

Redesigned and approved on 2026-12-04.

- **Places:**
  - **All folders:** Recent, then the library's folders, as tiles. See
    Recent and Visits below (changed on 2026-12-21 from every folder
    opened, then an "Open folder…" tile). It replaces the sidebar's
    folder list.
  - **A folder of folders,** such as NVIDIA's, with one subfolder per game:
    a tile for each.
  - **A folder of images.**
  - A folder with both shows its folders first.
  - Links to images and folders, and Windows' junctions, show as what they
    lead to (since 2026-12-31), so a folder of links to favorites is a
    folder like any other. One that leads nowhere is left out. Move to
    Recycle Bin takes the link, never the image it leads to.
  - There is no view that merges subfolders.
- **Start:**
  - Theia opens the folder last open.
  - With nothing in the library or in Recent, All folders is the start
    page instead: "Nothing open yet", Add folder…, Open image, and a note that images and folders
    can be dropped anywhere in the window.
- **Top bar, on the right:**
  - "Making thumbnails · 9 of 312" with a progress bar, while thumbnails
    are being made, "9 of 312" in the narrowest window;
  - the count ("312 images · 268 HDR", "5 folders"). A folder of more than
    1,000 images shows no HDR count: only the thumbnails on screen or near
    it are made, and "Making thumbnails" counts only those (approved on
    2026-12-31). Each row scrolled to starts that count again, so there the
    bar waits until the scrolling has stopped for 0.3 seconds;
  - the sort, a flat drop-down: Name A–Z, Name Z–A, Newest first, Oldest
    first. In a folder of folders, the newest first is the game captured
    last.
- **The row under it,** wrapping in a narrow window:
  - **The path first,** a house then "NVIDIA › Cyberpunk 2077". The house
    goes to All folders, each name opens its folder, and the full disk path
    shows on hover. In the narrowest window, the names between the house
    and the current folder become "…". A library folder whose name another
    shares gets the part of its path that differs, "NVIDIA (D:)", as in Go
    to folder. A folder with sets has Compare 27 sets after its name (see
    Sets below).
  - **Filter by name,** with a funnel icon, so it doesn't look like Go to
    folder, and ✕ to clear it (Esc).
  - **All, HDR or SDR:** HDR keeps images brighter than SDR white
    somewhere. In a folder of more than 1,000 images, picking HDR or SDR
    reads the rest of it, with the progress bar. Until the first is found,
    the page says "No HDR images yet".
  - **The Names switch,** off by default.
  - **Thumbnail size:** a slider with a step for each column count the
    window fits, from tiles of at least 160 px to as few columns as fit
    tiles of 480 px, so every step changes the grid. Ctrl+wheel moves a step
    per notch. A resized window keeps the column count whose tiles are
    closest to the size chosen.
  - A folder of folders has only the filter and the size.
- **Grid** on the page tone: the size's columns stretched to fill the row,
  five in a 1440 px window at first, and 12 px gaps, with the scroll bar.
- **Folder tiles:**
  - Two card edges peek above each tile, so it reads as a folder before its
    name is read.
  - The cover is the folder's newest capture.
  - A band at the bottom shows a folder icon, the name in semibold and the
    count. In All folders, a second line says where the folder is (see
    Recent and Visits).
- **Image tiles:**
  - 16:9 on the panel tone, the whole image fitted, never cropped: a 21:9
    capture leaves bars.
  - Top left: the format.
  - Top right, on HDR files: "HDR 1,560 nits", the brightest pixel, stored
    with the thumbnail. A dim HDR capture keeps its badge but falls under
    SDR in the filter.
- **Names** sit in a band over the bottom of the image, black at 85% so
  HDR highlights don't outshine them, 13 px, without the extension.
  - **Shown on:**
    - the tile under the pointer: the full name, the band growing up to
      three lines;
    - the tile in the focus ring;
    - every tile while filtering, with the match in bold;
    - every tile with Names on.
  - **Cut:** a long name is cut in the middle, keeping its start and end.
    While filtering, it is cut around the match instead.
  - They never sit under the tiles, so the grid doesn't move when they
    appear.
- **Focus ring:** the current image, the one last viewed. It is a 2 px
  accent ring outside a 2 px page-tone gap. The arrows move it, Enter opens
  it.
- **Marking,** as in Microsoft Photos:
  - A circle at the top left, before the format, shows on the tile under the
    pointer, and on every tile once any is marked.
  - The circle or Ctrl+click marks a tile, and M marks the one in the focus
    ring. Clicking anywhere else on a tile always opens it.
  - A marked image shrinks to 88% inside a cell tinted with the accent (at
    24%). Its circle fills with the accent and shows its letter, its place
    in the comparison.
  - Up to 8; a ninth is refused.
- **Marking bar,** floating at the bottom centre of a folder of images
  while anything is marked, in the field tone with a shadow:
  - Compare (solid accent, C);
  - Copy paths;
  - Show in Explorer;
  - Move to Recycle Bin, a bin, for the marked images (added on
    2026-12-06, in place of "No Delete: Theia doesn't change files");
  - "2 marked" with ✕ to unmark all.
  - The grid leaves room under its last row, so the bar never hides a
    tile.
- **Right-click menu:** Open (Enter), Mark or Unmark (M), Show in Explorer,
  Copy path, Move to Recycle Bin (Del), then the tools, as in the image
  view's ⋯ menu (both added on 2026-12-06). It has names only, so the
  tooltip of a greyed tool says why it is greyed (since 2026-12-28; see
  Tools That Take Only Some Images below).
- **Thumbnails being made** show a spinner and fade in when ready. The
  spinner waits 0.3 seconds, so tiles scrolled past don't flash (asked for
  on 2026-12-31). A file that can't be read gets a tile saying why, such as
  "Can't read this file: it ends early".
- **Scrolling fast,** by more than a screen a second, shows only the
  thumbnails made before. The others stay plain, without a spinner, and are
  made once the scrolling slows down (asked for on 2026-12-31).
- **No matches:** "No names contain “forza”", a note that the filter looks
  at this folder only, Clear the filter, and Find folders named “forza”,
  which opens Go to folder with the name typed in.
- **Watching:** the open folder is watched, so new captures appear without
  reopening it.

### Recent and Visits

Approved on 2026-12-21, so that Theia can be the viewer for any image,
not only the library's, without the library filling with test folders.

- **Visits:** a folder opened from outside the library is a visit: from
  Explorer or Dolphin, the command line, Ctrl+O, a drop, or a path pasted
  into Go to folder. Opening an image visits its folder. A visit isn't
  kept: it shows under Recent, and drops off as newer folders come. A
  folder inside the library opened this way is simply opened.
- **Keeping a folder:**
  - Add folder… (Ctrl+Shift+O), the last tile under Library, adds a
    folder to the library, with its subfolders. It replaces Open folder….
  - In a visit, Add to library follows the folder's name in the path
    row: an accent text button with Lucide's folder-plus icon. Its
    tooltip says "Keep this folder in the library, with its subfolders.
    Until then it shows under Recent." Once pressed, it becomes a green
    check and "In the library", muted.
  - A visit's menu under Recent has Add to library too.
- **A visit's path row:** the house, then the visit's folder, then any
  folders entered below it. The visit's folder is its top, as a library
  folder is.
- **All folders** has two parts, 32 px apart, each with a 15 px semibold
  heading and a 13 px muted note after it:
  - **Recent** first, "Folders you opened lately, newest first.": one row
    of the folders visited last, in the library or not, as many as the
    row has columns, five in a 1440 px window. After its note, "More in
    Go to folder", an accent text button, opens Go to folder's Recent. A
    folder added to the library leaves Recent, and the library's own
    folders don't show there, as they show under Library.
  - **Library** under it, "Folders you added. They stay until you remove
    them.": the library's folders, most recent first, then the Add
    folder… tile, dashed, with "Ctrl+Shift+O" under its name.
  - The count is the library's folders: "3 folders".
- **Tiles** are the library's folder tiles. Under the name is the
  folder's parent on disk, under Recent and Library alike: NVIDIA shows
  "D:\Videos", and its Where Winds Meet "D:\Videos\NVIDIA" (changed on
  2026-12-21 from the library folder and the folders between, "NVIDIA ›
  Where Winds Meet", for folders inside the library: in use it read like
  a parent folder, and Recent's folders come from anywhere).
  - This tells apart folders with the same name, such as the
    conversions-sdr-jpeg folders that plugins write next to their
    sources. The full path shows on hover.
- **Long paths are cut in the middle:** the line keeps its start, the
  drive, and as many of its last folders as fit,
  with "…" in place of the folders between: "E:\…\ForestBenchmark\Saved".
  A last folder too long by itself is cut at its end. On Linux, a path
  in the home folder starts with "~", and the cut keeps it:
  "~/…/ForestBenchmark/Saved". Elsewhere it keeps "/".
- **Menus:**
  - a folder's under Recent: Open (Enter); Show in Explorer and Copy
    path; then Add to library, on a visit only, and Remove from Recent,
    which leaves its files.
  - a library folder's keeps its menu, with Remove from All folders
    renamed Remove from library.
- **One window:** an image or folder opened from Explorer, Dolphin or the
  command line while Theia runs opens in the running window, which comes
  to the front. No second window opens. On Wayland the window comes
  forward with the activation token the launcher gave the new Theia,
  as Dolphin does; started without one, such as from a terminal, the
  window asks for attention instead, and KWin flashes its taskbar
  entry. `theia --new-window` opens a window of its own anyway.
- **Start:** started without a file, Theia opens where it was left;
  started with one, it opens that.

### Image View (step 3)

- **Top bar** on the page tone, made calmer on 2026-12-22: fewer pieces,
  muted icons, and gaps in place of lines.
  - At the left, the tabs and Go to folder's icon, then the file name and
    muted "format · size".
  - At the right, from the left:
    - an accent chip with the exposure when it isn't 0 EV, which resets it
      on click (FR-3.4);
    - Previous, "9 of 312" and Next, in the strip's row while it is open
      (since 2026-12-23, see The Strip above);
    - the zoom button, outlined: "Fit" with the zoom in percent, "1:1", or
      at any other zoom its percent. A click goes from Fit to 1:1 and from
      any other zoom to Fit, as a double-click on the image does;
    - HDR | SDR, see below;
    - Mark for comparing (M): an empty circle, which shows the image's
      letter on the accent while it is marked (changed on 2026-12-04 from
      a bookmark);
    - the ⋯ menu (T), see below;
    - Details (I), then Settings' gear.
  - The Compare tab and C compare, so the "Compare 3" chip and the Compare
    button are gone (since 2026-12-04).
- **HDR | SDR** (since 2026-12-22) says what you see and switches SDR
  preview (FR-3.2, FR-3.5). It took the place of a sun button, its "SDR
  preview" chip and "● HDR".
  - The lit half is what the image shows in: HDR, or SDR while the
    preview is on. A click on a half picks it, and S switches. The SDR
    half reads "SDR, clipped" while Highlights in SDR is Clip.
  - The dot in the HDR half is the screen's: green in HDR, grey in SDR.
  - On an SDR screen the switch stays, with SDR lit and HDR faint. There
    is nothing to switch, so clicks and S do nothing.
  - Each half is as wide as its text in bold, so lighting it moves
    nothing. Only Shift+S in a wide window does, as it adds "clipped".
  - The tooltips name the look and the keys: "SDR preview (S), tone curve:
    as an SDR screen would show it. Shift+S switches".
- **The ⋯ menu** (since 2026-12-22): the ⋯ button or T opens it under the
  button, and a right-click on the image opens it at the pointer. A line
  parts its groups:
  - this file: Show in Explorer ("Show in the file manager" on Linux),
    Copy path and Move to Recycle Bin (Del), each with its icon;
  - Theia's plugins, then the tools file's tools, then Edit tools…: what
    was the Tools menu, see External Tools below.

  Where the bar has no Details button, below 930 points and in full
  screen, Details (I) comes first. A menu taller than the window scrolls.
- **Narrower windows** (since 2026-12-22): the file name is cut short with
  "…", and the summary makes way for it. Then the right side drops pieces
  one at a time, to keep 120 points for the name. The widths here are with
  Segoe UI. Theia measures its own text, so they are up to 30 points more
  with Inter, on Linux, and 13 more in a folder of over 999 images.
  - Below 1243 points the groups move closer, and the zoom button's
    percent and the word "clipped" go. The tooltips keep them.
  - Below 1113, "9 of 312" goes, to the arrows' tooltips.
  - Below 1037, HDR | SDR becomes one button, "● HDR" or "● SDR": lit
    while the preview is on, with the screen's dot. A click switches, as S
    does.
  - Below 930, with either font, the tabs are icons, which leaves room for
    the whole switch down to 877. The summary goes, and Details moves into
    the ⋯ menu.
  - The exposure chip hides where it would leave the name less than 100
    points.

  The steps leave room for the exposure chip and the longest text whether
  or not they show, so nothing but the window's width changes them
  (decision 11). They are for the strip folded; while it is open they come
  later (see The Strip above). The window is at least 720 by 480 points.
- **Image** on the panel tone. Full screen (F11) hides the top bar and the
  strip.
- **Details sidebar**, hidden by default, in three tabs. The last tab used
  is kept.
  - **Inspect:**
    - **Pixel:** the position, a swatch and Pin. A table of R, G, B and
      nits: the encoded values as integer codes at the file's depth, such
      as 0 to 255 or 0 to 1023 (floating-point files show the stored
      value; codes added on 2026-12-04); the linear values in the file's
      primaries, with the luminance in nits (from the file for PQ and
      scRGB, at the SDR white level for relative content); and the scRGB
      values and nits on screen after exposure and SDR preview, with
      Highlights in SDR's tone curve when it applies (since 2026-12-11). A
      note
      under it gives the linear scale (1.0 = 80 nits, or 1.0 = SDR white).
      For a gain-map image the code row is Base, the SDR image as stored;
      linear is the full HDR picture, with all of the map; and the note
      says how much of the map is on screen (added on 2026-12-05).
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
      where they came from, light level and mastering display. A gain-map
      image adds three rows (added on 2026-12-05): Gain map, its most gain
      in stops and as a factor, and the metadata it came from, "Up to 5.6
      stops (×49), ISO 21496-1"; HDR capacity, the headroom at which all
      of it applies, in stops and in nits at the current SDR white, "5.6
      stops (9,849 nits)"; and Applied, how much of it shows and why, "41%:
      the display has 2.3 of the 5.6 stops". A map the file announces but
      doesn't hold is one Gain map row saying so; the image shows as SDR.
    - **File:** format, size and bit depth, the full path, and Copy path.
    - **EXIF** (approved on 2026-12-29), only for files that have it.
      Rows, each only when the file has it: Made with, the camera and the
      program, "Google Pixel 9 · HDR+ 1.0"; Description, each of its lines
      on one of its own, as Theia's plugins and nn_upscale add a line per
      step; Taken, "2026-06-14 18:32"; and Location, "Saved in this file",
      without the place, so a glance or a screenshot doesn't give it away.
      Under them, "All 63 tags" with a chevron opens the list of every
      tag, and Copy all at the right copies it as text and says Copied for
      two seconds. The list has 13 px text, names 164 px wide and muted, a
      long one broken before a capital, and values that wrap, in the
      file's order, with the headings Location and Thumbnail over theirs.
      Codes keep their number: "Upright (1)". It stays open while stepping,
      and scrolls with the sidebar. A value over 1,000 characters is cut in
      the sidebar, and whole in Copy all. EXIF that can't be read says
      "This file has EXIF, but Theia can't read it.", and when only part
      can't, "Theia can't read part of this file's EXIF." under the rows.
    - **Chromaticity** (later): a CIE 1931 xy diagram with the image's
      gamut, the display's gamut, sRGB, D65 and the pixel under the
      cursor.
  - **Viewing:** SDR white (starts at Windows' SDR content brightness,
    or on Linux the compositor's SDR brightness); the display's peak
    (starts at what Windows reports, from its HDR calibration, or on Linux
    the compositor's target peak, with Reset back to it; "unknown" until
    set when the system reports none; added on 2026-12-04, Linux wording
    on 2026-12-05); exposure
    with Reset; the SDR preview switch; Highlights in SDR (added on
    2026-12-11, FR-3.8), Tone curve or Clip, for SDR preview and SDR
    displays alike: Tone curve, the default, rolls highlights off to white
    with Theia's SDR look, as the SDR JPEG plugin writes it, and Clip shows
    everything above SDR white as white, to see which highlights SDR
    loses. Shift+S switches, and the segments' tooltips say so. A note
    under it says what it does to this image: where white is, the
    image's brightest 0.1% up to the 800-nit cap ("White is the 800-nit
    cap: this image's brightest 0.1% starts at 1,240 nits"); that SDR
    images show as they are; that gain-map images show their own SDR
    image, and with Full gain map their HDR picture tone-mapped; or that
    highlights clip until the image is measured. Then the Full gain map
    switch (added on
    2026-12-05): on, gain-map images get all of their map, clipped at the
    display's peak, as captured; off, the default, the map is fitted to the
    display's headroom as ISO 21496-1 says and other viewers show it; and
    Show as (the color override).

### Compare View (step 6)

Redesigned and approved on 2026-12-04. Theia stays a library viewer: a
comparison is a few chosen shots, not a folder.

- **Starting:** the marked images are the comparison, in the order marked
  (one list since 2026-12-04).
  - **Marking:** M in the image view marks the image, and the library marks
    from its tiles. Up to 8; a ninth mark is refused.
  - **Marks stay** while stepping and when the folder changes, so one
    comparison can mix folders.
  - **Opening it:** C, the Compare tab or the library's Compare button.
  - **With nothing marked,** C opens the set the current image is in
    (since 2026-12-24, see Sets below). Without one, it marks the current
    image and the one with the same name in another format, or else the
    next image, and compares them as a split.
  - **With one marked,** C marks the current image too, or that image's
    partner when the marked one is current.
- **The images:** up to 8, lettered A to H in their order. Candidates are
  the ones being compared: up to 4, at least 1. The others stay in the
  comparison, left out for now.
- **Top bar,** made calmer on 2026-12-22, as the image view's was. Since
  2026-12-23 the count goes, and the layouts and Difference are in the
  strip's row, while that is open (see The Strip above):
  - the tabs and Go to folder's icon, then the count ("3 of 4 images"),
    which opens the Images tab;
  - the layouts as icons, joined: Split, Side by side and Grid, then Flip,
    which is the lit one while flipping. A layout needing more candidates
    than there are is faint;
  - Difference (since 2026-12-23, see below);
  - the zoom button and HDR | SDR, as in the image view, so SDR preview
    has a button here too;
  - Details, then Settings' gear.
  - With the strip folded, below 1132 points the groups move closer, and
    the percent and the word "clipped" go; where the count has no room, it
    goes too, as the Compare tab's badge has it. In the narrowest windows
    HDR | SDR is one button and Difference is shorter (see Difference in
    Compare below).
- **Layouts:**
  - **Split:** two candidates with a divider. Drag the divider to move it;
    dragging elsewhere pans. ← and → step the right side through the
    candidates.
  - **Side by side:** every candidate in its own column.
  - **Grid:** 2×2, for 3 or 4 candidates. With 3, the fourth cell adds an
    image.
  - The layout follows the candidates until one is chosen: one shows alone,
    two split, three or four in the grid. If the chosen layout no longer
    fits, the view falls back the same way.
- **Flip:** one image at a time, whole, in place of the layout: the images
  the layout shows. Space shows the next, Shift+Space the previous. The Flip
  button or Esc returns to the layout.
- **Difference** (since 2026-12-23) colors what differs from an original,
  in every layout. See Difference in Compare below.
- **The bar above each image,** on the page tone, never over the image:
  - the image's letter, which picks it for the details;
  - a drop-down of the candidates, without a border: the file name, or the
    end of it, the part where captures differ, when the pane is narrower
    than 360 points. When two images share a file name, as captures from
    different folders can, each gets the nearest folder where their paths
    differ, "shot.png (Run 2)", as Go to folder tells folders apart; so
    does the file name in the Images tab and the options (added on
    2026-12-11). When such a name doesn't fit the pane, the drop-down
    shows the end of it, so the folder stays in view. Choosing another pane's image swaps the two panes. In
    the split, there is one bar for both sides, a drop-down at each end
    and Swap between them, and choosing the other side's image swaps the
    sides. While flipping, it lists the images being flipped;
  - a gear for the image's options ("Options: file, original, label and
    alignment");
  - while Difference is on, how much of the image differs, at the bar's
    right end.
- **An image's options,** in a box under its bar, like ICAT's:
  - **File:** the full path, muted and wrapped, then Copy path and Show in
    Explorer ("Show in the file manager" on Linux), as in the image view's
    File section (added on 2026-12-11);
  - **Original:** which image Difference measures the others against, and
    making it this one (added on 2026-12-23);
  - **Label:** shown in place of the file name in the bars, the drop-downs
    and the Images tab, with Reset. A saved set keeps it, and the note
    under it then says so;
  - **Alignment:** scale in percent, and X and Y in the image's pixels, with
    Reset, to line up shots that differ, such as a 2560-wide shot at 150%
    beside 3840-wide ones. The pixel rows read through it.
- Zoom and pan are shared: at 1:1 every pane shows the same spot.
- **Details,** hidden by default, in three tabs:
  - **Inspect:**
    - **Difference,** once it was on: the picked image's numbers and what
      the colors mean (added on 2026-12-23).
    - **Pixel:** a row for each image on screen, with its letter, then R, G
      and B in linear scRGB (1.0 = 80 nits) and nits, so the rows compare
      directly.
    - **Histogram** and **Statistics** of one image, as in the image view:
      the image picked by clicking it or its letter, outlined in accent
      while the details are open. Its letter is on each heading.
    - No pins: they stay in the image view.
  - **Images:** every image in the comparison, in order. A row has a drag
    handle to reorder, an eye that makes it a candidate or leaves it out,
    its letter and name (the file name under it when the image has a
    label), its format, size and file size, and its color and where that
    came from, and ✕ to remove it, which unmarks it. Clicking a row picks
    the image for the details. Under the list: Add from the folder, a list
    of the folder's other images; Choose a file; and dropped files add too.
    An image added here is marked.
  - **Viewing:** the image view's controls, applied to every image, Full
    gain map and Highlights in SDR included. Highlights in SDR's note says
    each image's white is where its own brightest 0.1% starts.
- **Saving a comparison** is what sets do since 2026-12-24: the images in
  order, with their labels. See Sets below.

### Difference in Compare

Approved on 2026-12-23. It shows where a copy differs from its original,
and how much, to check conversions.

- **On,** the original stays a picture, and every other image turns into
  its map: the picture in dim gray, with color where the two differ. It
  works in every layout and in Flip. **Off,** the pictures are back at the
  same zoom and spot, to see whether you would have noticed. A new
  comparison starts with it off.
- **Zoomed out,** where a screen pixel covers several of the image's, it
  shows the fourth-power mean of their differences. So a small strong spot
  still stands out, and the colors cover about as much of the map as of
  the image. The strongest difference alone would have colored 43% of a map
  where 16% of the pixels are clearly different, and this colors 21%. At
  1:1 and closer, every pixel has its own color.
- **The button** stands after the layouts, in the strip's row, or in the
  bar while the strip is folded: outlined, with the word "Difference", and
  lit while it is on. It is as wide on as off, so nothing beside it moves.
  D switches it too, also in full screen. Esc works as before and never
  switches it off.
- **The original** is the only JPEG XR in the comparison, or else the
  first image, A. Compare on a finished conversion's notice makes it the
  image that was converted, as the comparison may still have another shot
  in it. Another one can be chosen in two places:
  - an image's options have Original, after File: "Use this image", and
    then Reset, which goes back to the usual one;
  - the details' section has "from A", a drop-down of all the images, as
    the original may be off screen.
- **Above each image,** at the right end of its bar, stands what its map
  adds up to. In Split it is beside Swap, and in Flip left of the hint
  about Space and Esc. In full screen, which hides the button, it tells
  that Difference is on.
  - **The original** says "Original".
  - **A copy** says "16% clearly different", with "from C" after it when
    the original, C, is off screen. Where the words don't fit above one
    image, every image has the short form, "16% diff". Only the narrowest
    panes have the number alone.
  - **While a map is worked out** it says "Measuring…", and the picture
    stays until the map is ready. So gray always means no difference. When
    an image is moved by hand in its options, or SDR white changes, the
    last map and number stay until the next ones are ready, a tenth of a
    second later: otherwise the picture would flash in between.
  - **An image of another size** stays a picture and says "Another size:
    2560 × 1440", and one scaled in its options "Scaled to 110%". The
    others are measured as usual.
- **Pointing at the number** says "16% of this image is clearly different
  from A, the original", names the five colors and marks the three that
  count. Under them it repeats what the details' note says of an SDR copy
  or of SDR white, if anything, as that can explain a high number. Nothing
  is written on the map itself.
- **The measure** is ΔE ITP (ITU-R BT.2124), where 1 is about the least an
  eye can see. It compares the light in the two files, so zoom, exposure
  and SDR preview don't change it. Each pixel is averaged with its
  neighbors, 3 by 3, and 0.5 nits of stray light is added: without it,
  near-black areas that look the same count as different. Where images are
  moved by hand to line up, only what both have is compared.

  | Step | ΔE ITP | Color |
  | --- | --- | --- |
  | None | under 2 | the picture in dim gray, `#5a5a5a` in the key |
  | Slight | 2 to 4 | blue, `#2f68d2` |
  | Clear | 4 to 8 | orange, `#f27d26` |
  | Strong | 8 to 16 | yellow, `#ffda46` |
  | Very strong | over 16 | white, `#ffffff` |

  "Clearly different" is the share of pixels from Clear up. The limits are
  a first guess from a few test files, not yet checked by eye. Each color
  is lighter than the one before, so the strongest spots stand out, for
  color-blind eyes too. Yellow before orange was drawn as well and not
  chosen: orange is darker, so strong spots looked weaker than what was
  around them.
- **In the details,** the Inspect tab has a Difference section above
  Pixel, for the picked image: Clearly different, Average, Strongest and
  At the pointer, then the colors with their limits, and a note. For an
  SDR copy of an HDR original the note says that what is brighter than SDR
  white differs anyway. For an Ultra HDR copy it says at which SDR white
  the copy is read, the one set in Viewing: a copy made for 203 nits is
  dimmer at 160, where 94% of a test file was clearly different, against
  0.3% at 203. Once Difference was on, the section stays, so the rows below
  it don't jump.
- **In the strip's row** (approved later on 2026-12-23), the previews tell
  every copy apart at a glance, also those off screen: copies of one shot
  look the same as small pictures, but not as small maps. So all of them
  are measured, those on screen first. There is no new control, and nothing
  in the row moves when Difference is switched.
  - **A copy's preview** shows its map in place of the picture, scaled down
    by the same rule as the large map zoomed out. Those off screen are at
    80% brightness, not at half as pictures are, since the maps are dim
    already. The original stays a picture.
  - **Its number** is in the preview's lower right corner, 3 px from the
    edges on screen and 1 px off it: 12 px semibold on a tag of the page
    tone, 15 px high, so that it reads over any color. "diff" follows it in
    a lighter weight (added later that day): a bare 100% can be read as a
    perfect match, when it means the opposite. Only a narrow window full of
    previews leaves the word out. On the smallest previews off screen the
    tag covers the lower edge of the letter's disc. The original's says
    "Original", where that has room under or beside the letter: on screen,
    or about 80 px wide.
  - **An image of another size, a scaled one, or one still being measured**
    stays a picture without a number. Its tooltip says why, in the words
    above the image, and a measured one's says "16% of it is clearly
    different from A".
  - **What the colors mean** stands at the row's right end, before ⌃: the
    five names over a band of the colors, and a bracket under the three
    that count, "clearly different from A". It shows only where it fits
    beside the previews, 28 px from them, and never below 930 points. The
    number's tooltip and the details have the same.
  - **Folded,** a copy's piece of the line is a piece of its map. The
    button is in the bar then, as described above.
  - The numbers above the images stay, for the images on screen.
- **When nothing can be compared,** the button is faint and its tooltip
  says why: there is only one image, or no other has the original's size.
- **Narrower windows:** below 930 points the tabs show only their icons, in
  every view (920 before Compare had the button). While the strip is open
  that is all. While it is folded, the bar makes room for the button step by
  step, by the window's width alone:
  - below 1132 points the groups move closer and the zoom's percent goes
    (1026 before it had the button);
  - below 791 HDR | SDR is one button, as in the image view's narrow
    windows;
  - below 734 the button says "Diff".

  These are for Segoe UI. Inter, the font on Linux, is wider, so they come
  5 to 31 points sooner.

### Sets

Approved on 2026-12-24, and built the same day. A set is two to eight
images that belong together, such as one view with DLSS 5 on and off. A
folder keeps as many as you like, and Compare goes from one to the next, so
a whole folder of pairs can be looked at without marking anything. Sets are
saved by hand in Compare, or by an agent with `theia-cli`.

- **One rule** (decision 14): a saved set changes only when you save it
  again, label an image in it or remove it.
- **In Compare,** the line under the layouts and Difference is theirs: ↑ and
  ↓, then:
  - **Images that aren't a set:** Save as set, a button in the field tone
    with its key, Ctrl+S. In a narrow window only its tooltip has the key.
    ↑ and ↓ lead to the sets before and after, by where these images' first
    one would stand.
  - **A set:** the line is lit, as in the image view's row. It has the name
    of the set's first image, as short as in the film, its place, "17 of
    27", and ✕, which removes the set and never its images.
  - **Can't be saved:** the button is faint, and its tooltip says why: "A
    set has two images or more", "C is in the temporary folder: Keep it
    first", or "The images of a set are all on one drive".
  - With the strip folded the line isn't there, but its keys work.
- **From set to set,** ↑ and ↓ stop at the first and the last, as in the
  image view. The layout, the zoom, which images are on screen, Flip and
  Difference stay, so the same spot can be checked in one set after
  another. The next set is decoded ahead. Sets are in the order of their
  first image's name, as a folder sorted by name is.
- **Changing one:** add, remove or drag in an image, and the line has Save
  as set again, which then changes that set ("Change the set to these
  images"). Going on without it leaves the set as it was. A label is kept
  once it is typed, and an image taken out and added again has its own back.
- **The marks wait** while a set shows, and are there again once Compare
  closes. Marking exactly a set's images and comparing them is comparing
  that set, and labels typed on them are its own where it has none. Compare
  on a tool's result closes the set, unchanged, and compares the image and
  its result with the marks, as it always has.
- **In the library,** a folder with sets says so after its name: Compare 27
  sets, a semibold accent text button with Compare's icon, "27 sets" in a
  narrow window. It opens the first. Esc then leads back to an image of the
  set last shown, one that is in the folder itself.
- **In the image view,** an image of a set has the set in the strip's second
  line, "Set 1 of 2", in place of the versions found by name. ↑ and ↓ go
  through its images, the captions are the labels, and C compares them. An
  image in several sets is in the one last compared or gone through, or else
  in the first.
- **On disk,** they are in one small text file beside the images,
  `theia-sets.toml`, with each image's name and label. The images aren't
  moved, copied or changed. Images in folders inside belong to it too, so a
  capture and its copy in `conversions-…` can be a set. The file goes with
  its last set.
- **What is missing:** an image that is gone is left out, and a set with
  fewer than two left isn't shown. Its place in the file stays, so it is
  back when the images are.
- **A mistake in the file,** made by hand, is never written over. The
  library says "Sets can't be read" beside a warning in place of its
  button, and in Compare the same warning is beside a faint Save as set.
  Their tooltips say where it is: "theia-sets.toml, line 3: …".
- **By an agent:** `theia-cli sets add`, `list` and `remove`. Adding a set
  again changes only the labels given. Theia shows a change within two
  seconds, also in the set on screen.

### External Tools (step 8)

Approved on 2026-12-06. A tool is a command line in `tools.toml`, and
anything more complex is a script the command runs; [phase 1](../PHASE1.md)'s step 8
says how they run. Tools work on the image view's image, or a library tile; the
compare view has none.

- **In the ⋯ menu** (T) of the image view's top bar, after this file's
  rows; until 2026-12-22 they were a menu of their own, Tools, behind a
  wrench. It is 400 points wide, in the field tone with a shadow:
  - since step 10b, Theia's own plugins first, then a line (see Plugins
    below);
  - a row per tool, in the file's order: its name, and under it, muted,
    "Writes to conversions-avif\" or "Opens in its own window" with an
    arrow-out icon for a detached tool. A keycap at the right numbers it;
    while the menu is open, 1 to 9 run a tool. Its tooltip is the output's
    full path. Since 2026-12-22 a plugin or tool set to write to the
    temporary folder says "Writes to the temporary folder" (see Write to a
    Temporary Folder below);
  - since 2026-12-28, a plugin or tool that doesn't take the image is
    greyed (see Tools That Take Only Some Images below);
  - a line, then Edit tools…, which opens Settings;
  - T again, Esc or a click elsewhere closes the menu.
- **The run notice,** at the bottom right of the image, 440 points wide, in
  the field tone with a shadow. One per run, stacked:
  - **Running:** an accent spinner, the tool's name, the image's name, the
    time so far, and the last line the tool printed in a mono box, with
    Stop;
  - **Done:** a green check, "Ultra HDR to share: done in 2.4 s", the
    output's folder and name, or the first file the tool named (its full
    path in the tooltip), and Compare
    (solid accent), Open and Show in Explorer. Exit 0 without the output
    says "Finished without writing …" instead. A file in the temporary
    folder has Keep after Compare (since 2026-12-22, see below);
  - **Failed:** a red ✕ (the error tone), "Upscale 2× failed with exit code
    1", and the end of the error output in a mono box, with Copy output;
  - a finished notice closes with its ✕.
- **Compare** is a button, never opened by itself: it marks the image and
  its output and opens them as a split. Difference then measures against
  that image (since 2026-12-23). An output in a subfolder, as the
  ready-made tools write, isn't found by C's pairing of the same name in
  another format, which looks in the image's own folder; Compare on the
  notice is the way to it.

### Settings (step 8)

Approved on 2026-12-06, as a view of its own rather than a dialog. Its
tabs, Tools and About, were approved on 2026-12-22, as wallpaper_py's
Settings has them, so that the version is easy to find.

- **Opening it:** the gear at the top bar's right end, in every view, or
  Edit tools… in the ⋯ menu, which opens the Tools tab. The gear
  opens the tab shown last, Tools at first. The gear is lit while
  Settings shows. The gear again, Esc or a tab goes back to where it was
  opened from.
- **Top bar:** the tabs, none of them selected, Go to folder's icon, then
  "Settings"; the output and the lit gear at the right end. A line on the
  line tone runs under it, as in the library.
- **Settings' tabs** (since 2026-12-22): Tools and About, under the top
  bar, lined up with the page's column. Text at 15 px on a line in the
  line tone: the current one white and semibold on a 3 px accent
  underline, the other muted. They stay put while the page scrolls.
- **The page,** on the page tone, a centred column up to 1120 points wide
  that scrolls. The Tools tab holds:
- **Tools,** a 20 px heading and a line saying what tools are and where
  they run:
  - the file's path in a field, with Edit tools file (solid accent, opens
    it in the default editor) and Show in Explorer. Theia reloads the file
    when it changes;
  - each tool as read: its name, its command in mono, and its problem in
    the warning tone if it has one, such as "Not found: krita isn't on PATH.
    Give its full path." A detached tool has an "Own window" pill;
  - clicking a tool shows, under it, the arguments it would get for the
    current image, each in its own box: the program as found on PATH (in
    the warning tone when it isn't), filled-in placeholders in accent, the
    rest muted; then its output path;
  - beside the list, "In a command": the placeholders and the keys a tool
    has, and a note that no shell runs the command.
- **About** (since 2026-12-22): what is running and where Theia keeps its
  files, for knowing which build this is and for bug reports. Rows as in
  the Tools list: a name in semibold, then the value with a muted note
  under it. Numbers and paths are in mono.
  - **Theia,** a 20 px heading, with Copy details at its right: the
    version, the build, the system, the display and the graphics card as
    text, ready to paste into a bug report. The folders stay out, as their
    paths hold the user's name. It says "Copied" once clicked, until
    Settings closes.
  - **Version:** the number and the commit as `git describe` gives them,
    such as "0.2.0 (b5a8315)", ending "-dirty" when the build had changes
    not yet committed. The note names the branch, or says the build was
    made without git.
  - **Build:** Release, with the day it was built; or Debug in the
    warning tone, with a warning icon and "Images load several times
    slower. cargo build --release makes the fast one."
  - **Display and graphics,** a 15 px heading over a line: Output, the
    dot and HDR or SDR as in the top bar, its note the surface (on
    Windows a 16-bit float surface in linear scRGB, on Linux a 10-bit
    surface in BT.2100 PQ); SDR white and Peak in nits, each saying where
    it comes from (Windows, KWin, or on other desktops the compositor);
    Graphics card, with its driver; and Graphics API.
  - **Graphics API** (since 2026-12-22, later that day): Vulkan or
    DirectX 12, in a row of its own, so it's plain which one runs; it
    was the start of Output's note before. Its note says what chose it
    (approved on 2026-12-22, later still, when DirectX 12 became
    Theia's API on Windows). On Windows: "Theia asks for DirectX 12 on
    Windows. Set WGPU_BACKEND to vulkan to use Vulkan." Where DirectX 12
    finds no graphics card, as in a virtual machine: "Picked by wgpu,
    Theia's graphics library. DirectX 12 found no graphics card." On
    Linux: "Picked by wgpu, Theia's graphics library." With the
    variable set: "Set by WGPU_BACKEND=vulkan.", with its value.
  - In SDR, Output's note also says why: HDR is off for the display, or
    the card gave the window no HDR surface; and Peak says it isn't used.
    A peak set in the Viewing tab is named in Peak's note, as gain maps
    and the charts use it. A card built into the processor, or a virtual
    one, says so. The Windows board's "With two cards, Theia uses the
    faster one" was left out when built: Theia doesn't look for other
    cards, which would slow its start.
  - **Data locations,** the same: Library and settings (the config
    folder), Thumbnails (the cache, with its size against its limit) and,
    since 2026-12-22, Temporary folder (see Write to a Temporary Folder
    below), each with Open folder and Copy path. Copy path also says
    "Copied". On Linux "~" stands for the home folder, as
    Dolphin writes it; Copy path copies the whole path. Open folder opens
    the nearest folder above one not made yet.
  - **The thumbnails' limit** (approved on 2027-01-02), in the Thumbnails
    row under its note: "Keep up to", then 1 GB, 5 GB, 10 GB and 20 GB as
    a segmented choice, and about how many images the chosen one holds.
    Theia starts with 1 GB, and a choice is kept in `settings.toml`. A
    number typed there gets a button of its own, in its place.
  - Over the limit, the note says that the thumbnails used longest ago go
    when Theia next starts. With a mistake in `settings.toml`, none is
    chosen, nothing is deleted, and the mistake shows under the buttons
    in the warning tone, with its line.

### Move to Recycle Bin (step 8b)

Approved on 2026-12-06, so images that didn't work out, such as tool
experiments, can go. Theia only moves them to the system's trash, from
which Explorer or Dolphin puts them back; it never deletes a file for good.
On Linux it says Trash, as Dolphin does.

- **Where:** Del, or Move to Recycle Bin (Del) in the image view's ⋯ menu
  (a bin after Mark in its top bar until 2026-12-22) and in a library
  tile's menu, where Del is for the image in the focus ring; Move to
  Recycle Bin in the marking bar, for the marked images. The compare view
  has none.
- **After a move:** the image view shows the next image, or the previous
  one at the folder's end. Moved images leave the comparison.
- **The notice,** at the bottom right, in the run notice's style with a
  muted bin: "Moved to the Recycle Bin" and the file's name, or "Moved 3
  images to the Recycle Bin". Undo puts them back where they were, and the
  image view shows the image again. "Also move the AVIF" shows when the
  image has the same name in another format, such as a capture's JXR and
  AVIF, and moves that one too. The notice stays until closed, or until
  the next move replaces it.
- **No confirmation:** Undo stands in for it. On a drive without a Recycle
  Bin, such as a network drive, the notice says the image couldn't be
  moved, and nothing is deleted. Holding Del down moves one image, not one
  after another, since Undo brings back only the last move. If a file of
  the same name is there again, Undo leaves the image in the Recycle Bin
  and the notice says why.

### Plugins (step 10b)

Approved on 2026-12-12. Theia's own conversions, SDR JPEG and Ultra HDR,
ask for their settings in a dialog in Theia, and so can a tool of the
tools file. Phase 1's step 10b says how they run. Step 10c, the same
day, made Ultra HDR Theia's own: its dialog lost the hdrshot field and
asks for what SDR JPEG does, then the gain map's quality and scale.
SDR to HDR joined them on 2026-12-19, third in the menus. Its settings
are whole numbers, the base image's quality and the gain map's quality
and scale, so its dialog is the approved one and had no mockup.

- **In the menus:** the ⋯ menu lists "SDR JPEG…", "Ultra HDR…" and
  "SDR to HDR…" first, keys 1 to 3, each with "Writes to
  conversions-sdr-jpeg\" under it; then a line, then the tools file's
  tools from key 4. A tool that asks for settings has "…" after its
  name. The library's right-click menu lists them the same way, after
  Move to Recycle Bin.
- **The dialog** opens in the middle of the window, which dims behind it
  (black at 55%), over any view. It is 480 points wide, on the page tone
  with the outline tone's border, 8 px corners and a deep shadow:
  - the plugin's or tool's name at 20 px, "From shot.jxr" under it,
    muted, and ✕ at the right;
  - for a plugin that runs a program, its path first: a field with
    Browse…, and a note saying whether the program was found, on PATH or
    at the path given. Its hint shows the one found on PATH. When none is
    found the field has a border in the warning tone and the note says to
    give the path. The Ultra HDR dialog had this for hdrshot until step
    10c; no plugin has it now;
  - a row per setting: its label, and at the right its value in a small
    field, typed or shown, with its unit; under it a slider, a 2 px track
    with an 18 px accent knob, logarithmic for the peak cap; then its
    note, muted. A typed value out of range shows in the warning tone and
    doesn't count;
  - since 2026-12-22, Write to: next to the image or the temporary
    folder (see Write to a Temporary Folder below);
  - a box on the panel tone with where it writes, "Writes to
    conversions-sdr-jpeg\", the file's name in mono, named after the
    settings, and "Already there, from an earlier run: Convert writes it
    again." when it is. For a tool, "Added to its command" and the flags
    in accent;
  - at the bottom, Copy command (plugins only: the `theia-cli` line for
    these settings, "Copied" once clicked) and Reset at the left; Cancel
    and Convert (Run for a tool, solid accent) at the right. The button is
    greyed while the tool can't run, such as its program not found, or
    when it doesn't take the image, and its tooltip says why.
- **Values** start where they were left, and are saved when the plugin
  runs. Reset goes back to the defaults, which its tooltip lists.
- **An edit to the tools file** while a tool's dialog is open can't put
  another tool in it. The dialog follows its tool by its name, and closes
  when the tool has gone (since 2026-12-23).
- **Keys:** Enter converts, Esc cancels, and ← and → move a slider with
  the focus by a step, with Shift by a big step. While the dialog shows,
  no key reaches the view under it.
- **A short window:** the settings scroll, and the buttons stay.
- **Runs** show on the run notice as a tool's do, with Stop. An SDR image
  given to SDR JPEG says "It's an SDR image already: SDR JPEG converts HDR
  images." and writes nothing, and an HDR image given to SDR to HDR says
  "It's an HDR image already: SDR to HDR converts SDR images." Since
  2026-12-28 the menus grey them on such images, so this shows only for an
  image Theia hadn't read yet.
- **New plugins:** the dialog is drawn from the plugin's page of
  settings, so a new plugin whose settings are kinds the dialog already
  has (whole numbers, and a program's path) uses it as it is, with a row
  of its own in the menus, and needs no mockup (decided 2026-12-12). A
  new kind of control, such as a choice, text or a checkbox, goes to the
  user as a mockup the first time a plugin needs it.
- **Settings:** the Tools intro names the plugins. A tool that asks lists
  them under its command, as "Asks for Scale, 1× to 4×". A line of the
  tools file that runs one of the old Python plugins says "Theia has SDR
  JPEG built in now, above your tools in the menus, so this line is left
  out. It can go." Beside the list, under "In a command", "Settings to ask
  for" explains `[[tool.setting]]` with an example.

### Write to a Temporary Folder

Approved on 2026-12-22, for trying settings. A plugin's file can go to a
temporary folder instead of next to the image, so tries don't fill the
image's folder, and Keep moves the one worth keeping next to the image.

- **Write to,** in the plugin dialog between the settings and the box
  with where it writes: "Write to" at the left, and at the right "Next
  to the image" and "Temporary folder", 26 points high in the style of
  Highlights in SDR. A muted note under them says what each is for: "For
  files to keep: a folder of its own, next to the image." or "For trying
  settings: Theia deletes files here after a week. Keep, on the notice
  when it's done, moves one next to the image."
- **Remembered** for each plugin, and each tool that asks for settings,
  in plugins.toml as `write-to`, saved with the settings when it runs.
  Next to the image is where they start.
- **The box** then says
  "Writes to Temp\Theia\Cyberpunk 2077\conversions-sdr-jpeg\": Theia's
  folder in the system's temporary folder, then the image's folder's
  name, so images of the same name from folders with different names
  don't meet, then the folder it has next to the image. On Linux that
  is /tmp/theia. The file name's tooltip has the full path. "Already
  there…" doesn't show for it. Copy command doesn't change: theia-cli
  writes next to the image.
- **Tools:** a tool's output moves the same way, keeping its folders
  under the image's folder's name. Its command gets the new path in
  `${output}` and `${output.dir}`. Some tools can't move, so both
  choices are greyed, neither picked, and the note says why:
  - one that names its own files (THEIA_RESULT) and has no `output`:
    "Enhance names its own files, so they go where its command puts
    them.";
  - one that opens in its own window: Theia doesn't wait for it, so its
    notice has no Keep;
  - one whose command doesn't use `${output}`, which wouldn't know of
    the new folder.

  A tool that asks for nothing has no dialog, and writes where its
  output says.
- **The ⋯ menu:** a row set to the temporary folder says "Writes to
  the temporary folder" under its name, and its tooltip ends "into the
  temporary folder", so the choice is never a surprise.
- **Done:** the notice's detail says "In the temporary folder: <file>",
  with the full path in its tooltip. Keep (K) comes after Compare, in
  the accent tone, with the tooltip "Move it next to the image, into
  conversions-sdr-jpeg\ (K)". It moves the file to where Next to the
  image would have written it, under the same name; a file of that name
  from an earlier run is replaced, as Convert would replace it. Then it
  reads Kept, muted, and can't be clicked, and it stays in place so the
  buttons beside it don't move. The detail says "Kept next to the image:
  conversions-sdr-jpeg\<file>", and Compare, Open and Show in Explorer
  follow the file, as do the comparison and the images being stepped
  through. K keeps the newest notice's file. If the move fails, the
  notice says why in the warning tone, and Keep can be pressed again.
  A tool that has an `output` but says it wrote other files, as the
  DLSS 5 tool writes a PNG for an SDR image, has those files kept, under
  their own names (asked for on 2026-12-22). Such a name can be another
  file's, so nothing is replaced: when it is taken, the file gets a
  number, "shot (2).png", which the detail shows. For several, the
  tooltip says "Move its 3 files next to the image". Theia closed while
  files move finishes moving them.
- **Cleaning up:** when Theia starts, it deletes the files in its
  temporary folder that are more than a week old, and the folders that
  leaves empty. A file's age counts from when it was written there, not
  from a modified time a tool copied from the image, as hdrshot does.
- **About:** Data locations has a Temporary folder row: the folder,
  with "23 files, 118 MB, from trying settings. Theia deletes the ones
  older than a week.", and Open folder and Copy path.

### Tools That Take Only Some Images

Approved on 2026-12-28. A tool can say which images it takes with an
`accepts` line in the tools file, such as `accepts = ["sdr", "hdr avif"]`;
[PLUGINS.md](../PLUGINS.md) has the rules. Theia's own plugins go by them
too: SDR JPEG and Ultra HDR are for HDR images, SDR to HDR for SDR ones.

- **In the ⋯ menu** a plugin or tool that doesn't take the image stays in
  its place, so the numbers don't move, but is greyed: its name, the line
  under it and a detached tool's arrow in the greyed tone, and its number
  in the faint one. The line says what it is for in place of where it
  writes: "Only for SDR images", "Only for HDR AVIF images", "Only for SDR
  images and HDR AVIF images". The tooltip says it in full: "This is an
  HDR JPEG XR, and Upscale takes only SDR images."
- **In the library's right-click menu** its name is greyed, with the same
  tooltip.
- **A click on a greyed row,** or its number, does nothing, and the menu
  stays open, where the row says why.
- **A tool with a problem** says "Can't run: …" as before, whatever the
  image, as the problem comes first.
- **An image Theia hasn't read yet** may not say whether it is HDR, so
  nothing is greyed for that. Where it matters to the tool, Theia reads
  the image when the tool starts, with the run notice showing meanwhile.
  If the tool doesn't take it, the notice says "Upscale didn't run" and,
  in the mono box, why, in the tooltip's words. A detached tool shows no
  notice unless it didn't run. If Theia finds out while a dialog is open,
  the dialog's button is greyed.
- **In Settings** a line under a tool's command says "Only for SDR
  images", before what it asks for. Opened on an image it doesn't take, it
  says "It doesn't take shot.jxr, an HDR JPEG XR. It would run:". Beside
  the list, `accepts` is one of a tool's keys, and "Which images it takes",
  before "Settings to ask for", explains it with three examples. A mistake
  in the line is the tool's problem, in the warning tone, such as "accepts
  has “tiff”, which isn't sdr, hdr, png, jpeg, webp, avif or jxr."

The boards don't show all of this. What a click on a greyed row does, the
dialog's greyed button and what Settings says of an opened tool were
settled when it was built.

## Keyboard and Mouse

| Input | Image view | Compare | Library |
| --- | --- | --- | --- |
| Wheel | zoom at the cursor | zoom every image | scroll |
| Ctrl+wheel | | | thumbnail size, a step per notch |
| Drag | pan | pan; the divider moves it | |
| Double-click | Fit, or 1:1 | Fit, or 1:1 | open |
| ← / → | previous, next image | in the split, the right side's previous, next candidate | move the focus ring |
| ↑ / ↓ | the previous, next version of this shot: newer, older, or by letter; in a set, its images | the previous, next set of the folder | move the focus ring a row |
| Home / End | first, last image | | first, last |
| F / 1 / + / − | Fit, 1:1, zoom in, out | same | |
| I | details | details | |
| V | fold or open the strip | same | |
| P | pin the pixel, with details open | | |
| M | mark for comparing | | mark the image in the focus ring |
| Ctrl+click | | | mark |
| Right-click | the ⋯ menu | | the tile's menu, with the tools |
| S | HDR or SDR preview; nothing on an SDR screen | same | |
| Shift+S | Highlights in SDR: Tone curve or Clip | same | |
| T | the ⋯ menu | | |
| 1 to 9 | with the ⋯ menu open: 1 to 3 Theia's plugins, 4 on the tools; nothing on a greyed one | | |
| Enter, Esc | in a plugin's dialog: convert, cancel | same | same |
| K | Keep: the newest notice's file in the temporary folder moves next to its image | same | same |
| Del | move the image to the Recycle Bin | | same, for the image in the focus ring |
| E | exposure back to 0 | same | |
| C | compare the marked images, or this image's set, or the other format or next image | | same, for the image in the focus ring |
| Ctrl+S | | Save as set | |
| D | | Difference on or off | |
| Space | | flip: the next image | |
| Shift+Space | | flip: the previous image | |
| Enter | | | open |
| Esc, mouse back | back to the library | back to where compare was opened: the image or the library | Esc clears the filter |
| F11 | full screen | full screen | |
| Ctrl+O / Ctrl+Shift+O | open an image (a visit), add a folder to the library | same | same |
| Ctrl+P | go to folder | same | same |
| Drop files | open, as a visit | add to the comparison | open, as a visit |

Esc closes a plugin's dialog, Go to folder and the ⋯ menu and leaves
full screen, and in compare it leaves flip, before it goes back. In the
library it closes Go to folder before it clears the filter. In Settings it
goes back to where Settings was opened from.

## Step 3 Builds

The look (tones, fonts, icons, painted controls), the image view with every
image view input above, and the start page with the navigation sidebar. The
details sidebar gets its three tabs, with the Pixel table, Color, File and
Viewing. The histogram, statistics and pins come in step 5, compare in step
6 and the library grid in step 7, all following this design. Step 7 also
replaces the navigation sidebar and the Back buttons with the top bar's
tabs, and merges the marks with the comparison.
