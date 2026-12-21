//! Bringing the window to the front when another Theia hands it a file
//! (instance.rs).
//!
//! Windows lets the window come forward, as the later Theia allowed it.
//! On Wayland a window can't take the front by itself: winit's
//! `focus_window` does nothing there. It needs the activation token that
//! the launcher, such as Dolphin, gave the later Theia, sent to the
//! compositor with `xdg_activation_v1`. Without one, as from a terminal
//! that gives none, the window asks for attention instead, and KWin
//! flashes its taskbar entry.

use winit::window::Window;

/// Bring the window to the front, with the later Theia's Wayland
/// activation token if it had one.
pub fn bring(window: &Window, token: Option<&str>) {
    #[cfg(target_os = "linux")]
    {
        if wayland::is_wayland(window) {
            let activated = token.is_some_and(|token| wayland::activate(window, token).is_some());
            if !activated {
                window
                    .request_user_attention(Some(winit::window::UserAttentionType::Informational));
            }
            return;
        }
    }
    let _ = token;
    window.focus_window();
}

#[cfg(target_os = "linux")]
mod wayland {
    use tracing::warn;
    use wayland_client::backend::{Backend, ObjectId};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_registry::WlRegistry;
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{
        self, XdgActivationV1,
    };
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };
    use winit::window::Window;

    pub fn is_wayland(window: &Window) -> bool {
        window
            .display_handle()
            .is_ok_and(|display| matches!(display.as_raw(), RawDisplayHandle::Wayland(_)))
    }

    /// Ask the compositor to bring the window forward with `token`, over
    /// winit's connection, as display_info's Wayland reader does. `None`
    /// when the compositor lacks the protocol.
    pub fn activate(window: &Window, token: &str) -> Option<()> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: the pointer is winit's open display connection, open
        // while the window is, and this ends before the call returns.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&connection).ok()?;
        let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
        // SAFETY: the pointer is the window's wl_surface, which lives as
        // long as the window.
        let surface_id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), handle.surface.as_ptr().cast()) }
                .ok()?;
        let surface = WlSurface::from_id(&connection, surface_id).ok()?;
        activation.activate(token.to_owned(), &surface);
        activation.destroy();
        if let Err(error) = connection.flush() {
            warn!(%error, "couldn't ask Wayland to bring the window forward");
            return None;
        }
        Some(())
    }

    struct State;

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(
            _state: &mut Self,
            _registry: &WlRegistry,
            _event: <WlRegistry as Proxy>::Event,
            _data: &GlobalListContents,
            _connection: &Connection,
            _queue: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<XdgActivationV1, ()> for State {
        fn event(
            _state: &mut Self,
            _activation: &XdgActivationV1,
            _event: xdg_activation_v1::Event,
            _data: &(),
            _connection: &Connection,
            _queue: &QueueHandle<Self>,
        ) {
        }
    }
}
