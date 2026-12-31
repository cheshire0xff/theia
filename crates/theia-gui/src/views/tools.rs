//! External tools on screen (docs/design/README.md, External Tools): the
//! image view's ⋯ menu, which starts with this file's own rows (since
//! 2026-12-22), and the notice each run shows at the bottom right. Theia's
//! own plugins come before the tools in the menu (step 10b), and they and
//! tools that declare settings open the plugin dialog. A plugin or tool
//! that doesn't take the image is greyed, and says what it is for (since
//! 2026-12-28). A run in the temporary folder (since 2026-12-22) has Keep
//! on its notice, and K.

use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use egui::{
    Align2, Color32, Context, CornerRadius, CursorIcon, Frame as Panel, Galley, Id, Key, Margin,
    Modifiers, Order, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::{Action, Frame, dialog, recycle, top_bar};
use crate::builtins::Plugin;
use crate::folder;
use crate::icons::Icon;
use crate::launch::{Launch, Target};
use crate::recycle::bin_name;
use crate::runs::{End, Keep, Keeping, RunView};
use crate::session::Page;
use crate::temp_folder::WriteTo;
use crate::theme::{self, Accent, tone};
use crate::tools::{self, Tool};
use crate::widgets;

const MENU_WIDTH: f32 = 400.0;
/// Between the ⋯ menu and its button, and at least between it and the
/// window's edge.
const MENU_GAP: f32 = 8.0;
const NOTICE_WIDTH: f32 = 440.0;
/// The notices shown at once, the newest nearest the corner.
const NOTICES_SHOWN: usize = 4;

/// The ⋯ menu under its button, which T opens too.
fn menu_id() -> Id {
    Id::new("more menu")
}

/// The ⋯ menu at the pointer, from a right-click on the image.
fn image_menu_id() -> Id {
    Id::new("image menu")
}

/// Whether the ⋯ menu is open, wherever it opened.
pub fn menu_open(ctx: &Context) -> bool {
    [menu_id(), image_menu_id()]
        .into_iter()
        .any(|id| Popup::is_id_open(ctx, id))
}

/// Close the ⋯ menu, wherever it opened.
pub fn close_menu(ctx: &Context) {
    for id in [menu_id(), image_menu_id()] {
        Popup::close_id(ctx, id);
    }
}

/// T: open the ⋯ menu under its button, or close it, wherever it opened.
pub fn toggle_menu(ctx: &Context) {
    if menu_open(ctx) {
        close_menu(ctx);
    } else {
        Popup::open_id(ctx, menu_id());
    }
}

/// What the rows of the ⋯ menu and of the library's right-click menu
/// stand for, in order: Theia's own plugins, then the tools, but for the
/// lines of the Python plugins the built-in ones replace.
pub fn targets(file: &tools::ToolsFile) -> Vec<Target> {
    Plugin::ALL
        .into_iter()
        .map(Target::Plugin)
        .chain(
            file.tools
                .iter()
                .enumerate()
                .filter(|(_, tool)| tool.is_listed())
                .map(|(index, _)| Target::Tool(file.id(index))),
        )
        .collect()
}

/// Why a menu's row is greyed: its plugin or tool doesn't take the image.
pub struct Misfit {
    /// What it is for: "Only for SDR images".
    pub only_for: String,
    /// Why that leaves this image out, in full.
    pub why: String,
}

/// Whether `target` doesn't take the image at `input`, once Theia knows
/// what the image is. A tool with a problem has no misfit: its row says
/// what is wrong with it.
pub fn misfit(frame: &Frame<'_>, target: &Target, input: &Path) -> Option<Misfit> {
    let (name, accepts) = match target {
        Target::Plugin(plugin) => (plugin.name(), plugin.accepts()),
        Target::Tool(id) => {
            let tool = frame.tools.get(id).filter(|tool| tool.can_run())?;
            (tool.name.as_str(), tool.accepts.clone())
        }
    };
    Some(Misfit {
        why: accepts.refusal(name, frame.kind_of(input))?,
        only_for: accepts.only_for()?,
    })
}

/// Do what a row does for `input`: a plugin, or a tool that asks for
/// settings, opens the dialog; another tool runs. A tool with a problem
/// does nothing; its row says why.
pub fn pick(frame: &mut Frame<'_>, target: Target, input: PathBuf) {
    match &target {
        Target::Plugin(_) => dialog::open(frame, target, input),
        Target::Tool(id) => match frame.tools.get(id) {
            Some(tool) if tool.can_run() && tool.asks() => dialog::open(frame, target, input),
            // With no dialog there is no Write to: it writes where its
            // output says.
            Some(tool) if tool.can_run() => frame.actions.push(Action::Run(Launch {
                target,
                input,
                values: Default::default(),
                write_to: WriteTo::Next,
            })),
            _ => {}
        },
    }
}

/// A number key, for the ⋯ menu's row at `index`: it does what a click on
/// the row does. On a greyed row that is nothing, and the menu stays open,
/// where the row says why.
pub fn press(ctx: &Context, frame: &mut Frame<'_>, index: usize) {
    let target = targets(frame.tools).into_iter().nth(index);
    let input = frame.session.current().map(Path::to_owned);
    let picked = target.zip(input);
    if let Some((target, input)) = &picked
        && misfit(frame, target, input).is_some()
    {
        return;
    }
    close_menu(ctx);
    if let Some((target, input)) = picked {
        pick(frame, target, input);
    }
}

/// A row's name: "SDR JPEG…", or a tool's, with "…" when it asks first.
pub fn row_name(file: &tools::ToolsFile, target: &Target) -> String {
    match target {
        Target::Plugin(plugin) => format!("{}…", plugin.name()),
        Target::Tool(id) if file.get(id).is_some_and(Tool::asks) => format!("{}…", id.name),
        Target::Tool(id) => id.name.clone(),
    }
}

/// ⋯ (T) in the image view's top bar, lit while its menu is open.
pub fn menu_button(ui: &mut Ui, frame: &mut Frame<'_>) {
    let open = Popup::is_id_open(ui.ctx(), menu_id());
    let hint = "More: this file and the tools (T). Right-click on the image opens it too";
    let response = widgets::icon_button(ui, frame.accent, Icon::More, hint, open);
    let popup = Popup::menu(&response)
        .id(menu_id())
        .align(RectAlign::BOTTOM_END)
        .gap(MENU_GAP);
    show_menu(popup, frame, response.rect.bottom());
}

/// The ⋯ menu at the pointer, for a right-click on `image`, the image's
/// area. It works in full screen too, where there is no top bar.
pub fn image_menu(image: &Response, frame: &mut Frame<'_>) {
    let popup = Popup::context_menu(image).id(image_menu_id());
    show_menu(popup, frame, image.ctx.content_rect().top());
}

/// The ⋯ menu in `popup`. One taller than the window has room for below
/// `top` scrolls, so it doesn't slide up over its button.
fn show_menu(popup: Popup<'_>, frame: &mut Frame<'_>, top: f32) {
    popup
        .width(MENU_WIDTH)
        // Not on any click, which would take the scroll bar's too. Its rows
        // close it themselves.
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let edges = Panel::popup(ui.style()).total_margin().sum().y;
            let height = ui.ctx().content_rect().bottom() - top - 2.0 * MENU_GAP - edges;
            // egui starts a popup 400 points tall, where the menu would
            // scroll in a taller window too.
            ui.set_max_height(height);
            let mut area = egui::ScrollArea::vertical().auto_shrink([false, true]);
            // It opens at its top, wherever it was scrolled to before.
            if ui.is_sizing_pass() {
                area = area.vertical_scroll_offset(0.0);
            }
            widgets::scroll(ui, area, |ui| menu(ui, frame));
        });
}

/// The ⋯ menu's rows, in groups with a line between: Details, where the bar
/// has no button for it; this file; Theia's plugins, the tools and Edit
/// tools….
fn menu(ui: &mut Ui, frame: &mut Frame<'_>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let accent = frame.accent;
    if frame.fullscreen || top_bar::is_narrow(ui.ctx()) {
        let open = &mut frame.session.details_open;
        let row = ActionRow {
            key: Some("I"),
            on: *open,
            ..ActionRow::new(Icon::Details, "Details")
        };
        if action_row(ui, accent, row).clicked() {
            *open = !*open;
            ui.close();
        }
        separator(ui);
    }
    if let Some(input) = frame.session.current().map(Path::to_owned) {
        file_rows(ui, frame, input);
        separator(ui);
    }
    tool_rows(ui, frame);
}

/// What to do with the image's file, as in the menu of its tile in the
/// library.
fn file_rows(ui: &mut Ui, frame: &mut Frame<'_>, input: PathBuf) {
    let accent = frame.accent;
    let show = ActionRow::new(Icon::OpenFolder, explorer_label());
    if action_row(ui, accent, show).clicked() {
        frame
            .actions
            .push(Action::ShowInExplorer(vec![input.clone()]));
        ui.close();
    }
    let copy = ActionRow::new(Icon::Copy, "Copy path");
    if action_row(ui, accent, copy).clicked() {
        ui.ctx().copy_text(input.display().to_string());
        ui.close();
    }
    let name = recycle::label();
    let hint = format!("Move the image to the {}, with Undo", bin_name());
    let to_bin = ActionRow {
        key: Some("Del"),
        hint: &hint,
        ..ActionRow::new(Icon::Bin, &name)
    };
    if action_row(ui, accent, to_bin).clicked() {
        recycle::move_current(frame);
        ui.close();
    }
}

/// Theia's own plugins, then a row per tool in the file's order, each
/// saying where its output goes; then Edit tools…, which opens Settings.
fn tool_rows(ui: &mut Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    let file = frame.tools;
    let input = frame.session.current().map(Path::to_owned);
    let targets = targets(file);
    for (index, target) in targets.iter().enumerate() {
        if index == Plugin::ALL.len() {
            separator(ui);
            if let Some(problem) = &file.problem {
                note(
                    ui,
                    &format!("The tools file has a problem. {problem}"),
                    tone::WARN,
                );
            }
        }
        let name = row_name(file, target);
        let write_to = dialog::write_to(frame, target);
        let misfit = input
            .as_deref()
            .and_then(|input| misfit(frame, target, input));
        let row = match (misfit, target) {
            (Some(misfit), _) => {
                let detached = matches!(target, Target::Tool(id) if file.get(id).is_some_and(|tool| tool.detached));
                greyed_row(ui, accent, &misfit, &name, index, detached)
            }
            (None, Target::Plugin(plugin)) => {
                plugin_row(ui, accent, *plugin, &name, index, write_to)
            }
            (None, Target::Tool(id)) => {
                let Some(tool) = file.get(id) else { continue };
                tool_row(ui, accent, tool, &name, index, input.as_deref(), write_to)
            }
        };
        if row.clicked() {
            if let Some(input) = input.clone() {
                pick(frame, target.clone(), input);
            }
            ui.close();
        }
    }
    if targets.len() == Plugin::ALL.len() {
        separator(ui);
        match &file.problem {
            Some(problem) => note(
                ui,
                &format!("The tools file has a problem. {problem}"),
                tone::WARN,
            ),
            None => note(ui, "No tools yet: add them to the tools file.", tone::MUTED),
        }
    }
    separator(ui);
    let edit = ActionRow {
        hint: "The tools file, in Settings",
        ..ActionRow::new(Icon::Edit, "Edit tools…")
    };
    if action_row(ui, accent, edit).clicked() {
        frame.session.open_tools_settings();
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
    let folder = match input.map(|input| tools::output_for(tool, input, &tools::NO_VALUES)) {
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

/// The row of a plugin or tool that doesn't take the image. It keeps its
/// place and its number, so the rows are where they always are, and says
/// what it is for in place of where it writes.
fn greyed_row(
    ui: &mut Ui,
    accent: Accent,
    misfit: &Misfit,
    name: &str,
    index: usize,
    detached: bool,
) -> Response {
    menu_row(
        ui,
        accent,
        MenuRow {
            name,
            under: &misfit.only_for,
            under_color: tone::GREYED,
            key: Some(index + 1),
            detached,
            hint: &misfit.why,
            can_run: false,
            greyed: true,
        },
    )
}

/// What a row set to the temporary folder says under its name.
const WRITES_TO_TEMP: &str = "Writes to the temporary folder";

/// A built-in plugin's row: its name, where it writes, and its number key.
/// One set to the temporary folder says so, so the choice is never a
/// surprise.
fn plugin_row(
    ui: &mut Ui,
    accent: Accent,
    plugin: Plugin,
    name: &str,
    index: usize,
    write_to: WriteTo,
) -> Response {
    let key = index + 1;
    let (under, into) = match write_to {
        WriteTo::Next => (format!("Writes to {}{MAIN_SEPARATOR}", plugin.folder()), ""),
        WriteTo::Temp => (WRITES_TO_TEMP.to_owned(), " into the temporary folder"),
    };
    menu_row(
        ui,
        accent,
        MenuRow {
            name,
            under: &under,
            under_color: tone::MUTED,
            key: Some(key),
            detached: false,
            hint: &format!("Choose its settings, then convert{into} ({key})"),
            can_run: true,
            greyed: false,
        },
    )
}

/// What a menu row shows.
struct MenuRow<'a> {
    name: &'a str,
    under: &'a str,
    under_color: Color32,
    /// Its number key, 1 to 9.
    key: Option<usize>,
    detached: bool,
    hint: &'a str,
    can_run: bool,
    /// It doesn't take the image: all of the row steps back, and nothing
    /// happens on a click.
    greyed: bool,
}

/// A tool's row. One whose dialog writes to the temporary folder says so.
fn tool_row(
    ui: &mut Ui,
    accent: Accent,
    tool: &Tool,
    name: &str,
    index: usize,
    input: Option<&Path>,
    write_to: WriteTo,
) -> Response {
    let key = (index < 9).then_some(index + 1);
    let (under, under_color) = match &tool.problem {
        Some(problem) => (format!("Can't run: {problem}"), tone::WARN),
        None if write_to == WriteTo::Temp => (WRITES_TO_TEMP.to_owned(), tone::MUTED),
        None => (where_it_writes(tool, input), tone::MUTED),
    };
    let hint = match (&tool.problem, input) {
        (Some(problem), _) => problem.clone(),
        (None, _) if tool.asks() => match write_to {
            WriteTo::Next => "Choose its settings, then run it".to_owned(),
            WriteTo::Temp => {
                "Choose its settings, then run it into the temporary folder".to_owned()
            }
        },
        (None, Some(_)) if tool.detached => "Starts it and leaves it running".to_owned(),
        (None, Some(input)) => match tools::output_for(tool, input, &tools::NO_VALUES) {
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
    menu_row(
        ui,
        accent,
        MenuRow {
            name,
            under: &under,
            under_color,
            key,
            detached: tool.detached,
            hint: &hint,
            can_run: tool.can_run(),
            greyed: false,
        },
    )
}

/// The space for a menu's row, `height` points tall, with its fill while
/// `on`, or while pointed at where a click does something, and its focus
/// ring.
fn row_space(ui: &mut Ui, accent: Accent, height: f32, sense: Sense, on: bool) -> (Rect, Response) {
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let radius = CornerRadius::same(4);
    if on {
        ui.painter().rect_filled(rect, radius, accent.fill);
    } else if response.hovered() && sense.senses_click() {
        ui.painter().rect_filled(rect, radius, tone::HOVER);
    }
    if response.has_focus() {
        let ring = Stroke::new(2.0, accent.color);
        ui.painter()
            .rect_stroke(rect, radius, ring, StrokeKind::Inside);
    }
    (rect, response)
}

/// A key's cap at the right end of a row. Returns the cap's left edge.
fn key_cap(ui: &Ui, row: Rect, key: &str, color: Color32) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(key.to_owned(), theme::numbers(), color);
    let size = vec2((galley.size().x + 12.0).max(22.0), 22.0);
    let corner = pos2(row.right() - 10.0 - size.x, row.center().y - 11.0);
    let cap = Rect::from_min_size(corner, size);
    ui.painter().rect_stroke(
        cap,
        CornerRadius::same(4),
        Stroke::new(1.0, tone::OUTLINE),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(cap.center() - galley.size() / 2.0, galley, color);
    cap.left()
}

/// A 52 px row: the name, where it writes or its problem, an icon for a
/// tool with its own window, and its number key.
fn menu_row(ui: &mut Ui, accent: Accent, row: MenuRow<'_>) -> Response {
    let (sense, name_color, key_color, icon_color) = if row.greyed {
        (Sense::hover(), tone::GREYED, tone::MARK, tone::GREYED)
    } else {
        (Sense::click(), tone::TEXT, tone::MUTED, tone::MUTED)
    };
    let (rect, response) = row_space(ui, accent, 52.0, sense, false);
    let mut right = rect.right() - 10.0;
    if let Some(key) = row.key.filter(|key| *key <= 9) {
        right = key_cap(ui, rect, &key.to_string(), key_color) - 12.0;
    }
    if row.detached {
        Icon::OwnWindow.paint(
            ui,
            Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(16.0)),
            icon_color,
        );
        right -= 28.0;
    }
    let text_width = right - rect.left() - 12.0;
    let name = truncated(
        ui,
        row.name,
        theme::text(theme::BODY),
        name_color,
        text_width,
    );
    ui.painter().galley(
        pos2(rect.left() + 12.0, rect.center().y - 19.0),
        name,
        name_color,
    );
    let color = row.under_color;
    let under = truncated(ui, row.under, theme::text(theme::SMALL), color, text_width);
    ui.painter().galley(
        pos2(rect.left() + 12.0, rect.center().y + 2.0),
        under,
        color,
    );
    let response = response.on_hover_text(row.hint);
    if row.can_run {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

/// What a row that isn't a tool's shows.
struct ActionRow<'a> {
    icon: Icon,
    name: &'a str,
    /// The key that does the same.
    key: Option<&'a str>,
    /// The tooltip, or empty where the name says it all: it would only
    /// cover the next row.
    hint: &'a str,
    /// Lit, as Details is while they show.
    on: bool,
}

impl<'a> ActionRow<'a> {
    fn new(icon: Icon, name: &'a str) -> Self {
        Self {
            icon,
            name,
            key: None,
            hint: "",
            on: false,
        }
    }
}

/// A 40 px row: an icon, what it does, and its key.
fn action_row(ui: &mut Ui, accent: Accent, row: ActionRow<'_>) -> Response {
    let (rect, response) = row_space(ui, accent, 40.0, Sense::click(), row.on);
    let (tint, color) = if row.on {
        (accent.color, accent.color)
    } else {
        (tone::MUTED, tone::TEXT)
    };
    row.icon.paint(
        ui,
        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0)),
        tint,
    );
    let font = theme::text(theme::BODY);
    let line = widgets::baseline(&font, rect.center().y);
    let name = ui
        .painter()
        .layout_no_wrap(row.name.to_owned(), font, color);
    let at = widgets::on_baseline(&name, rect.left() + 40.0, line);
    ui.painter().galley(at, name, color);
    if let Some(key) = row.key {
        key_cap(ui, rect, key, tone::MUTED);
    }
    let response = if row.hint.is_empty() {
        response
    } else {
        response.on_hover_text(row.hint)
    };
    response.on_hover_cursor(CursorIcon::PointingHand)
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
    // K keeps the newest notice's file in the temporary folder, unless a
    // field, the dialog or Go to folder takes the keys.
    let typing = ctx.egui_wants_keyboard_input()
        || frame.session.dialog.is_some()
        || frame.library.go_to.open;
    if !typing
        && shown.iter().any(can_keep)
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::K))
        && let Some(run) = shown.iter().rev().find(|run| can_keep(run))
    {
        frame.actions.push(Action::KeepRun(run.id));
    }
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

/// Whether Keep can move the run's file now: it is done, in the temporary
/// folder, and neither moving nor moved.
fn can_keep(run: &RunView) -> bool {
    run.end == Some(End::Done)
        && run
            .keep
            .as_ref()
            .is_some_and(|keep| matches!(keep.state, Keeping::Ready | Keeping::Failed(_)))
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
    // A file in the temporary folder says so, by its name; once kept, where
    // it went next to the image. A tool can also write one elsewhere, which
    // Keep doesn't move.
    let output = output.map(|(short, full)| {
        let kept = run.keep.iter().flat_map(|keep| &keep.files).find(|file| {
            let place = if file.done { &file.to } else { &file.from };
            Some(place) == run.output.as_ref()
        });
        match kept {
            Some(file) if file.done => (format!("Kept next to the image: {short}"), full),
            Some(file) => (
                format!("In the temporary folder: {}", folder::file_name(&file.from)),
                full,
            ),
            None => (short, full),
        }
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
        Some(End::Error(_)) => (
            input,
            Some((Icon::Failed, tone::ERROR)),
            format!("{} failed", run.name),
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
                    let hint = if run.built_in {
                        "Stop converting"
                    } else {
                        "End the tool's process"
                    };
                    if widgets::text_button(ui, accent, "Stop", None)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        frame.actions.push(Action::StopRun(run.id));
                    }
                });
            }
            Some(End::Done) => {
                let output = run
                    .output
                    .as_ref()
                    .filter(|output| folder::is_supported(output));
                if output.is_some() || run.keep.is_some() {
                    ui.horizontal(|ui| {
                        if output.is_some()
                            && solid(ui, accent, "Compare")
                                .on_hover_text("Mark the image and its output, and compare them")
                                .clicked()
                        {
                            frame.actions.push(Action::CompareRun(run.id));
                        }
                        if let Some(keep) = &run.keep {
                            keep_button(ui, frame, run, keep);
                        }
                        let Some(output) = output else {
                            return;
                        };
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
                if let Some(keep) = &run.keep
                    && let Keeping::Failed(why) = &keep.state
                {
                    let what = if keep.files.len() > 1 {
                        "every file"
                    } else {
                        "it"
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "Couldn't move {what} next to the image: {why}"
                            ))
                            .size(theme::SMALL)
                            .color(tone::WARN),
                        )
                        .wrap(),
                    );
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
            Some(End::NotStarted(why) | End::Error(why)) => error_box(ui, why, inner),
        }
    });
}

/// Keep (K): move the run's files from the temporary folder next to the
/// image, where they would have gone. Once moved it reads Kept, muted, and
/// stays in place, so the buttons beside it don't move.
fn keep_button(ui: &mut Ui, frame: &mut Frame<'_>, run: &RunView, keep: &Keep) {
    let what = match keep.files.len() {
        0 | 1 => "it".to_owned(),
        several => format!("its {several} files"),
    };
    let into = keep
        .files
        .first()
        .and_then(|file| file.to.parent())
        .zip(run.input.parent())
        .and_then(|(folder, base)| folder.strip_prefix(base).ok())
        .filter(|inside| !inside.as_os_str().is_empty())
        .map(|inside| format!(", into {}{MAIN_SEPARATOR}", inside.display()))
        .unwrap_or_default();
    let response = match keep.state {
        Keeping::Kept => {
            muted_button(ui, "Kept").on_hover_text(format!("Moved next to the image{into}"))
        }
        Keeping::Moving => {
            muted_button(ui, "Keep").on_hover_text(format!("Moving {what} next to the image…"))
        }
        Keeping::Ready | Keeping::Failed(_) => {
            let response = widgets::text_button(ui, frame.accent, "Keep", None)
                .on_hover_text(format!("Move {what} next to the image{into} (K)"));
            if response.clicked() {
                frame.actions.push(Action::KeepRun(run.id));
            }
            response
        }
    };
    // As wide as the wider word, so Open and Show don't move when it
    // turns to Kept.
    let widest = ["Keep", "Kept"]
        .map(|label| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), theme::text(theme::BODY), tone::MUTED)
                .size()
                .x
        })
        .into_iter()
        .fold(0.0, f32::max);
    ui.add_space((widest - response.rect.width()).max(0.0));
}

/// A text button's label, muted, that can't be clicked.
fn muted_button(ui: &mut Ui, label: &str) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::text(theme::BODY), tone::MUTED);
    let (rect, response) = ui.allocate_exact_size(
        vec2(galley.size().x, galley.size().y.max(20.0)),
        Sense::hover(),
    );
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        tone::MUTED,
    );
    response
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
    widgets::focus_ring(ui, response.has_focus(), rect, 4, accent);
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
    use crate::temp_folder::Move;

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
            built_in: false,
            keep: None,
        }
    }

    /// A run of SDR JPEG into the temporary folder, done.
    fn trial(state: Keeping) -> RunView {
        let kept = PathBuf::from("shots")
            .join("conversions-sdr-jpeg")
            .join("a q95.jpg");
        let file = Move {
            from: PathBuf::from("temp")
                .join("shots")
                .join("conversions-sdr-jpeg")
                .join("a q95.jpg"),
            to: kept,
            replaces: true,
            done: state == Keeping::Kept,
        };
        RunView {
            name: "SDR JPEG".to_owned(),
            output: Some(if file.done { &file.to } else { &file.from }.clone()),
            keep: Some(Keep {
                files: vec![file],
                state,
            }),
            ..run(Some(End::Done))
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

        // In the temporary folder, by its name; once kept, where it went.
        assert_eq!(
            heading(&trial(Keeping::Ready)).detail,
            "In the temporary folder: a q95.jpg"
        );
        let kept = heading(&trial(Keeping::Kept));
        assert_eq!(
            kept.detail,
            format!(
                "Kept next to the image: {}",
                PathBuf::from("conversions-sdr-jpeg")
                    .join("a q95.jpg")
                    .display()
            )
        );
        // The first file named is elsewhere, and Keep moves another one.
        let elsewhere = RunView {
            output: Some(PathBuf::from("shots").join("a x2.png")),
            ..trial(Keeping::Ready)
        };
        assert_eq!(heading(&elsewhere).detail, "a x2.png");
        assert!(can_keep(&trial(Keeping::Ready)));
        assert!(can_keep(&trial(Keeping::Failed("in use".to_owned()))));
        assert!(!can_keep(&trial(Keeping::Moving)));
        assert!(!can_keep(&trial(Keeping::Kept)));
        assert!(!can_keep(&run(Some(End::Done))), "next to the image");
    }

    #[test]
    fn rows_say_where_a_tool_writes() {
        let tool = |output: Option<&str>, detached| Tool {
            name: "t".to_owned(),
            command: "x".to_owned(),
            output: output.map(str::to_owned),
            detached,
            accepts: Default::default(),
            line: None,
            problem: None,
            settings: Vec::new(),
            superseded: None,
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
        remembered: crate::remembered::Remembered,
        /// The window, in points.
        size: Vec2,
        fullscreen: bool,
        /// The texts the last frame showed, those of them in the greyed
        /// rows' tone, and what it copied.
        texts: Vec<(String, Rect)>,
        greyed: Vec<String>,
        copied: Vec<String>,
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
                remembered: crate::remembered::Remembered::default(),
                size: vec2(1440.0, 900.0),
                fullscreen: false,
                texts: Vec::new(),
                greyed: Vec::new(),
                copied: Vec::new(),
            }
        }

        /// Rest the pointer at a point until what is there shows its
        /// tooltip.
        fn hover(
            &mut self,
            session: &mut crate::session::Session,
            tools: &crate::tools::ToolsFile,
            at: egui::Pos2,
        ) {
            self.events(session, tools, vec![egui::Event::PointerMoved(at)]);
            for _ in 0..10 {
                self.events(session, tools, Vec::new());
            }
        }

        /// The middle of a text on screen.
        fn text(&self, text: &str) -> Option<egui::Pos2> {
            let found = self.texts.iter().find(|(shown, _)| shown == text);
            found.map(|(_, rect)| rect.center())
        }

        /// Click at a point, and return what that asked for.
        fn click(
            &mut self,
            session: &mut crate::session::Session,
            tools: &crate::tools::ToolsFile,
            at: egui::Pos2,
            button: egui::PointerButton,
        ) -> Vec<Action> {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.events(session, tools, vec![egui::Event::PointerMoved(at)]);
            self.events(session, tools, vec![button(true)]);
            let actions = self.events(session, tools, vec![button(false)]);
            let copied = std::mem::take(&mut self.copied);
            // What opened is measured in one frame and shown in the next.
            self.events(session, tools, Vec::new());
            self.events(session, tools, Vec::new());
            self.copied = copied;
            actions
        }

        fn frame(
            &mut self,
            session: &mut crate::session::Session,
            tools: &crate::tools::ToolsFile,
            key: Option<egui::Key>,
        ) -> Vec<Action> {
            let events = key.map(press).into_iter().collect();
            self.events(session, tools, events)
        }

        fn events(
            &mut self,
            session: &mut crate::session::Session,
            tools: &crate::tools::ToolsFile,
            events: Vec<egui::Event>,
        ) -> Vec<Action> {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)),
                time: Some(self.time),
                events,
                ..egui::RawInput::default()
            };
            let mut actions = Vec::new();
            let library = &mut self.library;
            let thumbs = &self.thumbs;
            let runs = &self.runs;
            let remembered = &self.remembered;
            let fullscreen = self.fullscreen;
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    tools,
                    runs,
                    remembered,
                    fullscreen,
                    ..Frame::test(&mut *session, library, thumbs)
                };
                crate::views::show(ui, &mut frame);
                actions = std::mem::take(&mut frame.actions);
            });
            // The frame's texture updates are not drawn; epaint checks they
            // are handled.
            output.textures_delta.clear();
            self.texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) => {
                        let rect = Rect::from_min_size(shape.pos, shape.galley.size());
                        let shown = clipped.clip_rect.contains(rect.center());
                        shown.then(|| (shape.galley.text().to_owned(), rect))
                    }
                    _ => None,
                })
                .collect();
            self.greyed = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) => {
                        let first = shape.galley.job.sections.first()?;
                        let greyed = first.format.color == tone::GREYED;
                        greyed.then(|| shape.galley.text().to_owned())
                    }
                    _ => None,
                })
                .collect();
            self.copied = output
                .platform_output
                .commands
                .into_iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text),
                    _ => None,
                })
                .collect();
            actions
        }
    }

    fn press(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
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

    fn viewing_one_image() -> (crate::session::Session, PathBuf) {
        let input = PathBuf::from("shots").join("a.jxr");
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![input.clone()];
        session.page = Page::Image;
        (session, input)
    }

    /// Tools that only have a name and a command.
    fn named_tools(count: usize) -> crate::tools::ToolsFile {
        let exe = std::env::current_exe().unwrap();
        let tool = |index| {
            format!(
                "[[tool]]\nname = \"Tool {index}\"\ncommand = '\"{}\" ${{input}}'\n",
                exe.display()
            )
        };
        crate::tools::ToolsFile::parse(&(1..=count).map(tool).collect::<String>())
    }

    /// A tool of each kind the menus tell apart: for SDR images, for HDR
    /// AVIF images and for any, and one with a problem.
    fn choosy_tools() -> crate::tools::ToolsFile {
        let exe = std::env::current_exe().unwrap();
        let tool = |name: &str, more: &str| {
            format!(
                "[[tool]]\nname = \"{name}\"\ncommand = '\"{}\" ${{input}}'\n{more}\n",
                exe.display()
            )
        };
        let sdr = "accepts = [\"sdr\"]\n";
        crate::tools::ToolsFile::parse(
            &[
                tool("Upscale", sdr),
                tool("Shrink", "accepts = [\"hdr avif\"]\n"),
                tool("Any", ""),
                tool("Broken", &format!("{sdr}typo = 1\n")),
            ]
            .concat(),
        )
    }

    /// A thumbnail, by which Theia knows an image as SDR or HDR.
    fn thumb(hdr_file: bool) -> crate::views::Thumb {
        crate::views::Thumb::Ready {
            facts: crate::thumbs::Facts {
                size: [512, 288],
                peak: 1.0,
                relative: true,
                hdr_file,
            },
            drawable: true,
        }
    }

    /// The plugin or tool the views asked to run.
    fn launched(actions: &[Action]) -> Option<&Launch> {
        actions.iter().find_map(|action| match action {
            Action::Run(launch) => Some(launch),
            _ => None,
        })
    }

    /// A right-click on the image opens the ⋯ menu at the pointer, in full
    /// screen too. Its first rows are for the image's file; each closes it,
    /// as the keys and a click elsewhere do.
    #[test]
    fn a_right_click_on_the_image_opens_the_menu() {
        use egui::PointerButton::{Primary, Secondary};

        let tools = named_tools(2);
        for fullscreen in [false, true] {
            let (mut session, input) = viewing_one_image();
            let mut views = Views::new();
            views.fullscreen = fullscreen;
            let image = pos2(500.0, 300.0);
            views.frame(&mut session, &tools, None);
            let open = |views: &mut Views, session: &mut crate::session::Session| {
                assert!(!menu_open(&views.ctx));
                views.click(session, &tools, image, Secondary);
                assert!(menu_open(&views.ctx), "in full screen: {fullscreen}");
                let area = views.ctx.memory(|memory| memory.area_rect(image_menu_id()));
                assert_eq!(area.expect("the menu").min, image, "at the pointer");
            };

            open(&mut views, &mut session);
            let row = views.text(explorer_label()).expect("the row");
            let actions = views.click(&mut session, &tools, row, Primary);
            assert_eq!(actions, [Action::ShowInExplorer(vec![input.clone()])]);
            assert!(!menu_open(&views.ctx));

            open(&mut views, &mut session);
            let row = views.text("Copy path").expect("the row");
            assert_eq!(views.click(&mut session, &tools, row, Primary), []);
            assert_eq!(views.copied, [input.display().to_string()]);
            assert!(!menu_open(&views.ctx));

            let to_bin = [Action::MoveToBin(vec![input.clone()])];
            open(&mut views, &mut session);
            let row = views.text(&recycle::label()).expect("the row");
            assert_eq!(views.click(&mut session, &tools, row, Primary), to_bin);
            assert!(!menu_open(&views.ctx));

            open(&mut views, &mut session);
            assert_eq!(views.frame(&mut session, &tools, Some(Key::Delete)), to_bin);
            assert!(!menu_open(&views.ctx));

            open(&mut views, &mut session);
            let actions = views.frame(&mut session, &tools, Some(Key::Num5));
            assert!(
                matches!(
                    &actions[..],
                    [Action::Run(launch)] if launch.target == Target::Tool(tools.id(1))
                ),
                "{actions:?}"
            );
            assert!(!menu_open(&views.ctx));

            // T and Esc only close it, and so does a click elsewhere.
            for key in [Key::T, Key::Escape] {
                open(&mut views, &mut session);
                assert_eq!(views.frame(&mut session, &tools, Some(key)), []);
                assert!(!menu_open(&views.ctx), "{key:?}");
                assert_eq!(session.page, Page::Image);
            }
            open(&mut views, &mut session);
            views.click(&mut session, &tools, pos2(300.0, 200.0), Primary);
            assert!(!menu_open(&views.ctx));
            assert!(session.viewport.is_fit());

            // Another right-click moves it.
            open(&mut views, &mut session);
            views.click(&mut session, &tools, pos2(200.0, 200.0), Secondary);
            let area = views
                .ctx
                .memory(|memory| memory.area_rect(image_menu_id()))
                .expect("the menu");
            assert!(menu_open(&views.ctx));
            assert_eq!(area.min, pos2(200.0, 200.0));
        }
    }

    /// Where the bar has no Details button, in a narrow window and in full
    /// screen, the ⋯ menu has Details, and I works there too.
    #[test]
    fn the_menu_has_details_where_the_bar_has_none() {
        let tools = named_tools(1);
        let (mut session, _) = viewing_one_image();
        let mut views = Views::new();
        let open = |views: &mut Views, session: &mut crate::session::Session| {
            views.frame(session, &tools, Some(Key::T));
            views.frame(session, &tools, None);
            views.frame(session, &tools, None);
            assert!(menu_open(&views.ctx));
        };
        views.frame(&mut session, &tools, None);
        open(&mut views, &mut session);
        assert!(views.text("Details").is_none(), "the bar has its button");
        views.frame(&mut session, &tools, Some(Key::T));
        assert!(!menu_open(&views.ctx));

        views.size.x = 929.0;
        for details_open in [true, false] {
            open(&mut views, &mut session);
            // The sidebar has the word too, further to the right.
            let row = views.text("Details").expect("the row");
            views.click(&mut session, &tools, row, egui::PointerButton::Primary);
            assert_eq!(session.details_open, details_open);
            assert!(!menu_open(&views.ctx));
        }
        open(&mut views, &mut session);
        views.frame(&mut session, &tools, Some(Key::I));
        assert!(session.details_open);
        assert!(!menu_open(&views.ctx));
    }

    /// The ⋯ menu stays inside the window, whichever way it opens. All of it
    /// shows where there is room. In the smallest window it scrolls, by the
    /// wheel or its scroll bar, and it opens at its top again.
    #[test]
    fn a_short_window_scrolls_the_menu() {
        use egui::PointerButton::{Primary, Secondary};

        let tools = named_tools(6);
        let (mut session, _) = viewing_one_image();
        let mut views = Views::new();
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, None);
        for row in [explorer_label(), "Tool 6", "Edit tools…"] {
            assert!(views.text(row).is_some(), "{row}: {:?}", views.texts);
        }
        views.frame(&mut session, &tools, Some(Key::T));

        views.size = vec2(720.0, 480.0);
        views.frame(&mut session, &tools, None);
        for by_key in [true, false] {
            let id = if by_key { menu_id() } else { image_menu_id() };
            let open = |views: &mut Views, session: &mut crate::session::Session| {
                if by_key {
                    views.frame(session, &tools, Some(Key::T));
                    views.frame(session, &tools, None);
                    views.frame(session, &tools, None);
                } else {
                    views.click(session, &tools, pos2(600.0, 440.0), Secondary);
                }
                assert!(Popup::is_id_open(&views.ctx, id));
                let area = views.ctx.memory(|memory| memory.area_rect(id)).unwrap();
                // Under its button, which it never covers, or anywhere in
                // the window from a right-click.
                let top = if by_key { 56.0 } else { 0.0 };
                let bottom = if by_key { 472.0 } else { 480.0 };
                let space = Rect::from_min_max(pos2(0.0, top), pos2(720.0, bottom));
                assert!(space.contains_rect(area), "{area:?} by key: {by_key}");
                area
            };
            let area = open(&mut views, &mut session);
            assert!(views.text("Details").is_some(), "its first row shows");
            assert!(views.text("Edit tools…").is_none(), "its last doesn't");

            // The wheel scrolls it to its end, and nothing zooms.
            let middle = area.center();
            views.events(
                &mut session,
                &tools,
                vec![egui::Event::PointerMoved(middle)],
            );
            for _ in 0..40 {
                let wheel = egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, -3.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                };
                views.events(&mut session, &tools, vec![wheel]);
            }
            assert!(session.viewport.is_fit());
            assert!(views.text("Details").is_none(), "scrolled");
            // A click on the scroll bar's end leaves it open.
            let bar = pos2(area.right() - 16.0, area.bottom() - 16.0);
            views.click(&mut session, &tools, bar, Primary);
            assert!(menu_open(&views.ctx), "a click on the scroll bar");
            assert!(views.text("Edit tools…").is_some(), "its last row");

            // It opens at its top again.
            views.frame(&mut session, &tools, Some(Key::T));
            assert!(!menu_open(&views.ctx));
            open(&mut views, &mut session);
            assert!(views.text("Details").is_some(), "back at its top");
            views.frame(&mut session, &tools, Some(Key::T));
        }
    }

    /// The image shown is known by itself, before its thumbnail is made.
    /// One just stepped to isn't taken for it, though the frame still holds
    /// the image shown before.
    #[test]
    fn the_image_shown_is_known_by_itself() {
        use crate::views::Current;

        let asset = "../../test_assets/hdr-chart-pq.png";
        let shown = Path::new(env!("CARGO_MANIFEST_DIR")).join(asset);
        let loaded = crate::loader::decode(&shown).unwrap();
        let (mut session, other) = viewing_one_image();
        let mut library = crate::library::Library::default();
        let thumbs = std::collections::HashMap::new();
        let frame = Frame {
            current: Current::Ready(&loaded),
            ..Frame::test(&mut session, &mut library, &thumbs)
        };
        assert_eq!(frame.kind_of(&shown).hdr, Some(true));
        assert_eq!(frame.kind_of(&other).hdr, None);
    }

    /// A plugin or tool that doesn't take the image is greyed in the ⋯
    /// menu: its row says what it is for, its tooltip why, and neither a
    /// click nor its number does anything or closes the menu. One Theia
    /// can't judge yet isn't greyed, and a tool's problem comes first.
    #[test]
    fn a_row_for_other_images_is_greyed() {
        let tools = choosy_tools();
        let (mut session, input) = viewing_one_image();
        let mut views = Views::new();
        let open = |views: &mut Views, session: &mut crate::session::Session| {
            views.frame(session, &tools, Some(Key::T));
            views.frame(session, &tools, None);
            views.frame(session, &tools, None);
            assert!(menu_open(&views.ctx));
        };
        views.frame(&mut session, &tools, None);

        // Not read yet: only its format, JPEG XR, tells.
        open(&mut views, &mut session);
        assert_eq!(views.greyed, ["Shrink", "Only for HDR AVIF images"]);
        views.frame(&mut session, &tools, Some(Key::T));

        views.thumbs.insert(input.clone(), thumb(true));
        open(&mut views, &mut session);
        let greyed = [
            "SDR to HDR…",
            "Only for SDR images",
            "Upscale",
            "Only for SDR images",
            "Shrink",
            "Only for HDR AVIF images",
        ];
        assert_eq!(views.greyed, greyed);
        let problem = "Can't run: Unknown key “typo”";
        let mut texts = views.texts.iter().map(|(text, _)| text);
        assert!(texts.any(|text| text.starts_with(problem)), "Broken's");
        let row = views.text("Upscale").expect("its row");
        let actions = views.click(&mut session, &tools, row, egui::PointerButton::Primary);
        assert_eq!(actions, []);
        for key in [Key::Num3, Key::Num4, Key::Num5] {
            assert_eq!(views.frame(&mut session, &tools, Some(key)), [], "{key:?}");
        }
        assert!(session.dialog.is_none());
        assert!(menu_open(&views.ctx), "its rows still say why");
        views.hover(&mut session, &tools, row);
        let why = "This is an HDR JPEG XR, and Upscale takes only SDR images.";
        assert!(views.text(why).is_some(), "{:?}", views.texts);
        let actions = views.frame(&mut session, &tools, Some(Key::Num6));
        let any = Target::Tool(tools.id(2));
        assert_eq!(launched(&actions).map(|launch| &launch.target), Some(&any));
        assert!(!menu_open(&views.ctx));

        views.thumbs.insert(input, thumb(false));
        open(&mut views, &mut session);
        let greyed = [
            "SDR JPEG…",
            "Only for HDR images",
            "Ultra HDR…",
            "Only for HDR images",
            "Shrink",
            "Only for HDR AVIF images",
        ];
        assert_eq!(views.greyed, greyed);
        let actions = views.frame(&mut session, &tools, Some(Key::Num4));
        let upscale = Target::Tool(tools.id(0));
        assert_eq!(
            launched(&actions).map(|launch| &launch.target),
            Some(&upscale)
        );
    }

    /// The library's right-click menu greys the same rows. It has names
    /// only, so a greyed one says why in its tooltip, and a click on it
    /// leaves the menu open.
    #[test]
    fn the_librarys_menu_greys_the_same_rows() {
        use egui::PointerButton::{Primary, Secondary};

        use crate::library::{ImageFile, Library, Listing, Place};

        let tools = choosy_tools();
        let folder = PathBuf::from("shots");
        let input = folder.join("a.jxr");
        let mut views = Views::new();
        views.thumbs.insert(input.clone(), thumb(true));
        views.library = Library {
            opened: vec![folder.clone()],
            place: Place::Folder(folder.clone()),
            ..Library::default()
        };
        views.library.listing = Some(Listing {
            place: Place::Folder(folder),
            folders: Vec::new(),
            recent: Vec::new(),
            images: vec![ImageFile {
                path: input.clone(),
                size: 0,
                modified: 0,
            }]
            .into(),
            error: None,
        });
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.page = Page::Library;
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, None);
        let open = |views: &mut Views, session: &mut crate::session::Session| {
            assert!(views.text("Copy path").is_none());
            views.click(session, &tools, pos2(120.0, 200.0), Secondary);
            assert!(views.text("Copy path").is_some(), "{:?}", views.texts);
        };

        open(&mut views, &mut session);
        assert_eq!(views.greyed, ["SDR to HDR…", "Upscale", "Shrink"]);
        let row = views.text("Shrink").expect("its row");
        assert_eq!(views.click(&mut session, &tools, row, Primary), []);
        assert!(views.text("Copy path").is_some(), "it stays open");
        views.hover(&mut session, &tools, row);
        let why = "This is an HDR JPEG XR, and Shrink takes only HDR AVIF images.";
        assert!(views.text(why).is_some(), "{:?}", views.texts);

        // The others close it as before, one with a problem too.
        let row = views.text("Any").expect("its row");
        let actions = views.click(&mut session, &tools, row, Primary);
        let launch = launched(&actions).expect("it runs");
        assert_eq!(launch.target, Target::Tool(tools.id(2)));
        assert_eq!(launch.input, input);
        open(&mut views, &mut session);
        let row = views.text("Broken").expect("its row");
        assert_eq!(views.click(&mut session, &tools, row, Primary), []);
        assert!(views.text("Copy path").is_none());
    }

    /// An image Theia finishes reading while a dialog is open may turn out
    /// to be one its plugin or tool doesn't take. Then Enter does nothing,
    /// and the button says why.
    #[test]
    fn the_dialog_says_when_the_image_isnt_for_it() {
        let exe = std::env::current_exe().unwrap();
        let tools = crate::tools::ToolsFile::parse(&format!(
            "[[tool]]\nname = \"Upscale\"\ncommand = '\"{}\" ${{input}}'\naccepts = [\"sdr\"]\n\
             [[tool.setting]]\nkey = \"scale\"\ndefault = 2\nmin = 1\nmax = 4\n",
            exe.display()
        ));
        for (key, button, takes_hdr, why) in [
            (
                Key::Num1,
                "Convert",
                true,
                "This is an SDR JPEG XR, and SDR JPEG takes only HDR images.",
            ),
            (
                Key::Num4,
                "Run",
                false,
                "This is an HDR JPEG XR, and Upscale takes only SDR images.",
            ),
        ] {
            let (mut session, input) = viewing_one_image();
            let mut views = Views::new();
            views.frame(&mut session, &tools, None);
            views.frame(&mut session, &tools, Some(Key::T));
            views.frame(&mut session, &tools, Some(key));
            assert!(session.dialog.is_some(), "not read yet: {button}");

            views.thumbs.insert(input.clone(), thumb(!takes_hdr));
            views.frame(&mut session, &tools, None);
            let actions = views.frame(&mut session, &tools, Some(Key::Enter));
            assert_eq!(launched(&actions), None);
            assert!(session.dialog.is_some());
            let at = views.text(button).expect("the button");
            views.hover(&mut session, &tools, at);
            assert!(views.text(why).is_some(), "{:?}", views.texts);

            views.thumbs.insert(input, thumb(takes_hdr));
            let actions = views.frame(&mut session, &tools, Some(Key::Enter));
            assert!(launched(&actions).is_some(), "{button}");
        }
    }

    /// T opens the ⋯ menu. 1 to 3 open the dialogs of Theia's own
    /// plugins, and the tools follow from 4: a number runs that tool on the
    /// image, or opens its dialog when it asks for settings. A tool with a
    /// problem doesn't run. Esc closes the menu, staying in the image view.
    #[test]
    fn t_then_a_number_runs_a_tool() {
        use egui::Key;

        use crate::builtins::Plugin;

        let exe = std::env::current_exe().unwrap();
        let tools = crate::tools::ToolsFile::parse(&format!(
            "[[tool]]\nname = \"Missing\"\ncommand = \"theia-no-such-program ${{input}}\"\n\n\
             [[tool]]\nname = \"Old\"\ncommand = \"uv run --script ${{plugins}}/sdr_jpeg.py ${{input}}\"\n\n\
             [[tool]]\nname = \"Here\"\ncommand = '\"{0}\" ${{input}}'\n\n\
             [[tool]]\nname = \"Asks\"\ncommand = '\"{0}\" ${{input}}'\n\
             [[tool.setting]]\nkey = \"scale\"\ndefault = 2\nmin = 1\nmax = 4\n",
            exe.display()
        ));
        assert!(!tools.tools[0].can_run());
        assert!(!tools.tools[1].is_listed(), "the Python plugin's line");
        assert!(tools.tools[2].can_run(), "{:?}", tools.tools[2].problem);
        assert!(tools.tools[3].asks(), "{:?}", tools.tools[3].problem);
        let input = PathBuf::from("shots").join("a.jxr");
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![input.clone()];
        session.page = Page::Image;
        let mut views = Views::new();
        let ran = |actions: &[Action]| {
            launched(actions).map(|launch| {
                assert_eq!(launch.input, input);
                (launch.target.clone(), launch.values.clone())
            })
        };
        // Icons load in the first frames.
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, None);

        views.frame(&mut session, &tools, Some(Key::T));
        assert!(Popup::is_id_open(&views.ctx, menu_id()));
        let actions = views.frame(&mut session, &tools, Some(Key::Num4));
        assert_eq!(ran(&actions), None, "a tool with a problem doesn't run");
        assert!(!Popup::is_id_open(&views.ctx, menu_id()));

        views.frame(&mut session, &tools, Some(Key::T));
        let actions = views.frame(&mut session, &tools, Some(Key::Num5));
        assert_eq!(
            ran(&actions),
            Some((Target::Tool(tools.id(2)), Default::default()))
        );
        assert!(!Popup::is_id_open(&views.ctx, menu_id()));

        // 1: SDR JPEG's dialog, at its defaults; Enter converts.
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num1));
        let dialog = session.dialog.as_ref().expect("the dialog");
        assert_eq!(dialog.target, Target::Plugin(Plugin::SdrJpeg));
        assert_eq!(dialog.input, input);
        views.frame(&mut session, &tools, None);
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        assert_eq!(
            ran(&actions),
            Some((
                Target::Plugin(Plugin::SdrJpeg),
                theia_plugins::sdr_jpeg::Settings::default().values()
            ))
        );
        assert!(session.dialog.is_none());

        // 2: Ultra HDR's. Esc closes it and stays in the image view; Enter
        // converts, at its defaults.
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num2));
        assert_eq!(
            session.dialog.as_ref().map(|dialog| &dialog.target),
            Some(&Target::Plugin(Plugin::UltraHdr))
        );
        views.frame(&mut session, &tools, Some(Key::Escape));
        assert!(session.dialog.is_none());
        assert_eq!(session.page, Page::Image);
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num2));
        views.frame(&mut session, &tools, None);
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        assert_eq!(
            ran(&actions),
            Some((
                Target::Plugin(Plugin::UltraHdr),
                theia_plugins::ultra_hdr::Settings::default().values()
            ))
        );
        assert!(session.dialog.is_none());

        // 3: SDR to HDR's, at its defaults.
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num3));
        assert_eq!(
            session.dialog.as_ref().map(|dialog| &dialog.target),
            Some(&Target::Plugin(Plugin::SdrToHdr))
        );
        views.frame(&mut session, &tools, None);
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        assert_eq!(
            ran(&actions),
            Some((
                Target::Plugin(Plugin::SdrToHdr),
                theia_plugins::sdr_to_hdr::Settings::default().values()
            ))
        );
        assert!(session.dialog.is_none());

        // 6: the tool that asks, at its default.
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num6));
        assert_eq!(
            session.dialog.as_ref().map(|dialog| &dialog.target),
            Some(&Target::Tool(tools.id(3)))
        );
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        assert_eq!(
            ran(&actions),
            Some((
                Target::Tool(tools.id(3)),
                theia_plugins::Values::from([("scale".to_owned(), 2)])
            ))
        );

        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Escape));
        assert!(!Popup::is_id_open(&views.ctx, menu_id()));
        assert_eq!(session.page, Page::Image);
        // Without the menu, 5 runs nothing.
        let actions = views.frame(&mut session, &tools, Some(Key::Num5));
        assert_eq!(ran(&actions), None);
    }

    /// A value typed in the dialog counts once it is in range, and the keys
    /// typed don't reach the page under it: S doesn't turn on SDR preview.
    #[test]
    fn the_dialog_takes_typed_values_and_keeps_keys_from_the_page() {
        use egui::{Event, Key};

        use crate::builtins::Plugin;

        let tools = crate::tools::ToolsFile::default();
        let input = PathBuf::from("shots").join("a.jxr");
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![input.clone()];
        session.page = Page::Image;
        let mut views = Views::new();
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num1));
        views.frame(&mut session, &tools, None);
        let field = egui::Id::new(("plugin dialog value", "quality"));
        views.ctx.memory_mut(|memory| memory.request_focus(field));
        views.frame(&mut session, &tools, None);
        views.events(
            &mut session,
            &tools,
            vec![
                press(Key::Backspace),
                press(Key::Backspace),
                Event::Text("8".to_owned()),
            ],
        );
        // 8 is in range, so it counts already.
        assert_eq!(session.dialog.as_ref().unwrap().values["quality"], 8);
        views.events(
            &mut session,
            &tools,
            vec![press(Key::S), Event::Text("0s".to_owned())],
        );
        assert!(!session.viewing.sdr_preview, "S went to the field");
        let dialog = session.dialog.as_ref().unwrap();
        assert_eq!(dialog.texts["quality"], "80s");
        assert_eq!(dialog.values["quality"], 8, "80s is no value");
        views.events(&mut session, &tools, vec![press(Key::Backspace)]);
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        let launch = launched(&actions).expect("Enter converts");
        assert_eq!(launch.target, Target::Plugin(Plugin::SdrJpeg));
        assert_eq!(launch.values["quality"], 80);
        // Out of the dialog, S is SDR preview again.
        views.frame(&mut session, &tools, Some(Key::S));
        assert!(session.viewing.sdr_preview);
    }

    /// Write to: each plugin starts where it last wrote, the ⋯ menu says
    /// when that is the temporary folder, and the run goes there. A tool
    /// that can't move stays next to the image.
    #[test]
    fn the_dialog_writes_where_it_last_wrote() {
        use egui::Key;

        use crate::builtins::Plugin;

        let exe = std::env::current_exe().unwrap();
        let tools = crate::tools::ToolsFile::parse(&format!(
            "[[tool]]\nname = \"Enhance\"\ncommand = '\"{0}\" ${{input}}'\n\
             [[tool.setting]]\nkey = \"strength\"\ndefault = 60\nmin = 0\nmax = 100\n",
            exe.display()
        ));
        assert!(tools.tools[0].asks(), "{:?}", tools.tools[0].problem);
        let input = PathBuf::from("shots").join("a.jxr");
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![input.clone()];
        session.page = Page::Image;
        let mut views = Views::new();
        views.remembered.save(
            Plugin::SdrJpeg.command(),
            &Default::default(),
            &[(WriteTo::KEY, "temp")],
        );
        views.remembered.save(
            &crate::remembered::tool_section("Enhance"),
            &Default::default(),
            &[(WriteTo::KEY, "temp")],
        );
        let written_to = |actions: &[Action]| launched(actions).map(|launch| launch.write_to);
        views.frame(&mut session, &tools, None);
        views.frame(&mut session, &tools, None);

        // SDR JPEG starts at the temporary folder; Ultra HDR next to the
        // image.
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num1));
        assert_eq!(session.dialog.as_ref().unwrap().write_to, WriteTo::Temp);
        views.frame(&mut session, &tools, None);
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        assert_eq!(written_to(&actions), Some(WriteTo::Temp));
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num2));
        assert_eq!(session.dialog.as_ref().unwrap().write_to, WriteTo::Next);
        views.frame(&mut session, &tools, Some(Key::Escape));

        // Enhance names its own files: it writes next to the image whatever
        // was saved.
        views.frame(&mut session, &tools, Some(Key::T));
        views.frame(&mut session, &tools, Some(Key::Num4));
        assert_eq!(session.dialog.as_ref().unwrap().write_to, WriteTo::Next);
        let actions = views.frame(&mut session, &tools, Some(Key::Enter));
        assert_eq!(written_to(&actions), Some(WriteTo::Next));
    }

    /// A tool added to the file above the one whose dialog is open doesn't
    /// take its place. When the dialog's own tool has gone, Enter runs
    /// nothing and the dialog closes.
    #[test]
    fn the_dialog_keeps_its_tool_when_the_file_changes() {
        use egui::Key;

        let exe = std::env::current_exe().unwrap();
        let asking = |name: &str| {
            format!(
                "[[tool]]\nname = \"{name}\"\ncommand = '\"{}\" ${{input}}'\n\
                 [[tool.setting]]\nkey = \"strength\"\ndefault = 60\nmin = 0\nmax = 100\n",
                exe.display()
            )
        };
        let before = crate::tools::ToolsFile::parse(&asking("Enhance"));
        for (after, runs) in [
            (asking("New tool") + &asking("Enhance"), Some("Enhance")),
            (asking("New tool"), None),
        ] {
            let after = crate::tools::ToolsFile::parse(&after);
            let (mut session, _) = viewing_one_image();
            let mut views = Views::new();
            views.frame(&mut session, &before, None);
            views.frame(&mut session, &before, None);
            views.frame(&mut session, &before, Some(Key::T));
            views.frame(&mut session, &before, Some(Key::Num4));
            assert!(session.dialog.is_some());
            views.frame(&mut session, &before, None);
            let actions = views.frame(&mut session, &after, Some(Key::Enter));
            let ran = launched(&actions).map(|launch| match &launch.target {
                Target::Tool(id) => after.get(id).expect("a tool of the file").name.as_str(),
                Target::Plugin(plugin) => plugin.name(),
            });
            assert_eq!(ran, runs);
            assert!(session.dialog.is_none());
        }
    }

    /// K keeps the newest notice's file in the temporary folder, and does
    /// nothing while the dialog is open.
    #[test]
    fn k_keeps_the_newest_file() {
        let tools = crate::tools::ToolsFile::default();
        let mut session = crate::session::Session::new(theia_core::color::Viewing::default());
        session.files = vec![PathBuf::from("shots").join("a.jxr")];
        session.page = Page::Image;
        let mut views = Views::new();
        views.runs = vec![
            RunView {
                id: 1,
                ..trial(Keeping::Ready)
            },
            RunView {
                id: 2,
                ..trial(Keeping::Ready)
            },
            RunView {
                id: 3,
                ..trial(Keeping::Kept)
            },
            RunView {
                id: 4,
                ..run(Some(End::Done))
            },
        ];
        views.frame(&mut session, &tools, None);
        let actions = views.frame(&mut session, &tools, Some(egui::Key::K));
        assert_eq!(actions, [Action::KeepRun(2)]);
        // In the dialog K is a letter typed, not Keep.
        session.dialog = Some(crate::session::Dialog {
            target: Target::Plugin(crate::builtins::Plugin::SdrJpeg),
            input: session.files[0].clone(),
            values: Default::default(),
            texts: Default::default(),
            copied: false,
            write_to: WriteTo::Temp,
        });
        let actions = views.frame(&mut session, &tools, Some(egui::Key::K));
        assert!(!actions.contains(&Action::KeepRun(2)), "{actions:?}");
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
