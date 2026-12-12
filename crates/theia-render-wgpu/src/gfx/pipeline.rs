use theia_codecs::{DecodedImage, GainMap};
use theia_core::color::{ColorDescription, Output, SdrLook, Transfer, Viewing};

use super::texture::GfxTexture;

/// Transfer selectors shared with `shader.wgsl`. A test checks that the
/// shader's constants have the same values.
pub mod transfer_id {
    pub const SRGB: u32 = 0;
    pub const GAMMA: u32 = 1;
    pub const BT709: u32 = 2;
    pub const LINEAR: u32 = 3;
    pub const PQ: u32 = 4;
    pub const HLG: u32 = 5;
    pub const ICC: u32 = 6;
}

/// The shader's per-image uniform. Field order and padding match WGSL's
/// uniform layout rules; a test checks the offsets against the shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ImageUniform {
    /// A WGSL `mat3x3<f32>`: three columns, each padded to 16 bytes.
    pub to_scrgb: [[f32; 4]; 3],
    pub luminance_weights: [f32; 4],
    pub transfer: u32,
    pub gamma: f32,
    pub scale: f32,
    /// SDR preview's limit in output values, or 0 for none.
    pub output_limit: f32,
    /// Where the image goes, in normalized device coordinates: left, top,
    /// right, bottom.
    pub placement: [f32; 4],
    /// Image texels per target pixel: above 1 the image is shrunk and the
    /// shader averages the texels each pixel covers.
    pub texels_per_pixel: f32,
    /// How much of the gain map applies: 0 for none, or no map.
    pub gain_weight: f32,
    /// 1 when the gain map has one channel for all three.
    pub gain_one_channel: u32,
    pub _padding: u32,
    /// The gain map's numbers per channel, the fourth unused: the gain in
    /// stops at map values 0 and 1, one over its gamma, and the offsets.
    pub gain_min: [f32; 4],
    pub gain_max: [f32; 4],
    pub gain_inverse_gamma: [f32; 4],
    pub gain_offset_base: [f32; 4],
    pub gain_offset_alternate: [f32; 4],
    /// Theia's SDR look (FR-3.8): the light that becomes white, in SDR
    /// white's units, or 0 for none; one over the curve there; and SDR
    /// white in output values. The fourth is unused.
    pub sdr_look: [f32; 4],
    /// Linear sRGB primaries to Rec. 2020 and back, for the look: WGSL
    /// `mat3x3<f32>`s, like `to_scrgb`.
    pub look_to_rec2020: [[f32; 4]; 3],
    pub look_from_rec2020: [[f32; 4]; 3],
}

/// The whole target, with one texel per pixel.
pub const FULL_TARGET: [f32; 4] = [-1.0, 1.0, 1.0, -1.0];

impl ImageUniform {
    /// The uniform for an image filling the whole target at one texel per
    /// pixel; [`Self::placed`] puts it elsewhere.
    pub fn new(color: &ColorDescription, viewing: &Viewing, output: Output) -> Self {
        let (transfer, gamma) = match &color.transfer {
            Transfer::Srgb | Transfer::Unknown => (transfer_id::SRGB, 1.0),
            Transfer::Gamma(gamma) => (transfer_id::GAMMA, *gamma),
            Transfer::Bt709 => (transfer_id::BT709, 1.0),
            Transfer::Linear | Transfer::LinearScrgb => (transfer_id::LINEAR, 1.0),
            Transfer::Pq => (transfer_id::PQ, 1.0),
            Transfer::Hlg => (transfer_id::HLG, 1.0),
            Transfer::Icc(_) => (transfer_id::ICC, 1.0),
        };
        let [r, g, b] = color.luminance_weights();
        Self {
            to_scrgb: color.to_scrgb_matrix().to_wgsl_columns(),
            luminance_weights: [r, g, b, 0.0],
            transfer,
            gamma,
            scale: viewing.display_scale(color.luminance(), output),
            output_limit: viewing.output_limit(output).unwrap_or(0.0),
            placement: FULL_TARGET,
            texels_per_pixel: 1.0,
            gain_weight: 0.0,
            gain_one_channel: 0,
            _padding: 0,
            gain_min: [0.0; 4],
            gain_max: [0.0; 4],
            gain_inverse_gamma: [1.0; 4],
            gain_offset_base: [0.0; 4],
            gain_offset_alternate: [0.0; 4],
            sdr_look: [0.0; 4],
            look_to_rec2020: [[0.0; 4]; 3],
            look_from_rec2020: [[0.0; 4]; 3],
        }
    }

    /// Show the image with Theia's SDR look, as [`Viewing::sdr_look`] gives
    /// it, in place of SDR preview's clipping. `None` changes nothing.
    pub fn with_sdr_look(self, look: Option<&SdrLook>, viewing: &Viewing, output: Output) -> Self {
        let Some(look) = look else {
            return self;
        };
        Self {
            sdr_look: [
                look.peak(),
                look.scale(),
                viewing.sdr_white_output(output),
                0.0,
            ],
            look_to_rec2020: wgsl_columns(look.to_rec2020()),
            look_from_rec2020: wgsl_columns(look.from_rec2020()),
            ..self
        }
    }

    /// Apply as much of `image`'s gain map as `viewing` shows on a display
    /// peaking at `peak_nits` (SDR white on an SDR surface). An image
    /// without a gain map is drawn as before.
    pub fn with_gain_map_of(
        self,
        image: &DecodedImage,
        viewing: &Viewing,
        peak_nits: Option<f32>,
    ) -> Self {
        match &image.gain_map {
            Some(map) => self.with_gain_map(map, viewing.gain_map_weight(&map.params, peak_nits)),
            None => self,
        }
    }

    /// Apply `weight` of an image's gain map, 0 to 1, as
    /// `Viewing::gain_map_weight` gives it. The map itself is in the
    /// image's texture's bind group.
    pub fn with_gain_map(self, map: &GainMap, weight: f32) -> Self {
        let params = &map.params;
        let four = |values: [f32; 3]| [values[0], values[1], values[2], 0.0];
        Self {
            gain_weight: weight,
            gain_one_channel: u32::from(map.channels == 1),
            gain_min: four(params.min_stops),
            gain_max: four(params.max_stops),
            gain_inverse_gamma: four(params.gamma.map(|gamma| 1.0 / gamma)),
            gain_offset_base: four(params.offset_base),
            gain_offset_alternate: four(params.offset_alternate),
            ..self
        }
    }

    /// Put the image at a rectangle of a `target` of physical pixels,
    /// `[left, top, right, bottom]`, drawn at `scale` target pixels per
    /// image pixel.
    pub fn placed(self, rectangle: [f32; 4], target: [u32; 2], scale: f32) -> Self {
        let [left, top, right, bottom] = rectangle;
        let (width, height) = (target[0].max(1) as f32, target[1].max(1) as f32);
        Self {
            placement: [
                left / width * 2.0 - 1.0,
                1.0 - top / height * 2.0,
                right / width * 2.0 - 1.0,
                1.0 - bottom / height * 2.0,
            ],
            texels_per_pixel: 1.0 / scale,
            ..self
        }
    }
}

/// Rows of a 3x3 matrix as a WGSL `mat3x3<f32>` in a uniform: columns,
/// each padded to 16 bytes.
fn wgsl_columns(rows: [[f32; 3]; 3]) -> [[f32; 4]; 3] {
    std::array::from_fn(|column| [rows[0][column], rows[1][column], rows[2][column], 0.0])
}

/// One image's uniform on the GPU.
struct UniformSlot {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The last uniform written, so an unchanged one is not sent again.
    uniform: Option<ImageUniform>,
}

/// Draws images, each with its own uniform, so one frame can show
/// several, as the compare view does.
pub struct HdrPipeline {
    render_pipeline: wgpu::RenderPipeline,
    uniform_layout: wgpu::BindGroupLayout,
    slots: Vec<UniformSlot>,
}

impl HdrPipeline {
    /// Build the pipeline for a target format. Where the format can blend,
    /// images with alpha are drawn over what the target holds; elsewhere
    /// (such as the parity test's 32-bit float target) alpha is written as
    /// is.
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        texture_bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("../shader.wgsl"));
        let blendable = surface_format
            .guaranteed_format_features(device.features())
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE);

        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Image Uniform Bind Group Layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Image Pipeline Layout"),
            bind_group_layouts: &[
                Some(&uniform_bind_group_layout),
                Some(texture_bind_group_layout),
            ],
            immediate_size: 0,
        });

        let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Image Pipeline"),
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
                    blend: blendable.then_some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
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
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            render_pipeline,
            uniform_layout: uniform_bind_group_layout,
            slots: Vec::new(),
        }
    }

    /// Send the uniforms of the images to draw, one slot each, to the GPU.
    /// A slot whose uniform is unchanged is not sent again.
    pub fn update_uniforms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uniforms: &[ImageUniform],
    ) {
        while self.slots.len() < uniforms.len() {
            // `COPY_DST` lets the queue update it in place.
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Image Uniform Buffer"),
                size: std::mem::size_of::<ImageUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Image Uniform Bind Group"),
                layout: &self.uniform_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            self.slots.push(UniformSlot {
                buffer,
                bind_group,
                uniform: None,
            });
        }
        for (slot, uniform) in self.slots.iter_mut().zip(uniforms) {
            if slot.uniform.as_ref() != Some(uniform) {
                queue.write_buffer(&slot.buffer, 0, bytemuck::bytes_of(uniform));
                slot.uniform = Some(*uniform);
            }
        }
    }

    /// Draw an image's rectangle with the uniform in `slot`. Four vertices
    /// make it, so no vertex buffer is needed; the shader places them from
    /// the built-in vertex index.
    pub fn render(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        slot: usize,
        texture: &GfxTexture,
    ) {
        let Some(slot) = self.slots.get(slot) else {
            return;
        };
        render_pass.set_pipeline(&self.render_pipeline);
        render_pass.set_bind_group(0, &slot.bind_group, &[]);
        render_pass.set_bind_group(1, texture.bind_group(), &[]);
        render_pass.draw(0..4, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use naga::{Expression, Literal, TypeInner};
    use theia_core::color::{
        HLG_SYSTEM_GAMMA, PQ_SCRGB_SCALE, SDR_LOOK_BLACK, SDR_LOOK_FADE_EXPONENT,
        SDR_LOOK_FADE_START, SDR_LOOK_FADE_STRENGTH,
    };

    use super::*;

    fn shader() -> naga::Module {
        naga::front::wgsl::parse_str(include_str!("../shader.wgsl")).expect("shader parses")
    }

    /// NFR-5.2: the Rust uniform must have the shader's size and offsets.
    #[test]
    fn image_uniform_matches_shader_layout() {
        let module = shader();
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), TypeInner::Struct { members, span }) if name == "ImageUniform" => {
                    Some((members.clone(), *span))
                }
                _ => None,
            })
            .expect("shader declares ImageUniform");
        let offsets = members
            .iter()
            .map(|member| {
                (
                    member.name.clone().unwrap_or_default(),
                    member.offset as usize,
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(span as usize, size_of::<ImageUniform>());
        assert_eq!(
            offsets,
            [
                ("to_scrgb".to_owned(), offset_of!(ImageUniform, to_scrgb)),
                (
                    "luminance_weights".to_owned(),
                    offset_of!(ImageUniform, luminance_weights)
                ),
                ("transfer".to_owned(), offset_of!(ImageUniform, transfer)),
                ("gamma".to_owned(), offset_of!(ImageUniform, gamma)),
                ("scale".to_owned(), offset_of!(ImageUniform, scale)),
                (
                    "output_limit".to_owned(),
                    offset_of!(ImageUniform, output_limit)
                ),
                ("placement".to_owned(), offset_of!(ImageUniform, placement)),
                (
                    "texels_per_pixel".to_owned(),
                    offset_of!(ImageUniform, texels_per_pixel)
                ),
                (
                    "gain_weight".to_owned(),
                    offset_of!(ImageUniform, gain_weight)
                ),
                (
                    "gain_one_channel".to_owned(),
                    offset_of!(ImageUniform, gain_one_channel)
                ),
                ("_padding0".to_owned(), offset_of!(ImageUniform, _padding)),
                ("gain_min".to_owned(), offset_of!(ImageUniform, gain_min)),
                ("gain_max".to_owned(), offset_of!(ImageUniform, gain_max)),
                (
                    "gain_inverse_gamma".to_owned(),
                    offset_of!(ImageUniform, gain_inverse_gamma)
                ),
                (
                    "gain_offset_base".to_owned(),
                    offset_of!(ImageUniform, gain_offset_base)
                ),
                (
                    "gain_offset_alternate".to_owned(),
                    offset_of!(ImageUniform, gain_offset_alternate)
                ),
                ("sdr_look".to_owned(), offset_of!(ImageUniform, sdr_look)),
                (
                    "look_to_rec2020".to_owned(),
                    offset_of!(ImageUniform, look_to_rec2020)
                ),
                (
                    "look_from_rec2020".to_owned(),
                    offset_of!(ImageUniform, look_from_rec2020)
                ),
            ]
        );
    }

    #[test]
    fn placement_maps_pixels_to_device_coordinates() {
        let color = ColorDescription::srgb(theia_core::color::ColorOrigin::Embedded);
        let uniform = ImageUniform::new(&color, &Viewing::default(), Output::ScRgb).placed(
            [100.0, 50.0, 300.0, 150.0],
            [400, 200],
            0.5,
        );
        assert_eq!(uniform.placement, [-0.5, 0.5, 0.5, -0.5]);
        assert_eq!(uniform.texels_per_pixel, 2.0);
    }

    /// The shader's constants must equal the Rust ones. The GPU parity
    /// test would also catch a difference, but it needs a GPU.
    #[test]
    fn shader_constants_match_rust() {
        let module = shader();
        let constant = |name: &str| {
            let (_, constant) = module
                .constants
                .iter()
                .find(|(_, constant)| constant.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("shader defines {name}"));
            match module.global_expressions[constant.init] {
                Expression::Literal(literal) => literal,
                ref other => panic!("{name} is {other:?}"),
            }
        };
        assert_eq!(constant("TRANSFER_SRGB"), Literal::U32(transfer_id::SRGB));
        assert_eq!(constant("TRANSFER_GAMMA"), Literal::U32(transfer_id::GAMMA));
        assert_eq!(constant("TRANSFER_BT709"), Literal::U32(transfer_id::BT709));
        assert_eq!(
            constant("TRANSFER_LINEAR"),
            Literal::U32(transfer_id::LINEAR)
        );
        assert_eq!(constant("TRANSFER_PQ"), Literal::U32(transfer_id::PQ));
        assert_eq!(constant("TRANSFER_HLG"), Literal::U32(transfer_id::HLG));
        assert_eq!(constant("TRANSFER_ICC"), Literal::U32(transfer_id::ICC));
        assert_eq!(constant("HLG_SYSTEM_GAMMA"), Literal::F32(HLG_SYSTEM_GAMMA));
        assert_eq!(constant("PQ_SCRGB_SCALE"), Literal::F32(PQ_SCRGB_SCALE));
        assert_eq!(
            constant("SDR_LOOK_FADE_STRENGTH"),
            Literal::F32(SDR_LOOK_FADE_STRENGTH)
        );
        assert_eq!(
            constant("SDR_LOOK_FADE_START"),
            Literal::F32(SDR_LOOK_FADE_START)
        );
        assert_eq!(
            constant("SDR_LOOK_FADE_EXPONENT"),
            Literal::F32(SDR_LOOK_FADE_EXPONENT)
        );
        assert_eq!(constant("SDR_LOOK_BLACK"), Literal::F32(SDR_LOOK_BLACK));
    }
}
