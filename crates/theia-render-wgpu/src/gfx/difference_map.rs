//! Drawing the maps of Difference in the compare view (FR-6.4): a texture
//! with two bytes a pixel, and a pipeline of its own beside the images'.

use theia_codecs::DifferenceMap;
use theia_core::color::{DifferenceStep, MAP_GRAYS, srgb_eotf};

use super::pipeline::device_rectangle;
use super::texture::TooLargeForGpu;

/// Where a map is drawn and how it looks. Field order and padding match
/// WGSL's uniform layout rules; a test checks the offsets against the
/// shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MapUniform {
    /// Where the map goes, in normalized device coordinates: left, top,
    /// right, bottom.
    pub placement: [f32; 4],
    /// Map pixels per target pixel: above 1 the map is shrunk.
    pub pixels_per_target: f32,
    /// SDR white in output values: the colors' brightest.
    pub white: f32,
    pub grays: [f32; 2],
    /// The colored steps: linear light as a share of SDR white, and the
    /// fourth power of the step's least difference.
    pub steps: [[f32; 4]; 4],
}

impl MapUniform {
    /// A map at a rectangle of a `target` of physical pixels, `[left, top,
    /// right, bottom]`, drawn at `scale` target pixels per map pixel.
    /// `white` is SDR white in output values.
    pub fn new(rectangle: [f32; 4], target: [u32; 2], scale: f32, white: f32) -> Self {
        let step = |step: DifferenceStep| {
            let [r, g, b] = step.srgb().map(|code| srgb_eotf(f32::from(code) / 255.0));
            [r, g, b, step.from().powi(4)]
        };
        Self {
            placement: device_rectangle(rectangle, target),
            pixels_per_target: 1.0 / scale,
            white,
            grays: MAP_GRAYS,
            steps: std::array::from_fn(|index| step(DifferenceStep::ALL[index + 1])),
        }
    }
}

/// A map on the GPU, and where it is drawn.
pub struct GfxMap {
    /// In the map's pixels.
    pub width: u32,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl GfxMap {
    pub fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Difference Map Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        })
    }

    pub fn from_map(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        map: &DifferenceMap,
    ) -> Result<Self, TooLargeForGpu> {
        let &DifferenceMap { width, height, .. } = map;
        let limit = device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(TooLargeForGpu {
                width,
                height,
                limit,
            });
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Difference Map"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(&map.pixels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 2),
                rows_per_image: Some(height),
            },
            size,
        );
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Difference Map Uniform Buffer"),
            size: std::mem::size_of::<MapUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Difference Map Bind Group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        Ok(Self {
            width,
            uniform,
            bind_group,
        })
    }

    /// Where and how the frame about to be drawn shows the map: once, as a
    /// map has one uniform.
    pub fn place(&self, queue: &wgpu::Queue, uniform: &MapUniform) {
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(uniform));
    }
}

/// Draws maps, each where [`GfxMap::place`] put it.
pub struct MapPipeline {
    render_pipeline: wgpu::RenderPipeline,
}

impl MapPipeline {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../difference_map.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Difference Map Pipeline Layout"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        Self {
            render_pipeline: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Difference Map Pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(target_format.into())],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            }),
        }
    }

    pub fn render(&self, render_pass: &mut wgpu::RenderPass<'_>, map: &GfxMap) {
        render_pass.set_pipeline(&self.render_pipeline);
        render_pass.set_bind_group(0, &map.bind_group, &[]);
        render_pass.draw(0..4, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use naga::Literal;
    use theia_core::color::{MAP_DOUBLING, MAP_ONE};

    use super::*;
    use crate::gfx::shader_checks::{constant, parse, struct_layout};

    /// NFR-5.2: the Rust uniform must have the shader's size and offsets.
    #[test]
    fn map_uniform_matches_shader_layout() {
        let module = parse(include_str!("../difference_map.wgsl"));
        let (offsets, size) = struct_layout(&module, "MapUniform");
        assert_eq!(size, size_of::<MapUniform>());
        let expected = [
            ("placement", offset_of!(MapUniform, placement)),
            (
                "pixels_per_target",
                offset_of!(MapUniform, pixels_per_target),
            ),
            ("white", offset_of!(MapUniform, white)),
            ("grays", offset_of!(MapUniform, grays)),
            ("steps", offset_of!(MapUniform, steps)),
        ];
        assert_eq!(
            offsets,
            expected.map(|(name, offset)| (name.to_owned(), offset))
        );
    }

    #[test]
    fn shader_constants_match_rust() {
        let module = parse(include_str!("../difference_map.wgsl"));
        assert_eq!(constant(&module, "MAP_ONE"), Literal::F32(MAP_ONE));
        assert_eq!(
            constant(&module, "MAP_DOUBLING"),
            Literal::F32(MAP_DOUBLING)
        );
    }
}
