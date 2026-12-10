//! The image view: a top bar, the image, and the details sidebar.

use egui::{
    Align2, CursorIcon, Event, Frame as Panel, Key, Modifiers, MouseWheelUnit, PointerButton, Rect,
    Sense, Ui, pos2, vec2,
};

use super::top_bar::{self, Tab};
use super::{Action, Current, Frame, details, recycle, tools};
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
    if !frame.fullscreen {
        top_bar(ui, frame);
    }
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
    if pressed(Key::Home) {
        session.go_to(0);
    }
    if pressed(Key::End) {
        session.go_to(session.files.len().saturating_sub(1));
    }
    if pressed(Key::I) {
        session.details_open = !session.details_open;
    }
    if pressed(Key::S) {
        session.viewing.sdr_preview = !session.viewing.sdr_preview;
    }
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
        egui::Popup::toggle_id(ctx, tools::menu_id());
    }
    // While the Tools menu is open, 1 to 9 run its tools, before 1 zooms.
    if egui::Popup::is_id_open(ctx, tools::menu_id()) {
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
            egui::Popup::close_id(ctx, tools::menu_id());
            tools::run(frame, index);
        }
    }
    if !focused && recycle::del_pressed(ctx) {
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
    let accent = frame.accent;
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
        false,
        |ui, _| heading.show(ui),
        |ui, frame, _| {
            // Laid out right to left. The chips repeat what the SDR preview
            // button and the Viewing tab show, so a narrow bar leaves them
            // out.
            let roomy = ui.available_width() >= CHIPS_MIN_ROOM;
            let session = &mut *frame.session;
            if widgets::icon_button(
                ui,
                accent,
                Icon::Details,
                "Details (I)",
                session.details_open,
            )
            .clicked()
            {
                session.details_open = !session.details_open;
            }
            tools::menu_button(ui, frame);
            recycle::button(ui, frame);
            let session = &mut *frame.session;
            let letter = session
                .current()
                .and_then(|current| session.mark_letter(current));
            if widgets::mark_button(ui, accent, letter).clicked() {
                session.toggle_mark();
            }
            if widgets::icon_button(
                ui,
                accent,
                Icon::SdrPreview,
                "SDR preview (S)",
                session.viewing.sdr_preview,
            )
            .clicked()
            {
                session.viewing.sdr_preview = !session.viewing.sdr_preview;
            }
            widgets::bar_separator(ui);
            zoom_controls(ui, frame);
            widgets::bar_separator(ui);
            let session = &mut *frame.session;
            if widgets::icon_button(ui, accent, Icon::Next, "Next image (Right)", false).clicked() {
                session.step(1);
            }
            if widgets::icon_button(ui, accent, Icon::Previous, "Previous image (Left)", false)
                .clicked()
            {
                session.step(-1);
            }
            if roomy && (session.viewing.sdr_preview || session.viewing.exposure_stops != 0.0) {
                widgets::bar_separator(ui);
            }
            if roomy && session.viewing.sdr_preview {
                widgets::chip(ui, accent, "SDR preview", false);
            }
            let exposure = session.viewing.exposure_stops;
            if roomy && exposure != 0.0 {
                let label = inspect::exposure(exposure);
                if widgets::chip(ui, accent, &label, true)
                    .on_hover_text("Reset exposure (E)")
                    .clicked()
                {
                    session.viewing.exposure_stops = 0.0;
                }
            }
        },
    );
}

/// The room, in points, the right side needs before it shows the SDR
/// preview and exposure chips: the bar is about 900 points wide then.
const CHIPS_MIN_ROOM: f32 = 640.0;

/// The narrowest the file name gets before the summary makes way for it.
const NAME_MIN_WIDTH: f32 = 120.0;

/// The file name, then muted "format · size · 9 of 312".
struct Heading {
    name: String,
    path: String,
    summary: String,
    loading: bool,
}

impl Heading {
    fn of(frame: &Frame<'_>) -> Self {
        let session = &frame.session;
        let position = format!("{} of {}", session.index + 1, session.files.len());
        let summary = match &frame.current {
            Current::Ready(loaded) => format!(
                "{} · {} × {} · {position}",
                loaded.image.source.format.label(),
                loaded.image.width,
                loaded.image.height
            ),
            _ => position,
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

    /// In a narrow bar the name is cut short with "…" first; below
    /// [`NAME_MIN_WIDTH`] the summary goes and the name takes its room.
    fn show(&self, ui: &mut Ui) {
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
        let show_summary = beside_summary >= full_name.min(NAME_MIN_WIDTH);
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

/// Fit and 1:1, and the zoom in percent. Laid out right to left.
fn zoom_controls(ui: &mut Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    let size = match &frame.current {
        Current::Ready(loaded) => Some([loaded.image.width, loaded.image.height]),
        _ => None,
    };
    let area = frame.image_area.or(frame.session.last_area);
    let (percent, chosen) = match (size, area) {
        (Some(size), Some(area)) => {
            let viewport = frame.session.viewport;
            let scale = viewport.scale(area, size);
            let chosen = if viewport.is_fit() {
                Some(0)
            } else if viewport.is_one_to_one(area, size) {
                Some(1)
            } else {
                None
            };
            (format!("{:.0}%", scale * 100.0), chosen)
        }
        _ => (String::new(), None),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(48.0, 34.0), Sense::hover());
    ui.painter().text(
        pos2(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        percent,
        theme::numbers(),
        tone::MUTED,
    );
    // Right to left: 1:1 is added before Fit so Fit shows first.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some(clicked) = widgets::segmented(
            ui,
            accent,
            &[("1:1", "Actual pixels (1)"), ("Fit", "Fit to window (F)")],
            chosen.map(|index| 1 - index),
            34.0,
        ) {
            match (clicked, size, area) {
                (0, Some(size), Some(area)) => {
                    frame
                        .session
                        .viewport
                        .zoom_to(1.0, area.center(), area, size);
                }
                (1, _, _) => frame.session.viewport = crate::viewport::Viewport::Fit,
                _ => {}
            }
        }
    });
}

/// The image's area: the image itself is drawn beneath the UI, in the
/// rectangle this reports. Here the area takes zoom and pan input and
/// shows loading and errors.
fn image_area(ui: &mut Ui, frame: &mut Frame<'_>) {
    let rect = ui.max_rect();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let area = Area {
        left: rect.left() * pixels_per_point,
        top: rect.top() * pixels_per_point,
        width: rect.width() * pixels_per_point,
        height: rect.height() * pixels_per_point,
    };
    frame.image_area = Some(area);
    frame.session.last_area = Some(area);
    // Clicks and drags, but no keyboard focus: Tab skips the image.
    let response = ui.interact(rect, ui.id().with("image"), Sense::CLICK | Sense::DRAG);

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
            summary: "AVIF · 2048 × 858 · 5 of 15".to_owned(),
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
            heading.show(&mut bar);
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

        use crate::inspect::PixelTable;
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

        let read = |at| {
            PixelTable::read(
                &loaded.image,
                &loaded.image.color,
                &session.viewing,
                Output::ScRgb,
                None,
                at,
            )
        };
        let inspected = read(session.inspect_at.unwrap()).unwrap();
        let pinned = read(session.pins[0].at).unwrap();
        assert_eq!(pinned, inspected);
        assert!((pinned.stored[0] - 160.0 / 255.0).abs() < 1e-6);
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
