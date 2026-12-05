//! The UI layer's composite: the UI over the images, with the images held to
//! the UI's white where the UI covers them. Each case fills the images and
//! the UI with one color, composites them into a float target and reads a
//! pixel back. Skipped when no GPU adapter is available.

use theia_render_wgpu::gfx::ui_layer::UiLayer;

/// 64 RGBA32F pixels make a 1024-byte row, a multiple of the 256 bytes a
/// texture-to-buffer copy needs.
const WIDTH: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// SDR white at 200 nits, in scRGB units.
const WHITE: f32 = 2.5;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("the GPU adapter starts a device");
    Some(Gpu { device, queue })
}

fn clear(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, color: wgpu::Color) {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(color),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}

/// The composite of images of linear light `image` under UI of `ui`,
/// premultiplied and sRGB-encoded as egui draws it.
fn composite(gpu: &Gpu, image: [f64; 3], ui: wgpu::Color) -> [f32; 3] {
    let Gpu { device, queue } = gpu;
    let mut layer = UiLayer::new(device, FORMAT, [WIDTH, 1]);
    layer.set_brightness(queue, WHITE);

    let size = wgpu::Extent3d {
        width: WIDTH,
        height: 1,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Composite Target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let row_bytes = WIDTH * 16;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Composite Readback"),
        size: u64::from(row_bytes),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let [r, g, b] = image;
    clear(
        &mut encoder,
        layer.image_view(),
        wgpu::Color { r, g, b, a: 1.0 },
    );
    clear(&mut encoder, layer.view(), ui);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Composite Pass"),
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
        layer.composite(&mut pass);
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
    let pixel = bytemuck::cast_slice::<u8, f32>(&bytes).as_chunks::<4>().0[0];
    [pixel[0], pixel[1], pixel[2]]
}

/// Black at `alpha` out of 255, as the 8-bit UI layer stores it.
fn black(alpha: u8) -> (wgpu::Color, f32) {
    let alpha = f32::from(alpha) / 255.0;
    (
        wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: f64::from(alpha),
        },
        alpha,
    )
}

fn assert_near(actual: [f32; 3], expected: [f32; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!(
            (actual - expected).abs() <= 1e-3 * expected.abs().max(1.0),
            "got {actual}, expected {expected}"
        );
    }
}

#[test]
fn ui_cover_holds_hdr_highlights_to_white() {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no GPU adapter");
        return;
    };
    // An orange highlight eight times brighter than white.
    let highlight = [20.0, 10.0, 5.0];
    let at_white = [WHITE, WHITE / 2.0, WHITE / 4.0];

    // Uncovered, it shows whole.
    assert_near(
        composite(&gpu, highlight, wgpu::Color::TRANSPARENT),
        [20.0, 10.0, 5.0],
    );

    // Under a pill, held to white with its hue kept, then darkened.
    let (pill, alpha) = black(158);
    assert_near(
        composite(&gpu, highlight, pill),
        at_white.map(|channel| channel * (1.0 - alpha)),
    );

    // Under a faint shadow, held in proportion to the cover.
    let (shadow, alpha) = black(26);
    let hold = alpha / 0.25;
    assert_near(
        composite(&gpu, highlight, shadow),
        [0, 1, 2].map(|i| {
            let light = highlight[i] as f32;
            (light + (at_white[i] - light) * hold) * (1.0 - alpha)
        }),
    );

    // Light already at or below white is only darkened.
    let (pill, alpha) = black(158);
    assert_near(
        composite(&gpu, [2.0, 1.0, 0.5], pill),
        [2.0, 1.0, 0.5].map(|channel| channel * (1.0 - alpha)),
    );

    // Opaque white UI shows at the UI's white.
    assert_near(composite(&gpu, highlight, wgpu::Color::WHITE), [WHITE; 3]);
}
