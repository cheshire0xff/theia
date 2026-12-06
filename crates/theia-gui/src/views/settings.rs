//! Settings (docs/design/README.md, Settings): a view of its own behind
//! the gear, under the same top bar. Its one section so far is Tools: the
//! tools file, each tool as read with its problem, and the arguments the
//! picked tool would get for the current image.

use std::path::Path;
use std::time::Duration;

use egui::{
    Color32, CornerRadius, CursorIcon, Frame as Panel, Key, Margin, Modifiers, PointerButton, Rect,
    Response, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2,
};

use super::tools::{explorer_label, solid, truncated};
use super::top_bar;
use super::{Action, Frame};
use crate::folder;
use crate::icons::Icon;
use crate::theme::{self, Accent, tone};
use crate::tools::{self, Tool};
use crate::widgets;

/// The page's column at its widest.
const MAX_WIDTH: f32 = 1120.0;
/// The "In a command" column beside the tools, when there is room.
const ASIDE_WIDTH: f32 = 300.0;
const NAME_WIDTH: f32 = 168.0;

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>) {
    keys(ui.ctx(), frame);
    let compare = top_bar::Compare {
        marks: frame.session.mark_count(),
        missing: frame.session.start_comparing_missing(),
    };
    top_bar::show(
        ui,
        frame,
        None,
        compare,
        true,
        |ui, _| {
            widgets::label(ui, "Settings", theme::strong(theme::HEADING), tone::TEXT);
        },
        |_, _, _| {},
    );
    // The tools file is read again when it changes, as it is saved beside
    // this page.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    egui::CentralPanel::default()
        .frame(Panel::NONE.fill(tone::PAGE))
        .show(ui, |ui| {
            widgets::scroll(
                ui,
                egui::ScrollArea::vertical().auto_shrink([false, false]),
                |ui| page(ui, frame),
            );
        });
}

/// Esc and mouse back go back to where Settings was opened from.
fn keys(ctx: &egui::Context, frame: &mut Frame<'_>) {
    if frame.library.go_to.open {
        return;
    }
    let focused = frame.control_focused || ctx.egui_wants_keyboard_input();
    let back = (!focused
        && !egui::Popup::is_any_open(ctx)
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)))
        || ctx.input(|input| input.pointer.button_pressed(PointerButton::Extra1));
    if back {
        frame.session.leave_settings();
    }
}

/// A centred column, the tools beside "In a command" when there is room
/// for both, one above the other when not.
fn page(ui: &mut Ui, frame: &mut Frame<'_>) {
    let full = ui.available_width();
    let width = full.min(MAX_WIDTH);
    ui.horizontal_top(|ui| {
        ui.add_space(((full - width) / 2.0).max(0.0));
        Panel::NONE
            .inner_margin(Margin {
                left: 32,
                right: 32,
                top: 28,
                bottom: 48,
            })
            .show(ui, |ui| {
                let inner = width - 64.0;
                ui.set_width(inner);
                if inner >= 900.0 {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 32.0;
                        let tools_width = inner - 32.0 - ASIDE_WIDTH;
                        ui.vertical(|ui| {
                            ui.set_width(tools_width);
                            tools_section(ui, frame, tools_width);
                        });
                        ui.vertical(|ui| {
                            ui.set_width(ASIDE_WIDTH);
                            ui.add_space(6.0);
                            in_a_command(ui, frame.accent);
                        });
                    });
                } else {
                    // Top down: the panel takes the row's layout.
                    ui.vertical(|ui| {
                        tools_section(ui, frame, inner);
                        ui.add_space(32.0);
                        in_a_command(ui, frame.accent);
                    });
                }
            });
    });
}

fn paragraph(ui: &mut Ui, text: &str, size: f32) {
    ui.add(egui::Label::new(RichText::new(text).size(size).color(tone::MUTED)).wrap());
}

fn tools_section(ui: &mut Ui, frame: &mut Frame<'_>, width: f32) {
    let accent = frame.accent;
    ui.spacing_mut().item_spacing.y = 16.0;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        widgets::label(ui, "Tools", theme::strong(20.0), tone::TEXT);
        paragraph(
            ui,
            "Tools run on the image you're viewing, from Tools (T) in the image view or the \
             library's right-click menu. Each is a command line in a file you edit, and Theia \
             reads it again when you save. For anything more, such as asking for settings or \
             running several programs, write a script and run it from the command.",
            theme::BODY,
        );
    });
    file_row(ui, frame, width);
    let file = frame.tools;
    if let Some(problem) = &file.problem {
        problem_line(
            ui,
            &format!("The tools file has a problem. {problem}"),
            width,
        );
    } else if file.tools.is_empty() {
        paragraph(ui, "No tools yet: add them to the tools file.", theme::BODY);
    }
    let input = frame.session.current().map(Path::to_owned);
    let picked = frame
        .session
        .settings_tool
        .filter(|index| *index < file.tools.len());
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (index, tool) in file.tools.iter().enumerate() {
            let expanded = picked == Some(index);
            let clicked = tool_entry(ui, accent, tool, expanded, input.as_deref(), width);
            if clicked {
                frame.session.settings_tool = (!expanded).then_some(index);
            }
        }
    });
}

/// The file's path in a field, Edit tools file and Show in Explorer.
fn file_row(ui: &mut Ui, frame: &mut Frame<'_>, width: f32) {
    let accent = frame.accent;
    let path = frame.tools.path.clone();
    let shown = path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "No config folder: the tools file can't be kept".to_owned());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let buttons = text_width(ui, "Edit tools file", theme::strong(theme::BODY))
            + 32.0
            + text_width(ui, explorer_label(), theme::text(theme::BODY))
            + 32.0;
        let field_width = (width - buttons).max(160.0);
        let (rect, response) = ui.allocate_exact_size(vec2(field_width, 34.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::FIELD);
        let text = truncated(
            ui,
            &shown,
            theme::numbers(),
            tone::MUTED,
            field_width - 24.0,
        );
        ui.painter().galley(
            pos2(rect.left() + 12.0, rect.center().y - text.size().y / 2.0),
            text,
            tone::MUTED,
        );
        response.on_hover_text("The tools file");
        if path.is_some() {
            if solid(ui, accent, "Edit tools file")
                .on_hover_text("Open tools.toml in its default editor")
                .clicked()
            {
                frame.actions.push(Action::EditToolsFile);
            }
            if widgets::text_button(ui, accent, explorer_label(), None)
                .on_hover_text("Show tools.toml in its folder")
                .clicked()
                && let Some(path) = path
            {
                frame.actions.push(Action::ShowInExplorer(vec![path]));
            }
        }
    });
}

fn text_width(ui: &Ui, text: &str, font: egui::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER)
        .size()
        .x
}

/// A warning with its icon, wrapped.
fn problem_line(ui: &mut Ui, text: &str, width: f32) {
    ui.horizontal_top(|ui| {
        // Before the icon: set_max_width puts the cursor back at the row's
        // start, and set after it the text would cover the icon.
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
        Icon::Warning.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(14.0)),
            tone::WARN,
        );
        ui.add(egui::Label::new(RichText::new(text).size(theme::SMALL).color(tone::WARN)).wrap());
    });
}

/// A tool's row, and under it while expanded what it runs. Returns whether
/// the row was clicked.
fn tool_entry(
    ui: &mut Ui,
    accent: Accent,
    tool: &Tool,
    expanded: bool,
    input: Option<&Path>,
    width: f32,
) -> bool {
    let fill = if expanded {
        tone::PANEL
    } else {
        Color32::TRANSPARENT
    };
    let mut clicked = false;
    Panel::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            let response = tool_row(ui, accent, tool, expanded, width);
            clicked = response.clicked();
            if expanded {
                arguments(ui, accent, tool, input, width);
            }
        });
    clicked
}

/// The name, the command in mono with its problem under it, an "Own
/// window" pill for a detached tool, and a chevron.
fn tool_row(ui: &mut Ui, accent: Accent, tool: &Tool, expanded: bool, width: f32) -> Response {
    let height = if tool.problem.is_some() { 64.0 } else { 52.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if response.hovered() && !expanded {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), tone::HOVER);
    }
    let left = rect.left() + 12.0;
    let mut right = rect.right() - 12.0;
    let chevron = if expanded { Icon::DropDown } else { Icon::Next };
    chevron.paint(
        ui,
        Rect::from_center_size(pos2(right - 8.0, rect.center().y), Vec2::splat(16.0)),
        tone::MUTED,
    );
    right -= 28.0;
    if tool.detached {
        let pill =
            ui.painter()
                .layout_no_wrap("Own window".to_owned(), theme::strong(12.0), tone::MUTED);
        let pill_rect = Rect::from_min_size(
            pos2(right - pill.size().x - 20.0, rect.center().y - 11.0),
            vec2(pill.size().x + 20.0, 22.0),
        );
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::same(11), tone::OUTLINE);
        ui.painter()
            .galley(pill_rect.center() - pill.size() / 2.0, pill, tone::MUTED);
        // From the row's id, as two tools can share a name.
        ui.interact(pill_rect, response.id.with("own window"), Sense::hover())
            .on_hover_text("detached = true: Theia starts it and doesn't wait");
        right = pill_rect.left() - 12.0;
    }
    let first_line = if tool.problem.is_some() {
        rect.top() + 12.0
    } else {
        rect.center().y - 9.0
    };
    let name = truncated(
        ui,
        &tool.name,
        theme::strong(theme::BODY),
        tone::TEXT,
        NAME_WIDTH,
    );
    ui.painter()
        .galley(pos2(left, first_line), name, tone::TEXT);
    let command_left = left + NAME_WIDTH + 12.0;
    let command_width = right - command_left;
    let command = truncated(
        ui,
        &tool.command,
        theme::numbers(),
        tone::MUTED,
        command_width,
    );
    ui.painter()
        .galley(pos2(command_left, first_line + 1.0), command, tone::MUTED);
    if let Some(problem) = &tool.problem {
        let y = first_line + 22.0;
        Icon::Warning.paint(
            ui,
            Rect::from_min_size(pos2(command_left, y + 2.0), Vec2::splat(14.0)),
            tone::WARN,
        );
        let text = truncated(
            ui,
            problem,
            theme::text(theme::SMALL),
            tone::WARN,
            command_width - 20.0,
        );
        ui.painter()
            .galley(pos2(command_left + 20.0, y), text, tone::WARN);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(2.0, accent.color),
            egui::StrokeKind::Inside,
        );
    }
    let hint = match &tool.problem {
        Some(problem) => format!("{}: {problem}", tool.name),
        None => format!("{}: show the arguments it gets", tool.name),
    };
    response
        .on_hover_text(hint)
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// For the current image: the program as found, each argument in its own
/// box, filled-in ones in the accent, and where the output goes.
fn arguments(ui: &mut Ui, accent: Accent, tool: &Tool, input: Option<&Path>, width: f32) {
    // Under the command, past the name's column.
    let left = 12.0 + NAME_WIDTH + 12.0;
    ui.horizontal_top(|ui| {
        ui.add_space(left);
        ui.vertical(|ui| {
            let inner = width - left - 40.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 10.0;
            let Some(input) = input else {
                paragraph(
                    ui,
                    "Open an image to see the arguments this tool gets for it.",
                    theme::SMALL,
                );
                return;
            };
            let preview = match tools::preview(tool, input) {
                Ok(preview) => preview,
                Err(problem) => {
                    problem_line(ui, &problem, inner);
                    return;
                }
            };
            paragraph(
                ui,
                &format!("For {}, it runs:", folder::file_name(input)),
                theme::SMALL,
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                match &preview.program {
                    Ok(program) => chip(
                        ui,
                        &program.display().to_string(),
                        tone::TEXT,
                        "The program, found on PATH or by its path",
                        inner,
                    ),
                    // The program as written, in the warning tone; the
                    // row above says why.
                    Err(problem) => {
                        let written = tools::split(&tool.command)
                            .ok()
                            .and_then(|words| words.into_iter().next())
                            .unwrap_or_default();
                        chip(ui, &written, tone::WARN, problem, inner);
                    }
                }
                for (text, filled) in &preview.args {
                    let (color, hint) = if *filled {
                        (accent.color, "Filled in")
                    } else {
                        (tone::MUTED, "As written")
                    };
                    chip(ui, text, color, hint, inner);
                }
            });
            let note = match (&preview.output, tool.detached) {
                (_, true) => {
                    "Theia starts it and doesn't wait, so there is no output to compare.".to_owned()
                }
                (Some(_), false) => "Output".to_owned(),
                (None, false) => "It names no output, so there is nothing to compare.".to_owned(),
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(note).size(theme::SMALL).color(tone::MUTED));
                if let (Some(output), false) = (&preview.output, tool.detached) {
                    ui.label(
                        RichText::new(output.display().to_string())
                            .font(theme::numbers())
                            .color(tone::TEXT),
                    );
                }
            });
            ui.add_space(6.0);
        });
    });
}

/// One argument in a field-toned box, in mono. Its size is known before it
/// is placed, so the row wraps before it rather than running past the edge;
/// an argument wider than the row wraps inside its box.
fn chip(ui: &mut Ui, text: &str, color: Color32, hint: &str, max_width: f32) {
    let text = if text.is_empty() { "\"\"" } else { text };
    let margin = vec2(8.0, 3.0);
    let galley = ui.painter().layout(
        text.to_owned(),
        theme::numbers(),
        color,
        (max_width - 2.0 * margin.x).max(40.0),
    );
    let (rect, response) = ui.allocate_exact_size(galley.size() + 2.0 * margin, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), tone::FIELD);
    ui.painter().galley(rect.min + margin, galley, color);
    response.on_hover_text(hint);
}

/// The placeholders and a tool's keys, and that no shell runs a command.
fn in_a_command(ui: &mut Ui, accent: Accent) {
    ui.spacing_mut().item_spacing.y = 12.0;
    widgets::label(
        ui,
        "In a command",
        theme::strong(theme::HEADING),
        tone::TEXT,
    );
    table(
        ui,
        "placeholders",
        &[
            ("${input}", "The image's full path"),
            ("${input.dir}", "Its folder"),
            ("${input.name}", "Its file name"),
            ("${input.stem}", "Its name without the extension"),
            ("${input.ext}", "Its extension, without the dot"),
            ("${output} …", "The same, for the tool's output"),
            ("$$", "A $ sign"),
        ],
        accent.color,
    );
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, tone::LINE),
    );
    table(
        ui,
        "keys",
        &[
            ("name", "The name in the Tools menu"),
            ("command", "The program, then its arguments"),
            (
                "output",
                "Where it writes: Compare opens it, and Theia never lets it be the image itself",
            ),
            (
                "detached",
                "true for apps with their own window: Theia starts them and doesn't wait",
            ),
        ],
        tone::TEXT,
    );
    paragraph(
        ui,
        "No shell runs the command. Quotes keep words together, and a filled-in path stays \
         one argument, spaces and all.",
        theme::SMALL,
    );
}

/// Two columns: mono codes, then what they mean, wrapped.
fn table(ui: &mut Ui, id: &str, rows: &[(&str, &str)], code_color: Color32) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing(vec2(16.0, 8.0))
        .show(ui, |ui| {
            for (code, text) in rows {
                ui.label(
                    RichText::new(*code)
                        .font(theme::numbers())
                        .color(code_color),
                );
                ui.add(
                    egui::Label::new(RichText::new(*text).size(theme::SMALL).color(tone::MUTED))
                        .wrap(),
                );
                ui.end_row();
            }
        });
}
