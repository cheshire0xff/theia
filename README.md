# Theia

Theia is a Rust/wgpu/egui HDR image viewer prototype.

## Known limitation: mixed-DPI window dragging on Windows

Moving the window between monitors with different scale factors can make the
native window grow or shrink, and rapid dragging can also cause the title-bar
position to drift away from the mouse cursor. This is a known issue in the
Windows backend of `winit`, not an egui rendering issue.

The project currently resolves `winit 0.30.13` through both the direct
`winit` dependency and `egui-winit 0.36.1`. On Windows 11 24H2, `winit
0.30.13` can mishandle `WM_DPICHANGED` while a window is being dragged across
mixed-DPI monitors. Its DPI adjustment logic can reprocess a rectangle that
Windows has already adjusted, causing repeated scale-factor changes and
cumulative resizing.

This is tracked upstream:

- [winit #4041: unexpected resize between mixed-DPI monitors](https://github.com/rust-windowing/winit/issues/4041)
- [winit #4600: mixed-DPI drag still grows windows in 0.30.13](https://github.com/rust-windowing/winit/issues/4600)
- [winit PR #4341: prevent incorrect resizing and shifting](https://github.com/rust-windowing/winit/pull/4341)

The upstream fix is present in the winit `0.31.0-beta.2` line and current
upstream code, but is not included in the released `0.30.13` line used by this
prototype. There is no application-level resize correction enabled here beyond
normal `ScaleFactorChanged` and `Resized` handling, because correcting the
native window after the event can itself break cursor alignment.

Until a compatible stable winit release is available, treat mixed-DPI
cross-monitor dragging as a known platform limitation. The HDR surface can
still renegotiate between SDR and scRGB modes when the monitor changes.

For diagnostics, run:

```powershell
cargo run -p theia-gui -- --debug
```
