//! Sets on screen (FR-6.5; docs/design/README.md, Sets). In Compare, the
//! line under the layouts goes from set to set and keeps the images on
//! screen as one, or removes it. In the library, a button after the folder's
//! name opens its sets. ../sets.rs says what they are.

use std::path::Path;

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Ui, Vec2, vec2};

use super::Frame;
use super::image::place;
use super::strip::{Arrows, LINE_HEIGHT, Line, Part, click_or_hover, pointed_at};
use crate::compare::{Comparison, letter};
use crate::icons::Icon;
use crate::library::Place;
use crate::session::Page;
use crate::theme::{self, tone};
use crate::widgets;

/// The button beside the arrows, with its key while there is room.
const SAVE: &str = "Save as set";
const SAVE_KEY: &str = "Ctrl+S";
const KEY_SIZE: f32 = 12.0;
const KEY_COLOR: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
const PADDING: f32 = 12.0;
/// Between the arrows and the button, and between its words and its key.
const GAP: f32 = 6.0;
const KEY_GAP: f32 = 8.0;

/// What a click or a key in Compare asks of the sets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Ask {
    /// Go to the set before (-1) or the next one (1).
    Go(isize),
    Save,
    Remove,
}

impl Ask {
    pub fn act(self, frame: &mut Frame<'_>, comparison: &mut Comparison) {
        let session = &mut *frame.session;
        match self {
            Self::Go(by) => {
                if session.go_to_set(comparison, by) {
                    lead_back(frame, comparison);
                }
            }
            // Of a set, only the labels can have changed.
            Self::Save if session.saved_at(comparison).is_some() => session.keep_labels(comparison),
            Self::Save => {
                if obstacle(frame, comparison).is_none() {
                    frame.session.save_set(comparison);
                }
            }
            Self::Remove => session.remove_set(comparison),
        }
    }
}

/// Esc leads back to the set on screen: what Compare was opened from goes to
/// the set's first image that it lists, unless it is on one of them. It lists
/// none of a folder inside.
fn lead_back(frame: &mut Frame<'_>, comparison: &Comparison) {
    let session = &mut *frame.session;
    let is_there = |path: &Path| comparison.contains(path);
    let mut images = comparison.images.iter().map(|entry| &entry.path);
    if session.compare_from == Page::Library {
        let listing = frame.library.current_listing();
        let listed = listing.map_or(&[][..], |listing| &listing.images);
        let first = images.find(|path| listed.iter().any(|image| image.path == **path));
        if !frame.library.focus.as_deref().is_some_and(is_there) && first.is_some() {
            frame.library.focus = first.cloned();
            frame.library.reveal_focus = true;
        }
    } else if !session.current().is_some_and(is_there)
        && let Some(index) =
            images.find_map(|path| session.files.iter().position(|file| file == path))
    {
        session.go_to(index);
    }
}

/// Why these images can't be saved as a set, or None when they can.
fn obstacle(frame: &Frame<'_>, comparison: &Comparison) -> Option<String> {
    let mut images = comparison.images.iter();
    if images.len() < 2 {
        return Some("A set has two images or more".to_owned());
    }
    let temporary = |path: &Path| path.starts_with(&frame.about.temp_folder);
    if let Some(index) = images.position(|entry| temporary(&entry.path)) {
        let letter = letter(index);
        return Some(format!(
            "{letter} is in the temporary folder: Keep it first"
        ));
    }
    let Some(folder) = frame.session.set_folder(comparison) else {
        return Some("The images of a set are all on one drive".to_owned());
    };
    let here = &frame.session.sets.here;
    let unreadable = here.folder == folder && !here.readable;
    here.problem.clone().filter(|_| unreadable)
}

/// Compare's line: the arrows, then the set these images are, lit and with
/// ✕, or the button that saves them as one.
pub(super) fn line(
    row: &Ui,
    rect: Rect,
    frame: &Frame<'_>,
    comparison: &Comparison,
) -> Option<Ask> {
    let session = &*frame.session;
    let accent = frame.accent;
    let arrows = Arrows {
        icons: [Icon::Up, Icon::Down],
        hints: ["Previous set (Up)", "Next set (Down)"],
        lead: [-1, 1].map(|by| session.set_beside(comparison, by).is_some()),
    };
    let here = &session.sets.here;
    let is_here = session.set_folder(comparison).as_ref() == Some(&here.folder);
    let problem = here.problem.as_deref().filter(|_| is_here);

    let Some(at) = session.saved_at(comparison) else {
        let mut ask = arrows.show(row, rect, accent, false).map(Ask::Go);
        let left = rect.left_top() + vec2(Arrows::WIDTH + GAP, 0.0);
        let save = save_button(row, left, rect.right(), frame, comparison);
        if save.clicked() {
            ask = Some(Ask::Save);
        }
        if let Some(problem) = problem {
            warning(row, save.rect.right_top(), problem);
        }
        return ask;
    };

    // Named after its first image, as the sets are in order.
    let sets = &here.sets;
    let first = &sets[at].images[0].path;
    let mut images = comparison.images.iter();
    let first = images.position(|entry| entry.path == *first).unwrap_or(0);
    let set = Line {
        arrows,
        name: comparison.shot(first),
        place: match problem {
            Some(_) => String::new(),
            None => place(at + 1, sets.len()),
        },
        hint: format!("A set of this folder, kept in {}", theia_sets::FILE_NAME),
        lit: true,
        kept: LINE_HEIGHT,
    };
    let mut ask = match set.show(row, rect, accent, false) {
        Some(Part::Arrow(by)) => Some(Ask::Go(by)),
        _ => None,
    };
    let end = rect.right_top() - vec2(LINE_HEIGHT, 0.0);
    if let Some(problem) = problem {
        warning(row, end - vec2(LINE_HEIGHT, 0.0), problem);
    }
    let rect = Rect::from_min_size(end, Vec2::splat(LINE_HEIGHT));
    let remove = row.interact(rect, row.id().with("remove set"), Sense::click());
    pointed_at(row, &remove, rect, accent);
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
    Icon::Close.paint(row, icon, accent.color);
    if remove
        .on_hover_text("Remove this set. Its images stay.")
        .clicked()
    {
        ask = Some(Ask::Remove);
    }
    ask
}

/// Save as set, with its key where there is room before `right`.
fn save_button(
    row: &Ui,
    left: Pos2,
    right: f32,
    frame: &Frame<'_>,
    comparison: &Comparison,
) -> Response {
    let obstacle = obstacle(frame, comparison);
    let usable = obstacle.is_none();
    let [font, key_font] = [theme::strong(theme::SMALL), theme::text(KEY_SIZE)];
    let words = widgets::text_width(row, SAVE, &font);
    let short = 2.0 * PADDING + words;
    let long = short + KEY_GAP + widgets::text_width(row, SAVE_KEY, &key_font);
    // A warning may follow it.
    let with_key = left.x + long + LINE_HEIGHT <= right;
    let width = if with_key { long } else { short };
    let rect = Rect::from_min_size(left, vec2(width.ceil(), LINE_HEIGHT));

    let id = row.id().with("save as set");
    let response = row.interact(rect, id, click_or_hover(usable));
    let (fill, color, key_color) = if !usable {
        (tone::FIELD, tone::MARK, tone::MARK)
    } else if response.hovered() {
        (tone::FIELD_HOVER, tone::TEXT, KEY_COLOR)
    } else {
        (tone::FIELD, tone::TEXT, KEY_COLOR)
    };
    let painter = row.painter();
    painter.rect_filled(rect, CornerRadius::same(4), fill);
    let line = widgets::baseline(&font, rect.center().y);
    let paint = |text: &str, font, color, left| {
        let galley = painter.layout_no_wrap(text.to_owned(), font, color);
        painter.galley(widgets::on_baseline(&galley, left, line), galley, color);
    };
    let text = rect.left() + PADDING;
    paint(SAVE, font, color, text);
    if with_key {
        paint(SAVE_KEY, key_font, key_color, text + words + KEY_GAP);
    }
    widgets::focus_ring(row, response.has_focus(), rect, 4, frame.accent);
    response.on_hover_text(obstacle.unwrap_or_else(|| {
        if frame.session.changes_open_set(comparison) {
            format!("Change the set to these images ({SAVE_KEY})")
        } else {
            format!("Keep these images as a set of this folder ({SAVE_KEY})")
        }
    }))
}

/// What is wrong with the sets' file, in a tooltip.
fn warning(row: &Ui, at: Pos2, problem: &str) {
    let rect = Rect::from_min_size(at, Vec2::splat(LINE_HEIGHT));
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    Icon::Warning.paint(row, icon, tone::WARN);
    row.interact(rect, row.id().with("sets problem"), Sense::hover())
        .on_hover_text(problem);
}

/// What the library has after the name of a folder with sets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum InLibrary {
    /// The button that opens them: "Compare 27 sets" and an icon, or in a
    /// narrow window "27 sets".
    Open { words: String, narrow: bool },
    /// Why they can't be read.
    Unreadable(String),
}

const UNREADABLE: &str = "Sets can't be read";

impl InLibrary {
    /// None for a folder without sets.
    pub fn of(frame: &Frame<'_>, narrow: bool) -> Option<Self> {
        let here = &frame.session.sets.here;
        if frame.library.place != Place::Folder(here.folder.clone()) {
            return None;
        }
        if let Some(problem) = here.problem.clone().filter(|_| !here.readable) {
            return Some(Self::Unreadable(problem));
        }
        let sets = match here.sets.len() {
            0 => return None,
            1 => "1 set".to_owned(),
            count => format!("{count} sets"),
        };
        let words = if narrow {
            sets
        } else {
            format!("Compare {sets}")
        };
        Some(Self::Open { words, narrow })
    }

    /// The width [`Self::show`] takes.
    pub fn width(&self, ui: &Ui) -> f32 {
        match self {
            Self::Open { words, narrow } => {
                let icon = if *narrow { 0.0 } else { 24.0 };
                icon + widgets::text_width(ui, words, &theme::strong(theme::BODY))
            }
            Self::Unreadable(_) => {
                let words = widgets::text_width(ui, UNREADABLE, &theme::text(theme::SMALL));
                16.0 + ui.spacing().item_spacing.x + words
            }
        }
    }

    pub fn show(&self, ui: &mut Ui, frame: &mut Frame<'_>) {
        match self {
            Self::Open { words, narrow } => {
                let icon = (!narrow).then_some(Icon::SideBySide);
                let button = widgets::strong_text_button(ui, frame.accent, words, icon);
                let hint = "The sets kept in this folder. Opens the first in Compare; Down goes \
                            to the next one.";
                if button.on_hover_text(hint).clicked() {
                    frame.session.open_set(0);
                    if let Some(set) = frame.session.comparison.take() {
                        lead_back(frame, &set);
                        frame.session.comparison = Some(set);
                    }
                }
            }
            Self::Unreadable(problem) => {
                let (rect, icon) = ui.allocate_exact_size(vec2(16.0, 32.0), Sense::hover());
                let square = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
                Icon::Warning.paint(ui, square, tone::WARN);
                icon.on_hover_text(problem);
                widgets::label(ui, UNREADABLE, theme::text(theme::SMALL), tone::MUTED)
                    .on_hover_text(problem);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use egui::{Event, Key, Modifiers, pos2};
    use theia_sets::{Image, Set};

    use super::super::strip::tests::{Drawn, Window};
    use super::*;
    use crate::folder::file_name;
    use crate::library::{ImageFile, Listing};
    use crate::sets::{FolderSets, SetHere};

    /// The folder's images: two pairs that are sets, and two in none.
    const SHOTS: [&str; 6] = ["01.png", "02.png", "03.png", "04.png", "05.png", "06.png"];

    fn set(images: &[(&str, &str)]) -> SetHere {
        let images: Vec<Image> = images
            .iter()
            .map(|(name, label)| Image {
                path: Path::new("coast").join(name),
                label: (*label).to_owned(),
            })
            .collect();
        SetHere {
            kept: Set {
                images: images.clone(),
            },
            images,
        }
    }

    /// In the image view of a folder with two sets.
    fn coast() -> Window {
        let mut window = Window::new(&SHOTS, 0);
        window.session.sets_read(FolderSets {
            folder: "coast".into(),
            sets: vec![
                set(&[("01.png", "off"), ("02.png", "DLSS 5")]),
                set(&[("05.png", ""), ("06.png", "")]),
            ],
            problem: None,
            readable: true,
        });
        window
    }

    /// The library of the same folder.
    fn library() -> Window {
        let mut window = coast();
        let place = Place::Folder("coast".into());
        let images = SHOTS.iter().map(|name| ImageFile {
            path: Path::new("coast").join(name),
            size: 0,
            modified: 0,
        });
        window.library.opened = vec!["coast".into()];
        window.library.place = place.clone();
        window.library.listing = Some(Listing {
            place,
            folders: Vec::new(),
            recent: Vec::new(),
            images: images.collect::<Vec<_>>().into(),
            error: None,
        });
        window.session.page = Page::Library;
        window.settle();
        window
    }

    /// Marked images, compared.
    fn compare(window: &mut Window, names: &[&str]) {
        for name in names {
            window
                .session
                .toggle_mark_of(&Path::new("coast").join(name));
        }
        assert!(window.session.start_comparing());
        window.settle();
    }

    /// What the watcher does with the changes, but for the file. Returns
    /// how many there were.
    fn write(window: &mut Window) -> usize {
        let changes = window.session.take_set_changes();
        let mut here = window.session.sets.here.clone();
        for change in &changes {
            let old = change.old.as_ref();
            here.sets
                .retain(|set| !old.is_some_and(|old| old.is(&set.kept)));
            here.sets.extend(change.new.iter().map(|new| SetHere {
                kept: new.clone(),
                images: new.images.clone(),
            }));
        }
        here.sets
            .sort_by_key(|set| set.images[0].path.to_path_buf());
        window.session.sets_read(here);
        window.settle();
        changes.len()
    }

    /// The images compared.
    fn compared(window: &Window) -> String {
        assert_eq!(window.session.page, Page::Compare);
        let marks = window.session.marks().into_iter().map(file_name);
        marks.collect::<Vec<_>>().join(" ")
    }

    fn save_by_key(window: &mut Window) -> Drawn {
        window.frame(vec![Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL | Modifiers::COMMAND,
        }])
    }

    /// The line's left and right ends, on its middle.
    const UP: Pos2 = Pos2::new(16.0 + 14.0, 108.0);
    const DOWN: Pos2 = Pos2::new(16.0 + 28.0 + 14.0, 108.0);
    const REMOVE: Pos2 = Pos2::new(16.0 + 264.0 - 14.0, 108.0);

    /// The button saves the images as a set, and the line then says which
    /// one it is. ✕ removes it, and Ctrl+S saves it again. The preview
    /// setting that S alone switches stays.
    #[test]
    fn a_click_saves_and_removes() {
        let mut window = coast();
        compare(&mut window, &["03.png", "04.png"]);
        let output = window.session.viewing.sdr_preview;
        let drawn = window.settle();
        assert!(drawn.shows(SAVE_KEY) && !drawn.shows("2 of 3"));
        window.click(drawn.text(SAVE).center());
        assert_eq!(write(&mut window), 1);
        let drawn = window.settle();
        assert!(!drawn.shows(SAVE) && drawn.shows("2 of 3"));
        // Its name and place stand between the arrows and ✕.
        let place = drawn.text("2 of 3");
        assert_eq!(place.right(), 16.0 + 264.0 - 28.0 - 8.0);
        let named = |(text, at): &(String, Rect)| text == "03" && at.left() == 16.0 + 56.0 + 6.0;
        assert!(drawn.texts.iter().any(named), "{:?}", drawn.texts);

        window.click(REMOVE);
        assert_eq!(write(&mut window), 1);
        assert_eq!(compared(&window), "03.png 04.png");
        assert!(window.settle().shows(SAVE));
        save_by_key(&mut window);
        assert_eq!(write(&mut window), 1);
        assert!(window.settle().shows("2 of 3"));
        // Saved already: nothing to write.
        save_by_key(&mut window);
        assert_eq!(write(&mut window), 0);
        assert_eq!(window.session.viewing.sdr_preview, output);
    }

    /// The arrows and their keys go from set to set, also in full screen.
    /// Where they lead nowhere they do nothing, and no key acts while a
    /// drop-down is open.
    #[test]
    fn the_arrows_and_their_keys_go_through_the_sets() {
        let mut window = coast();
        compare(&mut window, &["03.png", "04.png"]);
        window.click(DOWN);
        assert_eq!(compared(&window), "05.png 06.png");
        window.click(DOWN);
        assert_eq!(compared(&window), "05.png 06.png");
        window.click(UP);
        assert_eq!(compared(&window), "01.png 02.png");
        window.fullscreen = true;
        window.press(Key::ArrowDown);
        assert_eq!(compared(&window), "05.png 06.png");
        window.press(Key::ArrowUp);
        window.press(Key::ArrowUp);
        assert_eq!(compared(&window), "01.png 02.png");
        window.fullscreen = false;
        assert!(window.settle().shows("1 of 2"));
        assert_eq!(write(&mut window), 0, "looking changes nothing");
        // Back where it started: the image view, and the marks.
        window.press(Key::Escape);
        window.settle();
        assert_eq!(window.session.page, Page::Image);
        let marks: Vec<String> = window.session.marks().into_iter().map(file_name).collect();
        assert_eq!(marks, ["03.png", "04.png"]);
    }

    /// A label typed in the options box is the set's once its field is left,
    /// or by Ctrl+S. Its letters are no keys.
    #[test]
    fn a_set_keeps_the_labels_typed() {
        let mut window = coast();
        window.press(Key::C);
        window.settle();
        assert_eq!(compared(&window), "01.png 02.png");
        let comparison = window.session.comparison.as_mut().unwrap();
        comparison.options = Some(0);
        let drawn = window.settle();
        let note = |(text, _): &&(String, Rect)| text.ends_with("The set keeps it.");
        assert!(drawn.texts.iter().any(|text| note(&text)));
        let label = |(text, at): &&(String, Rect)| text == "off" && at.top() > 200.0;
        let field = drawn.texts.iter().rfind(|text| label(text)).unwrap().1;
        window.click(field.right_center());
        window.frame(vec![Event::Text(" sdc".to_owned())]);
        window.settle();
        assert_eq!(write(&mut window), 0, "being typed");
        save_by_key(&mut window);
        assert_eq!(write(&mut window), 1);
        let kept = |window: &Window| {
            let images = &window.session.sets.here.sets[0].kept.images;
            images[0].label.clone()
        };
        assert_eq!(kept(&window), "off sdc");
        window.frame(vec![Event::Text("x".to_owned())]);
        window.settle();
        assert_eq!(write(&mut window), 0, "being typed again");
        // Esc leaves the field first, then closes the box, then Compare.
        window.press(Key::Escape);
        window.settle();
        assert_eq!(write(&mut window), 1);
        assert_eq!(kept(&window), "off sdcx");
        assert_eq!(compared(&window), "01.png 02.png");
    }

    /// What can't be saved says why, and neither the button nor its key does
    /// anything.
    #[test]
    fn what_cant_be_saved_says_why() {
        let temp = crate::about::About::test().temp_folder;
        let reason = |window: &mut Window| -> Vec<String> {
            let at = window.settle().text(SAVE).center();
            let texts = window.hover(at).texts;
            window.click(at);
            save_by_key(window);
            assert!(window.session.take_set_changes().is_empty());
            texts.into_iter().map(|(text, _)| text).collect()
        };
        let mut window = coast();
        compare(&mut window, &["03.png", "04.png"]);
        let comparison = window.session.comparison.as_mut().unwrap();
        comparison.add(temp.join("coast").join("04_sdr.jpg"));
        let texts = reason(&mut window);
        let why = "C is in the temporary folder: Keep it first".to_owned();
        assert!(texts.contains(&why), "{texts:?}");
        // Keep moves the file, which the comparison follows.
        let kept = Path::new("coast").join("04_sdr.jpg");
        let from = temp.join("coast").join("04_sdr.jpg");
        window.session.moved(&from, &kept);
        window.settle();
        save_by_key(&mut window);
        assert_eq!(write(&mut window), 1);

        let mut window = coast();
        compare(&mut window, &["03.png", "04.png"]);
        window.session.comparison.as_mut().unwrap().remove(1);
        let texts = reason(&mut window);
        assert!(texts.contains(&"A set has two images or more".to_owned()));

        let mut window = coast();
        compare(&mut window, &["03.png", "04.png"]);
        let problem = "theia-sets.toml, line 3: no";
        window.session.sets_read(FolderSets {
            folder: "coast".into(),
            sets: Vec::new(),
            problem: Some(problem.to_owned()),
            readable: false,
        });
        let texts = reason(&mut window);
        assert!(texts.contains(&problem.to_owned()), "{texts:?}");
        // The warning beside the button says the same.
        let save = window.settle().text(SAVE);
        let drawn = window.hover(pos2(save.right() + KEY_GAP + 70.0, save.center().y));
        assert!(drawn.shows(problem), "{:?}", drawn.texts);
    }

    /// The library's button opens the first set. Wherever the arrows then
    /// lead, Esc comes back to the set on screen.
    #[test]
    fn the_library_opens_its_sets() {
        let mut window = library();
        let at = window.settle().text("Compare 2 sets").center();
        window.click(at);
        assert_eq!(compared(&window), "01.png 02.png");
        let ring = |window: &Window| window.library.focus.as_deref().map(file_name);
        assert_eq!(ring(&window).unwrap(), "01.png");
        window.press(Key::ArrowDown);
        window.press(Key::Escape);
        window.settle();
        assert_eq!(window.session.page, Page::Library);
        assert_eq!(ring(&window).unwrap(), "05.png");

        // C on an image in a set opens that set, and the ring stays on it.
        let sixth: PathBuf = Path::new("coast").join("06.png");
        window.library.focus = Some(sixth.clone());
        window.press(Key::C);
        window.settle();
        assert_eq!(compared(&window), "05.png 06.png");
        window.press(Key::Escape);
        window.settle();
        assert_eq!(window.library.focus, Some(sixth));
        assert_eq!(window.session.mark_count(), 0);

        // One set, none, and a file that can't be read.
        let mut here = window.session.sets.here.clone();
        here.sets.pop();
        window.session.sets_read(here.clone());
        assert!(window.settle().shows("Compare 1 set"));
        window.size.x = 760.0;
        assert!(window.settle().shows("1 set"));
        window.size.x = 1440.0;
        here.sets.clear();
        window.session.sets_read(here.clone());
        let sets = |drawn: &Drawn| drawn.texts.iter().any(|(text, _)| text.contains("set"));
        assert!(!sets(&window.settle()));
        here.readable = false;
        here.problem = Some("theia-sets.toml, line 3: no".to_owned());
        window.session.sets_read(here);
        let at = window.settle().text(UNREADABLE).center();
        assert!(window.hover(at).shows("theia-sets.toml, line 3: no"));
    }

    /// Opened from the image view, Esc leads back to the image the set was
    /// opened from, or to another set's first image. The view's line says it
    /// is a set, whose images ↑ and ↓ go through.
    #[test]
    fn the_image_view_has_its_sets() {
        let mut window = coast();
        let current = |window: &Window| window.session.current().map(file_name).unwrap();
        let drawn = window.settle();
        assert!(drawn.shows("Set") && drawn.shows("1 of 2"));
        assert!(drawn.shows("off") && drawn.shows("DLSS 5"));
        window.press(Key::ArrowDown);
        assert_eq!(current(&window), "02.png");
        window.press(Key::C);
        window.settle();
        assert_eq!(compared(&window), "01.png 02.png");
        window.press(Key::Escape);
        window.settle();
        assert_eq!(current(&window), "02.png");
        window.press(Key::C);
        window.press(Key::ArrowDown);
        window.press(Key::Escape);
        window.settle();
        assert_eq!(current(&window), "05.png");
        // 03.png is in no set: its line is as it was.
        window.session.go_to(2);
        assert!(window.settle().shows("No other version"));
    }

    /// In every width the line ends before the film: a narrow window leaves
    /// the key to the tooltip.
    #[test]
    fn the_line_fits_beside_the_film() {
        for inter in [false, true] {
            let mut window = coast();
            compare(&mut window, &["03.png", "04.png"]);
            if inter {
                theme::use_inter(&window.ctx);
            }
            for (width, film) in [(720.0, 250.0), (929.0, 250.0), (930.0, 296.0)] {
                window.size.x = width;
                let drawn = window.settle();
                assert_eq!(drawn.shows(SAVE_KEY), width >= 930.0);
                let last = if width >= 930.0 { SAVE_KEY } else { SAVE };
                let right = drawn.text(last).right() + PADDING;
                assert!(right + LINE_HEIGHT <= film, "{right} at {width}");
            }
        }
    }

    /// A set may start with a copy in a folder inside, which neither view
    /// lists: Esc then leads back to the next of its images.
    #[test]
    fn esc_leads_back_to_an_image_that_is_listed() {
        for from_library in [true, false] {
            let mut window = if from_library { library() } else { coast() };
            let mut here = window.session.sets.here.clone();
            here.sets[1] = set(&[("conversions/05.jpg", ""), ("06.png", "")]);
            window.session.sets_read(here);
            window.library.focus = Some(Path::new("coast").join("01.png"));
            window.press(Key::C);
            window.settle();
            window.press(Key::ArrowDown);
            window.settle();
            assert_eq!(compared(&window), "05.jpg 06.png");
            window.press(Key::Escape);
            window.settle();
            let back = if from_library {
                window.library.focus.as_deref()
            } else {
                window.session.current()
            };
            assert_eq!(back.map(file_name).unwrap(), "06.png");
        }
    }
}
