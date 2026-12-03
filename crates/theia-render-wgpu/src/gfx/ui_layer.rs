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
    pub _padding: [u32; 3],
}

/// An offscreen texture the UI is drawn into, and the pass that puts it over
/// the image. Drawing egui straight into an scRGB surface would show its
/// sRGB-encoded values as linear light, too bright and washed out; through
/// this layer the UI shows at SDR white on an HDR surface, as other windows
/// do.
pub struct UiLayer {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    texture_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    size: [u32; 2],
    brightness: Option<f32>,
}

impl UiLayer {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat, size: [u32; 2]) -> Self {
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
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("UI Layer Uniform Buffer"),
            size: std::mem::size_of::<UiUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(device, target_format, &bind_group_layout);
        let texture_view = create_texture(device, size);
        let bind_group =
            create_bind_group(device, &bind_group_layout, &uniform_buffer, &texture_view);
        Self {
            pipeline,
            bind_group_layout,
            uniform_buffer,
            texture_view,
            bind_group,
            size,
            brightness: None,
        }
    }

    /// The texture egui draws into. It has the target's size.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.texture_view
    }

    /// Match the target's size; the texture is recreated only when it changes.
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.texture_view = create_texture(device, size);
        self.bind_group = create_bind_group(
            device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.texture_view,
        );
    }

    /// Rebuild the compositing pipeline for a new target format.
    pub fn set_target_format(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.pipeline = create_pipeline(device, format, &self.bind_group_layout);
    }

    /// Set the factor from linear UI light to output values.
    pub fn set_brightness(&mut self, queue: &wgpu::Queue, brightness: f32) {
        if self.brightness != Some(brightness) {
            let uniform = UiUniform {
                brightness,
                _padding: [0; 3],
            };
            queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
            self.brightness = Some(brightness);
        }
    }

    /// Blend the UI over the target.
    pub fn composite(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, &self.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

fn create_texture(device: &wgpu::Device, size: [u32; 2]) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("UI Layer"),
            size: wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: UI_LAYER_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    texture_view: &wgpu::TextureView,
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
                resource: wgpu::BindingResource::TextureView(texture_view),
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
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    // The window stays opaque.
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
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
                ("_padding0".to_owned(), padding),
                ("_padding1".to_owned(), padding + 4),
                ("_padding2".to_owned(), padding + 8),
            ]
        );
    }
}
