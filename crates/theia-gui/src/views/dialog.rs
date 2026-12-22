//! The plugin dialog (docs/design/README.md, Plugins; step 10b): Theia's
//! own plugins, and tools of tools.toml that declare settings, ask for
//! them here before they run. Each setting is a slider with its value
//! typed beside it; under them, the file it writes, named after the
//! settings; then Copy command, which gives the `theia-cli` line for these
//! settings, Reset, Cancel and Convert (Run for a tool).
//!
//! It opens in the middle of the dimmed window, over any page. Values
//! start where they were left, saved in plugins.toml when it runs. While it
//! shows, keys go to it alone: [`hold_keys`] keeps them from the page.
//!
//! Since 2026-12-22 Write to, above the box, sends the file next to the
//! image or to the temporary folder, for trying settings
//! ([`crate::temp_folder`]); each plugin and tool remembers its choice.

use std::path::{MAIN_SEPARATOR, Path, PathBuf};

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Event, EventFilter, Frame as Panel, Id, Key,
    Layout, Margin, Modifiers, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextEdit, Ui,
    Vec2, pos2, vec2,
};
use theia_plugins::{Page, Setting, Values};

use super::tools::truncated;
use super::{Action, Frame};
use crate::builtins;
use crate::folder;
use crate::icons::Icon;
use crate::remembered;
use crate::session::{Dialog, Target};
use crate::temp_folder::{self, WriteTo};
use crate::theme::{self, Accent, tone};
use crate::tools;
use crate::widgets;

const WIDTH: f32 = 480.0;

/// Open the dialog of `target` for `input`, with the values last chosen.
pub fn open(frame: &mut Frame<'_>, target: Target, input: PathBuf) {
    let values = match target {
        Target::Plugin(plugin) => plugin.start(frame.remembered),
        Target::Tool(index) => match frame.tools.tools.get(index) {
            Some(tool) => {
                let section = remembered::tool_section(&tool.name);
                tool.page()
                    .start(|key| frame.remembered.number(&section, key))
            }
            None => return,
        },
    };
    let write_to = write_to(frame, target);
    frame.session.dialog = Some(Dialog {
        target,
        input,
        values,
        texts: Default::default(),
        copied: false,
        write_to,
    });
}

/// Where the plugin or tool of `target` writes, as its dialog last chose:
/// next to the image unless it was the temporary folder. A tool that can't
/// write there writes next to the image.
pub fn write_to(frame: &Frame<'_>, target: Target) -> WriteTo {
    let section = match target {
        Target::Plugin(plugin) => plugin.section().to_owned(),
        Target::Tool(index) => match frame.tools.tools.get(index) {
            Some(tool) if tools::temp_blocked(tool).is_none() => {
                remembered::tool_section(&tool.name)
            }
            _ => return WriteTo::Next,
        },
    };
    WriteTo::from_text(frame.remembered.text(&section, WriteTo::KEY))
}

/// Take the keys pressed this frame away while the dialog shows, so the
/// page under it doesn't act on them; [`show`] gives them back to the
/// dialog.
pub fn hold_keys(ctx: &egui::Context) -> Vec<Event> {
    ctx.input_mut(|input| {
        let (keys, rest) = std::mem::take(&mut input.events)
            .into_iter()
            .partition(|event| {
                matches!(
                    event,
                    Event::Key { .. }
                        | Event::Text(_)
                        | Event::Copy
                        | Event::Cut
                        | Event::Paste(_)
                        | Event::Ime(_)
                )
            });
        input.events = rest;
        keys
    })
}

/// What the dialog shows for its target this frame.
struct Shown {
    title: String,
    page: Page,
    /// Convert or Run.
    action: &'static str,
    /// Why it can't run, such as a tool's program not found.
    blocked: Option<String>,
    /// Why it can't write to the temporary folder, for a tool that can't.
    temp_blocked: Option<String>,
}

/// The dialog, when one is open.
pub fn show(ui: &mut Ui, frame: &mut Frame<'_>, held: Vec<Event>) {
    let Some(mut dialog) = frame.session.dialog.take() else {
        return;
    };
    let ctx = ui.ctx().clone();
    ctx.input_mut(|input| input.events.extend(held));
    let Some(shown) = shown(frame, &dialog) else {
        return;
    };
    let accent = frame.accent;
    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - 32.0).max(280.0);
    let mut close = false;
    let mut run = false;
    egui::Modal::new(Id::new("plugin dialog"))
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(
            Panel::NONE
                .fill(tone::PAGE)
                .stroke(Stroke::new(1.0, tone::OUTLINE))
                .corner_radius(CornerRadius::same(8))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 16],
                    blur: 48,
                    spread: 0,
                    color: Color32::from_black_alpha(178),
                })
                .inner_margin(Margin::symmetric(24, 20)),
        )
        .show(&ctx, |ui| {
            let inner = width - 48.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 20.0;
            // All but the buttons scroll in a short window. The area is
            // placed by last frame's size, so a dialog cut short would stay
            // so: it asks for the room it needs, up to the window's.
            let room = (screen.height() - 72.0 - 54.0).max(120.0);
            widgets::scroll(
                ui,
                egui::ScrollArea::vertical()
                    .max_height(room)
                    .min_scrolled_height(room),
                |ui| {
                    ui.set_width(inner);
                    ui.spacing_mut().item_spacing.y = 20.0;
                    close |= heading(ui, &shown.title, &dialog.input, inner);
                    for setting in &shown.page.settings {
                        if field(ui, accent, setting, &mut dialog, inner) {
                            dialog.copied = false;
                        }
                    }
                    let (next, adds) = next_output(frame, &dialog, &shown);
                    write_to_row(ui, frame, &mut dialog, &shown, &next, inner);
                    output_box(ui, frame, &dialog, &shown, (next, adds), inner);
                },
            );
            let (closed, ran) = buttons(ui, frame, &mut dialog, &shown);
            close |= closed;
            run |= ran;
        });
    if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        close = true;
    }
    if shown.blocked.is_none()
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
    {
        run = true;
    }
    if close {
        return;
    }
    if run && shown.blocked.is_none() {
        commit(&mut dialog, &shown.page);
        frame.actions.push(match dialog.target {
            Target::Plugin(plugin) => Action::RunPlugin {
                plugin,
                input: dialog.input.clone(),
                values: shown_values(&dialog, &shown.page),
                write_to: dialog.write_to,
            },
            Target::Tool(tool) => Action::RunTool {
                tool,
                input: dialog.input.clone(),
                values: shown_values(&dialog, &shown.page),
                write_to: dialog.write_to,
            },
        });
        return;
    }
    frame.session.dialog = Some(dialog);
}

/// The page, title and action of the dialog's target; `None` for a tool
/// that has gone from the file.
fn shown(frame: &Frame<'_>, dialog: &Dialog) -> Option<Shown> {
    match dialog.target {
        Target::Plugin(plugin) => Some(Shown {
            title: plugin.name().to_owned(),
            page: plugin.page(),
            action: "Convert",
            blocked: None,
            temp_blocked: None,
        }),
        Target::Tool(index) => {
            let tool = frame.tools.tools.get(index)?;
            Some(Shown {
                title: tool.name.clone(),
                page: tool.page(),
                action: "Run",
                blocked: tool.problem.clone(),
                temp_blocked: tools::temp_blocked(tool),
            })
        }
    }
}

/// The values of the page's settings: those chosen, or else the
/// defaults.
fn shown_values(dialog: &Dialog, page: &Page) -> Values {
    page.start(|key| dialog.values.get(key).copied())
}

/// Typed values that are in range count, whether or not the field still
/// has the focus.
fn commit(dialog: &mut Dialog, page: &Page) {
    for setting in &page.settings {
        if let Some(value) = dialog
            .texts
            .get(&setting.key)
            .and_then(|text| typed(setting, text))
        {
            dialog.values.insert(setting.key.clone(), value);
        }
    }
    dialog.texts.clear();
}

/// A typed value, when it is a whole number in the setting's range.
fn typed(setting: &Setting, text: &str) -> Option<i64> {
    text.trim()
        .parse::<i64>()
        .ok()
        .filter(|value| (setting.min..=setting.max).contains(value))
}

/// The title over "From <file>", and ✕. Returns whether ✕ was clicked.
fn heading(ui: &mut Ui, title: &str, input: &Path, inner: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(inner, 46.0), Sense::hover());
    let text_width = inner - 40.0;
    let title = truncated(ui, title, theme::strong(20.0), tone::TEXT, text_width);
    ui.painter().galley(rect.min, title, tone::TEXT);
    let from = truncated(
        ui,
        &format!("From {}", folder::file_name(input)),
        theme::text(theme::SMALL),
        tone::MUTED,
        text_width,
    );
    let from_rect = Rect::from_min_size(pos2(rect.left(), rect.top() + 28.0), from.size());
    ui.painter().galley(from_rect.min, from, tone::MUTED);
    ui.interact(from_rect, ui.id().with("from"), Sense::hover())
        .on_hover_text(input.display().to_string());
    let close = Rect::from_min_size(
        pos2(rect.right() - 20.0, rect.top() - 2.0),
        Vec2::splat(28.0),
    );
    let response = ui.interact(close, ui.id().with("close"), Sense::click());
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
        .on_hover_text("Cancel (Esc)")
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

/// A note under a control, wrapped.
fn note(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::SMALL).color(color)).wrap());
}

/// One setting: its label, its value typed and its unit, the slider, and
/// its note. Returns whether its value changed.
fn field(ui: &mut Ui, accent: Accent, setting: &Setting, dialog: &mut Dialog, inner: f32) -> bool {
    let mut value = dialog
        .values
        .get(&setting.key)
        .copied()
        .unwrap_or(setting.default);
    let before = value;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.set_width(inner);
            widgets::label(
                ui,
                setting.label.clone(),
                theme::text(theme::BODY),
                tone::TEXT,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (unit_rect, _) = ui.allocate_exact_size(vec2(30.0, 20.0), Sense::hover());
                ui.painter().text(
                    unit_rect.left_center(),
                    Align2::LEFT_CENTER,
                    &setting.unit,
                    theme::text(theme::SMALL),
                    tone::MUTED,
                );
                let mut text = dialog
                    .texts
                    .get(&setting.key)
                    .cloned()
                    .unwrap_or_else(|| value.to_string());
                let valid = typed(setting, &text).is_some();
                let response = Panel::NONE
                    .fill(tone::FIELD)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::singleline(&mut text)
                                .id(Id::new(("plugin dialog value", &setting.key)))
                                .desired_width(48.0)
                                .font(theme::numbers())
                                .text_color(if valid { tone::TEXT } else { tone::WARN })
                                .horizontal_align(Align::Max)
                                .frame(egui::Frame::NONE),
                        )
                    })
                    .inner
                    .on_hover_text(format!(
                        "{}, typed: {} to {}",
                        setting.label,
                        setting.with_unit(setting.min),
                        setting.with_unit(setting.max)
                    ));
                if response.changed() {
                    if let Some(typed) = typed(setting, &text) {
                        value = typed;
                    }
                    dialog.texts.insert(setting.key.clone(), text);
                }
                if response.lost_focus() {
                    dialog.texts.remove(&setting.key);
                }
            });
        });
        if setting_slider(ui, accent, setting, &mut value).changed() {
            dialog.texts.remove(&setting.key);
        }
        if let Some(text) = &setting.note {
            note(ui, text, tone::MUTED);
        }
    });
    dialog.values.insert(setting.key.clone(), value);
    value != before
}

/// The slider of a setting: a 2 px track with an 18 px accent knob, on a
/// logarithmic scale for settings such as the peak cap. With the focus, ←
/// and → move it a step, and with Shift a big step.
fn setting_slider(ui: &mut Ui, accent: Accent, setting: &Setting, value: &mut i64) -> Response {
    let width = ui.available_width();
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 20.0), Sense::click_and_drag());
    let left = rect.left() + 9.0;
    let right = rect.right() - 9.0;
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        let at = f64::from((pointer.x - left) / (right - left));
        let new = setting.at_position(at);
        if new != *value {
            *value = new;
            response.mark_changed();
        }
    }
    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                EventFilter {
                    horizontal_arrows: true,
                    ..EventFilter::default()
                },
            );
        });
        let (steps, shift) = ui.input(|input| {
            (
                input.num_presses(Key::ArrowRight) as i64
                    - input.num_presses(Key::ArrowLeft) as i64,
                input.modifiers.shift,
            )
        });
        let step = if shift {
            setting.big_step
        } else {
            setting.step
        };
        let new = setting.clamp(*value + steps * step.max(1));
        if steps != 0 && new != *value {
            *value = new;
            response.mark_changed();
        }
    }
    let shift = if setting.big_step != setting.step {
        format!(", with Shift by {}", setting.big_step)
    } else {
        String::new()
    };
    let response = response
        .on_hover_text(format!(
            "{}, {} to {}: ← and → step by {}{shift}",
            setting.label,
            setting.with_unit(setting.min),
            setting.with_unit(setting.max),
            setting.step
        ))
        .on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let y = rect.center().y;
        painter.rect_filled(
            Rect::from_min_max(pos2(left, y - 1.0), pos2(right, y + 1.0)),
            CornerRadius::same(1),
            tone::TRACK,
        );
        let knob = left + setting.position(*value) as f32 * (right - left);
        painter.rect_filled(
            Rect::from_min_max(pos2(left, y - 1.0), pos2(knob, y + 1.0)),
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

/// The file it writes next to the image, and for a tool the flags its
/// settings add.
type NextOutput = (Result<Option<PathBuf>, String>, Option<String>);

fn next_output(frame: &Frame<'_>, dialog: &Dialog, shown: &Shown) -> NextOutput {
    let values = shown_values(dialog, &shown.page);
    match dialog.target {
        Target::Plugin(plugin) => (Ok(Some(plugin.output(&dialog.input, &values))), None),
        Target::Tool(index) => match frame.tools.tools.get(index) {
            Some(tool) => (
                tools::output_for(tool, &dialog.input, &values),
                Some(tools::added_flags(tool, &values).join(" ")),
            ),
            None => (Ok(None), None),
        },
    }
}

/// The temporary folder, when the dialog writes there.
fn temp_root<'a>(frame: &'a Frame<'_>, dialog: &Dialog, shown: &Shown) -> Option<&'a Path> {
    (dialog.write_to == WriteTo::Temp && shown.temp_blocked.is_none())
        .then_some(frame.about.temp_folder.as_path())
}

/// Write to: next to the image or the temporary folder, in the style of
/// Highlights in SDR, and a note under them on what each is for. A tool
/// that can't write to the temporary folder has both greyed, neither
/// picked, and the note says why.
fn write_to_row(
    ui: &mut Ui,
    frame: &Frame<'_>,
    dialog: &mut Dialog,
    shown: &Shown,
    next: &Result<Option<PathBuf>, String>,
    inner: f32,
) {
    let accent = frame.accent;
    let folder = match next {
        Ok(Some(output)) => match folder_of(output, &dialog.input) {
            Some(folder) => format!("Into {folder}, next to the image"),
            None => "Into the image's folder".to_owned(),
        },
        _ => "Next to the image".to_owned(),
    };
    let root = &frame.about.temp_folder;
    let temp = format!(
        "Into {}{MAIN_SEPARATOR}, for trying settings",
        temp_folder::shown(root, root)
    );
    let (next_hint, temp_hint) = match &shown.temp_blocked {
        Some(why) => (why.clone(), why.clone()),
        None => (folder, temp),
    };
    let usable = shown.temp_blocked.is_none();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.set_width(inner);
            widgets::label(ui, "Write to", theme::text(theme::BODY), tone::TEXT);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Right to left: Temporary folder is added first, so Next
                // to the image shows first.
                let chosen = match dialog.write_to {
                    _ if !usable => None,
                    WriteTo::Temp => Some(0),
                    WriteTo::Next => Some(1),
                };
                if let Some(clicked) = widgets::segmented_some(
                    ui,
                    accent,
                    &[
                        ("Temporary folder", temp_hint.as_str()),
                        ("Next to the image", next_hint.as_str()),
                    ],
                    chosen,
                    26.0,
                    |_| usable,
                ) {
                    dialog.write_to = if clicked == 0 {
                        WriteTo::Temp
                    } else {
                        WriteTo::Next
                    };
                }
            });
        });
        let says = match (&shown.temp_blocked, dialog.write_to) {
            (Some(why), _) => why.as_str(),
            (None, WriteTo::Next) => NEXT_NOTE,
            (None, WriteTo::Temp) => TEMP_NOTE,
        };
        // As tall as the taller note, so switching doesn't move the dialog,
        // centered, under the pointer.
        let tallest = if usable {
            [NEXT_NOTE, TEMP_NOTE]
                .map(|text| {
                    ui.painter()
                        .layout(
                            text.to_owned(),
                            theme::text(theme::SMALL),
                            tone::MUTED,
                            inner,
                        )
                        .size()
                        .y
                })
                .into_iter()
                .fold(0.0, f32::max)
        } else {
            0.0
        };
        ui.allocate_ui_with_layout(
            egui::vec2(inner, tallest),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_height(tallest);
                note(ui, says, tone::MUTED);
            },
        );
    });
}

/// What Write to says under Next to the image.
const NEXT_NOTE: &str = "For files to keep: a folder of its own, next to the image.";

/// What Write to says under Temporary folder.
const TEMP_NOTE: &str = "For trying settings: Theia deletes files here after a week. Keep, on \
                         the notice when it's done, moves one next to the image.";

/// Where it writes, the file's name, whether an earlier run left it, and
/// for a tool the flags its settings add.
fn output_box(
    ui: &mut Ui,
    frame: &Frame<'_>,
    dialog: &Dialog,
    shown: &Shown,
    (next, adds): NextOutput,
    inner: f32,
) {
    let temp = temp_root(frame, dialog, shown);
    let output = next.map(|next| {
        next.map(|next| match temp {
            Some(root) => temp_folder::redirect(root, &next, &dialog.input),
            None => next,
        })
    });
    Panel::NONE
        .fill(tone::PANEL)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(inner - 24.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            match &output {
                Ok(Some(output)) => {
                    let writes = match temp {
                        Some(root) => format!(
                            "Writes to {}{MAIN_SEPARATOR}",
                            temp_folder::shown(root, output.parent().unwrap_or(root))
                        ),
                        None => writes_to(output, &dialog.input),
                    };
                    note(ui, &writes, tone::MUTED);
                    let name = output
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    ui.add(
                        egui::Label::new(
                            RichText::new(name).font(theme::numbers()).color(tone::TEXT),
                        )
                        .wrap(),
                    )
                    .on_hover_text(output.display().to_string());
                    // The temporary folder's files are for trying: one from an
                    // earlier run there needs no word.
                    if temp.is_none() && output.exists() {
                        note(
                            ui,
                            &format!(
                                "Already there, from an earlier run: {} writes it again.",
                                shown.action
                            ),
                            tone::MUTED,
                        );
                    }
                }
                Ok(None) => note(ui, "Runs on the image; it names no output.", tone::MUTED),
                Err(problem) => note(ui, problem, tone::WARN),
            }
            if let Some(adds) = adds.filter(|adds| !adds.is_empty()) {
                ui.add_space(6.0);
                note(ui, "Added to its command", tone::MUTED);
                ui.add(
                    egui::Label::new(
                        RichText::new(adds)
                            .font(theme::numbers())
                            .color(frame.accent.color),
                    )
                    .wrap(),
                );
            }
        });
}

/// "Writes to conversions-sdr-jpeg\", from the image's folder.
fn writes_to(output: &Path, input: &Path) -> String {
    let folder = match output.parent() {
        Some(_) => folder_of(output, input).unwrap_or_else(|| "the image's folder".to_owned()),
        None => output.display().to_string(),
    };
    format!("Writes to {folder}")
}

/// The output's folder, "conversions-sdr-jpeg\", from the image's folder,
/// or whole when it is elsewhere; `None` for the image's folder itself.
fn folder_of(output: &Path, input: &Path) -> Option<String> {
    let folder = output.parent()?;
    match input.parent().map(|base| folder.strip_prefix(base)) {
        Some(Ok(inside)) if inside.as_os_str().is_empty() => None,
        Some(Ok(inside)) => Some(format!("{}{MAIN_SEPARATOR}", inside.display())),
        _ => Some(format!("{}{MAIN_SEPARATOR}", folder.display())),
    }
}

/// Copy command, Reset, then Cancel and Convert at the right. Returns
/// whether Cancel or Convert was clicked.
fn buttons(ui: &mut Ui, frame: &mut Frame<'_>, dialog: &mut Dialog, shown: &Shown) -> (bool, bool) {
    let accent = frame.accent;
    let mut close = false;
    let mut run = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        if let Target::Plugin(plugin) = dialog.target {
            let line = builtins::command_line(
                frame.cli,
                plugin,
                &shown.page,
                &shown_values(dialog, &shown.page),
                &dialog.input,
            );
            let label = if dialog.copied {
                "Copied"
            } else {
                "Copy command"
            };
            if widgets::text_button(ui, accent, label, Some(Icon::Copy))
                .on_hover_text(format!(
                    "Copy the theia-cli line for these settings; give it a folder to convert \
                     all of it: {line}"
                ))
                .clicked()
            {
                ui.ctx().copy_text(line);
                dialog.copied = true;
            }
        }
        let back: Vec<String> = shown
            .page
            .settings
            .iter()
            .map(|setting| setting.with_unit(setting.default))
            .collect();
        if widgets::text_button(ui, accent, "Reset", None)
            .on_hover_text(format!("Back to {}", back.join(", ")))
            .clicked()
        {
            dialog.values = shown.page.defaults();
            dialog.texts.clear();
            dialog.copied = false;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action_button(ui, accent, shown.action, shown.blocked.as_deref()).clicked()
                && shown.blocked.is_none()
            {
                run = true;
            }
            if widgets::text_button(ui, accent, "Cancel", None)
                .on_hover_text("Close without running (Esc)")
                .clicked()
            {
                close = true;
            }
        });
    });
    (close, run)
}

/// Convert or Run, solid in the accent; greyed while something is missing,
/// whose tooltip says what.
fn action_button(ui: &mut Ui, accent: Accent, label: &str, blocked: Option<&str>) -> Response {
    let (fill, color) = match blocked {
        None => (accent.color, accent.on_accent),
        Some(_) => (tone::OUTLINE, tone::MARK),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::strong(theme::BODY), color);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 40.0, 34.0), Sense::click());
    let fill = if blocked.is_none() && response.hovered() {
        accent.hover
    } else {
        fill
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }
    match blocked {
        None => response
            .on_hover_text(format!("{label} (Enter)"))
            .on_hover_cursor(CursorIcon::PointingHand),
        Some(why) => response.on_hover_text(why.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_count_only_in_range() {
        let setting = Setting::new("quality", "JPEG quality", 95, 1, 100);
        assert_eq!(typed(&setting, " 90 "), Some(90));
        assert_eq!(typed(&setting, "0"), None);
        assert_eq!(typed(&setting, "101"), None);
        assert_eq!(typed(&setting, "9x"), None);
        assert_eq!(
            writes_to(
                &Path::new("shots")
                    .join("conversions-sdr-jpeg")
                    .join("a.jpg"),
                &Path::new("shots").join("a.jxr")
            ),
            format!("Writes to conversions-sdr-jpeg{MAIN_SEPARATOR}")
        );
    }
}
