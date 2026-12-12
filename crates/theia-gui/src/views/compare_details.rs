//! The compare view's details sidebar: Inspect, with a pixel row for each
//! image on screen and the picked image's histogram and statistics;
//! Images, the comparison's list; and Viewing, applied to every image.

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, Margin, Rect, Sense, Shape,
    Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use theia_core::color::PixelReading;

use super::details::{self, VALUE_HEADINGS, heading, muted_note, section};
use super::{Action, Current, Frame, Stats, compare::count_text};
use crate::compare::{Comparison, MAX_CANDIDATES, MAX_IMAGES, letter};
use crate::folder;
use crate::icons::Icon;
use crate::inspect::{self, PixelTable};
use crate::loader::LoadedImage;
use crate::session::CompareTab;
use crate::theme::{self, Accent, tone};
use crate::widgets;

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    let labels = CompareTab::ALL.map(CompareTab::label);
    let selected = CompareTab::ALL
        .iter()
        .position(|tab| *tab == frame.session.compare_tab)
        .unwrap_or(0);
    if let Some(clicked) = widgets::tabs(ui, frame.accent, &labels, selected) {
        frame.session.compare_tab = CompareTab::ALL[clicked];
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
                match frame.session.compare_tab {
                    CompareTab::Inspect => inspect_tab(ui, frame, comparison),
                    CompareTab::Images => images_tab(ui, frame, comparison),
                    CompareTab::Viewing => details::viewing_tab(ui, frame, false),
                }
            });
    });
}

/// An image of the comparison as far as it has arrived.
fn image_of<'a>(
    frame: &Frame<'a>,
    comparison: &Comparison,
    index: usize,
) -> (Current<'a>, Stats<'a>) {
    match frame.compared.get(&comparison.images[index].path) {
        Some(compared) => (compared.current, compared.stats),
        None => (Current::Loading, Stats::Measuring),
    }
}

/// One image's pixel at the inspected canvas point.
struct PixelRow {
    index: usize,
    at: Option<[u32; 2]>,
    reading: Option<PixelReading>,
}

fn inspect_tab(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    let canvas = comparison.placed_canvas();
    let sdr_white = frame.session.viewing.sdr_white_nits;
    let rows: Vec<PixelRow> = comparison
        .on_screen()
        .into_iter()
        .map(|index| {
            let loaded = match image_of(frame, comparison, index).0 {
                Current::Ready(loaded) => Some(loaded),
                _ => None,
            };
            let at = match (loaded, canvas, comparison.inspect_at) {
                (Some(loaded), Some(canvas), Some(point)) => comparison.pixel_at(
                    index,
                    [loaded.image.width, loaded.image.height],
                    canvas,
                    point,
                ),
                _ => None,
            };
            let reading = loaded.zip(at).and_then(|(loaded, [x, y])| {
                let [r, g, b, _] = loaded.image.pixel(x, y)?;
                let gain = loaded.image.hdr_pixel_gain(x, y);
                Some(
                    loaded
                        .image
                        .color
                        .read_with_gain([r, g, b], gain, sdr_white),
                )
            });
            PixelRow { index, at, reading }
        })
        .collect();
    pixel_section(ui, frame, comparison, &rows);

    let picked = comparison.picked;
    let (current, stats) = image_of(frame, comparison, picked);
    let Current::Ready(loaded) = current else {
        section(ui, true, |ui| {
            heading(ui, "Histogram");
            muted_note(
                ui,
                match current {
                    Current::Failed(error) => details::capitalized(error),
                    _ => "Loading…".to_owned(),
                },
            );
        });
        return;
    };
    // The picked image's pixel, as stems on its histogram.
    let table = rows
        .iter()
        .find(|row| row.index == picked)
        .and_then(|row| row.at)
        .and_then(|at| {
            let look = inspect::sdr_look(
                &loaded.image,
                &loaded.image.color,
                stats.ready(),
                &frame.session.viewing,
                frame.output,
                frame.peak_nits,
            );
            PixelTable::read(
                &loaded.image,
                &loaded.image.color,
                &frame.session.viewing,
                frame.output,
                frame.peak_nits,
                look.as_ref(),
                at,
            )
        });
    details::histogram_section(ui, frame, stats, table, Some(letter(picked)));
    details::statistics_section(ui, frame, stats, loaded, Some(letter(picked)));
}

/// A row for each image on screen, with its letter, then R, G and B in
/// linear scRGB and nits, so the rows compare directly.
fn pixel_section(ui: &mut Ui, frame: &Frame<'_>, comparison: &mut Comparison, rows: &[PixelRow]) {
    let accent = frame.accent;
    section(ui, false, |ui| {
        // The position in the picked image, or else the first one's.
        let position = rows
            .iter()
            .find(|row| row.index == comparison.picked && row.at.is_some())
            .or_else(|| rows.iter().find(|row| row.at.is_some()))
            .and_then(|row| row.at);
        ui.horizontal(|ui| {
            heading(ui, "Pixel");
            if let Some([x, y]) = position {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::label(ui, format!("{x}, {y}"), theme::numbers(), tone::MUTED);
                });
            }
        });
        if comparison.inspect_at.is_none() {
            muted_note(ui, "Point at an image to read its pixels.");
            return;
        }
        if let Some(index) = pixel_rows(ui, accent, comparison, rows) {
            comparison.picked = index;
        }
        muted_note(
            ui,
            "The images on screen, in linear scRGB, 1.0 = 80 nits, so the rows compare directly.",
        );
    });
}

/// The rows' table. Returns the image whose row was clicked.
fn pixel_rows(
    ui: &mut Ui,
    accent: Accent,
    comparison: &Comparison,
    rows: &[PixelRow],
) -> Option<usize> {
    const HEADER: f32 = 22.0;
    const ROW: f32 = 28.0;
    const LEAD: f32 = 50.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(
        vec2(width, HEADER + ROW * rows.len() as f32),
        Sense::hover(),
    );
    let column = (width - LEAD) / 4.0;
    let edge = |index: usize| rect.left() + LEAD + column * (index as f32 + 1.0);
    let header_y = rect.top() + HEADER / 2.0;
    widgets::paint_text(
        ui,
        pos2(rect.left(), header_y),
        Align2::LEFT_CENTER,
        "scRGB",
        theme::text(theme::SMALL),
        tone::MUTED,
    );
    for (index, (text, color)) in VALUE_HEADINGS.into_iter().enumerate() {
        widgets::paint_text(
            ui,
            pos2(edge(index), header_y),
            Align2::RIGHT_CENTER,
            text,
            theme::numbers(),
            color,
        );
    }
    let mut clicked = None;
    for (number, row) in rows.iter().enumerate() {
        let y = rect.top() + HEADER + ROW * (number as f32 + 0.5);
        let row_rect = Rect::from_min_max(
            pos2(rect.left(), y - ROW / 2.0),
            pos2(rect.right(), y + ROW / 2.0),
        );
        let position = match row.at {
            Some([x, y]) => format!("{x}, {y}"),
            None => "not on this image".to_owned(),
        };
        let response = ui
            .interact(
                row_rect,
                ui.id().with(("pixel row", row.index)),
                Sense::click(),
            )
            .on_hover_text(format!("{} · {position}", comparison.name(row.index)));
        if response.hovered() {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::same(4), tone::HOVER);
        }
        if response.clicked() {
            clicked = Some(row.index);
        }
        let fill = if row.index == comparison.picked {
            accent.color
        } else {
            tone::TEXT
        };
        details::paint_letter(
            ui.painter(),
            pos2(rect.left() + 10.0, y),
            letter(row.index),
            fill,
        );
        let values = match &row.reading {
            Some(reading) => {
                let [r, g, b] = reading.linear_scrgb.map(inspect::number);
                [r, g, b, inspect::nits(reading.nits)]
            }
            None => std::array::from_fn(|_| "–".to_owned()),
        };
        let color = if row.reading.is_some() {
            tone::TEXT
        } else {
            tone::MUTED
        };
        for (index, value) in values.iter().enumerate() {
            widgets::paint_text(
                ui,
                pos2(edge(index), y),
                Align2::RIGHT_CENTER,
                value,
                theme::numbers(),
                color,
            );
        }
    }
    clicked
}

/// What a row of the Images tab asks for.
enum RowAction {
    Toggle(usize),
    Pick(usize),
    Remove(usize),
}

fn images_tab(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    let accent = frame.accent;
    section(ui, true, |ui| {
        ui.horizontal(|ui| {
            heading(ui, "Images");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::label(
                    ui,
                    count_text(comparison),
                    theme::text(theme::SMALL),
                    tone::MUTED,
                );
            });
        });
        muted_note(
            ui,
            format!(
                "The eye makes an image a candidate. Split, side by side and the grid show \
                 candidates, up to {MAX_CANDIDATES} at once. Drag to change the order."
            ),
        );

        // The rows, then a drag's drop.
        let drag_id = Id::new("compare images drag");
        let mut tops = Vec::with_capacity(comparison.images.len() + 1);
        let mut action = None;
        let mut dropped = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for index in 0..comparison.images.len() {
                tops.push(ui.cursor().top());
                let (row_action, grip) = image_row(ui, frame, comparison, index);
                if row_action.is_some() {
                    action = row_action;
                }
                if grip.drag_started() {
                    ui.ctx().data_mut(|data| data.insert_temp(drag_id, index));
                }
                if grip.drag_stopped() {
                    dropped = ui.ctx().data_mut(|data| data.remove_temp::<usize>(drag_id));
                }
            }
            tops.push(ui.cursor().top());
        });
        let dragging = ui.ctx().data(|data| data.get_temp::<usize>(drag_id));
        let pointer = ui.ctx().pointer_latest_pos();
        if let (Some(_), Some(pointer)) = (dragging, pointer) {
            let y = tops[nearest_gap(&tops, pointer.y)];
            let line = Rect::from_min_max(
                pos2(ui.min_rect().left(), y - 1.0),
                pos2(ui.min_rect().right(), y + 1.0),
            );
            ui.painter()
                .rect_filled(line, CornerRadius::same(1), accent.color);
        }
        if let (Some(from), Some(pointer)) = (dropped, pointer) {
            comparison.move_image(from, drop_place(&tops, pointer.y, from));
        }
        match action {
            Some(RowAction::Toggle(index)) => {
                comparison.toggle_candidate(index);
            }
            Some(RowAction::Pick(index)) => comparison.picked = index,
            Some(RowAction::Remove(index)) => {
                comparison.remove(index);
            }
            None => {}
        }

        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(
            line.x_range(),
            line.center().y,
            Stroke::new(1.0, tone::LINE),
        );
        add_controls(ui, frame, comparison);
    });
}

/// The gap between rows nearest `y`, given the rows' tops and the last
/// row's bottom.
fn nearest_gap(gaps: &[f32], y: f32) -> usize {
    (0..gaps.len())
        .min_by(|a, b| (gaps[*a] - y).abs().total_cmp(&(gaps[*b] - y).abs()))
        .unwrap_or(0)
}

/// The place a row dragged from `from` and dropped at `y` takes.
fn drop_place(gaps: &[f32], y: f32, from: usize) -> usize {
    let gap = nearest_gap(gaps, y);
    if gap > from { gap - 1 } else { gap }
}

/// A row of the Images tab: a drag handle, the eye, the letter and name
/// with the file's facts, and ✕. Returns what was clicked and the handle's
/// response.
fn image_row(
    ui: &mut Ui,
    frame: &Frame<'_>,
    comparison: &Comparison,
    index: usize,
) -> (Option<RowAction>, egui::Response) {
    let entry = &comparison.images[index];
    let picked = comparison.picked == index;
    let mut action = None;
    let top = ui.cursor().top();
    ui.painter().hline(
        ui.max_rect().x_range(),
        top + 0.5,
        Stroke::new(1.0, tone::LINE),
    );
    ui.add_space(6.0);
    let inner = ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // The handle.
        let (rect, grip) = ui.allocate_exact_size(vec2(16.0, 28.0), Sense::drag());
        let grip = grip
            .on_hover_text("Drag to change the order")
            .on_hover_cursor(CursorIcon::Grab);
        Icon::Grip.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
            tone::MARK,
        );

        // The eye.
        let usable = comparison.can_toggle(index);
        let (rect, eye) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::click());
        let hint = match (usable, entry.candidate) {
            (false, true) => "The only candidate".to_owned(),
            (false, false) => format!("Up to {MAX_CANDIDATES} candidates at once"),
            (true, true) => "A candidate: click to leave it out for now".to_owned(),
            (true, false) => "Left out: click to make it a candidate".to_owned(),
        };
        let eye = eye.on_hover_text(hint);
        if usable && eye.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
        }
        let (icon, tint) = if entry.candidate {
            (Icon::Candidate, tone::TEXT)
        } else {
            (Icon::LeftOut, tone::MUTED)
        };
        let tint = if usable {
            tint
        } else {
            tint.gamma_multiply(0.4)
        };
        icon.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
            tint,
        );
        if usable && eye.clicked() {
            action = Some(RowAction::Toggle(index));
        }

        // The letter, name and facts, which pick the image.
        let room = ui.available_width() - 32.0 - 4.0;
        let background = ui.painter().add(Shape::Noop);
        let picker = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(ui.cursor().min, vec2(room, 1000.0)))
                    .layout(Layout::top_down(Align::Min))
                    .sense(Sense::click()),
                |ui| {
                    ui.set_width(room);
                    if !entry.candidate {
                        ui.multiply_opacity(0.5);
                    }
                    egui::Frame::NONE
                        .inner_margin(Margin::same(4))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            image_facts(ui, frame, comparison, index, picked);
                        });
                },
            )
            .response
            .on_hover_text("Show this image's histogram and statistics")
            .on_hover_cursor(CursorIcon::PointingHand);
        let fill = if picked {
            tone::PANEL
        } else if picker.hovered() {
            tone::HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().set(
            background,
            Shape::rect_filled(picker.rect, CornerRadius::same(4), fill),
        );
        if picker.clicked() {
            action = Some(RowAction::Pick(index));
        }

        // ✕, unless it is the last image.
        let removable = comparison.images.len() > 1;
        let (rect, remove) = ui.allocate_exact_size(vec2(32.0, 28.0), Sense::click());
        if removable {
            let remove = remove.on_hover_text("Remove from the comparison");
            if remove.hovered() {
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
            }
            Icon::Close.paint(
                ui,
                Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
                tone::MUTED,
            );
            if remove.clicked() {
                action = Some(RowAction::Remove(index));
            }
        }
        grip
    });
    ui.add_space(6.0);
    (action, inner.inner)
}

/// The letter and name, the file name under a label, then the format,
/// size and file size, and the color and where it came from.
fn image_facts(
    ui: &mut Ui,
    frame: &Frame<'_>,
    comparison: &Comparison,
    index: usize,
    picked: bool,
) {
    let entry = &comparison.images[index];
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let fill = if picked {
            frame.accent.color
        } else {
            tone::TEXT
        };
        details::letter_disc(ui, letter(index), fill);
        ui.add(
            egui::Label::new(egui::RichText::new(comparison.name(index)).color(tone::TEXT)).wrap(),
        );
    });
    let fact = |ui: &mut Ui, text: String| {
        ui.horizontal_top(|ui| {
            ui.add_space(28.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .font(theme::text(theme::SMALL))
                        .color(tone::MUTED),
                )
                .wrap(),
            );
        });
    };
    if !entry.label.is_empty() {
        fact(ui, comparison.file_name(index));
    }
    match image_of(frame, comparison, index).0 {
        Current::Ready(loaded) => {
            let LoadedImage {
                image, file_bytes, ..
            } = loaded;
            fact(
                ui,
                format!(
                    "{} · {}",
                    inspect::format_line(image),
                    inspect::size_line(image, *file_bytes)
                ),
            );
            fact(ui, inspect::color_line(image));
        }
        Current::Failed(error) => fact(ui, details::capitalized(error)),
        Current::Loading | Current::None => fact(ui, "Loading…".to_owned()),
    }
}

/// Add from the folder, Choose a file, and the folder's other images.
fn add_controls(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    let accent = frame.accent;
    let full = comparison.is_full();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        ui.add_enabled_ui(!full, |ui| {
            let full_hint = format!("Up to {MAX_IMAGES} images");
            let add = widgets::text_button(ui, accent, "Add from the folder", Some(Icon::Add));
            let add = if full {
                add.on_disabled_hover_text(&full_hint)
            } else {
                add
            };
            if add.clicked() {
                frame.session.compare_adding = !frame.session.compare_adding;
            }
            let choose = widgets::text_button(ui, accent, "Choose a file…", None);
            let choose = if full {
                choose.on_disabled_hover_text(&full_hint)
            } else {
                choose
            };
            if choose.clicked() {
                frame.actions.push(Action::AddToComparisonDialog);
            }
        });
    });
    if frame.session.compare_adding && !full {
        let addable: Vec<std::path::PathBuf> = frame
            .session
            .files
            .iter()
            .filter(|path| !comparison.contains(path))
            .cloned()
            .collect();
        egui::Frame::NONE
            .fill(tone::FIELD)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if addable.is_empty() {
                    muted_note(ui, "Every image in the folder is in the comparison.");
                }
                for path in addable {
                    if folder_row(ui, &path) {
                        comparison.add(path);
                    }
                }
            });
    }
    muted_note(
        ui,
        format!(
            "Or drop files on the window. Up to {MAX_IMAGES} images; M marks them in the \
             image view."
        ),
    );
}

/// A folder image to add: the end of its name, and its format.
fn folder_row(ui: &mut Ui, path: &std::path::Path) -> bool {
    let name = folder::file_name(path);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let response = response.on_hover_text(&name);
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
    }
    let format = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_uppercase())
        .unwrap_or_default();
    let format_galley = ui
        .painter()
        .layout_no_wrap(format, theme::text(theme::SMALL), tone::MUTED);
    let tail = match name.rfind(" - ") {
        Some(at) if at + 3 < name.len() => format!("…{}", &name[at + 3..]),
        _ => name.clone(),
    };
    let mut job =
        egui::text::LayoutJob::simple_singleline(tail, theme::text(theme::BODY), tone::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(
        (width - 20.0 - format_galley.size().x - 10.0).max(20.0),
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tone::TEXT,
    );
    ui.painter().galley(
        pos2(
            rect.right() - 10.0 - format_galley.size().x,
            rect.center().y - format_galley.size().y / 2.0,
        ),
        format_galley,
        tone::MUTED,
    );
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_row_takes_the_gap_it_is_dropped_on() {
        // Three rows, 40 points each.
        let gaps = [0.0, 40.0, 80.0, 120.0];
        // The first row dropped under the second.
        assert_eq!(drop_place(&gaps, 78.0, 0), 1);
        // The first row dropped at the end.
        assert_eq!(drop_place(&gaps, 130.0, 0), 2);
        // The last row dropped at the top.
        assert_eq!(drop_place(&gaps, -5.0, 2), 0);
        // Dropped where it was.
        assert_eq!(drop_place(&gaps, 3.0, 0), 0);
        assert_eq!(drop_place(&gaps, 44.0, 0), 0);
    }
}
