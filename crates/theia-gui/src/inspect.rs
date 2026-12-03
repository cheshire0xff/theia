//! What the details sidebar shows about an image and a pixel, as text
//! (FR-5.1, FR-5.2). The views only lay these out.

use theia_codecs::{DecodedImage, Samples};
use theia_core::color::{
    ColorDescription, ColorOrigin, Luminance, Output, Primaries, SCRGB_WHITE_NITS, Transfer,
    Viewing,
};

/// The pixel table: one pixel's stored, linear and displayed values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelTable {
    pub position: [u32; 2],
    /// The sample values as stored: normalized integers, or floats.
    pub stored: [f32; 3],
    /// Linear light in the image's own primaries: 1.0 is 80 nits for
    /// absolute content, SDR white for relative content.
    pub linear: [f32; 3],
    pub linear_nits: f32,
    /// What the window shows, in linear scRGB.
    pub screen: [f32; 3],
    pub screen_nits: f32,
}

impl PixelTable {
    pub fn read(
        image: &DecodedImage,
        color: &ColorDescription,
        viewing: &Viewing,
        output: Output,
        position: [u32; 2],
    ) -> Option<Self> {
        let [r, g, b, _] = image.pixel(position[0], position[1])?;
        let stored = [r, g, b];
        let screen = color.on_screen(stored, viewing, output);
        Some(Self {
            position,
            stored,
            linear: color.linearize(stored),
            linear_nits: color.read(stored, viewing.sdr_white_nits).nits,
            screen,
            screen_nits: scrgb_nits(screen),
        })
    }

    /// The swatch color for a UI drawn at `ui_white_nits`: HDR values clip
    /// to white.
    pub fn swatch(&self, ui_white_nits: f32) -> [f32; 3] {
        self.screen
            .map(|channel| (channel * SCRGB_WHITE_NITS / ui_white_nits).clamp(0.0, 1.0))
    }
}

/// The luminance of linear scRGB, in nits.
fn scrgb_nits(scrgb: [f32; 3]) -> f32 {
    let weights = Primaries::SRGB.luminance_weights();
    SCRGB_WHITE_NITS
        * scrgb
            .iter()
            .zip(weights)
            .map(|(channel, weight)| channel * weight as f32)
            .sum::<f32>()
}

/// "Stored" for floating-point samples, which hold light directly;
/// "Encoded" for integer codes.
pub fn stored_label(image: &DecodedImage) -> &'static str {
    match image.samples {
        Samples::F16(_) => "Stored",
        Samples::U8(_) | Samples::U16(_) => "Encoded",
    }
}

/// The note under the pixel table: what the linear row's numbers mean and
/// what the screen row includes.
pub fn pixel_note(color: &ColorDescription, viewing: &Viewing, output: Output) -> String {
    let primaries = primaries_name(color.display_primaries());
    let mut note = match (&color.transfer, color.luminance()) {
        (Transfer::LinearScrgb, _) => "scRGB: sRGB primaries, 1.0 = 80 nits, absolute. Values \
            below 0 or above 1 hold colors outside sRGB and HDR."
            .to_owned(),
        (transfer, Luminance::Absolute) => format!(
            "Linear in {primaries} primaries, 1.0 = 80 nits. {transfer} is absolute: the nits \
             come from the file."
        ),
        (_, Luminance::Relative) => {
            format!("Linear in {primaries} primaries, 1.0 = SDR white.")
        }
    };
    match color.origin {
        ColorOrigin::Embedded => {}
        ColorOrigin::FormatDefault => {
            note.push_str(" The file has no color tags, so sRGB is assumed.");
        }
        ColorOrigin::Unknown => {
            note.push_str(" Nothing describes the file's color, so it is shown as sRGB.");
        }
        ColorOrigin::Override => note.push_str(" Read as you chose in Show as."),
    }
    note.push_str(match (output, viewing.sdr_preview) {
        (Output::Sdr, _) => " On screen is scRGB as the SDR output shows it, up to SDR white.",
        (Output::ScRgb, true) => " On screen is scRGB after exposure and SDR preview.",
        (Output::ScRgb, false) => " On screen is scRGB after exposure.",
    });
    note
}

/// Primaries as the sidebar names them.
fn primaries_name(primaries: Primaries) -> &'static str {
    match primaries.name() {
        Some("sRGB / Rec.709") => "sRGB",
        Some(name) => name,
        None => "custom",
    }
}

/// A table number: 4 decimals below 10, 3 above, with a real minus sign.
pub fn number(value: f32) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "∞" } else { "−∞" }.to_owned();
    }
    let text = if value.abs() >= 10.0 {
        format!("{value:.3}")
    } else {
        format!("{value:.4}")
    };
    signed(text)
}

/// Nits: 2 decimals below 10, 1 above.
pub fn nits(value: f32) -> String {
    if !value.is_finite() {
        return number(value);
    }
    let text = if value.abs() < 10.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.1}")
    };
    signed(text)
}

/// Exposure as "+0.5 EV", "−1.0 EV" or "0.0 EV".
pub fn exposure(stops: f32) -> String {
    let text = format!("{stops:.1}");
    let text = if text == "-0.0" {
        "0.0".to_owned()
    } else {
        text
    };
    let sign = if stops > 0.0 && text != "0.0" {
        "+"
    } else {
        ""
    };
    format!("{sign}{} EV", signed(text))
}

fn signed(text: String) -> String {
    // A rounded-away negative zero reads as zero.
    if text.starts_with('-') && text[1..].chars().all(|c| c == '0' || c == '.') {
        return text[1..].to_owned();
    }
    text.replace('-', "−")
}

/// Whether the image tab's badge says the color is tagged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tagging {
    Tagged,
    Assumed,
    Untagged,
}

impl Tagging {
    pub fn of(color: &ColorDescription) -> Self {
        match color.origin {
            ColorOrigin::Embedded | ColorOrigin::Override => Self::Tagged,
            ColorOrigin::FormatDefault => Self::Assumed,
            ColorOrigin::Unknown => Self::Untagged,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tagged => "Tagged",
            Self::Assumed => "Assumed",
            Self::Untagged => "Untagged",
        }
    }
}

/// The Color section's rows, about the file's own color. `shown_as` names
/// an override from Show as.
pub fn color_rows(image: &DecodedImage, shown_as: Option<&str>) -> Vec<(&'static str, String)> {
    let color = &image.color;
    let assumed = if color.origin == ColorOrigin::FormatDefault {
        ", assumed"
    } else {
        ""
    };
    let primaries = match color.primaries {
        Some(primaries) => format!("{}{assumed}", primaries_name(primaries)),
        None => "unknown, shown as sRGB".to_owned(),
    };
    let transfer = match (&color.transfer, color.luminance()) {
        (Transfer::Unknown, _) => "unknown, shown as sRGB".to_owned(),
        (transfer, Luminance::Absolute) => format!("{transfer}, absolute{assumed}"),
        (transfer, Luminance::Relative) => format!("{transfer}{assumed}"),
    };
    let mut rows = vec![
        ("Primaries", primaries),
        ("Transfer", transfer),
        ("From", capitalized(&image.source.color_evidence)),
    ];
    if let Some(level) = image.source.content_light_level {
        rows.push(("Light level", level.to_string()));
    }
    if let Some(display) = image.source.mastering_display {
        rows.push(("Mastering", display.to_string()));
    }
    if let Some(cicp) = image.source.cicp {
        rows.push(("CICP", cicp.to_string()));
    }
    if let Some(icc) = &image.source.icc_profile {
        rows.push(("ICC profile", format!("{} bytes", icc.len())));
    }
    if let Some(shown_as) = shown_as {
        rows.push(("Shown as", shown_as.to_owned()));
    }
    rows
}

/// The format line: "AVIF, 10-bit, 4:2:0", "PNG, 8-bit, alpha".
pub fn format_line(image: &DecodedImage) -> String {
    let source = &image.source;
    let mut line = format!("{}, {}-bit", source.format.label(), source.bit_depth);
    if matches!(image.samples, Samples::F16(_)) {
        line.push_str(" float");
    }
    if let Some(chroma) = source.chroma {
        line.push_str(", ");
        line.push_str(chroma);
    }
    if source.has_alpha {
        line.push_str(", alpha");
    }
    line
}

/// "3840 × 2160 · 4.2 MB", in File Explorer's units.
pub fn size_line(image: &DecodedImage, file_bytes: u64) -> String {
    format!(
        "{} × {} · {}",
        image.width,
        image.height,
        file_size(file_bytes)
    )
}

pub fn file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes < KB {
        format!("{bytes} bytes")
    } else if bytes < KB * KB {
        format!("{:.0} KB", bytes / KB)
    } else if bytes < KB * KB * KB {
        format!("{:.1} MB", bytes / KB / KB)
    } else {
        format!("{:.2} GB", bytes / KB / KB / KB)
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use theia_codecs::{SourceFormat, SourceInfo};

    use super::*;

    fn pq_code(nits: f32) -> f32 {
        let y = (nits / 10_000.0).powf(2610.0 / 16384.0);
        ((0.835_937_5 + 18.851_562 * y) / (1.0 + 18.6875 * y)).powf(78.843_75)
    }

    fn image(samples: Samples, color: ColorDescription) -> DecodedImage {
        DecodedImage {
            path: PathBuf::from("test.avif"),
            width: 1,
            height: 1,
            samples,
            color,
            source: SourceInfo::new(SourceFormat::Avif, 10),
        }
    }

    #[test]
    fn numbers_read_like_the_design() {
        assert_eq!(number(5.601_23), "5.6012");
        assert_eq!(number(18.512_34), "18.512");
        assert_eq!(number(-0.0213), "−0.0213");
        assert_eq!(number(-0.000_01), "0.0000");
        assert_eq!(number(f32::NAN), "NaN");
        assert_eq!(nits(360.63), "360.6");
        assert_eq!(nits(3.127), "3.13");
        assert_eq!(exposure(0.5), "+0.5 EV");
        assert_eq!(exposure(-1.0), "−1.0 EV");
        assert_eq!(exposure(0.0), "0.0 EV");
        assert_eq!(exposure(-0.01), "0.0 EV");
    }

    #[test]
    fn file_sizes_use_explorer_units() {
        assert_eq!(file_size(512), "512 bytes");
        assert_eq!(file_size(4_404_019), "4.2 MB");
        assert_eq!(file_size(35_441_000), "33.8 MB");
    }

    /// A 1000-nit PQ gray: linear 12.5 (scRGB units) in Rec.2020, 1000 nits,
    /// and on screen 12.5 in scRGB, doubled by one stop of exposure.
    #[test]
    fn pq_pixel_reads_its_nits_and_screen_value() {
        let code = (pq_code(1000.0) * 65535.0).round() as u16;
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let image = image(Samples::U16(vec![code, code, code, 65535]), color.clone());
        let viewing = Viewing {
            exposure_stops: 1.0,
            ..Viewing::default()
        };
        let table = PixelTable::read(&image, &color, &viewing, Output::ScRgb, [0, 0]).unwrap();
        assert!(table.linear.iter().all(|v| (v - 12.5).abs() < 0.02));
        assert!((table.linear_nits - 1000.0).abs() < 1.0);
        assert!(table.screen.iter().all(|v| (v - 25.0).abs() < 0.04));
        assert!((table.screen_nits - 2000.0).abs() < 2.0);
        assert_eq!(table.swatch(203.0), [1.0; 3]);
        assert_eq!(stored_label(&image), "Encoded");
        assert!(PixelTable::read(&image, &color, &viewing, Output::ScRgb, [1, 0]).is_none());
    }

    #[test]
    fn notes_say_what_the_numbers_mean() {
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let viewing = Viewing::default();
        assert_eq!(
            pixel_note(&pq, &viewing, Output::ScRgb),
            "Linear in Rec.2020 primaries, 1.0 = 80 nits. PQ is absolute: the nits come from \
             the file. On screen is scRGB after exposure."
        );
        let assumed = ColorDescription::srgb(ColorOrigin::FormatDefault);
        assert_eq!(
            pixel_note(&assumed, &viewing, Output::Sdr),
            "Linear in sRGB primaries, 1.0 = SDR white. The file has no color tags, so sRGB is \
             assumed. On screen is scRGB as the SDR output shows it, up to SDR white."
        );
    }

    #[test]
    fn color_rows_mark_assumed_color() {
        let mut png = image(
            Samples::U8(vec![0, 0, 0, 255]),
            ColorDescription::srgb(ColorOrigin::FormatDefault),
        );
        png.source.color_evidence = "no color metadata; sRGB is the PNG default".to_owned();
        assert_eq!(Tagging::of(&png.color), Tagging::Assumed);
        assert_eq!(
            color_rows(&png, None),
            [
                ("Primaries", "sRGB, assumed".to_owned()),
                ("Transfer", "sRGB, assumed".to_owned()),
                (
                    "From",
                    "No color metadata; sRGB is the PNG default".to_owned()
                ),
            ]
        );
        assert_eq!(format_line(&png), "AVIF, 10-bit");
    }
}
