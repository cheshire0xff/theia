use std::sync::Arc;

use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowAttributes;

use tracing::debug;

use crate::gfx::RenderState;

const INITIAL_SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 720);

// `App` is the small object winit drives. It owns an optional RenderState
// because winit does not allow native windows to be created until `resumed`.
// `None` means the application has not reached that lifecycle stage yet.
#[derive(Default)]
pub struct App {
    state: Option<RenderState>,
}

impl ApplicationHandler for App {
    // winit calls `resumed` when the application is active and it is safe to
    // create a native window. This callback is used instead of constructing a
    // window before `run_app`, which keeps the code valid on every platform.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        // `create_window` returns a Result. `expect` unwraps the successful
        // Window value or stops with a readable message if window creation is
        // impossible. This prototype cannot continue without a window.
        let window = event_loop
            .create_window(
                WindowAttributes::default()
                    .with_title("Theia HDR Viewer - Step 2 scRGB Prototype")
                    .with_inner_size(INITIAL_SIZE),
            )
            .expect("failed to create the window");
        debug!(
            window_id = ?window.id(),
            width = window.inner_size().width,
            height = window.inner_size().height,
            scale_factor = window.scale_factor(),
            "window created"
        );

        // `Arc` provides shared ownership. RenderState and wgpu's Surface each
        // need the window handle to stay alive, so cloning the Arc lets both
        // owners refer to one native Window safely.
        let window = Arc::new(window);

        // State::new is async because adapter and device creation may wait for
        // the graphics backend. `pollster::block_on` bridges that async
        // operation into winit's synchronous lifecycle callback.
        self.state = Some(pollster::block_on(RenderState::new(window)).expect("GPU setup failed"));
    }

    // winit sends every event for every window through this callback. The ID
    // check prevents a future second window from accidentally driving the first
    // window's GPU state.
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };

        if state.window_id() != window_id {
            return;
        }

        // `matches!` tests an enum variant without moving data out of it. Close
        // handling belongs at the application layer because it controls the
        // event loop; rendering and resize handling belong to RenderState.
        if matches!(event, WindowEvent::CloseRequested) {
            debug!("close requested");
            event_loop.exit();
            return;
        }

        state.handle_window_event(&event);
    }

    // This callback runs after the current batch of events has been processed,
    // immediately before winit waits for more events. Requesting a redraw here
    // creates a continuous loop: winit later dispatches RedrawRequested to
    // `window_event`, where RenderState updates and renders one frame.
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_ref() {
            state.request_redraw();
        }
    }
}
