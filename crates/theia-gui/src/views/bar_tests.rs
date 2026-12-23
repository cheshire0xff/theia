//! The image and compare views' top bars at every width and in every state
//! (docs/design/README.md, decision 11), with the fonts of both systems:
//! nothing overlaps, the file name keeps its room, and nothing but the
//! window's width moves a control.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use egui::{Event, Key, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use theia_codecs::{DecodedImage, Samples, SourceFormat, SourceInfo};
use theia_core::color::{ColorDescription, ColorOrigin, Output, SdrHighlights, Viewing};

use super::{Compared, Current, Frame, Stats, top_bar};
use crate::compare::Layout;
use crate::library::Library;
use crate::loader::LoadedImage;
use crate::session::{Page, Session};
use crate::theme::{self, Accent};
use crate::viewport::Viewport;

/// The bar's margins, left and right.
const LEFT: f32 = 8.0;
const RIGHT: f32 = 12.0;
/// Less than this is rounding.
const NEAR: f32 = 0.05;

/// What a frame drew in the bar.
#[derive(Clone, Debug)]
struct Drawn {
    /// The view's controls, from the gear to the left.
    controls: Vec<Rect>,
    /// Go to folder's icon, which the view's own text follows.
    go_to: Rect,
    /// All of its widgets, and its texts.
    parts: Vec<Rect>,
    texts: Vec<(String, Rect)>,
    /// How far down each text's baseline is.
    baselines: Vec<(String, f32)>,
}

impl Drawn {
    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(shown, _)| shown == text)
    }

    /// A text's baseline, on the pixel it is drawn at.
    fn baseline(&self, text: &str) -> f32 {
        let found = self.baselines.iter().find(|(shown, _)| shown == text);
        found
            .unwrap_or_else(|| panic!("no {text}: {self:?}"))
            .1
            .round()
    }

    fn shows_part(&self, text: &str) -> bool {
        self.texts.iter().any(|(shown, _)| shown.contains(text))
    }

    /// Between Go to folder and the controls, less the gaps.
    fn room(&self) -> f32 {
        let controls = self.controls.last().expect("the controls").left();
        controls - self.go_to.right() - 2.0 * top_bar::GAP
    }

    /// Nothing leaves the bar, and no two parts overlap.
    fn check(&self, width: f32, state: &str) {
        let texts = self.texts.iter().map(|(_, rect)| rect);
        let parts: Vec<&Rect> = self.parts.iter().chain(texts).collect();
        for part in &parts {
            assert!(
                part.left() >= LEFT - NEAR && part.right() <= width - RIGHT + NEAR,
                "{part:?} leaves the bar at {width}, {state}: {:?}",
                self.texts
            );
        }
        for (index, a) in parts.iter().enumerate() {
            for b in &parts[index + 1..] {
                let overlap = a.intersect(**b);
                let inside = a.expand(NEAR).contains_rect(**b) || b.expand(NEAR).contains_rect(**a);
                assert!(
                    inside || overlap.width() <= NEAR || overlap.height() <= NEAR,
                    "{a:?} covers {b:?} at {width}, {state}: {:?}",
                    self.texts
                );
            }
        }
    }
}

/// The views in a window, a frame at a time.
struct Window {
    ctx: egui::Context,
    session: Session,
    library: Library,
    images: Vec<LoadedImage>,
    width: f32,
    output: Output,
    loaded: bool,
}

/// An image without its pixels, which the bar never reads.
fn image(path: PathBuf) -> LoadedImage {
    LoadedImage {
        image: Arc::new(DecodedImage {
            path,
            width: 3840,
            height: 2160,
            samples: Samples::U8(Vec::new()),
            color: ColorDescription::srgb(ColorOrigin::FormatDefault),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::JpegXr, 16),
        }),
        file_bytes: 0,
        decode_time: Duration::ZERO,
    }
}

impl Window {
    /// The image view, in a folder of `images`, with its strip folded, so
    /// the bar has the pager.
    fn image_view(images: usize, inter: bool) -> Self {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        theme::install(&ctx, Accent::from_rgb([0x40, 0xac, 0xff]));
        if inter {
            theme::use_inter(&ctx);
        }
        let mut session = Session::new(Viewing::default());
        session.files = (0..images)
            .map(|index| {
                let name = format!("Cyberpunk 2077 Screenshot 2026.12.18 - 20.56.{index:04}.jxr");
                PathBuf::from("Captures").join(name)
            })
            .collect();
        session.page = Page::Image;
        let images = vec![image(session.files[0].clone())];
        let library = Library {
            strip_open: false,
            compare_strip_open: false,
            ..Library::default()
        };
        Self {
            ctx,
            session,
            library,
            images,
            width: 1440.0,
            output: Output::ScRgb,
            loaded: true,
        }
    }

    /// The image view with its strip open or folded.
    fn image_view_with(strip_open: bool, inter: bool) -> Self {
        let mut window = Self::image_view(312, inter);
        window.library.strip_open = strip_open;
        window
    }

    /// Whether the strip of the view on show is open.
    fn strip_open(&self) -> bool {
        match self.session.page {
            Page::Compare => self.library.compare_strip_open,
            _ => self.library.strip_open,
        }
    }

    /// The compare view, with this many images and candidates, and its strip
    /// folded, so the bar has the count and the layouts.
    fn compare_view(images: usize, candidates: usize, inter: bool) -> Self {
        let mut window = Self::image_view(images, inter);
        let files = window.session.files.clone();
        for file in &files {
            window.session.toggle_mark_of(file);
        }
        assert!(window.session.start_comparing());
        let comparison = window.session.comparison.as_mut().expect("a comparison");
        for (index, entry) in comparison.images.iter_mut().enumerate() {
            entry.candidate = index < candidates;
        }
        window.images = files.into_iter().map(image).collect();
        window
    }

    fn frame(&mut self, events: Vec<Event>) -> Drawn {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(self.width, 700.0))),
            events,
            ..RawInput::default()
        };
        let Self {
            session,
            library,
            images,
            output,
            loaded,
            ..
        } = self;
        let current = |image| {
            if *loaded {
                Current::Ready(image)
            } else {
                Current::Loading
            }
        };
        let thumbs = HashMap::new();
        let mut drawn = self.ctx.run_ui(input, |ui| {
            let compared = images.iter().map(|image| {
                let shown = Compared {
                    current: current(image),
                    stats: Stats::Measuring,
                };
                (image.image.path.clone(), shown)
            });
            let mut frame = Frame {
                compared: compared.collect(),
                current: current(&images[0]),
                output: *output,
                ..Frame::test(&mut *session, library, &thumbs)
            };
            super::show(ui, &mut frame);
        });
        // The frame's texture updates are not drawn; epaint checks they are
        // handled.
        drawn.textures_delta.clear();
        // Not the bar itself, which is as wide as the window.
        let widths = 1.0..self.width;
        let in_bar =
            |rect: &Rect| rect.bottom() <= top_bar::HEIGHT && widths.contains(&rect.width());
        let (texts, baselines) = drawn
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(shape) => {
                    let rect = Rect::from_min_size(shape.pos, shape.galley.size());
                    // As it reads on screen: a name cut short ends in "…".
                    let rows = shape.galley.rows.iter().map(|row| row.text());
                    let text = rows.collect::<String>();
                    let row = shape.galley.rows.first()?;
                    let baseline = shape.pos.y + row.pos.y + row.glyphs.first()?.pos.y;
                    in_bar(&rect).then(|| ((text.clone(), rect), (text, baseline)))
                }
                _ => None,
            })
            .unzip();
        // egui keeps a finished frame's widgets in `prev_pass`. These are the
        // bar's in the order they were added, the right side first, without
        // the ones that only hold others.
        let widgets: Vec<(Rect, bool)> = self.ctx.viewport(|viewport| {
            let widgets = &viewport.prev_pass.widgets;
            widgets
                .layers()
                .flat_map(|(_, widgets)| widgets)
                .map(|widget| (widget.rect, widget.sense.senses_click()))
                .filter(|(rect, _)| in_bar(rect))
                .collect()
        });
        let holds_another = |rect: &Rect| {
            let inside = |other: &Rect| rect.contains_rect(*other) && rect.area() > other.area();
            widgets.iter().any(|(other, _)| inside(other))
        };
        let parts: Vec<Rect> = widgets
            .iter()
            .filter(|(rect, clicks)| *clicks || !holds_another(rect))
            .map(|(rect, _)| *rect)
            .collect();
        let tabs = parts
            .iter()
            .position(|rect| rect.left() == LEFT)
            .expect("the tabs");
        Drawn {
            controls: parts[..tabs].to_vec(),
            go_to: parts[tabs + 3],
            parts,
            texts,
            baselines,
        }
    }

    fn at(&mut self, width: f32) -> Drawn {
        self.width = width;
        self.frame(Vec::new())
    }

    fn press(&mut self, key: Key) -> Drawn {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }])
    }

    /// Click the middle of a text the bar drew last.
    fn click(&mut self, text: &str) -> Drawn {
        let drawn = self.frame(Vec::new());
        let at = drawn
            .texts
            .iter()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("“{text}” is in the bar: {:?}", drawn.texts))
            .1;
        self.click_on(at)
    }

    fn click_on(&mut self, control: Rect) -> Drawn {
        let at = control.center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![Event::PointerGone])
    }

    fn viewing(&mut self) -> &mut Viewing {
        &mut self.session.viewing
    }
}

/// Something that must not move the bar's controls.
type Change = (&'static str, fn(&mut Window));

fn sdr_screen(window: &mut Window) {
    window.output = Output::Sdr;
}

fn preview(window: &mut Window) {
    window.viewing().sdr_preview = true;
}

fn loading(window: &mut Window) {
    window.loaded = false;
}

/// The bar at every width, in every state: `new` makes the window, and
/// `changes` each go from there. `check` looks at each bar too. Returns the
/// plain state's bars.
fn sweep(
    new: impl Fn() -> Window,
    changes: &[Change],
    check: impl Fn(&Window, &Drawn, &str),
) -> Vec<(f32, Drawn)> {
    // Each state twice: with the tone curve, then clipped.
    let mut windows: Vec<(String, Window)> = Vec::new();
    let plain: Change = ("plain", |_| ());
    for clipped in [false, true] {
        for (name, change) in std::iter::once(&plain).chain(changes) {
            let mut window = new();
            if clipped {
                window.viewing().sdr_highlights = SdrHighlights::Clip;
            }
            change(&mut window);
            windows.push((format!("{name}, clipped: {clipped}"), window));
        }
    }
    let half = windows.len() / 2;
    // Coarser where everything has fit for long.
    let widths = (720..1360).step_by(4).chain((1360..=1920).step_by(40));
    let mut plain_bars = Vec::new();
    for width in widths.map(|width| width as f32) {
        let drawn: Vec<Drawn> = windows
            .iter_mut()
            .map(|(_, window)| window.at(width))
            .collect();
        // Where the word "clipped" shows, Shift+S does move them.
        let words = drawn[half].shows("SDR, clipped");
        // The gear, ⋯ and Mark or Details, the zoom button and HDR | SDR, at
        // the least, and the pager or the layouts unless the strip has them.
        let least = if windows[0].1.strip_open() { 5 } else { 7 };
        assert!(drawn[0].controls.len() >= least, "{:?}", drawn[0]);
        for (index, ((state, window), bar)) in windows.iter().zip(&drawn).enumerate() {
            bar.check(width, state);
            check(window, bar, state);
            let like = &drawn[if words && index >= half { half } else { 0 }];
            let chips = usize::from(bar.shows_part(" EV"));
            assert_eq!(
                bar.controls.len(),
                like.controls.len() + chips,
                "the same controls at {width}, {state}: {:?}",
                bar.texts
            );
            for (now, before) in bar.controls.iter().zip(&like.controls) {
                assert!(
                    (now.left() - before.left()).abs() < NEAR
                        && (now.right() - before.right()).abs() < NEAR,
                    "{before:?} moved to {now:?} at {width}, {state}: {:?}",
                    bar.texts
                );
            }
        }
        plain_bars.push((width, drawn.into_iter().next().expect("the plain state")));
    }
    plain_bars
}

/// How much of the bar shows, from most to least.
fn pieces(bar: &Drawn) -> [bool; 3] {
    [
        bar.shows_part("%"),
        bar.shows_part(" of 312") || bar.shows_part(" images"),
        // Both halves of HDR | SDR.
        bar.shows("HDR") && bar.shows_part("SDR"),
    ]
}

#[test]
fn the_image_bar_holds_still() {
    image_bar_holds_still(false);
}

#[test]
fn the_image_bar_holds_still_over_the_open_strip() {
    image_bar_holds_still(true);
}

fn image_bar_holds_still(strip_open: bool) {
    let changes: &[Change] = &[
        ("an SDR screen", sdr_screen),
        ("SDR preview", preview),
        ("loading", loading),
        ("+0.5 EV", |window| window.viewing().exposure_stops = 0.5),
        ("−4 EV", |window| window.viewing().exposure_stops = -4.0),
        ("image 10", |window| window.session.index = 9),
        ("the last image", |window| window.session.index = 311),
        ("marked", |window| {
            window.session.toggle_mark();
        }),
        ("eight others marked", |window| {
            let files = window.session.files.clone();
            for file in &files[1..9] {
                window.session.toggle_mark_of(file);
            }
        }),
        ("1:1", |window| window.session.viewport = zoomed(1.0)),
        ("3200%", |window| window.session.viewport = zoomed(32.0)),
        ("all of it", |window| {
            preview(window);
            window.viewing().exposure_stops = 1.4;
            window.session.index = 199;
            window.session.toggle_mark();
            window.session.viewport = zoomed(0.255);
        }),
    ];
    let check = |window: &Window, bar: &Drawn, state: &str| {
        let width = window.width;
        let room = bar.room();
        assert!(room >= 100.0, "{room} for the name at {width}, {state}");
        // Only one button in place of HDR | SDR leaves an exposure out.
        let exposed = window.session.viewing.exposure_stops != 0.0;
        assert!(
            !exposed || bar.shows_part(" EV") || !pieces(bar)[2],
            "no chip at {width}, {state}: {:?}",
            bar.texts
        );
        // The summary is for wider windows.
        assert!(width >= 930.0 || !bar.shows_part("3840"), "{:?}", bar.texts);
        clear_of_the_line(width, bar, state);
    };
    for inter in [false, true] {
        let state = format!("strip open: {strip_open}, Inter: {inter}");
        let new = || Window::image_view_with(strip_open, inter);
        let bars = sweep(new, changes, check);
        // A wide window shows it all, and a new window at 125% has the
        // whole switch. The open strip has the image's place.
        let at = |wanted| &bars.iter().find(|(width, _)| *width >= wanted).unwrap().1;
        assert_eq!(pieces(at(1440.0)), [true, !strip_open, true], "{state}");
        assert!(pieces(at(1152.0))[2], "{state}");
        // Nothing comes back as the window narrows, but for the switch,
        // where the tabs become icons.
        for pair in bars.windows(2) {
            let [narrower, wider] = pair else { continue };
            for (piece, name) in ["percent", "place", "switch"].iter().enumerate() {
                let (before, after) = (pieces(&wider.1)[piece], pieces(&narrower.1)[piece]);
                let tabs_change = narrower.0 < 930.0 && wider.0 >= 930.0;
                assert!(
                    before || !after || tabs_change,
                    "{name} came back at {}, {state}",
                    narrower.0
                );
            }
        }
    }
}

/// Only the tabs reach the bar's lower edge, where the strip's folded line
/// takes the pointer, and it starts after them.
fn clear_of_the_line(width: f32, bar: &Drawn, state: &str) {
    let line = if width < 930.0 { 184.0 } else { 296.0 };
    for part in &bar.parts {
        assert!(
            part.bottom() <= 48.0 || part.right() <= line,
            "{part:?} is under the strip's line at {width}, {state}"
        );
    }
}

/// Opening the strip takes the pager, or Compare's count, layouts and
/// Difference, out of the bar and gives their room to the rest. Where the
/// bar had room for everything, nothing else moves.
#[test]
fn an_open_strip_only_gives_the_bar_room() {
    let compare = |open: bool, inter: bool| {
        let mut window = Window::compare_view(8, 4, inter);
        window.library.compare_strip_open = open;
        window
    };
    type New = fn(bool, bool) -> Window;
    let views: [(New, f32); 2] = [(Window::image_view_with, 1280.0), (compare, 1168.0)];
    for ((new, everything), inter) in views.into_iter().flat_map(|view| {
        // With both fonts.
        [(view, false), (view, true)]
    }) {
        let mut views = [false, true].map(|open| new(open, inter));
        for window in &mut views {
            window.at(1440.0);
        }
        let mut held_still = Vec::new();
        for width in (720..=1920).step_by(8).map(|width| width as f32) {
            let [folded, open] = views.each_mut().map(|window| window.at(width));
            let [percent, place, switch] = pieces(&folded);
            let [open_percent, open_place, open_switch] = pieces(&open);
            assert!(open_percent || !percent, "{width}, Inter: {inter}");
            assert!(open_switch || !switch, "{width}, Inter: {inter}");
            assert!(!open_place, "{width}, Inter: {inter}");
            if percent && place && switch {
                held_still.push(width);
                for (now, before) in open.controls.iter().zip(&folded.controls) {
                    let apart = (now.left() - before.left()).abs();
                    assert!(apart < NEAR, "{before:?} moved to {now:?} at {width}");
                }
            }
        }
        // docs/design/README.md says from where: with Segoe UI, 1243 in the
        // image view and 1132 in Compare.
        assert!(
            held_still[0] <= everything,
            "{held_still:?}, Inter: {inter}"
        );
    }
}

fn zoomed(scale: f32) -> Viewport {
    Viewport::Zoomed {
        scale,
        center: [1920.0, 1080.0],
    }
}

#[test]
fn the_compare_bar_holds_still() {
    let changes: &[Change] = &[
        ("an SDR screen", sdr_screen),
        ("SDR preview", preview),
        ("loading", loading),
        ("one candidate", |window| {
            let comparison = window.session.comparison.as_mut().unwrap();
            comparison.images[1].candidate = false;
        }),
        ("flipping", |window| {
            window.session.comparison.as_mut().unwrap().flip(1);
        }),
        ("3200%", |window| {
            window.session.comparison.as_mut().unwrap().viewport = zoomed(32.0);
        }),
        ("Difference on", |window| {
            let comparison = window.session.comparison.as_mut().unwrap();
            comparison.toggle_difference();
        }),
    ];
    let check = |window: &Window, bar: &Drawn, state: &str| {
        clear_of_the_line(window.width, bar, state);
    };
    for inter in [false, true] {
        for [images, candidates] in [[2, 2], [8, 4], [4, 3]] {
            // Over the open strip nothing goes, down to 720.
            let open = || {
                let mut window = Window::compare_view(images, candidates, inter);
                window.library.compare_strip_open = true;
                // The zoom's percent follows the panes of the last frame.
                window.at(720.0);
                window
            };
            let bars = sweep(open, changes, check);
            assert!(
                bars.iter()
                    .all(|(_, bar)| pieces(bar) == [true, false, true]),
                "Inter: {inter}"
            );

            let new = || Window::compare_view(images, candidates, inter);
            let bars = sweep(new, changes, |window, bar, state| {
                check(window, bar, state);
                let difference = bar.shows("Difference") || bar.shows("Diff");
                assert!(difference, "{state}: {:?}", bar.texts);
            });
            // What shows from a width up, and that width in the design for
            // the wider font. Nothing comes back as the window narrows, not
            // even where the tabs become icons.
            let shown = |bar: &Drawn| {
                let [percent, _, switch] = pieces(bar);
                [percent, switch, bar.shows("Difference")]
            };
            for (piece, name, from) in [
                (0, "percent", 1164.0),
                (1, "whole switch", 800.0),
                (2, "whole word", 740.0),
            ] {
                let shows = |(_, bar): &(f32, Drawn)| shown(bar)[piece];
                let first = bars.iter().position(shows).expect(name);
                assert!(bars[first..].iter().all(shows), "the {name} came back");
                let width = bars[first].0;
                assert!(width <= from, "the {name} from {width}, Inter: {inter}");
            }
        }
    }
}

/// Difference is faint, and D does nothing, with nothing to compare.
#[test]
fn difference_needs_another_image() {
    for (images, works) in [(2, true), (1, false)] {
        let mut window = Window::compare_view(2, 2, false);
        if images == 1 {
            window.session.comparison.as_mut().unwrap().remove(1);
        }
        window.frame(Vec::new());
        window.click("Difference");
        let on = |window: &Window| window.session.comparison.as_ref().unwrap().difference;
        assert_eq!(on(&window), works, "a click with {images}");
        window.press(Key::D);
        assert!(!on(&window), "D with {images}");
        window.press(Key::D);
        assert_eq!(on(&window), works, "D again with {images}");
        // Once it is on, it can be switched off, whatever is left.
        if works {
            window.session.comparison.as_mut().unwrap().remove(1);
            window.click("Difference");
            assert!(!on(&window));
        }
    }
}

/// On an HDR screen S and HDR | SDR switch SDR preview, in both views. On an
/// SDR screen there is nothing to switch, and neither does anything.
#[test]
fn an_sdr_screen_has_nothing_to_switch() {
    let views = [
        Window::image_view(3, false),
        Window::compare_view(2, 2, false),
    ];
    for mut window in views {
        // The bar's first frame has no text to click yet.
        window.frame(Vec::new());
        window.press(Key::S);
        assert!(window.viewing().sdr_preview);
        window.press(Key::S);
        assert!(!window.viewing().sdr_preview);
        window.click("SDR");
        assert!(window.viewing().sdr_preview);
        window.click("SDR");
        assert!(window.viewing().sdr_preview, "a half picks, not switches");
        window.click("HDR");
        assert!(!window.viewing().sdr_preview);

        window.output = Output::Sdr;
        for sdr_preview in [false, true] {
            window.viewing().sdr_preview = sdr_preview;
            window.press(Key::S);
            window.click("HDR");
            window.click("SDR");
            assert_eq!(window.viewing().sdr_preview, sdr_preview);
        }
    }
    // One button, in a window too narrow for both halves: it switches.
    let mut window = Window::image_view(312, false);
    window.width = 960.0;
    window.click("HDR");
    assert!(window.viewing().sdr_preview);
    let bar = window.click("SDR");
    assert!(!window.viewing().sdr_preview);
    assert!(bar.shows("HDR") && !bar.shows("SDR"), "{:?}", bar.texts);
    window.output = Output::Sdr;
    let bar = window.click("SDR");
    assert!(!window.viewing().sdr_preview);
    assert!(bar.shows("SDR") && !bar.shows("HDR"), "{:?}", bar.texts);
}

/// The zoom button goes from Fit to 1:1, and back to Fit from any zoom, as
/// a double-click on the image does.
#[test]
fn the_zoom_button_switches() {
    let mut window = Window::image_view(3, false);
    window.frame(Vec::new());
    let bar = window.frame(Vec::new());
    // 3840 × 2160 in 1440 × 644 points.
    assert!(bar.shows("Fit") && bar.shows("30%"), "{:?}", bar.texts);
    let bar = window.click("Fit");
    assert_eq!(window.session.viewport.scale(AREA, [1, 1]), 1.0);
    assert!(bar.shows("1:1") && !bar.shows_part("%"), "{:?}", bar.texts);
    let bar = window.click("1:1");
    assert!(window.session.viewport.is_fit());
    assert!(bar.shows("Fit"));
    window.session.viewport = zoomed(0.255);
    let bar = window.click("26%");
    assert!(window.session.viewport.is_fit());
    assert!(bar.shows("Fit"), "{:?}", bar.texts);

    let mut window = Window::compare_view(2, 2, false);
    window.frame(Vec::new());
    window.click("Fit");
    let viewport = window.session.comparison.as_ref().unwrap().viewport;
    assert_eq!(viewport.scale(AREA, [1, 1]), 1.0);
    window.click("1:1");
    assert!(window.session.comparison.unwrap().viewport.is_fit());
}

/// A click on each of the other controls does what it shows.
#[test]
fn the_controls_act() {
    let mut window = Window::image_view(3, false);
    window.frame(Vec::new());
    let controls = window.frame(Vec::new()).controls;
    let [_, details, more, mark, _, _, _, next, _, previous] = controls[..] else {
        panic!("{controls:?}");
    };
    window.click_on(next);
    assert_eq!(window.session.index, 1);
    window.click_on(previous);
    assert_eq!(window.session.index, 0);
    window.click_on(mark);
    assert_eq!(window.session.mark_count(), 1);
    window.click_on(details);
    assert!(window.session.details_open);
    window.click_on(more);
    assert!(super::tools::menu_open(&window.ctx));
    window.click_on(more);
    assert!(!super::tools::menu_open(&window.ctx));

    // The grid takes three candidates or more: with two, it stays as it is.
    for (candidates, last) in [(3, Layout::Grid), (2, Layout::Split)] {
        let mut window = Window::compare_view(4, candidates, false);
        window.frame(Vec::new());
        let controls = window.frame(Vec::new()).controls;
        let [_, details, _, _, _, difference, split, side, grid, flip] = controls[..] else {
            panic!("{controls:?}");
        };
        window.click_on(details);
        assert!(window.session.compare_details_open);
        window.click_on(difference);
        assert!(window.session.comparison.as_ref().unwrap().difference);
        for (control, layout, flipping) in [
            (side, Layout::Side, false),
            (flip, Layout::Side, true),
            (flip, Layout::Side, false),
            (flip, Layout::Side, true),
            (split, Layout::Split, false),
            (grid, last, false),
        ] {
            window.click_on(control);
            let comparison = window.session.comparison.as_ref().unwrap();
            assert_eq!(comparison.layout_shown(), layout);
            assert_eq!(comparison.flipping, flipping);
        }
    }
}

/// The texts in the controls stand on one baseline, "Fit" and its percent
/// too, with their capitals around the icons' middle, at 28 points.
#[test]
fn the_controls_texts_share_a_baseline() {
    for inter in [false, true] {
        let mut window = Window::image_view(312, inter);
        window.viewing().exposure_stops = 0.5;
        window.frame(Vec::new());
        let bar = window.frame(Vec::new());
        for text in ["+0.5 EV", "1 of 312", "Fit", "30%", "HDR", "SDR"] {
            assert_eq!(bar.baseline(text), 33.0, "{text}, Inter: {inter}");
        }
    }
}

const AREA: crate::viewport::Area = crate::viewport::Area {
    left: 0.0,
    top: 0.0,
    width: 1000.0,
    height: 500.0,
};
