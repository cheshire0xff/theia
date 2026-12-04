//! What the details sidebar shows about an image and a pixel, as text
//! and numbers (FR-5.1 to FR-5.5). The views only lay these out.

use theia_codecs::analysis::LUMINANCE;
use theia_codecs::{Analysis, DecodedImage, Samples};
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

/// The histogram's axis: log10 of nits, from 0.01 to 10,000.
pub const AXIS_LOG_NITS: std::ops::RangeInclusive<f32> = -2.0..=4.0;

/// Where `nits` falls on the histogram's axis, 0 at its left end and 1 at
/// its right.
pub fn axis_position(nits: f32) -> f32 {
    (nits.log10() - AXIS_LOG_NITS.start()) / (AXIS_LOG_NITS.end() - AXIS_LOG_NITS.start())
}

/// The histogram's bars: for R, G, B and luminance, the pixels in each of
/// `bins` equal steps along the axis. `unit_nits` is the nits of the
/// analysis's 1.0, so relative content moves with SDR white.
pub fn histogram_bins(analysis: &Analysis, unit_nits: f32, bins: usize) -> [Vec<f32>; 4] {
    let (low, high) = (*AXIS_LOG_NITS.start(), *AXIS_LOG_NITS.end());
    let edge =
        |index: usize| 10f32.powf(low + (high - low) * index as f32 / bins as f32) / unit_nits;
    analysis.histograms.each_ref().map(|histogram| {
        (0..bins)
            .map(|index| histogram.between(edge(index), edge(index + 1)) as f32)
            .collect()
    })
}

/// Where a pixel falls on the histogram, in nits: R, G and B as the
/// histogram counts them, then luminance.
pub fn histogram_pixel(table: &PixelTable, unit_nits: f32) -> [f32; 4] {
    let [r, g, b] = table.linear.map(|value| value * unit_nits);
    [r, g, b, table.linear_nits]
}

/// The statistics table's rows: label, R, G and B in linear light, and
/// nits. `None` until a pixel is finite.
pub fn statistics_rows(
    analysis: &Analysis,
    unit_nits: f32,
) -> Option<[(&'static str, [f32; 3], f32); 3]> {
    (analysis.finite_pixels > 0).then(|| {
        let row = |label, values: [f32; 4]| {
            (
                label,
                [values[0], values[1], values[2]],
                values[LUMINANCE] * unit_nits,
            )
        };
        [
            row("Minimum", analysis.minimum),
            row("Average", analysis.mean),
            row("Maximum", analysis.maximum),
        ]
    })
}

/// The shares under the statistics table. `peak_nits` is the display's
/// peak, if known.
pub fn statistics_shares(
    analysis: &Analysis,
    unit_nits: f32,
    sdr_white_nits: f32,
    peak_nits: Option<f32>,
    floating_point: bool,
) -> Vec<(&'static str, String)> {
    let above = |nits: f32| share(analysis.share_above(nits / unit_nits));
    let outside = if analysis.finite_pixels == 0 {
        0.0
    } else {
        analysis.outside_srgb as f64 / analysis.finite_pixels as f64
    };
    let mut rows = vec![
        ("Above SDR white", above(sdr_white_nits)),
        (
            "Above the display",
            peak_nits.map_or_else(|| "unknown".to_owned(), above),
        ),
        ("Outside sRGB", share(outside)),
    ];
    if floating_point {
        rows.push(("NaN or infinite", analysis.non_finite_samples.to_string()));
    }
    rows
}

/// A share as a percentage that never rounds a few pixels away: "0%",
/// "< 0.1%", "12.5%", "> 99.9%", "100%".
pub fn share(value: f64) -> String {
    if value <= 0.0 {
        "0%".to_owned()
    } else if value < 0.001 {
        "< 0.1%".to_owned()
    } else if value >= 1.0 {
        "100%".to_owned()
    } else if value > 0.999 {
        "> 99.9%".to_owned()
    } else {
        format!("{:.1}%", value * 100.0)
    }
}

/// The note under the pinned pixels. `hidden` pins belong to images of
/// `pins_size`, not this one.
pub fn pins_note(shown: usize, hidden: usize, pins_size: Option<[u32; 2]>) -> String {
    match (shown, hidden, pins_size) {
        (0, 1.., Some([width, height])) if hidden == 1 => {
            format!("1 pin is hidden: it belongs to {width} × {height} images.")
        }
        (0, 1.., Some([width, height])) => {
            format!("{hidden} pins are hidden: they belong to {width} × {height} images.")
        }
        (0, _, _) => "No pins. P pins the pixel under the cursor.".to_owned(),
        _ => "P pins the pixel under the cursor. Pins stay while stepping through images of \
              the same size, such as 01a, 01b and 01c."
            .to_owned(),
    }
}

/// "Stored" for floating-point samples, which hold light directly;
/// "Encoded" for integer codes.
pub fn stored_label(image: &DecodedImage) -> &'static str {
    match image.samples {
        Samples::F16(_) => "Stored",
        Samples::U8(_) | Samples::U16(_) => "Encoded",
    }
}

/// The stored row's numbers. Integer samples show their code at the
/// file's depth, such as 0 to 255 or 0 to 1023; for YCbCr files (AVIF,
/// JPEG) that is the RGB their decoder computed, on the same scale. Floats
/// show the value as stored.
pub fn stored_values(image: &DecodedImage, stored: [f32; 3]) -> [String; 3] {
    let max = match image.samples {
        Samples::F16(_) => return stored.map(number),
        Samples::U8(_) => 255.0,
        // Below 9 bits a file is kept as 8-bit samples.
        Samples::U16(_) => match image.source.bit_depth {
            bits @ 9..=16 => ((1u32 << bits) - 1) as f32,
            _ => 65535.0,
        },
    };
    stored.map(|value| ((value * max).round() as u32).to_string())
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

/// An image's color in one line, for the compare view's Images tab, then
/// where it came from: "Rec.2020, PQ · …", or "sRGB, assumed · …" where
/// the primaries and the transfer share a name.
pub fn color_line(image: &DecodedImage) -> String {
    let color = &image.color;
    let primaries = color.primaries.map_or("unknown", primaries_name);
    let assumed = if color.origin == ColorOrigin::FormatDefault {
        ", assumed"
    } else {
        ""
    };
    let color_name = match (&color.transfer, primaries) {
        (Transfer::Srgb, "sRGB") | (Transfer::LinearScrgb, "sRGB") => color.transfer.to_string(),
        (transfer, primaries) => format!("{primaries}, {transfer}"),
    };
    let mut line = format!("{color_name}{assumed}");
    if !image.source.color_evidence.is_empty() {
        line.push_str(" · ");
        line.push_str(&image.source.color_evidence);
    }
    line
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
    fn color_lines_name_a_shared_name_once() {
        let mut image = DecodedImage {
            path: "a.png".into(),
            width: 1,
            height: 1,
            samples: Samples::U8(vec![0, 0, 0, 255]),
            color: ColorDescription::srgb(ColorOrigin::FormatDefault),
            source: theia_codecs::SourceInfo::new(theia_codecs::SourceFormat::Png, 8),
        };
        image.source.color_evidence = "no color metadata; sRGB is the PNG default".to_owned();
        assert_eq!(
            color_line(&image),
            "sRGB, assumed · no color metadata; sRGB is the PNG default"
        );
        image.color =
            ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        image.source.color_evidence = String::new();
        assert_eq!(color_line(&image), "Rec.2020, PQ");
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
        let ten_bit = (pq_code(1000.0) * 1023.0).round().to_string();
        assert_eq!(
            stored_values(&image, table.stored),
            [(); 3].map(|()| ten_bit.clone())
        );
        let [r, g, b, luminance] = histogram_pixel(&table, SCRGB_WHITE_NITS);
        assert!(
            [r, g, b, luminance]
                .iter()
                .all(|nits| (nits - 1000.0).abs() < 2.0)
        );
        assert!(PixelTable::read(&image, &color, &viewing, Output::ScRgb, [1, 0]).is_none());
    }

    #[test]
    fn stored_values_are_codes_at_the_files_depth() {
        let rgb = |image: &DecodedImage| {
            let [r, g, b, _] = image.pixel(0, 0).unwrap();
            [r, g, b]
        };
        let srgb = ColorDescription::srgb(ColorOrigin::Embedded);
        // A 4-bit palette PNG is kept as 8-bit samples.
        let mut palette = image(Samples::U8(vec![187, 0, 255, 255]), srgb.clone());
        palette.source = SourceInfo::new(SourceFormat::Png, 4);
        assert_eq!(stored_values(&palette, rgb(&palette)), ["187", "0", "255"]);
        let mut deep = image(Samples::U16(vec![65535, 0, 32768, 65535]), srgb);
        deep.source = SourceInfo::new(SourceFormat::Png, 16);
        assert_eq!(stored_values(&deep, rgb(&deep)), ["65535", "0", "32768"]);
        let scrgb = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        );
        let float = image(
            Samples::F16([2.5, -0.25, 0.0, 1.0].map(half::f16::from_f32).to_vec()),
            scrgb,
        );
        assert_eq!(
            stored_values(&float, rgb(&float)),
            ["2.5000", "−0.2500", "0.0000"]
        );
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
    fn shares_never_round_pixels_away() {
        assert_eq!(share(0.0), "0%");
        assert_eq!(share(0.000_01), "< 0.1%");
        assert_eq!(share(0.125), "12.5%");
        assert_eq!(share(0.999_9), "> 99.9%");
        assert_eq!(share(1.0), "100%");
    }

    /// 1000-nit and 100-nit scRGB pixels: the histogram puts each in its
    /// bin, the statistics read nits, and relative content moves with SDR
    /// white.
    #[test]
    fn histogram_and_statistics_read_nits() {
        let scrgb = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        );
        let values = [12.5, 12.5, 12.5, 1.0, 1.25, 1.25, 1.25, 1.0].map(half::f16::from_f32);
        let mut image = image(Samples::F16(values.to_vec()), scrgb.clone());
        image.width = 2;
        let analysis = theia_codecs::analyze(&image, &scrgb);
        let bins = histogram_bins(&analysis, 80.0, 60);
        // Ten bins per decade from 0.01 nits: 100 nits starts bin 40, 1000
        // nits bin 50.
        let luminance = &bins[LUMINANCE];
        assert_eq!(luminance.iter().sum::<f32>(), 2.0);
        assert!(luminance[39] + luminance[40] == 1.0 && luminance[49] + luminance[50] == 1.0);
        let rows = statistics_rows(&analysis, 80.0).unwrap();
        assert!((rows[0].2 - 100.0).abs() < 0.1 && (rows[2].2 - 1000.0).abs() < 0.5);
        let shares = statistics_shares(&analysis, 80.0, 203.0, Some(600.0), true);
        assert_eq!(
            shares,
            [
                ("Above SDR white", "50.0%".to_owned()),
                ("Above the display", "50.0%".to_owned()),
                ("Outside sRGB", "0%".to_owned()),
                ("NaN or infinite", "0".to_owned()),
            ]
        );
        assert_eq!(
            statistics_shares(&analysis, 80.0, 203.0, None, false)[1].1,
            "unknown"
        );
        assert!((axis_position(100.0) - 4.0 / 6.0).abs() < 1e-6);
    }

    #[test]
    fn pins_note_says_why_pins_are_missing() {
        assert_eq!(
            pins_note(0, 0, None),
            "No pins. P pins the pixel under the cursor."
        );
        assert_eq!(
            pins_note(0, 2, Some([3840, 2160])),
            "2 pins are hidden: they belong to 3840 × 2160 images."
        );
        assert_eq!(
            pins_note(0, 1, Some([3840, 2160])),
            "1 pin is hidden: it belongs to 3840 × 2160 images."
        );
        assert!(pins_note(2, 0, Some([10, 10])).starts_with("P pins"));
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
