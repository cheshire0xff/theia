//! The look of docs/design/README.md: wallpaper_py's tones on a near-black
//! page, Segoe UI or Inter for text, Cascadia Mono for numbers.

use egui::epaint::Shadow;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};

/// The Windows 11 dark palette as wallpaper_py derives it.
pub mod tone {
    use egui::Color32;

    pub const PAGE: Color32 = Color32::from_rgb(0x0b, 0x0b, 0x0b);
    pub const HEADER: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1c);
    pub const PANEL: Color32 = Color32::from_rgb(0x15, 0x15, 0x15);
    pub const FIELD: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1c);
    pub const FIELD_HOVER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
    pub const POPUP: Color32 = Color32::from_rgb(0x25, 0x25, 0x25);
    pub const LINE: Color32 = Color32::from_rgb(0x21, 0x21, 0x21);
    pub const OUTLINE: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
    pub const TEXT: Color32 = Color32::WHITE;
    pub const MUTED: Color32 = Color32::from_rgb(0xc4, 0xc4, 0xc4);
    /// A menu's row that can't be picked here: 4.7 to 1 on a popup.
    pub const GREYED: Color32 = Color32::from_rgb(0x8f, 0x8f, 0x8f);
    /// White at 6%: a hovered flat button or row.
    pub const HOVER: Color32 = Color32::from_rgba_premultiplied(15, 15, 15, 15);
    /// A slider's groove.
    pub const TRACK: Color32 = Color32::from_rgb(0x3c, 0x3c, 0x3c);
    /// A switch that is off, and its knob.
    pub const SWITCH_OFF: Color32 = Color32::from_rgb(0x37, 0x37, 0x37);
    /// A mark on a track, such as exposure's 0, and a greyed row's key.
    pub const MARK: Color32 = Color32::from_rgb(0x6a, 0x6a, 0x6a);
    pub const OK: Color32 = Color32::from_rgb(0x6c, 0xcb, 0x5f);
    /// Assumed color, and warnings.
    pub const WARN: Color32 = Color32::from_rgb(0xff, 0xb8, 0x6b);
    pub const ERROR: Color32 = Color32::from_rgb(0xff, 0x99, 0xa4);
    /// R, G and B column headings and chart lines.
    pub const RED: Color32 = Color32::from_rgb(0xff, 0x7b, 0x7b);
    pub const GREEN: Color32 = Color32::from_rgb(0x6f, 0xdc, 0x7e);
    pub const BLUE: Color32 = Color32::from_rgb(0x6e, 0xb0, 0xff);
}

/// The accent and the tones made from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    /// Readable on the page: text, icons, outlines and knobs.
    pub color: Color32,
    /// The accent at 14%: a pressed toggle or a selected item.
    pub fill: Color32,
    /// A solid accent fill under the pointer.
    pub hover: Color32,
    /// Text on a solid accent fill.
    pub on_accent: Color32,
}

/// Windows' default accent.
const DEFAULT_ACCENT: [u8; 3] = [0x00, 0x78, 0xd4];

impl Accent {
    /// The system's accent where it can be read, otherwise Windows' default.
    pub fn from_system() -> Self {
        Self::from_rgb(crate::display_info::accent_color().unwrap_or(DEFAULT_ACCENT))
    }

    pub fn from_rgb(rgb: [u8; 3]) -> Self {
        let [r, g, b] = readable_on_dark(rgb);
        let color = Color32::from_rgb(r, g, b);
        Self {
            color,
            fill: Color32::from_rgba_unmultiplied(r, g, b, 36),
            hover: mix(color, Color32::WHITE, 0.14),
            on_accent: if lightness([r, g, b]) > 0.55 {
                Color32::BLACK
            } else {
                Color32::WHITE
            },
        }
    }

    /// The accent at another opacity, such as a switch's track.
    pub fn with_alpha(self, alpha: f32) -> Color32 {
        let [r, g, b, _] = self.color.to_array();
        Color32::from_rgba_unmultiplied(r, g, b, (alpha * 255.0).round() as u8)
    }
}

/// HSL lightness, 0 to 1.
fn lightness(rgb: [u8; 3]) -> f32 {
    let max = rgb.iter().copied().max().unwrap_or(0);
    let min = rgb.iter().copied().min().unwrap_or(0);
    (f32::from(max) + f32::from(min)) / 2.0 / 255.0
}

/// wallpaper_py's readable accent: Qt's `lighter(115)` until the HSL
/// lightness reaches 0.6. Each step raises the HSV value by 15%; past full
/// value, the excess comes off the saturation instead.
fn readable_on_dark(rgb: [u8; 3]) -> [u8; 3] {
    let mut color = rgb;
    for _ in 0..12 {
        if lightness(color) >= 0.6 {
            break;
        }
        let [h, s, v] = hsv(color);
        let mut value = v * 1.15;
        let mut saturation = s;
        if value > 1.0 {
            saturation = (saturation - (value - 1.0)).max(0.0);
            value = 1.0;
        }
        color = rgb_from_hsv([h, saturation, value]);
    }
    color
}

fn hsv([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|channel| f32::from(channel) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    [hue, saturation, max]
}

fn rgb_from_hsv([hue, saturation, value]: [f32; 3]) -> [u8; 3] {
    let chroma = value * saturation;
    let sector = hue / 60.0;
    let x = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let min = value - chroma;
    [r, g, b].map(|channel| ((channel + min) * 255.0).round() as u8)
}

/// `a` moved `amount` of the way to `b`, opaque.
pub fn mix(a: Color32, b: Color32, amount: f32) -> Color32 {
    let blend =
        |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * amount).round() as u8;
    Color32::from_rgb(
        blend(a.r(), b.r()),
        blend(a.g(), b.g()),
        blend(a.b(), b.b()),
    )
}

/// 600-weight text: headings, selected tabs, chosen segments.
pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, semibold())
}

pub fn numbers() -> FontId {
    FontId::new(13.0, FontFamily::Monospace)
}

/// Section headings in the details sidebar.
pub const HEADING: f32 = 15.0;
pub const BODY: f32 = 14.0;
pub const SMALL: f32 = 13.0;

/// Fonts, colors and spacing for the whole UI.
pub fn install(ctx: &egui::Context, accent: Accent) {
    ctx.set_fonts(fonts(system_ui_fonts().unwrap_or_else(inter)));
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, text(SMALL)),
            (TextStyle::Body, text(BODY)),
            (TextStyle::Button, text(BODY)),
            (TextStyle::Monospace, numbers()),
            (TextStyle::Heading, strong(HEADING)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size.y = 34.0;
        style.spacing.combo_height = 320.0;
        style.spacing.scroll = scroll_style();
        style.interaction.selectable_labels = false;

        let visuals = &mut style.visuals;
        *visuals = egui::Visuals::dark();
        visuals.panel_fill = tone::PAGE;
        visuals.window_fill = tone::POPUP;
        visuals.window_stroke = Stroke::new(1.0, tone::OUTLINE);
        visuals.window_corner_radius = CornerRadius::same(6);
        visuals.menu_corner_radius = CornerRadius::same(6);
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(120),
        };
        visuals.extreme_bg_color = tone::FIELD;
        visuals.faint_bg_color = tone::PANEL;
        visuals.hyperlink_color = accent.color;
        visuals.selection.bg_fill = accent.fill;
        visuals.selection.stroke = Stroke::new(1.0, accent.color);
        visuals.warn_fg_color = tone::WARN;
        visuals.error_fg_color = tone::ERROR;

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_fill = tone::PAGE;
        widgets.noninteractive.weak_bg_fill = tone::PAGE;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, tone::LINE);
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, tone::TEXT);
        for (state, fill) in [
            (&mut widgets.inactive, tone::FIELD),
            (&mut widgets.hovered, tone::FIELD_HOVER),
            (&mut widgets.active, tone::FIELD_HOVER),
            (&mut widgets.open, tone::FIELD_HOVER),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, tone::TEXT);
            state.corner_radius = CornerRadius::same(4);
            state.expansion = 0.0;
        }
    });
}

/// wallpaper_py's scroll bar: a 6 px rounded track in the field tone,
/// centred in a 16 px column of its own and 8 px wide while pointed at, with
/// a handle at least 36 px long. It always shows while there is something to
/// scroll. [`crate::widgets::scroll`] colors the handle.
fn scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        floating: true,
        floating_width: 6.0,
        bar_width: 8.0,
        floating_allocated_width: 16.0,
        bar_outer_margin: 5.0,
        handle_min_length: 36.0,
        foreground_color: false,
        dormant_background_opacity: 1.0,
        active_background_opacity: 1.0,
        interact_background_opacity: 1.0,
        dormant_handle_opacity: 1.0,
        active_handle_opacity: 1.0,
        interact_handle_opacity: 1.0,
        ..egui::style::ScrollStyle::solid()
    }
}

/// Inter in place of the system's font, as on Linux: its letters are wider
/// than Segoe UI's, so what fits is checked with both.
#[cfg(test)]
pub fn use_inter(ctx: &egui::Context) {
    ctx.set_fonts(fonts(inter()));
}

/// Inter, bundled, regular and semibold.
fn inter() -> (FontData, FontData) {
    (
        FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
    )
}

/// The UI's font, regular and bold: Segoe UI from the system on Windows, as
/// its license forbids bundling it, and Inter elsewhere or if it is
/// missing. Cascadia Mono for numbers. egui's own fonts stay as fallbacks
/// for other scripts.
fn fonts((regular, bold): (FontData, FontData)) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("ui".into(), regular.into());
    fonts.font_data.insert("ui-semibold".into(), bold.into());
    fonts.font_data.insert(
        "numbers".into(),
        FontData::from_static(include_bytes!("../assets/fonts/CascadiaMono-Regular.ttf")).into(),
    );

    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |first: &str| {
        std::iter::once(first.to_owned())
            .chain(fallbacks.iter().cloned())
            .collect::<Vec<_>>()
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family("ui"));
    fonts.families.insert(semibold(), family("ui-semibold"));
    // Labels inside number tables fall back to the UI font.
    fonts
        .families
        .insert(FontFamily::Monospace, family("numbers"));
    fonts
}

#[cfg(windows)]
fn system_ui_fonts() -> Option<(FontData, FontData)> {
    let folder = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
    let read = |name: &str| {
        std::fs::read(folder.join(name))
            .ok()
            .map(FontData::from_owned)
    };
    Some((read("segoeui.ttf")?, read("seguisb.ttf")?))
}

#[cfg(not(windows))]
fn system_ui_fonts() -> Option<(FontData, FontData)> {
    None
}

/// An sRGB-encoded 8-bit value as linear light.
pub fn linear_from_srgb(value: u8) -> f32 {
    let encoded = f32::from(value) / 255.0;
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light as an sRGB-encoded 8-bit value, clipped to 0 to 1.
pub fn srgb_from_linear(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// wallpaper_py turns Windows' default blue into #40acff on dark.
    #[test]
    fn default_accent_becomes_readable_blue() {
        let accent = Accent::from_rgb(DEFAULT_ACCENT);
        let [r, g, b, _] = accent.color.to_array();
        assert!(
            r.abs_diff(0x40) <= 1 && g.abs_diff(0xac) <= 1 && b == 0xff,
            "{r:02x}{g:02x}{b:02x}"
        );
        assert_eq!(accent.on_accent, Color32::BLACK);
    }

    #[test]
    fn light_accents_stay_as_they_are() {
        let light = [0x99, 0xeb, 0xff];
        assert_eq!(readable_on_dark(light), light);
    }

    #[test]
    fn srgb_round_trips() {
        for value in [0u8, 1, 21, 128, 200, 255] {
            assert_eq!(srgb_from_linear(linear_from_srgb(value)), value);
        }
    }
}
