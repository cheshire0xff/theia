//! FR-2.4: the image shader must give the same output as the CPU reference,
//! `ColorDescription::display`, for every transfer. Each case renders a row
//! of sample pixels into a float target and reads it back. Skipped when no
//! GPU adapter is available; an adapter that can't start a device fails.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use half::f16;

use theia_codecs::{
    DecodedImage, DifferenceMap, GainMap, GainMapMetadata, Samples, SourceFormat, SourceInfo,
    load_image_from_path,
};
use theia_core::color::{
    ColorDescription, ColorOrigin, DifferenceStep, GainMapParams, MAP_NOTHING, Output, Primaries,
    SCRGB_WHITE_NITS, SdrHighlights, Transfer, Viewing, map_light, map_pixel, srgb_eotf,
};
use theia_render_wgpu::gfx::difference_map::{GfxMap, MapPipeline, MapUniform};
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
    let mut pipeline = HdrPipeline::new(&gpu.device, wgpu::TextureFormat::Rgba32Float, layout);
    pipeline.update_uniforms(&gpu.device, &gpu.queue, std::slice::from_ref(uniform));
    render_row(gpu, width, |pass| pipeline.render(pass, 0, texture))
}

/// Draw into a one-row float target `width` pixels wide, black at first.
fn render_row(
    gpu: &Gpu,
    width: u32,
    draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
) -> Vec<[f32; 4]> {
    let Gpu { device, queue, .. } = gpu;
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
        draw(&mut pass);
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
        gain_map: None,
        source: SourceInfo {
            has_alpha: true,
            ..SourceInfo::new(SourceFormat::Png, 16)
        },
    }
}

/// FR-3.8: the shader's SDR look matches theia-core's, in SDR preview on
/// an HDR surface and on an SDR surface. The PQ row runs from black to
/// 10,000 nits, so it crosses the curve, the fade and the clipping.
#[test]
fn sdr_look_matches_cpu_reference() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
    let image = test_image(u16_samples(), color);
    let preview = Viewing {
        sdr_white_nits: 250.0,
        exposure_stops: 0.5,
        sdr_preview: true,
        ..Viewing::default()
    };
    for (viewing, output, top_nits) in [
        (preview, Output::ScRgb, 1500.0),
        (Viewing::default(), Output::Sdr, 600.0),
    ] {
        let look = viewing
            .sdr_look(output, true, Some(top_nits))
            .expect("tone curve is the default");
        let uniform = ImageUniform::new(&image.color, &viewing, output).with_sdr_look(
            Some(&look),
            &viewing,
            output,
        );
        let rendered = render(&gpu, &image, &uniform, WIDTH);
        let mut worst = 0.0f32;
        for (pixel, gpu_value) in rendered.iter().enumerate() {
            let input = gpu_input(&gpu, &image.samples, pixel);
            let expected = image.color.display_with_gain(
                [input[0], input[1], input[2]],
                None,
                &viewing,
                output,
                Some(&look),
            );
            for channel in 0..3 {
                let error = (gpu_value[channel] - expected[channel]).abs()
                    / expected[channel].abs().max(1.0e-2);
                worst = worst.max(error);
                assert!(
                    error <= 2.0e-3 * gpu.slack,
                    "{output:?}, pixel {pixel} channel {channel}: GPU {} vs CPU {}",
                    gpu_value[channel],
                    expected[channel]
                );
            }
        }
        println!("SDR look, {output:?}: worst relative error {worst:.2e}");
    }
}

/// The strip's previews are dimmed beside the image on screen. It is the
/// finished light that dims, so on an SDR screen too, where the brightest
/// pixels are held at white, they dim as the others do.
#[test]
fn a_dimmed_image_is_its_finished_light_scaled() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
    let image = test_image(u16_samples(), color);
    let viewing = Viewing::default();
    let look = viewing.sdr_look(Output::Sdr, true, Some(1000.0));
    for (output, look) in [
        (Output::ScRgb, None),
        (Output::Sdr, None),
        (Output::Sdr, look.as_ref()),
    ] {
        let uniform =
            ImageUniform::new(&image.color, &viewing, output).with_sdr_look(look, &viewing, output);
        let whole = render(&gpu, &image, &uniform, WIDTH);
        let dimmed = render(&gpu, &image, &uniform.dimmed(0.25), WIDTH);
        let brightest = |pixels: &[[f32; 4]]| {
            let channels = pixels.iter().flat_map(|pixel| &pixel[..3]);
            channels.copied().fold(0.0, f32::max)
        };
        assert!(brightest(&whole) >= 0.9, "{output:?}: some of it is bright");
        for (pixel, (whole, dimmed)) in whole.iter().zip(&dimmed).enumerate() {
            for channel in 0..3 {
                let error = (dimmed[channel] - 0.25 * whole[channel]).abs();
                assert!(
                    error <= 1.0e-5 * whole[channel].abs().max(1.0),
                    "{output:?}, pixel {pixel} channel {channel}: {} of {}",
                    dimmed[channel],
                    whole[channel]
                );
            }
            assert_eq!(dimmed[3], whole[3], "{output:?}, pixel {pixel}: alpha");
        }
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
        sdr_highlights: SdrHighlights::Clip,
        full_gain_map: false,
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

/// FR-6.4: a map of Difference shows what `map_light` gives for the map
/// pixels under each target pixel: one to one, shrunk by a whole number and
/// by a fraction, and enlarged. Nothing is drawn where nothing is compared.
#[test]
fn difference_maps_match_cpu_reference() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    // Differences from 0 to 64 in no order, with a gap in the middle.
    let pixels: Vec<[u8; 2]> = (0..WIDTH)
        .map(|index| match index {
            24..32 => MAP_NOTHING,
            _ => {
                let difference = 64.0 * ((index * 37 % 64) as f32 / 63.0).powi(4);
                map_pixel(difference, 4.0 * index as f32)
            }
        })
        .collect();
    let map = DifferenceMap {
        width: WIDTH,
        height: 1,
        pixels: pixels.clone(),
    };
    let layout = GfxMap::create_bind_group_layout(&gpu.device);
    let pipeline = MapPipeline::new(&gpu.device, wgpu::TextureFormat::Rgba32Float, &layout);
    let on_gpu = GfxMap::from_map(&gpu.device, &gpu.queue, &layout, &map).expect("fits");
    let white = 203.0 / SCRGB_WHITE_NITS;
    // Every step and the gaps have to show up, or the test checks little.
    let mut seen = Vec::new();
    for width in [WIDTH, 32, 16, 40, 23, 2 * WIDTH] {
        let scale = width as f32 / WIDTH as f32;
        let uniform = MapUniform::new([0.0, 0.0, width as f32, 1.0], [width, 1], scale, white);
        on_gpu.place(&gpu.queue, &uniform);
        let rendered = render_row(&gpu, width, |pass| pipeline.render(pass, &on_gpu));
        for (at, gpu_value) in rendered.iter().enumerate() {
            let (low, high) = (at as f32 / scale, (at + 1) as f32 / scale);
            let covered: Vec<_> = pixels
                .iter()
                .enumerate()
                .map(|(x, pixel)| {
                    let part = high.min(x as f32 + 1.0) - low.max(x as f32);
                    (*pixel, part)
                })
                .filter(|(_, part)| *part > 0.01)
                .collect();
            let expected = map_light(&covered);
            // The background shows through where nothing is drawn.
            let [r, g, b] = expected.unwrap_or_default().map(|light| light * white);
            for (channel, expected) in [r, g, b, 1.0].into_iter().enumerate() {
                assert!(
                    (gpu_value[channel] - expected).abs() <= 1.0e-3 * gpu.slack,
                    "{width} wide, pixel {at} channel {channel}: GPU {} vs CPU {expected}",
                    gpu_value[channel],
                );
            }
            let step = expected.map(|light| {
                DifferenceStep::ALL.into_iter().rfind(|step| {
                    light == step.srgb().map(|code| srgb_eotf(f32::from(code) / 255.0))
                })
            });
            if !seen.contains(&step) {
                seen.push(step);
            }
        }
    }
    // Four colors, the grays and nothing.
    assert_eq!(seen.len(), 6, "{seen:?}");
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
            sdr_highlights: SdrHighlights::Clip,
            full_gain_map: false,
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

/// A gain map `width` pixels wide over the test row, with `channels`
/// channels of distinct values and numbers that exercise every part of the
/// formula: gamma, negative gain and unequal offsets.
fn test_gain_map(width: u32, channels: u8) -> GainMap {
    let value = |index: u32, channel: u32| ((index * 255 / (width - 1) + channel * 70) % 256) as u8;
    let samples = (0..width)
        .flat_map(|index| match channels {
            1 => vec![value(index, 0)],
            _ => vec![value(index, 0), value(index, 1), value(index, 2), 255],
        })
        .collect();
    GainMap {
        width,
        height: 1,
        channels,
        samples,
        params: GainMapParams {
            min_stops: [-0.5, 0.0, 0.25],
            max_stops: [3.0, 4.0, 5.0],
            gamma: [0.5, 1.0, 2.0],
            offset_base: [1.0 / 64.0, 0.02, 0.01],
            offset_alternate: [1.0 / 64.0, 0.01, 0.03],
            base_headroom: 0.0,
            alternate_headroom: 4.0,
        },
        metadata: GainMapMetadata::Iso,
    }
}

/// Render `image` with `weight` of its gain map and compare every pixel
/// with the CPU reference.
fn check_gain(
    gpu: &Gpu,
    name: &str,
    image: &DecodedImage,
    weight: f32,
    output: Output,
    tolerance: f32,
) {
    let viewing = Viewing {
        sdr_white_nits: 250.0,
        exposure_stops: 0.5,
        ..Viewing::default()
    };
    let map = image.gain_map.as_ref().expect("the test image has a map");
    let uniform = ImageUniform::new(&image.color, &viewing, output).with_gain_map(map, weight);
    let rendered = render(gpu, image, &uniform, image.width);
    let mut worst = 0.0f32;
    for (pixel, gpu_value) in rendered.iter().enumerate() {
        let input = gpu_input(gpu, &image.samples, pixel);
        let expected = image.color.display_with_gain(
            [input[0], input[1], input[2]],
            image.pixel_gain(pixel as u32, 0, weight),
            &viewing,
            output,
            None,
        );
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
    }
    println!("{name}: worst relative error {worst:.2e}");
}

/// FR-1.7: the shader applies a gain map as `GainMapParams::apply` does.
#[test]
fn gain_maps_match_cpu_reference() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let base = |map: GainMap| DecodedImage {
        gain_map: Some(map),
        ..test_image(
            u8_samples(),
            ColorDescription::new(Primaries::DISPLAY_P3, Transfer::Srgb, ColorOrigin::Embedded),
        )
    };
    for (name, image) in [
        ("three channels", base(test_gain_map(WIDTH, 3))),
        ("one channel", base(test_gain_map(WIDTH, 1))),
    ] {
        for weight in [1.0, 0.4] {
            for output in [Output::ScRgb, Output::Sdr] {
                check_gain(&gpu, name, &image, weight, output, 1.0e-3);
            }
        }
    }
    // A map a quarter of the image's width is blended between its pixels.
    // GPUs blend with a few bits of precision, so the tolerance is wider.
    let image = base(test_gain_map(WIDTH / 4, 3));
    check_gain(
        &gpu,
        "quarter-width map",
        &image,
        1.0,
        Output::ScRgb,
        1.0e-2,
    );
}

/// FR-1.7: the HDR chart's Ultra HDR file shows its 1000-nit word near
/// 1000 nits when the display has room for the whole map, and fitted to the
/// display, as other viewers show it, on a 1000-nit display.
#[test]
fn ultra_hdr_chart_word_reaches_1000_nits() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets");
    let ultra = load_image_from_path(&assets.join("hdr-chart-ultrahdr.jpg")).expect("decodes");
    let pq = load_image_from_path(&assets.join("hdr-chart-pq.png")).expect("decodes");
    let map = ultra.gain_map.as_ref().expect("the chart has a map");
    assert_eq!((map.width, map.height), (ultra.width, ultra.height));
    let width = ultra.width;
    let pq_nits = |x: u32, y: u32| {
        let [r, g, b, _] = pq.pixel(x, y).unwrap();
        pq.color.read([r, g, b], 203.0).nits
    };
    let at_1000 = |x: u32, y: u32| (pq_nits(x, y) - 1000.0).abs() < 10.0;
    // The row through most of the word.
    let row = (0..ultra.height)
        .max_by_key(|&y| (0..width).filter(|&x| at_1000(x, y)).count())
        .unwrap();
    let start = (row * width) as usize;
    let Samples::U8(samples) = &ultra.samples else {
        panic!("an 8-bit JPEG")
    };
    let line = DecodedImage {
        path: "chart row".into(),
        width,
        height: 1,
        samples: Samples::U8(samples[start * 4..(start + width as usize) * 4].to_vec()),
        color: ultra.color.clone(),
        gain_map: Some(GainMap {
            height: 1,
            samples: map.samples[start..start + width as usize].to_vec(),
            ..map.clone()
        }),
        source: ultra.source.clone(),
    };
    // Pixels well inside the word's 1000-nit strokes.
    let inside: Vec<u32> = (2..width - 2)
        .filter(|&x| (x - 2..=x + 2).all(|x| at_1000(x, row)))
        .collect();
    assert!(inside.len() > 20, "{} pixels at 1000 nits", inside.len());

    let viewing = Viewing::default();
    let median_nits = |peak: f32| {
        let weight = viewing.gain_map_weight(&map.params, Some(peak));
        let uniform =
            ImageUniform::new(&line.color, &viewing, Output::ScRgb).with_gain_map(map, weight);
        let rendered = render(&gpu, &line, &uniform, width);
        let weights = Primaries::SRGB.luminance_weights();
        let mut nits: Vec<f32> = inside
            .iter()
            .map(|&x| {
                let [r, g, b, _] = rendered[x as usize];
                SCRGB_WHITE_NITS
                    * (r * weights[0] as f32 + g * weights[1] as f32 + b * weights[2] as f32)
            })
            .collect();
        nits.sort_by(f32::total_cmp);
        nits[nits.len() / 2]
    };
    // Room for all 5.6 stops: the word at its own brightness.
    let full = median_nits(10_000.0);
    println!("word: {full} nits with full headroom");
    assert!(
        (full - 1000.0).abs() < 15.0,
        "{full} nits with full headroom"
    );
    // A 1000-nit display has 2.3 of the 5.6 stops, so 41% of each pixel's
    // gain applies: (1 + 1/64) x 2^(2.275 x 0.411) - 1/64 of SDR white.
    let fitted = median_nits(1000.0);
    println!("word: {fitted} nits on a 1000-nit display");
    assert!(
        (fitted - 391.0).abs() < 8.0,
        "{fitted} nits on a 1000-nit display"
    );
}
