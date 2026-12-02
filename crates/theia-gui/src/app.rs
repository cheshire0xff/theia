use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use egui_wgpu::wgpu;
use egui_winit::State as EguiWinitState;
use rfd::FileDialog;
use tracing::{debug, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::assets::AssetScanner;
use theia_core::color::{
    EotfType, Matrix3, Primaries, ProfilePreset, eotf_rgb, linearize_rgb,
    source_to_scrgb_matrix_for_primaries,
};
use theia_codecs::{LoadedImage, load_image_from_path};
use theia_render_wgpu::gfx::pipeline::HdrPipeline;
use theia_render_wgpu::gfx::swapchain::{self, SurfaceMode};
use theia_render_wgpu::gfx::texture::GfxTexture;

const INITIAL_SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 720);

#[derive(Clone, Copy)]
struct PixelSample {
    x: u32,
    y: u32,
    encoded_rgb: [f32; 3],
    source_linear_rgb: [f32; 3],
    linear_scrgb: [f32; 3],
    nits: [f32; 3],
}

struct RenderState {
    window: Arc<Window>,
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
    texture_bind_group_layout: wgpu::BindGroupLayout,
    hdr_pipeline: HdrPipeline,
    image_texture: GfxTexture,
    loaded_image: LoadedImage,
    local_assets: Vec<PathBuf>,
    cursor_position: Option<PhysicalPosition<f64>>,
    profile_override: Option<ProfilePreset>,
    hdr_multiplier: f32,
    last_frame: Instant,
    frame_time: f32,
}

impl RenderState {
    async fn new(
        window: Arc<Window>,
        local_assets: Vec<PathBuf>,
        initial_image: Option<LoadedImage>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await?;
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

        let selection = swapchain::select_surface(&surface, &adapter, size.width, size.height)
            .ok_or_else(|| {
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

        let egui_context = egui::Context::default();
        let egui_state = Self::create_egui_state(&egui_context, &window);
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            surface_config.format,
            egui_wgpu::RendererOptions::default(),
        );
        let texture_bind_group_layout = GfxTexture::create_bind_group_layout(&device);
        let loaded_image = initial_image.unwrap_or_else(LoadedImage::placeholder);
        let image_texture = GfxTexture::from_loaded_image(
            &device,
            &queue,
            &texture_bind_group_layout,
            &loaded_image,
        );
        let hdr_pipeline =
            HdrPipeline::new(&device, surface_config.format, &texture_bind_group_layout);

        Ok(Self {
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
            texture_bind_group_layout,
            hdr_pipeline,
            image_texture,
            loaded_image,
            local_assets,
            cursor_position: None,
            profile_override: None,
            hdr_multiplier: 3.0,
            last_frame: Instant::now(),
            frame_time: 0.0,
        })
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
        self.hdr_pipeline = HdrPipeline::new(
            &self.device,
            self.surface_config.format,
            &self.texture_bind_group_layout,
        );
    }

    fn reconfigure_surface(&mut self, new_size: PhysicalSize<u32>) {
        if new_size.width == 0 || new_size.height == 0 {
            return;
        }

        let Some(selection) = swapchain::select_surface(
            &self.surface,
            &self.adapter,
            new_size.width,
            new_size.height,
        ) else {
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
        let format_changed = previous_format != next_config.format;
        let config_changed = format_changed
            || previous_color_space != next_config.color_space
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

    fn load_image_path(&mut self, path: &Path) {
        match load_image_from_path(path) {
            Ok(image) => {
                let image_texture = GfxTexture::from_loaded_image(
                    &self.device,
                    &self.queue,
                    &self.texture_bind_group_layout,
                    &image,
                );
                info!(
                    path = %path.display(),
                    width = image.width,
                    height = image.height,
                    color = %image.color.color_description,
                    "image loaded"
                );
                self.profile_override = None;
                self.image_texture = image_texture;
                self.loaded_image = image;
            }
            Err(error) => warn!(path = %path.display(), ?error, "could not load image"),
        }
    }

    fn pixel_sample(&self) -> Option<PixelSample> {
        let position = self.cursor_position?;
        let size = self.window.inner_size();
        if size.width == 0
            || size.height == 0
            || position.x < 0.0
            || position.y < 0.0
            || position.x >= f64::from(size.width)
            || position.y >= f64::from(size.height)
        {
            return None;
        }
        let x = ((position.x / f64::from(size.width)) * f64::from(self.loaded_image.width)).floor()
            as u32;
        let y = ((position.y / f64::from(size.height)) * f64::from(self.loaded_image.height))
            .floor() as u32;
        let source = self.loaded_image.sample_source_rgb(x, y)?;
        let transfer = self
            .profile_override
            .map(ProfilePreset::transfer_function)
            .unwrap_or(self.loaded_image.color.source_transfer);
        let primaries = self
            .profile_override
            .map(ProfilePreset::definition)
            .or(self.loaded_image.color.primaries);
        let linear = if self.loaded_image.color.eotf == EotfType::LinearSrgb {
            self.loaded_image
                .color
                .transfer_lut
                .as_ref()
                .filter(|_| self.profile_override.is_none())
                .map(|lut| lut.linearize_rgb(source))
                .unwrap_or_else(|| linearize_rgb(source, transfer))
        } else {
            eotf_rgb(source, self.loaded_image.color.eotf)
        };
        let transformed = primaries
            .map(source_to_scrgb_matrix_for_primaries)
            .unwrap_or_else(Matrix3::identity)
            .multiply_vector(
                linear
                    .map(f64::from)
                    .map(|channel| channel * f64::from(self.hdr_multiplier)),
            );
        let linear_scrgb = transformed.map(|channel| channel as f32);
        Some(PixelSample {
            x,
            y,
            encoded_rgb: source,
            source_linear_rgb: linear,
            linear_scrgb,
            nits: linear_scrgb.map(|channel| channel * 80.0),
        })
    }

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
        loaded_image: &LoadedImage,
        detected_primaries: Option<Primaries>,
        local_assets: &[PathBuf],
        profile_override: &mut Option<ProfilePreset>,
        hdr_multiplier: &mut f32,
        frame_time: f32,
        pixel_sample: Option<PixelSample>,
        open_path: &mut Option<PathBuf>,
    ) {
        ui.heading("Theia HDR Image Viewer");
        ui.separator();
        if ui.button("Open image...").clicked() {
            *open_path = FileDialog::new()
                .add_filter("Images", &["png", "jpg", "jpeg", "webp", "avif"])
                .pick_file();
        }
        if !local_assets.is_empty() {
            egui::ComboBox::from_label("Local sample")
                .selected_text("Choose a test asset")
                .show_ui(ui, |ui| {
                    for path in local_assets {
                        let label = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("unnamed image");
                        if ui.selectable_label(false, label).clicked() {
                            *open_path = Some(path.clone());
                        }
                    }
                });
        }
        ui.label(format!(
            "File: {}",
            loaded_image
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_else(|| loaded_image.path.to_str().unwrap_or("placeholder"))
        ));
        ui.label(format!(
            "Image: {} x {} px, {} channels, {}-bit",
            loaded_image.width,
            loaded_image.height,
            loaded_image.channels,
            loaded_image.bit_depth.bits()
        ));
        ui.label(format!(
            "Color space (detected or assumed): {}",
            loaded_image.color.color_description
        ));
        ui.label(format!("EOTF: {}", loaded_image.color.eotf.label()));
        if let Some(cicp) = loaded_image.color.cicp {
            ui.label(format!(
                "CICP: primaries {} | transfer {} | matrix {} | {} range",
                cicp.color_primaries,
                cicp.transfer_characteristics,
                cicp.matrix_coefficients,
                if cicp.full_range { "full" } else { "limited" }
            ));
        }
        ui.label(format!(
            "ICC: {}",
            if !loaded_image.color.embedded_profile {
                "not embedded"
            } else if loaded_image.color.icc_profile_parsed {
                "parsed from XYZ/TRC tags"
            } else {
                "present, color data unavailable"
            }
        ));
        if let Some(primaries) = detected_primaries {
            ui.label("Parsed primary chromaticities:");
            ui.monospace(format!(
                "Red:   ({:.6}, {:.6})",
                primaries.red.x, primaries.red.y
            ));
            ui.monospace(format!(
                "Green: ({:.6}, {:.6})",
                primaries.green.x, primaries.green.y
            ));
            ui.monospace(format!(
                "Blue:  ({:.6}, {:.6})",
                primaries.blue.x, primaries.blue.y
            ));
            ui.monospace(format!(
                "White: ({:.6}, {:.6})",
                primaries.white.x, primaries.white.y
            ));
        } else {
            ui.label("Primary chromaticities: unavailable");
        }
        egui::ComboBox::from_label("Source Color Profile Override")
            .selected_text(
                profile_override
                    .map(ProfilePreset::label)
                    .unwrap_or("Use detected colorimetry"),
            )
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(profile_override.is_none(), "Use detected colorimetry")
                    .clicked()
                {
                    *profile_override = None;
                }
                for profile in ProfilePreset::ALL {
                    ui.selectable_value(profile_override, Some(profile), profile.label());
                }
            });

        let active_primaries = profile_override
            .map(ProfilePreset::definition)
            .or(detected_primaries);
        ui.label("Source -> linear scRGB matrix:");
        for row in active_primaries
            .map(source_to_scrgb_matrix_for_primaries)
            .unwrap_or_else(Matrix3::identity)
            .to_f32_rows()
        {
            ui.monospace(format!("[ {:+.6} {:+.6} {:+.6} ]", row[0], row[1], row[2]));
        }
        ui.label(format!(
            "Active transfer function: {}",
            if loaded_image.color.eotf == EotfType::LinearSrgb {
                profile_override
                    .map(ProfilePreset::transfer_function)
                    .unwrap_or(loaded_image.color.source_transfer)
                    .label()
            } else {
                loaded_image.color.eotf.label()
            }
        ));
        ui.add(egui::Slider::new(hdr_multiplier, 1.0..=10.0).text("HDR Multiplier"));

        let fps = if frame_time > 0.0 {
            1.0 / frame_time
        } else {
            0.0
        };
        ui.separator();
        ui.label(format!(
            "FPS: {fps:>6.1} | Frame: {:>6.2} ms",
            frame_time * 1000.0
        ));
        ui.label(format!(
            "Surface: {} | Format: {surface_format:?}",
            surface_mode.label()
        ));
        ui.label(format!("Color space: {color_space:?}"));
        let logical_size = window_size.to_logical::<f64>(scale_factor);
        ui.label(format!(
            "Window: {} x {} px ({:.0} x {:.0} pt), scale {:.2}",
            window_size.width,
            window_size.height,
            logical_size.width,
            logical_size.height,
            scale_factor
        ));

        if let Some(sample) = pixel_sample {
            ui.separator();
            ui.label(format!("Pixel ({}, {})", sample.x, sample.y));
            ui.monospace(format!(
                "Raw encoded float:   [{:+.6} {:+.6} {:+.6}]",
                sample.encoded_rgb[0], sample.encoded_rgb[1], sample.encoded_rgb[2]
            ));
            ui.monospace(format!(
                "Source linear:       [{:+.6} {:+.6} {:+.6}]",
                sample.source_linear_rgb[0],
                sample.source_linear_rgb[1],
                sample.source_linear_rgb[2]
            ));
            ui.monospace(format!(
                "Linear scRGB:        [{:+.6} {:+.6} {:+.6}]",
                sample.linear_scrgb[0], sample.linear_scrgb[1], sample.linear_scrgb[2]
            ));
            ui.monospace(format!(
                "Nits (scRGB x 80):   [{:+.2} {:+.2} {:+.2}]",
                sample.nits[0], sample.nits[1], sample.nits[2]
            ));
        } else {
            ui.label("Move the cursor over the image to inspect a pixel.");
        }
    }

    fn render(&mut self) -> Result<(), wgpu::SurfaceStatus> {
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
        let raw_input = self.egui_state.take_egui_input(&self.window);
        self.egui_context
            .set_pixels_per_point(self.window.scale_factor() as f32);

        let surface_mode = self.surface_mode;
        let surface_format = self.surface_config.format;
        let color_space = self.surface_config.color_space;
        let window_size = self.window.inner_size();
        let scale_factor = self.window.scale_factor();
        let loaded_image = &self.loaded_image;
        let detected_primaries = loaded_image.color.primaries;
        let local_assets = &self.local_assets;
        let mut profile_override = self.profile_override;
        let mut hdr_multiplier = self.hdr_multiplier;
        let frame_time = self.frame_time;
        let pixel_sample = self.pixel_sample();
        let mut open_path = None;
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
                        loaded_image,
                        detected_primaries,
                        local_assets,
                        &mut profile_override,
                        &mut hdr_multiplier,
                        frame_time,
                        pixel_sample,
                        &mut open_path,
                    );
                });
        });
        self.profile_override = profile_override;
        self.hdr_multiplier = hdr_multiplier;
        if let Some(path) = open_path {
            self.load_image_path(&path);
        }

        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output);
        let paint_jobs = self
            .egui_context
            .tessellate(full_output.shapes, self.window.scale_factor() as f32);
        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.surface_config.width, self.surface_config.height],
            pixels_per_point: self.window.scale_factor() as f32,
        };
        let active_primaries = self
            .profile_override
            .map(ProfilePreset::definition)
            .or(self.loaded_image.color.primaries);
        let color_matrix = active_primaries
            .map(source_to_scrgb_matrix_for_primaries)
            .unwrap_or_else(Matrix3::identity)
            .to_wgsl_columns();
        let active_eotf = self.loaded_image.color.eotf;
        let active_source_transfer = if active_eotf == EotfType::LinearSrgb {
            self.profile_override
                .map(ProfilePreset::transfer_function)
                .unwrap_or(self.loaded_image.color.source_transfer)
        } else {
            self.loaded_image.color.source_transfer
        };
        self.hdr_pipeline.update_uniform(
            &self.queue,
            self.hdr_multiplier,
            color_matrix,
            active_eotf.uniform_value(),
            active_source_transfer.uniform_value(),
        );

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
            let mut render_pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Theia HDR Image and UI Pass"),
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
            self.hdr_pipeline
                .render(&mut render_pass, &self.image_texture);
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
        full_output.textures_delta.clear();
        Ok(())
    }

    fn handle_window_event(&mut self, event: &WindowEvent) {
        let response = self.egui_state.on_window_event(&self.window, event);
        match event {
            WindowEvent::Resized(size) => {
                debug!(width = size.width, height = size.height, "window resized");
                self.reconfigure_surface(*size);
            }
            WindowEvent::Moved(_) => self.reconfigure_surface(self.window.inner_size()),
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
            WindowEvent::CursorMoved { position, .. } => self.cursor_position = Some(*position),
            WindowEvent::DroppedFile(path) => self.load_image_path(path),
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

#[derive(Default)]
pub struct App {
    state: Option<RenderState>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let window = event_loop
            .create_window(
                WindowAttributes::default()
                    .with_title("Theia HDR Image Viewer")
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
        let local_assets = AssetScanner::discover_local_assets(Path::new("test_assets"));
        let initial_image = local_assets.first().and_then(|path| {
            load_image_from_path(path)
                .map_err(
                    |error| warn!(path = %path.display(), ?error, "could not load initial image"),
                )
                .ok()
        });
        self.state = Some(
            pollster::block_on(RenderState::new(
                Arc::new(window),
                local_assets,
                initial_image,
            ))
            .expect("GPU setup failed"),
        );
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if state.window.id() != window_id {
            return;
        }
        if matches!(event, WindowEvent::CloseRequested) {
            debug!("close requested");
            event_loop.exit();
            return;
        }
        state.handle_window_event(&event);
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_ref() {
            state.window.request_redraw();
        }
    }
}
