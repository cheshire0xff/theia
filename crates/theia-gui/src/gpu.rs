//! The window's GPU state: the surface and a renderer with the image
//! pipeline and the UI layer. Each frame clears to the panel tone, draws
//! each image into its area, then blends the UI over them at the UI's
//! brightness.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_wgpu::wgpu;
use theia_codecs::{DecodedImage, DifferenceMap};
use theia_render_wgpu::gfx::difference_map::{GfxMap, MapPipeline, MapUniform};
use theia_render_wgpu::gfx::hdr_metadata;
use theia_render_wgpu::gfx::pipeline::{HdrPipeline, ImageUniform};
use theia_render_wgpu::gfx::swapchain::{self, HdrEncoding, SurfaceMode};
use theia_render_wgpu::gfx::texture::{
    GfxTexture, PackedUploader, TooLargeForGpu, optional_features,
};
use theia_render_wgpu::gfx::ui_layer::{UI_LAYER_FORMAT, UiLayer, image_layer_format};
use tracing::{debug, info, warn};
use winit::dpi::PhysicalSize;
use winit::window::Window;

use crate::display_info::DisplayInfo;

/// An image to draw this frame.
pub struct ImageDraw<'a> {
    pub texture: &'a GfxTexture,
    pub uniform: ImageUniform,
    /// The image's area, left, top, width and height in physical pixels;
    /// nothing is drawn outside it.
    pub area: [u32; 4],
}

/// A map of Difference to draw this frame, in place of its image.
pub struct MapDraw<'a> {
    pub map: &'a GfxMap,
    /// Where the whole map goes, `[left, top, right, bottom]` in physical
    /// pixels, and how many of them a map pixel takes.
    pub rectangle: [f32; 4],
    pub scale: f32,
    /// The share of its light to show: 1 for all of it.
    pub light: f32,
    /// As in [`ImageDraw::area`].
    pub area: [u32; 4],
}

/// Everything a frame draws.
pub struct FrameDraw<'a> {
    pub paint_jobs: &'a [egui::ClippedPrimitive],
    pub textures_delta: &'a egui::TexturesDelta,
    pub pixels_per_point: f32,
    /// The images, each drawn only inside its area.
    pub images: Vec<ImageDraw<'a>>,
    /// The maps in place of others, as bright as the UI, whose key has the
    /// same colors.
    pub maps: Vec<MapDraw<'a>>,
    /// Linear UI light to output values.
    pub ui_brightness: f32,
    /// On a PQ surface, the nits output value 1.0 is sent as.
    pub pq_unit_nits: f32,
    /// The color behind everything, in output values.
    pub background: [f64; 3],
}

/// The HDR surface to ask for on a display.
///
/// On Windows, scRGB, whose 1.0 Windows shows at 80 nits relative to its
/// SDR white. On Linux, PQ: the NVIDIA driver describes an scRGB surface to
/// the compositor as reaching only 80 nits, below its own 203-nit white,
/// and KWin then shows everything above SDR white as one tone. PQ is
/// described plainly. Where the compositor says the display has no room
/// above SDR white, none: a plain SDR surface rather than HDR it would
/// tone map.
pub fn hdr_encoding(display: &DisplayInfo) -> Option<HdrEncoding> {
    if cfg!(target_os = "linux") {
        (display.hdr_enabled != Some(false)).then_some(HdrEncoding::Pq)
    } else {
        Some(HdrEncoding::ScRgb)
    }
}

/// What chose the graphics API, as About's Graphics API row says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiChoice {
    /// WGPU_BACKEND, with its value, such as "vulkan": wgpu tries only the
    /// APIs it names, to compare them.
    Variable(String),
    /// Theia, which asks for DirectX 12 on Windows (docs/ARCHITECTURE.md,
    /// Surface and Platforms).
    Dx12,
    /// wgpu, from every API it has, as DirectX 12 found no graphics card.
    NoDx12Card,
    /// wgpu, from every API it has, as on Linux.
    Wgpu,
}

impl ApiChoice {
    /// WGPU_BACKEND's value when it is set; else DirectX 12 on Windows and
    /// every API elsewhere. A blank value counts as unset.
    pub fn new(variable: Option<String>, windows: bool) -> Self {
        match variable.filter(|value| !value.trim().is_empty()) {
            Some(value) => Self::Variable(value),
            None if windows => Self::Dx12,
            None => Self::Wgpu,
        }
    }

    /// The APIs to ask wgpu for.
    pub fn backends(&self) -> wgpu::Backends {
        match self {
            Self::Variable(value) => wgpu::Backends::from_comma_list(value),
            Self::Dx12 => wgpu::Backends::DX12,
            Self::NoDx12Card | Self::Wgpu => wgpu::Backends::all(),
        }
    }
}

/// What a window draws with: wgpu's instance, the window's surface and the
/// graphics card.
type Connection = (wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter);

/// Find a graphics card that can draw to the window, through the APIs
/// `api` asks for, and say what chose the API in the end.
///
/// Where DirectX 12 has no graphics card, as in a virtual machine, it
/// offers only WARP, the processor's software renderer, or nothing. Theia
/// then asks for every API: wgpu takes a card through Vulkan or OpenGL
/// where either has one, as before Theia asked for DirectX 12, and WARP
/// only where none does.
async fn connect(
    window: &Arc<Window>,
    api: ApiChoice,
) -> Result<(Connection, ApiChoice), Box<dyn std::error::Error>> {
    let connected = connect_with(window, api.backends()).await;
    let found_card = connected
        .as_ref()
        .is_ok_and(|(_, _, adapter)| adapter.get_info().device_type != wgpu::DeviceType::Cpu);
    if api != ApiChoice::Dx12 || found_card {
        return Ok((connected?, api));
    }
    match &connected {
        Ok((_, _, adapter)) => warn!(
            adapter = adapter.get_info().name,
            "DirectX 12 found no graphics card; asking for every API"
        ),
        Err(error) => warn!(%error, "DirectX 12 found no graphics card; asking for every API"),
    }
    // Let DirectX 12's instance and surface go before making new ones for
    // the same window.
    drop(connected);
    let api = ApiChoice::NoDx12Card;
    Ok((connect_with(window, api.backends()).await?, api))
}

/// Ask wgpu for a graphics card that can draw to the window, through
/// `backends`: a card of its own before one built into the processor.
async fn connect_with(
    window: &Arc<Window>,
    backends: wgpu::Backends,
) -> Result<Connection, Box<dyn std::error::Error>> {
    // The rest of wgpu's variables, such as WGPU_VALIDATION, still apply.
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
    });
    let surface = instance.create_surface(window.clone())?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })
        .await?;
    Ok((instance, surface, adapter))
}

pub struct Gpu {
    pub window: Arc<Window>,
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    /// What chose the graphics API.
    api: ApiChoice,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    mode: SurfaceMode,
    /// The HDR surface to ask for, if any.
    hdr: Option<HdrEncoding>,
    /// Whether the device can tell the compositor how bright the content
    /// gets (Vulkan's HDR metadata).
    hdr_metadata: bool,
    /// The brightest the content gets, in PQ nits, as last set. Sent again
    /// with each new swapchain.
    content_peak: Option<f32>,
    renderer: Renderer,
    /// Where the last frame's time went.
    pub last_frame: FrameTimes,
}

/// A device for tests, which draw without a window, or `None` on a
/// machine without a graphics driver.
#[cfg(test)]
pub fn test_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let device = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: adapter.features() & optional_features(),
        ..Default::default()
    }));
    Some(device.expect("the GPU adapter starts a device"))
}

/// How long the parts of drawing a frame took.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameTimes {
    /// Waiting for the surface's next texture.
    pub acquire: Duration,
    /// Recording and submitting the GPU's work.
    pub draw: Duration,
    /// Handing the frame to the system.
    pub present: Duration,
}

/// Draws frames into a texture of one format: the window's surface, or an
/// offscreen texture in tests.
pub struct Renderer {
    texture_layout: wgpu::BindGroupLayout,
    thumbnails: PackedUploader,
    image_pipeline: HdrPipeline,
    map_layout: wgpu::BindGroupLayout,
    map_pipeline: MapPipeline,
    ui_layer: UiLayer,
    egui_renderer: egui_wgpu::Renderer,
}

impl Gpu {
    pub async fn new(
        window: Arc<Window>,
        hdr: Option<HdrEncoding>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let size = window.inner_size();
        // WGPU_BACKEND, such as "vulkan" or "dx12", picks the graphics API,
        // to compare them; without it Theia asks for DirectX 12 on Windows.
        let api = ApiChoice::new(std::env::var("WGPU_BACKEND").ok(), cfg!(windows));
        let ((instance, surface, adapter), api) = connect(&window, api).await?;
        let (device, queue, hdr_metadata) = hdr_metadata::request_device(
            &adapter,
            &wgpu::DeviceDescriptor {
                label: Some("Theia Device"),
                required_features: adapter.features() & optional_features(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            },
        )
        .await?;
        debug!(hdr_metadata, "device created");

        let selection = swapchain::select_surface(&surface, &adapter, size.width, size.height, hdr)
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
            present_mode = ?selection.config.present_mode,
            width = selection.config.width,
            height = selection.config.height,
            scale_factor = window.scale_factor(),
            "surface configured"
        );
        let config = selection.config;
        surface.configure(&device, &config);

        let renderer = Renderer::new(
            &device,
            &queue,
            config.format,
            [config.width, config.height],
        );
        Ok(Self {
            window,
            _instance: instance,
            adapter,
            api,
            surface,
            device,
            queue,
            config,
            mode: selection.mode,
            hdr,
            hdr_metadata,
            content_peak: None,
            renderer,
            last_frame: FrameTimes::default(),
        })
    }

    pub fn mode(&self) -> SurfaceMode {
        self.mode
    }

    /// The card drawing the window, for Settings' About tab.
    pub fn graphics(&self) -> crate::about::Graphics {
        crate::about::Graphics::of(&self.adapter.get_info(), self.api.clone())
    }

    /// The surface's kind and format, for About.
    pub fn surface(&self) -> (SurfaceMode, wgpu::TextureFormat) {
        (self.mode, self.config.format)
    }

    pub fn size(&self) -> [u32; 2] {
        [self.config.width, self.config.height]
    }

    /// Upload an image's samples to a texture.
    pub fn upload(&self, image: &DecodedImage) -> Result<GfxTexture, TooLargeForGpu> {
        self.renderer.upload(&self.device, &self.queue, image)
    }

    /// Upload a thumbnail's packed pixels to a texture.
    pub fn upload_thumbnail(
        &self,
        size: [u32; 2],
        pixels: &[u32],
    ) -> Result<GfxTexture, TooLargeForGpu> {
        self.renderer
            .upload_thumbnail(&self.device, &self.queue, size, pixels)
    }

    /// Upload a map of Difference.
    pub fn upload_map(&self, map: &DifferenceMap) -> Result<GfxMap, TooLargeForGpu> {
        self.renderer.upload_map(&self.device, &self.queue, map)
    }

    /// Ask for another HDR surface, or none. Takes effect at the next
    /// `reconfigure`.
    pub fn set_hdr(&mut self, hdr: Option<HdrEncoding>) {
        self.hdr = hdr;
    }

    /// Tell the compositor the brightest the content gets, in PQ nits, so
    /// it doesn't tone-map the window again. Without it KWin assumes PQ's
    /// 10,000 nits and dims everything, SDR white included. Only a PQ
    /// surface sends it.
    pub fn set_content_peak(&mut self, nits: f32) {
        if self.content_peak != Some(nits) {
            self.content_peak = Some(nits);
            self.send_content_peak();
        }
    }

    fn send_content_peak(&self) {
        let Some(nits) = self.content_peak else {
            return;
        };
        if self.mode != SurfaceMode::Pq || !self.hdr_metadata {
            return;
        }
        let sent = hdr_metadata::send(&self.device, &self.surface, nits);
        let nits = hdr_metadata::content_peak(nits);
        debug!(nits, sent, "content peak sent to the compositor");
    }

    /// Pick the surface again: after a resize, or when the window moves to
    /// a display that supports a different format. Returns whether it
    /// changed.
    pub fn reconfigure(&mut self, size: PhysicalSize<u32>) -> bool {
        if size.width == 0 || size.height == 0 {
            return false;
        }
        let Some(selection) = swapchain::select_surface(
            &self.surface,
            &self.adapter,
            size.width,
            size.height,
            self.hdr,
        ) else {
            warn!(
                width = size.width,
                height = size.height,
                "no usable surface configuration for the current monitor"
            );
            return false;
        };
        let next = selection.config;
        let format_changed = self.config.format != next.format;
        let changed = format_changed
            || self.config.color_space != next.color_space
            || self.config.width != next.width
            || self.config.height != next.height
            || self.config.present_mode != next.present_mode
            || self.config.alpha_mode != next.alpha_mode;
        if !changed {
            return false;
        }
        debug!(
            old_format = ?self.config.format,
            new_format = ?next.format,
            new_color_space = ?next.color_space,
            width = next.width,
            height = next.height,
            mode = ?selection.mode,
            "surface configuration changed"
        );
        self.config = next;
        self.mode = selection.mode;
        self.surface.configure(&self.device, &self.config);
        self.send_content_peak();
        self.renderer
            .resize(&self.device, [self.config.width, self.config.height]);
        if format_changed {
            self.renderer.set_format(&self.device, self.config.format);
        }
        true
    }

    /// Draw a frame. egui's texture changes are applied even when the
    /// surface can't be drawn to, so none is lost.
    pub fn render(&mut self, frame: FrameDraw<'_>) -> Result<(), wgpu::SurfaceStatus> {
        let started = Instant::now();
        let acquired = self.surface.get_current_texture();
        self.last_frame = FrameTimes {
            acquire: started.elapsed(),
            ..FrameTimes::default()
        };
        let (output, suboptimal) = match acquired {
            wgpu::CurrentSurfaceTexture::Success(output) => (output, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(output) => (output, true),
            other => {
                self.renderer
                    .update_textures(&self.device, &self.queue, &frame);
                self.renderer.free_textures(&frame);
                return Err(match other {
                    wgpu::CurrentSurfaceTexture::Timeout => wgpu::SurfaceStatus::Timeout,
                    wgpu::CurrentSurfaceTexture::Occluded => wgpu::SurfaceStatus::Occluded,
                    wgpu::CurrentSurfaceTexture::Outdated => wgpu::SurfaceStatus::Outdated,
                    wgpu::CurrentSurfaceTexture::Lost => wgpu::SurfaceStatus::Lost,
                    _ => wgpu::SurfaceStatus::Validation,
                });
            }
        };
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let started = Instant::now();
        self.renderer.render(
            &self.device,
            &self.queue,
            &view,
            [self.config.width, self.config.height],
            &frame,
        );
        self.last_frame.draw = started.elapsed();
        let started = Instant::now();
        self.window.pre_present_notify();
        self.queue.present(output);
        self.last_frame.present = started.elapsed();
        if suboptimal {
            self.reconfigure(self.window.inner_size());
        }
        Ok(())
    }
}

impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> Self {
        let texture_layout = GfxTexture::create_bind_group_layout(device);
        let map_layout = GfxMap::create_bind_group_layout(device);
        Self {
            thumbnails: PackedUploader::new(device, queue),
            image_pipeline: HdrPipeline::new(device, image_layer_format(format), &texture_layout),
            map_pipeline: MapPipeline::new(device, image_layer_format(format), &map_layout),
            map_layout,
            ui_layer: UiLayer::new(device, format, size),
            egui_renderer: egui_wgpu::Renderer::new(
                device,
                UI_LAYER_FORMAT,
                egui_wgpu::RendererOptions::default(),
            ),
            texture_layout,
        }
    }

    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &DecodedImage,
    ) -> Result<GfxTexture, TooLargeForGpu> {
        GfxTexture::from_image(device, queue, &self.texture_layout, image)
    }

    pub fn upload_thumbnail(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        pixels: &[u32],
    ) -> Result<GfxTexture, TooLargeForGpu> {
        self.thumbnails
            .upload(device, queue, &self.texture_layout, size, pixels)
    }

    pub fn upload_map(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        map: &DifferenceMap,
    ) -> Result<GfxMap, TooLargeForGpu> {
        GfxMap::from_map(device, queue, &self.map_layout, map)
    }

    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        self.ui_layer.resize(device, size);
    }

    pub fn set_format(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.image_pipeline =
            HdrPipeline::new(device, image_layer_format(format), &self.texture_layout);
        self.map_pipeline = MapPipeline::new(device, image_layer_format(format), &self.map_layout);
        self.ui_layer.set_target_format(device, format);
    }

    pub(crate) fn update_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &FrameDraw<'_>,
    ) {
        for (id, deltas) in &frame.textures_delta.set {
            for delta in deltas {
                self.egui_renderer.update_texture(device, queue, *id, delta);
            }
        }
    }

    pub(crate) fn free_textures(&mut self, frame: &FrameDraw<'_>) {
        for id in &frame.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
    }

    /// Draw a frame into `view`, a texture `size` pixels large, and submit
    /// it.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        size: [u32; 2],
        frame: &FrameDraw<'_>,
    ) {
        self.update_textures(device, queue, frame);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: frame.pixels_per_point,
        };
        let uniforms: Vec<_> = frame.images.iter().map(|image| image.uniform).collect();
        self.image_pipeline
            .update_uniforms(device, queue, &uniforms);
        for draw in &frame.maps {
            let white = frame.ui_brightness * draw.light;
            let uniform = MapUniform::new(draw.rectangle, size, draw.scale, white);
            draw.map.place(queue, &uniform);
        }
        self.ui_layer
            .set_brightness(queue, frame.ui_brightness, frame.pq_unit_nits);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Theia Frame"),
        });
        self.egui_renderer
            .update_buffers(device, queue, &mut encoder, frame.paint_jobs, &screen);
        // The UI into its layer.
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("UI Layer Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: self.ui_layer.view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.egui_renderer
                .render(&mut pass, frame.paint_jobs, &screen);
        }
        // The images into theirs.
        {
            let [r, g, b] = frame.background;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Image Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.ui_layer.image_view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for (slot, image) in frame.images.iter().enumerate() {
                if let Some([x, y, width, height]) = clip_to(image.area, size) {
                    pass.set_scissor_rect(x, y, width, height);
                    self.image_pipeline.render(&mut pass, slot, image.texture);
                }
            }
            for draw in &frame.maps {
                if let Some([x, y, width, height]) = clip_to(draw.area, size) {
                    pass.set_scissor_rect(x, y, width, height);
                    self.map_pipeline.render(&mut pass, draw.map);
                }
            }
        }
        // The UI over the images, on the target.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Composite Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.ui_layer.composite(&mut pass);
        }
        queue.submit([encoder.finish()]);
        self.free_textures(frame);
    }
}

/// A rectangle cut to the target, or `None` if nothing is left.
fn clip_to(
    [x, y, width, height]: [u32; 4],
    [target_width, target_height]: [u32; 2],
) -> Option<[u32; 4]> {
    let right = (x + width).min(target_width);
    let bottom = (y + height).min(target_height);
    (x < right && y < bottom).then(|| [x, y, right - x, bottom - y])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scissor_stays_inside_the_target() {
        assert_eq!(
            clip_to([10, 20, 100, 50], [1000, 1000]),
            Some([10, 20, 100, 50])
        );
        assert_eq!(
            clip_to([900, 20, 200, 50], [1000, 1000]),
            Some([900, 20, 100, 50])
        );
        assert_eq!(clip_to([1000, 0, 10, 10], [1000, 1000]), None);
        assert_eq!(clip_to([0, 0, 0, 10], [1000, 1000]), None);
    }

    /// Theia asks for DirectX 12 on Windows and lets wgpu pick elsewhere;
    /// WGPU_BACKEND overrides both, unless it is blank.
    #[test]
    fn windows_asks_for_directx_12_unless_wgpu_backend_says_otherwise() {
        let windows = ApiChoice::new(None, true);
        assert_eq!(
            (windows.clone(), windows.backends()),
            (ApiChoice::Dx12, wgpu::Backends::DX12)
        );
        let linux = ApiChoice::new(None, false);
        assert_eq!(
            (linux.clone(), linux.backends()),
            (ApiChoice::Wgpu, wgpu::Backends::all())
        );
        assert_eq!(ApiChoice::NoDx12Card.backends(), wgpu::Backends::all());
        for windows in [true, false] {
            let vulkan = ApiChoice::new(Some("vulkan".to_owned()), windows);
            assert_eq!(
                (vulkan.clone(), vulkan.backends()),
                (
                    ApiChoice::Variable("vulkan".to_owned()),
                    wgpu::Backends::VULKAN
                )
            );
            assert_eq!(
                ApiChoice::new(Some("dx12, vulkan".to_owned()), windows).backends(),
                wgpu::Backends::DX12 | wgpu::Backends::VULKAN
            );
            assert_eq!(
                ApiChoice::new(Some(" ".to_owned()), windows),
                ApiChoice::new(None, windows)
            );
        }
    }
}
