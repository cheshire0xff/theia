//! What the image and compare views' top bars share since 2026-12-22: the
//! zoom button and HDR | SDR (docs/design/README.md, Image View). Each is
//! as wide in every state, and says how wide before it is drawn, so a bar
//! can choose what fits the window and then hold still.

use egui::{Color32, FontId, Rect, Ui, pos2, vec2};
use theia_core::color::{Output, SdrHighlights};

use super::Frame;
use crate::theme::{self, Accent, tone};
use crate::viewport::{Area, MAX_SCALE, Viewport};
use crate::widgets::{self, Choice, OUTLINED_HEIGHT};

/// Between a control's edge and its text.
pub const PADDING: f32 = 12.0;
/// Between what a control shows, such as the dot and "HDR".
const INNER_GAP: f32 = 8.0;
/// The screen's dot in HDR | SDR.
const DOT: f32 = 8.0;

/// The zoom button's narrowest, with its percent and without.
const ZOOM_WIDE: f32 = 92.0;
const ZOOM_SHORT: f32 = 56.0;

/// The width of [`zoom_button`], which is the same at every zoom.
pub fn zoom_width(ui: &Ui, wide: bool) -> f32 {
    let word = |text| widgets::text_width(ui, text, &theme::text(theme::BODY));
    let number = |scale| widgets::number_width(ui, &percent(scale), &theme::numbers());
    // Fit never enlarges, so 100% is its most.
    let width = if wide {
        let fit = word("Fit") + INNER_GAP + number(1.0);
        (fit.max(number(MAX_SCALE)) + 2.0 * PADDING).max(ZOOM_WIDE)
    } else {
        let words = word("Fit").max(word("1:1")) + 2.0 * PADDING;
        words.max(number(MAX_SCALE) + PADDING).max(ZOOM_SHORT)
    };
    width.ceil()
}

fn percent(scale: f32) -> String {
    format!("{:.0}%", scale * 100.0)
}

/// The zoom button: "Fit", with the zoom in percent where `wide` leaves
/// room for it, "1:1", or at any other zoom its percent. A click does what a
/// double-click on `what`, the image, does: from Fit to 1:1, and from any
/// other zoom to Fit. `placed` is the image's area and size, once known.
pub fn zoom_button(
    ui: &mut Ui,
    accent: Accent,
    viewport: &mut Viewport,
    placed: Option<(Area, [u32; 2])>,
    wide: bool,
    what: &str,
) {
    let scale = match (&*viewport, placed) {
        (Viewport::Zoomed { scale, .. }, _) => Some(*scale),
        (Viewport::Fit, Some((area, size))) => Some(Viewport::fit_scale(area, size)),
        (Viewport::Fit, None) => None,
    };
    let percent = scale.map(percent);
    let (word, number) = if viewport.is_fit() {
        (Some("Fit"), percent.as_deref().filter(|_| wide))
    } else if scale == Some(1.0) {
        (Some("1:1"), None)
    } else {
        (None, percent.as_deref())
    };
    let size = vec2(zoom_width(ui, wide), OUTLINED_HEIGHT);
    let response = widgets::outlined_button(ui, accent, size, false, true, |ui, rect, color| {
        let words = word.map(|word| (word, theme::text(theme::BODY), color));
        // The number is muted beside a word, and the main text without one.
        let number_color = if word.is_some() { tone::MUTED } else { color };
        let number = number.map(|number| (number, theme::numbers(), number_color));
        paint_row(ui, rect, words.into_iter().chain(number));
    });
    let zoom = percent.map_or(String::new(), |percent| format!("Zoom {percent}. "));
    let hint =
        format!("{zoom}Fit (F) or 1:1 (1): a click switches, as a double-click on {what} does");
    if response.on_hover_text(hint).clicked() {
        if !viewport.is_fit() {
            *viewport = Viewport::Fit;
        } else if let Some((area, size)) = placed {
            viewport.zoom_to(1.0, area.center(), area, size);
        }
    }
}

/// Texts side by side in the middle of `rect`, on the first one's baseline.
pub fn paint_row<'a>(ui: &Ui, rect: Rect, texts: impl Iterator<Item = (&'a str, FontId, Color32)>) {
    let mut line = None;
    let galleys: Vec<_> = texts
        .map(|(text, font, color)| {
            line.get_or_insert(widgets::baseline(&font, rect.center().y));
            let galley = ui
                .painter()
                .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
            (galley, color)
        })
        .collect();
    let line = line.unwrap_or_default();
    let gaps = INNER_GAP * galleys.len().saturating_sub(1) as f32;
    let width = galleys
        .iter()
        .map(|(galley, _)| galley.size().x)
        .sum::<f32>()
        + gaps;
    let mut left = rect.center().x - width / 2.0;
    for (galley, color) in galleys {
        let width = galley.size().x;
        let at = widgets::on_baseline(&galley, left, line);
        ui.painter().galley(at, galley, color);
        left += width + INNER_GAP;
    }
}

/// How much of HDR | SDR a bar has room for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitchSize {
    /// Both halves, and "SDR, clipped" while Highlights in SDR is Clip.
    Full,
    /// Both halves. The tooltips say how highlights show.
    Short,
    /// One button that says what shows.
    OneButton,
}

/// The width of [`output_switch`], with `clipped` for Highlights in SDR set
/// to Clip. It is the same with either half lit and on either screen.
pub fn switch_width(ui: &Ui, size: SwitchSize, clipped: bool) -> f32 {
    if size == SwitchSize::OneButton {
        return with_dot(ui, "HDR").max(with_dot(ui, "SDR"));
    }
    widgets::joined_width(&halves(ui, size, clipped))
}

/// The halves' widths, each with its text in bold, as it is while lit.
fn halves(ui: &Ui, size: SwitchSize, clipped: bool) -> [f32; 2] {
    let sdr = widgets::text_width(ui, sdr_label(size, clipped), &theme::strong(theme::BODY));
    [with_dot(ui, "HDR"), (sdr + 2.0 * PADDING).ceil()]
}

/// The width of a button with the screen's dot before `label` in bold.
fn with_dot(ui: &Ui, label: &str) -> f32 {
    let text = widgets::text_width(ui, label, &theme::strong(theme::BODY));
    (2.0 * PADDING + DOT + INNER_GAP + text).ceil()
}

fn sdr_label(size: SwitchSize, clipped: bool) -> &'static str {
    if size == SwitchSize::Full && clipped {
        "SDR, clipped"
    } else {
        "SDR"
    }
}

/// HDR | SDR (S): what shows, HDR or SDR preview, and the screen's dot,
/// green in HDR (FR-3.2, FR-3.5). A click on a half picks it. On an SDR
/// screen it stays, with SDR lit, so the bar holds still when the window
/// moves between screens; there is nothing to switch, so it can't be
/// pressed. `it` is what the preview shows: "it", or "them" in compare.
pub fn output_switch(ui: &mut Ui, frame: &mut Frame<'_>, size: SwitchSize, it: &str) {
    let accent = frame.accent;
    let hdr_screen = frame.output == Output::ScRgb;
    let viewing = &mut frame.session.viewing;
    let previewing = hdr_screen && viewing.sdr_preview;
    let clipped = viewing.sdr_highlights == SdrHighlights::Clip;
    let look = if clipped { "clipped" } else { "tone curve" };
    let white = format!("SDR white {:.0} nits", viewing.sdr_white_nits);
    let dot = if hdr_screen { tone::OK } else { tone::MARK };
    let sdr_screen = format!("SDR output, {look}. Shift+S switches. {white}");

    if size == SwitchSize::OneButton {
        let in_sdr = previewing || !hdr_screen;
        let label = if in_sdr { "SDR" } else { "HDR" };
        let hint = if hdr_screen {
            let state = if previewing { "on" } else { "off" };
            format!("HDR output. SDR preview (S), {look}, is {state}. Shift+S switches")
        } else {
            sdr_screen
        };
        let size = vec2(switch_width(ui, size, clipped), OUTLINED_HEIGHT);
        let response = widgets::outlined_button(
            ui,
            accent,
            size,
            previewing,
            hdr_screen,
            |ui, rect, color| {
                paint_with_dot(ui, rect, dot, label, previewing, color);
            },
        );
        if response.on_hover_text(hint).clicked() {
            viewing.sdr_preview = !viewing.sdr_preview;
        }
        return;
    }

    let (hdr_hint, sdr_hint) = if hdr_screen {
        (
            format!("HDR, as captured. HDR output, {white} (S)"),
            format!("SDR preview (S), {look}: as an SDR screen would show {it}. Shift+S switches"),
        )
    } else {
        (
            "This screen is in SDR, so there is no HDR to switch to".to_owned(),
            sdr_screen,
        )
    };
    let [hdr_width, sdr_width] = halves(ui, size, clipped);
    let choices = [
        Choice {
            width: hdr_width,
            tooltip: &hdr_hint,
            usable: hdr_screen,
        },
        Choice {
            width: sdr_width,
            tooltip: &sdr_hint,
            usable: hdr_screen,
        },
    ];
    let lit = usize::from(previewing || !hdr_screen);
    let paint = |ui: &Ui, half: usize, rect: Rect, color: Color32| {
        if half == 0 {
            paint_with_dot(ui, rect, dot, "HDR", lit == 0, color);
        } else {
            let font = weight(lit == 1);
            paint_row(
                ui,
                rect,
                std::iter::once((sdr_label(size, clipped), font, color)),
            );
        }
    };
    let picked = widgets::joined(ui, accent, OUTLINED_HEIGHT, &choices, Some(lit), paint);
    if let Some(half) = picked {
        viewing.sdr_preview = half == 1;
    }
}

/// The screen's dot, then `label`, from the left edge of `rect`.
fn paint_with_dot(ui: &Ui, rect: Rect, dot: Color32, label: &str, lit: bool, color: Color32) {
    let middle = rect.center().y;
    let left = rect.left() + PADDING;
    let painter = ui.painter();
    painter.circle_filled(pos2(left + DOT / 2.0, middle), DOT / 2.0, dot);
    let font = weight(lit);
    let line = widgets::baseline(&font, middle);
    let galley = painter.layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let at = widgets::on_baseline(&galley, left + DOT + INNER_GAP, line);
    painter.galley(at, galley, color);
}

/// Bold for what is lit.
pub fn weight(lit: bool) -> FontId {
    if lit {
        theme::strong(theme::BODY)
    } else {
        theme::text(theme::BODY)
    }
}

/// S: SDR preview on or off. On an SDR screen there is nothing to switch,
/// as HDR | SDR shows, so it does nothing.
pub fn toggle_preview(frame: &mut Frame<'_>) {
    if frame.output == Output::ScRgb {
        let viewing = &mut frame.session.viewing;
        viewing.sdr_preview = !viewing.sdr_preview;
    }
}
