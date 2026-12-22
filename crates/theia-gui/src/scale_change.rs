//! Moving the window to a monitor with another scale, such as from a 4K
//! display at 150% to one at 100%. Windows then suggests where the window
//! should go and how big it should be, so that the cursor stays at the
//! same spot in it. winit places the window its own way instead, and
//! nudges it onto the new monitor when it isn't mostly there. In a drag
//! that pulls the window away from the cursor; Windows puts it back,
//! mostly on the old monitor, and changes the scale back. The window
//! fights the drag.
//!
//! So on Windows Theia hooks its window's messages. When the scale
//! changes, winit still takes the new scale, but its move goes where
//! Windows suggests, as Microsoft's docs ask. And when Windows asks how
//! big the window will be at the new scale, Theia answers as winit sizes
//! it, so the inside keeps its size in logical pixels.
//!
//! On Linux the compositor moves the window and Theia only draws at the
//! new scale, so there is nothing to do there.

use winit::window::Window;

/// Make scale changes put the window where Windows suggests.
#[cfg(windows)]
pub fn follow_windows(window: &Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    if !hook::install(handle.hwnd.get() as _) {
        tracing::warn!("the window couldn't be hooked, so moves across scales keep winit's place");
    }
}

#[cfg(not(windows))]
pub fn follow_windows(_window: &Window) {}

/// How much a window's frame adds to its inside, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
struct Frame {
    width: i32,
    height: i32,
}

/// The window's outer size at a new DPI that keeps its inside the same
/// size in logical pixels, as winit does: the frame at the old DPI comes
/// off, the inside scales, and the frame at the new DPI goes on.
#[cfg_attr(not(windows), allow(dead_code))]
fn scaled_size(size: (i32, i32), old: Frame, new: Frame, old_dpi: u32, new_dpi: u32) -> (i32, i32) {
    let scale = |outer: i32, old_frame: i32, new_frame: i32| {
        let inside = f64::from((outer - old_frame).max(0));
        (inside * f64::from(new_dpi) / f64::from(old_dpi)).round() as i32 + new_frame
    };
    (
        scale(size.0, old.width, new.width),
        scale(size.1, old.height, new.height),
    )
}

#[cfg(windows)]
mod hook {
    use std::cell::Cell;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
    use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, IsIconic, IsZoomed, SET_WINDOW_POS_FLAGS,
        SWP_NOMOVE, SWP_NOSIZE, WINDOWPOS, WM_DPICHANGED, WM_GETDPISCALEDSIZE, WM_NCDESTROY,
        WM_WINDOWPOSCHANGING, WS_CAPTION,
    };

    use super::{Frame, scaled_size};

    /// Names this hook among the window's hooks.
    const ID: usize = 1;

    thread_local! {
        /// Where Windows suggests the window goes, while winit handles a
        /// scale change.
        static SUGGESTED: Cell<Option<RECT>> = const { Cell::new(None) };
    }

    pub fn install(hwnd: HWND) -> bool {
        // SAFETY: the window is alive, and this thread made it, as
        // SetWindowSubclass needs.
        unsafe { SetWindowSubclass(hwnd, Some(on_message), ID, 0) != 0 }
    }

    unsafe extern "system" fn on_message(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match message {
            // Sent before WM_DPICHANGED, with the new DPI: Windows suggests
            // a window of the size given here.
            WM_GETDPISCALEDSIZE if follows(hwnd) => {
                // SAFETY: for this message lParam points to a SIZE, the
                // window's size, which the answer replaces.
                let size = unsafe { &mut *(lparam as *mut SIZE) };
                if let Some((width, height)) = size_at(hwnd, (size.cx, size.cy), wparam as u32) {
                    size.cx = width;
                    size.cy = height;
                    return 1;
                }
            }
            WM_DPICHANGED if follows(hwnd) => {
                // SAFETY: for this message lParam points to the RECT that
                // Windows suggests.
                let suggested = unsafe { *(lparam as *const RECT) };
                let outer = SUGGESTED.replace(Some(suggested));
                // winit takes the new scale and then moves the window.
                // SAFETY: the message goes on as it came.
                let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
                SUGGESTED.set(outer);
                return result;
            }
            WM_WINDOWPOSCHANGING => {
                // SAFETY: for this message lParam points to the WINDOWPOS
                // that Windows is about to apply.
                let pos = unsafe { &mut *(lparam as *mut WINDOWPOS) };
                if moves_or_sizes(pos.flags)
                    && let Some(suggested) = SUGGESTED.take()
                {
                    place(pos, suggested);
                }
            }
            WM_NCDESTROY => {
                // SAFETY: this thread set the hook on this window.
                unsafe { RemoveWindowSubclass(hwnd, Some(on_message), ID) };
            }
            _ => {}
        }
        // SAFETY: the message goes on as it came.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    /// Whether to follow Windows: not while the window is maximized,
    /// minimized or fullscreen (which has no title bar), where winit keeps
    /// the window's size.
    fn follows(hwnd: HWND) -> bool {
        // SAFETY: plain questions about a live window.
        unsafe {
            IsZoomed(hwnd) == 0
                && IsIconic(hwnd) == 0
                && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION
        }
    }

    /// The window's size at a new DPI, as winit sizes it; None if Windows
    /// can't say how big the frame is.
    fn size_at(hwnd: HWND, size: (i32, i32), new_dpi: u32) -> Option<(i32, i32)> {
        // SAFETY: plain questions about a live window.
        let (old_dpi, style, ex_style) = unsafe {
            (
                GetDpiForWindow(hwnd),
                GetWindowLongW(hwnd, GWL_STYLE) as u32,
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            )
        };
        if old_dpi == 0 || new_dpi == 0 {
            return None;
        }
        let frame = |dpi| {
            let mut rect = RECT::default();
            // SAFETY: rect is a RECT to grow by the frame; Theia's window
            // has no menu.
            let grown = unsafe { AdjustWindowRectExForDpi(&mut rect, style, 0, ex_style, dpi) };
            (grown != 0).then_some(Frame {
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
            })
        };
        let scaled = scaled_size(size, frame(old_dpi)?, frame(new_dpi)?, old_dpi, new_dpi);
        tracing::debug!(
            ?size,
            ?scaled,
            old_dpi,
            new_dpi,
            "the window's size at the new scale"
        );
        Some(scaled)
    }

    /// Whether a move changes the window's place or size, rather than only
    /// its frame or its order.
    pub(super) fn moves_or_sizes(flags: SET_WINDOW_POS_FLAGS) -> bool {
        flags & (SWP_NOMOVE | SWP_NOSIZE) != SWP_NOMOVE | SWP_NOSIZE
    }

    /// Send a move where Windows suggested.
    pub(super) fn place(pos: &mut WINDOWPOS, suggested: RECT) {
        tracing::debug!(
            winit = ?(pos.x, pos.y, pos.cx, pos.cy),
            windows = ?(
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top
            ),
            "the window goes where Windows suggests for the new scale"
        );
        pos.x = suggested.left;
        pos.y = suggested.top;
        pos.cx = suggested.right - suggested.left;
        pos.cy = suggested.bottom - suggested.top;
        pos.flags &= !(SWP_NOMOVE | SWP_NOSIZE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows 11's frame at 100% and 150%, as AdjustWindowRectExForDpi
    /// gives it for WS_OVERLAPPEDWINDOW.
    const AT_100: Frame = Frame {
        width: 16,
        height: 39,
    };
    const AT_150: Frame = Frame {
        width: 22,
        height: 56,
    };

    #[test]
    fn the_inside_scales_and_the_frame_is_swapped() {
        // 960 by 600 inside at 100% is 1440 by 900 at 150%.
        assert_eq!(
            scaled_size((976, 639), AT_100, AT_150, 96, 144),
            (1462, 956)
        );
        // And back again.
        assert_eq!(
            scaled_size((1462, 956), AT_150, AT_100, 144, 96),
            (976, 639)
        );
    }

    #[test]
    fn a_scaled_size_rounds_as_winit_does() {
        // 961 inside at 100% is 1441.5 at 150%, which winit rounds up.
        assert_eq!(
            scaled_size((977, 639), AT_100, AT_150, 96, 144).0,
            1442 + AT_150.width
        );
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW,
        WINDOWPOS, WM_DPICHANGED,
    };
    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::platform::pump_events::EventLoopExtPumpEvents;
    use winit::platform::windows::EventLoopBuilderExtWindows;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::{Window, WindowId};

    use super::hook::{moves_or_sizes, place};

    #[test]
    fn only_moves_that_place_or_size_the_window_follow() {
        assert!(moves_or_sizes(SWP_NOZORDER));
        assert!(moves_or_sizes(SWP_NOMOVE));
        assert!(moves_or_sizes(SWP_NOSIZE));
        assert!(!moves_or_sizes(SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED));
    }

    #[test]
    fn a_move_is_sent_where_windows_suggests() {
        let mut pos = WINDOWPOS {
            x: 10,
            y: 20,
            cx: 300,
            cy: 200,
            flags: SWP_NOMOVE | SWP_NOZORDER,
            ..WINDOWPOS::default()
        };
        let suggested = RECT {
            left: -500,
            top: 40,
            right: 100,
            bottom: 440,
        };
        place(&mut pos, suggested);
        assert_eq!((pos.x, pos.y, pos.cx, pos.cy), (-500, 40, 600, 400));
        assert_eq!(pos.flags, SWP_NOZORDER);
    }

    #[derive(Default)]
    struct OneWindow {
        window: Option<Window>,
    }

    impl ApplicationHandler for OneWindow {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_none() {
                let attributes = Window::default_attributes().with_visible(false);
                self.window = event_loop.create_window(attributes).ok();
            }
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }

    fn outer_rect(hwnd: HWND) -> RECT {
        let mut rect = RECT::default();
        // SAFETY: the window is alive, and rect is a RECT to fill.
        unsafe { GetWindowRect(hwnd, &mut rect) };
        rect
    }

    /// winit's own handling of WM_DPICHANGED sizes the window from the
    /// new scale; with the hook it lands where the message suggested.
    #[test]
    fn a_scale_change_lands_where_windows_suggests() {
        let Ok(mut event_loop) = EventLoop::builder().with_any_thread(true).build() else {
            eprintln!("skipped: no event loop here");
            return;
        };
        let mut app = OneWindow::default();
        event_loop.pump_app_events(Some(Duration::ZERO), &mut app);
        let Some(window) = app.window.as_ref() else {
            eprintln!("skipped: no window here");
            return;
        };
        super::follow_windows(window);
        let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
            unreachable!("a window on Windows has a Win32 handle");
        };
        let hwnd: HWND = handle.hwnd.get() as _;

        let before = outer_rect(hwnd);
        // A little bigger and moved, where winit would double the inside.
        let suggested = RECT {
            left: before.left + 40,
            top: before.top + 20,
            right: before.right + 80,
            bottom: before.bottom + 50,
        };
        // SAFETY: plain question about a live window.
        let dpi = unsafe { GetDpiForWindow(hwnd) } * 2;
        // SAFETY: WM_DPICHANGED takes the DPI twice in wParam and a RECT
        // in lParam, which outlives the call.
        unsafe {
            SendMessageW(
                hwnd,
                WM_DPICHANGED,
                (dpi | dpi << 16) as usize,
                &raw const suggested as isize,
            )
        };
        let after = outer_rect(hwnd);
        assert_eq!(
            (after.left, after.top, after.right, after.bottom),
            (
                suggested.left,
                suggested.top,
                suggested.right,
                suggested.bottom
            )
        );
        assert_eq!(window.scale_factor(), f64::from(dpi) / 96.0);

        // Let winit hand over the events it kept meanwhile.
        event_loop.pump_app_events(Some(Duration::ZERO), &mut app);
    }
}
