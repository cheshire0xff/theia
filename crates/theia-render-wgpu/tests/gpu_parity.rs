//! FR-2.4: the image shader must give the same output as the CPU reference,
//! `ColorDescription::display`, for every transfer. Each case renders a row
//! of sample pixels into a float target and reads it back. Skipped when no
//! GPU adapter is available; an adapter that can't start a device fails.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use half::f16;

use theia_codecs::{DecodedImage, Samples, SourceFormat, SourceInfo, load_image_from_path};
use theia_core::color::{ColorDescription, ColorOrigin, Output, Primaries, Transfer, Viewing};
use theia_render_wgpu::gfx::pipeline::{HdrPipeline, ImageUniform};
use theia_render_wgpu::gfx::texture::{GfxTexture, PackedUploader, optional_features};

/// 64 RGBA32F pixels make a 1024-byte row, a multiple of the 256 bytes a
/// texture-to-buffer copy needs.
const WIDTH: u32 = 64;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// What the tolerances are multiplied by. Software adapters, such as
    /// Mesa's lavapipe in CI, approximate `pow` more loosely than GPUs: the
    /// PQ curve is off by about 1.5e-3 there, against 2e-6 on a GPU. A
    /// shader bug is far larger than either.
    slack: f32,
    /// Held until the test ends; declared last, so the device goes first.
    _turn: MutexGuard<'static, ()>,
}

/// One GPU test at a time. Mesa's software driver (lavapipe), which CI
/// uses, sometimes crashed with several tests at work on their own devices
/// at once (seen 2026-12-05).
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Wait for this test's turn. A test that panicked still hands it on.
fn turn() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner)
}

fn gpu() -> Option<Gpu> {
    let turn = turn();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let info = adapter.get_info();
    println!("adapter: {} ({:?})", info.name, info.device_type);
    let slack = if info.device_type == wgpu::DeviceType::Cpu {
        10.0
    } else {
        1.0
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: adapter.features() & optional_features(),
        ..Default::default()
    }))
    .expect("the GPU adapter starts a device");
    Some(Gpu {
        device,
        queue,
        slack,
        _turn: turn,
    })
}

/// Render into a one-row float target `width` pixels wide.
fn render(gpu: &Gpu, image: &DecodedImage, uniform: &ImageUniform, width: u32) -> Vec<[f32; 4]> {
    let layout = GfxTexture::create_bind_group_layout(&gpu.device);
    let texture =
        GfxTexture::from_image(&gpu.device, &gpu.queue, &layout, image).expect("test image fits");
    render_texture(gpu, &layout, &texture, uniform, width)
}

/// Render an uploaded texture into a one-row float target `width` pixels
/// wide.
fn render_texture(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    texture: &GfxTexture,
    uniform: &ImageUniform,
    width: u32,
) -> Vec<[f32; 4]> {
    let Gpu { device, queue, .. } = gpu;
    let mut pipeline = HdrPipeline::new(device, wgpu::TextureFormat::Rgba32Float, layout);
    pipeline.update_uniforms(device, queue, std::slice::from_ref(uniform));

    let size = wgpu::Extent3d {
        width,
        height: 1,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Parity Target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    // A texture-to-buffer copy needs rows in multiples of 256 bytes.
    let row_bytes = (width * 16).next_multiple_of(256);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Parity Readback"),
        size: u64::from(row_bytes),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Parity Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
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
        pipeline.render(&mut pass, 0, texture);
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: Some(1),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);

    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| {
        result.expect("readback buffer maps");
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("GPU finishes");
    let bytes = slice.get_mapped_range().expect("readback buffer is mapped");
    bytemuck::cast_slice::<u8, f32>(&bytes).as_chunks::<4>().0[..width as usize].to_vec()
}

fn test_image(samples: Samples, color: ColorDescription) -> DecodedImage {
    DecodedImage {
        path: "parity".into(),
        width: WIDTH,
        height: 1,
        samples,
        color,
        source: SourceInfo {
            has_alpha: true,
            ..SourceInfo::new(SourceFormat::Png, 16)
        },
    }
}

/// A row of distinct colors from black to white, with differing channels so
/// the gamut matrix matters. Alpha falls from 1 to 0.
fn ramp(index: u32) -> [f32; 4] {
    let t = index as f32 / (WIDTH - 1) as f32;
    [t, t * t, 1.0 - t * 0.5, 1.0 - t]
}

fn u8_samples() -> Samples {
    Samples::U8(
        (0..WIDTH)
            .flat_map(|index| ramp(index).map(|value| (value * 255.0).round() as u8))
            .collect(),
    )
}

fn u16_samples() -> Samples {
    Samples::U16(
        (0..WIDTH)
            .flat_map(|index| ramp(index).map(|value| (value * 65535.0).round() as u16))
            .collect(),
    )
}

/// What the shader receives for each sample: 16-bit integers go up as
/// 16-bit float when the device lacks 16-bit normalized textures.
fn gpu_input(gpu: &Gpu, samples: &Samples, pixel: usize) -> [f32; 4] {
    let value = samples.rgba(pixel);
    let unorm16 = gpu
        .device
        .features()
        .contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM);
    match samples {
        Samples::U16(_) if !unorm16 => value.map(|channel| f16::from_f32(channel).to_f32()),
        _ => value,
    }
}

fn check(
    gpu: &Gpu,
    name: &str,
    image: &DecodedImage,
    viewing: Viewing,
    output: Output,
    tolerance: f32,
) {
    let uniform = ImageUniform::new(&image.color, &viewing, output);
    let rendered = render(gpu, image, &uniform, WIDTH);
    let mut worst = 0.0f32;
    for (pixel, gpu_value) in rendered.iter().enumerate() {
        let input = gpu_input(gpu, &image.samples, pixel);
        let expected = image
            .color
            .display([input[0], input[1], input[2]], &viewing, output);
        for channel in 0..3 {
            let error = (gpu_value[channel] - expected[channel]).abs()
                / expected[channel].abs().max(1.0e-2);
            worst = worst.max(error);
            assert!(
                error <= tolerance * gpu.slack,
                "{name}, pixel {pixel} channel {channel}: GPU {} vs CPU {}",
                gpu_value[channel],
                expected[channel]
            );
        }
        assert!((gpu_value[3] - input[3]).abs() < 1.0e-6, "{name}: alpha");
    }
    println!("{name}: worst relative error {worst:.2e}");
}

#[test]
fn shader_matches_cpu_reference() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let viewing = Viewing {
        sdr_white_nits: 250.0,
        exposure_stops: 0.5,
        sdr_preview: false,
    };
    let tagged =
        |primaries, transfer| ColorDescription::new(primaries, transfer, ColorOrigin::Embedded);

    let cases = [
        (
            "sRGB 8-bit",
            u8_samples(),
            tagged(Primaries::SRGB, Transfer::Srgb),
        ),
        ("unknown 8-bit", u8_samples(), ColorDescription::unknown()),
        (
            "gamma 2.2 P3",
            u8_samples(),
            tagged(Primaries::DISPLAY_P3, Transfer::Gamma(2.2)),
        ),
        (
            "BT.709 curve Rec.2020",
            u16_samples(),
            tagged(Primaries::REC2020, Transfer::Bt709),
        ),
        (
            "PQ Rec.2020",
            u16_samples(),
            tagged(Primaries::REC2020, Transfer::Pq),
        ),
        (
            "HLG Rec.2020",
            u16_samples(),
            tagged(Primaries::REC2020, Transfer::Hlg),
        ),
        (
            "linear relative",
            u16_samples(),
            tagged(Primaries::SRGB, Transfer::Linear),
        ),
    ];
    for (name, samples, color) in cases {
        let image = test_image(samples, color);
        check(&gpu, name, &image, viewing, Output::ScRgb, 1.0e-3);
        check(&gpu, name, &image, viewing, Output::Sdr, 1.0e-3);
    }

    // Floating-point scRGB with negative and HDR values.
    let scrgb = Samples::F16(
        (0..WIDTH)
            .flat_map(|index| {
                let [r, g, b, a] = ramp(index);
                [r * 40.0 - 0.5, g * 12.0, b * 3.0, a].map(f16::from_f32)
            })
            .collect(),
    );
    let image = test_image(scrgb, tagged(Primaries::SRGB, Transfer::LinearScrgb));
    check(
        &gpu,
        "linear scRGB float",
        &image,
        viewing,
        Output::ScRgb,
        1.0e-3,
    );

    // SDR preview limits the output to SDR white and clips negatives.
    let preview = Viewing {
        sdr_preview: true,
        ..viewing
    };
    check(
        &gpu,
        "linear scRGB float, SDR preview",
        &image,
        preview,
        Output::ScRgb,
        1.0e-3,
    );
    let pq = test_image(u16_samples(), tagged(Primaries::REC2020, Transfer::Pq));
    check(&gpu, "PQ, SDR preview", &pq, preview, Output::ScRgb, 1.0e-3);
    check(&gpu, "PQ, SDR preview", &pq, preview, Output::Sdr, 1.0e-3);

    // ICC tone curves from a real Display P3 profile. The GPU reads them from
    // a 16-bit float table, so the tolerance is wider.
    let p3 = load_image_from_path(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets/P3-sRGB-color-ring.png"),
    )
    .expect("P3 asset decodes");
    assert!(matches!(p3.color.transfer, Transfer::Icc(_)));
    let image = test_image(u8_samples(), p3.color);
    check(
        &gpu,
        "ICC Display P3",
        &image,
        viewing,
        Output::ScRgb,
        3.0e-3,
    );
}

/// Shrunk to half its width, each target pixel averages two texels in
/// linear light, weighted by alpha, as the CPU does here.
#[test]
fn shrinking_averages_linear_light() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let viewing = Viewing::default();
    let image = test_image(
        u16_samples(),
        ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded),
    );
    let half = WIDTH / 2;
    let uniform = ImageUniform::new(&image.color, &viewing, Output::ScRgb).placed(
        [0.0, 0.0, half as f32, 1.0],
        [half, 1],
        0.5,
    );
    let rendered = render(&gpu, &image, &uniform, half);
    for (pixel, gpu_value) in rendered.iter().enumerate() {
        let pair = [pixel * 2, pixel * 2 + 1].map(|index| {
            let input = gpu_input(&gpu, &image.samples, index);
            let shown =
                image
                    .color
                    .display([input[0], input[1], input[2]], &viewing, Output::ScRgb);
            (shown, input[3])
        });
        let alpha = (pair[0].1 + pair[1].1) / 2.0;
        for channel in 0..3 {
            let expected = if alpha > 0.0 {
                (pair[0].0[channel] * pair[0].1 + pair[1].0[channel] * pair[1].1) / 2.0 / alpha
            } else {
                0.0
            };
            let error = (gpu_value[channel] - expected).abs() / expected.abs().max(1.0e-2);
            assert!(
                error <= 1.0e-3 * gpu.slack,
                "pixel {pixel} channel {channel}: GPU {} vs CPU {expected}",
                gpu_value[channel]
            );
        }
        assert!(
            (gpu_value[3] - alpha).abs() < 1.0e-6,
            "pixel {pixel}: alpha"
        );
    }
}

/// Library thumbnails: packed 10-bit PQ in Rec.2020 draws as the CPU
/// reference shows those codes, relative thumbnails moved by exposure as
/// the library draws them.
#[test]
fn packed_thumbnails_match_cpu_reference() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let codes: Vec<[u16; 4]> = (0..WIDTH)
        .map(|index| {
            let code = |value: f32| (value * 1023.0).round() as u16;
            let [red, green, blue, _] = ramp(index);
            [code(red), code(green), code(blue), 3]
        })
        .collect();
    let pixels: Vec<u32> = codes
        .iter()
        .map(|[red, green, blue, alpha]| {
            u32::from(*red)
                | u32::from(*green) << 10
                | u32::from(*blue) << 20
                | u32::from(*alpha) << 30
        })
        .collect();
    let layout = GfxTexture::create_bind_group_layout(&gpu.device);
    let uploader = PackedUploader::new(&gpu.device, &gpu.queue);
    let texture = uploader
        .upload(&gpu.device, &gpu.queue, &layout, [WIDTH, 1], &pixels)
        .expect("fits");
    let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
    for viewing in [
        Viewing::default(),
        Viewing {
            sdr_white_nits: 300.0,
            exposure_stops: (300.0f32 / 203.0).log2(),
            sdr_preview: false,
        },
    ] {
        for output in [Output::ScRgb, Output::Sdr] {
            let uniform = ImageUniform::new(&color, &viewing, output);
            let rendered = render_texture(&gpu, &layout, &texture, &uniform, WIDTH);
            for (pixel, gpu_value) in rendered.iter().enumerate() {
                let input = codes[pixel].map(|code| f32::from(code) / 1023.0);
                let expected = color.display([input[0], input[1], input[2]], &viewing, output);
                for channel in 0..3 {
                    let error = (gpu_value[channel] - expected[channel]).abs()
                        / expected[channel].abs().max(1.0e-2);
                    assert!(
                        error <= 2.0e-3 * gpu.slack,
                        "pixel {pixel} channel {channel}: GPU {} vs CPU {}",
                        gpu_value[channel],
                        expected[channel]
                    );
                }
                assert!((gpu_value[3] - 1.0).abs() < 1.0e-6, "alpha");
            }
        }
    }
}
