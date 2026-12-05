use theia_core::color::Output;

// This enum is application-level metadata. The wgpu configuration stores the
// actual format and color space, while this value gives the UI a readable name
// for the path that was selected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceMode {
    ScRgb,
    /// 10-bit BT.2100 PQ. The images are still drawn in linear scRGB, into
    /// a layer of their own; the last pass encodes them.
    Pq,
    SdrFallback,
}

impl SurfaceMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::ScRgb => "Rgba16Float (scRGB)",
            Self::Pq => "Rgb10a2Unorm (PQ)",
            Self::SdrFallback => "SDR Fallback",
        }
    }

    /// What the surface's 1.0 means for the image shader.
    pub const fn output(self) -> Output {
        match self {
            Self::ScRgb | Self::Pq => Output::ScRgb,
            Self::SdrFallback => Output::Sdr,
        }
    }
}

/// The HDR surface the app asks for. Which suits depends on the platform
/// (see theia-gui's `gpu::hdr_encoding`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HdrEncoding {
    /// Linear scRGB in 16-bit floats, where 1.0 is 80 nits.
    ScRgb,
    /// BT.2100 PQ in 10 bits.
    Pq,
}

// Keeping the selected configuration and its explanation together makes it
// difficult for the UI to report a mode that does not match the actual surface.
pub struct SurfaceSelection {
    pub config: wgpu::SurfaceConfiguration,
    pub mode: SurfaceMode,
}

// Inspect the adapter/surface intersection and choose the best configuration
// supported by this display and operating-system context: the HDR surface
// asked for if the surface supports it, otherwise SDR.
pub fn select_surface(
    surface: &wgpu::Surface<'_>,
    adapter: &wgpu::Adapter,
    width: u32,
    height: u32,
    hdr: Option<HdrEncoding>,
) -> Option<SurfaceSelection> {
    // Capabilities describe the formats, color spaces, presentation modes, and
    // alpha modes that this adapter can use with this particular surface.
    let capabilities = surface.get_capabilities(adapter);

    // A format alone is not enough for HDR. The surface must also advertise the
    // linear extended-sRGB color space for that format. `contains` checks a
    // bitflag in the color-space set returned by wgpu.
    let supports_scrgb = capabilities
        .formats
        .contains(&wgpu::TextureFormat::Rgba16Float)
        && capabilities
            .color_spaces(wgpu::TextureFormat::Rgba16Float)
            .contains(wgpu::SurfaceColorSpaces::EXTENDED_SRGB_LINEAR);

    // PQ needs no float format: the 10-bit values are PQ code values.
    let supports_pq = capabilities
        .color_spaces(wgpu::TextureFormat::Rgb10a2Unorm)
        .contains(wgpu::SurfaceColorSpaces::BT2100_PQ);

    let (format, color_space, mode) = if hdr == Some(HdrEncoding::Pq) && supports_pq {
        (
            wgpu::TextureFormat::Rgb10a2Unorm,
            wgpu::SurfaceColorSpace::Bt2100Pq,
            SurfaceMode::Pq,
        )
    } else if hdr.is_some() && supports_scrgb {
        // In linear scRGB, values above 1.0 are intentional. With a compatible
        // HDR display, wgpu and the operating system can map those values into
        // native headroom above the 80-nit SDR reference white. Also the
        // fallback when PQ was asked for but isn't offered: some HDR beats
        // none. Not the other way: the PQ pass sends white at the PQ
        // reference, which only a compositor that anchors it there expects.
        (
            wgpu::TextureFormat::Rgba16Float,
            wgpu::SurfaceColorSpace::ExtendedSrgbLinear,
            SurfaceMode::ScRgb,
        )
    } else {
        // SDR fallback is still useful on displays or backends that cannot
        // present FP16 scRGB. Prefer common sRGB formats in a stable order.
        let format = [
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ]
        .into_iter()
        .find(|format| capabilities.formats.contains(format))
        .or_else(|| {
            capabilities
                .formats
                .iter()
                .copied()
                .find(|format| format.is_srgb())
        })?;

        (
            format,
            wgpu::SurfaceColorSpace::Auto,
            SurfaceMode::SdrFallback,
        )
    };
    // The preferred mode avoids tearing and falls back to whatever mode the
    // surface advertises if AutoVsync is unavailable.
    let present_mode = capabilities
        .present_modes
        .iter()
        .copied()
        .find(|mode| *mode == wgpu::PresentMode::AutoVsync)
        .or_else(|| capabilities.present_modes.first().copied())?;
    let alpha_mode = capabilities.alpha_modes.first().copied()?;

    Some(SurfaceSelection {
        config: wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
        },
        mode,
    })
}
