//! HDR metadata for a PQ surface: the brightest the content gets.
//!
//! Without it, a compositor has to assume PQ content can reach 10,000
//! nits. KWin then runs its tone curve over the whole window to fit the
//! display, which dims even SDR white to about half (seen 2026-12-05).
//! Theia already fits its images to the display, so it says so: the
//! brightest it sends is the display's peak, and the compositor leaves
//! the window alone.
//!
//! wgpu doesn't send HDR metadata. On Linux, Theia turns on Vulkan's
//! `VK_EXT_hdr_metadata` extension when it creates the device, and calls
//! it on wgpu's swapchain; the driver passes the values on to the
//! compositor (on Wayland, through `wp_color_management_v1`). Windows
//! uses scRGB, which needs none, whether wgpu draws with Vulkan or
//! DirectX 12.

use super::ui_layer::PQ_MAX_NITS;

/// Create the device; on Vulkan, with HDR metadata when the driver offers
/// it. The flag says whether `send` can work with this device.
pub async fn request_device(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue, bool), wgpu::RequestDeviceError> {
    #[cfg(target_os = "linux")]
    if let Some((device, queue)) = vulkan::request_device(adapter, desc) {
        return Ok((device, queue, true));
    }
    let (device, queue) = adapter.request_device(desc).await?;
    Ok((device, queue, false))
}

/// The content peak as sent, in PQ nits: whole nits, rounded down, so a
/// compositor that rounds up never sees content brighter than the display,
/// and no more than PQ's 10,000. Beyond that the mastering range leaves
/// the PQ surface's own, which the protocol lets a compositor refuse: with
/// the display peak set to 4000 nits at SDR white 81, 10,024 nits went out
/// and the window stopped showing right (2026-12-05).
pub fn content_peak(nits: f32) -> f32 {
    nits.floor().min(PQ_MAX_NITS)
}

/// Tell the compositor the brightest the surface's content gets, in PQ
/// nits, as [`content_peak`] gives it. Call after each `configure`, which
/// makes a new swapchain, and only for a PQ surface on a device from
/// `request_device` that can. Returns whether it was sent.
pub fn send(device: &wgpu::Device, surface: &wgpu::Surface<'_>, max_nits: f32) -> bool {
    let max_nits = content_peak(max_nits);
    #[cfg(target_os = "linux")]
    {
        vulkan::send(device, surface, max_nits)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (device, surface, max_nits);
        false
    }
}

#[cfg(target_os = "linux")]
mod vulkan {
    use ash::{ext, vk};
    use wgpu::hal::api::Vulkan;

    pub fn request_device(
        adapter: &wgpu::Adapter,
        desc: &wgpu::DeviceDescriptor<'_>,
    ) -> Option<(wgpu::Device, wgpu::Queue)> {
        // SAFETY: the guard is dropped before the adapter is used again.
        let open = unsafe {
            let hal_adapter = adapter.as_hal::<Vulkan>()?;
            if !hal_adapter
                .physical_device_capabilities()
                .supports_extension(ext::hdr_metadata::NAME)
            {
                return None;
            }
            // SAFETY: the extension is supported, and the callback only
            // adds it. The features and limits are the ones wgpu would
            // open the device with; `Adapter::request_device` checks
            // nothing that matters for Theia's own descriptor.
            hal_adapter
                .open_with_callback(
                    desc.required_features,
                    &desc.required_limits,
                    &desc.memory_hints,
                    Some(Box::new(|args| {
                        args.extensions.push(ext::hdr_metadata::NAME);
                    })),
                )
                .ok()?
        };
        // SAFETY: `open` comes from this adapter, with the descriptor's
        // features.
        unsafe { adapter.create_device_from_hal(open, desc) }.ok()
    }

    pub fn send(device: &wgpu::Device, surface: &wgpu::Surface<'_>, max_nits: f32) -> bool {
        // SAFETY: the raw handles are only used within the guards'
        // lifetimes, and the swapchain is wgpu's current one.
        unsafe {
            let (Some(hal_device), Some(hal_surface)) =
                (device.as_hal::<Vulkan>(), surface.as_hal::<Vulkan>())
            else {
                return false;
            };
            let Some(swapchain) = hal_surface.raw_native_swapchain() else {
                return false;
            };
            let metadata = ext::hdr_metadata::Device::new(
                hal_device.shared_instance().raw_instance(),
                hal_device.raw_device(),
            );
            let xy = |x, y| vk::XYColorEXT { x, y };
            // The content is BT.2020 with D65 white, as the PQ surface
            // declares. The minimum is PQ's default black in the protocol.
            let values = vk::HdrMetadataEXT::default()
                .display_primary_red(xy(0.708, 0.292))
                .display_primary_green(xy(0.170, 0.797))
                .display_primary_blue(xy(0.131, 0.046))
                .white_point(xy(0.3127, 0.3290))
                .max_luminance(max_nits)
                .min_luminance(0.005)
                .max_content_light_level(max_nits)
                .max_frame_average_light_level(max_nits);
            metadata.set_hdr_metadata(&[swapchain], &[values]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_peak_stays_inside_pq() {
        assert_eq!(content_peak(9_999.6), 9_999.0);
        // 4000 nits at SDR white 81, in PQ nits.
        assert_eq!(content_peak(4_000.0 * 203.0 / 81.0), PQ_MAX_NITS);
        assert_eq!(content_peak(1_000.0), 1_000.0);
    }
}
