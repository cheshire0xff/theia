//! Go to folder (docs/design/README.md, Go to Folder): the field after the
//! library's tabs, the icon after the image and compare views' tabs, Ctrl+P
//! in any view, and the list that drops from them. What it lists comes from
//! the library ([`crate::library::Library::go_to_list`]).

use std::ops::Range;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame as Panel, Id, Key, Margin, Modifiers, Order,
    Rect, Response, Sense, Shadow, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

use super::Frame;
use crate::icons::Icon;
use crate::library::{GoTo, GoToList, GoToRow};
use crate::session::Page;
use crate::theme::{self, Accent, tone};
use crate::widgets;

/// The list's width, less in a narrow window.
const WIDTH: f32 = 560.0;
const ROW: f32 = 52.0;
/// The rows' most height before they scroll.
const ROWS_HEIGHT: f32 = 420.0;
/// The field's narrowest and widest.
const FIELD_WIDTHS: (f32, f32) = (160.0, 400.0);
const FIELD_HEIGHT: f32 = 36.0;
/// The list's top, down from the field's.
const DROP: f32 = 44.0;

/// What the list hangs from this frame.
#[derive(Clone, Copy)]
struct Anchor {
    rect: Rect,
    /// The library's field, which takes the text; from the icon, the list
    /// has a field of its own.
    field: bool,
    pass: u64,
}

fn anchor_id() -> Id {
    Id::new("go to folder anchor")
}

fn field_id() -> Id {
    Id::new("go to folder field")
}

fn remember(ui: &Ui, rect: Rect, field: bool) {
    let anchor = Anchor {
        rect,
        field,
        pass: ui.ctx().cumulative_pass_nr(),
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(anchor_id(), anchor));
}

/// Ctrl+P: open Go to folder, with the focus ring on its field.
pub fn open_by_key(frame: &mut Frame<'_>) {
    let go_to = &mut frame.library.go_to;
    if !go_to.open {
        go_to.show("", true);
    }
    go_to.by_key = true;
}

/// ↑, ↓, Enter and Esc while it is open, before anything else takes them.
pub fn keys(ctx: &egui::Context, frame: &mut Frame<'_>) {
    if !frame.library.go_to.open {
        return;
    }
    let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if pressed(Key::Escape) {
        close(ctx, &mut frame.library.go_to);
        return;
    }
    let list = frame.library.go_to_list(&frame.library.go_to.query);
    let go_to = &mut frame.library.go_to;
    let last = list.rows.len().saturating_sub(1);
    if pressed(Key::ArrowDown) {
        go_to.selected = (go_to.selected + 1).min(last);
        go_to.reveal = true;
    }
    if pressed(Key::ArrowUp) {
        go_to.selected = go_to.selected.saturating_sub(1).min(last);
        go_to.reveal = true;
    }
    if pressed(Key::Enter)
        && let Some(row) = list.rows.get(go_to.selected.min(last))
    {
        go(ctx, frame, row);
    }
}

fn close(ctx: &egui::Context, go_to: &mut GoTo) {
    go_to.close();
    ctx.memory_mut(|memory| memory.surrender_focus(field_id()));
}

/// Go to a row's folder, in the library, and close; or say why it can't.
fn go(ctx: &egui::Context, frame: &mut Frame<'_>, row: &GoToRow) {
    match frame.library.go_to_folder(row) {
        Ok(()) => {
            frame.session.page = Page::Library;
            close(ctx, &mut frame.library.go_to);
        }
        Err(error) => frame.library.go_to.error = Some(error),
    }
}

/// The library's field after the tabs: "Go to folder…" with its Ctrl+P
/// hint, or while open, the text typed. Where the bar has no room for it,
/// as in the narrowest window beside "Making thumbnails", it is the icon.
pub fn field(ui: &mut Ui, accent: Accent, go_to: &mut GoTo) {
    let room = ui.available_width();
    if room < FIELD_WIDTHS.0 {
        icon(ui, accent, go_to);
        return;
    }
    let width = room.min(FIELD_WIDTHS.1);
    if go_to.open {
        let (rect, _) = ui.allocate_exact_size(vec2(width, FIELD_HEIGHT), Sense::hover());
        remember(ui, rect, true);
        query_field(ui, accent, go_to, rect);
        return;
    }
    let (rect, response) = ui.allocate_exact_size(vec2(width, FIELD_HEIGHT), Sense::click());
    remember(ui, rect, true);
    let response = response
        .on_hover_text("Go to any folder in the library (Ctrl+P)")
        .on_hover_cursor(CursorIcon::Text);
    let fill = if response.hovered() {
        tone::FIELD_HOVER
    } else {
        tone::FIELD
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    Icon::GoToFolder.paint(
        ui,
        Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), Vec2::splat(18.0)),
        tone::MUTED,
    );
    let hint = (width >= 240.0).then(|| key_cap_galley(ui, "Ctrl+P"));
    let hint_width = hint
        .as_ref()
        .map_or(0.0, |galley| galley.size().x + 12.0 + 8.0);
    let mut job = LayoutJob::simple_singleline(
        "Go to folder…".to_owned(),
        theme::text(theme::BODY),
        tone::MUTED,
    );
    job.wrap = TextWrapping::truncate_at_width(rect.width() - 40.0 - hint_width - 8.0);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(rect.left() + 40.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tone::MUTED,
    );
    if let Some(hint) = hint {
        let cap = Rect::from_min_size(
            pos2(
                rect.right() - 8.0 - hint.size().x - 12.0,
                rect.center().y - 11.0,
            ),
            vec2(hint.size().x + 12.0, 22.0),
        );
        paint_key_cap(ui, cap, hint);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }
    if response.clicked() {
        go_to.show("", false);
    }
}

/// The image and compare views' icon after the tabs, pressed while open.
pub fn icon(ui: &mut Ui, accent: Accent, go_to: &mut GoTo) {
    let response = widgets::icon_button(
        ui,
        accent,
        Icon::GoToFolder,
        "Go to folder (Ctrl+P)",
        go_to.open,
    );
    remember(ui, response.rect, false);
    if response.clicked() {
        if go_to.open {
            close(ui.ctx(), go_to);
        } else {
            go_to.show("", false);
        }
    }
}

/// The field taking the text: Go to folder's icon, then what is typed,
/// with the focus ring when Ctrl+P opened it. It keeps the keyboard while
/// Go to folder is open.
fn query_field(ui: &mut Ui, accent: Accent, go_to: &mut GoTo, rect: Rect) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), tone::FIELD);
    Icon::GoToFolder.paint(
        ui,
        Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), Vec2::splat(18.0)),
        tone::MUTED,
    );
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 40.0, rect.top()),
        pos2(rect.right() - 12.0, rect.bottom()),
    );
    let before = go_to.query.clone();
    // A child the row's cursor doesn't follow: the field's space is taken.
    let mut child = ui.new_child(UiBuilder::new().max_rect(text_rect));
    let response = child
        .scope(|ui| {
            ui.style_mut().visuals.extreme_bg_color = Color32::TRANSPARENT;
            let widgets = &mut ui.style_mut().visuals.widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                state.bg_stroke = Stroke::NONE;
            }
            ui.style_mut().visuals.selection.stroke = Stroke::NONE;
            ui.add_sized(
                text_rect.size(),
                egui::TextEdit::singleline(&mut go_to.query)
                    .id(field_id())
                    .hint_text(egui::RichText::new("Go to folder…").color(tone::MUTED))
                    .frame(Panel::NONE)
                    .vertical_align(Align::Center)
                    .font(theme::text(theme::BODY))
                    .text_color(tone::TEXT),
            )
        })
        .inner;
    if !response.has_focus() {
        response.request_focus();
    }
    if go_to.query != before {
        go_to.selected = 0;
        go_to.reveal = true;
        go_to.error = None;
    }
    if go_to.by_key {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }
}

/// The list, dropping from the field or the icon, over everything else.
/// A click outside it closes it.
pub fn panel(ui: &mut Ui, frame: &mut Frame<'_>) {
    if !frame.library.go_to.open {
        return;
    }
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    let anchor = ctx
        .data(|data| data.get_temp::<Anchor>(anchor_id()))
        .filter(|anchor| anchor.pass == ctx.cumulative_pass_nr());
    // With the top bar hidden, as in full screen, it hangs from the top.
    let (anchor_rect, has_field) = match anchor {
        Some(anchor) => (anchor.rect, anchor.field),
        None => (
            Rect::from_center_size(
                pos2(screen.center().x - WIDTH / 2.0 + 20.0, 28.0),
                Vec2::splat(40.0),
            ),
            false,
        ),
    };
    let width = WIDTH
        .min(screen.right() - anchor_rect.left() - 8.0)
        .max(280.0);
    let accent = frame.accent;
    let area = egui::Area::new(Id::new("go to folder"))
        .order(Order::Foreground)
        .fixed_pos(pos2(anchor_rect.left(), anchor_rect.top() + DROP))
        .show(&ctx, |ui| {
            Panel::NONE
                .fill(tone::FIELD)
                .stroke(Stroke::new(1.0, tone::OUTLINE))
                .corner_radius(CornerRadius::same(8))
                .shadow(Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(153),
                })
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    let inner = width - 10.0;
                    ui.set_width(inner);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if !has_field {
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(inner, FIELD_HEIGHT), Sense::hover());
                        query_field(ui, accent, &mut frame.library.go_to, rect);
                        ui.add_space(4.0);
                    }
                    list(ui, frame, inner);
                });
        });
    let clicked_outside = ctx.input(|input| {
        input.pointer.any_pressed()
            && input
                .pointer
                .interact_pos()
                .is_some_and(|at| !area.response.rect.contains(at) && !anchor_rect.contains(at))
    });
    if clicked_outside {
        close(&ctx, &mut frame.library.go_to);
    }
}

/// The heading, then the rows or what stands in for them.
fn list(ui: &mut Ui, frame: &mut Frame<'_>, width: f32) {
    let list = frame.library.go_to_list(&frame.library.go_to.query);
    let go_to = &mut frame.library.go_to;
    go_to.selected = go_to.selected.min(list.rows.len().saturating_sub(1));
    if let Some(heading) = list.heading
        && go_to.error.is_none()
    {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        widgets::paint_text(
            ui,
            pos2(rect.left() + 8.0, rect.top() + 6.0),
            egui::Align2::LEFT_TOP,
            heading,
            theme::text(theme::SMALL),
            tone::MUTED,
        );
    }
    if let Some(error) = go_to.error.clone() {
        message(ui, width, "Can't open this folder", &error);
    } else if frame.library.index.is_none() && list.rows.is_empty() {
        // A pasted path's row needs no index, so it shows at once.
        let (rect, _) = ui.allocate_exact_size(vec2(width, 96.0), Sense::hover());
        ui.put(
            Rect::from_center_size(rect.center() - vec2(0.0, 12.0), Vec2::splat(24.0)),
            egui::Spinner::new().size(24.0).color(tone::MUTED),
        );
        widgets::paint_text(
            ui,
            pos2(rect.center().x, rect.center().y + 20.0),
            egui::Align2::CENTER_CENTER,
            "Reading the library's folders…",
            theme::text(theme::SMALL),
            tone::MUTED,
        );
    } else if list.rows.is_empty() {
        let typed = frame.library.go_to.query.trim().to_owned();
        if list.folders == 0 {
            message(
                ui,
                width,
                "Nothing in the library yet",
                "Paste a folder’s path to open it.",
            );
        } else {
            message(
                ui,
                width,
                &format!("No folder matches “{typed}”"),
                "Go to folder looks at the names of folders and their paths in the library, \
                 not at file names.",
            );
        }
    } else {
        rows(ui, frame, &list, width);
    }
}

/// The rows, scrolling past [`ROWS_HEIGHT`]. The arrows keep the row they
/// pick in view; the pointer picks the row it moves over.
fn rows(ui: &mut Ui, frame: &mut Frame<'_>, list: &GoToList, width: f32) {
    let accent = frame.accent;
    let offset_id = Id::new("go to folder offset");
    let last_offset: f32 = ui
        .ctx()
        .data(|data| data.get_temp(offset_id))
        .unwrap_or(0.0);
    let count = list.rows.len();
    let mut area = egui::ScrollArea::vertical()
        .id_salt("go to folder rows")
        .max_height(ROWS_HEIGHT)
        .auto_shrink([false, true]);
    let selected = frame.library.go_to.selected;
    if std::mem::take(&mut frame.library.go_to.reveal) {
        let visible = ROWS_HEIGHT.min(count as f32 * ROW);
        let top = selected as f32 * ROW;
        let offset = if top < last_offset {
            top
        } else if top + ROW > last_offset + visible {
            top + ROW - visible
        } else {
            last_offset
        };
        area = area.vertical_scroll_offset(offset);
    }
    let mut chosen = None;
    let mut pointed = None;
    let offset = widgets::scroll(ui, area, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        // Only the rows in view are laid out.
        let offset = (ui.clip_rect().top() - ui.max_rect().top()).max(0.0);
        let from = ((offset / ROW).floor() as usize).min(count);
        let to = (from + (ROWS_HEIGHT / ROW).ceil() as usize + 1).min(count);
        ui.add_space(from as f32 * ROW);
        for (index, row) in list.rows.iter().enumerate().take(to).skip(from) {
            let response = row_ui(ui, frame, accent, row, index == selected, width);
            if response.hovered() && ui.input(|input| input.pointer.delta() != Vec2::ZERO) {
                pointed = Some(index);
            }
            if response.clicked() {
                chosen = Some(index);
            }
        }
        ui.add_space((count - to) as f32 * ROW);
        offset
    });
    ui.ctx()
        .data_mut(|data| data.insert_temp(offset_id, offset));
    if let Some(index) = pointed {
        frame.library.go_to.selected = index;
    }
    if let Some(index) = chosen {
        let ctx = ui.ctx().clone();
        go(&ctx, frame, &list.rows[index]);
    }
}

/// A 52 px row: the cover, the name over where it is, and the count.
fn row_ui(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    accent: Accent,
    row: &GoToRow,
    selected: bool,
    width: f32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), accent.fill);
    }
    let cover = Rect::from_min_size(
        pos2(rect.left() + 8.0, rect.center().y - 18.0),
        vec2(64.0, 36.0),
    );
    ui.painter()
        .rect_filled(cover, CornerRadius::same(4), tone::PANEL);
    if row.opens {
        Icon::AddFolder.paint(
            ui,
            Rect::from_center_size(cover.center(), Vec2::splat(20.0)),
            accent.color,
        );
    } else if let Some(path) = &row.cover {
        if let Some(texture) = frame.covers.get(path) {
            let fitted = fit(cover, texture.aspect_ratio());
            egui::Image::new((texture.id(), fitted.size()))
                .corner_radius(CornerRadius::same(4))
                .paint_at(ui, fitted);
        }
        frame.covers_shown.push(path.clone());
    }
    let count =
        ui.painter()
            .layout_no_wrap(row.count.clone(), theme::text(theme::SMALL), tone::MUTED);
    let count_left = rect.right() - 12.0 - count.size().x;
    let text_left = cover.right() + 12.0;
    let text_width = (count_left - 12.0 - text_left).max(40.0);
    let name_font = if row.opens {
        theme::strong(theme::BODY)
    } else {
        theme::text(theme::BODY)
    };
    let name = ui.painter().layout_job(bold_job(
        &row.name,
        &row.name_hits,
        name_font,
        theme::strong(theme::BODY),
        tone::TEXT,
        text_width,
    ));
    let place = ui.painter().layout_job(bold_job(
        &row.place,
        &row.place_hits,
        theme::text(theme::SMALL),
        theme::strong(theme::SMALL),
        tone::MUTED,
        text_width,
    ));
    let height = name.size().y + 1.0 + place.size().y;
    let top = rect.center().y - height / 2.0;
    let place_top = top + name.size().y + 1.0;
    ui.painter().galley(pos2(text_left, top), name, tone::TEXT);
    ui.painter()
        .galley(pos2(text_left, place_top), place, tone::MUTED);
    ui.painter().galley(
        pos2(count_left, rect.center().y - count.size().y / 2.0),
        count,
        tone::MUTED,
    );
    response
        .on_hover_text(row.path.display().to_string())
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// Text with the parts matched in bold and white, cut to `width`.
fn bold_job(
    text: &str,
    hits: &[Range<usize>],
    font: egui::FontId,
    bold: egui::FontId,
    color: Color32,
    width: f32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut add = |part: &str, on: bool| {
        if part.is_empty() {
            return;
        }
        let format = if on {
            TextFormat::simple(bold.clone(), tone::TEXT)
        } else {
            TextFormat::simple(font.clone(), color)
        };
        job.append(part, 0.0, format);
    };
    let mut at = 0;
    for hit in hits {
        let (Some(before), Some(matched)) = (text.get(at..hit.start), text.get(hit.clone())) else {
            continue;
        };
        add(before, false);
        add(matched, true);
        at = hit.end;
    }
    add(text.get(at..).unwrap_or_default(), false);
    job.wrap = TextWrapping::truncate_at_width(width);
    job
}

/// A centered title and note, in place of the rows.
fn message(ui: &mut Ui, width: f32, title: &str, text: &str) {
    ui.add_space(24.0);
    ui.scope(|ui| {
        ui.set_width(width);
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.set_max_width(width - 32.0);
            widgets::label(ui, title, theme::strong(theme::BODY), tone::TEXT);
            ui.label(
                egui::RichText::new(text)
                    .font(theme::text(theme::SMALL))
                    .color(tone::MUTED),
            );
        });
    });
    ui.add_space(24.0);
}

fn key_cap_galley(ui: &Ui, label: &str) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(label.to_owned(), theme::text(12.0), tone::MUTED)
}

/// A key's label in a 1 px outline.
fn paint_key_cap(ui: &Ui, rect: Rect, galley: std::sync::Arc<egui::Galley>) {
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, tone::OUTLINE),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, tone::MUTED);
}

/// The largest rectangle of `aspect` (width over height) inside `outer`.
fn fit(outer: Rect, aspect: f32) -> Rect {
    let size = if aspect > outer.aspect_ratio() {
        vec2(outer.width(), outer.width() / aspect)
    } else {
        vec2(outer.height() * aspect, outer.height())
    };
    Rect::from_center_size(outer.center(), size)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use egui::{Event, PointerButton, RawInput};
    use theia_core::color::Viewing;

    use super::*;
    use crate::library::{FolderIndex, FolderTile, Library, Place};
    use crate::session::Session;

    struct Harness {
        ctx: egui::Context,
        session: Session,
        library: Library,
        time: f64,
    }

    impl Harness {
        /// NVIDIA with two games, Cyberpunk 2077 open in the image view
        /// with one image marked.
        fn new() -> Self {
            let nvidia = PathBuf::from(r"D:\Videos\NVIDIA");
            let cyberpunk = nvidia.join("Cyberpunk 2077");
            let tile = |path: PathBuf| FolderTile {
                path,
                images: 3,
                folders: 0,
                cover: None,
                newest: 0,
                error: None,
            };
            let mut library = Library {
                opened: vec![nvidia.clone()],
                place: Place::Folder(cyberpunk.clone()),
                index: Some(FolderIndex {
                    opened: vec![nvidia.clone()],
                    folders: vec![
                        tile(cyberpunk.clone()),
                        tile(nvidia.join("Forza Horizon 5")),
                        FolderTile {
                            images: 0,
                            folders: 2,
                            ..tile(nvidia)
                        },
                    ],
                }),
                ..Library::default()
            };
            library.filter = "zzz".to_owned();
            let mut session = Session::new(Viewing::default());
            let files: Vec<PathBuf> = (0..3)
                .map(|index| cyberpunk.join(format!("{index}.png")))
                .collect();
            session.view(Some(cyberpunk), files.clone(), 0);
            session.toggle_mark_of(&files[1]);
            let ctx = egui::Context::default();
            egui_extras::install_image_loaders(&ctx);
            theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
            let mut harness = Self {
                ctx,
                session,
                library,
                time: 0.0,
            };
            // Icons load in the first frames.
            harness.run(Vec::new());
            harness.run(Vec::new());
            harness
        }

        fn run(&mut self, events: Vec<Event>) {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let thumbs = HashMap::new();
            let (session, library) = (&mut self.session, &mut self.library);
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut frame = Frame::test(session, library, &thumbs);
                crate::views::show(ui, &mut frame);
            });
            output.textures_delta.clear();
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.run(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
        }

        /// Type text as a keyboard does: each letter's key, then its text.
        fn type_text(&mut self, text: &str) {
            for letter in text.chars() {
                let key = Key::from_name(&letter.to_ascii_uppercase().to_string());
                let mut events: Vec<Event> = key
                    .map(|key| Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                    .into_iter()
                    .collect();
                events.push(Event::Text(letter.to_string()));
                self.run(events);
            }
        }

        fn click(&mut self, at: egui::Pos2) {
            self.run(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.run(vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }

        fn anchor(&self) -> Rect {
            self.ctx
                .data(|data| data.get_temp::<Anchor>(anchor_id()))
                .expect("an anchor")
                .rect
        }
    }

    #[test]
    fn ctrl_p_types_a_name_and_enter_goes_there() {
        let mut harness = Harness::new();
        assert_eq!(harness.session.page, Page::Image);
        harness.key(Key::P, Modifiers::COMMAND);
        assert!(harness.library.go_to.open);
        assert!(harness.library.go_to.by_key, "the focus ring shows");
        // The letters go to the field, not to the image view: C would
        // compare, F fit, and so on.
        harness.type_text("fo");
        harness.type_text("rza c");
        assert_eq!(harness.library.go_to.query, "forza c");
        assert_eq!(harness.session.page, Page::Image, "C didn't compare");
        harness.key(Key::Backspace, Modifiers::NONE);
        harness.key(Key::Backspace, Modifiers::NONE);
        harness.key(Key::Enter, Modifiers::NONE);
        // Joined as the index joins it, so the test passes on Linux too.
        let forza = PathBuf::from(r"D:\Videos\NVIDIA").join("Forza Horizon 5");
        assert_eq!(harness.library.place, Place::Folder(forza.clone()));
        assert_eq!(harness.session.page, Page::Library);
        assert!(!harness.library.go_to.open);
        assert_eq!(harness.session.mark_count(), 1, "the marks stay");
        assert_eq!(harness.library.recent[0], forza);
    }

    #[test]
    fn arrows_pick_a_row_and_esc_closes_before_the_filter_clears() {
        let mut harness = Harness::new();
        harness.session.page = Page::Library;
        harness.run(Vec::new());
        harness.key(Key::P, Modifiers::COMMAND);
        // Nothing visited yet: All folders, NVIDIA alone.
        harness.type_text("nvidia");
        harness.key(Key::ArrowDown, Modifiers::NONE);
        harness.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(harness.library.go_to.selected, 2, "NVIDIA, then its games");
        harness.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(harness.library.go_to.selected, 2, "the last row stays");
        harness.key(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(harness.library.go_to.selected, 1);

        harness.key(Key::Escape, Modifiers::NONE);
        assert!(!harness.library.go_to.open);
        assert_eq!(
            harness.library.filter, "zzz",
            "the first Esc closes Go to folder"
        );
        harness.run(Vec::new());
        harness.key(Key::Escape, Modifiers::NONE);
        assert!(
            harness.library.filter.is_empty(),
            "the second clears the filter"
        );
    }

    #[test]
    fn the_field_opens_it_and_a_click_elsewhere_closes_it() {
        let mut harness = Harness::new();
        harness.session.page = Page::Library;
        harness.run(Vec::new());
        let field = harness.anchor();
        assert!(field.width() >= FIELD_WIDTHS.0 && field.width() <= FIELD_WIDTHS.1);
        harness.click(field.center());
        assert!(harness.library.go_to.open);
        assert!(!harness.library.go_to.by_key, "no focus ring from a click");
        // Its heading, "All folders" with nothing visited yet: it stays
        // open.
        harness.click(field.left_top() + vec2(200.0, DROP + 16.0));
        assert!(harness.library.go_to.open);
        harness.click(pos2(1300.0, 850.0));
        assert!(!harness.library.go_to.open);

        // A row goes to its folder: the first, NVIDIA.
        harness.click(field.center());
        harness.click(field.left_top() + vec2(200.0, DROP + 4.0 + 28.0 + ROW / 2.0));
        assert!(!harness.library.go_to.open);
        assert_eq!(
            harness.library.place,
            Place::Folder(PathBuf::from(r"D:\Videos\NVIDIA"))
        );
    }

    #[test]
    fn a_pasted_path_shows_before_the_index_is_read() {
        let mut harness = Harness::new();
        harness.library.index = None;
        harness.session.page = Page::Library;
        harness.run(Vec::new());
        let field = harness.anchor();
        harness.key(Key::P, Modifiers::COMMAND);
        let elsewhere = std::env::temp_dir();
        harness.library.go_to.query = elsewhere.display().to_string();
        harness.run(Vec::new());
        // Its one row, with no heading over it.
        harness.click(field.left_top() + vec2(200.0, DROP + 4.0 + ROW / 2.0));
        assert!(!harness.library.go_to.open);
        // Visited, not kept: it shows under Recent.
        assert_eq!(harness.library.visits, std::slice::from_ref(&elsewhere));
        assert_eq!(harness.library.place, Place::Folder(elsewhere));
        assert_eq!(harness.library.opened.len(), 1);
    }

    #[test]
    fn the_icon_opens_it_in_the_image_view() {
        let mut harness = Harness::new();
        let icon = harness.anchor();
        assert_eq!(icon.size(), Vec2::splat(40.0));
        harness.click(icon.center());
        assert!(harness.library.go_to.open);
        // Its list has the field: typing works there too.
        harness.run(Vec::new());
        harness.type_text("forza");
        harness.key(Key::Enter, Modifiers::NONE);
        assert_eq!(harness.session.page, Page::Library);
        assert_eq!(
            harness.library.place,
            Place::Folder(PathBuf::from(r"D:\Videos\NVIDIA").join("Forza Horizon 5"))
        );
    }
}
