//! The image view: a top bar with the strip under it, the image, and the
//! details sidebar.

use egui::{
    CursorIcon, Event, Frame as Panel, Key, Modifiers, MouseWheelUnit, PointerButton, Rect, Sense,
    Ui, Vec2, pos2, vec2,
};
use theia_core::color::SdrHighlights;

use super::controls::{self, SwitchSize};
use super::strip::{self, Strip};
use super::top_bar::{self, BUTTON, Bar, GAP, Tab, Under};
use super::{Action, Current, Frame, details, physical, recycle, tools};
use crate::folder;
use crate::icons::Icon;
use crate::inspect;
use crate::session::Page;
use crate::session::Session;
use crate::theme::{self, tone};
use crate::viewport::{Area, KEY_STEP, WHEEL_STEP};
use crate::widgets;

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>) {
    keys(ui.ctx(), frame);
    // Full screen has neither the bar nor the strip.
    let strip = (!frame.fullscreen).then(|| {
        let strip = Strip::new(ui, "image", strip::FILM, frame.library.strip_open);
        top_bar(ui, frame);
        strip.make_room(ui);
        strip
    });
    if frame.session.details_open {
        egui::Panel::right("details")
            .resizable(true)
            .default_size(420.0)
            .size_range(320.0..=720.0)
            .frame(Panel::NONE.fill(tone::PAGE))
            .show(ui, |ui| details::show(ui, frame));
    }
    egui::CentralPanel::default()
        .frame(Panel::NONE)
        .show(ui, |ui| image_area(ui, frame));
    // Last, as the film stands under the middle of the picture.
    if let Some(strip) = strip {
        strip.show(ui, frame);
    }
}

/// The image view's keys (docs/design/README.md, Keyboard and Mouse).
fn keys(ctx: &egui::Context, frame: &mut Frame<'_>) {
    // Go to folder takes the keys while it is open: its letters are typed.
    if frame.library.go_to.open {
        return;
    }
    // While a control has keyboard focus, the arrows and Esc are egui's:
    // they move the focus and let go of it.
    let focused = frame.control_focused || ctx.egui_wants_keyboard_input();
    let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let session = &mut *frame.session;
    if !focused && pressed(Key::ArrowRight) {
        session.step(1);
    }
    if !focused && pressed(Key::ArrowLeft) {
        session.step(-1);
    }
    if !focused && pressed(Key::ArrowDown) {
        session.step_version(1);
    }
    if !focused && pressed(Key::ArrowUp) {
        session.step_version(-1);
    }
    if pressed(Key::Home) {
        session.go_to(0);
    }
    if pressed(Key::End) {
        session.go_to(session.files.len().saturating_sub(1));
    }
    // I and Del are rows of the ⋯ menu too, so they close it, as a click on
    // the row does.
    if pressed(Key::I) {
        session.details_open = !session.details_open;
        tools::close_menu(ctx);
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
        frame.library.strip_open = !frame.library.strip_open;
    }
    let session = &mut *frame.session;
    if pressed(Key::E) {
        session.viewing.exposure_stops = 0.0;
    }
    if pressed(Key::M) {
        session.toggle_mark();
    }
    if pressed(Key::C) {
        session.start_comparing();
    }
    if pressed(Key::T) {
        tools::toggle_menu(ctx);
    }
    // While the ⋯ menu is open, 1 to 9 pick its rows, before 1 zooms: 1 to
    // 3 Theia's own plugins, then the tools.
    if tools::menu_open(ctx) {
        const NUMBERS: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        if let Some(index) = NUMBERS.iter().position(|key| pressed(*key)) {
            tools::close_menu(ctx);
            tools::run(frame, index);
        }
    }
    if !focused && recycle::del_pressed(ctx) {
        tools::close_menu(ctx);
        recycle::move_current(frame);
    }
    let session = &mut *frame.session;
    // Pins only while the details show them, so none are added unseen.
    if session.details_open
        && pressed(Key::P)
        && let (Current::Ready(loaded), Some(at)) = (&frame.current, session.inspect_at)
    {
        session.pin(at, [loaded.image.width, loaded.image.height]);
    }
    // An open drop-down, such as Show as, takes Esc itself, to close.
    let back = (!focused && !egui::Popup::is_any_open(ctx) && pressed(Key::Escape))
        || ctx.input(|input| input.pointer.button_pressed(PointerButton::Extra1));
    if back {
        if frame.fullscreen {
            frame.actions.push(Action::SetFullscreen(false));
        } else {
            session.page = Page::Library;
        }
    }
}

fn top_bar(ui: &mut Ui, frame: &mut Frame<'_>) {
    let heading = Heading::of(frame);
    let compare = top_bar::Compare {
        marks: frame.session.mark_count(),
        missing: frame.session.start_comparing_missing(),
    };
    top_bar::show(
        ui,
        frame,
        Some(Tab::Image),
        compare,
        Under::Strip,
        |ui, bar| heading.show(ui, bar.narrow),
        bar_controls,
    );
}

/// How much of the bar's right side the window has room for. Each step
/// drops or shortens a little more, to keep [`NAME_MIN_WIDTH`] for the file
/// name.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Step {
    /// Everything, in groups 16 points apart.
    Full,
    /// Groups 8 points apart, the zoom button without its percent, and
    /// HDR | SDR without "clipped".
    Close,
    /// No "9 of 312".
    NoPlace,
    /// One button in place of HDR | SDR.
    OneButton,
}

impl Step {
    /// The first step that leaves the name its room. Each is measured with
    /// the exposure chip and the longest texts, whether or not they show, so
    /// only the window's width picks it, and whether the strip is open and
    /// has the pager: another screen, SDR preview, an exposure or the next
    /// image never moves the controls.
    fn fitting(ui: &Ui, bar: Bar, pager: Option<usize>) -> Self {
        [Self::Full, Self::Close, Self::NoPlace]
            .into_iter()
            .find(|step| bar.room - step.width(ui, bar.narrow, pager, true, true) >= NAME_MIN_WIDTH)
            .unwrap_or(Self::OneButton)
    }

    /// Between the groups.
    fn gap(self) -> f32 {
        if self == Self::Full { 2.0 * GAP } else { GAP }
    }

    fn switch(self) -> SwitchSize {
        match self {
            Self::Full => SwitchSize::Full,
            Self::Close | Self::NoPlace => SwitchSize::Short,
            Self::OneButton => SwitchSize::OneButton,
        }
    }

    /// What the controls before the gear take, with the gap after each
    /// group: with a `pager` for this many images, with `clipped` for
    /// Highlights in SDR set to Clip, and the exposure `chip` at its widest.
    fn width(self, ui: &Ui, narrow: bool, pager: Option<usize>, clipped: bool, chip: bool) -> f32 {
        let buttons = if narrow { 2.0 } else { 3.0 };
        let groups = [
            pager.map(|images| pager_width(ui, images, self < Self::NoPlace)),
            Some(controls::zoom_width(ui, self == Self::Full)),
            Some(controls::switch_width(ui, self.switch(), clipped)),
            Some(buttons * (BUTTON + GAP) - GAP),
            chip.then(|| widest_exposure_chip(ui)),
        ];
        groups
            .into_iter()
            .flatten()
            .map(|group| group + self.gap())
            .sum()
    }
}

/// The bar's right side, laid out right to left from the gear: Details, the
/// ⋯ menu and Mark, HDR | SDR, the zoom button, the pager while the strip is
/// folded, and an exposure's chip.
fn bar_controls(ui: &mut Ui, frame: &mut Frame<'_>, bar: Bar) {
    let accent = frame.accent;
    // The open strip has the arrows and the image's place.
    let in_bar = !frame.library.strip_open;
    let pager_for = in_bar.then_some(frame.session.files.len());
    let step = Step::fitting(ui, bar, pager_for);
    let next_group = |ui: &mut Ui| ui.add_space(step.gap() - GAP);

    next_group(ui);
    // In a narrow window the ⋯ menu has Details instead.
    if !bar.narrow {
        let open = &mut frame.session.details_open;
        if widgets::icon_button(ui, accent, Icon::Details, "Details (I)", *open).clicked() {
            *open = !*open;
        }
    }
    tools::menu_button(ui, frame);
    let session = &mut *frame.session;
    let letter = session
        .current()
        .and_then(|current| session.mark_letter(current));
    if widgets::mark_button(ui, accent, letter).clicked() {
        session.toggle_mark();
    }

    next_group(ui);
    controls::output_switch(ui, frame, step.switch(), "it");

    next_group(ui);
    let area = frame.image_area.or(frame.session.last_area);
    let placed = match &frame.current {
        Current::Ready(loaded) => area.zip(Some([loaded.image.width, loaded.image.height])),
        _ => None,
    };
    let viewport = &mut frame.session.viewport;
    controls::zoom_button(
        ui,
        accent,
        viewport,
        placed,
        step == Step::Full,
        "the image",
    );

    if pager_for.is_some() {
        next_group(ui);
        pager(ui, frame, step < Step::NoPlace);
    }

    // The chip repeats what the Viewing tab shows, so it gives way to the
    // name in the narrowest windows.
    let viewing = &mut frame.session.viewing;
    let clipped = viewing.sdr_highlights == SdrHighlights::Clip;
    let beside = bar.room - step.width(ui, bar.narrow, pager_for, clipped, true);
    if viewing.exposure_stops != 0.0 && beside >= NAME_BESIDE_CHIP {
        next_group(ui);
        let exposure = inspect::exposure(viewing.exposure_stops);
        if widgets::chip(ui, accent, &exposure)
            .on_hover_text(format!("Exposure {exposure}: reset it (E)"))
            .clicked()
        {
            viewing.exposure_stops = 0.0;
        }
    }
}

/// The most the exposure chip takes, at any exposure.
fn widest_exposure_chip(ui: &Ui) -> f32 {
    [4.0, -4.0]
        .map(|stops| widgets::chip_width(ui, &inspect::exposure(stops)))
        .into_iter()
        .fold(0.0, f32::max)
}

/// Previous and Next.
const ARROW: Vec2 = vec2(36.0, BUTTON);

/// "9 of 312": the image's place in its folder.
pub(super) fn place(image: usize, images: usize) -> String {
    format!("{image} of {images}")
}

/// The room for [`place`] between the arrows: the folder's longest, so the
/// arrows hold still while the number counts.
fn place_width(ui: &Ui, images: usize) -> f32 {
    let longest = place(images, images);
    let longest = widgets::number_width(ui, &longest, &theme::text(theme::BODY));
    (longest + GAP).max(76.0).ceil()
}

fn pager_width(ui: &Ui, images: usize, with_place: bool) -> f32 {
    let place = if with_place {
        place_width(ui, images)
    } else {
        0.0
    };
    2.0 * ARROW.x + place
}

/// Previous, the image's place in its folder, and Next. Without room for
/// the place, the arrows' tooltips have it. Laid out right to left.
fn pager(ui: &mut Ui, frame: &mut Frame<'_>, with_place: bool) {
    let accent = frame.accent;
    let session = &mut *frame.session;
    let images = session.files.len();
    let place = place(session.index + 1, images);
    let hint = |arrow: &str| {
        if with_place {
            arrow.to_owned()
        } else {
            format!("{arrow}. {place}")
        }
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let next = hint("Next image (Right)");
        if widgets::icon_button_sized(ui, accent, Icon::Next, &next, false, ARROW).clicked() {
            session.step(1);
        }
        if with_place {
            let size = vec2(place_width(ui, images), BUTTON);
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            let text = (&*place, theme::text(theme::BODY), tone::MUTED);
            controls::paint_row(ui, rect, std::iter::once(text));
            response.on_hover_text("The image's place in its folder");
        }
        let previous = hint("Previous image (Left)");
        if widgets::icon_button_sized(ui, accent, Icon::Previous, &previous, false, ARROW).clicked()
        {
            session.step(-1);
        }
    });
}

/// The narrowest the file name gets before the summary makes way for it,
/// and what [`Step`] keeps for it.
const NAME_MIN_WIDTH: f32 = 120.0;
/// The narrowest it gets beside the exposure chip.
const NAME_BESIDE_CHIP: f32 = 100.0;

/// The file name, then muted "format · size".
struct Heading {
    name: String,
    path: String,
    /// Empty until the image is loaded.
    summary: String,
    loading: bool,
}

impl Heading {
    fn of(frame: &Frame<'_>) -> Self {
        let session = &frame.session;
        let summary = match &frame.current {
            Current::Ready(loaded) => format!(
                "{} · {} × {}",
                loaded.image.source.format.label(),
                loaded.image.width,
                loaded.image.height
            ),
            _ => String::new(),
        };
        let path = session.current();
        Self {
            name: path.map(folder::file_name).unwrap_or_default(),
            path: path
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            summary,
            loading: matches!(frame.current, Current::Loading),
        }
    }

    /// The name is cut short with "…" first; below [`NAME_MIN_WIDTH`], and
    /// in a `narrow` bar, the summary goes and the name takes its room.
    fn show(&self, ui: &mut Ui, narrow: bool) {
        let gap = ui.spacing().item_spacing.x;
        let spinner = if self.loading { 16.0 + gap } else { 0.0 };
        let room = (ui.available_width() - spinner).max(0.0);
        let font = theme::strong(theme::HEADING);
        let full_name = ui
            .painter()
            .layout_no_wrap(self.name.clone(), font.clone(), tone::TEXT)
            .size()
            .x;
        let summary = ui
            .painter()
            .layout_no_wrap(self.summary.clone(), theme::text(theme::SMALL), tone::MUTED)
            .size()
            .x;
        let beside_summary = room - summary - gap;
        let show_summary =
            !narrow && !self.summary.is_empty() && beside_summary >= full_name.min(NAME_MIN_WIDTH);
        let name_room = if show_summary { beside_summary } else { room };
        let mut job = egui::text::LayoutJob::simple_singleline(self.name.clone(), font, tone::TEXT);
        job.wrap = egui::text::TextWrapping::truncate_at_width(name_room);
        let name = ui.painter().layout_job(job);
        ui.add(egui::Label::new(name)).on_hover_text(&self.path);
        if show_summary {
            widgets::label(ui, &self.summary, theme::text(theme::SMALL), tone::MUTED);
        }
        if self.loading {
            ui.add(egui::Spinner::new().size(16.0).color(tone::MUTED));
        }
    }
}

/// The image's area: the image itself is drawn beneath the UI, in the
/// rectangle this reports. Here the area takes zoom and pan input and
/// shows loading and errors.
fn image_area(ui: &mut Ui, frame: &mut Frame<'_>) {
    let rect = ui.max_rect();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let area = physical(rect, pixels_per_point);
    frame.image_area = Some(area);
    frame.session.last_area = Some(area);
    // Clicks and drags, but no keyboard focus: Tab skips the image.
    let response = ui.interact(rect, ui.id().with("image"), Sense::CLICK | Sense::DRAG);
    // Before the image is known to have loaded: a file that can't be shown
    // can still be found, moved to the bin or given to a tool.
    tools::image_menu(&response, frame);

    let loaded = match &frame.current {
        Current::Ready(loaded) => *loaded,
        Current::Loading => {
            ui.put(
                Rect::from_center_size(rect.center(), vec2(32.0, 32.0)),
                egui::Spinner::new().size(32.0).color(tone::MUTED),
            );
            return;
        }
        Current::Failed(error) => {
            let name = frame
                .session
                .current()
                .map(folder::file_name)
                .unwrap_or_default();
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(Rect::from_center_size(
                    rect.center(),
                    vec2(rect.width().min(560.0), 120.0),
                )),
                |ui| {
                    ui.vertical_centered(|ui| {
                        widgets::label(
                            ui,
                            format!("Can't show {name}"),
                            theme::strong(theme::HEADING),
                            tone::TEXT,
                        );
                        ui.label(egui::RichText::new(*error).color(tone::MUTED));
                    });
                },
            );
            return;
        }
        Current::None => return,
    };
    let size = [loaded.image.width, loaded.image.height];
    let session = &mut *frame.session;

    // Keys that zoom, unless they are being typed into Go to folder.
    let typing = frame.library.go_to.open;
    let zoom_key = |key: Key| {
        !typing
            && ui
                .ctx()
                .input_mut(|input| input.consume_key(Modifiers::NONE, key))
    };
    if zoom_key(Key::F) {
        session.viewport = crate::viewport::Viewport::Fit;
    }
    if zoom_key(Key::Num1) {
        session.viewport.zoom_to(1.0, area.center(), area, size);
    }
    if zoom_key(Key::Plus) || zoom_key(Key::Equals) {
        session
            .viewport
            .zoom_by(KEY_STEP, area.center(), area, size);
    }
    if zoom_key(Key::Minus) {
        session
            .viewport
            .zoom_by(1.0 / KEY_STEP, area.center(), area, size);
    }

    let to_physical =
        |position: egui::Pos2| [position.x * pixels_per_point, position.y * pixels_per_point];
    if let Some(hover) = response.hover_pos() {
        let at = to_physical(hover);
        // The wheel zooms at the cursor.
        let notches = ui.ctx().input(|input| {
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
        });
        if notches != 0.0 {
            session
                .viewport
                .zoom_by(WHEEL_STEP.powf(notches), at, area, size);
        }
        if response.double_clicked_by(PointerButton::Primary) {
            if session.viewport.is_fit() {
                session.viewport.zoom_to(1.0, at, area, size);
            } else {
                session.viewport = crate::viewport::Viewport::Fit;
            }
        }
        if let Some(pixel) = session.viewport.placement(area, size).pixel_at(at) {
            session.inspect_at = Some(pixel);
        }
    }
    if response.dragged_by(PointerButton::Primary) {
        let delta = response.drag_delta() * pixels_per_point;
        if delta != egui::Vec2::ZERO {
            session.viewport.pan([delta.x, delta.y], area, size);
        }
    }
    let cursor = if response.dragged() {
        CursorIcon::Grabbing
    } else {
        CursorIcon::Crosshair
    };
    response.on_hover_cursor(cursor);
    if session.details_open {
        pin_markers(ui, session, rect, area, size, pixels_per_point);
    }
}

/// The pins' numbered markers on the image, over each pinned pixel's
/// center, while the details sidebar is open.
fn pin_markers(
    ui: &Ui,
    session: &Session,
    rect: Rect,
    area: Area,
    size: [u32; 2],
    pixels_per_point: f32,
) {
    let placement = session.viewport.placement(area, size);
    let painter = ui.painter_at(rect);
    for pin in session.pins_for(size) {
        let [x, y] = placement.screen_point([pin.at[0] as f32 + 0.5, pin.at[1] as f32 + 0.5]);
        let center = pos2(x / pixels_per_point, y / pixels_per_point);
        if rect.expand(11.0).contains(center) {
            details::pin_marker(&painter, center, pin.number, 11.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Align, Layout, RawInput, Rect, UiBuilder};
    use theia_core::color::Output;

    /// The width the heading takes when given `room` points.
    fn heading_width(room: f32) -> f32 {
        let ctx = egui::Context::default();
        theme::install(&ctx, crate::theme::Accent::from_rgb([0x00, 0x78, 0xd4]));
        let heading = Heading {
            name: "hdr_cosmos01650_cicp9-16-9_yuv420_limited_qp10.avif".to_owned(),
            path: String::new(),
            summary: "AVIF · 2048 × 858".to_owned(),
            loading: false,
        };
        let mut width = 0.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(3000.0, 100.0))),
            ..RawInput::default()
        };
        ctx.run_ui(input, |ui| {
            let mut bar = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(room, 40.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            heading.show(&mut bar, false);
            width = bar.min_rect().width();
        })
        // The frame's texture updates are not drawn; epaint checks they are
        // handled.
        .textures_delta
        .clear();
        width
    }

    /// Hovering a pixel and pressing P pins the pixel the inspector reads,
    /// and the pin reads the same values (FR-5.5).
    #[test]
    fn p_pins_the_pixel_the_inspector_reads() {
        use std::path::PathBuf;
        use std::sync::Arc;
        use std::time::Duration;

        use theia_codecs::{DecodedImage, Samples, SourceFormat, SourceInfo};
        use theia_core::color::{ColorOrigin, Viewing};

        use crate::inspect::Appearance;
        use crate::loader::LoadedImage;
        use crate::session::{Pin, Session};

        // Four pixels in a row, each a different gray.
        let image = DecodedImage {
            path: PathBuf::from("pins.png"),
            width: 4,
            height: 1,
            samples: Samples::U8(
                [10u8, 80, 160, 240]
                    .iter()
                    .flat_map(|gray| [*gray, *gray, *gray, 255])
                    .collect(),
            ),
            color: theia_core::color::ColorDescription::srgb(ColorOrigin::FormatDefault),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::Png, 8),
        };
        let loaded = LoadedImage {
            image: Arc::new(image),
            file_bytes: 0,
            decode_time: Duration::ZERO,
        };
        let mut session = Session::new(Viewing::default());
        session.files = vec![PathBuf::from("pins.png")];
        session.page = Page::Image;

        let ctx = egui::Context::default();
        theme::install(&ctx, crate::theme::Accent::from_rgb([0x00, 0x78, 0xd4]));
        let thumbs = std::collections::HashMap::new();
        let run = |session: &mut Session, events: Vec<Event>| {
            let mut library = crate::library::Library::default();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 300.0))),
                events,
                ..RawInput::default()
            };
            ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    current: Current::Ready(&loaded),
                    // No top bar: the image area is the whole window.
                    fullscreen: true,
                    ..Frame::test(&mut *session, &mut library, &thumbs)
                };
                show(ui, &mut frame);
            })
            // The frame's texture updates are not drawn; epaint checks they are
            // handled.
            .textures_delta
            .clear();
        };
        // The 4 × 1 image sits at 1:1 in the middle: x 498 to 502, y 149.5.
        let over_third_pixel = pos2(500.5, 150.0);
        // egui hit-tests against the previous frame's layout.
        run(&mut session, Vec::new());
        run(&mut session, vec![Event::PointerMoved(over_third_pixel)]);
        assert_eq!(session.inspect_at, Some([2, 0]));
        let press_p = Event::Key {
            key: Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut session, vec![press_p.clone()]);
        assert!(
            session.pins.is_empty(),
            "no pins while the details are closed"
        );
        // The details take the right side; the inspected pixel stays.
        session.details_open = true;
        run(&mut session, vec![press_p]);
        assert_eq!(
            session.pins,
            [Pin {
                number: 1,
                at: [2, 0]
            }]
        );

        let shown = Appearance::new(
            &loaded.image,
            &loaded.image.color,
            None,
            &session.viewing,
            Output::ScRgb,
            None,
        );
        let inspected = shown.pixel(session.inspect_at.unwrap()).unwrap();
        let pinned = shown.pixel(session.pins[0].at).unwrap();
        assert_eq!(pinned, inspected);
        assert!((pinned.stored[0] - 160.0 / 255.0).abs() < 1e-6);
    }

    /// Shift+S switches the SDR look and leaves SDR preview alone; S turns
    /// the preview on. HDR | SDR says when highlights clip.
    #[test]
    fn shift_s_switches_highlights_in_sdr() {
        use std::path::PathBuf;
        use std::sync::Arc;
        use std::time::Duration;

        use theia_codecs::{DecodedImage, Samples, SourceFormat, SourceInfo};
        use theia_core::color::{ColorOrigin, Viewing};

        use crate::loader::LoadedImage;

        let image = DecodedImage {
            path: PathBuf::from("look.png"),
            width: 1,
            height: 1,
            samples: Samples::U8(vec![128, 128, 128, 255]),
            color: theia_core::color::ColorDescription::srgb(ColorOrigin::Embedded),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::Png, 8),
        };
        let loaded = LoadedImage {
            image: Arc::new(image),
            file_bytes: 0,
            decode_time: Duration::ZERO,
        };
        let mut session = Session::new(Viewing::default());
        session.files = vec![PathBuf::from("look.png")];
        session.page = Page::Image;
        let ctx = egui::Context::default();
        theme::install(&ctx, crate::theme::Accent::from_rgb([0x00, 0x78, 0xd4]));
        let thumbs = std::collections::HashMap::new();
        let run = |session: &mut Session, events: Vec<Event>| {
            let mut library = crate::library::Library::default();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 800.0))),
                events,
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    current: Current::Ready(&loaded),
                    ..Frame::test(&mut *session, &mut library, &thumbs)
                };
                show(ui, &mut frame);
            });
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|clipped| match clipped.shape {
                    egui::Shape::Text(shape) => Some(shape.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<String>>()
        };
        let s = |modifiers| Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        run(&mut session, vec![s(Modifiers::SHIFT)]);
        assert_eq!(session.viewing.sdr_highlights, SdrHighlights::Clip);
        assert!(!session.viewing.sdr_preview);
        run(&mut session, vec![s(Modifiers::NONE)]);
        assert!(session.viewing.sdr_preview);
        assert_eq!(session.viewing.sdr_highlights, SdrHighlights::Clip);
        let texts = run(&mut session, Vec::new());
        assert!(texts.iter().any(|text| text == "SDR, clipped"), "{texts:?}");
        run(&mut session, vec![s(Modifiers::SHIFT)]);
        assert_eq!(session.viewing.sdr_highlights, SdrHighlights::ToneCurve);
        let texts = run(&mut session, Vec::new());
        assert!(texts.iter().any(|text| text == "SDR"), "{texts:?}");
    }

    #[test]
    fn a_long_name_fits_a_narrow_bar() {
        let wide = heading_width(2000.0);
        assert!(wide > 400.0 && wide < 2000.0, "{wide}");
        for room in [400.0, 200.0, 100.0] {
            let width = heading_width(room);
            assert!(width <= room + 0.5, "{width} in {room}");
        }
    }
}
