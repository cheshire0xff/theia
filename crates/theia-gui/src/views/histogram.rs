//! The histogram chart (FR-5.3): luminance as a white line over a light
//! fill, R, G and B as tinted lines, over a log axis from 0.01 to 10,000
//! nits. SDR white is a dashed line, the display's peak an accent line,
//! and the range above the peak is shaded. The pixel under the cursor
//! shows as a stem up to each curve, with a mark under the plot.

use egui::{Align2, Color32, CornerRadius, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use theia_codecs::Analysis;
use theia_codecs::analysis::LUMINANCE;

use crate::inspect;
use crate::theme::{self, Accent, tone};

const HEIGHT: f32 = 164.0;
/// The plot's top and bottom; brackets and their labels sit above it, the
/// pixel's marks and the axis labels below.
const PLOT_TOP: f32 = 20.0;
const PLOT_BOTTOM: f32 = 140.0;
const MARK_TOP: f32 = 141.0;
const MARK_BOTTOM: f32 = 147.0;
const AXIS_LABELS: f32 = 155.0;
const GRID: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
const LABEL_SIZE: f32 = 11.0;

/// What the chart marks.
#[derive(Clone, Copy, Debug)]
pub struct Marks {
    pub sdr_white_nits: f32,
    /// The display's peak; `None` when unknown.
    pub peak_nits: Option<f32>,
}

/// The chart, as wide as the sidebar. `unit_nits` is the nits of the
/// analysis's 1.0. `pixel` is the pixel under the cursor: R, G, B and
/// luminance in nits.
pub fn chart(
    ui: &mut Ui,
    accent: Accent,
    analysis: &Analysis,
    unit_nits: f32,
    marks: Marks,
    log_scale: bool,
    pixel: Option<[f32; 4]>,
) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect.expand(1.0));
    painter.rect_filled(rect, CornerRadius::same(4), tone::PANEL);
    let x_of = |nits: f32| rect.left() + inspect::axis_position(nits).clamp(0.0, 1.0) * width;
    let y = |offset: f32| rect.top() + offset;
    let white_x = x_of(marks.sdr_white_nits);
    let peak_x = marks.peak_nits.map(x_of);

    // Above the display's peak, then the decades.
    if let Some(peak_x) = peak_x {
        painter.rect_filled(
            Rect::from_min_max(
                pos2(peak_x, y(PLOT_TOP)),
                pos2(rect.right(), y(PLOT_BOTTOM)),
            ),
            0.0,
            Color32::from_white_alpha(13),
        );
    }
    for decade in 1..6 {
        let x = rect.left() + width * decade as f32 / 6.0;
        painter.vline(x, y(PLOT_TOP)..=y(PLOT_BOTTOM), Stroke::new(1.0, GRID));
    }

    // The series, scaled to the tallest bar of any.
    let bins = ((width / 2.0).round() as usize).max(2);
    let series = inspect::histogram_bins(analysis, unit_nits, bins);
    let tallest = series.iter().flatten().copied().fold(0.0f32, f32::max);
    let level = |count: f32| {
        if tallest <= 0.0 {
            0.0
        } else if log_scale {
            (1.0 + 200.0 * count / tallest).log10() / 201f32.log10()
        } else {
            count / tallest
        }
    };
    let lines = series.each_ref().map(|counts| {
        counts
            .iter()
            .enumerate()
            .map(|(index, count)| {
                pos2(
                    rect.left() + (index as f32 + 0.5) / bins as f32 * width,
                    y(PLOT_BOTTOM) - level(*count) * (PLOT_BOTTOM - PLOT_TOP - 6.0),
                )
            })
            .collect::<Vec<Pos2>>()
    });
    if tallest > 0.0 {
        painter.add(fill_under(
            &lines[LUMINANCE],
            y(PLOT_BOTTOM),
            Color32::from_white_alpha(36),
        ));
        for (channel, color) in [tone::RED, tone::GREEN, tone::BLUE].into_iter().enumerate() {
            painter.add(Shape::line(
                lines[channel].clone(),
                Stroke::new(1.25, color.gamma_multiply(0.9)),
            ));
        }
        painter.add(Shape::line(
            lines[LUMINANCE].clone(),
            Stroke::new(1.25, Color32::from_white_alpha(217)),
        ));
    }

    // SDR white and the display's peak.
    painter.add(Shape::dashed_line(
        &[pos2(white_x, y(16.0)), pos2(white_x, y(PLOT_BOTTOM))],
        Stroke::new(1.0, Color32::WHITE),
        3.0,
        3.0,
    ));
    if let Some(peak_x) = peak_x {
        painter.vline(
            peak_x,
            y(16.0)..=y(PLOT_BOTTOM),
            Stroke::new(1.5, accent.color),
        );
    }

    // The pixel under the cursor: a stem up to each curve, so it shows how
    // common the value is, and a mark under the plot, which shows where it
    // is even when the stem is short. Values off the axis sit at its ends.
    if let Some(pixel) = pixel {
        let colors = [tone::RED, tone::GREEN, tone::BLUE, Color32::WHITE];
        for series in [LUMINANCE, 2, 1, 0] {
            let nits = pixel[series];
            if nits.is_nan() {
                continue;
            }
            let x = if nits > 0.0 { x_of(nits) } else { rect.left() };
            let top = curve_at(&lines[series], x).unwrap_or(y(PLOT_BOTTOM));
            painter.vline(x, top..=y(PLOT_BOTTOM), Stroke::new(1.5, colors[series]));
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(x - 4.0, y(MARK_BOTTOM)),
                    pos2(x, y(MARK_TOP)),
                    pos2(x + 4.0, y(MARK_BOTTOM)),
                ],
                colors[series],
                Stroke::NONE,
            ));
        }
    }

    // Brackets naming the ranges.
    let label = |x: f32, text: &str, boxed: bool| {
        if boxed {
            painter.rect_filled(
                Rect::from_center_size(pos2(x, y(9.0)), vec2(36.0, 14.0)),
                0.0,
                tone::PANEL,
            );
        }
        painter.text(
            pos2(x, y(9.0)),
            Align2::CENTER_CENTER,
            text,
            theme::text(LABEL_SIZE),
            tone::MUTED,
        );
    };
    let bracket = |from: f32, to: f32, text: &str| {
        // Only where there is room for the label.
        if to - from >= 44.0 {
            painter.add(Shape::line(
                vec![
                    pos2(from, y(14.0)),
                    pos2(from, y(9.0)),
                    pos2(to, y(9.0)),
                    pos2(to, y(14.0)),
                ],
                Stroke::new(1.0, tone::MARK),
            ));
            label((from + to) / 2.0, text, true);
        }
    };
    bracket(rect.left() + 1.0, white_x - 3.0, "SDR");
    match peak_x {
        Some(peak_x) => {
            bracket(white_x + 3.0, peak_x - 3.0, "HDR");
            if rect.right() - peak_x >= 34.0 {
                label((peak_x + rect.right()) / 2.0, "over", false);
            }
        }
        None => bracket(white_x + 3.0, rect.right() - 3.0, "HDR"),
    }

    // The axis.
    let labels = ["0.01", "0.1", "1", "10", "100", "1000"];
    for (decade, text) in labels.iter().enumerate() {
        let x = rect.left() + width * decade as f32 / 6.0;
        let (x, align) = if decade == 0 {
            (x + 4.0, Align2::LEFT_CENTER)
        } else {
            (x, Align2::CENTER_CENTER)
        };
        painter.text(
            pos2(x, y(AXIS_LABELS)),
            align,
            *text,
            theme::text(LABEL_SIZE),
            tone::MUTED,
        );
    }
    painter.text(
        pos2(rect.right() - 4.0, y(AXIS_LABELS)),
        Align2::RIGHT_CENTER,
        "nits",
        theme::text(LABEL_SIZE),
        tone::MUTED,
    );
}

/// The height of the line through `points`, in order of x, at `x`: the
/// height of the first or last point beyond them.
fn curve_at(points: &[Pos2], x: f32) -> Option<f32> {
    let after = points.partition_point(|point| point.x < x);
    match (
        after.checked_sub(1).map(|index| points[index]),
        points.get(after),
    ) {
        (Some(a), Some(b)) => Some(a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x)),
        (Some(end), None) | (None, Some(&end)) => Some(end.y),
        (None, None) => None,
    }
}

/// The area between a line and a baseline, as triangles, since the
/// outline is not convex.
fn fill_under(line: &[Pos2], baseline: f32, color: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    for pair in line.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let start = mesh.vertices.len() as u32;
        for point in [a, b, pos2(b.x, baseline), pos2(a.x, baseline)] {
            mesh.colored_vertex(point, color);
        }
        mesh.add_triangle(start, start + 1, start + 2);
        mesh.add_triangle(start, start + 2, start + 3);
    }
    mesh
}

/// The legend under the chart.
pub fn legend(ui: &mut Ui, accent: Accent, marks: Marks) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(16.0, 6.0);
        let item = |ui: &mut Ui, swatch: &dyn Fn(&egui::Painter, Rect), text: String| {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                swatch(ui.painter(), rect);
                legend_text(ui, text, tone::MUTED);
            });
        };
        item(
            ui,
            &|painter, rect| {
                painter.add(Shape::dashed_line(
                    &[rect.left_center(), rect.right_center()],
                    Stroke::new(1.0, Color32::WHITE),
                    3.0,
                    3.0,
                ));
            },
            format!("SDR white {:.0}", marks.sdr_white_nits),
        );
        if let Some(peak) = marks.peak_nits {
            item(
                ui,
                &|painter, rect| {
                    painter.hline(
                        rect.x_range(),
                        rect.center().y,
                        Stroke::new(2.0, accent.color),
                    );
                },
                format!("Display peak {peak:.0}"),
            );
        }
        item(
            ui,
            &|painter, rect| {
                painter.rect_filled(
                    Rect::from_center_size(rect.center(), vec2(10.0, 10.0)),
                    2.0,
                    Color32::from_white_alpha(77),
                );
            },
            "Luminance".to_owned(),
        );
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            legend_text(ui, "R".to_owned(), tone::RED);
            legend_text(ui, "G".to_owned(), tone::GREEN);
            legend_text(ui, "B".to_owned(), tone::BLUE);
        });
    });
}

fn legend_text(ui: &mut Ui, text: String, color: Color32) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::text(theme::SMALL))
            .color(color),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_end_on_the_drawn_line() {
        let line = [pos2(10.0, 100.0), pos2(20.0, 50.0), pos2(30.0, 80.0)];
        assert_eq!(curve_at(&line, 15.0), Some(75.0));
        assert_eq!(curve_at(&line, 20.0), Some(50.0));
        assert_eq!(curve_at(&line, 25.0), Some(65.0));
        // Beyond the first and last bins, the line's ends.
        assert_eq!(curve_at(&line, 0.0), Some(100.0));
        assert_eq!(curve_at(&line, 40.0), Some(80.0));
        assert_eq!(curve_at(&[], 5.0), None);
    }
}
