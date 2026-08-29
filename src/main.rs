// `Arc` is an atomically reference-counted smart pointer. It lets the window
// and the wgpu surface share ownership of the same `Window` without copying
// the operating-system window itself.
use std::sync::Arc;
// `Instant` is a monotonic clock, which is appropriate for measuring elapsed
// time because it is not affected if the system clock is adjusted.
use std::time::Instant;

// `egui-wgpu` re-exports the exact wgpu version that its renderer uses. Using
// this re-export keeps all wgpu types in this file from accidentally coming
// from a different incompatible wgpu version.
use egui_wgpu::wgpu;
// Give the fairly long egui-winit type a local name that explains its role.
use egui_winit::State as EguiWinitState;
// `ApplicationHandler` is winit's callback interface. The event loop calls
// these methods when the application is ready, when a window gets an event,
// and when it is about to wait for more operating-system events.
use winit::application::ApplicationHandler;
// `PhysicalSize<u32>` stores pixel dimensions. The `u32` is the type of both
// the width and height, and is suitable for GPU texture dimensions.
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes};

// A `const` is known at compile time and can be used wherever a fixed value is
// needed. This is the initial client-area size before the first resize event.
const INITIAL_SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 720);

struct State {
    // `Arc<Window>` means this struct owns one reference to the window while
    // the surface owns another. Cloning an `Arc` only increments its reference
    // count; it does not duplicate the native window.
    window: Arc<Window>,
    // The underscore says this field is intentionally not read directly.
    // Keeping the Instance alive for the lifetime of the State is useful for
    // the resources it created, especially the surface.
    _instance: wgpu::Instance,
    // The `'static` lifetime is possible here because the surface was created
    // from an `Arc<Window>`, which owns the window handle independently of a
    // temporary borrow. The surface must remain alive while presenting frames.
    surface: wgpu::Surface<'static>,
    // The Device owns the logical connection to the selected graphics adapter.
    // It creates GPU resources and validates commands sent to the GPU.
    device: wgpu::Device,
    // The Queue submits command buffers and uploads data to the GPU. A device
    // and queue are returned together because they are used as a pair.
    queue: wgpu::Queue,
    // This is the CPU-side description of the swap chain/surface: its size,
    // pixel format, presentation mode, and allowed usage.
    surface_config: wgpu::SurfaceConfiguration,
    // egui stores its immediate-mode UI state in this context. Each frame we
    // give it input, describe the controls, and receive drawing output.
    egui_context: egui::Context,
    // egui-winit translates winit events into egui input and sends platform
    // commands such as cursor changes back to the operating system.
    egui_state: EguiWinitState,
    // This renderer converts egui's paint jobs into wgpu draw calls.
    egui_renderer: egui_wgpu::Renderer,
    // This value is changed by the egui slider and then used by the clear pass.
    clear_color_red: f32,
    // The timestamp from the previous rendered frame.
    last_frame: Instant,
    // Elapsed time between the two most recent rendered frames, in seconds.
    frame_time: f32,
}

impl State {
    // GPU setup is asynchronous because asking the operating system for a
    // graphics adapter and creating a device can take time. `async fn` returns
    // a future, and `pollster::block_on` in `resumed` waits for that future.
    //
    // `Result<T, E>` represents either success (`Ok(T)`) or failure (`Err(E)`).
    // `Box<dyn Error>` is a convenient beginner-friendly error type here: it
    // can hold different concrete errors from wgpu and window creation. The
    // `?` operator below returns early when any of those operations fails.
    async fn new(window: Arc<Window>) -> Result<Self, Box<dyn std::error::Error>> {
        // Window size is copied into this local value. `PhysicalSize<u32>` is a
        // small value type, so this does not move the window out of its Arc.
        let size = window.inner_size();

        // The wgpu setup chain is:
        // Instance -> Surface/Adapter -> Device + Queue -> Configuration.
        // The Instance is the entry point to the graphics API and chooses which
        // platform backends, such as DirectX 12, Vulkan, or Metal, are used.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());

        // A Surface connects wgpu to the native window's presentation area.
        // `window.clone()` clones the Arc, so the surface can keep its window
        // handle alive while `State` also uses the same window for events.
        let surface = instance.create_surface(window.clone())?;

        // An Adapter is a physical or software graphics device chosen by wgpu.
        // `compatible_surface` asks for an adapter that can present to our
        // window. HighPerformance prefers the dedicated GPU when available.
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await?;

        // The Device is the logical GPU connection used to create resources;
        // the Queue is the submission channel used to execute GPU commands.
        // Destructuring with `(device, queue)` moves both returned values into
        // separate local variables without making unnecessary copies.
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                // No optional features are needed by this first clear pass.
                label: Some("Theia Device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            })
            .await?;

        // A surface reports what the current window system supports. We borrow
        // the capabilities with `&adapter`; borrowing lets this query use the
        // adapter without taking ownership of it.
        let surface_capabilities = surface.get_capabilities(&adapter);
        // `.iter()` borrows each format, `.copied()` turns the borrowed format
        // into a value, and `.find(...)` picks the first sRGB-compatible one.
        // The fallback uses the first advertised format if no sRGB format is
        // available. Surface capabilities are expected to contain at least one
        // format for a compatible adapter, which is why indexing is acceptable
        // for this prototype.
        let surface_format = surface_capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .unwrap_or(surface_capabilities.formats[0]);
        // AutoVsync is preferred because it avoids presenting frames faster
        // than the monitor can display them. The fallback handles platforms
        // that advertise a different set of presentation modes.
        let present_mode = surface_capabilities
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::AutoVsync)
            .unwrap_or(surface_capabilities.present_modes[0]);
        let alpha_mode = surface_capabilities.alpha_modes[0];

        // SurfaceConfiguration tells wgpu exactly how the window's drawable
        // textures should be created. `RENDER_ATTACHMENT` means a render pass
        // is allowed to write into them. `Auto` preserves normal SDR behavior
        // for Step 1 and leaves the format/color-space decision isolated for a
        // future scRGB configuration.
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        };
        // Configuration must happen before `get_current_texture` can acquire a
        // frame. Calling it here creates the initial swap chain.
        surface.configure(&device, &surface_config);

        // egui's Context owns UI state, such as widget positions and the text
        // input focus. It is cloned into the winit integration because both
        // parts of the integration need to refer to the same context.
        let egui_context = egui::Context::default();
        let egui_state = EguiWinitState::new(
            egui_context.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        // The renderer must target exactly the same format as the surface view
        // that it will draw into. RendererOptions is empty for this prototype.
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            surface_config.format,
            egui_wgpu::RendererOptions::default(),
        );

        Ok(Self {
            window,
            _instance: instance,
            surface,
            device,
            queue,
            surface_config,
            egui_context,
            egui_state,
            egui_renderer,
            clear_color_red: 0.08,
            last_frame: Instant::now(),
            frame_time: 0.0,
        })
    }

    // `&mut self` is a mutable borrow: this method may change State, but the
    // caller retains ownership of the State itself. Resize is called by the
    // event handler whenever winit reports a new physical window size.
    fn resize(&mut self, new_size: PhysicalSize<u32>) {
        // A minimized window can report zero width or height. wgpu rejects a
        // zero-sized surface, so keep the previous valid configuration until
        // the window becomes visible again.
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }

        // Mutating the fields through `&mut self` updates our CPU-side copy.
        self.surface_config.width = new_size.width;
        self.surface_config.height = new_size.height;
        // Reconfigure the surface so its next frame has the new dimensions.
        self.surface.configure(&self.device, &self.surface_config);
    }

    // Per-frame simulation/update work belongs here. Keeping it separate from
    // render makes it easier to add image state or animation later.
    fn update(&mut self) {
        let now = Instant::now();
        // `duration_since` subtracts two monotonic timestamps. `as_secs_f32`
        // converts the result into the seconds used by the FPS calculation.
        self.frame_time = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
    }

    // This helper receives a mutable borrow of egui's UI builder and a mutable
    // borrow of the slider value. A reference lets the slider write its new
    // value directly into the caller's variable without taking ownership of it.
    fn draw_ui(ui: &mut egui::Ui, clear_color_red: &mut f32, frame_time: f32) {
        ui.heading("Theia HDR Viewer - Step 1 Prototype");
        ui.separator();

        // Pattern matching with `if` chooses a sensible value for the first
        // frame, before a nonzero time interval has been measured.
        let fps = if frame_time > 0.0 {
            1.0 / frame_time
        } else {
            0.0
        };
        ui.label(format!("FPS: {fps:>6.1}"));
        ui.label(format!("Frame time: {:>6.2} ms", frame_time * 1000.0));
        ui.add(egui::Slider::new(clear_color_red, 0.0..=1.0).text("Clear Color Red"));
    }

    // `render` reports surface acquisition problems as a `SurfaceStatus`.
    // Unlike older wgpu versions, wgpu 30 returns a `CurrentSurfaceTexture`
    // enum instead of a conventional `Result` from `get_current_texture`.
    fn render(&mut self) -> Result<(), wgpu::SurfaceStatus> {
        // `match` must account for every enum variant. Successful variants own
        // a SurfaceTexture; error-like variants return a status immediately.
        // Ownership matters here: the texture must stay alive until it is
        // presented or dropped after the GPU work is submitted.
        let (output, suboptimal) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(output) => (output, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(output) => (output, true),
            wgpu::CurrentSurfaceTexture::Timeout => return Err(wgpu::SurfaceStatus::Timeout),
            wgpu::CurrentSurfaceTexture::Occluded => return Err(wgpu::SurfaceStatus::Occluded),
            wgpu::CurrentSurfaceTexture::Outdated => return Err(wgpu::SurfaceStatus::Outdated),
            wgpu::CurrentSurfaceTexture::Lost => return Err(wgpu::SurfaceStatus::Lost),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(wgpu::SurfaceStatus::Validation);
            }
        };
        // A texture is the GPU image itself. A view is a description of how the
        // render pass accesses that image, similar to borrowing a particular
        // interface to an owned resource.
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // egui-winit takes the queued winit input for this frame. The returned
        // RawInput is moved into egui's immediate-mode pass below.
        let raw_input = self.egui_state.take_egui_input(&self.window);
        self.egui_context
            .set_pixels_per_point(self.window.scale_factor() as f32);
        // Keep the slider value in a local variable so the egui closure can
        // mutate it while the egui context is borrowed. Copying an `f32` is
        // inexpensive; the updated value is written back after the closure.
        let mut clear_color_red = self.clear_color_red;
        // `run_ui` calls the closure once for this frame. The closure receives
        // `&mut Ui`, so UI widgets borrow and modify local state rather than
        // owning it. `mut full_output` is needed because its texture deltas are
        // explicitly cleared after egui-wgpu has applied them.
        let mut full_output = self.egui_context.run_ui(raw_input, |ui| {
            egui::Window::new("Theia")
                .default_pos(egui::pos2(24.0, 24.0))
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    Self::draw_ui(ui, &mut clear_color_red, self.frame_time)
                });
        });
        self.clear_color_red = clear_color_red;

        // Platform output is consumed by the winit integration. Moving one
        // field out of a struct is allowed as long as the remaining fields are
        // used independently; the other FullOutput fields are handled below.
        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output);
        // egui produces high-level shapes. Tessellation turns them into GPU
        // paint jobs containing clipped triangles and mesh data.
        let paint_jobs = self
            .egui_context
            .tessellate(full_output.shapes, self.window.scale_factor() as f32);
        // This descriptor converts logical egui points into physical pixels so
        // the UI remains correctly sized on high-DPI displays.
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.surface_config.width, self.surface_config.height],
            pixels_per_point: self.window.scale_factor() as f32,
        };

        // egui can update a texture in one or more pieces. The nested loop is
        // why `textures_delta.set` is iterated twice: the outer item is a
        // texture ID, and the inner collection contains its ImageDelta values.
        // The `&` borrows the deltas because egui-wgpu only needs to read them.
        for (texture_id, image_deltas) in &full_output.textures_delta.set {
            for image_delta in image_deltas {
                self.egui_renderer.update_texture(
                    &self.device,
                    &self.queue,
                    *texture_id,
                    image_delta,
                );
            }
        }

        // A command encoder records GPU commands on the CPU. Nothing runs on
        // the GPU until the finished command buffer is submitted to the Queue.
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Theia Render Encoder"),
            });
        // Upload egui's vertex/index buffers and prepare any user textures
        // needed by the paint jobs. This may add copy commands to the encoder.
        self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );

        {
            // The scope is deliberate: the render pass borrows the encoder and
            // the surface view. Both borrows must end before `encoder.finish()`
            // can take ownership of the recorded commands.
            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Theia Clear and UI Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // Clearing is the entire Step 1 scene. The UI is drawn
                        // on top of this color in the same render pass.
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(self.clear_color_red),
                            g: 0.03,
                            b: 0.07,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // egui-wgpu's callback API requires a 'static render-pass lifetime.
            // `forget_lifetime` removes only the Rust lifetime marker; the pass
            // is still kept inside this scope and is not used after the encoder
            // scope ends.
            self.egui_renderer.render(
                &mut render_pass.forget_lifetime(),
                &paint_jobs,
                &screen_descriptor,
            );
        }

        // Finish turns the mutable encoder into an owned command buffer, then
        // submit sends it to the GPU. `present` hands the acquired surface
        // texture back to the window system for display.
        self.queue.submit([encoder.finish()]);
        self.queue.present(output);

        // A suboptimal frame is usable, but its surface no longer perfectly
        // matches the window. Reconfigure only after presenting, because the
        // SurfaceTexture must not still be alive when configure is called.
        if suboptimal {
            self.resize(self.window.inner_size());
        }

        // Textures that egui no longer needs can be released from the renderer.
        for texture_id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(texture_id);
        }
        // epaint asserts in debug builds if a TexturesDelta is dropped while it
        // still contains entries. We have applied every set/free entry above,
        // so clear the bookkeeping before FullOutput is dropped.
        full_output.textures_delta.clear();

        Ok(())
    }

    // Return `true` here would ask the outer application to exit. The current
    // prototype handles shutdown directly for CloseRequested, so this method
    // returns false after processing the event-specific work.
    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        // Passing a borrowed event (`&event`) lets egui inspect it without
        // taking ownership. `response.consumed` indicates that a widget used
        // the input, such as a keyboard event while a text field is focused.
        let response = self.egui_state.on_window_event(&self.window, event);

        match event {
            // Resize is an application lifecycle event, so handle it even if
            // egui happened to inspect or consume the same winit event.
            WindowEvent::Resized(size) => self.resize(*size),
            // A redraw is requested by about_to_wait below. Avoid rendering if
            // egui consumed this event, and update frame timing immediately
            // before recording the frame's commands.
            WindowEvent::RedrawRequested if !response.consumed => {
                self.update();
                match self.render() {
                    Ok(()) => {}
                    // These statuses mean the swap chain needs a fresh size or
                    // configuration before another frame can be acquired.
                    Err(wgpu::SurfaceStatus::Lost | wgpu::SurfaceStatus::Outdated) => {
                        self.resize(self.window.inner_size());
                    }
                    // A timeout or occluded window is temporary; skip this
                    // frame and allow the event loop to try again later.
                    Err(wgpu::SurfaceStatus::Timeout | wgpu::SurfaceStatus::Occluded) => {}
                    // Validation should be investigated during development,
                    // but skipping the frame keeps this prototype alive.
                    Err(wgpu::SurfaceStatus::Validation) => {}
                    Err(wgpu::SurfaceStatus::Good | wgpu::SurfaceStatus::Suboptimal) => {}
                }
            }
            _ => {}
        }

        false
    }
}

// `Option<State>` represents either "GPU state has not been created yet"
// (`None`) or an owned State (`Some`). winit may call `resumed` more than once
// over an application's lifetime, so this avoids creating duplicate windows
// and GPU resources.
#[derive(Default)]
struct App {
    state: Option<State>,
}

impl ApplicationHandler for App {
    // winit calls `resumed` when it is legal to create native windows. Creating
    // the window here, rather than before `run_app`, follows winit's lifecycle
    // rules and works across platforms.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        // `ActiveEventLoop` is the event-loop handle supplied during a callback.
        // `create_window` returns a Result, and `expect` unwraps the success
        // value or deliberately panics with a useful message on fatal startup
        // failure. There is no meaningful viewer state without a window.
        let window = event_loop
            .create_window(
                WindowAttributes::default()
                    .with_title("Theia HDR Viewer - Step 1 Prototype")
                    .with_inner_size(INITIAL_SIZE),
            )
            .expect("failed to create the window");
        let window = Arc::new(window);
        // `block_on` bridges async GPU setup into this synchronous callback.
        // It waits for State::new to finish and `expect` treats GPU setup failure
        // as fatal for this first prototype.
        self.state = Some(pollster::block_on(State::new(window)).expect("GPU setup failed"));
    }

    // Every native window event is dispatched here by winit. `window_id` is
    // checked because one application can own multiple windows; this prototype
    // only responds to the window stored in State.
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        // `as_mut()` borrows the State inside the Option mutably without moving
        // it out. The `let ... else` pattern returns early for `None`, keeping
        // the rest of this callback free of nested indentation.
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if state.window.id() != window_id {
            return;
        }

        // `matches!` checks a pattern without extracting a value. CloseRequested
        // is handled here even if egui would consume some other input event;
        // otherwise State gets the event for resize and redraw processing.
        if matches!(event, WindowEvent::CloseRequested) || state.handle_window_event(&event) {
            event_loop.exit();
        }
    }

    // This callback runs after pending events have been processed and just
    // before winit waits. Requesting a redraw here creates a continuous render
    // loop: winit later sends RedrawRequested back through window_event.
    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_ref() {
            state.window.request_redraw();
        }
    }
}

// `main` returns a Result so the `?` operator can propagate failures from
// creating and running the event loop instead of manually matching each one.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::new()?;
    let mut app = App::default();
    // `run_app` takes a mutable borrow of app for the duration of the event
    // loop. The loop owns control flow; this call normally runs until exit().
    event_loop.run_app(&mut app)?;

    Ok(())
}
