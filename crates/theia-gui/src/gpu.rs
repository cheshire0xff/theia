//! The window's GPU state: the surface and a renderer with the image
//! pipeline and the UI layer. Each frame clears to the panel tone, draws
//! each image into its area, then blends the UI over them at the UI's
//! brightness.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_wgpu::wgpu;
use theia_codecs::DecodedImage;
use theia_render_wgpu::gfx::pipeline::{HdrPipeline, ImageUniform};
use theia_render_wgpu::gfx::swapchain::{self, SurfaceMode};
use theia_render_wgpu::gfx::texture::{
    GfxTexture, PackedUploader, TooLargeForGpu, optional_features,
};
use theia_render_wgpu::gfx::ui_layer::{UI_LAYER_FORMAT, UiLayer};
use tracing::{debug, info, warn};
use winit::dpi::PhysicalSize;
use winit::window::Window;

/// An image to draw this frame.
pub struct ImageDraw<'a> {
    pub texture: &'a GfxTexture,
    pub uniform: ImageUniform,
    /// The image's area, left, top, width and height in physical pixels;
    /// nothing is drawn outside it.
    pub area: [u32; 4],
}

/// Everything a frame draws.
pub struct FrameDraw<'a> {
    pub paint_jobs: &'a [egui::ClippedPrimitive],
    pub textures_delta: &'a egui::TexturesDelta,
    pub pixels_per_point: f32,
    /// The images, each drawn only inside its area.
    pub images: Vec<ImageDraw<'a>>,
    /// Linear UI light to output values.
    pub ui_brightness: f32,
    /// The color behind everything, in output values.
    pub background: [f64; 3],
}

pub struct Gpu {
    pub window: Arc<Window>,
    _instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    mode: SurfaceMode,
    renderer: Renderer,
    /// Where the last frame's time went.
    pub last_frame: FrameTimes,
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
    ui_layer: UiLayer,
    egui_renderer: egui_wgpu::Renderer,
}

impl Gpu {
    pub async fn new(window: Arc<Window>) -> Result<Self, Box<dyn std::error::Error>> {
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
                required_features: adapter.features() & optional_features(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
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
            surface,
            device,
            queue,
            config,
            mode: selection.mode,
            renderer,
            last_frame: FrameTimes::default(),
        })
    }

    pub fn mode(&self) -> SurfaceMode {
        self.mode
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

    /// Pick the surface again: after a resize, or when the window moves to
    /// a display that supports a different format. Returns whether it
    /// changed.
    pub fn reconfigure(&mut self, size: PhysicalSize<u32>) -> bool {
        if size.width == 0 || size.height == 0 {
            return false;
        }
        let Some(selection) =
            swapchain::select_surface(&self.surface, &self.adapter, size.width, size.height)
        else {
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
        Self {
            thumbnails: PackedUploader::new(device, queue),
            image_pipeline: HdrPipeline::new(device, format, &texture_layout),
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

    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        self.ui_layer.resize(device, size);
    }

    pub fn set_format(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.image_pipeline = HdrPipeline::new(device, format, &self.texture_layout);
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
        self.ui_layer.set_brightness(queue, frame.ui_brightness);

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
}
