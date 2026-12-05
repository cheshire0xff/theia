//! The display under the window, from a Wayland compositor's color
//! management (`wp_color_management_v1`). Theia asks for the window's
//! preferred image description: the compositor's reference white, which
//! is where SDR white lands, and the peak it targets. The compositor says
//! when that changes, such as when the window moves to another display.
//!
//! The protocol is standard; KWin, among others, offers it. Without it, or
//! outside Wayland, every reading is `None`, as before.
//!
//! The requests go over winit's own connection, on a queue of Theia's that
//! a thread of its own waits on. winit can't handle the replies: when it
//! reads only messages for other queues, it goes back to sleep without
//! waking the app. The thread wakes the app when the reading changes.
//! libwayland lets threads with their own queues share one connection.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use tracing::{debug, warn};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_feedback_v1::{
    self, WpColorManagementSurfaceFeedbackV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    self, WpColorManagerV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1::{
    self, WpImageDescriptionInfoV1,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::{
    self, WpImageDescriptionV1,
};
use winit::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::window::Window;

use super::DisplayInfo;

/// A peak this much above SDR white counts as HDR. Below it the room is
/// rounding, not headroom.
const HDR_HEADROOM: f32 = 1.1;

/// The newest protocol version Theia knows.
const VERSION: u32 = 3;

/// The compositor's color management, or `None` outside Wayland or when the
/// compositor doesn't offer it.
pub struct Reader(Option<ColorManagement>);

impl Reader {
    pub fn new(window: &Window, wake: impl Fn() + Send + 'static) -> Self {
        let reader = ColorManagement::connect(window, Box::new(wake));
        if reader.is_none() {
            debug!("no Wayland color management; the display's readings are unknown");
        }
        Self(reader)
    }

    pub fn read(&mut self, _window: &Window) -> DisplayInfo {
        self.0
            .as_ref()
            .map(|reader| *reader.shared.info.lock().expect("display reading lock"))
            .unwrap_or_default()
    }
}

pub fn accent_color() -> Option<[u8; 3]> {
    None
}

/// What the thread and the app share.
#[derive(Default)]
struct Shared {
    info: Mutex<DisplayInfo>,
    stop: AtomicBool,
}

struct ColorManagement {
    connection: Connection,
    queue: QueueHandle<State>,
    shared: Arc<Shared>,
    manager: WpColorManagerV1,
    feedback: WpColorManagementSurfaceFeedbackV1,
    thread: Option<JoinHandle<()>>,
}

impl ColorManagement {
    fn connect(window: &Window, wake: Box<dyn Fn() + Send>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: the pointer is winit's open display connection. The app
        // drops this reader with the window, before the event loop closes
        // the connection (App::exiting), and the drop stops the thread.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&connection).ok()?;
        let handle_queue = queue.handle();
        let manager: WpColorManagerV1 = globals.bind(&handle_queue, 1..=VERSION, ()).ok()?;
        // SAFETY: the pointer is the window's wl_surface, which lives as
        // long as the window, and so as long as this reader.
        let surface_id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), handle.surface.as_ptr().cast()) }
                .ok()?;
        let surface = WlSurface::from_id(&connection, surface_id).ok()?;
        let feedback = manager.get_surface_feedback(&surface, &handle_queue, ());
        feedback.get_preferred(&handle_queue, ());

        // The first reading before the window is shown: the description
        // comes back ready, Theia asks for its information, and that comes
        // back. Two round trips; a few more are allowed before giving up.
        let shared = Arc::new(Shared::default());
        let mut state = State {
            shared: Arc::clone(&shared),
            wake: None,
            reading: Reading::default(),
            read: false,
        };
        for _ in 0..4 {
            if let Err(error) = queue.roundtrip(&mut state) {
                warn!(%error, "Wayland color management failed");
                return None;
            }
            if state.read {
                break;
            }
        }

        // From now on the thread handles what the compositor sends.
        state.wake = Some(wake);
        let thread = std::thread::Builder::new()
            .name("display".to_owned())
            .spawn({
                let shared = Arc::clone(&shared);
                move || {
                    while !shared.stop.load(Ordering::Acquire) {
                        if let Err(error) = queue.blocking_dispatch(&mut state) {
                            warn!(%error, "Wayland color management failed");
                            break;
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            connection,
            queue: handle_queue,
            shared,
            manager,
            feedback,
            thread: Some(thread),
        })
    }
}

impl Drop for ColorManagement {
    /// Stop the thread before winit closes the connection: ask the
    /// compositor for a reply on Theia's queue, which wakes the thread to
    /// see the stop. Replies still on their way when the thread ends are
    /// safe: dropping the connection's backend destroys every object it
    /// made, and libwayland discards what later arrives for them. The same
    /// covers `connect` giving up halfway.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.feedback.destroy();
        self.manager.destroy();
        self.connection.display().sync(&self.queue, ());
        let _ = self.connection.flush();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    shared: Arc<Shared>,
    /// Wakes the app; `None` during the first reading, which the app reads
    /// itself.
    wake: Option<Box<dyn Fn() + Send>>,
    /// The information events of the description being read.
    reading: Reading,
    /// Whether a description has been read.
    read: bool,
}

/// One image description's information, in whole nits as the protocol
/// sends them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Reading {
    reference: Option<u32>,
    max: Option<u32>,
    target_max: Option<u32>,
    pq: bool,
}

impl Reading {
    fn info(self) -> DisplayInfo {
        let Some(reference) = self.reference.filter(|&nits| nits > 0) else {
            return DisplayInfo::default();
        };
        let reference = reference as f32;
        // With PQ the primary volume's maximum is fixed at 10000 nits, so
        // only the target says what the display reaches.
        let peak = self
            .target_max
            .or(self.max.filter(|_| !self.pq))
            .map(|nits| nits as f32);
        DisplayInfo {
            sdr_white_nits: Some(reference),
            hdr_enabled: peak.map(|peak| peak > reference * HDR_HEADROOM),
            peak_nits: peak,
        }
    }
}

/// The reply that wakes the thread to stop.
impl Dispatch<WlCallback, ()> for State {
    fn event(
        _state: &mut Self,
        _callback: &WlCallback,
        _event: <WlCallback as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
    }
}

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

impl Dispatch<WpColorManagerV1, ()> for State {
    // What the compositor supports. Theia only reads descriptions, which
    // every compositor with the protocol can give.
    fn event(
        _state: &mut Self,
        _manager: &WpColorManagerV1,
        _event: wp_color_manager_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpColorManagementSurfaceFeedbackV1, ()> for State {
    fn event(
        _state: &mut Self,
        feedback: &WpColorManagementSurfaceFeedbackV1,
        event: wp_color_management_surface_feedback_v1::Event,
        _data: &(),
        _connection: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        use wp_color_management_surface_feedback_v1::Event;
        if matches!(
            event,
            Event::PreferredChanged { .. } | Event::PreferredChanged2 { .. }
        ) {
            feedback.get_preferred(queue, ());
        }
    }
}

impl Dispatch<WpImageDescriptionV1, ()> for State {
    fn event(
        _state: &mut Self,
        description: &WpImageDescriptionV1,
        event: wp_image_description_v1::Event,
        _data: &(),
        _connection: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        use wp_image_description_v1::Event;
        match event {
            Event::Ready { .. } | Event::Ready2 { .. } => {
                description.get_information(queue, ());
                description.destroy();
            }
            Event::Failed { cause, msg } => {
                debug!(?cause, msg, "the compositor gave no image description");
                description.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WpImageDescriptionInfoV1, ()> for State {
    fn event(
        state: &mut Self,
        _info: &WpImageDescriptionInfoV1,
        event: wp_image_description_info_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        use wp_image_description_info_v1::Event;
        match event {
            Event::TfNamed { tf } => {
                state.reading.pq =
                    tf == WEnum::Value(wp_color_manager_v1::TransferFunction::St2084Pq);
            }
            Event::Luminances {
                max_lum,
                reference_lum,
                ..
            } => {
                state.reading.max = Some(max_lum);
                state.reading.reference = Some(reference_lum);
            }
            Event::TargetLuminance { max_lum, .. } => {
                state.reading.target_max = Some(max_lum);
            }
            Event::Done => {
                let reading = std::mem::take(&mut state.reading);
                let info = reading.info();
                debug!(?reading, ?info, "the compositor described the display");
                state.read = true;
                let changed = {
                    let mut shared = state.shared.info.lock().expect("display reading lock");
                    std::mem::replace(&mut *shared, info) != info
                };
                if changed && let Some(wake) = &state.wake {
                    wake();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// KWin's readings for three displays, on 2026-12-05.
    #[test]
    fn headroom_above_reference_white_is_hdr() {
        let hdr = Reading {
            reference: Some(81),
            max: Some(500),
            target_max: Some(500),
            pq: false,
        };
        assert_eq!(
            hdr.info(),
            DisplayInfo {
                sdr_white_nits: Some(81.0),
                hdr_enabled: Some(true),
                peak_nits: Some(500.0),
            }
        );
        // An SDR display at half brightness: KWin keeps the rest as room.
        let dimmed = Reading {
            reference: Some(102),
            max: Some(200),
            target_max: Some(200),
            pq: false,
        };
        assert_eq!(dimmed.info().hdr_enabled, Some(true));
        let sdr = Reading {
            reference: Some(200),
            max: Some(200),
            target_max: Some(200),
            pq: false,
        };
        assert_eq!(sdr.info().hdr_enabled, Some(false));
    }

    #[test]
    fn pq_maximum_is_not_the_peak() {
        let reading = Reading {
            reference: Some(203),
            max: Some(10_000),
            target_max: None,
            pq: true,
        };
        assert_eq!(reading.info().peak_nits, None);
        assert_eq!(reading.info().hdr_enabled, None);
    }

    #[test]
    fn no_reference_white_is_no_reading() {
        assert_eq!(Reading::default().info(), DisplayInfo::default());
    }
}
