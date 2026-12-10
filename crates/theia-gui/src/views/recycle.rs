//! Move to Recycle Bin on screen (docs/design/README.md, Move to Recycle
//! Bin): the bin in the image view's top bar, Del, and the notice that
//! offers Undo. The library's menu and marking bar ask for it too.

use std::path::{Path, PathBuf};

use egui::{Event, Key, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};

use super::{Action, Frame, tools};
use crate::folder;
use crate::icons::Icon;
use crate::recycle::{Notice, bin_name};
use crate::theme::{self, tone};
use crate::widgets;

/// "Move to Recycle Bin", or "Move to Trash" on Linux, as Dolphin says.
pub fn label() -> String {
    format!("Move to {}", bin_name())
}

/// The bin after Mark in the image view's top bar.
pub fn button(ui: &mut Ui, frame: &mut Frame<'_>) {
    let hint = format!("{} (Del)", label());
    if widgets::icon_button(ui, frame.accent, Icon::Bin, &hint, false).clicked() {
        move_current(frame);
    }
}

/// Whether Del was pressed this frame. A held key's repeats are used up but
/// move nothing: they would move one image after another, and Undo brings
/// back only the last.
pub fn del_pressed(ctx: &egui::Context) -> bool {
    ctx.input_mut(|input| {
        let mut pressed = false;
        input.events.retain(|event| match event {
            Event::Key {
                key: Key::Delete,
                pressed: true,
                repeat,
                modifiers,
                ..
            } if modifiers.is_none() => {
                pressed |= !repeat;
                false
            }
            _ => true,
        });
        pressed
    })
}

/// Del in the image view: the image shown goes, and the next one shows.
pub fn move_current(frame: &mut Frame<'_>) {
    if let Some(current) = frame.session.current() {
        frame
            .actions
            .push(Action::MoveToBin(vec![current.to_owned()]));
    }
}

/// The last move's notice: what went, with Undo and, for an image with the
/// same name in another format, Also move; or what didn't, and why.
pub fn notice(ui: &mut Ui, frame: &mut Frame<'_>, notice: &Notice, width: f32) {
    let accent = frame.accent;
    tools::notice_panel(ui, width, |ui, inner| {
        let (rect, _) = ui.allocate_exact_size(vec2(inner, 40.0), Sense::hover());
        let failed = notice
            .problem
            .as_ref()
            .filter(|problem| problem.putting_back || notice.moved.is_empty());
        let (icon, tint, title, paths) = match failed {
            Some(problem) if problem.putting_back => (
                Icon::Failed,
                tone::ERROR,
                format!("Couldn't put back from the {}", bin_name()),
                &problem.paths,
            ),
            Some(problem) => (
                Icon::Failed,
                tone::ERROR,
                format!("Couldn't move to the {}", bin_name()),
                &problem.paths,
            ),
            None if notice.moved.len() == 1 => (
                Icon::Bin,
                tone::MUTED,
                format!("Moved to the {}", bin_name()),
                &notice.moved,
            ),
            None => (
                Icon::Bin,
                tone::MUTED,
                format!("Moved {} images to the {}", notice.moved.len(), bin_name()),
                &notice.moved,
            ),
        };
        icon.paint(
            ui,
            Rect::from_min_size(pos2(rect.left(), rect.top() + 1.0), Vec2::splat(20.0)),
            tint,
        );
        let full = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        tools::notice_title(
            ui,
            ui.id().with("recycled detail"),
            rect,
            28.0,
            [&title, &names(paths), &full],
        );
        if tools::notice_close(ui, rect, ui.id().with("close recycled")) {
            frame.actions.push(Action::DismissRecycled);
        }
        match (&notice.problem, failed) {
            (Some(problem), Some(_)) => why(ui, &problem.why, tone::MUTED),
            // Some went and some didn't.
            (Some(problem), None) => why(
                ui,
                &format!("Couldn't move {}: {}", names(&problem.paths), problem.why),
                tone::WARN,
            ),
            (None, _) => {}
        }
        if notice.moved.is_empty() && notice.partner.is_none() {
            return;
        }
        ui.horizontal(|ui| {
            if !notice.moved.is_empty() {
                let hint = if notice.moved.len() == 1 {
                    "Put it back where it was"
                } else {
                    "Put them back where they were"
                };
                if widgets::text_button(ui, accent, "Undo", None)
                    .on_hover_text(hint)
                    .clicked()
                {
                    frame.actions.push(Action::PutBack);
                }
            }
            if let Some(partner) = &notice.partner {
                let label = format!("Also move the {}", format_name(partner));
                let hint = format!(
                    "Move {}, the same name in another format, to the {} too",
                    folder::file_name(partner),
                    bin_name()
                );
                if widgets::text_button(ui, accent, &label, None)
                    .on_hover_text(hint)
                    .clicked()
                {
                    frame.actions.push(Action::AlsoMoveToBin(partner.clone()));
                }
            }
        });
    });
}

/// Why something didn't happen, wrapped.
fn why(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(theme::SMALL).color(color)).wrap());
}

/// The images' names: "shot.jxr", "shot.jxr and .avif" for one name in two
/// formats, or "a.jxr, b.png and 3 more".
fn names(paths: &[PathBuf]) -> String {
    let name = |path: &PathBuf| folder::file_name(path);
    match paths {
        [] => String::new(),
        [one] => name(one),
        [a, b] if a.file_stem() == b.file_stem() && a.parent() == b.parent() => {
            format!("{} and .{}", name(a), extension(b))
        }
        [a, b] => format!("{} and {}", name(a), name(b)),
        [a, b, rest @ ..] => format!("{}, {} and {} more", name(a), name(b), rest.len()),
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The format by its extension, as people say it: AVIF, JXR, PNG.
fn format_name(path: &Path) -> String {
    extension(path).to_uppercase()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use egui::{Event, Key, Modifiers};
    use theia_core::color::Viewing;

    use super::*;
    use crate::library::Library;
    use crate::recycle::Problem;
    use crate::session::{Page, Session};

    fn session() -> Session {
        let mut session = Session::new(Viewing::default());
        session.files = ["shot.jxr", "shot.avif", "next.png"]
            .map(|name| PathBuf::from("captures").join(name))
            .to_vec();
        session.page = Page::Image;
        session
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    /// Run a frame of the views with `events` and the notice, and return
    /// the actions it asked for.
    fn frame_with(
        session: &mut Session,
        notice: Option<&Notice>,
        events: Vec<Event>,
    ) -> Vec<Action> {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        theme::install(&ctx, crate::theme::Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut library = Library::default();
        let thumbs = HashMap::new();
        let mut actions = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |ui| {
            let mut frame = Frame::test(session, &mut library, &thumbs);
            frame.recycled = notice;
            super::super::show(ui, &mut frame);
            actions = std::mem::take(&mut frame.actions);
        })
        // The frame's texture updates are not drawn; epaint checks they are
        // handled.
        .textures_delta
        .clear();
        actions
    }

    #[test]
    fn del_moves_the_image_shown() {
        let mut session = session();
        let actions = frame_with(&mut session, None, vec![key(Key::Delete)]);
        assert_eq!(
            actions,
            [Action::MoveToBin(vec![
                PathBuf::from("captures").join("shot.jxr")
            ])]
        );
    }

    /// Del held down: egui marks the presses after the first as repeats,
    /// and they move nothing.
    #[test]
    fn a_held_del_moves_one_image() {
        let ctx = egui::Context::default();
        let mut presses = 0;
        for _ in 0..3 {
            let input = egui::RawInput {
                events: vec![key(Key::Delete)],
                ..Default::default()
            };
            ctx.run_ui(input, |ui| presses += usize::from(del_pressed(ui.ctx())))
                .textures_delta
                .clear();
        }
        assert_eq!(presses, 1);
    }

    #[test]
    fn the_notice_names_what_went_and_what_didnt() {
        let shot = PathBuf::from("captures").join("shot.jxr");
        let avif = PathBuf::from("captures").join("shot.avif");
        assert_eq!(names(std::slice::from_ref(&shot)), "shot.jxr");
        assert_eq!(names(&[shot.clone(), avif.clone()]), "shot.jxr and .avif");
        let elsewhere = PathBuf::from("older").join("shot.avif");
        assert_eq!(names(&[shot.clone(), elsewhere]), "shot.jxr and shot.avif");
        assert_eq!(format_name(&avif), "AVIF");

        // Drawn in every state without a problem.
        let mut session = session();
        let moved = Notice {
            moved: vec![shot.clone()],
            partner: Some(avif.clone()),
            problem: None,
        };
        let failed = Notice {
            moved: Vec::new(),
            partner: None,
            problem: Some(Problem {
                paths: vec![shot.clone()],
                why: "Its drive has no Recycle Bin.".to_owned(),
                putting_back: false,
            }),
        };
        for notice in [&moved, &failed] {
            assert!(frame_with(&mut session, Some(notice), Vec::new()).is_empty());
        }
    }
}
