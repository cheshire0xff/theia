//! The details sidebar: Inspect, Image and Viewing tabs. Step 3 has the
//! pixel table; the histogram, statistics and pins arrive in step 5.

use egui::{Align2, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use theia_core::color::{DEFAULT_SDR_WHITE_NITS, ProfilePreset};

use super::{Current, Frame};
use crate::icons::Icon;
use crate::inspect::{self, PixelTable, Tagging};
use crate::session::DetailsTab;
use crate::theme::{self, tone};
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
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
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
                        DetailsTab::Viewing => viewing_tab(ui, frame),
                    }
                });
        });
}

/// A section: 16 px above and below, a line under it unless it is last.
fn section(ui: &mut Ui, last: bool, add_contents: impl FnOnce(&mut Ui)) {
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

fn heading(ui: &mut Ui, text: &str) {
    widgets::label(ui, text, theme::strong(theme::HEADING), tone::TEXT);
}

fn muted_note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .font(theme::text(theme::SMALL))
            .color(tone::MUTED),
    );
}

fn inspect_tab(ui: &mut Ui, frame: &mut Frame<'_>) {
    section(ui, true, |ui| {
        let Current::Ready(loaded) = &frame.current else {
            heading(ui, "Pixel");
            muted_note(ui, "Open an image to read its pixels.");
            return;
        };
        let color = frame.active_color(loaded);
        let table = frame.session.inspect_at.and_then(|position| {
            PixelTable::read(
                &loaded.image,
                &color,
                &frame.session.viewing,
                frame.output,
                position,
            )
        });

        ui.horizontal(|ui| {
            heading(ui, "Pixel");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(table) = &table {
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
        pixel_table(ui, inspect::stored_label(&loaded.image), &table);
        muted_note(
            ui,
            inspect::pixel_note(&color, &frame.session.viewing, frame.output),
        );
    });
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

/// R, G, B and nits for the stored, linear and on-screen values, numbers
/// right-aligned in Cascadia Mono.
fn pixel_table(ui: &mut Ui, stored_label: &str, table: &PixelTable) {
    let width = ui.available_width();
    let row_height = 22.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, row_height * 4.0), Sense::hover());
    let label_width = 88.0;
    let column = (width - label_width) / 4.0;
    let right_edge = |index: usize| rect.left() + label_width + column * (index as f32 + 1.0);
    let row_y = |row: usize| rect.top() + row_height * (row as f32 + 0.5);

    let headings = [
        ("R", tone::RED),
        ("G", tone::GREEN),
        ("B", tone::BLUE),
        ("nits", tone::MUTED),
    ];
    for (index, (text, color)) in headings.iter().enumerate() {
        widgets::paint_text(
            ui,
            pos2(right_edge(index), row_y(0)),
            Align2::RIGHT_CENTER,
            text,
            theme::numbers(),
            *color,
        );
    }
    let rows = [
        (stored_label, table.stored, None),
        ("Linear", table.linear, Some(table.linear_nits)),
        ("On screen", table.screen, Some(table.screen_nits)),
    ];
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
                &inspect::number(*value),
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
        facts(ui, &inspect::color_rows(image, shown_as));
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

fn viewing_tab(ui: &mut Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    let system_white = frame.system_sdr_white;
    let viewing = &mut frame.session.viewing;
    section(ui, true, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;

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
                "Starts at Windows' SDR content brightness".to_owned()
            } else {
                format!("Starts at {DEFAULT_SDR_WHITE_NITS:.0} nits, the BT.2408 reference")
            },
        );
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
