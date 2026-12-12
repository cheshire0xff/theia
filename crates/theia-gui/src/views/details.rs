//! The details sidebar: Inspect, Image and Viewing tabs.

use egui::{
    Align2, Color32, CornerRadius, Margin, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use theia_codecs::{Analysis, Samples};
use theia_core::color::{
    ColorDescription, DEFAULT_SDR_WHITE_NITS, Output, ProfilePreset, SdrHighlights,
};

use super::histogram::{self, Marks};
use super::{Current, Frame, Stats};
use crate::icons::Icon;
use crate::inspect::{self, PixelTable, Tagging};
use crate::loader::LoadedImage;
use crate::session::{DetailsTab, Pin};
use crate::theme::{self, Accent, tone};
use crate::widgets::{self, SliderFill};

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>) {
    let labels = DetailsTab::ALL.map(DetailsTab::label);
    let selected = DetailsTab::ALL
        .iter()
        .position(|tab| *tab == frame.session.tab)
        .unwrap_or(0);
    if let Some(clicked) = widgets::tabs(ui, frame.accent, &labels, selected) {
        frame.session.tab = DetailsTab::ALL[clicked];
    }
    widgets::scroll(ui, egui::ScrollArea::vertical().auto_shrink(false), |ui| {
        egui::Frame::NONE
            .inner_margin(Margin {
                left: 24,
                right: 24,
                top: 0,
                bottom: 24,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                match frame.session.tab {
                    DetailsTab::Inspect => inspect_tab(ui, frame),
                    DetailsTab::Image => image_tab(ui, frame),
                    DetailsTab::Viewing => viewing_tab(ui, frame, true),
                }
            });
    });
}

/// A section: 16 px above and below, a line under it unless it is last.
pub(super) fn section(ui: &mut Ui, last: bool, add_contents: impl FnOnce(&mut Ui)) {
    ui.add_space(16.0 - 10.0);
    ui.vertical(add_contents);
    ui.add_space(16.0 - 10.0);
    if !last {
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(
            line.x_range(),
            line.center().y,
            Stroke::new(1.0, tone::LINE),
        );
    }
}

pub(super) fn heading(ui: &mut Ui, text: &str) {
    widgets::label(ui, text, theme::strong(theme::HEADING), tone::TEXT);
}

pub(super) fn muted_note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .font(theme::text(theme::SMALL))
            .color(tone::MUTED),
    );
}

fn inspect_tab(ui: &mut Ui, frame: &mut Frame<'_>) {
    let Current::Ready(loaded) = frame.current else {
        section(ui, true, |ui| {
            heading(ui, "Pixel");
            muted_note(ui, "Open an image to read its pixels.");
        });
        return;
    };
    let color = frame.active_color(loaded);
    let look = inspect::sdr_look(
        &loaded.image,
        &color,
        frame.stats.ready(),
        &frame.session.viewing,
        frame.output,
        frame.peak_nits,
    );
    // The pixel under the cursor, for its table and the histogram.
    let table = frame.session.inspect_at.and_then(|position| {
        PixelTable::read(
            &loaded.image,
            &color,
            &frame.session.viewing,
            frame.output,
            frame.peak_nits,
            look.as_ref(),
            position,
        )
    });
    pixel_section(ui, frame, loaded, &color, table);
    let stats = frame.stats;
    histogram_section(ui, frame, stats, table, None);
    statistics_section(ui, frame, stats, loaded, None);
    pins_section(ui, frame, loaded, &color);
}

fn pixel_section(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    loaded: &LoadedImage,
    color: &ColorDescription,
    table: Option<PixelTable>,
) {
    let accent = frame.accent;
    let size = [loaded.image.width, loaded.image.height];
    section(ui, false, |ui| {
        let mut pin = false;
        ui.horizontal(|ui| {
            heading(ui, "Pixel");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(table) = &table {
                    pin = widgets::text_button(ui, accent, "Pin (P)", None)
                        .on_hover_text("Pin this pixel (P)")
                        .clicked();
                    widgets::label(
                        ui,
                        format!("{}, {}", table.position[0], table.position[1]),
                        theme::numbers(),
                        tone::MUTED,
                    );
                    swatch(ui, table.swatch(frame.ui_white_nits));
                }
            });
        });
        let Some(table) = table else {
            muted_note(ui, "Point at the image to read a pixel.");
            return;
        };
        if pin {
            frame.session.pin(table.position, size);
        }
        value_table(
            ui,
            &[
                (
                    inspect::stored_label(&loaded.image),
                    inspect::stored_values(&loaded.image, table.stored),
                    None,
                ),
                (
                    "Linear",
                    table.linear.map(inspect::number),
                    Some(table.linear_nits),
                ),
                (
                    "On screen",
                    table.screen.map(inspect::number),
                    Some(table.screen_nits),
                ),
            ],
        );
        let viewing = &frame.session.viewing;
        let gain = loaded.image.gain_map.as_ref().map(|map| {
            (
                &map.params,
                viewing.gain_map_weight(&map.params, frame.peak_nits),
            )
        });
        muted_note(ui, inspect::pixel_note(color, viewing, frame.output, gain));
    });
}

/// The nits of the analysis's 1.0: 80 for absolute content, SDR white for
/// relative content.
fn unit_nits(frame: &Frame<'_>, analysis: &Analysis) -> f32 {
    analysis
        .color
        .luminance()
        .unit_nits(frame.session.viewing.sdr_white_nits)
}

fn marks(frame: &Frame<'_>) -> Marks {
    Marks {
        sdr_white_nits: frame.session.viewing.sdr_white_nits,
        peak_nits: frame.peak_nits,
    }
}

/// The histogram of an image, with `table`'s pixel as stems. In the
/// compare view `letter` names the image and its disc follows the heading.
pub(super) fn histogram_section(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    stats: Stats<'_>,
    table: Option<PixelTable>,
    letter: Option<char>,
) {
    let accent = frame.accent;
    section(ui, false, |ui| {
        ui.horizontal(|ui| {
            heading(ui, "Histogram");
            if let Some(letter) = letter {
                letter_disc(ui, letter, accent.color);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Right to left: Log is added first so Linear shows first.
                let log = &mut frame.session.histogram_log;
                if let Some(clicked) = widgets::segmented(
                    ui,
                    accent,
                    &[
                        ("Log", "Logarithmic vertical scale: shows small counts"),
                        ("Linear", "Linear vertical scale"),
                    ],
                    Some(if *log { 0 } else { 1 }),
                    26.0,
                ) {
                    *log = clicked == 0;
                }
            });
        });
        match stats {
            Stats::Ready(analysis) => {
                let unit = unit_nits(frame, analysis);
                histogram::chart(
                    ui,
                    accent,
                    analysis,
                    unit,
                    marks(frame),
                    frame.session.histogram_log,
                    table.map(|table| inspect::histogram_pixel(&table, unit)),
                );
                histogram::legend(ui, accent, marks(frame));
            }
            Stats::Measuring => muted_note(ui, "Measuring…"),
            Stats::Failed(error) => muted_note(ui, capitalized(error)),
        }
    });
}

/// The statistics of an image; `letter` as for [`histogram_section`].
pub(super) fn statistics_section(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    stats: Stats<'_>,
    loaded: &LoadedImage,
    letter: Option<char>,
) {
    let accent = frame.accent;
    // The last section in the compare view, which has no pins.
    section(ui, letter.is_some(), |ui| {
        ui.horizontal(|ui| {
            heading(ui, "Statistics");
            if let Some(letter) = letter {
                letter_disc(ui, letter, accent.color);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::label(
                    ui,
                    "Whole image, linear",
                    theme::text(theme::SMALL),
                    tone::MUTED,
                );
            });
        });
        let analysis = match stats {
            Stats::Ready(analysis) => analysis,
            Stats::Measuring => {
                muted_note(ui, "Measuring…");
                return;
            }
            Stats::Failed(error) => {
                muted_note(ui, capitalized(error));
                return;
            }
        };
        let unit = unit_nits(frame, analysis);
        match inspect::statistics_rows(analysis, unit) {
            Some(rows) => value_table(
                ui,
                &rows.map(|(label, values, nits)| (label, values.map(inspect::number), Some(nits))),
            ),
            None => muted_note(ui, "No pixel has a finite value."),
        }
        let floating_point = matches!(loaded.image.samples, Samples::F16(_));
        let shares = inspect::statistics_shares(
            analysis,
            unit,
            frame.session.viewing.sdr_white_nits,
            frame.peak_nits,
            floating_point,
        );
        share_grid(ui, &shares);
    });
}

/// Label and value pairs in two columns, values in Cascadia Mono.
fn share_grid(ui: &mut Ui, items: &[(&str, String)]) {
    let width = ui.available_width();
    let gap = 16.0;
    let column = (width - gap) / 2.0;
    let row_height = 20.0;
    let rows = items.len().div_ceil(2);
    let (rect, _) = ui.allocate_exact_size(vec2(width, row_height * rows as f32), Sense::hover());
    for (index, (label, value)) in items.iter().enumerate() {
        let left = rect.left() + (index % 2) as f32 * (column + gap);
        let y = rect.top() + row_height * ((index / 2) as f32 + 0.5);
        widgets::paint_text(
            ui,
            pos2(left, y),
            Align2::LEFT_CENTER,
            label,
            theme::text(theme::BODY),
            tone::MUTED,
        );
        widgets::paint_text(
            ui,
            pos2(left + column, y),
            Align2::RIGHT_CENTER,
            value,
            theme::numbers(),
            tone::TEXT,
        );
    }
}

fn pins_section(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    loaded: &LoadedImage,
    color: &ColorDescription,
) {
    let accent = frame.accent;
    let size = [loaded.image.width, loaded.image.height];
    section(ui, true, |ui| {
        let pins = frame.session.pins_for(size).to_vec();
        ui.horizontal(|ui| {
            heading(ui, "Pinned pixels");
            if !pins.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::text_button(ui, accent, "Clear", None).clicked() {
                        frame.session.pins.clear();
                    }
                });
            }
        });
        let look = inspect::sdr_look(
            &loaded.image,
            color,
            frame.stats.ready(),
            &frame.session.viewing,
            frame.output,
            frame.peak_nits,
        );
        let rows: Vec<(Pin, PixelTable)> = pins
            .iter()
            .filter_map(|pin| {
                PixelTable::read(
                    &loaded.image,
                    color,
                    &frame.session.viewing,
                    frame.output,
                    frame.peak_nits,
                    look.as_ref(),
                    pin.at,
                )
                .map(|table| (*pin, table))
            })
            .collect();
        if !rows.is_empty()
            && let Some(number) = pin_table(ui, accent, &rows, frame.ui_white_nits)
        {
            frame.session.unpin(number);
        }
        let hidden = if pins.is_empty() {
            frame.session.pins.len()
        } else {
            0
        };
        muted_note(
            ui,
            inspect::pins_note(pins.len(), hidden, frame.session.pins_size),
        );
    });
}

/// A pin row's marker and swatch, before its values.
const PIN_LEAD: f32 = 50.0;
/// The unpin button at a pin row's end, with its gap.
const PIN_BUTTON: f32 = 32.0;

/// The pinned pixels as a table: a header, then per pin its marker,
/// swatch, linear R, G and B, nits and an unpin button. The position shows
/// when the row is hovered: four values of up to 7 characters (125.000,
/// 10000.0) leave no room for it. Returns the pin whose unpin button was
/// clicked.
fn pin_table(
    ui: &mut Ui,
    accent: Accent,
    rows: &[(Pin, PixelTable)],
    ui_white_nits: f32,
) -> Option<u8> {
    const HEADER: f32 = 22.0;
    const ROW: f32 = 32.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(
        vec2(width, HEADER + ROW * rows.len() as f32),
        Sense::hover(),
    );
    let column = (width - PIN_LEAD - PIN_BUTTON) / 4.0;
    let edges: [f32; 4] =
        std::array::from_fn(|index| rect.right() - PIN_BUTTON - column * (3 - index) as f32);

    let header_y = rect.top() + HEADER / 2.0;
    widgets::paint_text(
        ui,
        pos2(rect.left(), header_y),
        Align2::LEFT_CENTER,
        "Linear",
        theme::text(theme::SMALL),
        tone::MUTED,
    );
    for (edge, (text, color)) in edges.iter().zip(VALUE_HEADINGS) {
        widgets::paint_text(
            ui,
            pos2(*edge, header_y),
            Align2::RIGHT_CENTER,
            text,
            theme::numbers(),
            color,
        );
    }

    let mut unpinned = None;
    for (row, (pin, table)) in rows.iter().enumerate() {
        let y = rect.top() + HEADER + ROW * (row as f32 + 0.5);
        pin_marker(ui.painter(), pos2(rect.left() + 10.0, y), pin.number, 10.0);
        let [r, g, b] = table.swatch(ui_white_nits).map(theme::srgb_from_linear);
        ui.painter().rect(
            Rect::from_center_size(pos2(rect.left() + 35.0, y), vec2(14.0, 14.0)),
            CornerRadius::same(3),
            Color32::from_rgb(r, g, b),
            Stroke::new(1.0, Color32::from_white_alpha(41)),
            StrokeKind::Inside,
        );
        let row_rect = Rect::from_min_max(
            pos2(rect.left(), y - ROW / 2.0),
            pos2(rect.right() - PIN_BUTTON, y + ROW / 2.0),
        );
        ui.interact(row_rect, ui.id().with(("pin", pin.number)), Sense::hover())
            .on_hover_text(format!("{}, {}", pin.at[0], pin.at[1]));
        let [r, g, b] = table.linear.map(inspect::number);
        for (edge, value) in edges
            .iter()
            .zip([r, g, b, inspect::nits(table.linear_nits)])
        {
            widgets::paint_text(
                ui,
                pos2(*edge, y),
                Align2::RIGHT_CENTER,
                &value,
                theme::numbers(),
                tone::TEXT,
            );
        }
        if unpin_button(ui, accent, pin.number, pos2(rect.right() - 14.0, y)) {
            unpinned = Some(pin.number);
        }
    }
    unpinned
}

/// A pin's unpin button, centered on `center`. Returns whether it was
/// clicked.
fn unpin_button(ui: &mut Ui, accent: Accent, number: u8, center: egui::Pos2) -> bool {
    let button = Rect::from_center_size(center, vec2(28.0, 28.0));
    let response = ui
        .interact(button, ui.id().with(("unpin", number)), Sense::click())
        .on_hover_text("Unpin");
    if response.hovered() {
        ui.painter()
            .rect_filled(button, CornerRadius::same(4), tone::HOVER);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            button,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }
    Icon::Close.paint(
        ui,
        Rect::from_center_size(button.center(), vec2(14.0, 14.0)),
        tone::MUTED,
    );
    response.clicked()
}

/// A pin's numbered marker: a white ring on a dark disc, as on the image.
pub fn pin_marker(painter: &egui::Painter, center: egui::Pos2, number: u8, radius: f32) {
    painter.circle(
        center,
        radius - 1.0,
        Color32::from_black_alpha(158),
        Stroke::new(2.0, Color32::WHITE),
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        number.to_string(),
        egui::FontId::new(11.0, theme::semibold()),
        Color32::WHITE,
    );
}

/// A letter naming an image of a comparison: a 20 px disc, white, or
/// `fill` for the image the details show, with black text.
pub(super) fn letter_disc(ui: &mut Ui, letter: char, fill: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    paint_letter(ui.painter(), rect.center(), letter, fill);
    response
}

/// Paint a letter's disc centered on `center`.
pub(super) fn paint_letter(
    painter: &egui::Painter,
    center: egui::Pos2,
    letter: char,
    fill: Color32,
) {
    painter.circle_filled(center, 10.0, fill);
    painter.text(
        center,
        Align2::CENTER_CENTER,
        letter.to_string(),
        egui::FontId::new(12.0, theme::semibold()),
        tone::PAGE,
    );
}

/// The pixel's color as the UI can show it.
fn swatch(ui: &mut Ui, linear: [f32; 3]) {
    let [r, g, b] = linear.map(theme::srgb_from_linear);
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        Color32::from_rgb(r, g, b),
        Stroke::new(1.0, Color32::from_white_alpha(41)),
        StrokeKind::Inside,
    );
}

/// The value tables' headings, in their colors.
pub(super) const VALUE_HEADINGS: [(&str, Color32); 4] = [
    ("R", tone::RED),
    ("G", tone::GREEN),
    ("B", tone::BLUE),
    ("nits", tone::MUTED),
];

/// Rows of R, G, B and nits under colored headings, numbers right-aligned
/// in Cascadia Mono. A row without nits shows a dash.
fn value_table(ui: &mut Ui, rows: &[(&str, [String; 3], Option<f32>)]) {
    let width = ui.available_width();
    let row_height = 22.0;
    let (rect, _) = ui.allocate_exact_size(
        vec2(width, row_height * (rows.len() + 1) as f32),
        Sense::hover(),
    );
    let label_width = 88.0;
    let column = (width - label_width) / 4.0;
    let right_edge = |index: usize| rect.left() + label_width + column * (index as f32 + 1.0);
    let row_y = |row: usize| rect.top() + row_height * (row as f32 + 0.5);

    for (index, (text, color)) in VALUE_HEADINGS.into_iter().enumerate() {
        widgets::paint_text(
            ui,
            pos2(right_edge(index), row_y(0)),
            Align2::RIGHT_CENTER,
            text,
            theme::numbers(),
            color,
        );
    }
    for (row, (label, values, nits)) in rows.iter().enumerate() {
        let y = row_y(row + 1);
        widgets::paint_text(
            ui,
            pos2(rect.left(), y),
            Align2::LEFT_CENTER,
            label,
            theme::text(theme::BODY),
            tone::MUTED,
        );
        for (index, value) in values.iter().enumerate() {
            widgets::paint_text(
                ui,
                pos2(right_edge(index), y),
                Align2::RIGHT_CENTER,
                value,
                theme::numbers(),
                tone::TEXT,
            );
        }
        let (text, color) = match nits {
            Some(nits) => (inspect::nits(*nits), tone::TEXT),
            None => ("–".to_owned(), tone::MUTED),
        };
        widgets::paint_text(
            ui,
            pos2(right_edge(3), y),
            Align2::RIGHT_CENTER,
            &text,
            theme::numbers(),
            color,
        );
    }
}

pub(super) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn image_tab(ui: &mut Ui, frame: &mut Frame<'_>) {
    let Current::Ready(loaded) = &frame.current else {
        section(ui, true, |ui| {
            heading(ui, "Color");
            muted_note(ui, "Open an image to see its color and file.");
        });
        return;
    };
    let image = &loaded.image;
    let accent = frame.accent;

    section(ui, false, |ui| {
        ui.horizontal(|ui| {
            heading(ui, "Color");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tagging = Tagging::of(&image.color);
                let (fill, color) = match tagging {
                    Tagging::Tagged => (accent.fill, accent.color),
                    Tagging::Assumed | Tagging::Untagged => (
                        Color32::from_rgba_unmultiplied(0xff, 0xb8, 0x6b, 41),
                        tone::WARN,
                    ),
                };
                widgets::badge(ui, tagging.label(), fill, color);
            });
        });
        let shown_as = frame.session.show_as.map(ProfilePreset::label);
        let mut rows = inspect::color_rows(image, shown_as);
        rows.extend(inspect::gain_map_rows(
            image,
            &frame.session.viewing,
            frame.output,
            frame.peak_nits,
        ));
        facts(ui, &rows);
    });

    section(ui, true, |ui| {
        heading(ui, "File");
        facts(
            ui,
            &[
                ("Format", inspect::format_line(image)),
                ("Size", inspect::size_line(image, loaded.file_bytes)),
            ],
        );
        let path = image.path.display().to_string();
        ui.label(
            egui::RichText::new(&path)
                .font(theme::text(theme::SMALL))
                .color(tone::MUTED),
        );
        if widgets::text_button(ui, accent, "Copy path", Some(Icon::Copy)).clicked() {
            ui.ctx().copy_text(path);
        }
    });
}

/// What reports the display's values: Windows' display settings, or on
/// Linux the compositor (KWin on KDE).
const SYSTEM: &str = if cfg!(windows) {
    "Windows"
} else {
    "The system"
};

/// Where SDR white starts when the system reports it.
const SYSTEM_WHITE_NOTE: &str = if cfg!(windows) {
    "Starts at Windows' SDR content brightness"
} else {
    "Starts at the system's SDR brightness"
};

/// Where the display's peak comes from, and when it doesn't apply.
fn peak_note(system_peak: Option<f32>, output: Output) -> String {
    let source = match system_peak {
        Some(nits) => format!("{SYSTEM} reports {nits:.0} nits"),
        None => "The system doesn't report it".to_owned(),
    };
    match output {
        Output::ScRgb => source,
        Output::Sdr => format!("{source}. In SDR output the peak is SDR white"),
    }
}

/// Label and value rows: labels 96 px wide and muted, values wrapping.
fn facts(ui: &mut Ui, rows: &[(&str, String)]) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (label, value) in rows {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(96.0, 18.0), Sense::hover());
                widgets::paint_text(
                    ui,
                    pos2(rect.left(), rect.top()),
                    Align2::LEFT_TOP,
                    label,
                    theme::text(theme::BODY),
                    tone::MUTED,
                );
                ui.add(egui::Label::new(egui::RichText::new(value).color(tone::TEXT)).wrap());
            });
        }
    });
}

/// The viewing controls. The compare view leaves out Show as, which
/// belongs to one image.
pub(super) fn viewing_tab(ui: &mut Ui, frame: &mut Frame<'_>, with_show_as: bool) {
    let accent = frame.accent;
    let system_white = frame.system_sdr_white;
    let system_peak = frame.system_peak_nits;
    let output = frame.output;
    // The image the note under Highlights in SDR speaks of. Compare's
    // note speaks of every image, as each has its own white.
    let shown = match frame.current {
        Current::Ready(loaded) if with_show_as => Some((loaded, frame.active_color(loaded))),
        _ => None,
    };
    let analysis = frame.stats.ready();
    let peak_override = &mut frame.session.peak_override;
    let viewing = &mut frame.session.viewing;
    section(ui, true, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if !with_show_as {
            muted_note(ui, "The image view's controls. They apply to every image.");
            ui.add_space(10.0);
        }

        // SDR white.
        ui.horizontal(|ui| {
            widgets::label(ui, "SDR white", theme::text(theme::BODY), tone::TEXT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::label(
                    ui,
                    format!("{:.0} nits", viewing.sdr_white_nits),
                    theme::numbers(),
                    tone::TEXT,
                );
            });
        });
        widgets::slider(
            ui,
            accent,
            &mut viewing.sdr_white_nits,
            80.0..=1000.0,
            1.0,
            SliderFill::Start,
        );
        muted_note(
            ui,
            if system_white {
                SYSTEM_WHITE_NOTE.to_owned()
            } else {
                format!("Starts at {DEFAULT_SDR_WHITE_NITS:.0} nits, the BT.2408 reference")
            },
        );
        ui.add_space(10.0);

        // Display peak. Unknown until set when the system doesn't report
        // it, as the histogram and statistics treat it; the slider starts
        // at 1000 nits.
        let known = peak_override.or(system_peak);
        let mut peak = known.unwrap_or(1000.0);
        ui.horizontal(|ui| {
            widgets::label(ui, "Display peak", theme::text(theme::BODY), tone::TEXT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let value = match known {
                    Some(nits) => format!("{nits:.0} nits"),
                    None => "unknown".to_owned(),
                };
                widgets::label(ui, value, theme::numbers(), tone::TEXT);
                if peak_override.is_some()
                    && widgets::text_button(ui, accent, "Reset", None).clicked()
                {
                    *peak_override = None;
                }
            });
        });
        if widgets::slider(
            ui,
            accent,
            &mut peak,
            200.0..=4000.0,
            10.0,
            SliderFill::Start,
        )
        .changed()
        {
            *peak_override = Some(peak);
        }
        muted_note(ui, peak_note(system_peak, output));
        ui.add_space(10.0);

        // Exposure.
        ui.horizontal(|ui| {
            widgets::label(ui, "Exposure", theme::text(theme::BODY), tone::TEXT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(64.0, 18.0), Sense::hover());
                widgets::paint_text(
                    ui,
                    pos2(rect.right(), rect.center().y),
                    Align2::RIGHT_CENTER,
                    &inspect::exposure(viewing.exposure_stops),
                    theme::numbers(),
                    tone::TEXT,
                );
                if viewing.exposure_stops != 0.0
                    && widgets::text_button(ui, accent, "Reset", None).clicked()
                {
                    viewing.exposure_stops = 0.0;
                }
            });
        });
        widgets::slider(
            ui,
            accent,
            &mut viewing.exposure_stops,
            -4.0..=4.0,
            0.1,
            SliderFill::From(0),
        );
        muted_note(ui, "At 0 EV, PQ and scRGB show at their own brightness");
        ui.add_space(10.0);

        // SDR preview.
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                widgets::label(ui, "SDR preview", theme::text(theme::BODY), tone::TEXT);
                muted_note(ui, "Nothing brighter than SDR white");
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::switch(ui, accent, &mut viewing.sdr_preview);
            });
        });
        ui.add_space(10.0);

        // Highlights in SDR (FR-3.8): how SDR preview and SDR displays show
        // light above SDR white.
        ui.horizontal(|ui| {
            widgets::label(
                ui,
                "Highlights in SDR",
                theme::text(theme::BODY),
                tone::TEXT,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Right to left: Clip is added first so Tone curve shows first.
                let chosen = match viewing.sdr_highlights {
                    SdrHighlights::Clip => 0,
                    SdrHighlights::ToneCurve => 1,
                };
                if let Some(clicked) = widgets::segmented(
                    ui,
                    accent,
                    &[
                        (
                            "Clip",
                            "Nothing above SDR white: what an SDR screen loses (Shift+S)",
                        ),
                        (
                            "Tone curve",
                            "Highlights roll off to white, as in Theia's SDR JPEGs (Shift+S)",
                        ),
                    ],
                    Some(chosen),
                    26.0,
                ) {
                    viewing.sdr_highlights = if clicked == 0 {
                        SdrHighlights::Clip
                    } else {
                        SdrHighlights::ToneCurve
                    };
                }
            });
        });
        let image = shown
            .as_ref()
            .map(|(loaded, color)| (&*loaded.image, color, analysis));
        muted_note(ui, inspect::sdr_look_note(image, viewing));
        ui.add_space(10.0);

        // Full gain map (FR-1.7). Next to SDR preview: both choose how much
        // of the HDR range shows.
        ui.horizontal(|ui| {
            let switch_width = 44.0 + 16.0;
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - switch_width);
                ui.spacing_mut().item_spacing.y = 2.0;
                widgets::label(ui, "Full gain map", theme::text(theme::BODY), tone::TEXT);
                muted_note(
                    ui,
                    "Gain-map images as captured, clipped at the display's peak. Off, \
                     they're fitted to the display, as other viewers show them",
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::switch(ui, accent, &mut viewing.full_gain_map);
            });
        });
        if !with_show_as {
            return;
        }
        ui.add_space(10.0);

        // Show as.
        widgets::label(ui, "Show as", theme::text(theme::BODY), tone::TEXT);
        let show_as = &mut frame.session.show_as;
        let width = ui.available_width();
        egui::ComboBox::from_id_salt("show_as")
            .width(width)
            .height(300.0)
            .selected_text(show_as.map(ProfilePreset::label).unwrap_or("As tagged"))
            .show_ui(ui, |ui| {
                ui.selectable_value(show_as, None, "As tagged");
                for preset in ProfilePreset::ALL {
                    ui.selectable_value(show_as, Some(preset), preset.label());
                }
            });
        muted_note(ui, "Overrides the file's color description");
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use egui::{Event, Modifiers, PointerButton, RawInput};
    use theia_codecs::{DecodedImage, SourceFormat, SourceInfo, analyze};
    use theia_core::color::{ColorOrigin, Output, Primaries, Transfer, Viewing};

    use super::*;
    use crate::library::Library;
    use crate::session::Session;

    /// The Inspect and Viewing tabs draw in every state: measuring,
    /// measured, with and without a known or overridden peak, in SDR, on a
    /// log scale, and with pins hidden by another size.
    #[test]
    fn inspect_tab_draws_in_every_state() {
        let color = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        );
        let samples = [0.0, 0.5, 12.5, f32::NAN, -0.1, 2.0, 1.0, 1.0]
            .map(half::f16::from_f32)
            .to_vec();
        let image = DecodedImage {
            path: PathBuf::from("capture.jxr"),
            width: 2,
            height: 1,
            samples: Samples::F16(samples),
            color: color.clone(),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::JpegXr, 16),
        };
        let analysis = analyze(&image, &color);
        let loaded = LoadedImage {
            image: Arc::new(image),
            file_bytes: 1,
            decode_time: Duration::ZERO,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let cases = [
            (Stats::Measuring, Output::ScRgb, Some(1000.0), false),
            (Stats::Ready(&analysis), Output::ScRgb, Some(1000.0), false),
            (Stats::Ready(&analysis), Output::ScRgb, None, true),
            (Stats::Ready(&analysis), Output::Sdr, Some(203.0), true),
            (
                Stats::Failed("measuring failed: test"),
                Output::Sdr,
                Some(203.0),
                false,
            ),
        ];
        for (index, (stats, output, peak_nits, log)) in cases.into_iter().enumerate() {
            let mut session = Session::new(Viewing::default());
            session.inspect_at = Some([1, 0]);
            session.histogram_log = log;
            session.pin([0, 0], [2, 1]);
            session.pin([1, 0], [2, 1]);
            if index == 4 {
                session.pin([0, 0], [9, 9]);
            }
            if index == 2 {
                session.peak_override = Some(1500.0);
            }
            // The narrowest sidebar's content is 272 points wide.
            for (tab, width) in [
                (DetailsTab::Inspect, 420.0),
                (DetailsTab::Inspect, 272.0),
                (DetailsTab::Viewing, 420.0),
            ] {
                session.tab = tab;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 2000.0))),
                    ..RawInput::default()
                };
                let mut library = Library::default();
                let thumbs = HashMap::new();
                ctx.run_ui(input, |ui| {
                    let mut frame = Frame {
                        current: Current::Ready(&loaded),
                        stats,
                        output,
                        peak_nits,
                        ..Frame::test(&mut session, &mut library, &thumbs)
                    };
                    show(ui, &mut frame);
                })
                // The frame's texture updates are not drawn; epaint checks they are
                // handled.
                .textures_delta
                .clear();
            }
        }
    }

    /// The Full gain map switch sits below SDR preview and turns on the
    /// full map, leaving SDR preview alone.
    #[test]
    fn full_gain_map_switch_turns_the_full_map_on() {
        let image = DecodedImage {
            path: PathBuf::from("capture.jpg"),
            width: 1,
            height: 1,
            samples: Samples::U8(vec![255, 255, 255, 255]),
            color: ColorDescription::srgb(ColorOrigin::Embedded),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::Jpeg, 8),
        };
        let loaded = LoadedImage {
            image: Arc::new(image),
            file_bytes: 1,
            decode_time: Duration::ZERO,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut session = Session::new(Viewing::default());
        session.tab = DetailsTab::Viewing;
        let mut library = Library::default();
        let thumbs = HashMap::new();
        let mut run = |session: &mut Session, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 2000.0))),
                events,
                ..RawInput::default()
            };
            ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    current: Current::Ready(&loaded),
                    ..Frame::test(session, &mut library, &thumbs)
                };
                show(ui, &mut frame);
            })
            .textures_delta
            .clear();
        };
        run(&mut session, Vec::new());
        // The switches are the 44 × 24 widgets, top to bottom.
        let mut switches: Vec<Rect> = ctx.viewport(|viewport| {
            viewport
                .prev_pass
                .widgets
                .layers()
                .flat_map(|(_, widgets)| widgets.iter())
                .filter(|widget| widget.rect.size() == vec2(44.0, 24.0))
                .map(|widget| widget.rect)
                .collect()
        });
        switches.sort_by(|a, b| a.top().total_cmp(&b.top()));
        assert_eq!(switches.len(), 2, "SDR preview and Full gain map");
        let at = switches[1].center();
        run(&mut session, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(
                &mut session,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        assert!(session.viewing.full_gain_map);
        assert!(!session.viewing.sdr_preview);
    }

    /// Highlights in SDR chooses Tone curve or Clip, and its note follows.
    /// Its label and choice share a line in the narrowest sidebar.
    #[test]
    fn highlights_in_sdr_chooses_the_look() {
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let image = DecodedImage {
            path: PathBuf::from("capture.avif"),
            width: 1,
            height: 1,
            samples: Samples::U16(vec![40_000, 40_000, 40_000, 65_535]),
            color: color.clone(),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::Avif, 10),
        };
        let analysis = analyze(&image, &color);
        let loaded = LoadedImage {
            image: Arc::new(image),
            file_bytes: 1,
            decode_time: Duration::ZERO,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut session = Session::new(Viewing::default());
        session.tab = DetailsTab::Viewing;
        let mut library = Library::default();
        let thumbs = HashMap::new();
        // The sidebar's content is 272 points wide at its narrowest.
        let mut run = |session: &mut Session, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 2000.0))),
                events,
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    current: Current::Ready(&loaded),
                    stats: Stats::Ready(&analysis),
                    ..Frame::test(session, &mut library, &thumbs)
                };
                show(ui, &mut frame);
            });
            output.textures_delta.clear();
            output.shapes
        };
        let texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<(String, Rect)> {
            shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) => Some((
                        shape.galley.text().to_owned(),
                        Rect::from_min_size(shape.pos, shape.galley.size()),
                    )),
                    _ => None,
                })
                .collect()
        };
        let find = |texts: &[(String, Rect)], wanted: &str| {
            texts
                .iter()
                .find(|(text, _)| text == wanted)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("“{wanted}” is on screen"))
        };
        let shown = texts(&run(&mut session, Vec::new()));
        let label = find(&shown, "Highlights in SDR");
        let tone_curve = find(&shown, "Tone curve");
        let clip = find(&shown, "Clip");
        // Each segment has 12 points of padding.
        assert!(
            label.right() + 12.0 <= tone_curve.left(),
            "{label:?} {tone_curve:?}"
        );
        assert!(clip.right() + 12.0 <= 320.0 - 24.0, "{clip:?}");
        assert!((label.center().y - clip.center().y).abs() < 2.0);
        assert!(
            shown
                .iter()
                .any(|(text, _)| text.starts_with("Highlights roll off to white")),
            "Tone curve's note"
        );

        run(&mut session, vec![Event::PointerMoved(clip.center())]);
        for pressed in [true, false] {
            run(
                &mut session,
                vec![Event::PointerButton {
                    pos: clip.center(),
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        assert_eq!(session.viewing.sdr_highlights, SdrHighlights::Clip);
        assert!(
            !session.viewing.sdr_preview,
            "the choice leaves SDR preview alone"
        );
        let shown = texts(&run(&mut session, Vec::new()));
        assert!(
            shown
                .iter()
                .any(|(text, _)| text.starts_with("Everything above SDR white shows as white")),
            "Clip's note"
        );
    }
}
