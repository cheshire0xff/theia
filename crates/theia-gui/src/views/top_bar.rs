//! The top bar of every view (docs/design/README.md, Top Bar): the
//! Library, Image and Compare tabs from its left edge, then what the view
//! shows, and the view's controls, the output and Settings' gear at its
//! right end.

use egui::{
    Color32, CornerRadius, CursorIcon, Frame as Panel, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2,
    vec2,
};
use theia_core::color::Output;

use super::{Frame, go_to};
use crate::icons::Icon;
use crate::session::{Missing, Page};
use crate::theme::{self, Accent, tone};
use crate::widgets;

pub const HEIGHT: f32 = 56.0;
/// Below this width, in points, the tabs show only their icons and the
/// output only its dot.
pub const NARROW: f32 = 900.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tab {
    Library,
    Image,
    Compare,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Library, Self::Image, Self::Compare];

    fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Image => "Image",
            Self::Compare => "Compare",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Library => Icon::Library,
            Self::Image => Icon::OpenImage,
            Self::Compare => Icon::Compare,
        }
    }
}

/// The Compare tab: the comparison's image count, for its badge, and why
/// a click would not open the compare view. It is faint when a click
/// would do nothing, such as in the library's Home, which has no images.
#[derive(Clone, Copy, Debug)]
pub struct Compare {
    pub marks: usize,
    pub missing: Option<Missing>,
}

/// What the tabs show this frame.
struct Tabs {
    /// None in Settings, which is no tab's.
    current: Option<Tab>,
    accent: Accent,
    /// Whether an image has been opened: Image is faint until then.
    image_open: bool,
    compare: Compare,
}

impl Tabs {
    fn usable(&self, tab: Tab) -> bool {
        match tab {
            Tab::Library => true,
            Tab::Image => self.image_open,
            Tab::Compare => self.compare.missing.is_none(),
        }
    }

    fn hint(&self, tab: Tab) -> &'static str {
        let marks = self.compare.marks;
        match (tab, self.usable(tab)) {
            (Tab::Library, _) => "Library: the folders and their images",
            (Tab::Image, true) => "Image: the one you were viewing",
            (Tab::Image, false) => "Image: open one first",
            (Tab::Compare, true) if marks >= 2 => "Compare the marked images (C)",
            (Tab::Compare, true) => "Compare with its other format or the next image (C)",
            (Tab::Compare, false) => match self.compare.missing {
                Some(Missing::Image) if self.current != Some(Tab::Library) => {
                    "Compare: open an image first"
                }
                Some(Missing::Image) if marks == 1 => {
                    "Compare: select an image in a folder to compare with the marked one"
                }
                Some(Missing::Image) => "Compare: select an image in a folder, or mark two (M)",
                _ => "Compare: there is no other image to compare with",
            },
        }
    }

    /// Each tab, full height, the current one white and semibold over a
    /// 3 px accent underline. Returns the tab clicked.
    fn show(&self, ui: &mut Ui, narrow: bool) -> Option<Tab> {
        let mut clicked = None;
        let height = ui.available_height();
        let pad = if narrow { 12.0 } else { 16.0 };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for tab in Tab::ALL {
                let on = Some(tab) == self.current;
                let usable = self.usable(tab);
                let font = if on {
                    theme::strong(15.0)
                } else {
                    theme::text(15.0)
                };
                let galley = (!narrow).then(|| {
                    ui.painter()
                        .layout_no_wrap(tab.label().to_owned(), font, Color32::PLACEHOLDER)
                });
                let badge = (tab == Tab::Compare && self.compare.marks > 0).then(|| {
                    ui.painter().layout_no_wrap(
                        self.compare.marks.to_string(),
                        theme::strong(12.0),
                        tone::PAGE,
                    )
                });
                let content = galley.as_ref().map_or(20.0, |galley| galley.size().x);
                let badge_width = badge
                    .as_ref()
                    .map_or(0.0, |badge| 8.0 + (badge.size().x + 12.0).max(20.0));
                let size = vec2(pad + content + badge_width + pad, height);
                let sense = if usable && !on {
                    Sense::click()
                } else {
                    Sense::hover()
                };
                let (rect, response) = ui.allocate_exact_size(size, sense);
                let color = if on {
                    tone::TEXT
                } else if !usable {
                    tone::MARK
                } else if response.hovered() {
                    tone::TEXT
                } else {
                    tone::MUTED
                };
                let left = rect.left() + pad;
                match galley {
                    Some(galley) => ui.painter().galley(
                        pos2(left, rect.center().y - galley.size().y / 2.0),
                        galley,
                        color,
                    ),
                    None => tab.icon().paint(
                        ui,
                        Rect::from_center_size(
                            pos2(left + 10.0, rect.center().y),
                            Vec2::splat(20.0),
                        ),
                        color,
                    ),
                }
                if let Some(badge) = badge {
                    let width = (badge.size().x + 12.0).max(20.0);
                    let pill = Rect::from_min_size(
                        pos2(left + content + 8.0, rect.center().y - 10.0),
                        vec2(width, 20.0),
                    );
                    let fill = if usable {
                        self.accent.color
                    } else {
                        tone::MARK
                    };
                    ui.painter().rect_filled(pill, CornerRadius::same(10), fill);
                    ui.painter()
                        .galley(pill.center() - badge.size() / 2.0, badge, tone::PAGE);
                }
                if on {
                    ui.painter().rect_filled(
                        Rect::from_min_max(
                            pos2(rect.left(), rect.bottom() - 3.0),
                            rect.right_bottom(),
                        ),
                        CornerRadius::same(2),
                        self.accent.color,
                    );
                }
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        rect.shrink2(vec2(4.0, 10.0)),
                        CornerRadius::same(4),
                        Stroke::new(2.0, self.accent.color),
                        egui::StrokeKind::Outside,
                    );
                }
                let response = response.on_hover_text(self.hint(tab));
                let response = if usable && !on {
                    response.on_hover_cursor(CursorIcon::PointingHand)
                } else {
                    response
                };
                if response.clicked() {
                    clicked = Some(tab);
                }
            }
        });
        clicked
    }
}

/// The 56 px top bar on the page tone. Go to folder follows the tabs: its
/// field in the library, its icon elsewhere. `left` adds what follows,
/// left to right; `right` adds the view's controls right to left, before
/// the output and the gear. `current` is None in Settings, which has no
/// controls of its own. `compare` is the Compare tab's state, and `line`
/// draws a line under the bar, as in the library.
pub fn show<L>(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    current: Option<Tab>,
    compare: Compare,
    line: bool,
    left: impl FnOnce(&mut Ui, bool) -> L,
    right: impl FnOnce(&mut Ui, &mut Frame<'_>, bool),
) -> L {
    let accent = frame.accent;
    // Out of the library while the bar's two sides both want the frame.
    let mut go_to = std::mem::take(&mut frame.library.go_to);
    let tabs = Tabs {
        current,
        accent: frame.accent,
        image_open: frame.session.current().is_some(),
        compare,
    };
    let output = frame.output;
    let sdr_white = frame.session.viewing.sdr_white_nits;
    let (clicked, left) = egui::Panel::top("top_bar")
        .exact_size(HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(Panel::NONE.fill(tone::PAGE).inner_margin(Margin {
            left: 8,
            right: 12,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            if line {
                let bar = ui.max_rect();
                ui.painter().hline(
                    (bar.left() - 8.0)..=(bar.right() + 12.0),
                    bar.bottom() - 0.5,
                    Stroke::new(1.0, tone::LINE),
                );
            }
            let narrow = ui.available_width() < NARROW;
            // The bar's full height: the tabs reach its bottom line and the
            // rest is centered in it. Sides alone is one control tall.
            let height = ui.available_height();
            let ((clicked, left), ()) = egui::Sides::new()
                .height(height)
                .shrink_left()
                .truncate()
                .show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let clicked = tabs.show(ui, narrow);
                        if current == Some(Tab::Library) {
                            go_to::field(ui, accent, &mut go_to);
                        } else {
                            go_to::icon(ui, accent, &mut go_to);
                        }
                        (clicked, left(ui, narrow))
                    },
                    |ui| {
                        // Laid out right to left.
                        ui.spacing_mut().item_spacing.x = 8.0;
                        settings_button(ui, frame);
                        output_status(ui, output, sdr_white, narrow);
                        if current.is_some() {
                            widgets::bar_separator(ui);
                        }
                        right(ui, frame, narrow);
                    },
                );
            (clicked, left)
        })
        .inner;
    frame.library.go_to = go_to;
    match clicked {
        Some(Tab::Library) => frame.session.page = Page::Library,
        Some(Tab::Image) => frame.session.page = Page::Image,
        Some(Tab::Compare) => {
            if compare.marks >= 2 {
                frame.session.show_compare();
            } else if current == Some(Tab::Library) {
                super::library::compare(frame);
            } else {
                frame.session.start_comparing();
            }
        }
        None => {}
    }
    left
}

/// Settings' gear, lit while Settings shows; then it goes back.
fn settings_button(ui: &mut Ui, frame: &mut Frame<'_>) {
    let shown = frame.session.page == Page::Settings;
    let tooltip = if shown {
        "Close settings, back to where you were (Esc)"
    } else {
        "Settings"
    };
    if widgets::icon_button(ui, frame.accent, Icon::Options, tooltip, shown).clicked() {
        if shown {
            frame.session.leave_settings();
        } else {
            frame.session.open_settings();
        }
    }
}

/// "● HDR" or "● SDR": what the window outputs (FR-3.2), with SDR white in
/// its tooltip. Laid out right to left; narrow, only the dot.
fn output_status(ui: &mut Ui, output: Output, sdr_white: f32, narrow: bool) {
    let (color, label, mode) = match output {
        Output::ScRgb => (tone::OK, "HDR", "HDR output"),
        Output::Sdr => (tone::MARK, "SDR", "SDR output"),
    };
    let tooltip = format!("{mode} · SDR white {sdr_white:.0} nits");
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if !narrow {
            widgets::label(ui, label, theme::text(theme::BODY), tone::MUTED)
                .on_hover_text(&tooltip);
        }
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, color);
        response.on_hover_text(&tooltip);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A faint Compare says what is missing, never what is already there.
    #[test]
    fn faint_compare_says_what_is_missing() {
        let hint = |current, marks, missing| {
            Tabs {
                current: Some(current),
                accent: Accent::from_rgb([0x00, 0x78, 0xd4]),
                image_open: true,
                compare: Compare { marks, missing },
            }
            .hint(Tab::Compare)
        };
        assert_eq!(
            hint(Tab::Library, 0, Some(Missing::Image)),
            "Compare: select an image in a folder, or mark two (M)"
        );
        assert_eq!(
            hint(Tab::Library, 1, Some(Missing::Image)),
            "Compare: select an image in a folder to compare with the marked one"
        );
        // A focused image alone in its folder: selecting it again won't help.
        for (current, marks) in [(Tab::Library, 0), (Tab::Library, 1), (Tab::Image, 0)] {
            assert_eq!(
                hint(current, marks, Some(Missing::Partner)),
                "Compare: there is no other image to compare with"
            );
        }
        assert_eq!(hint(Tab::Library, 2, None), "Compare the marked images (C)");
    }
}
