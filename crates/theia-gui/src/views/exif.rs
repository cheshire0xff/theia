//! The EXIF section of the details' Image tab: the few rows people look
//! for, and under them, when opened, every tag in the file.

use std::path::Path;
use std::sync::Arc;

use egui::{Align, Layout, Sense, Ui, vec2};
use theia_codecs::Exif;
use theia_codecs::exif::Tag;

use super::details::{facts, heading, muted_note, section};
use crate::icons::Icon;
use crate::inspect;
use crate::session::Session;
use crate::theme::{self, Accent, tone};
use crate::widgets;

/// How wide the tags' names are, and the gap to their values.
const NAMES: f32 = 164.0;
const GAP: f32 = 12.0;
/// How long the copy button says "Copied", in seconds.
const COPIED_SECONDS: f64 = 2.0;

pub fn show(ui: &mut Ui, accent: Accent, session: &mut Session, path: &Path, exif: &Exif) {
    section(ui, true, |ui| {
        heading(ui, "EXIF");
        let rows = inspect::exif_rows(exif);
        if !rows.is_empty() {
            facts(ui, &rows);
        }
        if exif.damaged {
            muted_note(
                ui,
                if exif.tags.is_empty() {
                    "This file has EXIF, but Theia can't read it."
                } else {
                    "Theia can't read part of this file's EXIF."
                },
            );
        }
        if exif.tags.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            let (icon, hint) = if session.exif_open {
                (Icon::Fold, "Hide the list")
            } else {
                (Icon::DropDown, "Show every EXIF tag in this file")
            };
            let label = match exif.tags.len() {
                1 => "The only tag".to_owned(),
                count => format!("All {count} tags"),
            };
            if widgets::text_button(ui, accent, &label, Some(icon))
                .on_hover_text(hint)
                .clicked()
            {
                session.exif_open = !session.exif_open;
            }
            if session.exif_open {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy_button(ui, accent, session, path, exif);
                });
            }
        });
        if session.exif_open {
            ui.add_space(2.0);
            list(ui, exif);
        }
    });
}

fn copy_button(ui: &mut Ui, accent: Accent, session: &mut Session, path: &Path, exif: &Exif) {
    let now = ui.input(|input| input.time);
    let left = session
        .exif_copied
        .as_ref()
        .filter(|(copied, _)| copied == path)
        .map_or(0.0, |(_, at)| at + COPIED_SECONDS - now);
    let label = if left > 0.0 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(left));
        "Copied"
    } else {
        "Copy all"
    };
    if widgets::text_button(ui, accent, label, Some(Icon::Copy))
        .on_hover_text("Copy every name and value as text")
        .clicked()
    {
        ui.ctx().copy_text(inspect::exif_text(exif));
        session.exif_copied = Some((path.to_owned(), now));
    }
}

/// Every tag in the file's order, the location's and the thumbnail's under
/// headings of their own.
fn list(ui: &mut Ui, exif: &Exif) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        let mut above = None;
        for tag in &exif.tags {
            let title = inspect::exif_heading(tag.group);
            if above.is_some_and(|above| above != title) {
                ui.add_space(18.0 - 5.0);
            }
            if above != Some(title)
                && let Some(title) = title
            {
                widgets::label(ui, title, theme::strong(theme::SMALL), tone::TEXT);
                ui.add_space(8.0 - 5.0);
            }
            above = Some(title);
            row(ui, tag);
        }
    });
}

fn row(ui: &mut Ui, tag: &Tag) {
    let font = theme::text(theme::SMALL);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let name = broken_name(&tag.name(), |part| {
            let galley = ui
                .painter()
                .layout_no_wrap(part.to_owned(), font.clone(), tone::MUTED);
            galley.size().x <= NAMES
        });
        let galley = ui
            .painter()
            .layout(name, font.clone(), tone::MUTED, f32::INFINITY);
        let (rect, _) = ui.allocate_exact_size(vec2(NAMES, galley.size().y), Sense::hover());
        ui.painter()
            .galley(rect.min, Arc::clone(&galley), tone::MUTED);
        // The maker's data and its like aren't text, but some programs put
        // whole documents into a tag. Copy all has them whole.
        let text = inspect::shortened(&tag.text());
        ui.add(egui::Label::new(egui::RichText::new(text).font(font).color(tone::TEXT)).wrap());
    });
}

/// A name in lines that fit, broken before capitals: JPEGInterchangeFormat,
/// then Length.
fn broken_name(name: &str, fits: impl Fn(&str) -> bool) -> String {
    let mut lines = String::new();
    let mut rest = name;
    while !fits(rest) {
        let bytes = rest.as_bytes();
        let at = (1..bytes.len())
            .rev()
            .filter(|&at| bytes[at].is_ascii_uppercase() && !bytes[at - 1].is_ascii_uppercase())
            .find(|&at| fits(&rest[..at]));
        let Some(at) = at else { break };
        lines.push_str(&rest[..at]);
        lines.push('\n');
        rest = &rest[at..];
    }
    lines + rest
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use egui::{Event, Modifiers, OutputCommand, PointerButton, RawInput, Rect, Shape, pos2};
    use theia_codecs::exif::{Group, SOFTWARE, Value};
    use theia_core::color::Viewing;

    use super::*;
    use crate::library::Library;
    use crate::loader::{self, LoadedImage};
    use crate::session::DetailsTab;
    use crate::views::{Current, Frame, details};

    fn loaded(name: &str) -> LoadedImage {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets");
        loader::decode(&assets.join(name)).expect("the asset decodes")
    }

    /// The Image tab, drawn and clicked without a window.
    struct Harness {
        ctx: egui::Context,
        session: Session,
        width: f32,
        time: f64,
        /// Each text of the last frame, and where it is.
        texts: Vec<(String, Rect)>,
        copied: Option<String>,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
            let mut session = Session::new(Viewing::default());
            session.tab = DetailsTab::Image;
            Self {
                ctx,
                session,
                width: 420.0,
                time: 0.0,
                texts: Vec::new(),
                copied: None,
            }
        }

        fn run(&mut self, image: &LoadedImage, events: Vec<Event>) {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    pos2(0.0, 0.0),
                    vec2(self.width, 3000.0),
                )),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            let mut library = Library::default();
            let thumbs = HashMap::new();
            let session = &mut self.session;
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut frame = Frame {
                    current: Current::Ready(image),
                    ..Frame::test(session, &mut library, &thumbs)
                };
                details::show(ui, &mut frame);
            });
            output.textures_delta.clear();
            for command in output.platform_output.commands {
                if let OutputCommand::CopyText(text) = command {
                    self.copied = Some(text);
                }
            }
            self.texts = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    Shape::Text(text) => Some((
                        text.galley.text().to_owned(),
                        text.galley.rect.translate(text.pos.to_vec2()),
                    )),
                    _ => None,
                })
                .collect();
        }

        fn find(&self, wanted: &str) -> Option<Rect> {
            let found = self.texts.iter().find(|(text, _)| text == wanted);
            found.map(|(_, rect)| *rect)
        }

        fn click(&mut self, image: &LoadedImage, label: &str) {
            let at = self.find(label).expect(label).center();
            self.run(image, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                let click = Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                self.run(image, vec![click]);
            }
            self.run(image, vec![Event::PointerGone]);
        }
    }

    #[test]
    fn the_short_rows_show_and_the_list_opens() {
        let photo = loaded("exif/phone.jpg");
        let mut harness = Harness::new();
        harness.run(&photo, Vec::new());
        for text in [
            "EXIF",
            "Google Pixel 9 · HDR+ 1.0",
            "A test picture",
            "2026-06-14 18:32",
            "Saved in this file",
            "All 18 tags",
        ] {
            assert!(harness.find(text).is_some(), "{text}: {:?}", harness.texts);
        }
        // Where it was taken shows only in the list.
        assert_eq!(harness.find("48° 51′ 14.4″"), None);
        assert_eq!(harness.find("Copy all"), None);

        harness.click(&photo, "All 18 tags");
        assert!(harness.session.exif_open);
        let place = harness.find("48° 51′ 14.4″").expect("the list is open");
        assert!(harness.find("FNumber").is_some());
        // Names and values are in two columns, and the groups in order.
        let name = harness.find("GPSLatitude").unwrap();
        assert_eq!(place.left() - name.left(), NAMES + GAP);
        assert!(harness.find("LensModel").unwrap().bottom() < name.top());

        harness.click(&photo, "Copy all");
        let copied = harness.copied.clone().expect("copied");
        assert!(copied.starts_with("ImageDescription: A test picture\nMake: Google\n"));
        assert!(copied.contains("\n\nLocation\nGPSVersionID: 2.3.0.0\n"));
        assert!(harness.find("Copied").is_some());
        harness.time += COPIED_SECONDS;
        harness.run(&photo, Vec::new());
        assert!(harness.find("Copy all").is_some());

        // It stays open on the next image, and closes again.
        let ring = loaded("R2020-sRGB-color-ring.jpg");
        harness.run(&ring, Vec::new());
        assert!(harness.find("Thumbnail").is_some());
        assert!(harness.find("Location").is_none());
        let count = ring.image.source.exif.as_ref().unwrap().tags.len();
        harness.click(&ring, &format!("All {count} tags"));
        assert!(!harness.session.exif_open);
        assert!(harness.find("Thumbnail").is_none());
    }

    #[test]
    fn no_exif_has_no_section_and_damage_is_said() {
        let mut harness = Harness::new();
        harness.session.exif_open = true;
        let mut image = loaded("kodim07.png");
        harness.run(&image, Vec::new());
        assert_eq!(harness.find("EXIF"), None);

        let mut show = |exif: Exif| {
            Arc::get_mut(&mut image.image).unwrap().source.exif = Some(exif);
            harness.run(&image, Vec::new());
            let texts = harness.texts.iter().map(|(text, _)| text.clone());
            texts.collect::<Vec<_>>()
        };
        let texts = show(Exif {
            tags: Vec::new(),
            damaged: true,
        });
        assert!(texts.contains(&"This file has EXIF, but Theia can't read it.".to_owned()));
        assert!(!texts.iter().any(|text| text.contains("tag")), "{texts:?}");
        let texts = show(Exif {
            tags: vec![Tag {
                group: Group::Image,
                id: SOFTWARE,
                value: Value::Text("a program".to_owned()),
            }],
            damaged: true,
        });
        for text in [
            "Theia can't read part of this file's EXIF.",
            "The only tag",
            "Copy all",
        ] {
            assert!(texts.contains(&text.to_owned()), "{text}: {texts:?}");
        }
    }

    /// In the narrowest sidebar long values and names wrap: nothing leaves
    /// it at the right.
    #[test]
    fn long_texts_stay_inside_the_narrowest_sidebar() {
        let mut image = loaded("exif/phone.jpg");
        let exif = &mut Arc::get_mut(&mut image.image).unwrap().source.exif;
        let tags = &mut exif.as_mut().unwrap().tags;
        tags[0].value = Value::Text("word".repeat(20_000) + "\nmore\nlines");
        tags.push(Tag {
            group: Group::Thumbnail,
            id: 0x0202,
            value: Value::Numbers(vec![17_204]),
        });
        let mut harness = Harness::new();
        harness.width = 320.0;
        harness.session.exif_open = true;
        harness.run(&image, Vec::new());
        assert!(
            harness
                .find("JPEGInterchangeFormat\nLength")
                .is_some_and(|name| name.width() <= NAMES),
            "{:?}",
            harness.texts
        );
        let long = harness.texts.iter().filter(|(text, _)| text.len() > 500);
        assert_eq!(long.count(), 2, "the row and the list, shortened");
        for (text, rect) in &harness.texts {
            assert!(rect.right() <= 320.0 - 24.0 + 1.0, "{rect:?}: {text}");
        }
    }

    #[test]
    fn names_break_before_capitals() {
        let fits = |part: &str| part.len() <= 21;
        assert_eq!(broken_name("Make", fits), "Make");
        assert_eq!(
            broken_name("JPEGInterchangeFormatLength", fits),
            "JPEGInterchangeFormat\nLength"
        );
        assert_eq!(
            broken_name("SourceExposureTimesOfCompositeImage", fits),
            "SourceExposureTimesOf\nCompositeImage"
        );
        // Nowhere to break: it stays whole.
        assert_eq!(broken_name("X", |_| false), "X");
    }
}
