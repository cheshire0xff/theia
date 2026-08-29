pub mod pipeline;
pub mod swapchain;

// Re-exporting this type means another module can write `crate::gfx::SurfaceMode`
// instead of reaching through `crate::gfx::swapchain::SurfaceMode`. `pub use`
// changes the public path, while the implementation remains in swapchain.rs.
pub use swapchain::SurfaceMode;

use std::sync::Arc;
use std::time::Instant;

use egui_wgpu::wgpu;
use egui_winit::State as EguiWinitState;
use tracing::{debug, info, warn};
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::window::{Window, WindowId};

use crate::color::ColorProfile;

use self::pipeline::HdrPipeline;

const TEST_SOURCE_RGB: [f64; 3] = [1.0, 0.35, 0.1];

// RenderState owns the resources that must stay alive for the renderer. Keeping
// this state in gfx/mod.rs gives app.rs a small event-facing API while all
// rendering details remain inside the graphics module.
pub struct RenderState {
    // The Arc is shared with the Surface, which keeps the native window handle
    // valid for as long as the GPU presentation surface needs it.
    window: Arc<Window>,
    // The Instance is intentionally retained even though State does not call it
    // after startup. It is the parent graphics context used to create the
    // surface and adapter.
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface_config: wgpu::SurfaceConfiguration,
    surface_mode: SurfaceMode,
    egui_context: egui::Context,
    egui_state: EguiWinitState,
    egui_renderer: egui_wgpu::Renderer,
    hdr_pipeline: HdrPipeline,
    source_profile: ColorProfile,
    hdr_multiplier: f32,
    last_frame: Instant,
    frame_time: f32,
}

impl RenderState {
    // `Result<Self, Box<dyn Error>>` gives callers either a complete render
    // state or one common error type for surface, adapter, and device failures.
    // The `?` operator propagates each concrete error without repetitive match
    // statements; `Box<dyn Error>` erases their differing concrete types.
    pub async fn new(window: Arc<Window>) -> Result<Self, Box<dyn std::error::Error>> {
        let size = window.inner_size();

        // wgpu's hardware setup proceeds in stages:
        // Instance -> Surface -> Adapter -> Device + Queue -> Configuration.
        // The Instance loads the platform graphics backends available on this
        // machine, such as DirectX 12, Vulkan, Metal, or OpenGL.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());

        // The Surface connects a native Window to a presentable GPU texture.
        // Cloning an Arc increments its reference count; it does not duplicate
        // the operating-system window.
        let surface = instance.create_surface(window.clone())?;

        // An Adapter represents a physical or software graphics device that can
        // work with our surface. We borrow the surface here with `&surface` so
        // the request does not take ownership of it.
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await?;

        // The Device creates GPU resources and validates commands. The Queue
        // uploads data and submits command buffers. Destructuring the tuple
        // moves both owned handles into local variables.
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Theia Device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            })
            .await?;

        // This helper owns the format-selection policy. It checks the FP16
        // format and its ExtendedSrgbLinear color space together, then chooses
        // an sRGB fallback if the pair is unavailable.
        let selection = swapchain::select_surface(&surface, &adapter, size).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "the adapter reported no usable surface configuration",
            )
        })?;
        info!(
            mode = ?selection.mode,
            format = ?selection.config.format,
            color_space = ?selection.config.color_space,
            width = selection.config.width,
            height = selection.config.height,
            scale_factor = window.scale_factor(),
            "initial surface configured"
        );
        let surface_config = selection.config;
        surface.configure(&device, &surface_config);

        // egui-wgpu must use the selected surface format. This is especially
        // important for Rgba16Float: the UI draw calls must target the same FP16
        // attachment as the HDR test pipeline.
        let egui_context = egui::Context::default();
        let egui_state = Self::create_egui_state(&egui_context, &window);
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            surface_config.format,
            egui_wgpu::RendererOptions::default(),
        );

        // The test pipeline is created once for the chosen target format. Its
        // uniform is updated every frame, so changing the slider does not
        // trigger expensive pipeline creation.
        let hdr_pipeline = HdrPipeline::new(&device, surface_config.format);

        let state = Self {
            window,
            _instance: instance,
            adapter,
            surface,
            device,
            queue,
            surface_config,
            surface_mode: selection.mode,
            egui_context,
            egui_state,
            egui_renderer,
            hdr_pipeline,
            source_profile: ColorProfile::Srgb,
            hdr_multiplier: 3.0,
            last_frame: Instant::now(),
            frame_time: 0.0,
        };
        Ok(state)
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    fn create_egui_state(context: &egui::Context, window: &Window) -> EguiWinitState {
        EguiWinitState::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        )
    }

    fn recreate_format_dependent_resources(&mut self) {
        let egui_context = egui::Context::default();
        let egui_state = Self::create_egui_state(&egui_context, &self.window);
        self.egui_context = egui_context;
        self.egui_state = egui_state;
        self.egui_renderer = egui_wgpu::Renderer::new(
            &self.device,
            self.surface_config.format,
            egui_wgpu::RendererOptions::default(),
        );
        self.hdr_pipeline = HdrPipeline::new(&self.device, self.surface_config.format);
    }

    // A zero-sized surface occurs while a window is minimized. wgpu rejects
    // zero dimensions, so wait for a later nonzero resize before configuring.
    // Capability selection is repeated because a window can move between
    // monitors with different supported formats and color spaces.
    fn reconfigure_surface(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }

        let Some(selection) = swapchain::select_surface(&self.surface, &self.adapter, new_size)
        else {
            warn!(
                width = new_size.width,
                height = new_size.height,
                "no usable surface configuration for the current monitor"
            );
            return;
        };
        let next_config = selection.config;
        let previous_format = self.surface_config.format;
        let previous_color_space = self.surface_config.color_space;
        let format_changed = self.surface_config.format != next_config.format;
        let config_changed = format_changed
            || self.surface_config.color_space != next_config.color_space
            || self.surface_config.width != next_config.width
            || self.surface_config.height != next_config.height
            || self.surface_config.present_mode != next_config.present_mode
            || self.surface_config.alpha_mode != next_config.alpha_mode;

        if !config_changed {
            return;
        }

        debug!(
            old_format = ?previous_format,
            new_format = ?next_config.format,
            old_color_space = ?previous_color_space,
            new_color_space = ?next_config.color_space,
            width = next_config.width,
            height = next_config.height,
            mode = ?selection.mode,
            "surface configuration changed"
        );
        self.surface_config = next_config;
        self.surface_mode = selection.mode;
        self.surface.configure(&self.device, &self.surface_config);

        if format_changed {
            self.recreate_format_dependent_resources();
        }
    }

    // Keep frame timing separate from rendering so future image updates can be
    // added without making the event callback responsible for simulation work.
    fn update(&mut self) {
        let now = Instant::now();
        self.frame_time = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
    }

    fn draw_ui(
        ui: &mut egui::Ui,
        surface_mode: SurfaceMode,
        surface_format: wgpu::TextureFormat,
        color_space: wgpu::SurfaceColorSpace,
        window_size: PhysicalSize<u32>,
        scale_factor: f64,
        source_profile: &mut ColorProfile,
        hdr_multiplier: &mut f32,
        frame_time: f32,
    ) {
        ui.heading("Theia HDR Viewer - Step 3 Color Engine");
        ui.separator();

        let fps = if frame_time > 0.0 {
            1.0 / frame_time
        } else {
            0.0
        };
        ui.label(format!("FPS: {fps:>6.1}"));
        ui.label(format!("Frame time: {:>6.2} ms", frame_time * 1000.0));
        ui.label(format!("Surface: {}", surface_mode.label()));
        ui.label(format!("Format: {surface_format:?}"));
        ui.label(format!("Color space: {color_space:?}"));
        let logical_size = window_size.to_logical::<f64>(scale_factor);
        ui.label(format!(
            "Window: {} x {} px ({:.0} x {:.0} pt)",
            window_size.width, window_size.height, logical_size.width, logical_size.height
        ));
        ui.label(format!("Scale factor: {scale_factor:.2}"));
        egui::ComboBox::from_label("Source Color Profile")
            .selected_text(source_profile.label())
            .show_ui(ui, |ui| {
                for profile in ColorProfile::ALL {
                    ui.selectable_value(source_profile, profile, profile.label());
                }
            });

        ui.label("Source -> linear scRGB matrix:");
        for row in source_profile.matrix_to_scrgb().to_f32_rows() {
            ui.monospace(format!("[ {:+.6} {:+.6} {:+.6} ]", row[0], row[1], row[2]));
        }
        ui.add(egui::Slider::new(hdr_multiplier, 1.0..=10.0).text("HDR Multiplier"));
        let source_linear_rgb = TEST_SOURCE_RGB;
        let hdr_multiplied_rgb =
            source_linear_rgb.map(|channel| channel * f64::from(*hdr_multiplier));
        let scrgb_linear_rgb = source_profile
            .matrix_to_scrgb()
            .multiply_vector(hdr_multiplied_rgb);
        ui.separator();
        ui.label("Color pipeline (linear RGB):");
        ui.monospace(format!(
            "Source:             [{:+.6} {:+.6} {:+.6}]",
            source_linear_rgb[0], source_linear_rgb[1], source_linear_rgb[2]
        ));
        ui.monospace(format!(
            "HDR multiplied:     [{:+.6} {:+.6} {:+.6}]",
            hdr_multiplied_rgb[0], hdr_multiplied_rgb[1], hdr_multiplied_rgb[2]
        ));
        ui.monospace(format!(
            "scRGB adjusted:     [{:+.6} {:+.6} {:+.6}]",
            scrgb_linear_rgb[0], scrgb_linear_rgb[1], scrgb_linear_rgb[2]
        ));
    }

    // `CurrentSurfaceTexture` is an enum in wgpu 30. Successful variants carry
    // the owned frame; status variants explain why this frame cannot be drawn.
    pub fn render(&mut self) -> Result<(), wgpu::SurfaceStatus> {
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
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // egui consumes the input collected by egui-winit and generates this
        // frame's UI. Local copies avoid borrowing all of `self` inside the UI
        // closure while the egui context itself is borrowed.
        let raw_input = self.egui_state.take_egui_input(&self.window);
        self.egui_context
            .set_pixels_per_point(self.window.scale_factor() as f32);
        let surface_mode = self.surface_mode;
        let surface_format = self.surface_config.format;
        let color_space = self.surface_config.color_space;
        let window_size = self.window.inner_size();
        let scale_factor = self.window.scale_factor();
        let mut source_profile = self.source_profile;
        let frame_time = self.frame_time;
        let mut hdr_multiplier = self.hdr_multiplier;
        let mut full_output = self.egui_context.run_ui(raw_input, |ui| {
            egui::Window::new("Theia")
                .default_pos(egui::pos2(24.0, 24.0))
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    Self::draw_ui(
                        ui,
                        surface_mode,
                        surface_format,
                        color_space,
                        window_size,
                        scale_factor,
                        &mut source_profile,
                        &mut hdr_multiplier,
                        frame_time,
                    )
                });
        });
        self.source_profile = source_profile;
        self.hdr_multiplier = hdr_multiplier;

        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output);
        let paint_jobs = self
            .egui_context
            .tessellate(full_output.shapes, self.window.scale_factor() as f32);
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.surface_config.width, self.surface_config.height],
            pixels_per_point: self.window.scale_factor() as f32,
        };

        // The profile selection changes the matrix before this upload. The
        // pipeline keeps the same uniform buffer and only replaces its bytes.
        let color_matrix = self.source_profile.matrix_to_scrgb().to_wgsl_columns();
        self.hdr_pipeline
            .update_uniform(&self.queue, self.hdr_multiplier, color_matrix);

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

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Theia Render Encoder"),
            });
        self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );

        {
            // The render pass borrows the encoder and target view. Calling
            // `forget_lifetime` gives egui-wgpu the lifetime it requires while
            // this local scope still ensures the pass ends before finish().
            let mut render_pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Theia HDR and UI Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.02,
                                g: 0.03,
                                b: 0.05,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();

            // The fullscreen shader draws the split SDR/HDR test visual first.
            self.hdr_pipeline.render(&mut render_pass);
            // egui is rendered second so its controls remain readable above the
            // test visual and can be used to change the uniform immediately.
            self.egui_renderer
                .render(&mut render_pass, &paint_jobs, &screen_descriptor);
        }

        self.queue.submit([encoder.finish()]);
        self.queue.present(output);

        if suboptimal {
            self.reconfigure_surface(self.window.inner_size());
        }

        for texture_id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(texture_id);
        }
        // epaint debug-asserts if this bookkeeping object is dropped with
        // unapplied entries. All set/free entries were handled above.
        full_output.textures_delta.clear();

        Ok(())
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent) {
        let response = self.egui_state.on_window_event(&self.window, event);

        match event {
            WindowEvent::Resized(size) => {
                debug!(width = size.width, height = size.height, "window resized");
                self.reconfigure_surface(*size);
            }
            WindowEvent::Moved(_) => {
                self.reconfigure_surface(self.window.inner_size());
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let current_size = self.window.inner_size();
                debug!(
                    scale_factor,
                    width = current_size.width,
                    height = current_size.height,
                    "window scale factor changed"
                );
                self.reconfigure_surface(current_size);
            }
            WindowEvent::RedrawRequested if !response.consumed => {
                self.update();
                match self.render() {
                    Ok(()) => {}
                    Err(wgpu::SurfaceStatus::Lost | wgpu::SurfaceStatus::Outdated) => {
                        self.reconfigure_surface(self.window.inner_size());
                    }
                    Err(wgpu::SurfaceStatus::Timeout | wgpu::SurfaceStatus::Occluded) => {}
                    Err(wgpu::SurfaceStatus::Validation) => {
                        eprintln!("wgpu reported a surface validation error");
                    }
                    Err(wgpu::SurfaceStatus::Good | wgpu::SurfaceStatus::Suboptimal) => {}
                }
            }
            _ => {}
        }
    }
}
