//! The window's title bar on the page tone, so it and the top bar read as
//! one band. Windows 11 only: Windows 10 keeps its own color, and on Linux
//! the desktop draws the title bar in its color scheme.

use egui::Color32;
use winit::window::Window;

/// Color the title bar. Where that can't be done, it stays as it was.
#[cfg(windows)]
pub fn tint(window: &Window, color: Color32) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let colorref = colorref(color);
    // SAFETY: the window is alive while `window` is borrowed, and the value
    // is a COLORREF of the size given.
    let result = unsafe {
        DwmSetWindowAttribute(
            handle.hwnd.get() as _,
            DWMWA_CAPTION_COLOR as u32,
            (&raw const colorref).cast(),
            size_of::<u32>() as u32,
        )
    };
    if result < 0 {
        tracing::debug!(result, "the title bar keeps its color (before Windows 11)");
    }
}

#[cfg(not(windows))]
pub fn tint(_window: &Window, _color: Color32) {}

/// A color as Windows' COLORREF, 0x00BBGGRR.
#[cfg_attr(not(windows), allow(dead_code))]
fn colorref(color: Color32) -> u32 {
    let [r, g, b, _] = color.to_array();
    u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_puts_red_lowest() {
        assert_eq!(colorref(Color32::from_rgb(0x12, 0x34, 0x56)), 0x0056_3412);
    }
}
