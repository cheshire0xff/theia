use wgpu;

use super::texture::GfxTexture;

// Uniform buffers commonly use 16-byte alignment. The padding makes the Rust
// representation match the WGSL representation exactly.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ColorUniform {
    // A vec4 in WGSL maps directly to four contiguous f32 values and has the
    // required 16-byte uniform alignment.
    hdr_multiplier: [f32; 4],
    // x selects the shader EOTF: linear/sRGB = 0, PQ = 1, HLG = 2.
    eotf_type: [f32; 4],
    // x selects the SDR transfer: sRGB = 0, Adobe RGB = 1, Rec.2020 = 2,
    // linear = 3, unknown passthrough = 4, or an ICC LUT = 5.
    source_transfer: [f32; 4],
    // WGSL stores a mat3x3 as three 16-byte columns. Each column is therefore
    // represented by four f32 values on the Rust side; the fourth value is
    // padding and is ignored by the shader.
    color_matrix: [f32; 12],
}

pub struct HdrPipeline {
    render_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
}

impl HdrPipeline {
    // Build the pipeline for the selected surface format. Reusing the format
    // passed to egui-wgpu means both renderers target the same texture format.
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        texture_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shader.wgsl"));

        // The bind-group layout is the contract between Rust and WGSL. Binding
        // zero is a fragment-visible uniform buffer containing both the HDR
        // multiplier and the source-to-scRGB color matrix.
        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("HDR Uniform Bind Group Layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        // The buffer is created once. `COPY_DST` grants the Queue permission to
        // update its bytes later without destroying and recreating the buffer.
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Color and HDR Uniform Buffer"),
            size: std::mem::size_of::<ColorUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("HDR Uniform Bind Group"),
            layout: &uniform_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("HDR Test Pipeline Layout"),
            bind_group_layouts: &[
                Some(&uniform_bind_group_layout),
                Some(texture_bind_group_layout),
            ],
            immediate_size: 0,
        });

        let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("HDR Split Test Pipeline"),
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
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            render_pipeline,
            uniform_buffer,
            uniform_bind_group,
        }
    }

    // `write_buffer` copies these CPU bytes into the existing GPU buffer. The
    // buffer handle and bind group remain valid, so changing the profile or
    // slider does not require rebuilding the render pipeline.
    pub fn update_uniform(
        &self,
        queue: &wgpu::Queue,
        hdr_multiplier: f32,
        color_matrix: [f32; 12],
        eotf_type: f32,
        source_transfer: f32,
    ) {
        let uniform = ColorUniform {
            hdr_multiplier: [hdr_multiplier, 0.0, 0.0, 0.0],
            eotf_type: [eotf_type, 0.0, 0.0, 0.0],
            source_transfer: [source_transfer, 0.0, 0.0, 0.0],
            color_matrix,
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    // Render a fullscreen triangle. Three vertices cover the whole viewport,
    // so no vertex buffer is needed; the shader creates positions from the
    // built-in vertex index.
    pub fn render(&self, render_pass: &mut wgpu::RenderPass<'_>, texture: &GfxTexture) {
        render_pass.set_pipeline(&self.render_pipeline);
        render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
        render_pass.set_bind_group(1, texture.bind_group(), &[]);
        render_pass.draw(0..3, 0..1);
    }
}
