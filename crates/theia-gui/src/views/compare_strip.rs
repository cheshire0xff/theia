//! Compare's strip (docs/design/README.md, The Strip): the comparison's
//! images as a film that stays still, with + after them, and the layouts,
//! Flip and Difference at the row's left end. While Difference is on, the
//! copies show their maps, and the row says what the colors mean. strip.rs
//! has the row and how it folds.

use std::borrow::Cow;
use std::path::Path;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Id, Layout as EguiLayout, Rect, Sense, Ui, UiBuilder,
    Vec2, pos2, vec2,
};

use super::compare::{layout_choice, layouts_width, show_adding};
use super::difference::{self, InStrip};
use super::strip::{
    self, AFTER_FILM, CAPTION_MIDDLE, Cell, Clicked, ENDS, FLOOR, Film, GAP, SMALL, Strip, Tag,
};
use super::{Frame, top_bar};
use crate::compare::{Comparison, Layout, MAX_CANDIDATES, letter};
use crate::difference::Couple;
use crate::icons::Icon;
use crate::theme::{Accent, tone};
use crate::widgets::{self, OUTLINED_HEIGHT};

/// Where the layouts start.
const TOOLS_LEFT: f32 = 14.0;
/// In a narrow window Difference is under them: how high each is then, and
/// between the two.
const LOW_TOOL: f32 = 30.0;
const LOW_TOOLS_GAP: f32 = 4.0;
/// How bright the previews off the screen are, and the maps, whose colors
/// have to be told apart; and their letters' discs.
const OFF_SCREEN: f32 = 0.5;
const OFF_SCREEN_MAP: f32 = 0.8;
const OFF_SCREEN_DISC: Color32 = Color32::from_rgb(0x8a, 0x8a, 0x8a);
/// The width of +.
const ADD: f32 = 46.0;
/// Before Difference's colors, and after them, to where the film would end.
const BEFORE_COLORS: f32 = 28.0;
const AFTER_COLORS: f32 = 8.0;

/// The comparison's images, in their order.
struct CompareFilm<'a> {
    comparison: &'a Comparison,
    on_screen: Vec<usize>,
    captions: Vec<String>,
    difference: Vec<InStrip>,
}

impl<'a> CompareFilm<'a> {
    fn of(frame: &Frame<'_>, comparison: &'a Comparison) -> Self {
        let images = 0..comparison.images.len();
        Self {
            comparison,
            on_screen: match comparison.flipped() {
                Some(shown) => vec![shown],
                None => comparison.on_screen(),
            },
            captions: images
                .clone()
                .map(|index| comparison.caption(index))
                .collect(),
            difference: images
                .map(|index| InStrip::of(frame, comparison, index))
                .collect(),
        }
    }
}

impl Film for CompareFilm<'_> {
    fn id(&self) -> Id {
        Id::new("compared")
    }

    fn count(&self) -> usize {
        self.comparison.images.len()
    }

    fn path(&self, place: usize) -> &Path {
        &self.comparison.images[place].path
    }

    fn caption(&self, place: usize) -> Cow<'_, str> {
        Cow::Borrowed(&self.captions[place])
    }

    fn says(&self) -> String {
        match self.count() {
            1 => "The image compared".to_owned(),
            count => format!("The {count} images compared"),
        }
    }

    fn on_screen(&self) -> &[usize] {
        &self.on_screen
    }

    fn around(&self) -> Option<usize> {
        None
    }

    /// From the left end, and always all of them, with + after the last:
    /// where they don't fit, the widest give way first.
    fn stand(&self, room: f32, width: impl Fn(usize) -> f32) -> Vec<Cell> {
        let widths: Vec<f32> = (0..self.count()).map(width).collect();
        let gaps = GAP * (widths.len() - 1) as f32;
        let add = if self.comparison.is_full() {
            0.0
        } else {
            GAP + ADD
        };
        let widest = widest(&widths, room - 2.0 * ENDS - gaps - add);
        let mut left = ENDS;
        let cells = widths.into_iter().enumerate().map(|(place, width)| {
            let width = width.min(widest);
            let cell = Cell { place, left, width };
            left += width + GAP;
            cell
        });
        cells.collect()
    }

    /// White, as the letters above the images are. An accent piece of the
    /// folded line would look like another tab's underline.
    fn lit(&self) -> Color32 {
        tone::TEXT
    }

    fn brightness(&self, place: usize) -> f32 {
        if self.difference[place].map.is_some() {
            OFF_SCREEN_MAP
        } else {
            OFF_SCREEN
        }
    }

    fn letter(&self, place: usize) -> Option<(char, Color32)> {
        let disc = if self.on_screen.contains(&place) {
            tone::TEXT
        } else {
            OFF_SCREEN_DISC
        };
        Some((letter(place), disc))
    }

    fn map(&self, place: usize) -> Option<Couple> {
        self.difference[place].map.clone()
    }

    fn tag(&self, place: usize) -> Option<&Tag> {
        self.difference[place].tag.as_ref()
    }

    fn hint(&self, place: usize) -> String {
        let name = format!("{}: {}", letter(place), self.comparison.file_name(place));
        let tiles = !self.comparison.flipping && self.comparison.layout_shown() != Layout::Split;
        let click = match Click::on(self.comparison, place) {
            Some(click) => Some(click.hint().to_owned()),
            None if tiles && !self.comparison.images[place].candidate => Some(format!(
                "Up to {MAX_CANDIDATES} at once: take one off the screen first"
            )),
            None => None,
        };
        let lines = [Some(name), self.difference[place].hint.clone(), click];
        lines.into_iter().flatten().collect::<Vec<_>>().join("\n")
    }

    fn clicks(&self, place: usize) -> bool {
        Click::on(self.comparison, place).is_some()
    }
}

/// The width that lets all of `widths` fit in `room`, when none is wider.
fn widest(widths: &[f32], room: f32) -> f32 {
    let mut widths = widths.to_vec();
    widths.sort_by(f32::total_cmp);
    let mut left = room;
    for (index, width) in widths.iter().enumerate() {
        let each = left / (widths.len() - index) as f32;
        if *width > each {
            return each.max(0.0);
        }
        left -= width;
    }
    f32::INFINITY
}

/// What a click on an image's preview does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Click {
    /// While flipping: show this one.
    Flip,
    /// In the split: show it on the right.
    Right,
    /// In the tiles, as the Images tab's eye does.
    TakeOff,
    BringBack,
}

impl Click {
    /// None where there is nothing to do: the image is on screen already,
    /// or it is the only one there, or four others are.
    fn on(comparison: &Comparison, index: usize) -> Option<Self> {
        if comparison.flipping {
            (comparison.flipped() != Some(index)).then_some(Self::Flip)
        } else if comparison.layout_shown() == Layout::Split {
            (!comparison.sides().contains(&index)).then_some(Self::Right)
        } else if !comparison.can_toggle(index) {
            None
        } else if comparison.images[index].candidate {
            Some(Self::TakeOff)
        } else {
            Some(Self::BringBack)
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Flip | Self::BringBack => "Click to show it",
            Self::Right => "Click to show it on the right",
            Self::TakeOff => "Click to take it off the screen",
        }
    }

    fn act(self, comparison: &mut Comparison, index: usize) {
        match self {
            Self::Flip => comparison.flip_to(index),
            Self::Right => comparison.show_right(index),
            Self::TakeOff | Self::BringBack => {
                comparison.toggle_candidate(index);
            }
        }
    }
}

/// After the stage, whose images it shows.
pub fn show(strip: &Strip, ui: &mut Ui, frame: &mut Frame<'_>, comparison: &mut Comparison) {
    let shown = strip.film(ui, frame, &CompareFilm::of(frame, comparison));
    frame.thumb_draws.extend(shown.draws);
    frame.thumbs_wanted.extend(shown.wanted);
    let mut folds = shown.clicked == Some(Clicked::Line);
    if let Some(Clicked::Preview(index)) = shown.clicked
        && let Some(click) = Click::on(comparison, index)
    {
        click.act(comparison, index);
    }
    if let Some(mut row) = strip.row(ui) {
        tools(&mut row, frame, comparison);
        let mut end = shown.end;
        if !comparison.is_full() {
            if add_button(&mut row, frame.accent, end + GAP) {
                show_adding(frame.session);
            }
            end += GAP + ADD;
        }
        if comparison.difference && !top_bar::is_narrow(row.ctx()) {
            let right = row.max_rect().right() - AFTER_FILM - AFTER_COLORS;
            let (original, _) = comparison.original();
            difference::colors_in_row(&row, end + BEFORE_COLORS, right, letter(original));
        }
        folds |= strip::fold_button(&mut row, frame.accent);
    }
    if folds {
        let open = &mut frame.library.compare_strip_open;
        *open = !*open;
        ui.ctx().request_repaint();
    }
}

/// The layouts and Flip, then Difference, in the middle of the row's height.
/// In a narrow window, where the film starts sooner, Difference is under
/// them, as wide as they are.
fn tools(row: &mut Ui, frame: &Frame<'_>, comparison: &mut Comparison) {
    let accent = frame.accent;
    let at = row.max_rect().min + vec2(TOOLS_LEFT, 0.0);
    let area = Rect::from_min_size(at, vec2(row.available_width(), strip::HEIGHT));
    let builder = UiBuilder::new().id_salt("tools");
    if top_bar::is_narrow(row.ctx()) {
        let around = (strip::HEIGHT - 2.0 * LOW_TOOL - LOW_TOOLS_GAP) / 2.0;
        let builder = builder.max_rect(area.shrink2(vec2(0.0, around)));
        let mut tools = row.new_child(builder.layout(EguiLayout::top_down(Align::Min)));
        tools.spacing_mut().item_spacing.y = LOW_TOOLS_GAP;
        layout_choice(&mut tools, accent, LOW_TOOL, comparison);
        let size = vec2(layouts_width(), LOW_TOOL);
        difference::button(&mut tools, frame, comparison, false, size);
    } else {
        let builder = builder.max_rect(area);
        let mut tools = row.new_child(builder.layout(EguiLayout::left_to_right(Align::Center)));
        tools.spacing_mut().item_spacing.x = top_bar::GAP;
        layout_choice(&mut tools, accent, OUTLINED_HEIGHT, comparison);
        let size = vec2(difference::button_width(&tools, false), OUTLINED_HEIGHT);
        difference::button(&mut tools, frame, comparison, false, size);
    }
}

/// +, which adds an image, `left` in the window, as high as a preview and
/// with a caption as those have. Returns whether it was clicked.
fn add_button(row: &mut Ui, accent: Accent, left: f32) -> bool {
    let top = row.max_rect().top();
    let rect = Rect::from_min_size(pos2(left, top + FLOOR - SMALL.y), vec2(ADD, SMALL.y));
    let hit = rect
        .expand2(vec2(ENDS, 0.0))
        .with_max_y(top + strip::HEIGHT);
    let response = row
        .interact(hit, row.id().with("add"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Add an image");
    let (fill, color) = if response.hovered() {
        (tone::FIELD_HOVER, tone::TEXT)
    } else {
        (tone::FIELD, tone::MUTED)
    };
    row.painter().rect_filled(rect, CornerRadius::same(4), fill);
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
    Icon::Add.paint(row, icon, color);
    let under = pos2(rect.center().x, rect.bottom() + CAPTION_MIDDLE);
    strip::paint_caption(row, "Add", false, color, hit.width(), under);
    widgets::focus_ring(row, response.has_focus(), rect, 4, accent);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use egui::Key;

    use super::super::strip::BIG;
    use super::super::strip::tests::{Drawn, Window};
    use super::*;
    use crate::session::{CompareTab, Page};

    const LAKES: [&str; 6] = [
        "run31_lake.png",
        "run25_lake.png",
        "run19_lake.png",
        "run13_lake.png",
        "run7_lake.png",
        "run1_lake.png",
    ];

    /// The compare view with these images of a folder.
    fn compare(names: &[&str]) -> Window {
        let mut window = Window::new(names, 0);
        for file in window.session.files.clone() {
            window.session.toggle_mark_of(&file);
        }
        assert!(window.session.start_comparing());
        window
    }

    fn comparison(window: &mut Window) -> &mut Comparison {
        window.session.comparison.as_mut().unwrap()
    }

    /// Click an image's preview.
    fn click(window: &mut Window, name: &str) -> Drawn {
        let at = window.settle().preview(name).0.center();
        window.click(at)
    }

    /// The tooltip of an image's preview.
    fn hint(window: &mut Window, name: &str) -> String {
        let at = window.settle().preview(name).0.center();
        let drawn = window.hover(at);
        // The name alone is above the image as well.
        let with_letter = format!(": {name}");
        let hint = drawn
            .texts
            .iter()
            .find(|(text, _)| text.contains(&with_letter));
        hint.unwrap_or_else(|| panic!("no hint: {:?}", drawn.texts))
            .0
            .clone()
    }

    /// The comparison's images stand in their order from the film's left
    /// end, each with its letter, and + after them. Those on screen are
    /// bigger and at full brightness, the others at half of it. The count
    /// and the layouts have left the bar.
    #[test]
    fn the_film_shows_the_images_compared() {
        let mut window = compare(&LAKES[..5]);
        let drawn = window.settle();
        assert_eq!(drawn.image_area.top(), 56.0 + 72.0 + 36.0);
        let mut left = 300.0;
        for (index, name) in LAKES[..5].iter().enumerate() {
            let (rect, light) = drawn.preview(name);
            let off = strip::light(0.5);
            let (size, bright) = if index < 4 { (BIG, 1.0) } else { (SMALL, off) };
            assert_eq!((rect.left(), rect.size(), light), (left, size, bright));
            assert_eq!(rect.bottom(), 102.0);
            let letter = letter(index).to_string();
            let in_it = |(text, at): &&(String, Rect)| *text == letter && rect.contains_rect(*at);
            assert!(drawn.texts.iter().any(|text| in_it(&text)), "{letter}");
            let caption = drawn.text(name.trim_end_matches(".png"));
            assert!((caption.center().x - rect.center().x).abs() <= 1.0);
            assert!(caption.top() > rect.bottom() && caption.bottom() < 128.0);
            left = rect.right() + GAP;
        }
        assert!((drawn.text("Add").center().x - left - ADD / 2.0).abs() <= 1.0);
        assert!(!drawn.shows("4 of 5 images"));
        assert_eq!(drawn.wanted, LAKES[..5]);
        // The layouts are in the row: Side by side is the second.
        window.click(pos2(14.0 + 2.0 + 38.0 + 2.0 + 19.0, 92.0));
        assert_eq!(comparison(&mut window).layout, Some(Layout::Side));
    }

    /// In the split a click puts an image on the right, also one left out,
    /// and does nothing to the two on screen.
    #[test]
    fn in_the_split_a_click_shows_an_image_on_the_right() {
        let mut window = compare(&LAKES);
        comparison(&mut window).layout = Some(Layout::Split);
        for (clicked, sides) in [(3, [0, 3]), (5, [0, 5]), (0, [0, 5]), (5, [0, 5])] {
            let drawn = click(&mut window, LAKES[clicked]);
            assert_eq!(comparison(&mut window).sides(), sides);
            assert_eq!(comparison(&mut window).layout_shown(), Layout::Split);
            for (index, name) in LAKES.iter().enumerate() {
                let on = drawn.preview(name).0.size() == BIG;
                assert_eq!(on, sides.contains(&index), "{name}");
            }
        }
        let shows = "B: run25_lake.pngClick to show it on the right";
        assert_eq!(hint(&mut window, LAKES[1]), shows);
        assert_eq!(hint(&mut window, LAKES[0]), "A: run31_lake.png");
        // The keys still step the right side.
        window.press(Key::ArrowLeft);
        assert_eq!(comparison(&mut window).sides(), [0, 2]);
    }

    /// In the tiles a click takes an image off the screen or brings it back,
    /// as the eye does: one stays, and no more than four fit.
    #[test]
    fn in_the_tiles_a_click_takes_images_off_and_back() {
        let mut window = compare(&LAKES);
        comparison(&mut window).layout = Some(Layout::Side);
        let on = |window: &mut Window| comparison(window).candidates();
        let full = "E: run7_lake.pngUp to 4 at once: take one off the screen first";
        assert_eq!(hint(&mut window, LAKES[4]), full);
        click(&mut window, LAKES[4]);
        assert_eq!(on(&mut window), [0, 1, 2, 3]);
        let takes = "B: run25_lake.pngClick to take it off the screen";
        assert_eq!(hint(&mut window, LAKES[1]), takes);
        let drawn = click(&mut window, LAKES[1]);
        assert_eq!(on(&mut window), [0, 2, 3]);
        assert_eq!(drawn.preview(LAKES[1]).1, strip::light(0.5));
        let shows = "E: run7_lake.pngClick to show it";
        assert_eq!(hint(&mut window, LAKES[4]), shows);
        click(&mut window, LAKES[4]);
        assert_eq!(on(&mut window), [0, 2, 3, 4]);
        for name in [LAKES[0], LAKES[2], LAKES[3], LAKES[4]] {
            click(&mut window, name);
        }
        assert_eq!(on(&mut window), [4], "the last one stays");
        assert!(!window.settle().goes_on);
        assert_eq!(hint(&mut window, LAKES[4]), "E: run7_lake.png");
        assert_eq!(comparison(&mut window).layout, Some(Layout::Side));
    }

    /// While flipping a click shows that image, whichever it is.
    #[test]
    fn while_flipping_a_click_shows_that_image() {
        let mut window = compare(&LAKES);
        comparison(&mut window).layout = Some(Layout::Split);
        window.press(Key::Space);
        assert_eq!(
            hint(&mut window, LAKES[4]),
            "E: run7_lake.pngClick to show it"
        );
        for clicked in [1, 4, 0] {
            let drawn = click(&mut window, LAKES[clicked]);
            assert_eq!(comparison(&mut window).flipped(), Some(clicked));
            let big = |name: &&&str| drawn.preview(name).0.size() == BIG;
            assert_eq!(LAKES.iter().filter(big).count(), 1, "only this one");
        }
        // Space goes on between the two sides.
        window.press(Key::Space);
        assert_eq!(comparison(&mut window).flipped(), Some(4));
    }

    /// Every image is in the film, however many and however narrow the
    /// window: the widest previews give way.
    #[test]
    fn all_of_them_fit() {
        let long: Vec<String> = (0..8)
            .map(|index| format!("{index} {}.png", "a long name ".repeat(index)))
            .collect();
        let long: Vec<&str> = long.iter().map(String::as_str).collect();
        for count in [2, 5, 7, 8] {
            let mut window = compare(&long[..count]);
            for width in [720.0, 929.0, 930.0, 1152.0, 1440.0, 2560.0] {
                window.size.x = width;
                let drawn = window.settle();
                let (from, to) = (if width < 930.0 { 184.0 } else { 296.0 }, width - 60.0);
                let mut before = from;
                for name in &long[..count] {
                    let (rect, _) = drawn.preview(name);
                    let state = format!("{name} of {count} at {width}: {rect:?}");
                    assert!(rect.left() > before && rect.width() >= 45.0, "{state}");
                    before = rect.right();
                }
                if count == 8 {
                    assert!(!drawn.shows("Add"), "there is no room for a ninth");
                } else {
                    before = drawn.text("Add").center().x + ADD / 2.0;
                }
                assert!(before <= to + 0.5, "{before} of {to}, {count} at {width}");
            }
        }
    }

    #[test]
    fn the_widest_give_way_first() {
        let widths = [190.0, 60.0, 100.0];
        for (room, each) in [
            (400.0, f32::INFINITY),
            (350.0, f32::INFINITY),
            (300.0, 140.0),
            (210.0, 75.0),
            (90.0, 30.0),
            (-9.0, 0.0),
        ] {
            assert_eq!(widest(&widths, room), each, "in {room}");
        }
    }

    /// + opens the Images tab with the folder's images to add.
    #[test]
    fn plus_adds_an_image() {
        let mut window = compare(&LAKES[..2]);
        let at = window.settle().text("Add").center();
        window.click(at - vec2(0.0, 30.0));
        assert!(window.session.compare_details_open && window.session.compare_adding);
        assert_eq!(window.session.compare_tab, CompareTab::Images);
    }

    /// V, ⌃ and a click on the line fold the strip and open it. Folded, the
    /// pieces lie where their previews stand, and the bar has the count.
    #[test]
    fn it_folds_into_a_line() {
        let mut window = compare(&LAKES[..5]);
        let open = window.settle();
        window.press(Key::V);
        assert!(!window.library.compare_strip_open);
        assert!(window.library.strip_open, "the image view keeps its own");
        let folded = window.settle();
        assert_eq!(folded.image_area.top(), 56.0 + 36.0);
        assert!(folded.shows("4 of 5 images") && !folded.shows("Add"));
        for name in &LAKES[..5] {
            let (piece, _) = folded.preview(name);
            assert_eq!(piece.x_range(), open.preview(name).0.x_range());
            assert_eq!((piece.top(), piece.bottom()), (53.0, 56.0));
        }
        // Pointed at, also past its pieces, it grows and says what it is.
        let drawn = window.hover(pos2(1200.0, 50.0));
        assert_eq!(drawn.preview(LAKES[0]).0.top(), 47.0);
        assert!(drawn.shows("The 5 images compared. Click to open the strip (V)"));
        window.click(pos2(1200.0, 50.0));
        assert!(window.library.compare_strip_open);
        let at = pos2(1408.0, 92.0);
        window.click(at);
        assert!(!window.library.compare_strip_open);

        // In full screen there is neither, and V does nothing.
        window.fullscreen = true;
        let drawn = window.press(Key::V);
        assert!(!window.library.compare_strip_open);
        assert_eq!(drawn.image_area.top(), 36.0);
        assert!(drawn.thumbs.is_empty() && drawn.wanted.is_empty());
    }

    /// Each view's strip is as it was left when the view shows again, without
    /// opening or folding there.
    #[test]
    fn changing_views_moves_nothing() {
        let mut window = compare(&LAKES[..4]);
        window.settle();
        window.press(Key::V);
        window.settle();
        window.session.page = Page::Image;
        assert_eq!(window.frame(Vec::new()).image_area.top(), 128.0);
        window.session.page = Page::Compare;
        assert_eq!(window.frame(Vec::new()).image_area.top(), 56.0 + 36.0);
        // Its film is there at once too, with who is on screen now.
        window.press(Key::V);
        window.settle();
        window.session.page = Page::Image;
        window.settle();
        window.session.page = Page::Compare;
        comparison(&mut window).toggle_candidate(1);
        let at_once = window.frame(Vec::new()).preview(LAKES[1]);
        assert_eq!(at_once.0.height(), SMALL.y);
        assert_eq!(at_once, window.settle().preview(LAKES[1]));
    }

    /// Opening and folding, the row never jumps and no preview passes
    /// another or leaves the row; and at rest nothing asks for frames.
    #[test]
    fn it_moves_and_then_rests() {
        let mut window = compare(&LAKES);
        let mut before = window.settle().image_area.top();
        for frames in [30, 4, 30] {
            for frame in 0..frames {
                let drawn = match frame {
                    0 => window.press(Key::V),
                    _ => window.frame(Vec::new()),
                };
                let top = drawn.image_area.top();
                assert!((top - before).abs() <= 24.0, "{before} to {top}");
                let mut right = 296.0;
                for name in LAKES {
                    let (rect, _) = drawn.preview(name);
                    assert!(rect.left() > right, "{name}: {rect:?}");
                    assert!(rect.bottom() <= top - 36.0, "{name}: {rect:?}");
                    right = rect.right();
                }
                before = top;
            }
        }
        assert!(!window.settle().goes_on);
        window.press(Key::V);
        assert!(window.frame(Vec::new()).goes_on, "it opens");
        assert!(!window.settle().goes_on);
        // One that goes off the screen shrinks, and the ones after it close
        // up by as much. How much depends on the caption, so on the font.
        let width = |drawn: &Drawn| drawn.preview(LAKES[1]).0.width();
        let left = |drawn: &Drawn| drawn.preview(LAKES[5]).0.left();
        let start = window.settle();
        comparison(&mut window).toggle_candidate(1);
        let drawn = window.frame(Vec::new());
        assert!(drawn.goes_on && left(&drawn) < left(&start));
        let end = window.settle();
        assert!(!end.goes_on);
        let shrunk = width(&start) - width(&end);
        let moved = left(&start) - left(&end);
        assert!(shrunk >= 5.0, "{shrunk}");
        assert!((moved - shrunk).abs() <= 1.0, "{moved} for {shrunk}");
    }
}
