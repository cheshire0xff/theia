//! External tools on screen (docs/design/README.md, External Tools): the
//! Tools menu in the image view's top bar, and the notice each run shows at
//! the bottom right.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Frame as Panel, Galley, Id, Margin, Order, Popup,
    Rect, RectAlign, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::{Action, Frame};
use crate::folder;
use crate::icons::Icon;
use crate::runs::{End, RunView};
use crate::session::Page;
use crate::theme::{self, Accent, tone};
use crate::tools::{self, Tool};
use crate::widgets;

const MENU_WIDTH: f32 = 400.0;
const NOTICE_WIDTH: f32 = 440.0;
/// The notices shown at once, the newest nearest the corner.
const NOTICES_SHOWN: usize = 4;

/// The Tools menu's popup, which T opens too.
pub fn menu_id() -> Id {
    Id::new("tools menu")
}

/// Run the tool at `index` on the image view's image, as a click in the
/// menu or its number key does. A tool with a problem doesn't run; its row
/// says why.
pub fn run(frame: &mut Frame<'_>, index: usize) {
    if frame.tools.tools.get(index).is_some_and(Tool::can_run)
        && let Some(input) = frame.session.current()
    {
        let input = input.to_owned();
        frame.actions.push(Action::RunTool { tool: index, input });
    }
}

/// Tools (T): a wrench in the image view's top bar, lit while its menu is
/// open.
pub fn menu_button(ui: &mut Ui, frame: &mut Frame<'_>) {
    let open = Popup::is_id_open(ui.ctx(), menu_id());
    let response = widgets::icon_button(ui, frame.accent, Icon::Tools, "Tools (T)", open);
    Popup::menu(&response)
        .id(menu_id())
        .width(MENU_WIDTH)
        .align(RectAlign::BOTTOM_END)
        .gap(8.0)
        .show(|ui| menu(ui, frame));
}

/// A row per tool in the file's order, each saying where its output goes;
/// then Edit tools…, which opens Settings.
fn menu(ui: &mut Ui, frame: &mut Frame<'_>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let accent = frame.accent;
    let file = frame.tools;
    let input = frame.session.current().map(Path::to_owned);
    if let Some(problem) = &file.problem {
        note(
            ui,
            &format!("The tools file has a problem. {problem}"),
            tone::WARN,
        );
    } else if file.tools.is_empty() {
        note(ui, "No tools yet: add them to the tools file.", tone::MUTED);
    }
    for (index, tool) in file.tools.iter().enumerate() {
        if tool_row(ui, accent, tool, index, input.as_deref()).clicked() {
            run(frame, index);
            ui.close();
        }
    }
    separator(ui);
    if edit_row(ui).clicked() {
        frame.session.open_settings();
        ui.close();
    }
}

/// Muted or warning text on its own, wrapped, in the menu.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    Panel::NONE
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            // Not the menu's justified layout, which spreads the words to
            // fill each line.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(text).size(theme::SMALL).color(color))
                        .wrap(),
                );
            });
        });
}

fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, tone::OUTLINE),
    );
}

/// Text cut short with "…" to fit `width`.
pub fn truncated(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// Where a tool's output goes, from the image's folder: "Writes to
/// conversions-avif\".
fn where_it_writes(tool: &Tool, input: Option<&Path>) -> String {
    if tool.detached {
        return "Opens in its own window".to_owned();
    }
    let Some(template) = &tool.output else {
        return "Runs on the image".to_owned();
    };
    let folder = match input.map(|input| tools::output_for(tool, input)) {
        Some(Ok(Some(output))) => match (output.parent(), input.and_then(Path::parent)) {
            (Some(folder), Some(base)) => match folder.strip_prefix(base) {
                Ok(inside) if inside.as_os_str().is_empty() => "the image's folder".to_owned(),
                Ok(inside) => format!("{}{}", inside.display(), std::path::MAIN_SEPARATOR),
                Err(_) => format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR),
            },
            _ => output.display().to_string(),
        },
        _ => template.clone(),
    };
    format!("Writes to {folder}")
}

/// A 52 px row: the name, where it writes or its problem, an icon for a
/// tool with its own window, and its number key.
fn tool_row(
    ui: &mut Ui,
    accent: Accent,
    tool: &Tool,
    index: usize,
    input: Option<&Path>,
) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 52.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
    }
    let key = (index < 9).then(|| (index + 1).to_string());
    let mut right = rect.right() - 10.0;
    if let Some(key) = &key {
        let cap = Rect::from_min_size(
            pos2(right - 22.0, rect.center().y - 11.0),
            Vec2::splat(22.0),
        );
        ui.painter().rect_stroke(
            cap,
            CornerRadius::same(4),
            Stroke::new(1.0, tone::OUTLINE),
            StrokeKind::Inside,
        );
        ui.painter().text(
            cap.center(),
            Align2::CENTER_CENTER,
            key,
            theme::numbers(),
            tone::MUTED,
        );
        right = cap.left() - 12.0;
    }
    if tool.detached {
        Icon::OwnWindow.paint(
            ui,
            Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(16.0)),
            tone::MUTED,
        );
        right -= 28.0;
    }
    let text_width = right - rect.left() - 12.0;
    let name = truncated(
        ui,
        &tool.name,
        theme::text(theme::BODY),
        tone::TEXT,
        text_width,
    );
    ui.painter().galley(
        pos2(rect.left() + 12.0, rect.center().y - 19.0),
        name,
        tone::TEXT,
    );
    let (under, color) = match &tool.problem {
        Some(problem) => (format!("Can't run: {problem}"), tone::WARN),
        None => (where_it_writes(tool, input), tone::MUTED),
    };
    let under = truncated(ui, &under, theme::text(theme::SMALL), color, text_width);
    ui.painter().galley(
        pos2(rect.left() + 12.0, rect.center().y + 2.0),
        under,
        color,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Inside,
        );
    }
    let hint = match (&tool.problem, input) {
        (Some(problem), _) => problem.clone(),
        (None, Some(_)) if tool.detached => "Starts it and leaves it running".to_owned(),
        (None, Some(input)) => match tools::output_for(tool, input) {
            Ok(Some(output)) => output.display().to_string(),
            Ok(None) => tool.command.clone(),
            Err(problem) => problem,
        },
        (None, None) => tool.command.clone(),
    };
    let hint = match key {
        Some(key) => format!("{hint} ({key})"),
        None => hint,
    };
    let response = response.on_hover_text(hint);
    if tool.can_run() {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Edit tools…, with a pencil: it opens Settings.
fn edit_row(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
    }
    Icon::Edit.paint(
        ui,
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0)),
        tone::MUTED,
    );
    ui.painter().text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Edit tools…",
        theme::text(theme::BODY),
        tone::TEXT,
    );
    response
        .on_hover_text("The tools file, in Settings")
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// The notices at the bottom right: of the image in the image view, of the
/// window elsewhere. One per run, the newest nearest the corner, then the
/// Recycle Bin's.
pub fn notices(ui: &mut Ui, frame: &mut Frame<'_>) {
    let runs = frame.runs;
    let recycled = frame.recycled;
    if runs.is_empty() && recycled.is_none() {
        return;
    }
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    let pixels_per_point = ctx.pixels_per_point();
    let area = match (frame.session.page, frame.image_area) {
        (Page::Image, Some(area)) => Rect::from_min_size(
            pos2(area.left, area.top) / pixels_per_point,
            vec2(area.width, area.height) / pixels_per_point,
        ),
        _ => screen,
    };
    let offset = area.right_bottom() - screen.right_bottom() - vec2(16.0, 16.0);
    let width = NOTICE_WIDTH.min(area.width() - 32.0).max(240.0);
    // A running tool's clock needs no frames of its own: the spinner beside
    // it asks for every frame. Asking as well would also hide the spinner
    // from the repaint loop's watch, which lets frames only spinners asked
    // for go by as waiting (repaint_loop.rs).
    let shown = &runs[runs.len().saturating_sub(NOTICES_SHOWN)..];
    egui::Area::new(Id::new("run notices"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, offset)
        .show(&ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for run in shown {
                notice(ui, frame, run, width);
            }
            if let Some(recycled) = recycled {
                super::recycle::notice(ui, frame, recycled, width);
            }
        });
}

/// What the run's notice says first, with its icon and tint.
struct Heading {
    icon: Option<(Icon, Color32)>,
    title: String,
    /// The image, or the output once written, as a short path.
    detail: String,
    /// Its full path.
    full: String,
}

fn heading(run: &RunView) -> Heading {
    let input = (
        folder::file_name(&run.input),
        run.input.display().to_string(),
    );
    let output = run.output.as_deref().map(|output| {
        let short = run
            .input
            .parent()
            .and_then(|base| output.strip_prefix(base).ok())
            .unwrap_or(output);
        (short.display().to_string(), output.display().to_string())
    });
    let ((detail, full), icon, title) = match &run.end {
        None => (input, None, run.name.clone()),
        Some(End::Done) => (
            output.unwrap_or(input),
            Some((Icon::Done, tone::OK)),
            format!("{}: done in {}", run.name, took(run.elapsed)),
        ),
        Some(End::NotWritten) => (
            output.unwrap_or(input),
            Some((Icon::Warning, tone::WARN)),
            format!("{}: finished without writing its output", run.name),
        ),
        Some(End::Failed(Some(code))) => (
            input,
            Some((Icon::Failed, tone::ERROR)),
            format!("{} failed with exit code {}", run.name, exit_code(*code)),
        ),
        Some(End::Failed(None)) => (
            input,
            Some((Icon::Failed, tone::ERROR)),
            format!("{} was ended by a signal", run.name),
        ),
        Some(End::Stopped) => (
            input,
            Some((Icon::Failed, tone::MUTED)),
            format!("{} was stopped", run.name),
        ),
        Some(End::NotStarted(_)) => (
            input,
            Some((Icon::Failed, tone::ERROR)),
            format!("{} didn't run", run.name),
        ),
    };
    Heading {
        icon,
        title,
        detail,
        full,
    }
}

/// "2.4 s", "38 s", "3 min 05 s".
fn took(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs_f32();
    if seconds < 10.0 {
        format!("{seconds:.1} s")
    } else if seconds < 60.0 {
        format!("{seconds:.0} s")
    } else {
        let whole = elapsed.as_secs();
        format!("{} min {:02} s", whole / 60, whole % 60)
    }
}

/// The time a run has taken so far: "0:12".
fn clock(elapsed: Duration) -> String {
    let whole = elapsed.as_secs();
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// An exit code as Windows' error codes are written, in hex, when it is one.
fn exit_code(code: i32) -> String {
    if cfg!(windows) && !(0..=0xffff).contains(&code) {
        format!("{:#010X}", code as u32).replace("0X", "0x")
    } else {
        code.to_string()
    }
}

/// A notice at the bottom right, in the field tone with a shadow; `add`
/// gets the width inside it.
pub(super) fn notice_panel(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui, f32)) {
    Panel::NONE
        .fill(tone::FIELD)
        .stroke(Stroke::new(1.0, tone::OUTLINE))
        .corner_radius(CornerRadius::same(8))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(153),
        })
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 14,
            bottom: 16,
        })
        .show(ui, |ui| {
            let inner = width - 32.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
            add(ui, inner);
        });
}

/// A notice's title over its detail, whose tooltip is the full text, after
/// the icon's room, with `right_width` left at the right.
pub(super) fn notice_title(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    right_width: f32,
    [title, detail, full]: [&str; 3],
) {
    let text_left = rect.left() + 32.0;
    let text_width = rect.right() - right_width - 8.0 - text_left;
    let title = truncated(
        ui,
        title,
        theme::strong(theme::BODY),
        tone::TEXT,
        text_width,
    );
    ui.painter()
        .galley(pos2(text_left, rect.top()), title, tone::TEXT);
    let detail = truncated(
        ui,
        detail,
        theme::text(theme::SMALL),
        tone::MUTED,
        text_width,
    );
    let detail_rect = Rect::from_min_size(pos2(text_left, rect.top() + 22.0), detail.size());
    ui.painter().galley(detail_rect.min, detail, tone::MUTED);
    ui.interact(detail_rect, id, Sense::hover())
        .on_hover_text(full);
}

/// The ✕ at a notice's top right corner. Returns whether it was clicked.
pub(super) fn notice_close(ui: &mut Ui, rect: Rect, id: Id) -> bool {
    let close = Rect::from_min_size(
        pos2(rect.right() - 22.0, rect.top() - 4.0),
        Vec2::splat(28.0),
    );
    let response = ui.interact(close, id, Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(close, CornerRadius::same(4), tone::HOVER);
    }
    Icon::Close.paint(
        ui,
        Rect::from_center_size(close.center(), Vec2::splat(16.0)),
        tone::MUTED,
    );
    response
        .on_hover_text("Close")
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

/// One run's notice.
fn notice(ui: &mut Ui, frame: &mut Frame<'_>, run: &RunView, width: f32) {
    let accent = frame.accent;
    notice_panel(ui, width, |ui, inner| {
        notice_heading(ui, frame, run, inner);
        match &run.end {
            None => {
                if !run.last_line.is_empty() {
                    last_line(ui, &run.last_line, inner);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::text_button(ui, accent, "Stop", None)
                        .on_hover_text("End the tool's process")
                        .clicked()
                    {
                        frame.actions.push(Action::StopRun(run.id));
                    }
                });
            }
            Some(End::Done) => {
                if let Some(output) = run
                    .output
                    .as_ref()
                    .filter(|output| folder::is_supported(output))
                {
                    ui.horizontal(|ui| {
                        if solid(ui, accent, "Compare")
                            .on_hover_text("Mark the image and its output, and compare them")
                            .clicked()
                        {
                            frame.actions.push(Action::CompareRun(run.id));
                        }
                        if widgets::text_button(ui, accent, "Open", None)
                            .on_hover_text("Open the output here")
                            .clicked()
                        {
                            frame.actions.push(Action::OpenImage(output.clone()));
                        }
                        if widgets::text_button(ui, accent, explorer_label(), None)
                            .on_hover_text("Show the output in its folder")
                            .clicked()
                        {
                            frame
                                .actions
                                .push(Action::ShowInExplorer(vec![output.clone()]));
                        }
                    });
                }
            }
            Some(End::NotWritten | End::Stopped) => {
                if run.printed_any {
                    copy_output(ui, frame, run);
                }
            }
            Some(End::Failed(_)) => {
                error_box(ui, &run.errors, inner);
                if run.printed_any {
                    copy_output(ui, frame, run);
                }
            }
            Some(End::NotStarted(why)) => error_box(ui, why, inner),
        }
    });
}

/// The icon, the title over the image or output, and the time while it
/// runs or ✕ once it has ended.
fn notice_heading(ui: &mut Ui, frame: &mut Frame<'_>, run: &RunView, inner: f32) {
    let heading = heading(run);
    let (rect, _) = ui.allocate_exact_size(vec2(inner, 40.0), Sense::hover());
    let icon = Rect::from_min_size(pos2(rect.left(), rect.top() + 1.0), Vec2::splat(20.0));
    match heading.icon {
        Some((glyph, color)) => glyph.paint(ui, icon, color),
        // Painted, not placed: placing would move the layout back up into
        // the heading.
        None => egui::Spinner::new()
            .size(18.0)
            .color(frame.accent.color)
            .paint_at(ui, icon),
    }
    let right_width = if run.end.is_none() { 48.0 } else { 28.0 };
    notice_title(
        ui,
        ui.id().with(("run detail", run.id)),
        rect,
        right_width,
        [&heading.title, &heading.detail, &heading.full],
    );
    if run.end.is_none() {
        ui.painter().text(
            pos2(rect.right(), rect.top() + 10.0),
            Align2::RIGHT_CENTER,
            clock(run.elapsed),
            theme::numbers(),
            tone::MUTED,
        );
        return;
    }
    if notice_close(ui, rect, ui.id().with(("close run", run.id))) {
        frame.actions.push(Action::DismissRun(run.id));
    }
}

/// The last line the tool printed, in a mono box.
fn last_line(ui: &mut Ui, line: &str, inner: f32) {
    let (rect, response) = ui.allocate_exact_size(vec2(inner, 34.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), tone::PANEL);
    let text = truncated(ui, line, theme::numbers(), tone::MUTED, inner - 20.0);
    ui.painter().galley(
        pos2(rect.left() + 10.0, rect.center().y - text.size().y / 2.0),
        text,
        tone::MUTED,
    );
    response.on_hover_text("The last line the tool printed");
}

/// The end of the error output, wrapped, in a mono box that scrolls.
fn error_box(ui: &mut Ui, text: &str, inner: f32) {
    Panel::NONE
        .fill(tone::PANEL)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(inner - 20.0);
            widgets::scroll(
                ui,
                egui::ScrollArea::vertical()
                    .max_height(108.0)
                    .stick_to_bottom(true),
                |ui| {
                    let text = if text.trim().is_empty() {
                        "It printed nothing."
                    } else {
                        text
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(text)
                                .font(egui::FontId::new(12.0, theme::numbers().family))
                                .color(tone::MUTED),
                        )
                        .wrap(),
                    );
                },
            );
        });
}

fn copy_output(ui: &mut Ui, frame: &mut Frame<'_>, run: &RunView) {
    if widgets::text_button(ui, frame.accent, "Copy output", Some(Icon::Copy))
        .on_hover_text("Copy all of the tool's output")
        .clicked()
    {
        frame.actions.push(Action::CopyRunOutput(run.id));
    }
}

/// A 34 px button in solid accent, for the notice's main action.
pub fn solid(ui: &mut Ui, accent: Accent, label: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::strong(theme::BODY),
        accent.on_accent,
    );
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 32.0, 34.0), Sense::click());
    let fill = if response.hovered() {
        accent.hover
    } else {
        accent.color
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter().galley(
        rect.center() - galley.size() / 2.0,
        galley,
        accent.on_accent,
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// What the file manager is called here.
pub fn explorer_label() -> &'static str {
    if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in the file manager"
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn run(end: Option<End>) -> RunView {
        RunView {
            id: 1,
            name: "Upscale 2×".to_owned(),
            input: PathBuf::from("shots").join("a.jxr"),
            output: Some(PathBuf::from("shots").join("upscaled").join("a.png")),
            elapsed: Duration::from_millis(2400),
            last_line: String::new(),
            errors: String::new(),
            printed_any: false,
            end,
        }
    }

    #[test]
    fn notices_say_how_a_run_went() {
        assert_eq!(heading(&run(None)).title, "Upscale 2×");
        assert_eq!(heading(&run(None)).detail, "a.jxr");
        let done = heading(&run(Some(End::Done)));
        assert_eq!(done.title, "Upscale 2×: done in 2.4 s");
        assert_eq!(
            done.detail,
            PathBuf::from("upscaled")
                .join("a.png")
                .display()
                .to_string()
        );
        assert_eq!(
            heading(&run(Some(End::NotWritten))).title,
            "Upscale 2×: finished without writing its output"
        );
        assert_eq!(
            heading(&run(Some(End::Failed(Some(1))))).title,
            "Upscale 2× failed with exit code 1"
        );
        assert_eq!(took(Duration::from_secs(185)), "3 min 05 s");
        assert_eq!(clock(Duration::from_secs(72)), "1:12");
        if cfg!(windows) {
            assert_eq!(exit_code(-1073741819), "0xC0000005");
        }
    }

    #[test]
    fn rows_say_where_a_tool_writes() {
        let tool = |output: Option<&str>, detached| Tool {
            name: "t".to_owned(),
            command: "x".to_owned(),
            output: output.map(str::to_owned),
            detached,
            line: None,
            problem: None,
        };
        let input = PathBuf::from("shots").join("a.jxr");
        let input = std::path::absolute(input).unwrap();
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            where_it_writes(
                &tool(
                    Some("${input.dir}/conversions-avif/${input.stem}.avif"),
                    false
                ),
                Some(&input)
            ),
            format!("Writes to conversions-avif{sep}")
        );
        assert_eq!(
            where_it_writes(&tool(Some("${input.stem}.png"), false), Some(&input)),
            "Writes to the image's folder"
        );
        assert_eq!(
            where_it_writes(&tool(None, true), Some(&input)),
            "Opens in its own window"
        );
        assert_eq!(
            where_it_writes(&tool(None, false), Some(&input)),
            "Runs on the image"
        );
    }

    /// Frames of the views, each with one key pressed or none: the actions
    /// each asked for.
    struct Views {
        ctx: egui::Context,
        time: f64,
        library: crate::library::Library,
        thumbs: std::collections::HashMap<PathBuf, crate::views::Thumb>,
        runs: Vec<RunView>,
    }

    impl Views {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
            Self {
                ctx,
                time: 0.0,
                library: crate::library::Library::default(),
                thumbs: std::collections::HashMap::new(),
                runs: Vec::new(),
            }
        }

        fn frame(
            &mut self,
            session: &mut crate::session::Session,
            tools: &crate::tools::ToolsFile,
            key: Option<egui::Key>,
        ) -> Vec<Action> {
            self.time += 0.1;
            let events = key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                time: Some(self.time),
                events,
                ..egui::RawInput::default()
            };
            let mut actions = Vec::new();
            let library = &mut self.library;
            let thumbs = &self.thumbs;
            let runs = &self.runs;
            self.ctx
                .run_ui(input, |ui| {
                    let mut frame = Frame {
                        tools,
                        runs,
                        ..Frame::test(&mut *session, library, thumbs)
                    };
                    crate::views::show(ui, &mut frame);
                    actions = std::mem::take(&mut frame.actions);
                })
                // The frame's texture updates are not drawn; epaint checks
                // they are handled.
                .textures_delta
                .clear();
            actions
        }
    }

    /// While a tool runs, only its notice's spinner asks for frames, so the
    /// repaint loop's watch takes them for waiting and doesn't warn.
    #[test]
    fn a_running_tool_asks_for_frames_only_through_its_spinner() {
        let tools = crate::tools::ToolsFile::default();
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        let mut views = Views::new();
        views.runs = vec![run(None)];
        for _ in 0..4 {
            views.frame(&mut session, &tools, None);
        }
        let causes = views.ctx.repaint_causes();
        assert!(!causes.is_empty(), "the spinner turns");
        assert!(
            causes
                .iter()
                .all(|cause| cause.file.ends_with("spinner.rs")),
            "{causes:?}"
        );
    }

    /// T opens the Tools menu and a number runs that tool on the image; a
    /// tool with a problem doesn't run. Esc closes the menu, staying in the
    /// image view.
    #[test]
    fn t_then_a_number_runs_a_tool() {
        use egui::Key;

        let exe = std::env::current_exe().unwrap();
        let tools = crate::tools::ToolsFile::parse(&format!(
            "[[tool]]\nname = \"Missing\"\ncommand = \"theia-no-such-program ${{input}}\"\n\n\
             [[tool]]\nname = \"Here\"\ncommand = '\"{}\" ${{input}}'\n",
            exe.display()
        ));
        assert!(!tools.tools[0].can_run());
        assert!(tools.tools[1].can_run(), "{:?}", tools.tools[1].problem);
        let input = PathBuf::from("shots").join("a.jxr");
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![input.clone()];
        session.page = Page::Image;
        let mut views = Views::new();
        let ran = |actions: &[Action]| {
            actions.iter().find_map(|action| match action {
                Action::RunTool { tool, input } => Some((*tool, input.clone())),
                _ => None,
            })
        };
        // Icons load in the first frames.
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, None);

        views.frame(&mut session, &tools, Some(Key::T));
        assert!(Popup::is_id_open(&views.ctx, menu_id()));
        let actions = views.frame(&mut session, &tools, Some(Key::Num1));
        assert_eq!(ran(&actions), None, "a tool with a problem doesn't run");
        assert!(!Popup::is_id_open(&views.ctx, menu_id()));

        views.frame(&mut session, &tools, Some(Key::T));
        let actions = views.frame(&mut session, &tools, Some(Key::Num2));
        assert_eq!(ran(&actions), Some((1, input)));
        assert!(!Popup::is_id_open(&views.ctx, menu_id()));

        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Escape));
        assert!(!Popup::is_id_open(&views.ctx, menu_id()));
        assert_eq!(session.page, Page::Image);
        // Without the menu, 2 runs nothing.
        let actions = views.frame(&mut session, &tools, Some(Key::Num2));
        assert_eq!(ran(&actions), None);
    }

    /// Esc in Settings goes back to where it was opened from.
    #[test]
    fn esc_leaves_settings() {
        let tools = crate::tools::ToolsFile::default();
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![PathBuf::from("a.jxr")];
        session.page = Page::Image;
        session.open_settings();
        let mut views = Views::new();
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, None);
        assert_eq!(session.page, Page::Settings);
        views.frame(&mut session, &tools, Some(egui::Key::Escape));
        assert_eq!(session.page, Page::Image);
    }
}
