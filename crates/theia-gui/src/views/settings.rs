//! Settings (docs/design/README.md, Settings): a view of its own behind
//! the gear, under the same top bar, with two tabs. Tools: the tools file,
//! each tool as read with its problem and the settings it asks for, and the
//! arguments the picked tool would get for the current image. About: the
//! build, the display and graphics card, and where Theia keeps its files.

use std::path::PathBuf;
use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Frame as Panel, Key, Margin, Modifiers,
    PointerButton, Rect, Response, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use theia_core::color::Output;

use super::tools::{explorer_label, solid, truncated};
use super::top_bar::{self, Under};
use super::{Action, Frame};
use crate::about::{self, Mark, Row, Shown};
use crate::accepts::{self, Kind};
use crate::folder;
use crate::icons::Icon;
use crate::own_settings::{DEFAULT_LIMIT, Limit};
use crate::remembered::{self, Remembered};
use crate::session::SettingsTab;
use crate::theme::{self, Accent, tone};
use crate::tools::{self, Tool};
use crate::widgets::{self, TabStyle, text_width};

/// The page's column at its widest.
const MAX_WIDTH: f32 = 1120.0;
/// The "In a command" column beside the tools, when there is room.
const ASIDE_WIDTH: f32 = 300.0;
const NAME_WIDTH: f32 = 168.0;
/// Above the tabs, under the top bar.
const TABS_TOP: f32 = 12.0;
const TAB_HINTS: [&str; 2] = [
    "The tools file and its tools",
    "The version, the display and graphics card, and where Theia keeps its files",
];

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
        Under::Line,
        |ui, _| {
            widgets::label(ui, "Settings", theme::strong(theme::HEADING), tone::TEXT);
        },
        |_, _, _| {},
    );
    tab_strip(ui, frame);
    // The tools file is read again when it changes, as it is saved beside
    // this page, and About's thumbnail size grows as they are made.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    let tab = frame.session.settings_tab;
    egui::CentralPanel::default()
        .frame(Panel::NONE.fill(tone::PAGE))
        .show(ui, |ui| {
            // The page's width without the scroll bar, so the column lines
            // up with the tabs whether or not the bar shows.
            let full = ui.available_width();
            widgets::scroll(
                ui,
                egui::ScrollArea::vertical()
                    .id_salt(tab.label())
                    .auto_shrink([false, false]),
                |ui| match tab {
                    SettingsTab::Tools => page(ui, frame, full),
                    SettingsTab::About => about_page(ui, frame, full),
                },
            );
        });
}

/// Settings' tabs, under the top bar and lined up with the page's column.
/// They stay put while the page scrolls.
fn tab_strip(ui: &mut Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    let selected = SettingsTab::ALL
        .iter()
        .position(|tab| *tab == frame.session.settings_tab)
        .unwrap_or(0);
    let clicked = egui::Panel::top("settings_tabs")
        .exact_size(TABS_TOP + TabStyle::SETTINGS.height)
        .resizable(false)
        .show_separator_line(false)
        .frame(Panel::NONE.fill(tone::PAGE))
        .show(ui, |ui| {
            let area = ui.max_rect();
            let (left, width) = column(area.width());
            let bar = Rect::from_min_size(
                pos2(area.left() + left, area.top() + TABS_TOP),
                vec2(width, TabStyle::SETTINGS.height),
            );
            ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| {
                widgets::tabs_styled(
                    ui,
                    accent,
                    &SettingsTab::ALL.map(SettingsTab::label),
                    &TAB_HINTS,
                    selected,
                    TabStyle::SETTINGS,
                )
            })
            .inner
        })
        .inner;
    if let Some(index) = clicked {
        frame.session.settings_tab = SettingsTab::ALL[index];
    }
}

/// The page's column in a page `full` wide: its left edge and width, up to
/// [`MAX_WIDTH`] with 32 points of margin at each side, centred.
fn column(full: f32) -> (f32, f32) {
    let width = full.min(MAX_WIDTH);
    (
        ((full - width) / 2.0).max(0.0) + 32.0,
        (width - 64.0).max(0.0),
    )
}

/// Lay out `add` top down in the page's column, `top` points down, with
/// room under it; `add` gets the column's width.
fn in_column(ui: &mut Ui, full: f32, top: f32, add: impl FnOnce(&mut Ui, f32)) {
    let (left, width) = column(full);
    ui.add_space(top);
    ui.horizontal_top(|ui| {
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(left);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(width);
            add(ui, width);
        });
    });
    ui.add_space(48.0);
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

/// The Tools tab: the tools beside "In a command" when there is room for
/// both, one above the other when not.
fn page(ui: &mut Ui, frame: &mut Frame<'_>, full: f32) {
    in_column(ui, full, 28.0, |ui, inner| {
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
                    which_images(ui);
                    settings_to_ask_for(ui, frame.accent);
                });
            });
        } else {
            tools_section(ui, frame, inner);
            ui.add_space(32.0);
            in_a_command(ui, frame.accent);
            which_images(ui);
            settings_to_ask_for(ui, frame.accent);
        }
    });
}

/// What About copied last is named by: Copy details by its section, Copy
/// path by its row.
const DETAILS: &str = "Theia";

/// The About tab (since 2026-12-22): Theia's build, the display and
/// graphics card, and where Theia keeps its files, each a heading over
/// rows.
fn about_page(ui: &mut Ui, frame: &mut Frame<'_>, full: f32) {
    let accent = frame.accent;
    let shown = Shown {
        output: frame.output,
        system_peak_nits: frame.system_peak_nits,
        peak_override: frame.session.peak_override,
    };
    let sections = about::sections(frame.about, shown);
    let copied = frame.session.about_copied;
    in_column(ui, full, 20.0, |ui, width| {
        ui.spacing_mut().item_spacing.y = 12.0;
        for (index, section) in sections.iter().enumerate() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let first = index == 0;
                if !first {
                    // A line over the section, 16 points above its heading.
                    let (line, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
                    ui.painter().hline(
                        line.x_range(),
                        line.top() + 0.5,
                        Stroke::new(1.0, tone::LINE),
                    );
                }
                let size = if first { 20.0 } else { theme::HEADING };
                let copy = first.then_some(if copied == Some(DETAILS) {
                    "Copied"
                } else {
                    "Copy details"
                });
                if section_heading(ui, accent, section.title, size, copy, width) {
                    ui.ctx().copy_text(about::details(frame.about, shown));
                    frame.session.about_copied = Some(DETAILS);
                }
                for row in &section.rows {
                    let copied = copied == Some(row.name);
                    match (about_row(ui, accent, row, copied, width), &row.folder) {
                        (Some(Asked::Open), Some(folder)) => {
                            frame.actions.push(Action::OpenFolder(folder.clone()));
                        }
                        (Some(Asked::Copy), Some(folder)) => {
                            ui.ctx().copy_text(folder.display().to_string());
                            frame.session.about_copied = Some(row.name);
                        }
                        (Some(Asked::Limit(gb)), _) => {
                            frame.actions.push(Action::SetThumbnailLimit(gb));
                        }
                        _ => {}
                    }
                }
            });
        }
    });
}

/// A section's heading, and Copy details at its right if `copy` says
/// what it reads. Returns whether that was clicked.
fn section_heading(
    ui: &mut Ui,
    accent: Accent,
    title: &str,
    size: f32,
    copy: Option<&str>,
    width: f32,
) -> bool {
    // A line 34 points tall, and 4 under it.
    let (rect, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    let line = Rect::from_min_size(rect.min, vec2(width, 34.0));
    ui.painter().text(
        line.left_center(),
        Align2::LEFT_CENTER,
        title,
        theme::strong(size),
        tone::TEXT,
    );
    copy.is_some_and(|label| {
        let button_width = text_width(ui, label, &theme::text(theme::BODY)) + 16.0;
        let button = Rect::from_min_max(pos2(line.right() - button_width, line.top()), line.max);
        widgets::text_button_in(
            ui,
            accent,
            button,
            ui.id().with("copy details"),
            label,
            Align2::RIGHT_CENTER,
        )
        .on_hover_text(
            "Copy the version, the build, the display and the graphics card as text, for a bug \
             report",
        )
        .clicked()
    })
}

/// What a folder's row was asked to do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Open,
    Copy,
    /// Keep up to this many GB of thumbnails.
    Limit(u64),
}

/// The thumbnails' limits to choose from, in GB.
const LIMITS: [u64; 4] = [1, 5, 10, 20];

/// The thumbnails' limit as About's row shows it (since 2027-01-02): "Keep
/// up to", a button for each limit, about how many images the chosen one
/// holds, and under them a mistake in settings.toml. Laid out before the
/// row, whose height it sets; the places are from its top left.
struct LimitChoice {
    label: std::sync::Arc<egui::Galley>,
    /// Each limit in GB, and its button.
    buttons: Vec<(u64, Rect)>,
    chosen: Option<u64>,
    holds: Option<(egui::Pos2, std::sync::Arc<egui::Galley>)>,
    problem: Option<(f32, std::sync::Arc<egui::Galley>)>,
    height: f32,
}

impl LimitChoice {
    const BUTTON: f32 = 30.0;
    /// Under the note, and between the label, the buttons and the count.
    const TOP: f32 = 8.0;
    const GAP: f32 = 12.0;
    /// The warning icon and the space after it.
    const ICON: f32 = 14.0 + 8.0;

    fn new(ui: &Ui, limit: &Limit, width: f32) -> Self {
        let chosen = limit.as_ref().ok().copied();
        // One typed in settings.toml gets a button of its own, in its place.
        let mut limits = LIMITS.to_vec();
        limits.extend(chosen.filter(|gb| !LIMITS.contains(gb)));
        limits.sort_unstable();
        let text = |text: String, size, color, width| {
            ui.painter().layout(text, theme::text(size), color, width)
        };
        let label = text("Keep up to".to_owned(), theme::BODY, tone::TEXT, width);
        let widths: Vec<f32> = limits
            .iter()
            .map(|gb| widgets::segment_width(ui, &format!("{gb} GB"), chosen == Some(*gb)))
            .collect();
        let group = widths.iter().sum::<f32>() + widgets::SEGMENT_GAP * (widths.len() - 1) as f32;
        let (mut x, mut y) = (label.size().x + Self::GAP, Self::TOP);
        let line = Self::BUTTON + widgets::SEGMENT_GAP;
        // In a narrow window the buttons go under the label, together.
        if x + group > width {
            (x, y) = (0.0, y + line);
        }
        let mut buttons = Vec::new();
        for (gb, button) in limits.into_iter().zip(widths) {
            if x > 0.0 && x + button > width {
                (x, y) = (0.0, y + line);
            }
            let size = vec2(button, Self::BUTTON);
            buttons.push((gb, Rect::from_min_size(pos2(x, y), size)));
            x += button + widgets::SEGMENT_GAP;
        }
        x += Self::GAP - widgets::SEGMENT_GAP;
        let holds = chosen.map(|gb| {
            // A thumbnail takes about 280 KB.
            let thousands = (gb as f32 * 3.7).round() * 1000.0;
            let holds = text(
                format!("About {} images", super::library::thousands(thousands)),
                theme::SMALL,
                tone::MUTED,
                width,
            );
            if x + holds.size().x > width {
                (x, y) = (0.0, y + line);
            }
            (pos2(x, y + (Self::BUTTON - holds.size().y) / 2.0), holds)
        });
        let mut height = y + Self::BUTTON;
        let problem = limit.as_ref().err().map(|problem| {
            let problem = text(
                format!("{problem} Fix it there, or choose one here."),
                theme::SMALL,
                tone::WARN,
                width - Self::ICON,
            );
            let top = height + 6.0;
            height = top + problem.size().y;
            (top, problem)
        });
        Self {
            label,
            buttons,
            chosen,
            holds,
            problem,
            height,
        }
    }

    /// Draw it with its top left at `at`. Returns the limit clicked.
    fn show(self, ui: &Ui, accent: Accent, at: egui::Pos2) -> Option<u64> {
        let at = at.to_vec2();
        let label_y = Self::TOP + (Self::BUTTON - self.label.size().y) / 2.0;
        ui.painter()
            .galley(pos2(0.0, label_y) + at, self.label, tone::TEXT);
        let mut clicked = None;
        for (gb, rect) in self.buttons {
            let id = ui.id().with(("thumbnail limit", gb));
            let response = ui.interact(rect.translate(at), id, Sense::click());
            let on = self.chosen == Some(gb);
            widgets::paint_segment(ui, accent, &response, &format!("{gb} GB"), on, true);
            let hint = if gb == DEFAULT_LIMIT {
                "What Theia starts with".to_owned()
            } else {
                format!("Let thumbnails take up to {gb} GB of disk space")
            };
            if response.on_hover_text(hint).clicked() && !on {
                clicked = Some(gb);
            }
        }
        if let Some((place, holds)) = self.holds {
            ui.painter().galley(place + at, holds, tone::MUTED);
        }
        if let Some((top, problem)) = self.problem {
            let icon = Rect::from_center_size(pos2(7.0, top + 9.0) + at, Vec2::splat(14.0));
            Icon::Warning.paint(ui, icon, tone::WARN);
            ui.painter()
                .galley(pos2(Self::ICON, top) + at, problem, tone::WARN);
        }
        clicked
    }
}

/// One of About's rows: the name in semibold, then the value over its
/// note, both wrapped, and for a folder Open folder and Copy path at its
/// right; the thumbnails' limit goes under the note. Returns which of those was clicked.
fn about_row(ui: &mut Ui, accent: Accent, row: &Row, copied: bool, width: f32) -> Option<Asked> {
    const PAD: f32 = 12.0;
    let body = theme::text(theme::BODY);
    let copy_label = if copied { "Copied" } else { "Copy path" };
    // Copy path keeps its width when it says "Copied".
    let buttons = row.folder.as_ref().map(|_| {
        (
            text_width(ui, "Open folder", &body) + 16.0,
            (text_width(ui, "Copy path", &body) + 16.0).max(84.0),
        )
    });
    let buttons_width = buttons.map_or(0.0, |(open, copy)| open + 8.0 + copy + PAD);
    let value_left = PAD + NAME_WIDTH + PAD;
    let value_width = (width - value_left - PAD - buttons_width).max(120.0);
    let (font, color) = if row.mono {
        (theme::numbers(), tone::TEXT)
    } else {
        (body.clone(), tone::TEXT)
    };
    let color = if row.mark == Mark::Warning {
        tone::WARN
    } else {
        color
    };
    let mark_width = match row.mark {
        Mark::None => 0.0,
        Mark::Output(_) => 8.0 + 8.0,
        Mark::Warning => 14.0 + 8.0,
    };
    let value = ui
        .painter()
        .layout(row.value.clone(), font, color, value_width - mark_width);
    let note = ui.painter().layout(
        row.note.clone(),
        theme::text(theme::SMALL),
        tone::MUTED,
        value_width,
    );
    let value_height = value.size().y.max(20.0);
    let text_height = value_height + 2.0 + note.size().y;
    let limit = row
        .limit
        .as_ref()
        .map(|limit| LimitChoice::new(ui, limit, value_width));
    let block = text_height + limit.as_ref().map_or(0.0, |limit| limit.height);
    let height = (block + 16.0).max(52.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let name = truncated(
        ui,
        row.name,
        theme::strong(theme::BODY),
        tone::TEXT,
        NAME_WIDTH,
    );
    ui.painter().galley(
        pos2(rect.left() + PAD, rect.center().y - name.size().y / 2.0),
        name,
        tone::TEXT,
    );
    let left = rect.left() + value_left;
    let top = rect.center().y - block / 2.0;
    let value_line = top + value_height / 2.0;
    match row.mark {
        Mark::None => {}
        Mark::Output(output) => {
            let dot = match output {
                Output::ScRgb => tone::OK,
                Output::Sdr => tone::MARK,
            };
            ui.painter()
                .circle_filled(pos2(left + 4.0, value_line), 4.0, dot);
        }
        Mark::Warning => Icon::Warning.paint(
            ui,
            Rect::from_center_size(pos2(left + 7.0, value_line), Vec2::splat(14.0)),
            tone::WARN,
        ),
    }
    let value_top = top + (value_height - value.size().y) / 2.0;
    ui.painter()
        .galley(pos2(left + mark_width, value_top), value, color);
    ui.painter()
        .galley(pos2(left, top + value_height + 2.0), note, tone::MUTED);
    let chosen = limit.and_then(|limit| limit.show(ui, accent, pos2(left, top + text_height)));
    if let Some(gb) = chosen {
        return Some(Asked::Limit(gb));
    }
    let (open_width, copy_width) = buttons?;
    let folder = row.folder.as_ref()?;
    let y = rect.center().y - 17.0;
    let copy = Rect::from_min_size(
        pos2(rect.right() - PAD - copy_width, y),
        vec2(copy_width, 34.0),
    );
    let open = Rect::from_min_size(
        pos2(copy.left() - 8.0 - open_width, y),
        vec2(open_width, 34.0),
    );
    let id = ui.id().with(("folder", row.name));
    let open_hint = if cfg!(windows) {
        "Open it in Explorer"
    } else {
        "Open it in the file manager"
    };
    let opened = widgets::text_button_in(
        ui,
        accent,
        open,
        id.with("open"),
        "Open folder",
        Align2::LEFT_CENTER,
    )
    .on_hover_text(open_hint)
    .clicked();
    let copied = widgets::text_button_in(
        ui,
        accent,
        copy,
        id.with("copy"),
        copy_label,
        Align2::LEFT_CENTER,
    )
    .on_hover_text(format!("Copy {}", folder.display()))
    .clicked();
    if opened {
        Some(Asked::Open)
    } else if copied {
        Some(Asked::Copy)
    } else {
        None
    }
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
            "Tools run on the image you're viewing, from More (T) in the image view or the \
             library's right-click menu, after Theia's own SDR JPEG, Ultra HDR and SDR to HDR. \
             Each is a command line in a file you edit, and Theia reads it again when you save. \
             A tool can ask for numbers first; for anything more, such as running several \
             programs, write a script and run it from the command.",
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
    let image = frame.session.current().map(|path| Example {
        path: path.to_owned(),
        kind: frame.kind_of(path),
    });
    let picked = frame
        .session
        .settings_tool
        .filter(|index| *index < file.tools.len());
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (index, tool) in file.tools.iter().enumerate() {
            let expanded = picked == Some(index);
            let clicked = tool_entry(
                ui,
                accent,
                tool,
                expanded,
                image.as_ref(),
                frame.remembered,
                width,
            );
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
        let buttons = text_width(ui, "Edit tools file", &theme::strong(theme::BODY))
            + 32.0
            + text_width(ui, explorer_label(), &theme::text(theme::BODY))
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

/// The current image, which an expanded tool's arguments are shown for.
struct Example {
    path: PathBuf,
    kind: Kind,
}

/// A tool's row, and under it while expanded what it runs. Returns whether
/// the row was clicked.
fn tool_entry(
    ui: &mut Ui,
    accent: Accent,
    tool: &Tool,
    expanded: bool,
    image: Option<&Example>,
    remembered: &Remembered,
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
                let section = remembered::tool_section(&tool.name);
                let values = tool.page().start(|key| remembered.number(&section, key));
                arguments(ui, accent, tool, image, &values, width);
            }
        });
    clicked
}

/// What a tool asks for: "Asks for Scale, 1× to 4×; Denoise, 0% to 100%".
fn asks_for(tool: &Tool) -> Option<String> {
    tool.asks().then(|| {
        let settings: Vec<String> = tool
            .settings
            .iter()
            .map(|setting| {
                format!(
                    "{}, {} to {}",
                    setting.label,
                    setting.with_unit(setting.min),
                    setting.with_unit(setting.max)
                )
            })
            .collect();
        format!("Asks for {}", settings.join("; "))
    })
}

/// The name, the command in mono with the images it takes, what it asks
/// for and its problem under it, an "Own window" pill for a detached tool,
/// and a chevron. A line the built-in plugins replace says so, in place of
/// a problem.
fn tool_row(ui: &mut Ui, accent: Accent, tool: &Tool, expanded: bool, width: f32) -> Response {
    let warning = tool.superseded_note().or_else(|| tool.problem.clone());
    let notes = [tool.accepts.only_for(), asks_for(tool)];
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    let lines = 1 + notes.len() + usize::from(warning.is_some());
    let height = 52.0 + 22.0 * (lines - 1) as f32 - if lines > 1 { 10.0 } else { 0.0 };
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
    let first_line = if lines > 1 {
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
    let mut y = first_line + 22.0;
    for note in &notes {
        let text = truncated(
            ui,
            note,
            theme::text(theme::SMALL),
            tone::MUTED,
            command_width,
        );
        ui.painter()
            .galley(pos2(command_left, y), text, tone::MUTED);
        y += 22.0;
    }
    if let Some(problem) = &warning {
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
    let hint = match &warning {
        Some(problem) => format!("{}: {problem}", tool.name),
        None => format!("{}: show the arguments it gets", tool.name),
    };
    response
        .on_hover_text(hint)
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// For the current image: the program as found, each argument in its own
/// box, filled-in ones in the accent, and where the output goes. A tool's
/// settings are at the values last chosen.
fn arguments(
    ui: &mut Ui,
    accent: Accent,
    tool: &Tool,
    image: Option<&Example>,
    values: &theia_plugins::Values,
    width: f32,
) {
    // Under the command, past the name's column.
    let left = 12.0 + NAME_WIDTH + 12.0;
    ui.horizontal_top(|ui| {
        ui.add_space(left);
        ui.vertical(|ui| {
            let inner = width - left - 40.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 10.0;
            let Some(Example { path: input, kind }) = image else {
                paragraph(
                    ui,
                    "Open an image to see the arguments this tool gets for it.",
                    theme::SMALL,
                );
                return;
            };
            let preview = match tools::preview(tool, input, values) {
                Ok(preview) => preview,
                Err(problem) => {
                    problem_line(ui, &problem, inner);
                    return;
                }
            };
            let name = folder::file_name(input);
            let runs = if tool.accepts.fits(*kind) == Some(false) {
                format!("It doesn't take {name}, {kind}. It would run:")
            } else {
                format!("For {name}, it runs:")
            };
            paragraph(ui, &runs, theme::SMALL);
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
            ("name", "The name in the menus"),
            ("command", "The program, then its arguments"),
            (
                "output",
                "Where it writes: Compare opens it, and Theia never lets it be the image itself",
            ),
            (
                "detached",
                "true for apps with their own window: Theia starts them and doesn't wait",
            ),
            (
                "accepts",
                "Which images it takes. Without it, it takes them all",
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

/// How a tool says which images it takes, with examples.
fn which_images(ui: &mut Ui) {
    section(ui, "Which images it takes");
    let code = Some(tone::TEXT);
    let mut parts = vec![
        (
            "The menus grey a tool on an image it doesn't take, and say what it's for. Each \
             entry is ",
            None,
        ),
        ("sdr", code),
        (" or ", None),
        ("hdr", code),
        (
            ", a format, or both, and one that fits is enough. The formats are ",
            None,
        ),
    ];
    let formats: Vec<&str> = accepts::format_names().collect();
    for (index, format) in formats.iter().enumerate() {
        parts.push((format, code));
        parts.push((
            match formats.len() - index {
                1 => ".",
                2 => " and ",
                _ => ", ",
            },
            None,
        ));
    }
    explained(ui, &parts);
    example(ui, ACCEPTS_EXAMPLE);
}

/// Three tools' `accepts`: SDR images, HDR AVIF images, or both.
const ACCEPTS_EXAMPLE: &str = r#"accepts = ["sdr"]
accepts = ["hdr avif"]
accepts = ["sdr", "hdr avif"]"#;

/// How a tool asks for settings, with an example.
fn settings_to_ask_for(ui: &mut Ui, accent: Accent) {
    section(ui, "Settings to ask for");
    explained(
        ui,
        &[
            (
                "A tool can ask for numbers before it runs, in the same dialog as Theia's own \
                 plugins. Each goes to the end of the command as ",
                None,
            ),
            ("--key value", Some(tone::TEXT)),
            (", unless the command puts ", None),
            ("${key}", Some(accent.color)),
            (
                " where it wants it. In the output's name, it gives each value its own file.",
                None,
            ),
        ],
    );
    example(ui, SETTING_EXAMPLE);
}

/// A line, then the name of what follows.
fn section(ui: &mut Ui, name: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, tone::LINE),
    );
    widgets::label(ui, name, theme::strong(theme::HEADING), tone::TEXT);
}

/// Muted text with codes in it, each in its own tone: one block, so its
/// lines are spaced evenly.
fn explained(ui: &mut Ui, parts: &[(&str, Option<Color32>)]) {
    let mut job = egui::text::LayoutJob::default();
    for (text, code) in parts {
        let format = egui::TextFormat {
            font_id: match code {
                Some(_) => theme::numbers(),
                None => theme::text(theme::SMALL),
            },
            color: code.unwrap_or(tone::MUTED),
            line_height: Some(18.0),
            ..Default::default()
        };
        job.append(text, 0.0, format);
    }
    job.wrap.max_width = ui.available_width();
    ui.label(job);
}

/// Lines of tools.toml, in a box.
fn example(ui: &mut Ui, lines: &str) {
    Panel::NONE
        .fill(tone::FIELD)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(lines)
                        .font(egui::FontId::new(12.0, theme::numbers().family))
                        .color(tone::MUTED),
                )
                .wrap(),
            );
        });
}

/// A tool that asks for two settings, as tools.toml has it.
const SETTING_EXAMPLE: &str = r#"[[tool]]
name = "Upscale"
command = "python C:/Scripts/upscale.py ${input} ${output}"
output = "${input.dir}/upscaled/${input.stem} x${scale}.png"

[[tool.setting]]
key = "scale"
label = "Scale"
default = 2
min = 1
max = 4
unit = "×"

[[tool.setting]]
key = "denoise"
label = "Denoise"
default = 50
min = 0
max = 100
step = 5
unit = "%""#;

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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use egui::{Event, RawInput};
    use theia_core::color::Viewing;

    use super::*;
    use crate::about::About;
    use crate::library::Library;
    use crate::session::{Page, Session};
    use crate::thumbs::Facts;
    use crate::tools::ToolsFile;
    use crate::views::Thumb;

    /// Frames of Settings: what each drew, asked for and copied.
    struct Harness {
        ctx: egui::Context,
        time: f64,
        session: Session,
        library: Library,
        thumbs: HashMap<PathBuf, Thumb>,
        tools: ToolsFile,
        limit: Limit,
        shapes: Vec<egui::epaint::ClippedShape>,
        actions: Vec<Action>,
        copied: Vec<String>,
    }

    impl Harness {
        /// Settings open, at the Tools tab.
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
            let mut session = Session::new(Viewing::default());
            session.open_settings();
            let mut harness = Self {
                ctx,
                time: 0.0,
                session,
                library: Library::default(),
                thumbs: HashMap::new(),
                tools: ToolsFile::default(),
                limit: Ok(DEFAULT_LIMIT),
                shapes: Vec::new(),
                actions: Vec::new(),
                copied: Vec::new(),
            };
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
            let mut actions = Vec::new();
            let (session, library, thumbs) = (&mut self.session, &mut self.library, &self.thumbs);
            let tools = &self.tools;
            let about = About {
                thumbnail_limit: self.limit.clone(),
                ..About::test()
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    tools,
                    about: &about,
                    ..Frame::test(session, library, thumbs)
                };
                crate::views::show(ui, &mut frame);
                actions = std::mem::take(&mut frame.actions);
            });
            // The frame's texture updates are not drawn; epaint checks they
            // are handled.
            output.textures_delta.clear();
            self.actions = actions;
            self.copied = output
                .platform_output
                .commands
                .iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
            self.shapes = output.shapes;
        }

        /// The texts drawn last frame.
        fn texts(&self) -> Vec<String> {
            self.shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) => Some(shape.galley.text().to_owned()),
                    _ => None,
                })
                .collect()
        }

        fn count(&self, text: &str) -> usize {
            self.texts().iter().filter(|shown| *shown == text).count()
        }

        /// Click the middle of the `nth` text drawn last frame that reads
        /// `text`, from 0.
        fn click(&mut self, text: &str, nth: usize) {
            let at = self
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) if shape.galley.text() == text => {
                        Some(Rect::from_min_size(shape.pos, shape.galley.size()).center())
                    }
                    _ => None,
                })
                .nth(nth)
                .unwrap_or_else(|| panic!("“{text}” is on screen: {:?}", self.texts()));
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
    }

    /// The About tab shows the build, the display and the folders, and
    /// Copy details copies the first two as text.
    #[test]
    fn about_shows_this_build_and_copies_its_details() {
        let mut harness = Harness::new();
        assert_eq!(harness.count("In a command"), 1, "Tools shows first");
        harness.click("About", 0);
        assert_eq!(harness.session.settings_tab, SettingsTab::About);
        harness.run(Vec::new());
        assert_eq!(harness.count("In a command"), 0);
        let about = About::test();
        for text in [
            "Version",
            "0.2.0 (b5a8315)",
            "From the branch design/recent-and-visits",
            "Release",
            "203 nits",
            "NVIDIA GeForce RTX 5090",
            "Driver 621.47",
            "Graphics API",
            "DirectX 12",
            "Theia asks for DirectX 12 on Windows. Set WGPU_BACKEND to vulkan to use Vulkan.",
            r"C:\Users\me\AppData\Roaming\Theia",
            "386 MB of 1 GB. When it's full, the ones used longest ago go first.",
            "Temporary folder",
            r"C:\Users\me\AppData\Local\Temp\Theia",
            "23 files, 118 MB, from trying settings. Theia deletes the ones older than a week.",
        ] {
            assert_eq!(harness.count(text), 1, "{text}: {:?}", harness.texts());
        }
        // The output, as in the top bar.
        assert_eq!(harness.count("HDR"), 2);
        harness.click("Copy details", 0);
        let shown = Shown {
            output: Output::ScRgb,
            system_peak_nits: None,
            peak_override: None,
        };
        assert_eq!(harness.copied, [about::details(&about, shown)]);
        harness.run(Vec::new());
        assert_eq!(harness.count("Copied"), 1);
        assert_eq!(harness.count("Copy details"), 0);
    }

    /// Each folder opens in the file manager, and Copy path copies it and
    /// says so until Settings closes.
    #[test]
    fn about_opens_and_copies_its_folders() {
        let mut harness = Harness::new();
        harness.session.settings_tab = SettingsTab::About;
        harness.run(Vec::new());
        assert_eq!(harness.count("Open folder"), 3);
        harness.click("Open folder", 1);
        let about = About::test();
        assert_eq!(
            harness.actions,
            [Action::OpenFolder(about.thumbnails_dir.clone().unwrap())]
        );
        // The temporary folder, since 2026-12-22.
        harness.actions.clear();
        harness.click("Open folder", 2);
        assert_eq!(harness.actions, [Action::OpenFolder(about.temp_folder)]);
        harness.click("Copy path", 0);
        assert_eq!(harness.copied, [r"C:\Users\me\AppData\Roaming\Theia"]);
        harness.run(Vec::new());
        assert_eq!(
            (harness.count("Copied"), harness.count("Copy path")),
            (1, 2)
        );
        harness.session.leave_settings();
        assert_eq!(harness.session.about_copied, None);
    }

    /// The thumbnails' limit is chosen in their row; the chosen one says
    /// how much it holds, and clicking it again asks for nothing.
    #[test]
    fn the_thumbnail_limit_is_chosen_in_its_row() {
        let mut harness = Harness::new();
        harness.session.settings_tab = SettingsTab::About;
        harness.run(Vec::new());
        assert_eq!(harness.count("Keep up to"), 1);
        assert_eq!(harness.count("About 4,000 images"), 1);
        harness.click("10 GB", 0);
        assert_eq!(harness.actions, [Action::SetThumbnailLimit(10)]);
        harness.limit = Ok(10);
        harness.run(Vec::new());
        assert_eq!(harness.count("About 37,000 images"), 1);
        harness.click("10 GB", 0);
        assert_eq!(harness.actions, []);
        // One typed in settings.toml has its own button.
        assert_eq!(harness.count("50 GB"), 0);
        harness.limit = Ok(50);
        harness.run(Vec::new());
        assert_eq!(harness.count("50 GB"), 1);
        assert_eq!(harness.count("20 GB"), 1);
    }

    /// A mistake in settings.toml shows under the limits, with none chosen,
    /// and choosing one still works.
    #[test]
    fn a_mistake_in_the_limit_shows_in_its_row() {
        let mut harness = Harness::new();
        harness.session.settings_tab = SettingsTab::About;
        let problem = "settings.toml, line 2: thumbnail_limit has to be a whole number from 1 up.";
        harness.limit = Err(problem.to_owned());
        harness.run(Vec::new());
        let texts = harness.texts();
        assert!(
            texts.iter().any(|text| text.starts_with(problem)),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.ends_with(" images")),
            "{texts:?}"
        );
        harness.click("1 GB", 0);
        assert_eq!(harness.actions, [Action::SetThumbnailLimit(1)]);
    }

    /// The gear opens the tab shown last; Edit tools… opens Tools.
    #[test]
    fn settings_opens_at_the_tab_shown_last() {
        let mut harness = Harness::new();
        harness.click("About", 0);
        harness.session.leave_settings();
        assert_eq!(harness.session.page, Page::Library);
        harness.session.open_settings();
        assert_eq!(harness.session.settings_tab, SettingsTab::About);
        harness.session.leave_settings();
        harness.session.open_tools_settings();
        assert_eq!(harness.session.settings_tab, SettingsTab::Tools);
    }

    /// The tabs start where the page's column does.
    #[test]
    fn the_tabs_line_up_with_the_column() {
        assert_eq!(column(1440.0), (192.0, 1056.0));
        assert_eq!(column(800.0), (32.0, 736.0));
        let mut harness = Harness::new();
        let lefts = |harness: &Harness, text: &str| -> Vec<f32> {
            harness
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(shape) if shape.galley.text() == text => Some(shape.pos.x),
                    _ => None,
                })
                .collect()
        };
        // The tab, and the Tools tab's heading.
        assert_eq!(lefts(&harness, "Tools"), [192.0, 192.0]);
        harness.click("About", 0);
        harness.run(Vec::new());
        assert_eq!(lefts(&harness, "Theia"), [192.0]);
        assert_eq!(lefts(&harness, "Version"), [192.0 + 12.0]);
    }

    /// Each tool says which images it takes, and an open one what it would
    /// run on an image it doesn't take.
    #[test]
    fn tools_say_which_images_they_take() {
        let exe = std::env::current_exe().unwrap();
        let mut harness = Harness::new();
        harness.tools = ToolsFile::parse(&format!(
            "[[tool]]\nname = \"Any\"\ncommand = '\"{0}\" ${{input}}'\n\n\
             [[tool]]\nname = \"Upscale\"\ncommand = '\"{0}\" ${{input}}'\n\
             accepts = [\"sdr\", \"hdr avif\"]\n\
             [[tool.setting]]\nkey = \"scale\"\nlabel = \"Scale\"\nmin = 1\nmax = 4\n",
            exe.display()
        ));
        let path = PathBuf::from("shots").join("a.jxr");
        harness.session.files = vec![path.clone()];
        let facts = Facts {
            size: [512, 288],
            peak: 1.0,
            relative: true,
            hdr_file: true,
        };
        let drawable = true;
        harness
            .thumbs
            .insert(path, Thumb::Ready { facts, drawable });
        harness.run(Vec::new());
        for text in [
            "Only for SDR images and HDR AVIF images",
            "Asks for Scale, 1 to 4",
            "Which images it takes",
        ] {
            assert_eq!(harness.count(text), 1, "{text}: {:?}", harness.texts());
        }
        for (tool, runs) in [
            (0, "For a.jxr, it runs:"),
            (1, "It doesn't take a.jxr, an HDR JPEG XR. It would run:"),
        ] {
            harness.session.settings_tool = Some(tool);
            harness.run(Vec::new());
            assert_eq!(harness.count(runs), 1, "{runs}: {:?}", harness.texts());
        }
    }

    /// The examples of accepts read, as what the page says of them.
    #[test]
    fn the_examples_say_which_images() {
        let only_for = |line: &str| {
            let text = format!("[[tool]]\nname = \"t\"\ncommand = \"t ${{input}}\"\n{line}\n");
            ToolsFile::parse(&text).tools[0].accepts.only_for()
        };
        let read: Vec<String> = ACCEPTS_EXAMPLE.lines().filter_map(only_for).collect();
        assert_eq!(
            read,
            [
                "Only for SDR images",
                "Only for HDR AVIF images",
                "Only for SDR images and HDR AVIF images"
            ]
        );
    }

    /// The example reads as a tool that asks for two settings.
    #[test]
    fn the_example_is_a_tool_that_asks() {
        let file = crate::tools::ToolsFile::parse(SETTING_EXAMPLE);
        assert_eq!(file.problem, None);
        let tool = &file.tools[0];
        let problem = tool.problem.as_deref().unwrap_or("");
        assert!(
            problem.is_empty() || problem.starts_with("Not found: python"),
            "{problem}"
        );
        assert_eq!(
            asks_for(tool).as_deref(),
            Some("Asks for Scale, 1× to 4×; Denoise, 0% to 100%")
        );
    }
}
