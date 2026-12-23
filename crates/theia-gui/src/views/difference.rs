//! What the compare view shows of Difference (FR-6.4): its button, a readout
//! above each image, what the strip has of it, the original in an image's
//! options, and the details' section. See docs/design/README.md, Difference
//! in Compare; [`crate::difference`] works out the maps themselves.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, CornerRadius, Galley, Layout, Popup, Pos2, Rect, RectAlign, Sense,
    Stroke, Tooltip, Ui, Vec2, pos2, vec2,
};
use theia_codecs::DecodedImage;
use theia_core::color::{DifferenceStep, Luminance};

use super::compare::{BAR, LEAST_ITEM, menu_row};
use super::compare_details::image_of;
use super::controls::{PADDING, paint_row, weight};
use super::details::{self, heading, letter_disc, muted_note, share_grid};
use super::strip::{CAPTION, Tag, paint_caption};
use super::{Current, Frame};
use crate::compare::{Comparison, OriginalBy, letter};
use crate::difference::{self, Couple, Standing};
use crate::icons::Icon;
use crate::theme::{self, Accent, tone};
use crate::thumbs::is_hdr_file;
use crate::widgets;

/// Between a readout and what stands beside it.
pub(super) const GAP: f32 = 12.0;
/// How far a readout reaches beyond its text when pointed at, so that its
/// tooltip's text starts right under it.
const REACH: f32 = 7.0;
/// The widest a readout's tooltip gets.
const TOOLTIP_WIDTH: f32 = 288.0;
/// After a share that has no room for "clearly different": 100% alone can
/// be read as a perfect match.
const SHORT: &str = " diff";

fn standing(frame: &Frame<'_>, comparison: &Comparison, index: usize) -> Standing {
    let sdr_white_nits = frame.session.viewing.sdr_white_nits;
    difference::standing(comparison, index, sdr_white_nits, |index| {
        image_of(frame, comparison, index).0
    })
}

/// What a pane draws the map of in place of its image. The picture stays
/// until the map is ready, so gray always means no difference.
pub(super) fn map_shown(
    frame: &Frame<'_>,
    comparison: &Comparison,
    index: usize,
) -> Option<Couple> {
    if !comparison.difference {
        return None;
    }
    let Standing::Copy(couple) = standing(frame, comparison, index) else {
        return None;
    };
    let measured = frame.maps.of(&couple)?;
    measured.difference.is_ok().then_some(couple)
}

/// How two images fail to line up, in the words of the button's tooltip, a
/// readout's and the details.
struct Mismatch {
    /// What they would need, such as "of the same size".
    needed: &'static str,
    copy: String,
    original: String,
}

impl Mismatch {
    fn of(standing: &Standing) -> Option<Self> {
        let size = |[width, height]: [u32; 2]| format!("{width} × {height}");
        let scale = |scale: f32| format!("at {}", scale_text(scale));
        let (needed, copy, original) = match *standing {
            Standing::OtherSize(copy, original) => ("of the same size", size(copy), size(original)),
            Standing::OtherScale(copy, original) => {
                ("at the same scale", scale(copy), scale(original))
            }
            _ => return None,
        };
        Some(Self {
            needed,
            copy,
            original,
        })
    }
}

/// An image's scale from its options: "110%", or "112.5%".
fn scale_text(scale: f32) -> String {
    format!("{}%", (scale * 1000.0).round() / 10.0)
}

/// Why there is nothing to compare, for the button's tooltip. `None` while
/// an image is still being read, as it may fit.
fn obstacle(frame: &Frame<'_>, comparison: &Comparison) -> Option<String> {
    let (original, _) = comparison.original();
    let others: Vec<(char, Standing)> = (0..comparison.images.len())
        .filter(|index| *index != original)
        .map(|index| (letter(index), standing(frame, comparison, index)))
        .collect();
    if others
        .iter()
        .any(|(_, standing)| matches!(standing, Standing::Copy(_) | Standing::Loading))
    {
        return None;
    }
    let a = letter(original);
    let Some((b, first)) = others.first() else {
        return Some("needs another image to compare with".to_owned());
    };
    if others.contains(&(*b, Standing::Unreadable(original))) {
        return Some(format!("the original, {a}, can't be read"));
    }
    let alike = others
        .iter()
        .all(|(_, standing)| std::mem::discriminant(standing) == std::mem::discriminant(first));
    match Mismatch::of(first) {
        Some(mismatch) if alike => {
            let Mismatch {
                needed,
                copy,
                original,
            } = mismatch;
            let others = if others.len() == 1 {
                format!("{b} is {copy}")
            } else {
                "and no other is".to_owned()
            };
            Some(format!(
                "needs images {needed}. {a} is {original}, {others}"
            ))
        }
        _ => Some(format!(
            "no other image can be compared with the original, {a}"
        )),
    }
}

/// The button's word, cut short in the narrowest windows.
fn word(short: bool) -> &'static str {
    if short { "Diff" } else { "Difference" }
}

/// The width of [`button`], the same on and off.
pub(super) fn button_width(ui: &Ui, short: bool) -> f32 {
    let width = |lit| widgets::text_width(ui, word(short), &weight(lit));
    (width(false).max(width(true)) + 2.0 * PADDING).ceil()
}

/// Difference (D), lit while it is on. It is faint while there is nothing to
/// compare, but once it is on it can always be switched off.
pub(super) fn button(
    ui: &mut Ui,
    frame: &Frame<'_>,
    comparison: &mut Comparison,
    short: bool,
    size: Vec2,
) {
    let on = comparison.difference;
    let obstacle = obstacle(frame, comparison).filter(|_| !on);
    let usable = obstacle.is_none();
    let hint = obstacle.unwrap_or_else(|| {
        if on {
            return "back to the pictures".to_owned();
        }
        let (original, _) = comparison.original();
        let original = letter(original);
        format!("colors show where the others differ from the original, {original}")
    });
    let response =
        widgets::outlined_button(ui, frame.accent, size, on, usable, |ui, rect, color| {
            let color = if usable { color } else { tone::MARK };
            paint_row(ui, rect, std::iter::once((word(short), weight(on), color)));
        });
    if response
        .on_hover_text(format!("Difference (D): {hint}"))
        .clicked()
    {
        comparison.toggle_difference();
    }
}

/// D does what a click on the button does.
pub(super) fn toggle(frame: &Frame<'_>, comparison: &mut Comparison) {
    if comparison.difference || obstacle(frame, comparison).is_none() {
        comparison.toggle_difference();
    }
}

/// What stands above an image while Difference is on.
#[derive(Debug, PartialEq)]
struct Readout {
    /// How much of a measured copy is clearly different, white and bold.
    share: String,
    /// What follows it, or all there is, muted.
    words: String,
    hint: String,
    /// What [`caution`] says of a measured copy.
    caution: Option<String>,
}

impl Readout {
    /// An image's, with its `words` in full or cut short. An image that
    /// can't be read has none, as its pane says so.
    fn of(frame: &Frame<'_>, comparison: &Comparison, index: usize, full: bool) -> Option<Self> {
        let (original, _) = comparison.original();
        let [a, b] = [original, index].map(letter);
        let plain = |words: &str, hint: String| Self {
            share: String::new(),
            words: words.to_owned(),
            hint,
            caution: None,
        };
        let standing = standing(frame, comparison, index);
        let mismatch = Mismatch::of(&standing).map_or(String::new(), |mismatch| {
            let Mismatch {
                needed,
                copy,
                original,
            } = mismatch;
            format!(
                "{b} is {copy} and the original, {a}, {original}. \
                 Only images {needed} can be compared"
            )
        });
        Some(match standing {
            Standing::Original => plain(
                "Original",
                "The others are measured against this image. To choose another, \
                 open its options (the gear) or the details"
                    .to_owned(),
            ),
            Standing::Copy(couple) => match frame.maps.of(&couple) {
                None => measuring(plain),
                Some(measured) => match &measured.difference {
                    Ok(difference) => {
                        let share = share_text(difference.clear_share());
                        let words = if !full {
                            SHORT.to_owned()
                        } else if comparison.on_screen().contains(&original) {
                            " clearly different".to_owned()
                        } else {
                            format!(" clearly different from {a}")
                        };
                        let hint = format!(
                            "{share} of this image is clearly different from {a}, the original"
                        );
                        Self {
                            share,
                            words,
                            hint,
                            caution: caution(frame, comparison, index, original),
                        }
                    }
                    Err(error) => plain("Not measured", format!("Measuring it failed: {error}")),
                },
            },
            Standing::Loading => measuring(plain),
            Standing::Unreadable(unreadable) if unreadable == index => return None,
            Standing::Unreadable(_) => plain(
                &format!("{a} can't be read"),
                format!("There is nothing to compare {b} with, as {a} is the original"),
            ),
            Standing::OtherSize([width, height], _) if full => {
                plain(&format!("Another size: {width} × {height}"), mismatch)
            }
            Standing::OtherSize(..) => plain("Another size", mismatch),
            Standing::OtherScale(copy, _) if copy != 1.0 => {
                plain(&format!("Scaled to {}", scale_text(copy)), mismatch)
            }
            Standing::OtherScale(_, original) => plain(
                &format!("{a} is scaled to {}", scale_text(original)),
                mismatch,
            ),
        })
    }

    fn galley(&self, ui: &Ui) -> Arc<Galley> {
        let mut job = LayoutJob::default();
        for (text, font, color) in [
            (&self.share, theme::strong(theme::SMALL), tone::TEXT),
            (&self.words, theme::text(theme::SMALL), tone::MUTED),
        ] {
            job.append(text, 0.0, TextFormat::simple(font, color));
        }
        ui.painter().layout_job(job)
    }
}

fn measuring(plain: impl Fn(&str, String) -> Readout) -> Readout {
    plain(
        "Measuring…",
        "The picture stays until its map is ready".to_owned(),
    )
}

/// What an image's preview in the strip has of Difference: nothing while it
/// is off.
#[derive(Default)]
pub(super) struct InStrip {
    /// Its map, in place of its picture.
    pub map: Option<Couple>,
    pub tag: Option<Tag>,
    /// A line of its tooltip, which says why it has no map, too.
    pub hint: Option<String>,
}

impl InStrip {
    pub fn of(frame: &Frame<'_>, comparison: &Comparison, index: usize) -> Self {
        if !comparison.difference {
            return Self::default();
        }
        let Some(Readout { share, words, .. }) = Readout::of(frame, comparison, index, true) else {
            return Self::default();
        };
        let (original, _) = comparison.original();
        let (tag, hint) = if index == original {
            (Some(Tag::Word("Original")), "The original".to_owned())
        } else if share.is_empty() {
            (None, words)
        } else {
            let a = letter(original);
            let hint = format!("{share} of it is clearly different from {a}");
            (Some(Tag::Number(share, SHORT)), hint)
        };
        Self {
            map: map_shown(frame, comparison, index),
            tag,
            hint: Some(hint),
        }
    }
}

/// In the strip's row, right of the previews: the colors side by side under
/// their names, with a bracket under those that count as clearly different.
/// It ends at `right`, and is left out where it would start before `left`.
pub(super) fn colors_in_row(row: &Ui, left: f32, right: f32, original: char) {
    /// From the row's upper edge: the middle of the names, the colors, the
    /// bracket and the middle of what it says.
    const NAMES: f32 = 15.0;
    const COLORS: [f32; 2] = [25.0, 35.0];
    const BRACKET: [f32; 2] = [38.0, 43.0];
    const WORDS: f32 = 54.0;
    const AROUND_NAME: f32 = 18.0;
    const APART: f32 = 2.0;
    let font = theme::text(CAPTION);
    let steps = DifferenceStep::ALL.map(|step| {
        let name = widgets::text_width(row, step_name(step), &font).ceil();
        (step, name + AROUND_NAME)
    });
    let width = steps.iter().map(|(_, width)| width + APART).sum::<f32>() - APART;
    if right - width < left {
        return;
    }
    let top = row.max_rect().top();
    let write = |text: &str, x: f32, y: f32| {
        paint_caption(
            row,
            text,
            false,
            tone::MUTED,
            f32::INFINITY,
            pos2(x, top + y),
        );
    };
    // The steps that count are the last ones.
    let mut counted = right;
    let mut end = right;
    for (step, width) in steps.into_iter().rev() {
        let rect = Rect::from_min_max(
            pos2(end - width, top + COLORS[0]),
            pos2(end, top + COLORS[1]),
        );
        let mut corners = CornerRadius::ZERO;
        if step == DifferenceStep::VeryStrong {
            corners = CornerRadius {
                ne: 2,
                se: 2,
                ..corners
            };
        } else if step == DifferenceStep::Same {
            corners = CornerRadius {
                nw: 2,
                sw: 2,
                ..corners
            };
        }
        row.painter().rect_filled(rect, corners, step_color(step));
        write(step_name(step), rect.center().x, NAMES);
        if step.is_clear() {
            counted = rect.left();
        }
        end = rect.left() - APART;
    }
    let [from, to] = [counted + 0.5, right - 0.5];
    let [above, below] = BRACKET.map(|y| top + y - 0.5);
    let bracket = [(from, above), (from, below), (to, below), (to, above)];
    row.painter().line(
        bracket.map(|(x, y)| pos2(x, y)).to_vec(),
        Stroke::new(1.0, tone::MARK),
    );
    let words = format!("clearly different from {original}");
    write(&words, (from + to) / 2.0, WORDS);
}

/// How the readouts are shown this frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Readouts {
    /// Whether Difference is on.
    on: bool,
    /// Whether every image on screen has room for its words beside its
    /// name. Otherwise all show the short form.
    full: bool,
    /// How wide an image's part of its bar is.
    room: f32,
}

impl Readouts {
    /// `room` is how wide an image's letter, name and gear and its readout
    /// can be together, and `item` how wide the first three are.
    pub fn new(
        ui: &Ui,
        frame: &Frame<'_>,
        comparison: &Comparison,
        room: f32,
        item: impl Fn(usize) -> f32,
    ) -> Self {
        let fits = |index: usize| {
            let readout = Readout::of(frame, comparison, index, true)
                .map_or(0.0, |readout| GAP + readout.galley(ui).size().x);
            item(index) + readout <= room
        };
        let on = comparison.difference;
        Self {
            on,
            full: on && comparison.on_screen().into_iter().all(fits),
            room,
        }
    }

    /// Draw an image's readout with its end, or its start, at `at` as
    /// `align` says, in the middle of the bar. Returns where it is.
    pub fn show(
        self,
        ui: &mut Ui,
        frame: &Frame<'_>,
        comparison: &Comparison,
        index: usize,
        at: Pos2,
        align: Align2,
    ) -> Option<Rect> {
        if !self.on {
            return None;
        }
        let mut readout = Readout::of(frame, comparison, index, self.full)?;
        let mut galley = readout.galley(ui);
        let fits = |galley: &Galley| LEAST_ITEM + GAP + galley.size().x <= self.room;
        // The narrowest panes have room for a number alone, or not even
        // for that.
        if !fits(&galley) && !readout.share.is_empty() {
            readout.words.clear();
            galley = readout.galley(ui);
        }
        if !fits(&galley) {
            return None;
        }
        let rect = align.anchor_size(at, galley.size());
        ui.painter().galley(rect.min, galley, tone::MUTED);
        let pointed = Rect::from_center_size(rect.center(), vec2(rect.width() + 2.0 * REACH, BAR));
        let id = ui.id().with(("readout", index));
        let mut tooltip = Tooltip::for_enabled(&ui.interact(pointed, id, Sense::hover()));
        tooltip.popup = tooltip.popup.align(match align.x() {
            Align::Min => RectAlign::BOTTOM_START,
            _ => RectAlign::BOTTOM_END,
        });
        tooltip.show(|ui| {
            ui.set_max_width(TOOLTIP_WIDTH);
            ui.label(readout.hint);
            if !readout.share.is_empty() {
                counted_colors(ui, &readout.share);
            }
            if let Some(caution) = readout.caution {
                muted_note(ui, caution);
            }
        });
        Some(rect)
    }
}

/// The share of an image that is clearly different, 0 to 1, in percent:
/// "16%", "1.2%" or "0.05%".
fn share_text(share: f64) -> String {
    let percent = share * 100.0;
    if percent <= 0.0 {
        return "0%".to_owned();
    }
    if percent < 0.01 {
        return "< 0.01%".to_owned();
    }
    let decimals = match percent {
        ..0.1 => 2,
        ..10.0 => 1,
        _ => return format!("{percent:.0}%"),
    };
    let text = format!("{percent:.decimals$}");
    format!("{}%", text.trim_end_matches('0').trim_end_matches('.'))
}

/// A ΔE ITP: one decimal below 10.
fn delta_text(difference: f32) -> String {
    if difference < 9.95 {
        format!("{difference:.1}")
    } else {
        format!("{difference:.0}")
    }
}

fn step_color(step: DifferenceStep) -> Color32 {
    let [red, green, blue] = step.srgb();
    Color32::from_rgb(red, green, blue)
}

fn step_name(step: DifferenceStep) -> &'static str {
    match step {
        DifferenceStep::Same => "None",
        DifferenceStep::Slight => "Slight",
        DifferenceStep::Clear => "Clear",
        DifferenceStep::Strong => "Strong",
        DifferenceStep::VeryStrong => "Very strong",
    }
}

/// What a step means to an eye, where its name doesn't say it.
fn step_hint(step: DifferenceStep) -> Option<&'static str> {
    match step {
        DifferenceStep::Same => Some("No difference you would see: the picture, in dim gray"),
        DifferenceStep::Slight => Some("You may see it side by side, if you look for it"),
        DifferenceStep::Clear => Some("Clearly different from here on"),
        DifferenceStep::Strong | DifferenceStep::VeryStrong => None,
    }
}

/// A step's limits in ΔE ITP: "2 to 4".
fn step_limits(step: DifferenceStep) -> String {
    let from = step.from();
    let next = DifferenceStep::ALL.into_iter().find(|other| *other > step);
    match next.map(DifferenceStep::from) {
        None => format!("over {from}"),
        Some(next) if step == DifferenceStep::Same => format!("under {next}"),
        Some(next) => format!("{from} to {next}"),
    }
}

/// In a readout's tooltip: the colors and their names, with a bracket beside
/// those that count as clearly different.
fn counted_colors(ui: &mut Ui, share: &str) {
    const ROW: f32 = 20.0;
    const SWATCH: f32 = 12.0;
    const BRACKET: f32 = 6.0;
    let font = theme::text(theme::SMALL);
    let counted = format!("counted in the {share}");
    let names = DifferenceStep::ALL
        .map(|step| widgets::text_width(ui, step_name(step), &font))
        .into_iter()
        .fold(0.0, f32::max);
    let bracket = SWATCH + 8.0 + names + 18.0;
    let words = bracket + BRACKET + 10.0;
    let size = vec2(
        words + widgets::text_width(ui, &counted, &font),
        ROW * DifferenceStep::ALL.len() as f32,
    );
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let middle = |row: usize| rect.top() + ROW * (row as f32 + 0.5);
    for (row, step) in DifferenceStep::ALL.into_iter().enumerate() {
        let swatch = Rect::from_center_size(
            pos2(rect.left() + SWATCH / 2.0, middle(row)),
            Vec2::splat(SWATCH),
        );
        ui.painter()
            .rect_filled(swatch, CornerRadius::same(2), step_color(step));
        widgets::paint_text(
            ui,
            pos2(swatch.right() + 8.0, middle(row)),
            Align2::LEFT_CENTER,
            step_name(step),
            font.clone(),
            tone::TEXT,
        );
    }
    // The steps that count are the last ones.
    let rows = DifferenceStep::ALL.len();
    let first = DifferenceStep::ALL
        .iter()
        .position(|step| step.is_clear())
        .unwrap_or(0);
    let [top, bottom] = [middle(first) - 4.0, middle(rows - 1) + 4.0];
    let left = rect.left() + bracket;
    let right = left + BRACKET;
    ui.painter().line(
        [(left, top), (right, top), (right, bottom), (left, bottom)]
            .map(|(x, y)| pos2(x, y))
            .to_vec(),
        Stroke::new(1.0, tone::MARK),
    );
    widgets::paint_text(
        ui,
        pos2(rect.left() + words, (top + bottom) / 2.0),
        Align2::LEFT_CENTER,
        &counted,
        font,
        tone::MUTED,
    );
}

/// Why an image is the original: "the only JPEG XR".
fn reason(by: OriginalBy) -> &'static str {
    match by {
        OriginalBy::OnlyJpegXr => "the only JPEG XR",
        OriginalBy::First => "the first image",
        OriginalBy::Converted => "the one you converted",
        OriginalBy::Choice => "chosen by you",
    }
}

/// In an image's options: which image is the original, and making it this
/// one, or the usual one again.
pub(super) fn original_field(
    ui: &mut Ui,
    accent: Accent,
    comparison: &mut Comparison,
    index: usize,
) {
    let (original, by) = comparison.original();
    let (usual, usual_by) = comparison.usual_original();
    let action = if index != original {
        let hint = "Measure the others against this image".to_owned();
        Some(("Use this image", hint, index))
    } else if original != usual {
        let hint = format!("Back to {}, {}", letter(usual), reason(usual_by));
        Some(("Reset", hint, usual))
    } else {
        None
    };
    ui.horizontal(|ui| {
        widgets::label(ui, "Original", theme::text(theme::BODY), tone::TEXT);
        if let Some((label, hint, choice)) = action {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::text_button(ui, accent, label, None)
                    .on_hover_text(hint)
                    .clicked()
                {
                    comparison.choose_original(choice);
                }
            });
        }
    });
    let now = if index == original {
        "This image".to_owned()
    } else {
        format!("Now {}", letter(original))
    };
    let reason = reason(by);
    muted_note(
        ui,
        format!("{now}, {reason}. Difference shows where the others differ from it."),
    );
}

/// The details' section on how far the picked image is from the original.
pub(super) fn section(ui: &mut Ui, frame: &Frame<'_>, comparison: &mut Comparison) {
    let picked = comparison.picked;
    let (original, _) = comparison.original();
    let standing = standing(frame, comparison, picked);
    details::section(ui, false, |ui| {
        ui.horizontal(|ui| {
            heading(ui, "Difference");
            letter_disc(ui, letter(picked), frame.accent.color);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(chosen) = original_menu(ui, frame.accent, comparison, original) {
                    comparison.choose_original(chosen);
                }
            });
        });
        let Contents {
            numbers,
            colors,
            note,
        } = contents(frame, comparison, picked, original, &standing);
        if let Some(numbers) = numbers {
            let [clear, average, strongest, pointer] = numbers;
            share_grid(
                ui,
                &[
                    ("Clearly different", clear),
                    ("Average", average),
                    ("Strongest", strongest),
                    ("At the pointer", pointer),
                ],
            );
        }
        if colors {
            color_key(ui);
        }
        muted_note(ui, note);
    });
}

/// What the section shows for an image.
struct Contents {
    /// The share that is clearly different, the average, the strongest, and
    /// the difference at the pointer.
    numbers: Option<[String; 4]>,
    /// Whether the colors are explained.
    colors: bool,
    note: String,
}

fn contents(
    frame: &Frame<'_>,
    comparison: &Comparison,
    picked: usize,
    original: usize,
    standing: &Standing,
) -> Contents {
    let [a, b] = [original, picked].map(letter);
    let none = || "–".to_owned();
    let only = |note: String| Contents {
        numbers: None,
        colors: false,
        note,
    };
    let measured = match standing {
        Standing::Copy(couple) => frame.maps.of(couple).map(|measured| (couple, measured)),
        _ => None,
    };
    if let Some(mismatch) = Mismatch::of(standing) {
        let Mismatch {
            needed,
            copy,
            original,
        } = mismatch;
        return only(format!(
            "{b} is {copy} and {a} {original}. Only images {needed} can be compared."
        ));
    }
    match (standing, measured) {
        (Standing::Original, _) => Contents {
            numbers: None,
            colors: true,
            note: format!("{a} is the original. Pick another image to see how far it is from {a}."),
        },
        (Standing::Unreadable(index), _) => only(format!("{} can't be read.", letter(*index))),
        (_, Some((couple, measured))) => match &measured.difference {
            Ok(difference) => Contents {
                numbers: Some([
                    share_text(difference.clear_share()),
                    delta_text(difference.average),
                    delta_text(difference.strongest),
                    at_pointer(frame, comparison, picked, couple).map_or_else(none, delta_text),
                ]),
                colors: true,
                note: match caution(frame, comparison, picked, original) {
                    Some(caution) => format!("{UNIT} {caution}."),
                    None => UNIT.to_owned(),
                },
            },
            Err(error) => only(format!("Measuring {b} failed: {error}")),
        },
        _ => Contents {
            numbers: Some(std::array::from_fn(|_| none())),
            colors: true,
            note: "Measuring…".to_owned(),
        },
    }
}

/// How different the picked image is at the inspected point.
fn at_pointer(
    frame: &Frame<'_>,
    comparison: &Comparison,
    picked: usize,
    couple: &Couple,
) -> Option<f32> {
    let point = comparison.inspect_at?;
    let canvas = comparison.placed_canvas()?;
    let Current::Ready(loaded) = image_of(frame, comparison, picked).0 else {
        return None;
    };
    let size = [loaded.image.width, loaded.image.height];
    couple
        .pair()
        .at(comparison.pixel_at(picked, size, canvas, point)?)
}

/// What the numbers in the details are in.
const UNIT: &str = "In ΔE ITP: 1 is about the least an eye can see.";

/// What to know about the numbers of a copy: where one of the two images
/// can't be as bright as the other, or its light follows SDR white. An
/// Ultra HDR file made for 203 nits is dimmer than its original at 160, and
/// nearly all of it is clearly different.
fn caution(
    frame: &Frame<'_>,
    comparison: &Comparison,
    copy: usize,
    original: usize,
) -> Option<String> {
    let images: Vec<(char, &DecodedImage)> = [copy, original]
        .into_iter()
        .filter_map(|index| match image_of(frame, comparison, index).0 {
            Current::Ready(loaded) => Some((letter(index), &*loaded.image)),
            _ => None,
        })
        .collect();
    let white = format!("SDR white {:.0} nits", frame.session.viewing.sdr_white_nits);
    let (hdr, sdr): (Vec<_>, Vec<_>) = images.iter().partition(|(_, image)| is_hdr_file(image));
    if let ([(hdr, _)], [(sdr, _)]) = (&hdr[..], &sdr[..]) {
        let white = white.replace("white ", "white, ");
        return Some(format!(
            "{sdr} is SDR and {hdr} is HDR, so what is brighter than {white}, \
             differs anyway"
        ));
    }
    // Both SDR: the same white scales them alike.
    let follow: Vec<String> = hdr
        .iter()
        .filter(|(_, image)| image.color.luminance() == Luminance::Relative)
        .map(|(letter, _)| letter.to_string())
        .collect();
    let are = match follow.len() {
        0 => return None,
        1 => "is",
        _ => "are",
    };
    let follow = follow.join(" and ");
    Some(format!("{follow} {are} read at {white}, as set in Viewing"))
}

/// "from A ▾" in the section's heading: a drop-down of all the images to
/// choose the original from, as it may be off screen. Returns the one
/// chosen.
fn original_menu(
    ui: &mut Ui,
    accent: Accent,
    comparison: &Comparison,
    original: usize,
) -> Option<usize> {
    const DISC: f32 = 20.0;
    const CHEVRON: f32 = 14.0;
    const APART: f32 = 6.0;
    let font = theme::text(theme::SMALL);
    let from = widgets::text_width(ui, "from", &font);
    let width = APART + from + APART + DISC + APART + CHEVRON + 4.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let response = response.on_hover_text("The original: what the others are measured against");
    let popup_id = ui.id().with("original menu");
    let fill = if Popup::is_id_open(ui.ctx(), popup_id) {
        accent.fill
    } else if response.hovered() {
        tone::HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    let middle = rect.center().y;
    let text = rect.left() + APART;
    widgets::paint_text(
        ui,
        pos2(text, middle),
        Align2::LEFT_CENTER,
        "from",
        font,
        tone::MUTED,
    );
    let disc = text + from + APART + DISC / 2.0;
    details::paint_letter(
        ui.painter(),
        pos2(disc, middle),
        letter(original),
        tone::TEXT,
    );
    Icon::DropDown.paint(
        ui,
        Rect::from_center_size(
            pos2(rect.right() - 4.0 - CHEVRON / 2.0, middle),
            Vec2::splat(CHEVRON),
        ),
        tone::MUTED,
    );
    widgets::focus_ring(ui, response.has_focus(), rect, 4, accent);
    let mut chosen = None;
    Popup::menu(&response)
        .id(popup_id)
        .align(RectAlign::BOTTOM_END)
        .width(268.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for index in 0..comparison.images.len() {
                if menu_row(ui, accent, comparison, index, index == original) {
                    chosen = Some(index);
                }
            }
        });
    chosen
}

/// The colors side by side, each with its name and limits under it.
fn color_key(ui: &mut Ui) {
    const SWATCH: f32 = 10.0;
    const APART: f32 = 2.0;
    const LIMITS: f32 = 18.0;
    let steps = DifferenceStep::ALL;
    let width = ui.available_width();
    let column = (width - APART * (steps.len() - 1) as f32) / steps.len() as f32;
    // "Very strong" takes two lines in a narrow sidebar.
    let names = steps.map(|step| {
        let font = theme::text(theme::SMALL);
        ui.painter()
            .layout(step_name(step).to_owned(), font, tone::TEXT, column)
    });
    let names_height = names.iter().map(|name| name.size().y).fold(0.0, f32::max);
    let height = SWATCH + 4.0 + names_height + LIMITS;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    for (index, (step, name)) in steps.into_iter().zip(names).enumerate() {
        let left = rect.left() + index as f32 * (column + APART);
        let place = Rect::from_min_size(pos2(left, rect.top()), vec2(column, height));
        let swatch = Rect::from_min_size(place.min, vec2(column, SWATCH));
        ui.painter()
            .rect_filled(swatch, CornerRadius::same(2), step_color(step));
        ui.painter()
            .galley(pos2(left, swatch.bottom() + 4.0), name, tone::TEXT);
        widgets::paint_text(
            ui,
            pos2(left, rect.bottom() - LIMITS / 2.0),
            Align2::LEFT_CENTER,
            &step_limits(step),
            theme::text(theme::SMALL),
            tone::MUTED,
        );
        if let Some(hint) = step_hint(step) {
            let id = ui.id().with(("color key", index));
            ui.interact(place, id, Sense::hover()).on_hover_text(hint);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use egui::{Event, Key, Modifiers};
    use theia_codecs::Samples;
    use theia_core::color::{ColorDescription, ColorOrigin, Primaries, Transfer};

    use super::super::strip;
    use super::*;
    use crate::compare::Layout;
    use crate::difference::Maps;
    use crate::views::compare::tests::{Harness, key};
    use crate::views::{Current, ThumbDraw};

    /// A capture, a copy whose top quarter is white in place of black, and
    /// a copy of another size, 400 × 100 in place of 400 × 200.
    fn lake() -> Harness {
        let names = ["lake.jxr", "lake q90.avif", "lake small.avif"];
        let mut harness = Harness::of(&names.map(str::to_owned));
        // One row fewer: it reaches the next one, averaged 3 by 3.
        edit(&mut harness, 1, |image| {
            if let Samples::U8(samples) = &mut image.samples {
                samples.fill(0);
                samples[..49 * 400 * 4].fill(255);
            }
        });
        edit(&mut harness, 2, |image| image.height = 100);
        harness
    }

    fn edit(harness: &mut Harness, index: usize, change: impl FnOnce(&mut DecodedImage)) {
        // What was drawn and measured of the image as it was.
        harness.panes.clear();
        harness.previews.clear();
        harness.maps = Maps::default();
        let image = Arc::get_mut(&mut harness.images[index].image);
        change(image.expect("no one else has it"));
    }

    fn press_d(harness: &mut Harness) {
        harness.run(vec![key(Key::D, Modifiers::NONE)]);
    }

    /// Moving a copy by hand, its last map and number stay until the next
    /// ones are ready.
    #[test]
    fn a_moved_copy_keeps_its_map() {
        let mut harness = lake();
        press_d(&mut harness);
        measure(&mut harness);
        harness.comparison().images[1].alignment.offset = [0.0, -50.0];
        harness.run(Vec::new());
        assert!(shows(&harness, "25% clearly different"));
        assert_eq!(mapped(&harness), [false, true, false]);
        // Its white rows lie above the original now.
        measure(&mut harness);
        assert!(
            shows(&harness, "0% clearly different"),
            "{:?}",
            harness.texts()
        );
        assert_eq!(mapped(&harness), [false, true, false]);
    }

    /// The lake and a second copy like the first, with the strip open and
    /// Difference on: A and B in the split, and C, of another size, and D
    /// off the screen.
    fn row() -> Harness {
        let names = [
            "lake.jxr",
            "lake q90.avif",
            "lake small.avif",
            "lake q80.avif",
        ];
        let mut harness = Harness::of(&names.map(str::to_owned));
        for index in [1, 3] {
            edit(&mut harness, index, |image| {
                if let Samples::U8(samples) = &mut image.samples {
                    samples.fill(0);
                    samples[..49 * 400 * 4].fill(255);
                }
            });
        }
        edit(&mut harness, 2, |image| image.height = 100);
        harness.comparison().layout = Some(Layout::Split);
        harness.library.compare_strip_open = true;
        harness.width = 1440.0;
        press_d(&mut harness);
        settle(&mut harness);
        harness
    }

    /// Frames until the strip rests.
    fn settle(harness: &mut Harness) {
        for _ in 0..60 {
            harness.run(Vec::new());
        }
    }

    /// Where an image's preview is.
    fn place(draw: &ThumbDraw) -> Rect {
        let clip = draw.clip;
        Rect::from_min_size(pos2(clip.left, clip.top), vec2(clip.width, clip.height))
    }

    /// What is written in each preview's lower half.
    fn tags(harness: &Harness) -> Vec<Vec<String>> {
        let texts = harness.texts();
        let within = |preview: Rect| {
            let lower = preview.with_min_y(preview.center().y);
            let texts = texts.iter().filter(|(_, at)| lower.contains(at.center()));
            texts.map(|(text, _)| text.clone()).collect()
        };
        harness.previews.iter().map(place).map(within).collect()
    }

    /// Work out the maps that the comparison wants, as the app does.
    fn measure(harness: &mut Harness) {
        let comparison = harness.session.comparison.as_ref().expect("a comparison");
        let white = harness.session.viewing.sdr_white_nits;
        let images = &harness.images;
        let wanted = difference::wanted(comparison, white, |index| {
            let path = &comparison.images[index].path;
            let image = images.iter().find(|loaded| loaded.image.path == *path);
            Current::Ready(image.expect("the comparison's image"))
        });
        for couple in wanted.into_iter().flatten() {
            let worked = difference::work_out(&couple);
            harness.maps.add(couple, worked, |_| None);
        }
        harness.run(Vec::new());
    }

    /// Rest the pointer on a text until its tooltip shows.
    fn point_at(harness: &mut Harness, text: &str) {
        let at = harness.find(text).center();
        harness.run(vec![Event::PointerMoved(at)]);
        // egui waits for the pointer to rest, then for the box's size.
        for _ in 0..90 {
            harness.run(Vec::new());
        }
    }

    fn shows(harness: &Harness, text: &str) -> bool {
        harness.texts().iter().any(|(shown, _)| shown == text)
    }

    /// Which panes draw their map.
    fn mapped(harness: &Harness) -> Vec<bool> {
        harness
            .panes
            .iter()
            .map(|pane| pane.map.is_some())
            .collect()
    }

    #[test]
    fn readouts_say_what_each_map_adds_up_to() {
        let mut harness = lake();
        harness.run(Vec::new());
        assert!(!shows(&harness, "Original"));

        press_d(&mut harness);
        harness.run(Vec::new());
        for text in ["Original", "Measuring…", "Another size: 400 × 100"] {
            assert!(shows(&harness, text), "{text}: {:?}", harness.texts());
        }
        assert_eq!(mapped(&harness), [false; 3], "the pictures stay until then");
        measure(&mut harness);
        assert!(shows(&harness, "25% clearly different"));
        assert_eq!(mapped(&harness), [false, true, false]);

        // The map of a scaled copy would not lie on the original.
        harness.comparison().images[1].alignment.scale = 1.1;
        harness.run(Vec::new());
        assert!(shows(&harness, "Scaled to 110%"));
        assert_eq!(mapped(&harness), [false; 3]);
        harness.comparison().images[1].alignment.scale = 1.0;

        press_d(&mut harness);
        harness.run(Vec::new());
        assert!(!shows(&harness, "Original"));
        assert_eq!(mapped(&harness), [false; 3]);
    }

    /// Full screen has no top bar, so the readouts tell that it is on.
    #[test]
    fn d_works_in_full_screen() {
        let mut harness = lake();
        harness.fullscreen = true;
        harness.run(Vec::new());
        assert!(!shows(&harness, "Difference") && !shows(&harness, "Original"));
        press_d(&mut harness);
        measure(&mut harness);
        assert!(
            !shows(&harness, "Difference"),
            "the button is in the top bar"
        );
        assert!(shows(&harness, "Original") && shows(&harness, "25% clearly different"));
        assert_eq!(mapped(&harness), [false, true, false]);
        // Esc never switches it off.
        harness.run(vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(harness.comparison().difference);
    }

    /// In Split and Flip too, and where the original is off screen, its
    /// letter says which image it is.
    #[test]
    fn readouts_name_an_original_off_screen() {
        let mut harness = lake();
        edit(&mut harness, 2, |image| image.height = 200);
        harness.comparison().layout = Some(Layout::Split);
        press_d(&mut harness);
        measure(&mut harness);
        assert!(shows(&harness, "25% clearly different"));
        let [original, copy] = ["Original", "25% clearly different"].map(|text| harness.find(text));
        // Either side of Swap, in the middle of the 1200 points.
        assert_eq!(
            [original.right(), copy.left()],
            [600.0 - 26.0, 600.0 + 26.0]
        );

        harness.comparison().choose_side(1, 2);
        harness.comparison().choose_side(0, 1);
        assert_eq!(harness.comparison().sides(), [1, 2]);
        harness.run(Vec::new());
        assert!(shows(&harness, "25% clearly different from A"));
        assert_eq!(mapped(&harness), [true, true]);

        // Flipping to the copy: left of the hint about Space.
        harness.comparison().choose_side(0, 0);
        harness.comparison().choose_side(1, 1);
        harness.run(vec![key(Key::Space, Modifiers::NONE)]);
        harness.run(vec![key(Key::Space, Modifiers::NONE)]);
        harness.run(Vec::new());
        let texts = harness.texts();
        let hint = texts
            .iter()
            .find(|(text, _)| text.starts_with("Space shows"));
        let readout = harness.find("25% clearly different");
        let apart = hint.expect("the hint").1.left() - readout.right();
        assert!((24.0..27.0).contains(&apart), "{apart} points apart");
        assert_eq!(mapped(&harness), [true]);
    }

    /// Long names keep their room: then every image has the short form.
    #[test]
    fn readouts_shorten_together() {
        let name = "Screenshot 2026.11.28 at the lake near the old lighthouse, 21.14.03.62";
        let names = [".jxr", " q90.avif", " q80.avif", " q70.avif"];
        let mut harness = Harness::of(&names.map(|end| format!("{name}{end}")));
        for index in 1..4 {
            edit(&mut harness, index, |image| {
                if let Samples::U8(samples) = &mut image.samples {
                    samples.fill(0);
                    samples[..49 * 400 * 4].fill(255);
                }
            });
        }
        harness.comparison().images[1].label = "Short".to_owned();
        press_d(&mut harness);
        measure(&mut harness);
        assert!(!shows(&harness, "25% clearly different"));
        let texts = harness.texts();
        let numbers: Vec<Rect> = texts
            .iter()
            .filter(|(text, _)| text == "25% diff")
            .map(|(_, rect)| *rect)
            .collect();
        assert_eq!(numbers.len(), 3);
        assert!(shows(&harness, "Original"));
        // The names end before them, beside their gears.
        for (text, rect) in texts
            .iter()
            .filter(|(text, _)| text.starts_with("Screenshot"))
        {
            let end = rect.right() + 24.0 + 30.0;
            let beside = |number: &&Rect| {
                (number.center().y - rect.center().y).abs() < 2.0 && number.left() > rect.left()
            };
            if let Some(number) = numbers
                .iter()
                .filter(beside)
                .min_by(|a, b| a.left().total_cmp(&b.left()))
            {
                assert!(end <= number.left(), "{text} at {rect:?} under {number:?}");
            }
        }
    }

    /// As the panes get narrower, a readout loses its word, and then its
    /// number too.
    #[test]
    fn the_narrowest_panes_have_only_a_number() {
        let mut harness = row();
        harness.comparison().layout = Some(Layout::Side);
        for index in 0..4 {
            if !harness.comparison().images[index].candidate {
                harness.comparison().toggle_candidate(index);
            }
        }
        measure(&mut harness);
        for (width, expected) in [(760.0, "25% diff"), (660.0, "25%"), (560.0, "")] {
            harness.width = width;
            settle(&mut harness);
            let texts = harness.texts();
            let above = texts.iter().filter(|(text, at)| {
                text.starts_with("25%")
                    && !harness
                        .previews
                        .iter()
                        .any(|p| place(p).contains(at.center()))
            });
            let above: Vec<&str> = above.map(|(text, _)| text.as_str()).collect();
            let expected: &[&str] = if expected.is_empty() {
                &[]
            } else {
                &[expected; 2]
            };
            assert_eq!(above, expected, "{width} points wide");
        }
    }

    #[test]
    fn the_number_explains_the_colors() {
        let mut harness = lake();
        press_d(&mut harness);
        measure(&mut harness);
        point_at(&mut harness, "25% clearly different");
        for text in [
            "25% of this image is clearly different from A, the original",
            "None",
            "Very strong",
            "counted in the 25%",
        ] {
            assert!(shows(&harness, text), "{text}: {:?}", harness.texts());
        }
        point_at(&mut harness, "Another size: 400 × 100");
        assert!(shows(
            &harness,
            "C is 400 × 100 and the original, A, 400 × 200. \
             Only images of the same size can be compared"
        ));
        assert!(!shows(&harness, "Very strong"));
    }

    /// A copy's preview shows its map with its number, brighter off the
    /// screen than a picture is there, so its colors can be told apart. An
    /// image that has no map stays a picture, and its tooltip says why.
    #[test]
    fn previews_show_their_maps() {
        let mut harness = row();
        let with_maps = |harness: &Harness| -> Vec<bool> {
            let draws = harness.previews.iter();
            draws.map(|draw| draw.map.is_some()).collect()
        };
        let lights = |harness: &Harness| -> Vec<f32> {
            harness.previews.iter().map(|draw| draw.light).collect()
        };
        let [picture, map] = [0.5, 0.8].map(strip::light);
        let none: [&str; 0] = [];
        assert_eq!(with_maps(&harness), [false; 4], "none is measured yet");
        assert_eq!(lights(&harness), [1.0, 1.0, picture, picture]);
        assert_eq!(tags(&harness), [&["Original"][..], &none, &none, &none]);

        measure(&mut harness);
        settle(&mut harness);
        assert_eq!(with_maps(&harness), [false, true, false, true]);
        assert_eq!(lights(&harness), [1.0, 1.0, picture, map]);
        let numbers = [&["Original"][..], &["25% diff"], &none, &["25% diff"]];
        assert_eq!(tags(&harness), numbers);

        // Folded, the pieces of the line are pieces of the maps.
        harness.run(vec![key(Key::V, Modifiers::NONE)]);
        settle(&mut harness);
        assert!(harness.previews.iter().all(|draw| draw.clip.height == 3.0));
        assert_eq!(with_maps(&harness), [false, true, false, true]);
        assert_eq!(tags(&harness), [&none; 4]);
        harness.run(vec![key(Key::V, Modifiers::NONE)]);
        settle(&mut harness);
        assert_eq!(tags(&harness), numbers);

        press_d(&mut harness);
        settle(&mut harness);
        assert_eq!(with_maps(&harness), [false; 4]);
        assert_eq!(lights(&harness), [1.0, 1.0, picture, picture]);
        assert_eq!(tags(&harness), [&none; 4]);
    }

    /// In a window full of previews they are too small for the word.
    #[test]
    fn the_smallest_previews_have_only_a_number() {
        let mut harness = row();
        harness.width = 480.0;
        measure(&mut harness);
        settle(&mut harness);
        let none: [&str; 0] = [];
        assert_eq!(tags(&harness), [&none[..], &["25%"], &none, &["25%"]]);
    }

    #[test]
    fn previews_say_what_they_show() {
        let mut harness = row();
        let hint = |harness: &mut Harness, index: usize| {
            let name = harness.images[index].image.path.display().to_string();
            let at = place(&harness.previews[index]).center();
            harness.run(vec![Event::PointerMoved(at)]);
            settle(harness);
            settle(harness);
            let texts = harness.texts();
            let start = format!("{}: {name}", letter(index));
            let hint = texts.iter().find(|(text, _)| text.starts_with(&start));
            hint.unwrap_or_else(|| panic!("no hint: {texts:?}"))
                .0
                .clone()
        };
        let shows = "Click to show it on the right";
        let waits = format!("D: lake q80.avif\nMeasuring…\n{shows}");
        assert_eq!(hint(&mut harness, 3), waits);
        measure(&mut harness);
        let clearly = "25% of it is clearly different from A";
        for (index, expected) in [
            (0, "A: lake.jxr\nThe original".to_owned()),
            (1, format!("B: lake q90.avif\n{clearly}")),
            (
                2,
                format!("C: lake small.avif\nAnother size: 400 × 100\n{shows}"),
            ),
            (3, format!("D: lake q80.avif\n{clearly}\n{shows}")),
        ] {
            assert_eq!(hint(&mut harness, index), expected);
        }
        press_d(&mut harness);
        let off = format!("D: lake q80.avif\n{shows}");
        assert_eq!(hint(&mut harness, 3), off);
    }

    /// Switching Difference moves nothing in the row, however wide the window
    /// is.
    #[test]
    fn difference_moves_nothing_in_the_row() {
        for width in [720.0, 929.0, 930.0, 1440.0] {
            let mut harness = row();
            harness.width = width;
            measure(&mut harness);
            settle(&mut harness);
            let places = |harness: &Harness| {
                let previews: Vec<Rect> = harness.previews.iter().map(place).collect();
                // The captions, + and the button's word.
                let words = ["lake", "lake q90", "lake small", "lake q80", "Add"];
                (previews, words.map(|word| harness.find(word)))
            };
            let on = places(&harness);
            press_d(&mut harness);
            settle(&mut harness);
            assert!(!harness.comparison().difference);
            assert_eq!(places(&harness), on, "at {width}");
        }
    }

    /// The button stands after the layouts in the strip's row, or under them
    /// where the tabs are icons, and it is in the bar while the strip is
    /// folded. A click works in each place, and it is as wide on as off.
    #[test]
    fn the_button_has_its_place_in_the_row() {
        for inter in [false, true] {
            let mut harness = row();
            if inter {
                theme::use_inter(&harness.ctx);
            }
            for (width, open) in [
                (1440.0, true),
                (930.0, true),
                (929.0, true),
                (720.0, true),
                (1440.0, false),
            ] {
                harness.width = width;
                harness.library.compare_strip_open = open;
                settle(&mut harness);
                let state = format!("at {width}, open: {open}, Inter: {inter}");
                let on = harness.comparison().difference;
                let words = [0, 1].map(|_| {
                    let word = harness.find("Difference");
                    harness.click_text("Difference");
                    harness.run(Vec::new());
                    word
                });
                assert_eq!(harness.comparison().difference, on, "two clicks {state}");
                harness.click_text("Difference");
                assert_ne!(harness.comparison().difference, on, "one more {state}");

                // The word in its wider weight, with 12 points on both sides.
                let button = (words[0].width().max(words[1].width()) + 24.0).ceil();
                let (x, y) = match (open, width < 930.0) {
                    (true, false) => (184.0 + button / 2.0, 92.0),
                    // As wide as the layouts.
                    (true, true) => (14.0 + 162.0 / 2.0, 109.0),
                    (false, _) => {
                        let zoom = harness.find("Fit").left();
                        assert!(words[0].right() + 24.0 < zoom, "left of zoom {state}");
                        (words[0].center().x, 28.0)
                    }
                };
                for word in words {
                    let center = word.center();
                    let there = (center.x - x).abs() <= 1.0 && (center.y - y).abs() <= 2.0;
                    assert!(there, "{word:?} {state}");
                }
            }
        }
    }

    /// The row's free end says what the colors mean, as long as Difference is
    /// on and there is room beside the film.
    #[test]
    fn the_row_names_the_colors() {
        const NAMES: [&str; 5] = ["None", "Slight", "Clear", "Strong", "Very strong"];
        let counted = "clearly different from A";
        for (count, inter) in [(2, false), (2, true), (4, true), (8, false), (8, true)] {
            let files: Vec<String> = (0..count)
                .map(|index| format!("lake {index}.png"))
                .collect();
            let mut harness = Harness::of(&files);
            if inter {
                theme::use_inter(&harness.ctx);
            }
            harness.library.compare_strip_open = true;
            harness.width = 2000.0;
            settle(&mut harness);
            assert!(!shows(&harness, counted) && !shows(&harness, NAMES[0]));
            press_d(&mut harness);
            settle(&mut harness);
            // Each name with 9 points on both sides, and 2 between them.
            let parts = NAMES.map(|name| harness.find(name).width().ceil() + 18.0);
            let width = parts.iter().sum::<f32>() + 8.0;
            let mut fits = Vec::new();
            for window in [
                720.0, 929.0, 930.0, 1000.0, 1100.0, 1200.0, 1300.0, 1400.0, 1500.0, 1700.0,
            ] {
                harness.width = window;
                settle(&mut harness);
                let film = match count {
                    8 => place(&harness.previews[7]).right(),
                    _ => harness.find("Add").center().x + 23.0,
                };
                let left = window - 68.0 - width;
                let fit = window >= 930.0 && left >= film + 28.0;
                let state = format!("{count} images at {window}, Inter: {inter}");
                for text in NAMES.into_iter().chain([counted]) {
                    assert_eq!(shows(&harness, text), fit, "{text}, {state}");
                }
                fits.push(fit);
                if !fit {
                    continue;
                }
                let names = NAMES.map(|name| harness.find(name));
                let mut part = left;
                for (name, width) in names.iter().zip(parts) {
                    let off = name.center().x - part - width / 2.0;
                    assert!(off.abs() <= 1.0, "{name:?} in its part, {state}");
                    part += width + 2.0;
                }
                // Under the last three.
                let bracket = left + parts[0] + parts[1] + 4.0..window - 68.0;
                let words = harness.find(counted);
                let off = words.center().x - (bracket.start + bracket.end) / 2.0;
                assert!(
                    off.abs() <= 1.0 && words.bottom() < 128.0,
                    "{words:?}, {state}"
                );
            }
            assert_eq!(fits.last(), Some(&true), "{count}, Inter: {inter}");
        }
        // The letter is the original's.
        let mut harness = row();
        harness.comparison().choose_original(1);
        harness.run(Vec::new());
        assert!(shows(&harness, "clearly different from B"));
    }

    #[test]
    fn another_original_can_be_chosen() {
        let mut harness = lake();
        press_d(&mut harness);
        harness.comparison().options = Some(1);
        // The box takes a frame to measure itself.
        harness.run(Vec::new());
        harness.run(Vec::new());
        assert!(shows(
            &harness,
            "Now A, the only JPEG XR. Difference shows where the others differ from it."
        ));
        harness.click_text("Use this image");
        harness.run(Vec::new());
        assert_eq!(harness.comparison().original(), (1, OriginalBy::Choice));
        assert!(shows(
            &harness,
            "This image, chosen by you. Difference shows where the others differ from it."
        ));
        assert!(!shows(&harness, "Use this image"));
        harness.click_text("Reset");
        harness.run(Vec::new());
        assert_eq!(harness.comparison().original(), (0, OriginalBy::OnlyJpegXr));
        assert!(!shows(&harness, "Reset"));

        // The same in the details, from any image, on screen or not.
        harness.comparison().options = None;
        harness.session.compare_details_open = true;
        harness.run(Vec::new());
        harness.click_text("from");
        harness.run(Vec::new());
        let row = |harness: &Harness, name: &str| {
            let texts = harness.texts();
            let rows = texts.iter().filter(|(text, _)| text == name);
            rows.map(|(_, rect)| rect.center())
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .expect("a row in the drop-down")
        };
        let at = row(&harness, "lake small.avif");
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for event in [Event::PointerMoved(at), press(true), press(false)] {
            harness.run(vec![event]);
        }
        assert_eq!(harness.comparison().original(), (2, OriginalBy::Choice));
    }

    /// Opened from a conversion's notice, the image that was converted is
    /// the original, and its options say why.
    #[test]
    fn a_converted_image_is_the_original() {
        let mut harness = lake();
        let [capture, copy, small] =
            ["lake.jxr", "lake q90.avif", "lake small.avif"].map(Path::new);
        let why = "This image, the one you converted. \
                   Difference shows where the others differ from it.";
        for (image, output, reset) in [(copy, small, true), (capture, copy, false)] {
            let comparison = harness.comparison();
            assert!(comparison.show_pair(image, output));
            let (original, _) = comparison.original();
            assert_eq!(comparison.images[original].path, image);
            comparison.options = Some(original);
            // The box takes a frame to measure itself.
            harness.run(Vec::new());
            harness.run(Vec::new());
            assert!(shows(&harness, why), "{:?}", harness.texts());
            assert_eq!(shows(&harness, "Reset"), reset);
        }
        // The first again, and back to the usual one.
        assert!(harness.comparison().show_pair(copy, small));
        harness.comparison().options = Some(1);
        harness.run(Vec::new());
        harness.run(Vec::new());
        harness.click_text("Reset");
        harness.run(Vec::new());
        assert_eq!(harness.comparison().original(), (0, OriginalBy::OnlyJpegXr));
    }

    #[test]
    fn the_details_show_the_numbers() {
        let mut harness = lake();
        harness.session.compare_details_open = true;
        harness.comparison().picked = 1;
        harness.run(Vec::new());
        assert!(
            !shows(&harness, "Clearly different"),
            "not before it was on"
        );
        press_d(&mut harness);
        harness.run(Vec::new());
        assert!(shows(&harness, "Clearly different") && shows(&harness, "Measuring…"));
        measure(&mut harness);
        // It stays once Difference is off again.
        press_d(&mut harness);
        harness.run(Vec::new());
        for text in ["25%", "under 2", "2 to 4", "4 to 8", "8 to 16", "over 16"] {
            assert!(shows(&harness, text), "{text}: {:?}", harness.texts());
        }
        assert!(shows(&harness, UNIT));

        // Point at the copy's white part, then at its black one.
        let clip = harness.panes[1].clip;
        let at_pointer = |harness: &mut Harness, down: f32| {
            let placed = harness.panes[1].placement.rectangle();
            let at = pos2(clip.center()[0], placed[1] + down * (placed[3] - placed[1]));
            harness.run(vec![Event::PointerMoved(at)]);
            harness.run(Vec::new());
            let label = harness.find("At the pointer");
            let texts = harness.texts();
            let beside = |rect: &Rect| {
                (rect.center().y - label.center().y).abs() < 4.0 && rect.left() > label.right()
            };
            let value = texts.iter().find(|(_, rect)| beside(rect));
            value.expect("a value").0.clone()
        };
        let white: f32 = at_pointer(&mut harness, 0.1).parse().expect("a number");
        assert!(white > 100.0, "{white}");
        assert_eq!(at_pointer(&mut harness, 0.9), "0.0");

        harness.comparison().picked = 0;
        harness.run(Vec::new());
        assert!(shows(
            &harness,
            "A is the original. Pick another image to see how far it is from A."
        ));
        assert!(!shows(&harness, "Clearly different") && shows(&harness, "over 16"));
        harness.comparison().picked = 2;
        harness.run(Vec::new());
        assert!(shows(
            &harness,
            "C is 400 × 100 and A 400 × 200. Only images of the same size can be compared."
        ));
        assert!(!shows(&harness, "over 16"));
    }

    /// The note tells of an SDR copy of an HDR original, and of images whose
    /// light follows SDR white. So does the tooltip of the copy's number.
    #[test]
    fn the_note_tells_what_differs_anyway() {
        let mut harness = lake();
        harness.session.compare_details_open = true;
        harness.comparison().picked = 1;
        edit(&mut harness, 0, |image| {
            let (primaries, transfer) = (Primaries::REC2020, Transfer::Pq);
            image.color = ColorDescription::new(primaries, transfer, ColorOrigin::FormatDefault);
        });
        press_d(&mut harness);
        measure(&mut harness);
        assert!(shows(
            &harness,
            &format!(
                "{UNIT} B is SDR and A is HDR, so what is brighter than SDR white, \
                 203 nits, differs anyway."
            )
        ));
        edit(&mut harness, 1, |image| {
            image.color.transfer = Transfer::Hlg;
        });
        measure(&mut harness);
        assert!(shows(
            &harness,
            &format!("{UNIT} B is read at SDR white 203 nits, as set in Viewing.")
        ));
        let tooltip = "B is read at SDR white 203 nits, as set in Viewing";
        assert!(!shows(&harness, tooltip));
        point_at(&mut harness, "25% clearly different");
        assert!(shows(&harness, tooltip), "{:?}", harness.texts());
    }

    #[test]
    fn shares_and_differences_are_short() {
        let share = |percent: f64| share_text(percent / 100.0);
        for (percent, text) in [
            (0.0, "0%"),
            (0.004, "< 0.01%"),
            (0.05, "0.05%"),
            (0.0999, "0.1%"),
            (0.84, "0.8%"),
            (3.0, "3%"),
            (9.96, "10%"),
            (16.4, "16%"),
            (100.0, "100%"),
        ] {
            assert_eq!(share(percent), text, "{percent}");
        }
        for (difference, text) in [(0.0, "0.0"), (4.46, "4.5"), (9.96, "10"), (37.2, "37")] {
            assert_eq!(delta_text(difference), text);
        }
        assert_eq!([1.1, 1.125, 0.5].map(scale_text), ["110%", "112.5%", "50%"]);
    }
}
