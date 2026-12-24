//! The compare view (FR-6): the comparison's candidates in a split, side by
//! side or a 2×2 grid, or one at a time while flipping, with a bar above
//! each image, one shared zoom and pan, the strip under the top bar, and the
//! details sidebar. See docs/design/README.md, Compare View.

use std::path::Path;

use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, Event, Frame as Panel, Key,
    Layout as EguiLayout, Margin, Modifiers, MouseWheelUnit, PointerButton, Popup, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

use super::controls::{self, SwitchSize};
use super::difference::{self, Readouts};
use super::sets::Ask;
use super::strip::Strip;
use super::tools::explorer_label;
use super::top_bar::{self, BUTTON, Bar, GAP as BAR_GAP, Tab, Under};
use super::{Action, Current, Frame, PaneDraw, compare_details, compare_strip, details};
use crate::compare::{Alignment, Comparison, Layout, letter};
use crate::icons::Icon;
use crate::session::{CompareTab, Session};
use crate::theme::{self, Accent, tone};
use crate::viewport::{Area, KEY_STEP, Viewport, WHEEL_STEP};
use crate::widgets::{self, Choice, OUTLINED_HEIGHT};

/// The bar above each image, in points.
pub(super) const BAR: f32 = 36.0;
/// An image's letter and gear in it, with the gaps beside its name.
const AROUND: f32 = 2.0 * 28.0 + 2.0 * 2.0;
/// The least an image's name takes there, and all three of them.
const LEAST_NAME: f32 = 40.0;
pub(super) const LEAST_ITEM: f32 = AROUND + LEAST_NAME;
/// Between the grid's and the columns' tiles.
const GAP: f32 = 2.0;
/// Panes narrower than this name images by the end of the file name.
const FULL_NAME_MIN_WIDTH: f32 = 360.0;
/// The options box's width.
const OPTIONS_WIDTH: f32 = 340.0;
/// The grid's empty cell, which adds an image.
const EMPTY_CELL: Color32 = Color32::from_rgb(0x0f, 0x0f, 0x0f);

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>) {
    // Out of the session while the frame works on it, so the comparison
    // and the rest of the frame can be borrowed apart.
    let Some(mut comparison) = frame.session.comparison.take() else {
        frame.session.leave_compare();
        return;
    };
    keys(ui.ctx(), frame, &mut comparison);
    // Full screen has neither the bar nor the strip.
    let strip = (!frame.fullscreen).then(|| {
        let strip = Strip::new(
            ui,
            "compare",
            compare_strip::FILM,
            frame.library.compare_strip_open,
        );
        top_bar(ui, frame, &mut comparison);
        strip.make_room(ui);
        strip
    });
    if frame.session.compare_details_open {
        egui::Panel::right("details")
            .resizable(true)
            .default_size(420.0)
            .size_range(320.0..=720.0)
            .frame(Panel::NONE.fill(tone::PAGE))
            .show(ui, |ui| compare_details::show(ui, frame, &mut comparison));
    }
    let mut anchor = None;
    egui::CentralPanel::default()
        .frame(Panel::NONE)
        .show(ui, |ui| anchor = stage(ui, frame, &mut comparison));
    // The options box closes with its pane, such as when the layout or
    // flipping takes the pane off screen, so Esc isn't spent on it.
    if anchor.is_none() {
        comparison.options = None;
    }
    // The panes are placed; what changes after this shows next frame.
    let placed = comparison.clone();
    if let Some(strip) = strip {
        compare_strip::show(&strip, ui, frame, &mut comparison);
    }
    if let (Some(index), Some(anchor)) = (comparison.options, anchor) {
        let saved = frame.session.saved_at(&comparison).is_some();
        options_box(
            ui.ctx(),
            frame.accent,
            &mut frame.actions,
            &mut comparison,
            index,
            saved,
            anchor,
        );
    }
    if comparison != placed {
        ui.ctx().request_repaint();
    }
    frame.session.comparison = Some(comparison);
}

/// The compare view's keys (docs/design/README.md, Keyboard and Mouse).
fn keys(ctx: &Context, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    // Go to folder takes the keys while it is open.
    if frame.library.go_to.open {
        return;
    }
    let back_button = ctx.input(|input| input.pointer.button_pressed(PointerButton::Extra1));
    // Also from the label field, whose label it keeps.
    if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::S)) {
        Ask::Save.act(frame, comparison);
    }
    // While a control has keyboard focus, such as the label field, the
    // keys are its own.
    if frame.control_focused || ctx.egui_wants_keyboard_input() {
        if back_button {
            go_back(frame, comparison);
        }
        return;
    }
    let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if comparison.layout_shown() == Layout::Split && !comparison.flipping {
        if pressed(Key::ArrowRight) {
            comparison.step_right(1);
        }
        if pressed(Key::ArrowLeft) {
            comparison.step_right(-1);
        }
    }
    // In an open drop-down they aren't for the sets.
    if !Popup::is_any_open(ctx) {
        if pressed(Key::ArrowDown) {
            Ask::Go(1).act(frame, comparison);
        }
        if pressed(Key::ArrowUp) {
            Ask::Go(-1).act(frame, comparison);
        }
    }
    // Shift+Space first: plain Space would match it too.
    if ctx.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::Space)) {
        comparison.flip(-1);
    }
    if pressed(Key::Space) {
        comparison.flip(1);
    }
    if pressed(Key::D) {
        difference::toggle(frame, comparison);
    }
    let session = &mut *frame.session;
    if pressed(Key::I) {
        session.compare_details_open = !session.compare_details_open;
    }
    // Shift+S first: plain S would match it too.
    if ctx.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::S)) {
        session.viewing.sdr_highlights = session.viewing.sdr_highlights.other();
    }
    if pressed(Key::S) {
        controls::toggle_preview(frame);
    }
    // In full screen the strip is hidden, so it isn't folded unseen.
    if !frame.fullscreen && pressed(Key::V) {
        frame.library.compare_strip_open = !frame.library.compare_strip_open;
    }
    if pressed(Key::E) {
        frame.session.viewing.exposure_stops = 0.0;
    }
    // An open drop-down takes Esc itself, to close.
    let escape = !egui::Popup::is_any_open(ctx) && pressed(Key::Escape);
    if escape || back_button {
        go_back(frame, comparison);
    }
}

/// Esc: close the options box, then leave flipping, then full screen,
/// then go back to the library or the image view, whichever opened compare.
fn go_back(frame: &mut Frame<'_>, comparison: &mut Comparison) {
    if comparison.options.is_some() {
        comparison.options = None;
    } else if comparison.flipping {
        comparison.flipping = false;
    } else if frame.fullscreen {
        frame.actions.push(Action::SetFullscreen(false));
    } else {
        frame.session.leave_compare();
    }
}

/// "3 of 4 images": the candidates and all images.
pub(super) fn count_text(comparison: &Comparison) -> String {
    let all = comparison.images.len();
    let candidates = comparison.candidates().len();
    let images = if all == 1 { "image" } else { "images" };
    if candidates == all {
        format!("{all} {images}")
    } else {
        format!("{candidates} of {all} {images}")
    }
}

/// The longest [`count_text`]: 4 candidates of 8 images.
const LONGEST_COUNT: &str = "4 of 8 images";

fn top_bar(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    let accent = frame.accent;
    // The open strip has the images themselves.
    let count = (!frame.library.compare_strip_open).then(|| count_text(comparison));
    let compare = top_bar::Compare {
        marks: comparison.images.len(),
        missing: None,
    };
    let list = top_bar::show(
        ui,
        frame,
        Some(Tab::Compare),
        compare,
        Under::Strip,
        |ui, _| {
            // Only where it fits: the Compare tab's badge has the count too.
            count.is_some_and(|count| {
                let width = widgets::text_width(ui, &count, &theme::text(theme::BODY));
                ui.available_width() >= width + BAR_GAP
                    && widgets::text_button(ui, accent, &count, None)
                        .on_hover_text("The images in this comparison")
                        .clicked()
            })
        },
        |ui, frame, bar| bar_controls(ui, frame, comparison, bar),
    );
    if list {
        frame.session.compare_details_open = true;
        frame.session.compare_tab = CompareTab::Images;
    }
}

/// How much of the bar's controls fits.
#[derive(Clone, Copy, Debug)]
struct BarFit {
    /// The groups stand apart, and the zoom button has its percent.
    wide: bool,
    switch: SwitchSize,
    /// "Diff" for "Difference".
    short: bool,
}

/// What fits the window. As in the image view, only the window's width
/// decides, and whether the strip is `folded` and leaves the bar Difference,
/// the layouts and the count, so nothing else moves the controls. Where
/// there is no room for it all beside the longest count, the groups move
/// closer, and the zoom button's percent and "SDR, clipped" shorten; then
/// HDR | SDR is one button; then Difference shortens.
fn bar_fit(ui: &Ui, bar: Bar, folded: bool) -> BarFit {
    let controls = |fit: BarFit, gap: f32| -> f32 {
        let always = [
            BUTTON,
            controls::switch_width(ui, fit.switch, true),
            controls::zoom_width(ui, fit.wide),
        ];
        let while_folded = [difference::button_width(ui, fit.short), layouts_width()];
        let while_folded = while_folded.iter().filter(|_| folded);
        always
            .iter()
            .chain(while_folded)
            .map(|group| group + gap)
            .sum()
    };
    let all = BarFit {
        wide: true,
        switch: SwitchSize::Full,
        short: false,
    };
    let all_width = controls(all, 2.0 * BAR_GAP);
    let count = widgets::text_width(ui, LONGEST_COUNT, &theme::text(theme::BODY));
    let all_fits = if folded {
        !bar.narrow && bar.room >= count + BAR_GAP + all_width
    } else {
        bar.room >= all_width
    };
    if all_fits {
        return all;
    }
    let close = BarFit {
        wide: false,
        switch: SwitchSize::Short,
        short: false,
    };
    let one_button = BarFit {
        switch: SwitchSize::OneButton,
        ..close
    };
    [close, one_button]
        .into_iter()
        .find(|fit| bar.room >= controls(*fit, BAR_GAP) - BAR_GAP)
        .unwrap_or(BarFit {
            short: true,
            ..one_button
        })
}

/// The bar's right side, laid out right to left from the gear: Details, HDR
/// | SDR and the zoom button, then Difference and the layouts while the strip
/// is folded.
fn bar_controls(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison, bar: Bar) {
    let accent = frame.accent;
    let folded = !frame.library.compare_strip_open;
    let BarFit {
        wide,
        switch,
        short,
    } = bar_fit(ui, bar, folded);
    let next_group = |ui: &mut Ui| ui.add_space(if wide { BAR_GAP } else { 0.0 });

    next_group(ui);
    let open = &mut frame.session.compare_details_open;
    if widgets::icon_button(ui, accent, Icon::Details, "Details (I)", *open).clicked() {
        *open = !*open;
    }

    next_group(ui);
    controls::output_switch(ui, frame, switch, "them");

    next_group(ui);
    let placed = comparison.last_pane.zip(comparison.placed_canvas());
    let viewport = &mut comparison.viewport;
    controls::zoom_button(ui, accent, viewport, placed, wide, "an image");

    if folded {
        next_group(ui);
        let size = vec2(difference::button_width(ui, short), OUTLINED_HEIGHT);
        difference::button(ui, frame, comparison, short, size);

        next_group(ui);
        layout_choice(ui, accent, OUTLINED_HEIGHT, comparison);
    }
}

/// A layout's button.
const LAYOUT_WIDTH: f32 = 38.0;

/// The width of [`layout_choice`].
fn layouts_width() -> f32 {
    widgets::joined_width(&[LAYOUT_WIDTH; 4])
}

/// Split, Side by side and Grid, then Flip, as icons in one group. The lit
/// one is what shows: Flip while flipping. A layout needing more candidates
/// than there are can't be picked.
pub(super) fn layout_choice(ui: &mut Ui, accent: Accent, height: f32, comparison: &mut Comparison) {
    let count = comparison.candidates().len();
    let shown = comparison.layout_shown();
    let choice = |tooltip, usable| Choice {
        width: LAYOUT_WIDTH,
        tooltip,
        usable,
    };
    let layout = |layout: Layout| {
        let fits = layout.fits(count);
        let hint = match (layout, fits) {
            (Layout::Split, true) => "Split: two candidates with a divider",
            (Layout::Split, false) => "Split: takes two candidates",
            (Layout::Side, _) => "Side by side: every candidate in its own column",
            (Layout::Grid, true) => "Grid: two by two, for three or four candidates",
            (Layout::Grid, false) => "Grid: takes three or four candidates",
        };
        choice(hint, fits)
    };
    let flip = if comparison.flipping {
        "Flip: back to the layout (Esc)"
    } else if shown == Layout::Split {
        "Flip: one side at a time (Space)"
    } else {
        "Flip: one candidate at a time (Space)"
    };
    let choices: Vec<Choice<'_>> = Layout::ALL
        .into_iter()
        .map(layout)
        .chain([choice(flip, true)])
        .collect();
    let icons = [Icon::Split, Icon::SideBySide, Icon::Grid, Icon::Flip];
    let lit = if comparison.flipping {
        Some(Layout::ALL.len())
    } else {
        Layout::ALL.iter().position(|layout| *layout == shown)
    };
    let paint = |ui: &Ui, index: usize, rect: Rect, color: Color32| {
        let icon = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
        icons[index].paint(ui, icon, color);
    };
    let picked = widgets::joined(ui, accent, height, &choices, lit, paint);
    let Some(picked) = picked else {
        return;
    };
    match Layout::ALL.get(picked) {
        Some(layout) => {
            comparison.layout = Some(*layout);
            comparison.flipping = false;
        }
        None if comparison.flipping => comparison.flipping = false,
        None => comparison.flip(1),
    }
}

/// How the stage is divided this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Arrangement {
    /// Columns and rows of tiles, each with its bar.
    Tiles { columns: usize, rows: usize },
    /// One bar over two images split by the divider.
    Split,
    /// One bar over one image, while flipping.
    Flip,
}

/// Where the options box opens: under the bar of the pane it belongs to,
/// on the pane's side of the stage.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    pane: Rect,
    right: bool,
}

/// What choosing in a pane's drop-down does.
#[derive(Clone, Copy, Debug)]
enum Chooser {
    /// Another pane's image: the two swap.
    Pane,
    /// The split's left (0) or right (1) side.
    Side(usize),
    /// The image shown while flipping.
    Flip,
}

/// The stage: the panes, their bars and their input, and the images
/// placed for drawing. Returns where the options box opens.
fn stage(ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) -> Option<Anchor> {
    let rect = ui.max_rect();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let physical = |rect: Rect| Area {
        left: rect.left() * pixels_per_point,
        top: rect.top() * pixels_per_point,
        width: rect.width() * pixels_per_point,
        height: rect.height() * pixels_per_point,
    };
    let arrangement = if comparison.flipping {
        Arrangement::Flip
    } else {
        match comparison.layout_shown() {
            Layout::Split => Arrangement::Split,
            Layout::Side => Arrangement::Tiles {
                columns: comparison.on_screen().len(),
                rows: 1,
            },
            Layout::Grid => Arrangement::Tiles {
                columns: 2,
                rows: 2,
            },
        }
    };

    // The cells: a bar above an image area.
    let cells: Vec<Rect> = match arrangement {
        Arrangement::Tiles { columns, rows } => {
            let width = (rect.width() - GAP * (columns - 1) as f32) / columns as f32;
            let height = (rect.height() - GAP * (rows - 1) as f32) / rows as f32;
            (0..columns * rows)
                .map(|cell| {
                    let (column, row) = ((cell % columns) as f32, (cell / columns) as f32);
                    Rect::from_min_size(
                        pos2(
                            rect.left() + column * (width + GAP),
                            rect.top() + row * (height + GAP),
                        ),
                        vec2(width, height),
                    )
                })
                .collect()
        }
        Arrangement::Split | Arrangement::Flip => vec![rect],
    };
    let bar_of = |cell: Rect| Rect::from_min_size(cell.min, vec2(cell.width(), BAR));
    let area_of = |cell: Rect| Rect::from_min_max(pos2(cell.left(), cell.top() + BAR), cell.max);

    // The page tone between tiles and behind the bars; the image areas
    // show the panel tone the frame is cleared to.
    let painter = ui.painter_at(rect);
    if let Arrangement::Tiles { .. } = arrangement {
        for cell in &cells {
            let around = cell.expand(GAP);
            for strip in [
                Rect::from_min_max(around.min, pos2(around.right(), cell.top())),
                Rect::from_min_max(pos2(around.left(), cell.bottom()), around.max),
                Rect::from_min_max(
                    pos2(around.left(), cell.top()),
                    pos2(cell.left(), cell.bottom()),
                ),
                Rect::from_min_max(
                    pos2(cell.right(), cell.top()),
                    pos2(around.right(), cell.bottom()),
                ),
            ] {
                painter.rect_filled(strip, CornerRadius::ZERO, tone::PAGE);
            }
        }
    }
    for cell in &cells {
        painter.rect_filled(bar_of(*cell), CornerRadius::ZERO, tone::PAGE);
    }

    // The bars, before the images are placed: choosing there changes what
    // the panes show this frame.
    let on_screen = comparison.on_screen();
    let mut anchor = None;
    match arrangement {
        Arrangement::Tiles { .. } => {
            let wide = cells[0].width();
            let bars = Bars::new(ui, frame, comparison, wide, wide - BUTTONS_IN - TEXT_IN);
            for (cell, index) in cells.iter().zip(&on_screen) {
                let bar = bar_of(*cell);
                let gear = pane_bar(ui, frame, comparison, bar, *index, Chooser::Pane, bars);
                if gear {
                    anchor = Some(Anchor {
                        pane: *cell,
                        right: cell.center().x > rect.center().x + 1.0,
                    });
                }
            }
            // The grid's empty cell adds an image.
            if let Some(cell) = cells.get(on_screen.len()) {
                empty_cell(ui, frame, *cell);
            }
        }
        Arrangement::Split => {
            if let Some(side) = split_bar(ui, frame, comparison, bar_of(rect)) {
                let half = rect.width() / 2.0;
                let pane = Rect::from_min_size(
                    pos2(rect.left() + half * side as f32, rect.top()),
                    vec2(half, rect.height()),
                );
                anchor = Some(Anchor {
                    pane,
                    right: side == 1,
                });
            }
        }
        Arrangement::Flip => {
            if let Some(shown) = comparison.flipped() {
                let bar = flip_hint(ui, comparison, bar_of(rect));
                let room = bar.width() - BUTTONS_IN - TEXT_IN;
                let bars = Bars::new(ui, frame, comparison, rect.width(), room);
                if pane_bar(ui, frame, comparison, bar, shown, Chooser::Flip, bars) {
                    anchor = Some(Anchor {
                        pane: rect,
                        right: false,
                    });
                }
            }
        }
    }

    // The images as chosen now, in their panes.
    let panes: Vec<(Rect, usize)> = match arrangement {
        Arrangement::Tiles { .. } => cells
            .iter()
            .map(|cell| area_of(*cell))
            .zip(comparison.on_screen())
            .collect(),
        Arrangement::Split => {
            let area = area_of(rect);
            comparison
                .sides()
                .into_iter()
                .map(|index| (area, index))
                .collect()
        }
        Arrangement::Flip => comparison
            .flipped()
            .map(|index| (area_of(rect), index))
            .into_iter()
            .collect(),
    };
    let size_of = |index: usize| match frame.compared.get(&comparison.images[index].path) {
        Some(compared) => match compared.current {
            Current::Ready(loaded) => Some([loaded.image.width, loaded.image.height]),
            _ => None,
        },
        None => None,
    };
    let sizes: Vec<Option<[u32; 2]>> = (0..comparison.images.len()).map(size_of).collect();
    let canvas = comparison.canvas(|index| sizes[index]);
    if let Some(canvas) = canvas {
        comparison.place_on(canvas);
    }
    let Some(&(first, _)) = panes.first() else {
        return anchor;
    };
    comparison.last_pane = Some(physical(first));

    // Input over the images: zoom, pan, picking and the inspected point.
    if let Some(canvas) = canvas {
        zoom_keys(ui.ctx(), frame, comparison, physical(first), canvas);
    }
    let divider_x =
        |comparison: &Comparison, area: Rect| area.left() + area.width() * comparison.divider;
    let mut dragging = false;
    for (pane, (area, index)) in panes.iter().enumerate() {
        if arrangement == Arrangement::Split && pane == 1 {
            break; // One area takes the split's input.
        }
        // Clicks and drags, but no keyboard focus: Tab skips the images.
        let response = ui.interact(
            *area,
            ui.id().with(("pane", pane)),
            Sense::CLICK | Sense::DRAG,
        );
        let clicked = pane_input(
            ui,
            comparison,
            &response,
            physical(*area),
            canvas,
            pixels_per_point,
        );
        if let Some(at) = clicked {
            comparison.picked = match arrangement {
                Arrangement::Split => {
                    let [left, right] = comparison.sides();
                    if at.x < divider_x(comparison, *area) {
                        left
                    } else {
                        right
                    }
                }
                _ => *index,
            };
        }
        dragging |= response.dragged();
        let cursor = if response.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Crosshair
        };
        response.on_hover_cursor(cursor);
    }
    if arrangement == Arrangement::Split && !dragging {
        divider(ui, comparison, first);
    }

    // The picked tile's outline while the details show it.
    if frame.session.compare_details_open
        && let Arrangement::Tiles { .. } = arrangement
    {
        for (cell, (_, index)) in cells.iter().zip(&panes) {
            if *index == comparison.picked {
                ui.painter().rect_stroke(
                    *cell,
                    CornerRadius::ZERO,
                    Stroke::new(2.0, frame.accent.color),
                    StrokeKind::Inside,
                );
            }
        }
    }

    // Place the images, or show why one can't be.
    for (pane, (area, index)) in panes.iter().enumerate() {
        let clip = match arrangement {
            Arrangement::Split => {
                let x = divider_x(comparison, *area);
                if pane == 0 {
                    Rect::from_min_max(area.min, pos2(x, area.bottom()))
                } else {
                    Rect::from_min_max(pos2(x, area.top()), area.max)
                }
            }
            _ => *area,
        };
        let path = &comparison.images[*index].path;
        match frame.compared.get(path).map(|compared| compared.current) {
            Some(Current::Ready(loaded)) => {
                let size = [loaded.image.width, loaded.image.height];
                if let Some(canvas) = canvas {
                    let map = difference::map_shown(frame, comparison, *index);
                    frame.panes.push(PaneDraw {
                        path: path.clone(),
                        placement: comparison.placement(*index, size, physical(*area), canvas),
                        clip: physical(clip),
                        map,
                    });
                }
            }
            Some(Current::Failed(error)) => {
                let name = comparison.file_name(*index);
                pane_message(ui, clip, &format!("Can't show {name}"), Some(error));
            }
            _ => {
                ui.put(
                    Rect::from_center_size(clip.center(), vec2(32.0, 32.0)),
                    egui::Spinner::new().size(32.0).color(tone::MUTED),
                );
            }
        }
    }
    if arrangement == Arrangement::Split {
        paint_divider(ui, divider_x(comparison, first), first);
    }
    anchor
}

/// Zoom keys, for every pane at once.
fn zoom_keys(
    ctx: &Context,
    frame: &Frame<'_>,
    comparison: &mut Comparison,
    area: Area,
    canvas: [u32; 2],
) {
    if frame.control_focused || ctx.egui_wants_keyboard_input() || frame.library.go_to.open {
        return;
    }
    let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let viewport = &mut comparison.viewport;
    if pressed(Key::F) {
        *viewport = Viewport::Fit;
    }
    if pressed(Key::Num1) {
        viewport.zoom_to(1.0, area.center(), area, canvas);
    }
    if pressed(Key::Plus) || pressed(Key::Equals) {
        viewport.zoom_by(KEY_STEP, area.center(), area, canvas);
    }
    if pressed(Key::Minus) {
        viewport.zoom_by(1.0 / KEY_STEP, area.center(), area, canvas);
    }
}

/// A pane's pointer input: the wheel zooms every image at the cursor,
/// dragging pans them, a double click fits or shows 1:1, and the canvas
/// point under the cursor is what the pixel rows read. Returns where a
/// click picked the pane.
fn pane_input(
    ui: &Ui,
    comparison: &mut Comparison,
    response: &Response,
    area: Area,
    canvas: Option<[u32; 2]>,
    pixels_per_point: f32,
) -> Option<egui::Pos2> {
    let canvas = canvas?;
    let to_physical =
        |position: egui::Pos2| [position.x * pixels_per_point, position.y * pixels_per_point];
    let viewport = &mut comparison.viewport;
    if let Some(hover) = response.hover_pos() {
        let at = to_physical(hover);
        let notches = wheel_notches(ui.ctx());
        if notches != 0.0 {
            viewport.zoom_by(WHEEL_STEP.powf(notches), at, area, canvas);
        }
        if response.double_clicked_by(PointerButton::Primary) {
            if viewport.is_fit() {
                viewport.zoom_to(1.0, at, area, canvas);
            } else {
                *viewport = Viewport::Fit;
            }
        }
        comparison.inspect_at = Some(comparison.viewport.placement(area, canvas).image_point(at));
    }
    if response.dragged_by(PointerButton::Primary) {
        let delta = response.drag_delta() * pixels_per_point;
        if delta != Vec2::ZERO {
            comparison.viewport.pan([delta.x, delta.y], area, canvas);
        }
    }
    response
        .clicked_by(PointerButton::Primary)
        .then(|| response.interact_pointer_pos())
        .flatten()
}

/// Wheel notches this frame, as the image view counts them.
fn wheel_notches(ctx: &Context) -> f32 {
    ctx.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if modifiers.is_none() || modifiers.command => Some(match unit {
                    MouseWheelUnit::Line => delta.y,
                    MouseWheelUnit::Point => delta.y / 50.0,
                    MouseWheelUnit::Page => delta.y * 4.0,
                }),
                _ => None,
            })
            .sum::<f32>()
    })
}

/// The split's divider: dragging it moves it.
fn divider(ui: &mut Ui, comparison: &mut Comparison, area: Rect) {
    let x = area.left() + area.width() * comparison.divider;
    let grip = Rect::from_min_max(pos2(x - 8.0, area.top()), pos2(x + 8.0, area.bottom()));
    let response = ui
        .interact(grip, ui.id().with("divider"), Sense::DRAG)
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        comparison.divider = ((pointer.x - area.left()) / area.width().max(1.0)).clamp(0.0, 1.0);
    }
}

/// The divider's line and its round handle.
fn paint_divider(ui: &Ui, x: f32, area: Rect) {
    let painter = ui.painter_at(area);
    painter.vline(
        x,
        area.y_range(),
        Stroke::new(4.0, Color32::from_black_alpha(90)),
    );
    painter.vline(
        x,
        area.y_range(),
        Stroke::new(2.0, Color32::from_white_alpha(230)),
    );
    let center = pos2(x, area.center().y);
    painter.circle(
        center,
        17.0,
        Color32::from_black_alpha(158),
        Stroke::new(2.0, Color32::from_white_alpha(230)),
    );
    Icon::Divider.paint(
        ui,
        Rect::from_center_size(center, Vec2::splat(18.0)),
        Color32::WHITE,
    );
}

/// Why an image can't be shown, in its pane.
fn pane_message(ui: &mut Ui, area: Rect, title: &str, detail: Option<&str>) {
    ui.scope_builder(
        UiBuilder::new().max_rect(Rect::from_center_size(
            area.center(),
            vec2(area.width().min(480.0) - 16.0, 120.0),
        )),
        |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .font(theme::strong(theme::HEADING))
                        .color(tone::TEXT),
                );
                if let Some(detail) = detail {
                    ui.label(egui::RichText::new(detail).color(tone::MUTED));
                }
            });
        },
    );
}

/// Open the Images tab with the folder's images to add.
pub(super) fn show_adding(session: &mut Session) {
    session.compare_details_open = true;
    session.compare_tab = CompareTab::Images;
    session.compare_adding = true;
}

/// The grid's fourth cell with three candidates: it adds an image.
fn empty_cell(ui: &mut Ui, frame: &mut Frame<'_>, cell: Rect) {
    let response = ui
        .interact(cell, ui.id().with("add cell"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let fill = if response.hovered() {
        theme::mix(EMPTY_CELL, tone::TEXT, 0.03)
    } else {
        EMPTY_CELL
    };
    ui.painter().rect_filled(cell, CornerRadius::ZERO, fill);
    Icon::Add.paint(
        ui,
        Rect::from_center_size(cell.center() - vec2(0.0, 16.0), Vec2::splat(28.0)),
        tone::MUTED,
    );
    ui.painter().text(
        cell.center() + vec2(0.0, 14.0),
        Align2::CENTER_CENTER,
        "Add an image",
        theme::text(theme::BODY),
        tone::MUTED,
    );
    if response.clicked() {
        show_adding(frame.session);
    }
}

/// How the bars above the images name them and show Difference this frame.
#[derive(Clone, Copy, Debug)]
struct Bars {
    /// By the end of the file name.
    short: bool,
    readouts: Readouts,
}

impl Bars {
    /// For panes this `wide`, each with `room` in its bar for the image's
    /// letter, name, gear and readout.
    fn new(ui: &Ui, frame: &Frame<'_>, comparison: &Comparison, wide: f32, room: f32) -> Self {
        let short = wide < FULL_NAME_MIN_WIDTH;
        let item = |index| AROUND + menu_width(ui, comparison, index, short, f32::INFINITY);
        Self {
            short,
            readouts: Readouts::new(ui, frame, comparison, room, item),
        }
    }
}

/// Between a bar's sides and what it shows: buttons, which have a margin of
/// their own, and text.
const BUTTONS_IN: f32 = 6.0;
const TEXT_IN: f32 = 12.0;

/// The bar above a pane: the image's letter, which picks it for the
/// details, a drop-down of images, and the gear for its options; at its
/// right end the image's readout, while Difference is on. Returns whether
/// its options box is open.
fn pane_bar(
    ui: &mut Ui,
    frame: &Frame<'_>,
    comparison: &mut Comparison,
    bar: Rect,
    index: usize,
    chooser: Chooser,
    bars: Bars,
) -> bool {
    let inner = bar.shrink2(vec2(BUTTONS_IN, 0.0));
    let at = pos2(bar.right() - TEXT_IN, bar.center().y);
    let readouts = bars.readouts;
    let readout = readouts.show(ui, frame, comparison, index, at, Align2::RIGHT_CENTER);
    let end = readout.map_or(inner.right(), |readout| readout.left() - difference::GAP);
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(EguiLayout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 2.0;
    let menu_room = (end - inner.left() - AROUND).max(LEAST_NAME);
    bar_item(
        &mut child, frame, comparison, index, chooser, bars.short, menu_room,
    )
}

/// A pane's letter, drop-down and gear, laid out left to right. Returns
/// whether its options box is open.
fn bar_item(
    ui: &mut Ui,
    frame: &Frame<'_>,
    comparison: &mut Comparison,
    index: usize,
    chooser: Chooser,
    short: bool,
    menu_room: f32,
) -> bool {
    let accent = frame.accent;
    letter_button(ui, frame, comparison, index);
    let choices = match chooser {
        Chooser::Pane | Chooser::Side(_) => comparison.candidates(),
        Chooser::Flip => comparison.on_screen(),
    };
    let (hint, side_name) = match chooser {
        Chooser::Pane => ("Choose another pane's image to swap the two", "pane"),
        Chooser::Side(0) => ("The other side's image swaps the sides", "left"),
        Chooser::Side(_) => (
            "The other side's image swaps the sides; ← and → step through",
            "right",
        ),
        Chooser::Flip => ("Any image being flipped; Space steps through them", "flip"),
    };
    if let Some(chosen) = image_menu(
        ui,
        accent,
        comparison,
        (side_name, index),
        index,
        &choices,
        short,
        menu_room,
        hint,
    ) && chosen != index
    {
        match chooser {
            Chooser::Pane => comparison.swap(index, chosen),
            Chooser::Side(side) => comparison.choose_side(side, chosen),
            Chooser::Flip => comparison.flip_to(chosen),
        }
    }
    // The gear belongs to the image the pane shows now. A pane of the tiles
    // keeps its place in the order, which the chosen image took.
    let index = match chooser {
        Chooser::Pane => index,
        Chooser::Side(side) => comparison.sides()[side],
        Chooser::Flip => comparison.flipped().unwrap_or(index),
    };
    gear(ui, accent, comparison, index)
}

/// The split's one bar: the left side's letter, drop-down and gear at the
/// left, Swap between, and the right side's at the right. The sides'
/// readouts are beside Swap. Returns the side whose options box is open.
fn split_bar(
    ui: &mut Ui,
    frame: &Frame<'_>,
    comparison: &mut Comparison,
    bar: Rect,
) -> Option<usize> {
    let inner = bar.shrink2(vec2(BUTTONS_IN, 0.0));
    let half = (inner.width() - 32.0) / 2.0 - 8.0;
    // From the bar's middle to the readouts, past half of Swap.
    let middle = 16.0 + 10.0;
    let wide = bar.width() / 2.0;
    let room = wide - BUTTONS_IN - middle;
    let Bars { short, readouts } = Bars::new(ui, frame, comparison, wide, room);
    let [left, right] = comparison.sides();
    let mut open = None;

    let at = inner.center() - vec2(middle, 0.0);
    let readout = readouts.show(ui, frame, comparison, left, at, Align2::RIGHT_CENTER);
    let end = readout.map_or(inner.left() + half, |readout| {
        readout.left() - difference::GAP
    });
    let menu_room = (end - inner.left() - AROUND).max(LEAST_NAME);
    let mut left_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(inner.min, vec2(half, inner.height())))
            .layout(EguiLayout::left_to_right(Align::Center)),
    );
    left_ui.spacing_mut().item_spacing.x = 2.0;
    if bar_item(
        &mut left_ui,
        frame,
        comparison,
        left,
        Chooser::Side(0),
        short,
        menu_room,
    ) {
        open = Some(0);
    }

    let swap = Rect::from_center_size(inner.center(), Vec2::splat(32.0));
    let response = ui
        .interact(swap, ui.id().with("swap sides"), Sense::click())
        .on_hover_text("Swap the sides");
    if response.hovered() {
        ui.painter()
            .rect_filled(swap, CornerRadius::same(4), tone::HOVER);
    }
    Icon::Swap.paint(
        ui,
        Rect::from_center_size(swap.center(), Vec2::splat(18.0)),
        tone::TEXT,
    );
    if response.clicked() {
        comparison.swap_sides();
    }

    // The right side's item, measured first so it ends at the bar's end.
    let at = inner.center() + vec2(middle, 0.0);
    let readout = readouts.show(ui, frame, comparison, right, at, Align2::LEFT_CENTER);
    let start = readout.map_or(inner.right() - half, |readout| {
        readout.right() + difference::GAP
    });
    let menu_room = (inner.right() - start - AROUND).max(LEAST_NAME);
    let right_width = AROUND + menu_width(ui, comparison, right, short, menu_room);
    let mut right_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(inner.right() - right_width, inner.top()),
                inner.max,
            ))
            .layout(EguiLayout::left_to_right(Align::Center)),
    );
    right_ui.spacing_mut().item_spacing.x = 2.0;
    // The left item may have swapped the sides.
    let right = comparison.sides()[1];
    if bar_item(
        &mut right_ui,
        frame,
        comparison,
        right,
        Chooser::Side(1),
        short,
        menu_room,
    ) {
        open = Some(1);
    }
    open
}

/// While flipping, what Space shows next, at the bar's right end. Returns
/// what is left of the bar beside it, which is the same for every image.
fn flip_hint(ui: &Ui, comparison: &Comparison, bar: Rect) -> Rect {
    let Some(next) = comparison.next_flipped() else {
        return bar;
    };
    let galley = |next| {
        let text = format!(
            "Space shows {} · Shift+Space the previous · Esc returns",
            letter(next)
        );
        ui.painter()
            .layout_no_wrap(text, theme::text(theme::SMALL), tone::MUTED)
    };
    let widest = comparison
        .on_screen()
        .into_iter()
        .map(|index| galley(index).size().x)
        .fold(0.0, f32::max);
    // Only where it leaves the drop-down room.
    if widest >= bar.width() / 2.0 - TEXT_IN {
        return bar;
    }
    let galley = galley(next);
    ui.painter().galley(
        pos2(
            bar.right() - TEXT_IN - galley.size().x,
            bar.center().y - galley.size().y / 2.0,
        ),
        galley,
        tone::MUTED,
    );
    // A readout stays 24 points clear of the hint.
    Rect::from_min_max(bar.min, pos2(bar.right() - widest - 24.0, bar.bottom()))
}

/// An image's letter, which picks it for the details: a 20 px disc,
/// accent for the image the details show while they are open.
fn letter_button(ui: &mut Ui, frame: &Frame<'_>, comparison: &mut Comparison, index: usize) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let picked = frame.session.compare_details_open && comparison.picked == index;
    let fill = if picked {
        frame.accent.color
    } else {
        tone::TEXT
    };
    details::paint_letter(ui.painter(), rect.center(), letter(index), fill);
    if response.has_focus() {
        ui.painter()
            .circle_stroke(rect.center(), 12.0, Stroke::new(2.0, frame.accent.color));
    }
    if response
        .on_hover_text("Show this image's histogram and statistics")
        .clicked()
    {
        comparison.picked = index;
    }
}

/// The text a drop-down shows for an image: its name, or the end of it in
/// a narrow pane, cut short with "…" to fit `room`.
fn menu_galley(
    ui: &Ui,
    comparison: &Comparison,
    index: usize,
    short: bool,
    room: f32,
) -> std::sync::Arc<egui::Galley> {
    let layout = |name: String| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(name, theme::text(theme::SMALL), tone::TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width((room - 30.0).max(20.0));
        ui.painter().layout_job(job)
    };
    if short {
        return layout(comparison.short_name(index));
    }
    let galley = layout(comparison.name(index));
    // The folder that tells two images of the same name apart is at the
    // end, where the cut falls. The end of the file name keeps it in view.
    if galley.elided && comparison.shows_folder(index) {
        return layout(comparison.short_name(index));
    }
    galley
}

fn menu_width(ui: &Ui, comparison: &Comparison, index: usize, short: bool, room: f32) -> f32 {
    menu_galley(ui, comparison, index, short, room).size().x + 30.0
}

/// A drop-down of images without a border: the image's name and a
/// chevron. Returns the image chosen.
#[allow(clippy::too_many_arguments)]
fn image_menu(
    ui: &mut Ui,
    accent: Accent,
    comparison: &Comparison,
    id: (&str, usize),
    current: usize,
    choices: &[usize],
    short: bool,
    room: f32,
    hint: &str,
) -> Option<usize> {
    let galley = menu_galley(ui, comparison, current, short, room);
    let size = vec2(galley.size().x + 30.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_text(hint);
    let popup_id = ui.id().with(("image menu", id));
    let open = Popup::is_id_open(ui.ctx(), popup_id);
    if open || response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
    }
    ui.painter().galley(
        pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tone::TEXT,
    );
    Icon::DropDown.paint(
        ui,
        Rect::from_center_size(
            pos2(rect.right() - 12.0, rect.center().y),
            Vec2::splat(14.0),
        ),
        tone::MUTED,
    );
    widgets::focus_ring(ui, response.has_focus(), rect, 4, accent);
    let mut chosen = None;
    Popup::menu(&response)
        .id(popup_id)
        .width(rect.width().max(260.0))
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for &index in choices {
                if menu_row(ui, accent, comparison, index, index == current) {
                    chosen = Some(index);
                }
            }
        });
    chosen
}

/// A drop-down's row: the image's letter and full name.
pub(super) fn menu_row(
    ui: &mut Ui,
    accent: Accent,
    comparison: &Comparison,
    index: usize,
    current: bool,
) -> bool {
    let name = comparison.name(index);
    let galley = ui
        .painter()
        .layout_no_wrap(name, theme::text(theme::BODY), Color32::PLACEHOLDER);
    let width = ui.available_width().max(galley.size().x + 44.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let fill = if current {
        accent.fill
    } else if response.hovered() {
        tone::HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    details::paint_letter(
        ui.painter(),
        pos2(rect.left() + 18.0, rect.center().y),
        letter(index),
        tone::TEXT,
    );
    let color = if current { accent.color } else { tone::TEXT };
    ui.painter().galley(
        pos2(rect.left() + 36.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response.clicked()
}

/// The gear for an image's options; accent while its box is open.
/// Returns whether it is open.
fn gear(ui: &mut Ui, accent: Accent, comparison: &mut Comparison, index: usize) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let response = response.on_hover_text("Options: file, original, label and alignment");
    if response.clicked() {
        comparison.options = if comparison.options == Some(index) {
            None
        } else {
            Some(index)
        };
    }
    let open = comparison.options == Some(index);
    let fill = if open {
        accent.fill
    } else if response.hovered() {
        tone::HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    let tint = if open { accent.color } else { tone::MUTED };
    Icon::Options.paint(
        ui,
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        tint,
    );
    widgets::focus_ring(ui, response.has_focus(), rect, 4, accent);
    open
}

/// An image's options, in a box under its bar, like ICAT's: where the
/// file is, which image is the original, its label, and scale and position
/// to line it up with the others.
fn options_box(
    ctx: &Context,
    accent: Accent,
    actions: &mut Vec<Action>,
    comparison: &mut Comparison,
    index: usize,
    saved: bool,
    anchor: Anchor,
) {
    let top = anchor.pane.top() + BAR + 8.0;
    let left = if anchor.right {
        anchor.pane.right() - 8.0 - OPTIONS_WIDTH
    } else {
        anchor.pane.left() + 8.0
    };
    let file_name = comparison.file_name(index);
    let mut close = false;
    egui::Area::new(egui::Id::new("compare options"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(left.max(8.0), top))
        .show(ctx, |ui| {
            Panel::NONE
                .fill(tone::HEADER)
                .stroke(Stroke::new(1.0, tone::OUTLINE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(16))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(128),
                })
                .show(ui, |ui| {
                    ui.set_width(OPTIONS_WIDTH - 32.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    close = options_heading(ui, index, &file_name);
                    ui.add_space(12.0);
                    file_section(ui, accent, actions, &comparison.images[index].path);
                    ui.add_space(12.0);
                    difference::original_field(ui, accent, comparison, index);
                    ui.add_space(12.0);
                    label_field(ui, accent, comparison, index, saved, &file_name);
                    ui.add_space(12.0);
                    alignment_fields(ui, accent, comparison, index);
                });
        });
    if close {
        comparison.options = None;
    }
}

/// The box's heading: the letter, "Image options" and the file name, and
/// a close button. Returns whether it was clicked.
fn options_heading(ui: &mut Ui, index: usize, file_name: &str) -> bool {
    let mut close = false;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        details::letter_disc(ui, letter(index), tone::TEXT);
        let close_room = 28.0;
        ui.allocate_ui_with_layout(
            vec2(ui.available_width() - close_room - 10.0, 0.0),
            EguiLayout::top_down(Align::Min),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                widgets::label(
                    ui,
                    "Image options",
                    theme::strong(theme::HEADING),
                    tone::TEXT,
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(file_name)
                            .font(theme::text(theme::SMALL))
                            .color(tone::MUTED),
                    )
                    .wrap(),
                );
            },
        );
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
        }
        Icon::Close.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
            tone::MUTED,
        );
        close = response.on_hover_text("Close (Esc)").clicked();
    });
    close
}

/// Where the image is: its full path, with Copy path and Show in Explorer,
/// as in the image view's File section. Images with the same name from
/// different folders are told apart here.
fn file_section(ui: &mut Ui, accent: Accent, actions: &mut Vec<Action>, path: &Path) {
    widgets::label(ui, "File", theme::text(theme::BODY), tone::TEXT);
    let text = path.display().to_string();
    ui.add(
        egui::Label::new(
            egui::RichText::new(&text)
                .font(theme::text(theme::SMALL))
                .color(tone::MUTED),
        )
        .wrap(),
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        if widgets::text_button(ui, accent, "Copy path", Some(Icon::Copy))
            .on_hover_text("Copy the full path")
            .clicked()
        {
            ui.ctx().copy_text(text);
        }
        if widgets::text_button(ui, accent, explorer_label(), Some(Icon::OpenFolder))
            .on_hover_text("Open its folder with the file selected")
            .clicked()
        {
            actions.push(Action::ShowInExplorer(vec![path.to_owned()]));
        }
    });
}

/// A field's look: the page tone with a 1 px border.
fn field_style(ui: &mut Ui) {
    let visuals = &mut ui.style_mut().visuals;
    visuals.extreme_bg_color = tone::PAGE;
    for state in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        state.bg_fill = tone::PAGE;
        state.weak_bg_fill = tone::PAGE;
        state.bg_stroke = Stroke::new(1.0, tone::TRACK);
    }
}

/// The label shown in place of the file name, with Reset. A `saved` set
/// keeps it.
fn label_field(
    ui: &mut Ui,
    accent: Accent,
    comparison: &mut Comparison,
    index: usize,
    saved: bool,
    file_name: &str,
) {
    let labeled = !comparison.images[index].label.is_empty();
    ui.horizontal(|ui| {
        widgets::label(ui, "Label", theme::text(theme::BODY), tone::TEXT);
        if labeled {
            ui.with_layout(EguiLayout::right_to_left(Align::Center), |ui| {
                if widgets::text_button(ui, accent, "Reset", None).clicked() {
                    comparison.images[index].label.clear();
                }
            });
        }
    });
    ui.scope(|ui| {
        field_style(ui);
        ui.add(
            egui::TextEdit::singleline(&mut comparison.images[index].label)
                .hint_text(file_name)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 7)),
        );
    });
    let shown = "Shown above the image and in the Images tab in place of the file name.";
    let kept = if saved { " The set keeps it." } else { "" };
    details::muted_note(ui, format!("{shown}{kept}"));
}

/// Scale in percent, and X and Y in the image's pixels, with Reset.
fn alignment_fields(ui: &mut Ui, accent: Accent, comparison: &mut Comparison, index: usize) {
    let alignment = &mut comparison.images[index].alignment;
    ui.horizontal(|ui| {
        widgets::label(ui, "Alignment", theme::text(theme::BODY), tone::TEXT);
        if !alignment.is_default() {
            ui.with_layout(EguiLayout::right_to_left(Align::Center), |ui| {
                if widgets::text_button(ui, accent, "Reset", None).clicked() {
                    *alignment = Alignment::default();
                }
            });
        }
    });
    let gap = 8.0;
    let width = (ui.available_width() - 2.0 * gap) / 3.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let mut percent = alignment.scale * 100.0;
        if number_field(
            ui,
            width,
            "Scale %",
            &mut percent,
            Alignment::MIN_SCALE * 100.0..=Alignment::MAX_SCALE * 100.0,
        ) {
            alignment.scale = percent / 100.0;
        }
        number_field(
            ui,
            width,
            "X px",
            &mut alignment.offset[0],
            -16384.0..=16384.0,
        );
        number_field(
            ui,
            width,
            "Y px",
            &mut alignment.offset[1],
            -16384.0..=16384.0,
        );
    });
    details::muted_note(
        ui,
        "Scales and moves this image to line up with the others, such as 150% for a \
         2560-wide shot beside 3840-wide ones. X and Y are in this image's pixels; the pixel \
         rows follow.",
    );
}

/// A number under its label, dragged or typed. Returns whether it changed.
fn number_field(
    ui: &mut Ui,
    width: f32,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(vec2(width, 0.0), EguiLayout::top_down(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        widgets::label(ui, label, theme::text(theme::SMALL), tone::MUTED);
        ui.scope(|ui| {
            field_style(ui);
            ui.spacing_mut().interact_size = vec2(width, 32.0);
            ui.style_mut().override_font_id = Some(theme::numbers());
            changed = ui
                .add_sized(
                    vec2(width, 32.0),
                    egui::DragValue::new(value)
                        .range(range)
                        .speed(1.0)
                        .max_decimals(1),
                )
                .changed();
        });
    });
    changed
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use egui::RawInput;
    use theia_codecs::{DecodedImage, Samples, SourceFormat, SourceInfo};
    use theia_core::color::{ColorDescription, ColorOrigin, SdrHighlights, Viewing};

    use super::*;
    use crate::difference::Maps;
    use crate::library::Library;
    use crate::loader::LoadedImage;
    use crate::session::{Page, Session};
    use crate::thumbs::Facts;
    use crate::views::{Compared, Stats, Thumb, ThumbDraw};

    /// A small gray image of a size, named `name`.
    fn image(name: &str, size: [u32; 2], gray: u8) -> LoadedImage {
        let pixels = (size[0] * size[1]) as usize;
        LoadedImage {
            image: Arc::new(DecodedImage {
                path: PathBuf::from(name),
                width: size[0],
                height: size[1],
                samples: Samples::U8([gray, gray, gray, 255].repeat(pixels)),
                color: ColorDescription::srgb(ColorOrigin::FormatDefault),
                gain_map: None,
                source: SourceInfo::new(SourceFormat::Png, 8),
            }),
            file_bytes: 0,
            decode_time: Duration::ZERO,
        }
    }

    pub struct Harness {
        pub ctx: egui::Context,
        pub session: Session,
        /// With the strip folded, as it has its own tests.
        pub library: Library,
        pub images: Vec<LoadedImage>,
        pub maps: Maps,
        pub width: f32,
        pub fullscreen: bool,
        pub panes: Vec<PaneDraw>,
        /// The strip's previews.
        pub previews: Vec<ThumbDraw>,
        /// The last frame's actions, shapes and copied text.
        actions: Vec<Action>,
        shapes: Vec<egui::epaint::ClippedShape>,
        copied: Vec<String>,
    }

    impl Harness {
        fn new(count: usize) -> Self {
            let paths: Vec<String> = (0..count)
                .map(|index| format!("Captures/Game - {index:02}.png"))
                .collect();
            Self::of(&paths)
        }

        pub fn of(paths: &[String]) -> Self {
            let images: Vec<LoadedImage> = paths
                .iter()
                .enumerate()
                .map(|(index, path)| image(path, [400, 200], 30 * index as u8))
                .collect();
            let mut session = Session::new(Viewing::default());
            session.files = images
                .iter()
                .map(|loaded| loaded.image.path.clone())
                .collect();
            for file in session.files.clone() {
                session.toggle_mark_of(&file);
            }
            session.page = Page::Image;
            assert!(session.start_comparing());
            let ctx = egui::Context::default();
            theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
            Self {
                ctx,
                session,
                library: Library {
                    compare_strip_open: false,
                    ..Library::default()
                },
                images,
                maps: Maps::default(),
                width: 1200.0,
                fullscreen: false,
                panes: Vec::new(),
                previews: Vec::new(),
                actions: Vec::new(),
                shapes: Vec::new(),
                copied: Vec::new(),
            }
        }

        /// The texts drawn last frame, and where.
        pub fn texts(&self) -> Vec<(String, Rect)> {
            self.shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) => {
                        let rect = Rect::from_min_size(shape.pos, shape.galley.size());
                        Some((shape.galley.text().to_owned(), rect))
                    }
                    _ => None,
                })
                .collect()
        }

        /// Where a text was drawn last frame.
        pub fn find(&self, text: &str) -> Rect {
            let texts = self.texts();
            let found = texts.iter().find(|(shown, _)| shown == text);
            found
                .unwrap_or_else(|| panic!("“{text}” is on screen: {texts:?}"))
                .1
        }

        /// Click the middle of the text drawn last frame.
        pub fn click_text(&mut self, text: &str) {
            let at = self.find(text).center();
            self.run(vec![Event::PointerMoved(at)]);
            self.run(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }]);
            self.run(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }]);
        }

        pub fn comparison(&mut self) -> &mut Comparison {
            self.session.comparison.as_mut().unwrap()
        }

        pub fn run(&mut self, events: Vec<Event>) {
            let images = &self.images;
            let maps = &self.maps;
            let fullscreen = self.fullscreen;
            let size = vec2(self.width, 700.0);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                events,
                ..RawInput::default()
            };
            let mut panes = Vec::new();
            let mut previews = Vec::new();
            let mut actions = Vec::new();
            let session = &mut self.session;
            let library = &mut self.library;
            let thumb = Thumb::Ready {
                facts: Facts {
                    size: [400, 200],
                    peak: 203.0,
                    relative: true,
                    hdr_file: false,
                },
                drawable: true,
            };
            let thumbs: HashMap<PathBuf, Thumb> = images
                .iter()
                .map(|loaded| (loaded.image.path.clone(), thumb.clone()))
                .collect();
            let mut output = self.ctx.run_ui(input, |ui| {
                let compared: HashMap<PathBuf, Compared<'_>> = images
                    .iter()
                    .map(|loaded| {
                        (
                            loaded.image.path.clone(),
                            Compared {
                                current: Current::Ready(loaded),
                                stats: Stats::Measuring,
                            },
                        )
                    })
                    .collect();
                let mut frame = Frame {
                    compared,
                    maps,
                    fullscreen,
                    ..Frame::test(&mut *session, &mut *library, &thumbs)
                };
                crate::views::show(ui, &mut frame);
                panes = std::mem::take(&mut frame.panes);
                previews = std::mem::take(&mut frame.thumb_draws);
                actions = std::mem::take(&mut frame.actions);
            });
            // The frame's texture updates are not drawn; epaint checks they
            // are handled.
            output.textures_delta.clear();
            self.panes = panes;
            self.previews = previews;
            self.actions = actions;
            self.shapes = output.shapes;
            self.copied = output
                .platform_output
                .commands
                .into_iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text),
                    _ => None,
                })
                .collect();
        }
    }

    pub fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn every_layout_places_its_images() {
        let mut harness = Harness::new(4);
        harness.run(Vec::new());
        // Four candidates: the grid, a pane each, its bar above under the
        // 56 px top bar.
        assert_eq!(harness.panes.len(), 4);
        let first = &harness.panes[0];
        assert_eq!(first.clip.top, 56.0 + BAR);
        assert!(first.clip.width < 600.0);
        assert!(
            harness
                .panes
                .iter()
                .all(|pane| pane.placement.scale == harness.panes[0].placement.scale)
        );

        harness.comparison().layout = Some(Layout::Side);
        harness.run(Vec::new());
        assert_eq!(harness.panes.len(), 4);
        assert_eq!(harness.panes[0].clip.height, 700.0 - 56.0 - BAR);

        // The split: two images over one area, clipped at the divider.
        harness.comparison().layout = Some(Layout::Split);
        harness.run(Vec::new());
        assert_eq!(harness.panes.len(), 2);
        let [left, right] = [&harness.panes[0], &harness.panes[1]];
        assert_eq!(left.placement, right.placement);
        assert_eq!(left.clip.left + left.clip.width, right.clip.left);
        assert_eq!(left.clip.width, 600.0);

        // Space flips: one image, the picked one first, then the next.
        harness.run(vec![key(Key::Space, Modifiers::NONE)]);
        assert_eq!(harness.panes.len(), 1);
        assert_eq!(harness.panes[0].path, harness.images[0].image.path);
        harness.run(vec![key(Key::Space, Modifiers::NONE)]);
        assert_eq!(harness.panes[0].path, harness.images[1].image.path);
        harness.run(vec![key(Key::Space, Modifiers::SHIFT)]);
        assert_eq!(harness.panes[0].path, harness.images[0].image.path);
        // Esc leaves flipping, then goes back to the image.
        harness.run(vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(harness.panes.len(), 2);
        harness.run(vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(harness.session.page, Page::Image);
    }

    /// S and Shift+S work as in the image view, and the Viewing tab's note
    /// speaks of every image, as each has its own white.
    #[test]
    fn shift_s_switches_highlights_in_sdr() {
        let mut harness = Harness::new(2);
        harness.run(vec![key(Key::S, Modifiers::SHIFT)]);
        assert_eq!(harness.session.viewing.sdr_highlights, SdrHighlights::Clip);
        assert!(!harness.session.viewing.sdr_preview);
        harness.run(vec![key(Key::S, Modifiers::NONE)]);
        assert!(harness.session.viewing.sdr_preview);
        harness.run(vec![key(Key::S, Modifiers::SHIFT)]);
        assert_eq!(
            harness.session.viewing.sdr_highlights,
            SdrHighlights::ToneCurve
        );

        harness.session.compare_details_open = true;
        harness.session.compare_tab = CompareTab::Viewing;
        harness.run(Vec::new());
        harness.click_text("Clip");
        assert_eq!(harness.session.viewing.sdr_highlights, SdrHighlights::Clip);
        harness.click_text("Tone curve");
        let note = harness
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape)
                    if shape.galley.text().starts_with("Highlights roll off") =>
                {
                    Some(shape.galley.text().to_owned())
                }
                _ => None,
            });
        assert!(
            note.is_some_and(|note| note.contains("Each image's white")),
            "compare's note"
        );
    }

    #[test]
    fn the_wheel_zooms_every_pane_and_the_rows_follow_the_cursor() {
        let mut harness = Harness::new(2);
        harness.run(Vec::new());
        assert_eq!(harness.comparison().layout_shown(), Layout::Split);
        // Over the right side of the image, which shows 1:1 at fit, from
        // x 400 to 800 and y 296 to 496.
        let at = pos2(700.0, 400.0);
        harness.run(vec![Event::PointerMoved(at)]);
        let point = harness
            .comparison()
            .inspect_at
            .expect("the cursor is over the images");
        let canvas = harness.comparison().placed_canvas().unwrap();
        assert_eq!(canvas, [400, 200]);
        let pixel = harness.comparison().pixel_at(1, [400, 200], canvas, point);
        assert!(pixel.is_some());
        let before = harness.panes[0].placement.scale;
        harness.run(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, 2.0),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        }]);
        let after = &harness.panes;
        assert!(after[0].placement.scale > before);
        assert_eq!(after[0].placement, after[1].placement);
        // ← and → step the right side; with two candidates nothing moves.
        harness.run(vec![key(Key::ArrowRight, Modifiers::NONE)]);
        assert_eq!(harness.comparison().sides(), [0, 1]);
    }

    #[test]
    fn the_options_box_and_details_draw() {
        let mut harness = Harness::new(3);
        harness.session.compare_details_open = true;
        harness.comparison().options = Some(1);
        harness.comparison().images[1].label = "AVIF q90".to_owned();
        harness.comparison().images[2].alignment.scale = 1.5;
        harness.run(Vec::new());
        harness.run(vec![Event::PointerMoved(pos2(200.0, 200.0))]);
        for tab in CompareTab::ALL {
            harness.session.compare_tab = tab;
            harness.session.compare_adding = true;
            harness.run(Vec::new());
        }
        // A larger canvas: the aligned image is 600 × 300.
        assert_eq!(harness.comparison().placed_canvas(), Some([600, 300]));
        harness.run(vec![key(Key::Escape, Modifiers::NONE)]);
        assert_eq!(
            harness.comparison().options,
            None,
            "Esc closes the box first"
        );
        assert_eq!(harness.session.page, Page::Compare);
    }

    #[test]
    fn a_long_shared_name_keeps_its_folder_in_view() {
        // Too long for its pane, so the cut would take the folder with it.
        let name = "Cyberpunk 2077 Screenshot 2026.11.29 Night City Watson District \
                    Northside Industrial Area at night - 12.18.20.56.png";
        let mut harness = Harness::of(&[format!("Run 2/{name}"), format!("Run 3/{name}")]);
        harness.run(Vec::new());
        let texts: Vec<String> = harness
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) => Some(shape.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        for folder in ["Run 2", "Run 3"] {
            let shown = format!("…12.18.20.56.png ({folder})");
            assert!(texts.contains(&shown), "{shown} is not in {texts:?}");
        }
    }

    #[test]
    fn the_options_box_copies_and_shows_the_path() {
        let mut harness = Harness::new(2);
        harness.comparison().options = Some(1);
        // The box's area takes its first frame to measure itself.
        harness.run(Vec::new());
        harness.run(Vec::new());
        let path = harness.comparison().images[1].path.clone();
        assert!(
            harness.shapes.iter().any(|clipped| matches!(
                &clipped.shape,
                egui::Shape::Text(shape) if shape.galley.text() == path.display().to_string()
            )),
            "the box shows the full path"
        );

        harness.click_text("Copy path");
        assert_eq!(harness.copied, [path.display().to_string()]);

        harness.click_text(explorer_label());
        assert!(matches!(
            harness.actions.as_slice(),
            [Action::ShowInExplorer(paths)] if *paths == [path.clone()]
        ));
    }
}
