//! The design's controls, painted in code as egui widgets.

use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, EventFilter, FontId, Galley, Id, IdMap, Key, Pos2,
    Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::icons::Icon;
use crate::library::LOADING_SHOWS_AFTER;
use crate::theme::{self, Accent, tone};

/// The 2 px accent ring around a control with keyboard focus. egui moves
/// focus to these controls only with Tab and the arrow keys, never with a
/// click, so the ring shows only when focus moved by key.
pub fn focus_ring(ui: &Ui, focused: bool, rect: Rect, radius: u8, accent: Accent) {
    if focused {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }
}

/// Shows `area` with wallpaper_py's scroll bar (see `theme::scroll_style`):
/// a muted handle, white while pointed at or dragged. egui colors the handle
/// with the widget fills, so they change around the area and the contents
/// get the usual style back.
pub fn scroll<R>(ui: &mut Ui, area: egui::ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    let style = ui.style().clone();
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.bg_fill = tone::MUTED;
        widgets.hovered.bg_fill = tone::TEXT;
        widgets.active.bg_fill = tone::TEXT;
        area.show(ui, |ui| {
            ui.set_style(style);
            add(ui)
        })
        .inner
    })
    .inner
}

/// What is loading on screen, and since when.
#[derive(Clone, Default)]
struct Loading {
    frame: u64,
    before: IdMap<f64>,
    now: IdMap<f64>,
}

/// Whether what `id` names has been loading for long enough to show a
/// spinner: a wait of [`LOADING_SHOWS_AFTER`], so one doesn't flash on
/// everything scrolled past. Asked in each frame while it loads on screen;
/// after a frame without, the wait starts again.
pub fn still_loading(ctx: &egui::Context, id: Id) -> bool {
    let frame = ctx.cumulative_frame_nr();
    let time = ctx.input(|input| input.time);
    let since = ctx.data_mut(|data| {
        let loading = data.get_temp_mut_or_default::<Loading>(Id::new("still loading"));
        if loading.frame != frame {
            let last = std::mem::take(&mut loading.now);
            let follows = loading.frame + 1 == frame;
            loading.before = if follows { last } else { IdMap::default() };
            loading.frame = frame;
        }
        let since = loading.before.get(&id).copied().unwrap_or(time);
        loading.now.insert(id, since);
        since
    });
    let left = LOADING_SHOWS_AFTER.as_secs_f64() - (time - since);
    if left > 0.0 {
        ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
    left <= 0.0
}

/// The width `text` takes on one line.
pub fn text_width(ui: &Ui, text: &str, font: &FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER)
        .size()
        .x
}

/// The most `text` can take when its digits change, so what is sized by it
/// holds still while a number in it counts: Inter's digits, and Segoe UI
/// Semibold's, differ in width.
pub fn number_width(ui: &Ui, text: &str, font: &FontId) -> f32 {
    ('0'..='9')
        .map(|digit| {
            let same = text.replace(|c: char| c.is_ascii_digit(), digit.encode_utf8(&mut [0; 4]));
            text_width(ui, &same, font)
        })
        .fold(0.0, f32::max)
}

/// The baseline that centers capitals and digits on `middle`. egui centers
/// a line of text with the room for letters such as "g" below it, which
/// leaves "HDR" low beside an icon or in a small button. In all the UI's
/// fonts capitals are about 0.7 as tall as the font's size.
pub fn baseline(font: &FontId, middle: f32) -> f32 {
    middle + 0.35 * font.size
}

/// Where a line of text starts, from `left`, to stand on `baseline`.
pub fn on_baseline(galley: &Galley, left: f32, baseline: f32) -> Pos2 {
    let own = galley.rows.first().and_then(|row| {
        let glyph = row.glyphs.first()?;
        Some(row.pos.y + glyph.pos.y)
    });
    pos2(left, baseline - own.unwrap_or(0.0))
}

/// A flat 40 px icon button, its icon muted until pointed at. A pressed
/// toggle shows an accent icon on the accent fill.
pub fn icon_button(
    ui: &mut Ui,
    accent: Accent,
    icon: Icon,
    tooltip: &str,
    pressed: bool,
) -> Response {
    icon_button_sized(ui, accent, icon, tooltip, pressed, Vec2::splat(40.0))
}

/// An [`icon_button`] of another size, such as a pager's arrow.
pub fn icon_button_sized(
    ui: &mut Ui,
    accent: Accent,
    icon: Icon,
    tooltip: &str,
    pressed: bool,
    size: Vec2,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if pressed {
            accent.fill
        } else if response.hovered() {
            tone::HOVER
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        let tint = if pressed {
            accent.color
        } else if response.hovered() {
            tone::TEXT
        } else {
            tone::MUTED
        };
        icon.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(20.0)),
            tint,
        );
        focus_ring(ui, response.has_focus(), rect, 4, accent);
    }
    response.on_hover_text(tooltip)
}

/// A letter on a disc, naming an image of the comparison.
pub fn paint_letter(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    letter: char,
    fill: Color32,
) {
    painter.circle_filled(center, radius, fill);
    painter.text(
        center,
        Align2::CENTER_CENTER,
        letter.to_string(),
        theme::strong(12.0),
        tone::PAGE,
    );
}

/// The mark circle: an empty ring, or while marked, the accent with the
/// image's letter. `radius` is the outer radius.
pub fn paint_mark(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    letter: Option<char>,
    accent: Accent,
    ring: Color32,
) {
    match letter {
        Some(letter) => paint_letter(painter, center, radius, letter, accent.color),
        None => {
            painter.circle_stroke(center, radius - 1.0, Stroke::new(2.0, ring));
        }
    }
}

/// Mark for comparing (M): a 40 px button with the mark circle.
pub fn mark_button(ui: &mut Ui, accent: Accent, letter: Option<char>) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let mut ring = tone::MUTED;
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
            ring = tone::TEXT;
        }
        paint_mark(ui.painter(), rect.center(), 10.0, letter, accent, ring);
        focus_ring(ui, response.has_focus(), rect, 4, accent);
    }
    let hint = match letter {
        Some(letter) => format!("Image {letter} in the comparison: unmark it (M)"),
        None => "Mark for comparing (M)".to_owned(),
    };
    response.on_hover_text(hint)
}

/// A segmented choice: outlined segments, the chosen one with an accent
/// border, the accent fill and bold accent text. Returns the segment
/// clicked.
pub fn segmented(
    ui: &mut Ui,
    accent: Accent,
    segments: &[(&str, &str)],
    chosen: Option<usize>,
    height: f32,
) -> Option<usize> {
    segmented_some(ui, accent, segments, chosen, height, |_| true)
}

/// A segmented choice whose segments `enabled` rejects are dimmed and
/// can't be clicked; their tooltips say why.
pub fn segmented_some(
    ui: &mut Ui,
    accent: Accent,
    segments: &[(&str, &str)],
    chosen: Option<usize>,
    height: f32,
    enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let mut clicked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = SEGMENT_GAP;
        for (index, (label, tooltip)) in segments.iter().enumerate() {
            let on = chosen == Some(index);
            let usable = enabled(index);
            let sense = if usable {
                Sense::click()
            } else {
                Sense::hover()
            };
            let size = vec2(segment_width(ui, label, on), height);
            let (_, response) = ui.allocate_exact_size(size, sense);
            paint_segment(ui, accent, &response, label, on, usable);
            if response.on_hover_text(*tooltip).clicked() {
                clicked = Some(index);
            }
        }
    });
    clicked
}

/// Between the segments of a [`segmented`] choice.
pub const SEGMENT_GAP: f32 = 6.0;

fn segment_font(on: bool) -> FontId {
    if on {
        theme::strong(theme::BODY)
    } else {
        theme::text(theme::BODY)
    }
}

/// The width of one segment of a [`segmented`] choice.
pub fn segment_width(ui: &Ui, label: &str, on: bool) -> f32 {
    text_width(ui, label, &segment_font(on)) + 24.0
}

/// One segment of a [`segmented`] choice, in its `response`'s rectangle.
pub fn paint_segment(
    ui: &Ui,
    accent: Accent,
    response: &Response,
    label: &str,
    on: bool,
    usable: bool,
) {
    let rect = response.rect;
    let dim = |color: Color32| {
        if usable {
            color
        } else {
            color.gamma_multiply(0.4)
        }
    };
    let color = dim(if on { accent.color } else { tone::TEXT });
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), segment_font(on), color);
    let fill = if on {
        accent.fill
    } else if usable && response.hovered() {
        tone::HOVER
    } else {
        Color32::TRANSPARENT
    };
    let border = dim(if on { accent.color } else { tone::OUTLINE });
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    focus_ring(ui, response.has_focus(), rect, 4, accent);
}

/// The usual height of the outlined controls.
pub const OUTLINED_HEIGHT: f32 = 34.0;
/// The accent behind what is chosen or on in them.
const LIT: f32 = 0.18;

/// One of the choices [`joined`] holds.
pub struct Choice<'a> {
    pub width: f32,
    pub tooltip: &'a str,
    /// Whether it can be picked. When it can't, it is faint, unless it is
    /// the chosen one.
    pub usable: bool,
}

/// The width [`joined`] takes for choices of these widths.
pub fn joined_width(choices: &[f32]) -> f32 {
    let gaps = choices.len().saturating_sub(1) as f32;
    choices.iter().sum::<f32>() + JOINED_GAP * gaps + 2.0 * JOINED_INSET
}

/// Between a group's choices, and around them.
const JOINED_GAP: f32 = 2.0;
const JOINED_INSET: f32 = 2.0;

/// Choices joined in one outline (since 2026-12-22), such as HDR | SDR. The
/// chosen one is on the accent; `paint` draws each in its rectangle, in the
/// color given. Returns the choice clicked.
pub fn joined(
    ui: &mut Ui,
    accent: Accent,
    height: f32,
    choices: &[Choice<'_>],
    chosen: Option<usize>,
    paint: impl Fn(&Ui, usize, Rect, Color32),
) -> Option<usize> {
    let widths: Vec<f32> = choices.iter().map(|choice| choice.width).collect();
    let size = vec2(joined_width(&widths), height);
    let (group, group_response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_stroke(
        group,
        CornerRadius::same(6),
        Stroke::new(1.0, tone::OUTLINE),
        StrokeKind::Inside,
    );
    let mut clicked = None;
    let mut left = group.left() + JOINED_INSET;
    for (index, choice) in choices.iter().enumerate() {
        let rect = Rect::from_min_max(
            pos2(left, group.top() + JOINED_INSET),
            pos2(left + choice.width, group.bottom() - JOINED_INSET),
        );
        left = rect.right() + JOINED_GAP;
        let sense = if choice.usable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, group_response.id.with(index), sense);
        let (fill, color) = if chosen == Some(index) {
            (accent.with_alpha(LIT), accent.color)
        } else if !choice.usable {
            (Color32::TRANSPARENT, tone::MARK)
        } else if response.hovered() {
            (tone::HOVER, tone::TEXT)
        } else {
            (Color32::TRANSPARENT, tone::MUTED)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        paint(ui, index, rect, color);
        focus_ring(ui, response.has_focus(), rect, 4, accent);
        if response.on_hover_text(choice.tooltip).clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

/// An outlined button for the top bar and the strip (since 2026-12-22), such
/// as the zoom button. `on` lights it with the accent, and one that isn't
/// `usable` is muted and can't be pressed. `paint` draws it in the color
/// given.
pub fn outlined_button(
    ui: &mut Ui,
    accent: Accent,
    size: Vec2,
    on: bool,
    usable: bool,
    paint: impl FnOnce(&Ui, Rect, Color32),
) -> Response {
    let sense = if usable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let (fill, color) = if on {
        (accent.with_alpha(LIT), accent.color)
    } else if !usable {
        (Color32::TRANSPARENT, tone::MUTED)
    } else if response.hovered() {
        (tone::HOVER, tone::TEXT)
    } else {
        (Color32::TRANSPARENT, tone::TEXT)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        fill,
        Stroke::new(1.0, tone::OUTLINE),
        StrokeKind::Inside,
    );
    paint(ui, rect, color);
    focus_ring(ui, response.has_focus(), rect, 4, accent);
    response
}

/// The NVIDIA app's switch: a knob larger than its track.
pub fn switch(ui: &mut Ui, accent: Accent, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        let track = Rect::from_min_max(
            pos2(rect.left() + 3.0, rect.center().y - 6.0),
            pos2(rect.right() - 3.0, rect.center().y + 6.0),
        );
        let track_color = if *on {
            accent.with_alpha(0.45)
        } else if response.hovered() {
            theme::mix(tone::PAGE, tone::TEXT, 0.26)
        } else {
            tone::SWITCH_OFF
        };
        ui.painter()
            .rect_filled(track, CornerRadius::same(6), track_color);
        let knob_x = rect.left() + 12.0 + 20.0 * t;
        let knob = if *on { accent.color } else { tone::MUTED };
        ui.painter()
            .circle_filled(pos2(knob_x, rect.center().y), 12.0, knob);
        focus_ring(ui, response.has_focus(), rect, 12, accent);
    }
    response
}

/// Where a slider's accent fill starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SliderFill {
    /// From the left end.
    Start,
    /// From a value marked on the track, such as exposure's 0.
    From(i32),
}

/// A 2 px track with an 18 px accent knob, `width` wide. Dragging or
/// clicking sets the value, rounded to `step`; with keyboard focus, ← and →
/// move it a step.
pub fn slider(
    ui: &mut Ui,
    accent: Accent,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fill: SliderFill,
) -> Response {
    let width = ui.available_width();
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 20.0), Sense::click_and_drag());
    let (low, high) = (*range.start(), *range.end());
    let left = rect.left() + 9.0;
    let right = rect.right() - 9.0;
    // A range of one value keeps the knob at the left end.
    let span = (high - low).max(f32::MIN_POSITIVE);
    let x_of = |v: f32| left + (v.clamp(low, high) - low) / span * (right - left);
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        let t = ((pointer.x - left) / (right - left)).clamp(0.0, 1.0);
        let new = ((low + t * (high - low)) / step).round() * step;
        if new != *value {
            *value = new;
            response.mark_changed();
        }
    }
    if response.has_focus() {
        // The arrows move the knob instead of the focus.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                EventFilter {
                    horizontal_arrows: true,
                    ..EventFilter::default()
                },
            );
        });
        let steps = ui.input(|input| {
            input.num_presses(Key::ArrowRight) as f32 - input.num_presses(Key::ArrowLeft) as f32
        });
        let new = ((*value + steps * step) / step).round() * step;
        let new = new.clamp(low, high);
        if steps != 0.0 && new != *value {
            *value = new;
            response.mark_changed();
        }
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let y = rect.center().y;
        painter.rect_filled(
            Rect::from_min_max(pos2(left, y - 1.0), pos2(right, y + 1.0)),
            CornerRadius::same(1),
            tone::TRACK,
        );
        let start = match fill {
            SliderFill::Start => left,
            SliderFill::From(mark) => {
                let x = x_of(mark as f32);
                painter.rect_filled(
                    Rect::from_min_max(pos2(x - 0.5, y - 5.0), pos2(x + 0.5, y + 5.0)),
                    CornerRadius::ZERO,
                    tone::MARK,
                );
                x
            }
        };
        let knob = x_of(*value);
        painter.rect_filled(
            Rect::from_min_max(
                pos2(start.min(knob), y - 1.0),
                pos2(start.max(knob), y + 1.0),
            ),
            CornerRadius::same(1),
            accent.color,
        );
        let color = if response.hovered() || response.dragged() {
            accent.hover
        } else {
            accent.color
        };
        painter.circle_filled(pos2(knob, y), 9.0, color);
        if response.has_focus() {
            painter.circle_stroke(pos2(knob, y), 11.0, Stroke::new(2.0, accent.color));
        }
    }
    response
}

/// Accent text for secondary actions, such as Reset and Copy path, with an
/// optional 16 px icon before it.
pub fn text_button(ui: &mut Ui, accent: Accent, label: &str, icon: Option<Icon>) -> Response {
    text_button_in_font(ui, accent, label, icon, theme::text(theme::BODY))
}

/// A [`text_button`] that stands out among others, such as the library's
/// Compare 27 sets.
pub fn strong_text_button(
    ui: &mut Ui,
    accent: Accent,
    label: &str,
    icon: Option<Icon>,
) -> Response {
    text_button_in_font(ui, accent, label, icon, theme::strong(theme::BODY))
}

fn text_button_in_font(
    ui: &mut Ui,
    accent: Accent,
    label: &str,
    icon: Option<Icon>,
    font: FontId,
) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, accent.color);
    let icon_width = if icon.is_some() { 24.0 } else { 0.0 };
    let size = vec2(icon_width + galley.size().x, galley.size().y.max(20.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let color = if response.hovered() {
        accent.hover
    } else {
        accent.color
    };
    if let Some(icon) = icon {
        icon.paint(
            ui,
            Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0)),
            color,
        );
    }
    ui.painter().galley(
        pos2(
            rect.left() + icon_width,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    focus_ring(ui, response.has_focus(), rect.expand(2.0), 4, accent);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A text button over `rect`, its label placed by `align` within 8 points
/// of padding at the sides: for buttons laid out by hand, such as About's.
pub fn text_button_in(
    ui: &mut Ui,
    accent: Accent,
    rect: Rect,
    id: egui::Id,
    label: &str,
    align: Align2,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let color = if response.hovered() {
        accent.hover
    } else {
        accent.color
    };
    ui.painter().text(
        align.pos_in_rect(&rect.shrink2(vec2(8.0, 0.0))),
        align,
        label,
        theme::text(theme::BODY),
        color,
    );
    focus_ring(ui, response.has_focus(), rect, 4, accent);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A solid button: the accent for a page's main action, the field tone for
/// others.
pub fn solid_button(ui: &mut Ui, accent: Accent, label: &str, icon: Icon, main: bool) -> Response {
    let text_color = if main { accent.on_accent } else { tone::TEXT };
    let font = if main {
        theme::strong(theme::BODY)
    } else {
        theme::text(theme::BODY)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color);
    let size = vec2(20.0 + 18.0 + 8.0 + galley.size().x + 20.0, 40.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = match (main, response.hovered()) {
        (true, false) => accent.color,
        (true, true) => accent.hover,
        (false, false) => tone::FIELD,
        (false, true) => tone::FIELD_HOVER,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    icon.paint(
        ui,
        Rect::from_center_size(pos2(rect.left() + 29.0, rect.center().y), Vec2::splat(18.0)),
        text_color,
    );
    ui.painter().galley(
        pos2(rect.left() + 46.0, rect.center().y - galley.size().y / 2.0),
        galley,
        text_color,
    );
    focus_ring(ui, response.has_focus(), rect, 4, accent);
    response
}

/// A rounded chip on the accent fill with an × after its text, such as the
/// exposure in the top bar: a click takes it away.
pub fn chip(ui: &mut Ui, accent: Accent, label: &str) -> Response {
    let font = theme::strong(theme::BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), accent.color);
    let size = vec2(galley.size().x + CHIP_AROUND, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() {
        accent.with_alpha(0.24)
    } else {
        accent.fill
    };
    ui.painter().rect_filled(rect, CornerRadius::same(14), fill);
    let line = baseline(&font, rect.center().y);
    let at = on_baseline(&galley, rect.left() + 12.0, line);
    ui.painter().galley(at, galley, accent.color);
    Icon::Close.paint(
        ui,
        Rect::from_center_size(
            pos2(rect.right() - 15.0, rect.center().y),
            Vec2::splat(14.0),
        ),
        accent.color,
    );
    focus_ring(ui, response.has_focus(), rect, 14, accent);
    response
}

/// The most [`chip`] takes for `label` with any digits in it.
pub fn chip_width(ui: &Ui, label: &str) -> f32 {
    number_width(ui, label, &theme::strong(theme::BODY)) + CHIP_AROUND
}

/// What a chip adds to its text's width: 12 points before it, and after it
/// a gap of 6, the 14 px × and 8.
const CHIP_AROUND: f32 = 12.0 + 6.0 + 14.0 + 8.0;

/// A small rounded label, such as Tagged or Assumed.
pub fn badge(ui: &mut Ui, label: &str, fill: Color32, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::strong(12.0), color);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 20.0, 22.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(11), fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// A thin vertical separator between groups in a bar.
pub fn bar_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 24.0), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        Stroke::new(1.0, tone::OUTLINE),
    );
}

/// How a row of tabs is laid out.
#[derive(Clone, Copy, Debug)]
pub struct TabStyle {
    pub height: f32,
    /// From the bar's left edge to the first tab.
    pub inset: f32,
    /// Between tabs.
    pub gap: f32,
    pub size: f32,
}

impl TabStyle {
    /// The details sidebar's.
    pub const DETAILS: Self = Self {
        height: 48.0,
        inset: 24.0,
        gap: 24.0,
        size: theme::BODY,
    };
    /// Settings' (since 2026-12-22), lined up with its page's column.
    pub const SETTINGS: Self = Self {
        height: 44.0,
        inset: 0.0,
        gap: 28.0,
        size: theme::HEADING,
    };
}

/// The details sidebar's tabs: text labels, the selected one white and
/// semibold with a 3 px accent underline. Returns the tab clicked.
pub fn tabs(ui: &mut Ui, accent: Accent, labels: &[&str], selected: usize) -> Option<usize> {
    tabs_styled(ui, accent, labels, &[], selected, TabStyle::DETAILS)
}

/// Tabs as [`tabs`], laid out by `style`, each with the tooltip in `hints`
/// at its place, if any.
pub fn tabs_styled(
    ui: &mut Ui,
    accent: Accent,
    labels: &[&str],
    hints: &[&str],
    selected: usize,
    style: TabStyle,
) -> Option<usize> {
    let mut clicked = None;
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), style.height), Sense::hover());
    let mut x = bar.left() + style.inset;
    for (index, label) in labels.iter().enumerate() {
        let on = index == selected;
        let (font, color) = if on {
            (theme::strong(style.size), tone::TEXT)
        } else {
            (theme::text(style.size), tone::MUTED)
        };
        let galley = ui
            .painter()
            .layout_no_wrap((*label).to_owned(), font, Color32::PLACEHOLDER);
        let rect = Rect::from_min_size(pos2(x, bar.top()), vec2(galley.size().x, style.height));
        let mut response = ui.interact(rect, ui.id().with(("tab", index)), Sense::click());
        if let Some(hint) = hints.get(index) {
            response = response.on_hover_text(*hint);
        }
        let color = if !on && response.hovered() {
            tone::TEXT
        } else {
            color
        };
        ui.painter().galley(
            pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if on {
            ui.painter().rect_filled(
                Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), rect.right_bottom()),
                CornerRadius::same(2),
                accent.color,
            );
        }
        let ring = Rect::from_center_size(rect.center(), vec2(rect.width() + 16.0, 32.0));
        focus_ring(ui, response.has_focus(), ring, 4, accent);
        if response.clicked() {
            clicked = Some(index);
        }
        x = rect.right() + style.gap;
    }
    ui.painter().hline(
        bar.x_range(),
        bar.bottom() - 0.5,
        Stroke::new(1.0, tone::LINE),
    );
    clicked
}

/// A label in a given font and color that never wraps.
pub fn label(ui: &mut Ui, text: impl Into<String>, font: egui::FontId, color: Color32) -> Response {
    ui.add(
        egui::Label::new(egui::RichText::new(text.into()).font(font).color(color))
            .wrap_mode(egui::TextWrapMode::Extend),
    )
}

/// Paint text at a point with an alignment, for tables.
pub fn paint_text(
    ui: &Ui,
    position: egui::Pos2,
    align: Align2,
    text: &str,
    font: egui::FontId,
    color: Color32,
) {
    ui.painter().text(position, align, text, font, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    const LABELS: [&str; 3] = ["Inspect", "Image", "Viewing"];

    fn input(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
            events,
            ..RawInput::default()
        }
    }

    fn button(at: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Run one frame of the tabs; returns the click and the Image tab's
    /// center.
    fn frame(ctx: &egui::Context, events: Vec<Event>) -> (Option<usize>, egui::Pos2) {
        let accent = Accent::from_rgb([0x00, 0x78, 0xd4]);
        let mut result = (None, pos2(0.0, 0.0));
        ctx.run_ui(input(events), |ui| {
            let inspect = ui
                .painter()
                .layout_no_wrap(LABELS[0].to_owned(), theme::strong(theme::BODY), tone::TEXT)
                .size()
                .x;
            let top = ui.max_rect().top();
            let left = ui.max_rect().left();
            let image_center = pos2(left + 24.0 + inspect + 24.0 + 10.0, top + 24.0);
            result = (tabs(ui, accent, &LABELS, 0), image_center);
        })
        // The frame's texture updates are not drawn; epaint checks they are
        // handled.
        .textures_delta
        .clear();
        result
    }

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        ctx
    }

    #[test]
    fn a_click_selects_a_tab() {
        let ctx = context();
        let (_, at) = frame(&ctx, Vec::new());
        frame(&ctx, vec![Event::PointerMoved(at)]);
        frame(&ctx, vec![button(at, true)]);
        let (clicked, _) = frame(&ctx, vec![button(at, false)]);
        assert_eq!(clicked, Some(1));
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn tab_and_enter_select_a_tab() {
        let ctx = context();
        frame(&ctx, Vec::new());
        frame(&ctx, vec![key(Key::Tab)]);
        frame(&ctx, vec![key(Key::Tab)]);
        let (clicked, _) = frame(&ctx, vec![key(Key::Enter)]);
        assert_eq!(clicked, Some(1));
    }

    /// Input that arrives between two frames, as from a fast click.
    #[test]
    fn a_click_within_one_frame_selects_a_tab() {
        let ctx = context();
        let (_, at) = frame(&ctx, Vec::new());
        let (clicked, _) = frame(
            &ctx,
            vec![Event::PointerMoved(at), button(at, true), button(at, false)],
        );
        assert_eq!(clicked, Some(1));
    }
}
