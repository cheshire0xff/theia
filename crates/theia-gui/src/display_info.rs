//! What the system says about the display showing the window and about its
//! colors. Windows reports them through its display settings and DXGI.
//! On Linux, a Wayland compositor with color management
//! (`wp_color_management_v1`) reports them for the window; without it, and
//! elsewhere, every reading is `None` and the viewer uses its defaults.

#[cfg(windows)]
use theia_core::color::SCRGB_WHITE_NITS;
use winit::window::Window;

/// The display under the window, as far as the system reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DisplayInfo {
    /// Where SDR white lands in HDR mode: Windows' "SDR content
    /// brightness", or the compositor's reference white on Linux.
    pub sdr_white_nits: Option<f32>,
    /// Whether the display runs in HDR. Advanced color on an SDR display
    /// (Auto Color Management) does not count. On Linux, any room above SDR
    /// white counts, such as an SDR display whose brightness the compositor
    /// turned down.
    pub hdr_enabled: Option<bool>,
    /// The brightest the display shows a small highlight, in nits: what
    /// Windows' HDR calibration measured, or what the display itself
    /// reports (FR-3.7). On Linux, the compositor's target peak.
    pub peak_nits: Option<f32>,
}

/// Reads the display showing the window. On Linux it keeps a line to the
/// compositor, and calls `wake` when the window's display changes; then
/// read again. Elsewhere `wake` isn't called: read again when the window
/// moves to another monitor or gains focus.
pub struct DisplayReader(platform::Reader);

impl DisplayReader {
    pub fn new(window: &Window, wake: impl Fn() + Send + 'static) -> Self {
        Self(platform::Reader::new(window, wake))
    }

    /// The display showing `window`, as the system reports it now.
    pub fn read(&mut self, window: &Window) -> DisplayInfo {
        self.0.read(window)
    }
}

/// The system's accent color as sRGB, if it has one.
pub fn accent_color() -> Option<[u8; 3]> {
    platform::accent_color()
}

/// Windows reports SDR white in thousandths of scRGB's 80 nits.
#[cfg(windows)]
fn sdr_white_from_level(level: u32) -> f32 {
    level as f32 / 1000.0 * SCRGB_WHITE_NITS
}

#[cfg(windows)]
mod platform {
    use std::mem::size_of;

    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
        QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    use winit::platform::windows::MonitorHandleExtWindows;
    use winit::window::Window;

    use super::{DisplayInfo, sdr_white_from_level};

    /// Windows is asked afresh on each read; Theia reads again when the
    /// window moves to another monitor or gains focus.
    pub struct Reader;

    impl Reader {
        pub fn new(_window: &Window, _wake: impl Fn() + Send + 'static) -> Self {
            Self
        }

        pub fn read(&mut self, window: &Window) -> DisplayInfo {
            read(window)
        }
    }

    fn read(window: &Window) -> DisplayInfo {
        window
            .current_monitor()
            .map(|monitor| read_monitor(&monitor.native_id()))
            .unwrap_or_default()
    }

    /// `monitor_name` is the GDI device name winit gives, such as
    /// `\\.\DISPLAY1`.
    fn read_monitor(monitor_name: &str) -> DisplayInfo {
        let Some(path) = find_path(monitor_name) else {
            return DisplayInfo::default();
        };
        let target = &path.targetInfo;

        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(),
                target.adapterId,
                target.id,
            ),
            SDRWhiteLevel: 0,
        };
        // SAFETY: the packet is a correctly sized, initialized request.
        let sdr_white_nits = (unsafe { DisplayConfigGetDeviceInfo(&mut white.header) }
            == ERROR_SUCCESS as i32
            && white.SDRWhiteLevel > 0)
            .then(|| sdr_white_from_level(white.SDRWhiteLevel));

        let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(),
                target.adapterId,
                target.id,
            ),
            ..Default::default()
        };
        // SAFETY: as above.
        let hdr_enabled = (unsafe { DisplayConfigGetDeviceInfo(&mut color.header) }
            == ERROR_SUCCESS as i32)
            .then(|| {
                // SAFETY: both union members are the same 32 bits.
                let bits = unsafe { color.Anonymous.value };
                // advancedColorEnabled, and not wideColorEnforced (advanced
                // color forced on an SDR display).
                bits & 0b10 != 0 && bits & 0b100 == 0
            });

        DisplayInfo {
            sdr_white_nits,
            hdr_enabled,
            peak_nits: peak_nits(monitor_name),
        }
    }

    /// The peak luminance DXGI reports for the output with this GDI device
    /// name. A new factory each time, as an old one keeps reporting the
    /// display as it was when created.
    fn peak_nits(monitor_name: &str) -> Option<f32> {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
        use windows::core::Interface;

        // SAFETY: plain COM calls; each result is checked.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            for adapter_index in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(adapter_index) else {
                    break;
                };
                for output_index in 0.. {
                    let Ok(output) = adapter.EnumOutputs(output_index) else {
                        break;
                    };
                    let Ok(description) = output
                        .cast::<IDXGIOutput6>()
                        .and_then(|output| output.GetDesc1())
                    else {
                        continue;
                    };
                    if wide_to_string(&description.DeviceName) == monitor_name {
                        let peak = description.MaxLuminance;
                        return (peak.is_finite() && peak > 0.0).then_some(peak);
                    }
                }
            }
        }
        None
    }

    /// The active display path whose source has this GDI device name.
    fn find_path(monitor_name: &str) -> Option<DISPLAYCONFIG_PATH_INFO> {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        // SAFETY: plain out-parameters.
        if unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        } != ERROR_SUCCESS
        {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        // SAFETY: an all-zero mode is a valid value of this plain C struct.
        let mut modes =
            vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>() }; mode_count as usize];
        // SAFETY: the buffers hold the counts passed; QDC_ONLY_ACTIVE_PATHS
        // takes no topology pointer.
        if unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        } != ERROR_SUCCESS
        {
            return None;
        }
        paths.truncate(path_count as usize);
        paths.into_iter().find(|path| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(),
                    path.sourceInfo.adapterId,
                    path.sourceInfo.id,
                ),
                viewGdiDeviceName: [0; 32],
            };
            // SAFETY: a correctly sized, initialized request.
            let status = unsafe { DisplayConfigGetDeviceInfo(&mut source.header) };
            status == ERROR_SUCCESS as i32
                && wide_to_string(&source.viewGdiDeviceName) == monitor_name
        })
    }

    fn header(
        kind: i32,
        size: usize,
        adapter: windows_sys::Win32::Foundation::LUID,
        id: u32,
    ) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
        DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: kind,
            size: size as u32,
            adapterId: adapter,
            id,
        }
    }

    fn wide_to_string(wide: &[u16]) -> String {
        let end = wide
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(wide.len());
        String::from_utf16_lossy(&wide[..end])
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// The accent Windows shows in Settings, stored as 0xAABBGGRR.
    pub fn accent_color() -> Option<[u8; 3]> {
        let key = wide(r"Software\Microsoft\Windows\DWM");
        let value = wide("AccentColor");
        let mut data = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: a DWORD read into a DWORD-sized buffer.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut data).cast(),
                &mut size,
            )
        };
        (status == ERROR_SUCCESS).then(|| {
            let [red, green, blue, _] = data.to_le_bytes();
            [red, green, blue]
        })
    }
}

#[cfg(target_os = "linux")]
#[path = "display_info/wayland.rs"]
mod platform;

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use winit::window::Window;

    use super::DisplayInfo;

    pub struct Reader;

    impl Reader {
        pub fn new(_window: &Window, _wake: impl Fn() + Send + 'static) -> Self {
            Self
        }

        pub fn read(&mut self, _window: &Window) -> DisplayInfo {
            DisplayInfo::default()
        }
    }

    pub fn accent_color() -> Option<[u8; 3]> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn white_level_is_in_thousandths_of_80_nits() {
        assert_eq!(sdr_white_from_level(1000), 80.0);
        assert_eq!(sdr_white_from_level(2500), 200.0);
    }
}
