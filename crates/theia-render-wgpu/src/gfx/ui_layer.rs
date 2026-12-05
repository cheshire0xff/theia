/// The UI layer's texture format. egui prefers to draw sRGB-encoded values
/// into a plain 8-bit target and blends best there.
pub const UI_LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The compositing shader's uniform. A test checks its layout against the
/// shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct UiUniform {
    /// Linear UI values to output surface values.
    pub brightness: f32,
    /// On a PQ target, the nits output value 1.0 is sent as; the pass
    /// encodes to BT.2100 PQ. 0 when the target takes the values as they
    /// are.
    pub pq_unit_nits: f32,
    pub _padding: [u32; 2],
}

/// The nits a PQ window's SDR white is sent at. A Wayland compositor shows
/// a PQ surface's reference white, 203 nits unless the surface says
/// otherwise, at the display's SDR white (`wp_color_management_v1`), and
/// neither the driver nor Theia's HDR metadata changes it.
pub const PQ_REFERENCE_WHITE_NITS: f32 = 203.0;

/// The brightest PQ can say.
pub const PQ_MAX_NITS: f32 = 10_000.0;

/// The format of the texture the images are drawn into. The image pipeline
/// draws linear scRGB, so a PQ target gets a float layer and the last pass
/// encodes; other targets take the images as they are.
pub fn image_layer_format(target_format: wgpu::TextureFormat) -> wgpu::TextureFormat {
    if is_pq_target(target_format) {
        wgpu::TextureFormat::Rgba16Float
    } else {
        target_format
    }
}

/// Theia uses a 10-bit surface only for PQ.
fn is_pq_target(target_format: wgpu::TextureFormat) -> bool {
    target_format == wgpu::TextureFormat::Rgb10a2Unorm
}

/// Two offscreen textures, one the UI is drawn into and one the images are,
/// and the pass that puts the UI over the images on the target. Drawing
/// egui straight into an scRGB surface would show its sRGB-encoded values as
/// linear light, too bright and washed out; through this layer the UI shows
/// at SDR white on an HDR surface, as other windows do. The images have a
/// texture of their own so the pass can hold them to that white where the
/// UI covers them, or HDR highlights would show through it brighter than
/// its text.
pub struct UiLayer {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    ui_view: wgpu::TextureView,
    image_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    brightness: Option<(f32, f32)>,
}

impl UiLayer {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat, size: [u32; 2]) -> Self {
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("UI Layer Bind Group Layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
            ],
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("UI Layer Uniform Buffer"),
            size: std::mem::size_of::<UiUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(device, target_format, &bind_group_layout);
        let ui_view = create_texture(device, "UI Layer", UI_LAYER_FORMAT, size);
        let image_view = create_texture(
            device,
            "Image Layer",
            image_layer_format(target_format),
            size,
        );
        let bind_group = create_bind_group(
            device,
            &bind_group_layout,
            &uniform_buffer,
            &ui_view,
            &image_view,
        );
        Self {
            pipeline,
            bind_group_layout,
            uniform_buffer,
            ui_view,
            image_view,
            bind_group,
            format: target_format,
            size,
            brightness: None,
        }
    }

    /// The texture egui draws into. It has the target's size.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.ui_view
    }

    /// The texture the images are drawn into. It has the target's size, in
    /// [`image_layer_format`].
    pub fn image_view(&self) -> &wgpu::TextureView {
        &self.image_view
    }

    /// Match the target's size; the textures are recreated only when it
    /// changes.
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.recreate_textures(device);
    }

    /// Rebuild the compositing pipeline and the images' texture for a new
    /// target format.
    pub fn set_target_format(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.format = format;
        self.pipeline = create_pipeline(device, format, &self.bind_group_layout);
        self.recreate_textures(device);
        // Whether the uniform's PQ scale applies follows the format.
        self.brightness = None;
    }

    fn recreate_textures(&mut self, device: &wgpu::Device) {
        self.ui_view = create_texture(device, "UI Layer", UI_LAYER_FORMAT, self.size);
        self.image_view = create_texture(
            device,
            "Image Layer",
            image_layer_format(self.format),
            self.size,
        );
        self.bind_group = create_bind_group(
            device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.ui_view,
            &self.image_view,
        );
    }

    /// Set the factor from linear UI light to output values, and on a PQ
    /// target the nits output value 1.0 is sent as.
    pub fn set_brightness(&mut self, queue: &wgpu::Queue, brightness: f32, pq_unit_nits: f32) {
        let pq_unit_nits = if is_pq_target(self.format) {
            pq_unit_nits
        } else {
            0.0
        };
        if self.brightness != Some((brightness, pq_unit_nits)) {
            let uniform = UiUniform {
                brightness,
                pq_unit_nits,
                _padding: [0; 2],
            };
            queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
            self.brightness = Some((brightness, pq_unit_nits));
        }
    }

    /// Write the images with the UI over them to the target, every pixel.
    pub fn composite(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, &self.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

fn create_texture(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    size: [u32; 2],
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    ui_view: &wgpu::TextureView,
    image_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("UI Layer Bind Group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(ui_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(image_view),
            },
        ],
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    target_format: wgpu::TextureFormat,
    bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("../ui_layer.wgsl"));
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("UI Layer Pipeline Layout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("UI Layer Pipeline"),
        layout: Some(&layout),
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
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                // Every pixel is written whole: the images with the UI over them.
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use naga::TypeInner;

    use super::*;

    /// NFR-5.2: the Rust uniform must have the shader's size and offsets.
    #[test]
    fn ui_uniform_matches_shader_layout() {
        let module =
            naga::front::wgsl::parse_str(include_str!("../ui_layer.wgsl")).expect("shader parses");
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), TypeInner::Struct { members, span }) if name == "UiUniform" => {
                    Some((members.clone(), *span))
                }
                _ => None,
            })
            .expect("shader declares UiUniform");
        assert_eq!(span as usize, size_of::<UiUniform>());
        let padding = offset_of!(UiUniform, _padding);
        assert_eq!(
            members
                .iter()
                .map(|member| (
                    member.name.clone().unwrap_or_default(),
                    member.offset as usize
                ))
                .collect::<Vec<_>>(),
            [
                ("brightness".to_owned(), offset_of!(UiUniform, brightness)),
                (
                    "pq_unit_nits".to_owned(),
                    offset_of!(UiUniform, pq_unit_nits)
                ),
                ("_padding0".to_owned(), padding),
                ("_padding1".to_owned(), padding + 4),
            ]
        );
    }
}
