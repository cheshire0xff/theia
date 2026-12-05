use std::borrow::Cow;
use std::fmt::{Display, Formatter};

use half::f16;

use theia_codecs::{DecodedImage, GainMap, Samples};
use theia_core::color::{ICC_TRANSFER_LUT_SIZE, Transfer};

/// The device features the viewer asks for when the adapter has them.
/// 16-bit normalized textures let 10 to 16-bit images upload without
/// conversion; without them those images go up as 16-bit float.
pub fn optional_features() -> wgpu::Features {
    wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
}

/// An image wider or taller than the GPU's largest texture.
#[derive(Clone, Copy, Debug)]
pub struct TooLargeForGpu {
    pub width: u32,
    pub height: u32,
    pub limit: u32,
}

impl Display for TooLargeForGpu {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}x{} is larger than this GPU's {}-pixel texture limit",
            self.width, self.height, self.limit
        )
    }
}

impl std::error::Error for TooLargeForGpu {}

pub struct GfxTexture {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,
}

impl GfxTexture {
    pub fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        let float_texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Image Texture Bind Group Layout"),
            entries: &[
                float_texture(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                float_texture(2),
                float_texture(3),
            ],
        })
    }

    /// Upload an image's samples at their native depth. The shader decodes
    /// them, so the texture formats are plain normalized or float formats,
    /// never sRGB ones.
    pub fn from_image(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bind_group_layout: &wgpu::BindGroupLayout,
        image: &DecodedImage,
    ) -> Result<Self, TooLargeForGpu> {
        let limit = device.limits().max_texture_dimension_2d;
        if image.width > limit || image.height > limit {
            return Err(TooLargeForGpu {
                width: image.width,
                height: image.height,
                limit,
            });
        }
        let (format, bytes) = upload_format(&image.samples, device.features());
        let size = wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes_per_pixel = format
            .block_copy_size(None)
            .expect("uncompressed color format");
        queue.write_texture(
            texture.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(
                    image
                        .width
                        .checked_mul(bytes_per_pixel)
                        .expect("image row is too wide for a texture upload"),
                ),
                rows_per_image: Some(image.height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let transfer_view = create_transfer_lut(device, queue, &image.color.transfer);
        let gain_view = match &image.gain_map {
            Some(map) => create_gain_map(device, queue, map),
            None => create_no_gain_map(device, queue),
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Image Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Image Texture Bind Group"),
            layout: bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&transfer_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&gain_view),
                },
            ],
        });

        Ok(Self {
            texture,
            view,
            sampler,
            bind_group,
            width: image.width,
            height: image.height,
        })
    }

    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }
}

/// Uploads packed RGB10A2 pixels, such as the library's thumbnails, as
/// they are: four bytes a pixel, which the shader reads like any 10-bit
/// image. The thumbnails share one sampler, one unused tone-curve table and
/// one unused gain map, so hundreds of them cost no more than their pixels.
pub struct PackedUploader {
    sampler: wgpu::Sampler,
    transfer_view: wgpu::TextureView,
    gain_view: wgpu::TextureView,
}

impl PackedUploader {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self {
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Thumbnail Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                ..Default::default()
            }),
            transfer_view: create_transfer_lut(device, queue, &Transfer::Pq),
            gain_view: create_no_gain_map(device, queue),
        }
    }

    /// Upload `width` by `height` pixels, rows top to bottom, each with red
    /// in its low 10 bits.
    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bind_group_layout: &wgpu::BindGroupLayout,
        [width, height]: [u32; 2],
        pixels: &[u32],
    ) -> Result<GfxTexture, TooLargeForGpu> {
        let limit = device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(TooLargeForGpu {
                width,
                height,
                limit,
            });
        }
        assert_eq!(
            pixels.len(),
            width as usize * height as usize,
            "one packed value a pixel"
        );
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Thumbnail"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgb10a2Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(pixels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Thumbnail Bind Group"),
            layout: bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.transfer_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.gain_view),
                },
            ],
        });
        Ok(GfxTexture {
            texture,
            view,
            sampler: self.sampler.clone(),
            bind_group,
            width,
            height,
        })
    }
}

/// The texture format for a set of samples, and the bytes to upload.
fn upload_format(
    samples: &Samples,
    features: wgpu::Features,
) -> (wgpu::TextureFormat, Cow<'_, [u8]>) {
    match samples {
        Samples::U8(values) => (wgpu::TextureFormat::Rgba8Unorm, Cow::Borrowed(values)),
        Samples::U16(values) if features.contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM) => (
            wgpu::TextureFormat::Rgba16Unorm,
            Cow::Borrowed(bytemuck::cast_slice(values)),
        ),
        Samples::U16(values) => {
            let converted = values
                .iter()
                .map(|value| f16::from_f32(f32::from(*value) / 65535.0))
                .collect::<Vec<_>>();
            (
                wgpu::TextureFormat::Rgba16Float,
                Cow::Owned(bytemuck::cast_slice(&converted).to_vec()),
            )
        }
        Samples::F16(values) => (
            wgpu::TextureFormat::Rgba16Float,
            Cow::Borrowed(bytemuck::cast_slice(values)),
        ),
    }
}

/// A gain map as stored: one 8-bit channel, or RGBA for three. The image
/// sampler's linear filter blends it where it is smaller than the image.
fn create_gain_map(device: &wgpu::Device, queue: &wgpu::Queue, map: &GainMap) -> wgpu::TextureView {
    let format = if map.channels == 1 {
        wgpu::TextureFormat::R8Unorm
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let size = wgpu::Extent3d {
        width: map.width,
        height: map.height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Gain Map"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &map.samples,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(map.width * map.bytes_per_pixel() as u32),
            rows_per_image: Some(map.height),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// One texel in place of a gain map, for images without one; the shader
/// never reads it.
fn create_no_gain_map(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("No Gain Map"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &[0],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(1),
            rows_per_image: Some(1),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// A one-row lookup texture with the image's ICC tone curves, or an identity
/// ramp when it has none (the shader then never reads it).
fn create_transfer_lut(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    transfer: &Transfer,
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: ICC_TRANSFER_LUT_SIZE as u32,
        height: 1,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ICC Tone Curve LUT"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let samples = match transfer {
        Transfer::Icc(curves) => curves.texture_samples(),
        _ => (0..ICC_TRANSFER_LUT_SIZE)
            .flat_map(|index| {
                let value = index as f32 / (ICC_TRANSFER_LUT_SIZE - 1) as f32;
                [value, value, value, 1.0]
            })
            .collect(),
    };
    let samples = samples.into_iter().map(f16::from_f32).collect::<Vec<_>>();
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&samples),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((ICC_TRANSFER_LUT_SIZE * 4 * std::mem::size_of::<f16>()) as u32),
            rows_per_image: Some(1),
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}
