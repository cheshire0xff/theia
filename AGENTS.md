# Notes for Agents

Theia is an HDR image viewer for PC game screenshots, written in Rust with
wgpu and egui, for Windows and Linux. It is a prototype. Its first phase
was done on 2026-12-12, and the next has no plan yet.
The README says what it does; this file says how to work on it.

## Start Here

- [requirements.md](requirements.md): the FR- and NFR- numbers that code
  comments, docs and commits cite. Its Known Gaps section lists what
  phase 1 left for later.
- [docs/PHASE1.md](docs/PHASE1.md): the record of phase 1. Each step says
  what was built and the choices made along the way; code comments cite
  its steps by number. It is no longer updated.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): the crates, what each may
  depend on, the threads and the caches.
- [docs/design/README.md](docs/design/README.md): how the UI looks and
  behaves, as the user approved it.
- [docs/PLUGINS.md](docs/PLUGINS.md): writing a plugin, and how a tool
  tells Theia which files it wrote.
- [docs/COLOR_ENGINE.md](docs/COLOR_ENGINE.md),
  [docs/HDR_AND_SDR.md](docs/HDR_AND_SDR.md) and
  [docs/GPU_MEMORY.md](docs/GPU_MEMORY.md): color math, HDR output and
  memory.

Code and tests win when a doc disagrees with them; fix the doc.

## Layout

- `crates/theia-core`: color math and the CPU reference. No image, GPU,
  windowing or UI crates.
- `crates/theia-codecs`: decoding every format into one image model.
- `crates/theia-render-wgpu`: the surface and the HDR image pipeline. No
  windowing or UI crates.
- `crates/theia-plugins`: Theia's plugins, such as the SDR JPEG: each a
  settings page and a conversion. No GPU, windowing or UI crates; see
  docs/PLUGINS.md.
- `crates/theia-sets`: a folder's sets, the images kept together for
  comparing, in one file beside them. It uses none of the other crates.
- `crates/theia-gui`: the viewer, the only crate that uses winit and egui.
- `crates/theia-cli`: the inspector, batches with the plugins, and a
  folder's sets for agents and scripts. It never depends on the GPU or GUI
  crates, so it runs without a display.
- `test_assets/`: the images the tests read.
- `scripts/`: helper scripts.
- `docs/design/mockups/`: the sources of the "Theia UI mockups" design
  canvas (`.dc.html`). They need the canvas's runtime to render.

## Checks

Before calling work done, run what CI runs. CI fails on any warning.

```sh
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace
```

- After adding a dependency, run `cargo deny check licenses`. Only
  permissive licenses are allowed (MIT, Apache-2.0, BSD, zlib and the
  like). GPL, AGPL and MPL are not.
- After changing platform-specific code (`#[cfg(windows)]` and the like),
  also run
  `cargo clippy -p theia-gui --all-targets --target x86_64-unknown-linux-gnu`.
  The Linux tests run in CI. WSL on the development machine has no Rust
  toolchain yet.
- GPU tests skip themselves when there is no GPU adapter.
- The tests never start Theia itself. CI does, with
  `scripts/window_check.py`: it opens the real window out of sight, opens
  most features by their keys and closes it. It fails on a crash, a hang or a
  logged warning. Leave it to CI unless the user asks for it. A new feature
  with a key gets a line in its `KEYS`.
- Views are tested headlessly: tests drive `views::show` with
  `Frame::test` and egui input events (see the tests in
  `crates/theia-gui/src/views/`).

## Screenshots

- To check a layout, use the headless screenshots. They draw the UI in
  SDR, into `target/screenshots/`:
  `cargo test -p theia-gui --release screenshots:: -- --ignored --skip readme_screenshots`.
  Leaving out `--skip readme_screenshots` also rewrites the README's
  images in `docs/screenshots/` (`python scripts/readme_screenshots.py`
  fetches their samples first).
- Screen captures of HDR output mislead. With Windows in HDR, Print
  Screen, the Snipping Tool and GDI captures (BitBlt, .NET's
  `CopyFromScreen`) show Theia's window wrongly, while other windows and
  title bars come out right. A capture can show a seam or a tone that
  isn't on screen. On 2026-12-05 the page tone, #0b0b0b, came out as
  #131313 under a title bar of the same tone that came out right. Captures
  made with the NVIDIA app match the screen. On KDE, Spectacle renders
  into SDR and tone-maps windows that declare HDR content, so Theia's
  white comes out at about half while other windows' white is right.
  To know what the screen shows, ask the user; don't judge tones from
  a capture.

## Platforms

- Development happens on Windows. The user also runs Theia on Linux, in a
  Wayland session of KDE Plasma. A problem that only shows on Linux counts
  as much as one on Windows.
- When a feature borrows a Windows habit, such as paths, the quotes
  Explorer adds, keys or the title bar, check what the KDE side does
  (Dolphin, Konsole, KWin). On Linux KWin draws the title bar, so the app
  can't color it.

## UI Work

- The design README is the approved design. A new screen, or a layout
  change it doesn't cover, goes to the user as a mockup first. Once
  approved, record it, with the date, in the design README and the
  mockups.
- Every feature gets a control on screen; a shortcut alone isn't enough.
  Show the shortcut on the control or in its tooltip.
- The UI is dark only. The look follows the user's wallpaper_py app: flat
  filled controls and underlined tabs on a near-black page.

## Writing

- Docs, comments, UI text and commit messages are in plain English: short
  sentences and everyday words. Say what something does and why.
- When work lands, update ARCHITECTURE.md and the design README where
  they change, and requirements.md's Known Gaps when one closes or opens.
  Write dates as YYYY-MM-DD.
- Helper scripts are in Python, using the standard library where
  possible, so they run on Windows and Linux. The exception is
  `docs/research/scripts/jxr_dump_wic.ps1`, which drives Windows' own WIC
  decoder.

## Commits

- Commit only when the user asks, and never on `main`: the CI pipeline
  blocks pushes to it. Commit on a new branch, push it, open a pull
  request and merge it once CI passes.
- The subject is one sentence, ending with a full stop, saying what
  changed for the user: "Compare goes back to where it was opened from."
- The body says what changed and why, in prose wrapped at 72 columns. A
  last paragraph starting "Docs:" lists the doc changes. A Co-Authored-By
  trailer names the agent.

## Showing Images to the User

For a side-by-side check, put the images in their own folder, in groups
that sort together: `NNa <variant>`, `NNb <variant>`, `NNc <original>`,
with a short scene label and the setting in each name, such as
`02a tlou2 Ultra HDR white203.jpg`. Put the reference last in each group,
and use hard links for repeated originals. The user flips through them
with the arrow keys in Windows Photos or Light Matter, and Light Matter
can't open JPEG XR.
