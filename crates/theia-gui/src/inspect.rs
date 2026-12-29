//! How the window shows an image ([`Appearance`]), and what the details
//! sidebar shows about it and a pixel, as text and numbers (FR-5.1 to
//! FR-5.5). The views only lay these out.

use theia_codecs::analysis::LUMINANCE;
use theia_codecs::exif::Group;
use theia_codecs::{Analysis, DecodedImage, Exif, GainMap, Samples};
use theia_core::color::{
    ColorDescription, ColorOrigin, Luminance, Output, Primaries, SCRGB_WHITE_NITS,
    SDR_LOOK_PEAK_CAP_NITS, SdrHighlights, SdrLook, Transfer, Viewing, sdr_look_peak,
};
use theia_render_wgpu::gfx::pipeline::ImageUniform;

/// An image as the window shows it: in which color, with how much of its
/// gain map and, in SDR, with which look. What is drawn and what the pixel
/// table reads both come from this, so they agree.
pub struct Appearance<'a> {
    pub image: &'a DecodedImage,
    pub color: &'a ColorDescription,
    viewing: Viewing,
    output: Output,
    /// The image's gain map, and how much of it shows, 0 to 1.
    gain: Option<(&'a GainMap, f32)>,
    /// Theia's SDR look (FR-3.8), or `None` where highlights clip: in HDR,
    /// with Clip chosen, for an SDR image or a gain-map image showing its
    /// SDR base, and until the statistics have arrived.
    look: Option<SdrLook>,
}

impl<'a> Appearance<'a> {
    /// `image` in `color`, its own or what Show as forces on it. `analysis`
    /// is its statistics in that color, once they have arrived. `peak_nits`
    /// is the brightest the window can show.
    pub fn new(
        image: &'a DecodedImage,
        color: &'a ColorDescription,
        analysis: Option<&Analysis>,
        viewing: &Viewing,
        output: Output,
        peak_nits: Option<f32>,
    ) -> Self {
        let gain = image
            .gain_map
            .as_ref()
            .map(|map| (map, viewing.gain_map_weight(&map.params, peak_nits)));
        let hdr_map = gain.is_some_and(|(map, weight)| map.params.base_is_sdr() && weight > 0.0);
        let hdr = color.transfer.is_hdr() || hdr_map;
        let top_nits = sdr_look_top_nits(color, analysis, viewing);
        Self {
            image,
            color,
            viewing: *viewing,
            output,
            gain,
            look: viewing.sdr_look(output, hdr, top_nits),
        }
    }

    /// What the shader draws it with, filling the target.
    pub fn uniform(&self) -> ImageUniform {
        let mut uniform = ImageUniform::new(self.color, &self.viewing, self.output);
        if let Some((map, weight)) = self.gain {
            uniform = uniform.with_gain_map(map, weight);
        }
        uniform.with_sdr_look(self.look.as_ref(), &self.viewing, self.output)
    }

    /// One pixel of it. A gain-map image's linear values are its HDR
    /// rendition in full; on screen has as much of the map as the window
    /// shows, and the SDR look.
    pub fn pixel(&self, position: [u32; 2]) -> Option<PixelTable> {
        let [x, y] = position;
        let [r, g, b, _] = self.image.pixel(x, y)?;
        let stored = [r, g, b];
        let hdr = self.image.hdr_pixel_gain(x, y);
        let shown = self
            .gain
            .and_then(|(_, weight)| self.image.pixel_gain(x, y, weight));
        let screen = self.color.on_screen_with_gain(
            stored,
            shown,
            &self.viewing,
            self.output,
            self.look.as_ref(),
        );
        Some(PixelTable {
            position,
            stored,
            linear: self.color.linearize_with_gain(stored, hdr),
            linear_nits: self
                .color
                .read_with_gain(stored, hdr, self.viewing.sdr_white_nits)
                .nits,
            screen,
            screen_nits: scrgb_nits(screen),
        })
    }
}

/// Where the image's brightest 0.1% starts, in nits: where the SDR look
/// puts white, up to its cap.
fn sdr_look_top_nits(
    color: &ColorDescription,
    analysis: Option<&Analysis>,
    viewing: &Viewing,
) -> Option<f32> {
    analysis
        .and_then(Analysis::sdr_look_top)
        .map(|top| top * color.luminance().unit_nits(viewing.sdr_white_nits))
}

/// The note under Highlights in SDR: what the choice does to `image`, its
/// color and its statistics, or with no image, as in the compare view, to
/// every image.
pub fn sdr_look_note(
    image: Option<(&DecodedImage, &ColorDescription, Option<&Analysis>)>,
    viewing: &Viewing,
) -> String {
    const ROLL_OFF: &str = "Highlights roll off to white, as in Theia's SDR JPEGs.";
    const ALSO: &str = "Also on an SDR display.";
    if viewing.sdr_highlights == SdrHighlights::Clip {
        return format!(
            "Everything above SDR white shows as white, so you see which highlights SDR \
             loses. {ALSO}"
        );
    }
    let Some((image, color, analysis)) = image else {
        return format!(
            "{ROLL_OFF} Each image's white is where its brightest 0.1% starts, up to \
             {SDR_LOOK_PEAK_CAP_NITS:.0} nits. {ALSO}"
        );
    };
    let sdr_base = image
        .gain_map
        .as_ref()
        .is_some_and(|map| map.params.base_is_sdr());
    if sdr_base && !viewing.full_gain_map {
        return "Gain-map images show their own SDR image, as an SDR screen does. With Full \
                gain map, their HDR picture is tone-mapped."
            .to_owned();
    }
    if !color.transfer.is_hdr() && !sdr_base {
        return "SDR images show as they are. HDR images roll off to white, as in Theia's \
                SDR JPEGs."
            .to_owned();
    }
    let Some(top) = sdr_look_top_nits(color, analysis, viewing) else {
        return format!("{ROLL_OFF} Until the image is measured, they clip. {ALSO}");
    };
    let white = if sdr_look_peak(top, viewing.sdr_white_nits, viewing.exposure_stops) <= 1.0 {
        "White is SDR white: this image's brightest 0.1% is no brighter at this exposure."
            .to_owned()
    } else if top > SDR_LOOK_PEAK_CAP_NITS {
        format!(
            "White is the {SDR_LOOK_PEAK_CAP_NITS:.0}-nit cap: this image's brightest 0.1% \
             starts at {} nits.",
            grouped(top)
        )
    } else {
        format!(
            "White is {} nits, where this image's brightest 0.1% starts.",
            grouped(top)
        )
    };
    format!("{ROLL_OFF} {white} {ALSO}")
}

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
/// "Encoded" for integer codes; "Base" for the image under a gain map.
pub fn stored_label(image: &DecodedImage) -> &'static str {
    if image.gain_map.is_some() {
        return "Base";
    }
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
pub fn pixel_note(shown: &Appearance<'_>) -> String {
    let color = shown.color;
    let primaries = primaries_name(color.display_primaries());
    let picture = match shown.gain {
        None => ".",
        Some((map, _)) if map.params.base_is_sdr() => {
            ": the full HDR picture, with the whole gain map. Base is the SDR image as stored."
        }
        Some(_) => ": the HDR picture, as Base stores it. The gain map turns it into an SDR one.",
    };
    let mut note = match (&color.transfer, color.luminance()) {
        (Transfer::LinearScrgb, _) => "scRGB: sRGB primaries, 1.0 = 80 nits, absolute. Values \
            below 0 or above 1 hold colors outside sRGB and HDR."
            .to_owned(),
        (transfer, Luminance::Absolute) => format!(
            "Linear in {primaries} primaries, 1.0 = 80 nits. {transfer} is absolute: the nits \
             come from the file."
        ),
        (_, Luminance::Relative) => {
            format!("Linear in {primaries} primaries, 1.0 = SDR white{picture}")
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
    let after = match (shown.output, shown.viewing.sdr_preview) {
        (Output::Sdr, _) => "as the SDR output shows it, up to SDR white",
        (Output::ScRgb, true) => "after exposure and SDR preview",
        (Output::ScRgb, false) => "after exposure",
    };
    match shown.gain {
        None => note.push_str(&format!(" On screen is scRGB {after}.")),
        Some((_, weight)) => {
            let share = if weight <= 0.0 {
                "none".to_owned()
            } else if weight >= 1.0 {
                "all".to_owned()
            } else {
                format!("{:.0}%", weight * 100.0)
            };
            note.push_str(&format!(
                " On screen is scRGB with {share} of the gain map, {after}."
            ));
        }
    }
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

/// The Color section's gain-map rows (FR-1.7): how strong the map is, the
/// headroom it needs to apply in full (its HDR capacity), and how much of
/// it the window shows on a display peaking at `peak_nits`. A map the file
/// announces but doesn't hold gets one row saying so.
pub fn gain_map_rows(
    image: &DecodedImage,
    viewing: &Viewing,
    output: Output,
    peak_nits: Option<f32>,
) -> Vec<(&'static str, String)> {
    let Some(map) = &image.gain_map else {
        return match &image.source.gain_map_problem {
            Some(problem) => vec![(
                "Gain map",
                format!("{}; shown as SDR", capitalized(problem)),
            )],
            None => Vec::new(),
        };
    };
    let params = &map.params;
    let stops = params.max_gain_stops();
    let factor = stops.exp2();
    let factor = if factor < 10.0 {
        format!("{factor:.1}")
    } else {
        format!("{factor:.0}")
    };
    let strength = format!(
        "Up to {stops:.1} stops (×{factor}), {}",
        map.metadata.label()
    );
    // The HDR rendition's headroom, and the other one's: 0 for an SDR base.
    let full = params.alternate_headroom.max(params.base_headroom);
    let least = params.alternate_headroom.min(params.base_headroom);
    let white = viewing.sdr_white_nits;
    let nits = |stops: f32| grouped(white * stops.exp2());
    let capacity = if least > 0.0 {
        format!(
            "{least:.1} to {full:.1} stops ({} to {} nits)",
            nits(least),
            nits(full)
        )
    } else {
        format!("{full:.1} stops ({} nits)", nits(full))
    };
    let weight = viewing.gain_map_weight(params, peak_nits);
    let applied = match peak_nits {
        _ if viewing.full_gain_map => "All of it: Full gain map is on".to_owned(),
        _ if viewing.sdr_preview => "None: SDR preview shows the SDR image".to_owned(),
        _ if output == Output::Sdr => "None: the output is SDR".to_owned(),
        None => "All of it: the display's peak is unknown".to_owned(),
        Some(peak) => {
            let headroom = (peak / white).log2();
            if headroom <= 0.0 {
                "None: the display has no room above SDR white".to_owned()
            } else if !params.base_is_sdr() {
                format!(
                    "{:.0}%: the display has {headroom:.1} stops",
                    weight * 100.0
                )
            } else if weight >= 1.0 {
                format!("All of it: the display has {headroom:.1} stops")
            } else if weight <= 0.0 {
                format!("None: the display has {headroom:.1} of the {least:.1} stops it starts at")
            } else {
                format!(
                    "{:.0}%: the display has {headroom:.1} of the {full:.1} stops",
                    weight * 100.0
                )
            }
        }
    };
    vec![
        ("Gain map", strength),
        ("HDR capacity", capacity),
        ("Applied", applied),
    ]
}

/// A whole number with commas between thousands, as in "3,248".
fn grouped(value: f32) -> String {
    let digits = format!("{:.0}", value.max(0.0));
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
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

/// The EXIF people look for, each row only when the file has it.
pub fn exif_rows(exif: &Exif) -> Vec<(&'static str, String)> {
    // A phone puts only its system's version in Software, so the camera
    // goes with it.
    let made_with: Vec<String> = [exif.camera(), exif.software().map(str::to_owned)]
        .into_iter()
        .flatten()
        .collect();
    let mut rows = Vec::new();
    if !made_with.is_empty() {
        rows.push(("Made with", shortened(&made_with.join(" · "))));
    }
    if let Some(description) = exif.description() {
        rows.push(("Description", shortened(description)));
    }
    if let Some(taken) = exif.taken() {
        // "2026:06:14 18:32:05": the date with dashes, the time without
        // seconds.
        let (date, time) = taken.split_at(10);
        rows.push(("Taken", format!("{}{}", date.replace(':', "-"), &time[..6])));
    }
    if exif.has_location() {
        // Where it is shows only in the list, so that a glance at the
        // details, or a screenshot of them, doesn't give it away.
        rows.push(("Location", "Saved in this file".to_owned()));
    }
    rows
}

/// The heading over a group's tags in the list of all, if it has one.
pub fn exif_heading(group: Group) -> Option<&'static str> {
    match group {
        Group::Image | Group::Photo | Group::Interop => None,
        Group::Location => Some("Location"),
        Group::Thumbnail => Some("Thumbnail"),
    }
}

/// Every tag as text, a line each, for the clipboard.
pub fn exif_text(exif: &Exif) -> String {
    let mut text = String::new();
    let mut above = None;
    for tag in &exif.tags {
        let heading = exif_heading(tag.group);
        if above != Some(heading) {
            if above.is_some() {
                text.push('\n');
            }
            if let Some(heading) = heading {
                text.push_str(heading);
                text.push('\n');
            }
            above = Some(heading);
        }
        text.push_str(&format!("{}: {}\n", tag.name(), tag.text()));
    }
    text
}

/// `text`, or its start when it is too long to show.
pub fn shortened(text: &str) -> String {
    const MOST_CHARS: usize = 1000;
    const MOST_LINES: usize = 40;
    let mut lines = 1;
    let end = text
        .char_indices()
        .enumerate()
        .find(|&(count, (_, c))| {
            lines += usize::from(c == '\n');
            count >= MOST_CHARS || lines > MOST_LINES
        })
        .map(|(_, (at, _))| at);
    match end {
        Some(end) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// An error as the views show it, with its first letter in upper case.
pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use theia_codecs::{GainMapMetadata, SourceFormat, SourceInfo};
    use theia_core::color::GainMapParams;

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
            gain_map: None,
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
            gain_map: None,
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
        let shown = Appearance::new(&image, &color, None, &viewing, Output::ScRgb, None);
        let table = shown.pixel([0, 0]).unwrap();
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
        assert!(shown.pixel([1, 0]).is_none());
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
        let note = |color: ColorDescription, output| {
            let image = image(Samples::U8(vec![255; 4]), color);
            let viewing = Viewing::default();
            pixel_note(&Appearance::new(
                &image,
                &image.color,
                None,
                &viewing,
                output,
                None,
            ))
        };
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        assert_eq!(
            note(pq, Output::ScRgb),
            "Linear in Rec.2020 primaries, 1.0 = 80 nits. PQ is absolute: the nits come from \
             the file. On screen is scRGB after exposure."
        );
        let assumed = ColorDescription::srgb(ColorOrigin::FormatDefault);
        assert_eq!(
            note(assumed, Output::Sdr),
            "Linear in sRGB primaries, 1.0 = SDR white. The file has no color tags, so sRGB is \
             assumed. On screen is scRGB as the SDR output shows it, up to SDR white."
        );
    }

    /// An sRGB JPEG's white pixel under a one-channel map that adds up to
    /// 2 stops, in full from 2 stops of headroom.
    fn gain_map_white() -> DecodedImage {
        let color = ColorDescription::srgb(ColorOrigin::Embedded);
        let mut image = image(Samples::U8(vec![255, 255, 255, 255]), color);
        image.gain_map = Some(GainMap {
            width: 1,
            height: 1,
            channels: 1,
            samples: vec![255],
            params: GainMapParams {
                min_stops: [0.0; 3],
                max_stops: [2.0; 3],
                gamma: [1.0; 3],
                offset_base: [0.0; 3],
                offset_alternate: [0.0; 3],
                base_headroom: 0.0,
                alternate_headroom: 2.0,
            },
            metadata: GainMapMetadata::UltraHdrXmp,
        });
        image
    }

    /// Linear is the full HDR picture; on screen is what the display shows,
    /// with as much of the map as the image is drawn with. A 406-nit
    /// display at SDR white 203 has 1 of the 2 stops: half the map.
    #[test]
    fn gain_map_pixel_reads_the_full_picture() {
        let image = gain_map_white();
        let viewing = Viewing::default();
        let read = |viewing: &Viewing, drawn: f32| {
            let peak = Some(406.0);
            let shown = Appearance::new(&image, &image.color, None, viewing, Output::ScRgb, peak);
            assert!((shown.uniform().gain_weight - drawn).abs() < 1.0e-6);
            shown.pixel([0, 0]).unwrap()
        };
        let table = read(&viewing, 0.5);
        assert!(table.linear.iter().all(|v| (v - 4.0).abs() < 1.0e-4));
        assert!((table.linear_nits - 812.0).abs() < 0.5);
        assert!((table.screen_nits - 406.0).abs() < 0.5);
        let full = Viewing {
            full_gain_map: true,
            ..viewing
        };
        assert!((read(&full, 1.0).screen_nits - 812.0).abs() < 0.5);
        let preview = Viewing {
            sdr_preview: true,
            ..viewing
        };
        let table = read(&preview, 0.0);
        assert!((table.linear_nits - 812.0).abs() < 0.5);
        assert!((table.screen_nits - 203.0).abs() < 0.5);
        assert_eq!(stored_label(&image), "Base");
        assert_eq!(stored_values(&image, table.stored), ["255", "255", "255"]);
    }

    /// The SDR look applies to HDR light in SDR, once the statistics are
    /// in: not to SDR images, nor to a gain-map image's SDR base.
    #[test]
    fn the_sdr_look_follows_what_is_drawn() {
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let hdr = image(Samples::U16(vec![65535; 4]), pq.clone());
        let analysis = theia_codecs::analyze(&hdr, &pq);
        let preview = Viewing {
            sdr_preview: true,
            ..Viewing::default()
        };
        let look = |image: &DecodedImage, viewing: &Viewing, analysis| {
            let shown = Appearance::new(
                image,
                &image.color,
                analysis,
                viewing,
                Output::ScRgb,
                Some(1000.0),
            );
            let drawn = shown.uniform().sdr_look[0];
            assert_eq!(drawn, shown.look.map_or(0.0, |look| look.peak()));
            shown.look
        };
        // 10,000 nits is capped at 800: white is 800 / 203 SDR whites.
        let shown = look(&hdr, &preview, Some(&analysis)).expect("an HDR image in SDR preview");
        assert!((shown.peak() - 800.0 / 203.0).abs() < 1.0e-5);
        assert_eq!(look(&hdr, &preview, None), None, "statistics not in yet");
        assert_eq!(
            look(&hdr, &Viewing::default(), Some(&analysis)),
            None,
            "HDR output"
        );

        let srgb = ColorDescription::srgb(ColorOrigin::Embedded);
        let sdr = image(Samples::U8(vec![255; 4]), srgb.clone());
        let analysis = theia_codecs::analyze(&sdr, &srgb);
        assert_eq!(look(&sdr, &preview, Some(&analysis)), None, "an SDR image");

        // A gain-map image shows its SDR base in SDR preview, and its HDR
        // picture, tone-mapped, with Full gain map on.
        let map = gain_map_white();
        let analysis = theia_codecs::analyze(&map, &map.color);
        assert_eq!(look(&map, &preview, Some(&analysis)), None);
        let full = Viewing {
            full_gain_map: true,
            ..preview
        };
        let shown = look(&map, &full, Some(&analysis)).expect("the HDR picture");
        // Its HDR picture is 4 SDR whites, 812 nits, past the 800-nit cap.
        assert!((shown.peak() - 800.0 / 203.0).abs() < 1.0e-3);
    }

    /// The note under Highlights in SDR says where white is for this
    /// image, or why the look leaves it alone.
    #[test]
    fn the_sdr_look_note_says_where_white_is() {
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let gray = |nits: f32| {
            let code = (pq_code(nits) * 65535.0).round() as u16;
            image(Samples::U16(vec![code, code, code, 65535]), pq.clone())
        };
        let note = |image: &DecodedImage, viewing: &Viewing, measured: bool| {
            let analysis = theia_codecs::analyze(image, &image.color);
            sdr_look_note(
                Some((image, &image.color, measured.then_some(&analysis))),
                viewing,
            )
        };
        let viewing = Viewing::default();
        let roll_off = "Highlights roll off to white, as in Theia's SDR JPEGs.";

        // White follows the image up to the cap. The statistics read the
        // top of a histogram bin, within half a percent.
        let shown = note(&gray(500.0), &viewing, true);
        let white: f32 = shown
            .strip_prefix(&format!("{roll_off} White is "))
            .and_then(|rest| rest.split(' ').next())
            .and_then(|nits| nits.parse().ok())
            .unwrap_or_else(|| panic!("{shown}"));
        assert!((white - 500.0).abs() < 3.0, "{shown}");
        assert!(
            shown.ends_with("where this image's brightest 0.1% starts. Also on an SDR display.")
        );
        let capped = note(&gray(4000.0), &viewing, true);
        assert!(
            capped.starts_with(&format!(
                "{roll_off} White is the 800-nit cap: this image's brightest 0.1% starts at 4,0"
            )),
            "{capped}"
        );
        let darker = Viewing {
            exposure_stops: -3.0,
            ..viewing
        };
        assert_eq!(
            note(&gray(500.0), &darker, true),
            format!(
                "{roll_off} White is SDR white: this image's brightest 0.1% is no brighter at \
                 this exposure. Also on an SDR display."
            )
        );
        assert_eq!(
            note(&gray(500.0), &viewing, false),
            format!("{roll_off} Until the image is measured, they clip. Also on an SDR display.")
        );

        // SDR images, and gain-map images showing their SDR image, show as
        // they are; Full gain map tone-maps the HDR picture.
        let srgb = ColorDescription::srgb(ColorOrigin::Embedded);
        let sdr = image(Samples::U8(vec![255; 4]), srgb);
        assert!(note(&sdr, &viewing, true).starts_with("SDR images show as they are."));
        let map = gain_map_white();
        assert!(note(&map, &viewing, true).starts_with("Gain-map images show their own SDR image"));
        let full = Viewing {
            full_gain_map: true,
            ..viewing
        };
        assert!(
            note(&map, &full, true).contains("800-nit cap"),
            "812 nits is past the cap"
        );

        // Clip says the same for every image, and so does compare.
        let clip = Viewing {
            sdr_highlights: SdrHighlights::Clip,
            ..viewing
        };
        let clipped = "Everything above SDR white shows as white, so you see which highlights \
                       SDR loses. Also on an SDR display.";
        assert_eq!(note(&gray(500.0), &clip, true), clipped);
        assert_eq!(sdr_look_note(None, &clip), clipped);
        assert_eq!(
            sdr_look_note(None, &viewing),
            format!(
                "{roll_off} Each image's white is where its brightest 0.1% starts, up to 800 \
                 nits. Also on an SDR display."
            )
        );
    }

    #[test]
    fn gain_map_rows_say_how_much_is_shown() {
        let image = gain_map_white();
        let viewing = Viewing::default();
        let applied = |viewing: &Viewing, output, peak| {
            let rows = gain_map_rows(&image, viewing, output, peak);
            assert_eq!(
                rows[0],
                ("Gain map", "Up to 2.0 stops (×4.0), Ultra HDR".to_owned())
            );
            assert_eq!(rows[1].0, "HDR capacity");
            assert_eq!(rows[2].0, "Applied");
            rows[2].1.clone()
        };
        assert_eq!(
            gain_map_rows(&image, &viewing, Output::ScRgb, None)[1].1,
            "2.0 stops (812 nits)"
        );
        assert_eq!(
            applied(&viewing, Output::ScRgb, Some(406.0)),
            "50%: the display has 1.0 of the 2.0 stops"
        );
        assert_eq!(
            applied(&viewing, Output::ScRgb, Some(1000.0)),
            "All of it: the display has 2.3 stops"
        );
        assert_eq!(
            applied(&viewing, Output::ScRgb, Some(203.0)),
            "None: the display has no room above SDR white"
        );
        assert_eq!(
            applied(&viewing, Output::ScRgb, None),
            "All of it: the display's peak is unknown"
        );
        assert_eq!(
            applied(&viewing, Output::Sdr, Some(203.0)),
            "None: the output is SDR"
        );
        let full = Viewing {
            full_gain_map: true,
            ..viewing
        };
        assert_eq!(
            applied(&full, Output::Sdr, Some(203.0)),
            "All of it: Full gain map is on"
        );
        let preview = Viewing {
            sdr_preview: true,
            ..viewing
        };
        assert_eq!(
            applied(&preview, Output::ScRgb, Some(406.0)),
            "None: SDR preview shows the SDR image"
        );
        // Full gain map wins: SDR preview tone-maps the HDR picture.
        let preview_full = Viewing {
            sdr_preview: true,
            ..full
        };
        assert_eq!(
            applied(&preview_full, Output::ScRgb, Some(406.0)),
            "All of it: Full gain map is on"
        );
        // A map that starts above SDR white names both ends.
        let mut late = gain_map_white();
        late.gain_map.as_mut().unwrap().params.base_headroom = 0.5;
        let rows = gain_map_rows(&late, &viewing, Output::ScRgb, Some(250.0));
        assert_eq!(rows[1].1, "0.5 to 2.0 stops (287 to 812 nits)");
        assert_eq!(
            rows[2].1,
            "None: the display has 0.3 of the 0.5 stops it starts at"
        );
        // No map: no rows, unless the file announced one.
        let mut plain = gain_map_white();
        plain.gain_map = None;
        assert!(gain_map_rows(&plain, &viewing, Output::ScRgb, None).is_empty());
        plain.source.gain_map_problem =
            Some("announced, but the file holds no gain map".to_owned());
        assert_eq!(
            gain_map_rows(&plain, &viewing, Output::ScRgb, None),
            [(
                "Gain map",
                "Announced, but the file holds no gain map; shown as SDR".to_owned()
            )]
        );
        assert_eq!(grouped(812.4), "812");
        assert_eq!(grouped(9846.0), "9,846");
        assert_eq!(grouped(1_234_567.0), "1,234,567");
    }

    #[test]
    fn gain_map_note_says_what_linear_holds() {
        let image = gain_map_white();
        let viewing = Viewing::default();
        let note = |output, peak| {
            let peak = Some(peak);
            pixel_note(&Appearance::new(
                &image,
                &image.color,
                None,
                &viewing,
                output,
                peak,
            ))
        };
        assert_eq!(
            note(Output::ScRgb, 406.0),
            "Linear in sRGB primaries, 1.0 = SDR white: the full HDR picture, with the whole \
             gain map. Base is the SDR image as stored. On screen is scRGB with 50% of the \
             gain map, after exposure."
        );
        assert!(note(Output::Sdr, 203.0).ends_with(
            "On screen is scRGB with none of the gain map, as the SDR output \
                            shows it, up to SDR white."
        ));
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
