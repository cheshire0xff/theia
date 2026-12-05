//! The app's icon on the window: Peak pixel, one pixel past SDR white
//! (assets/app-icon/README.md). Kept as straight RGBA, so nothing is decoded
//! at start.

use winit::window::{Icon, WindowAttributes};

/// The hand-tuned 32 px icon, for Windows' title bar (`ICON_SMALL`).
#[cfg_attr(not(windows), allow(dead_code))]
const SMALL: (&[u8], u32) = (include_bytes!("../assets/app-icon/theia-32.rgba"), 32);
/// 64 px, for Windows' taskbar and Alt+Tab (`ICON_BIG`), and for X11.
const LARGE: (&[u8], u32) = (include_bytes!("../assets/app-icon/theia-64.rgba"), 64);

fn icon((rgba, size): (&[u8], u32)) -> Option<Icon> {
    Icon::from_rgba(rgba.to_vec(), size, size).ok()
}

/// The attributes with the app's icon. Wayland and macOS ignore it: there the
/// desktop file or the app bundle names the icon.
#[cfg(windows)]
pub fn with_icon(attributes: WindowAttributes) -> WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    attributes
        .with_window_icon(icon(SMALL))
        .with_taskbar_icon(icon(LARGE))
}

/// The attributes with the app's icon. Wayland and macOS ignore it: there the
/// desktop file or the app bundle names the icon.
#[cfg(not(windows))]
pub fn with_icon(attributes: WindowAttributes) -> WindowAttributes {
    attributes.with_window_icon(icon(LARGE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_whole() {
        for (rgba, size) in [SMALL, LARGE] {
            assert_eq!(rgba.len(), (size * size * 4) as usize);
            assert!(icon((rgba, size)).is_some());
        }
    }
}
