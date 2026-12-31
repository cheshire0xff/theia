//! The strip (docs/design/README.md, The Strip): a row under the bar of the
//! image and compare views with the pictures at hand, as a film of small
//! previews, and at its left end the controls that go with them. It folds
//! into a thin line on the bar's lower edge.
//!
//! Here are the row, the line and how the film moves, and the image view's
//! own film with the two ways to step through it. Compare's are in
//! compare_strip.rs.
//!
//! The previews are drawn beneath the UI, as the library's are, so the page
//! tone goes around them. It is painted here for the bar too, as the folded
//! line lies in it.

use std::borrow::Cow;
use std::ops::Range;
use std::path::{Path, PathBuf};

use egui::emath::GuiRounding as _;
use egui::layers::ShapeIdx;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Color32, CornerRadius, CursorIcon, Frame as Panel, Id, Mesh, Pos2, Rect, Sense, Shape, Spinner,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, lerp, pos2, vec2,
};

use super::image::place;
use super::library::round_corners;
use super::{Frame, Thumb, ThumbDraw, physical, top_bar};
use crate::difference::Couple;
use crate::folder;
use crate::icons::Icon;
use crate::session::Session;
use crate::theme::{self, Accent, tone};
use crate::versions::{Rule, Versions, caption_in_folder};
use crate::widgets;

/// The open row's height.
pub(super) const HEIGHT: f32 = 72.0;
/// How long it takes to open or fold, in seconds.
const OPENING: f32 = 0.24;
/// The film settles after a step in a few times this long, in seconds.
const SETTLING: f32 = 0.055;

/// The lines at the left end: their width, and in a narrow window.
pub(super) const LINES: [f32; 2] = [264.0, 156.0];
pub(super) const LINE_HEIGHT: f32 = 28.0;
pub(super) const LINES_LEFT: f32 = 16.0;
const LINES_TOP: f32 = 8.0;
/// Where the image view's film starts, and in a narrow window.
pub(super) const FILM: [f32; 2] = [296.0, 184.0];
/// What the film leaves at the right: the fold button, and folded, only the
/// bar's margin.
pub(super) const AFTER_FILM: f32 = 60.0;
const MARGIN: f32 = 12.0;

/// A preview's least width and its height, and those of one on screen.
pub(super) const SMALL: Vec2 = vec2(60.0, 34.0);
pub(super) const BIG: Vec2 = vec2(75.0, 42.0);
/// The widest a caption makes a preview.
const WIDEST: f32 = 190.0;
pub(super) const GAP: f32 = 10.0;
/// Before the first preview and after the last, for the ring.
pub(super) const ENDS: f32 = 4.0;
/// From the bar's lower edge to the previews'.
pub(super) const FLOOR: f32 = 46.0;
/// The ring around one on screen, after a gap of the page tone.
const RING: f32 = 2.0;
const RING_GAP: f32 = 1.0;
/// Where the film goes on, its end fades over this much.
const FADE: f32 = 36.0;
/// The captions' size, and where the middle of their capitals is, under the
/// previews.
pub(super) const CAPTION: f32 = 12.0;
pub(super) const CAPTION_MIDDLE: f32 = 13.0;
/// A letter's disc, from a preview's upper left corner.
const LETTER: Rect = Rect::from_min_max(pos2(ENDS, ENDS), pos2(ENDS + 18.0, ENDS + 18.0));
/// A tag's height, how far it is from the corner of a preview, and of one on
/// screen, and the least and the most it has beside its text.
const TAG_HEIGHT: f32 = 15.0;
const TAG_INSET: [f32; 2] = [1.0, 3.0];
const TAG_PADDING: [f32; 2] = [1.5, 4.0];
/// Behind a tag, over the picture, and its text on a preview that isn't on
/// screen.
const TAG_BACK: Color32 = Color32::from_rgba_unmultiplied_const(0x0b, 0x0b, 0x0b, 219);
const TAG_OFF_SCREEN: Color32 = Color32::from_rgb(0xdc, 0xdc, 0xdc);

/// The folded line's height, and while pointed at.
const LINE: [f32; 2] = [3.0, 9.0];
/// Above and below the bar's lower edge, where the line takes the pointer.
const LINE_REACH: [f32; 2] = [8.0, 4.0];
/// Between the line's pieces, and the least a piece gets before it is a
/// plain line.
const PIECE_GAP: f32 = 2.0;
const PIECE: f32 = 4.0;
/// The least the plain line lights for the image's place.
const PLACE: f32 = 10.0;
/// A piece whose picture isn't there.
const EMPTY_PIECE: Color32 = Color32::from_rgb(0x4a, 0x4a, 0x4a);

/// How far the strip is open, kept between frames.
#[derive(Clone, Copy, Debug)]
struct Opening {
    from: f32,
    to: f32,
    since: f64,
}

impl Opening {
    /// Fast at first, then settling, the same both ways.
    fn at(self, time: f64) -> f32 {
        let part = ((time - self.since) as f32 / OPENING).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * (1.0 - (1.0 - part).powi(5))
    }
}

/// What a view's film shows: the pictures at hand, by their places from the
/// left.
pub(super) trait Film {
    /// Which film it is. One that wasn't on screen a moment ago is there at
    /// once, without moving to its place.
    fn id(&self) -> Id;

    fn count(&self) -> usize;

    fn path(&self, place: usize) -> &Path;

    fn caption(&self, place: usize) -> Cow<'_, str>;

    /// What it is, for the folded line's tooltip.
    fn says(&self) -> String;

    /// The places whose pictures are on screen.
    fn on_screen(&self) -> &[usize];

    /// The place the film stands around and glides with, or None for a film
    /// that stays still.
    fn around(&self) -> Option<usize>;

    /// Lay out the previews in `room` points, as far as they can be seen
    /// there. `width` is how wide each would like to be.
    fn stand(&self, room: f32, width: impl Fn(usize) -> f32) -> Vec<Cell>;

    /// The color of those on screen: their rings, and their pieces of the
    /// folded line.
    fn lit(&self) -> Color32;

    /// How bright a preview is that isn't on screen, from 0 to 1.
    fn brightness(&self, place: usize) -> f32;

    /// An image of the comparison has its letter, on a disc of this color.
    fn letter(&self, place: usize) -> Option<(char, Color32)>;

    /// A copy has its map of Difference in place of its picture (FR-6.4).
    fn map(&self, _: usize) -> Option<Couple> {
        None
    }

    fn tag(&self, _: usize) -> Option<&Tag> {
        None
    }

    /// A preview's tooltip, and whether a click on it does something.
    fn hint(&self, place: usize) -> String;
    fn clicks(&self, place: usize) -> bool;
}

/// What stands in a preview's lower right corner.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tag {
    /// Left out where it has no room beside or under the letter.
    Word(&'static str),
    /// Always there, and the word after it wherever the preview is wide
    /// enough. In a small one they cover the lower edge of the letter's disc.
    Number(String, &'static str),
}

/// The image view's film: the versions of the image on screen, or its
/// folder.
struct ImageFilm<'a> {
    session: &'a Session,
    versions: Option<&'a Versions>,
    /// The place in the film of the image on screen.
    current: usize,
    /// The middle of the picture, from where the film starts.
    middle: f32,
    accent: Accent,
}

impl<'a> ImageFilm<'a> {
    fn of(session: &'a Session, middle: f32, accent: Accent) -> Self {
        let versions = versions_shown(session);
        Self {
            session,
            versions,
            current: versions.map_or(session.index, |versions| versions.at),
            middle,
            accent,
        }
    }

    /// The file at a place in the film, by its place in the folder.
    fn file(&self, place: usize) -> usize {
        self.versions
            .map_or(place, |versions| versions.files[place])
    }

    /// What a click on a preview asks for.
    fn go_to(&self, place: usize) -> Act {
        let file = self.file(place);
        match self.versions {
            Some(_) => Act::GoToVersion(file),
            None => Act::GoTo(file),
        }
    }
}

impl Film for ImageFilm<'_> {
    fn id(&self) -> Id {
        let shared = self
            .versions
            .map(|versions| (versions.rule as u8, versions.shared.as_str()));
        Id::new(("film", &self.session.folder, shared))
    }

    fn count(&self) -> usize {
        self.versions
            .map_or(self.session.files.len(), |versions| versions.files.len())
    }

    fn path(&self, place: usize) -> &Path {
        &self.session.files[self.file(place)]
    }

    fn caption(&self, place: usize) -> Cow<'_, str> {
        match self.versions {
            Some(versions) => Cow::Borrowed(&versions.captions[place]),
            None => Cow::Owned(caption_in_folder(&self.session.files, place)),
        }
    }

    /// Where in it the image is, too: "Versions of this shot: 12 of 42".
    fn says(&self) -> String {
        let place = place(self.current + 1, self.count());
        match self.versions {
            Some(versions) if versions.rule == Rule::Set => {
                format!("The images of this set: {place}")
            }
            Some(_) => format!("Versions of this shot: {place}"),
            None => format!("The images in {}: {place}", folder_name(self.session)),
        }
    }

    fn on_screen(&self) -> &[usize] {
        std::slice::from_ref(&self.current)
    }

    fn around(&self) -> Option<usize> {
        Some(self.current)
    }

    fn stand(&self, room: f32, width: impl Fn(usize) -> f32) -> Vec<Cell> {
        stand(self.count(), self.current, self.middle, room, width)
    }

    fn lit(&self) -> Color32 {
        self.accent.color
    }

    fn brightness(&self, place: usize) -> f32 {
        beside(place.abs_diff(self.current))
    }

    fn letter(&self, place: usize) -> Option<(char, Color32)> {
        let letter = self.session.mark_letter(self.path(place))?;
        Some((letter, self.accent.color))
    }

    fn hint(&self, place: usize) -> String {
        folder::file_name(self.path(place))
    }

    fn clicks(&self, place: usize) -> bool {
        place != self.current
    }
}

/// The versions in the film, or None while it shows the folder.
fn versions_shown(session: &Session) -> Option<&Versions> {
    let versions = session.versions.as_ref();
    versions.filter(|_| !session.film_shows_folder)
}

/// The folder being stepped through: its path and its name.
fn folder_path(session: &Session) -> Option<&Path> {
    let folder = session.folder.as_deref();
    let folder = folder.or_else(|| session.current()?.parent());
    folder.filter(|folder| !folder.as_os_str().is_empty())
}

fn folder_name(session: &Session) -> String {
    folder_path(session).map_or_else(|| "This folder".to_owned(), folder::file_name)
}

/// How the film moves, kept between frames.
#[derive(Clone, Debug, Default)]
struct Motion {
    /// The film shown last, and in which pass.
    film: Option<(Id, u64)>,
    /// The image on screen then, and where the middle of its preview was.
    shown: Option<(PathBuf, f32)>,
    /// How far the film is from where it is going.
    off: f32,
    /// The previews bigger than the others, from 0 to 1: those on screen,
    /// and those that were until a moment ago.
    big: Vec<(PathBuf, f32)>,
}

impl Motion {
    /// The film `id` has the pictures `on` screen in this `pass`: the
    /// previews grow and shrink by what is `left` of the way. A film that
    /// wasn't there in the last pass is there at once.
    fn next(self, id: Id, pass: u64, on: &[&Path], left: f32) -> Self {
        let goes_on = self
            .film
            .is_some_and(|(film, last)| film == id && pass <= last + 1);
        if !goes_on {
            return Self {
                film: Some((id, pass)),
                big: on.iter().map(|path| (path.to_path_buf(), 1.0)).collect(),
                ..Self::default()
            };
        }
        let mut next = Self {
            film: Some((id, pass)),
            ..self
        };
        for path in on {
            if !next.big.iter().any(|(big, _)| big == path) {
                next.big.push((path.to_path_buf(), 0.0));
            }
        }
        next.big.retain_mut(|(path, big)| {
            let on = on.contains(&path.as_path());
            let to = f32::from(on);
            *big = to + (*big - to) * left;
            if (*big - to).abs() < 0.01 {
                *big = to;
            }
            on || *big > 0.0
        });
        next
    }

    /// After a step, the film starts from where it was and glides to where
    /// `stands` says the images' previews go.
    fn glide(&mut self, current: &Path, left: f32, stands: impl Fn(&Path) -> Option<f32>) {
        if let Some((was, middle)) = &self.shown
            && was != current
        {
            self.off = stands(was).map_or(0.0, |stands| middle - stands);
        }
        self.off *= left;
        if self.off.abs() < 0.25 {
            self.off = 0.0;
        }
        self.shown = stands(current).map(|middle| (current.to_owned(), middle + self.off));
    }

    fn big(&self, path: &Path) -> f32 {
        let big = self.big.iter().find(|(big, _)| big == path);
        big.map_or(0.0, |(_, big)| *big)
    }

    /// Whether nothing moves, with the pictures `on` screen.
    fn at_rest(&self, on: &[&Path]) -> bool {
        let grown = self.big.iter().all(|(_, big)| *big == 1.0);
        self.off == 0.0 && grown && self.big.len() == on.len()
    }
}

/// Where a preview stands in the open film, from the film's left end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cell {
    pub place: usize,
    pub left: f32,
    pub width: f32,
}

impl Cell {
    fn right(&self) -> f32 {
        self.left + self.width
    }

    fn middle(&self) -> f32 {
        self.left + self.width / 2.0
    }
}

/// Lay out the film: the image on screen under `middle`, which is the
/// picture's, and the others beside it, as far as a `film` this wide can
/// show. The film stays within its ends, so near them, or when all of it
/// fits, the image is off the middle. `width` is a preview's.
fn stand(
    count: usize,
    current: usize,
    middle: f32,
    film: f32,
    width: impl Fn(usize) -> f32,
) -> Vec<Cell> {
    let own = Cell {
        place: current,
        left: 0.0,
        width: width(current),
    };
    let mut cells = vec![own];
    let mut left = own.left;
    for place in (0..current).rev() {
        if left < -film {
            break;
        }
        let width = width(place);
        left -= GAP + width;
        cells.push(Cell { place, left, width });
    }
    cells.reverse();
    let mut right = own.right();
    for place in current + 1..count {
        if right > film {
            break;
        }
        let width = width(place);
        let left = right + GAP;
        cells.push(Cell { place, left, width });
        right = left + width;
    }

    // Clear of the ends, which fade, wherever the picture's middle is.
    let clear = FADE + RING_GAP + RING;
    let mut by = (middle - own.width / 2.0)
        .min(film - clear - own.width)
        .max(clear);
    if cells.last().is_some_and(|last| last.place + 1 == count) {
        by = by.max(film - ENDS - right);
    }
    if cells[0].place == 0 {
        by = by.min(ENDS - left);
    }
    for cell in &mut cells {
        cell.left += by;
    }
    cells
}

/// How the film folds into the line.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Folds {
    /// Each piece lies where its preview stands.
    InPlace,
    /// The pieces share the line, each this wide.
    Shared(f32),
    /// Too many for pieces: a plain line, with the place lit.
    Plain,
}

impl Folds {
    fn of(count: usize, cells: &[Cell], line: f32) -> Self {
        let length = match cells {
            [first, .., last] => last.right() - first.left,
            [only] => only.width,
            [] => return Self::Plain,
        };
        if cells.len() == count && length + 2.0 * ENDS <= line {
            return Self::InPlace;
        }
        let piece = (line - (count - 1) as f32 * PIECE_GAP) / count as f32;
        if piece >= PIECE {
            Self::Shared(piece)
        } else {
            Self::Plain
        }
    }
}

/// A preview on screen, anywhere between its place in the row and its piece
/// of the folded line.
struct Preview {
    place: usize,
    rect: Rect,
    /// What its picture covers: the open preview's size all along, so only
    /// the cut changes.
    covers: Vec2,
    /// From 0 for the piece to 1 for the preview.
    open: f32,
}

/// What was clicked in the film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Clicked {
    /// The folded line, which opens the strip.
    Line,
    /// The preview at this place.
    Preview(usize),
}

/// What the film came to this frame.
pub(super) struct Shown {
    pub clicked: Option<Clicked>,
    /// Where the last preview ends, in the window.
    pub end: f32,
    /// Its previews, for the frame's `thumb_draws` and `thumbs_wanted`.
    pub draws: Vec<ThumbDraw>,
    pub wanted: Vec<PathBuf>,
}

/// What a click in the image view's strip asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    /// Fold the strip, or open it.
    Toggle,
    Step(isize),
    StepVersion(isize),
    /// Show this file of the folder, or this one of the versions.
    GoTo(usize),
    GoToVersion(usize),
    /// Show the folder in the film, or the versions.
    ShowFolder(bool),
}

/// The strip in one frame.
pub struct Strip {
    window: Rect,
    /// Where its film starts, and in a narrow window.
    film: [f32; 2],
    /// Where the page tone goes, behind the bar and the row.
    background: ShapeIdx,
    /// Whether it is open, or on its way there.
    opens: bool,
    /// How far it is open: 0 to 1.
    open: f32,
    /// The row's height now.
    height: f32,
}

impl Strip {
    /// Before the bar, which stands on the page tone painted here. Each view
    /// has its own strip, by `name`, says where its `film` starts and keeps
    /// whether it `opens`.
    pub fn new(ui: &Ui, name: &str, film: [f32; 2], opens: bool) -> Self {
        let ctx = ui.ctx();
        let (time, step) = ctx.input(|input| (input.time, input.predicted_dt));
        let to = f32::from(opens);
        let opening = ctx.data_mut(|data| {
            let kept = data.get_temp_mut_or(
                Id::new(("strip opening", name)),
                Opening {
                    from: to,
                    to,
                    since: f64::NEG_INFINITY,
                },
            );
            if kept.to != to {
                // The first frame moves already.
                *kept = Opening {
                    from: kept.at(time),
                    to,
                    since: time - f64::from(step),
                };
            }
            *kept
        });
        let open = opening.at(time);
        if open != to {
            ctx.request_repaint();
        }
        Self {
            window: ui.max_rect(),
            film,
            background: ui.painter().add(Shape::Noop),
            opens,
            open,
            height: (HEIGHT * open).round_to_pixels(ctx.pixels_per_point()),
        }
    }

    /// Under the bar: the row's room, which what follows doesn't get.
    pub fn make_room(&self, ui: &mut Ui) {
        if self.height > 0.0 {
            egui::Panel::top("strip")
                .exact_size(self.height)
                .resizable(false)
                .show_separator_line(false)
                .frame(Panel::NONE)
                .show(ui, |ui| ui.take_available_space());
        }
    }

    /// The image view's film and lines, after the picture, whose middle the
    /// film stands under.
    pub fn show(self, ui: &mut Ui, frame: &mut Frame<'_>) {
        let area = frame.image_area.or(frame.session.last_area);
        let middle = area.map_or(self.window.center().x, |area| {
            area.center()[0] / ui.ctx().pixels_per_point()
        });
        let middle = middle - self.film_left(ui.ctx());
        let film = ImageFilm::of(frame.session, middle, frame.accent);
        let shown = self.film(ui, frame, &film);
        let mut act = shown.clicked.map(|clicked| match clicked {
            Clicked::Line => Act::Toggle,
            Clicked::Preview(place) => film.go_to(place),
        });
        frame.thumb_draws.extend(shown.draws);
        frame.thumbs_wanted.extend(shown.wanted);
        if let Some(mut row) = self.row(ui) {
            act = act.or(lines(&row, frame));
            if fold_button(&mut row, frame.accent) {
                act = Some(Act::Toggle);
            }
        }
        let Some(act) = act else {
            return;
        };
        match act {
            Act::Toggle => frame.library.strip_open = !frame.library.strip_open,
            Act::Step(by) => frame.session.step(by),
            Act::StepVersion(by) => frame.session.step_version(by),
            Act::GoTo(file) => frame.session.go_to(file),
            Act::GoToVersion(file) => frame.session.go_to_version(file),
            Act::ShowFolder(folder) => frame.session.film_shows_folder = folder,
        }
        ui.ctx().request_repaint();
    }

    /// The bar's lower edge.
    fn edge(&self) -> f32 {
        self.window.top() + top_bar::HEIGHT
    }

    /// The row's lower edge.
    fn bottom(&self) -> f32 {
        self.edge() + self.height
    }

    /// Where the film and the folded line start.
    fn film_left(&self, ctx: &egui::Context) -> f32 {
        self.window.left() + self.film[usize::from(top_bar::is_narrow(ctx))]
    }

    /// How much the texts and buttons show: only while the row has the room.
    fn words(&self) -> f32 {
        (2.0 * self.open - 1.0).max(0.0)
    }

    /// The row, for the controls at its ends, which fade in as it opens.
    /// None until it has the room.
    pub(super) fn row(&self, ui: &mut Ui) -> Option<Ui> {
        if self.words() == 0.0 {
            return None;
        }
        let row = Rect::from_min_max(
            pos2(self.window.left(), self.edge()),
            pos2(self.window.right(), self.bottom()),
        );
        let mut ui = ui.new_child(UiBuilder::new().id_salt("strip").max_rect(row));
        ui.set_clip_rect(row.intersect(ui.clip_rect()));
        ui.set_opacity(self.words());
        Some(ui)
    }

    /// The film, or the line it folds into, and the page tone around it.
    pub(super) fn film(&self, ui: &mut Ui, frame: &Frame<'_>, film: &impl Film) -> Shown {
        let ctx = ui.ctx().clone();
        let pixels_per_point = ctx.pixels_per_point();
        let accent = frame.accent;
        let left = self.film_left(&ctx);
        let mut shown = Shown {
            clicked: None,
            end: left,
            draws: Vec::new(),
            wanted: Vec::new(),
        };
        let count = film.count();
        if count == 0 {
            self.paint_page(ui, None, &[], pixels_per_point);
            return shown;
        }

        // The folded line, from where the film starts to the bar's margin.
        let edge = self.edge();
        let line_right = self.window.right() - MARGIN;
        let mut pointed = false;
        if !self.opens {
            let hit = Rect::from_min_max(
                pos2(left, edge - LINE_REACH[0]),
                pos2(line_right, edge + LINE_REACH[1]),
            );
            let says = format!("{}. Click to open the strip (V)", film.says());
            let response = ui
                .interact(hit, Id::new("strip line"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text_at_pointer(says);
            pointed = response.hovered() || response.has_focus();
            widgets::focus_ring(ui, response.has_focus(), hit, 4, accent);
            if response.clicked() {
                shown.clicked = Some(Clicked::Line);
            }
        }
        let pointed = ctx.animate_bool_with_time(Id::new("strip line pointed at"), pointed, 0.12);

        // Where the previews stand in the open film, and where they are now.
        let on_screen: Vec<&Path> = film.on_screen().iter().map(|at| film.path(*at)).collect();
        let away = |place: usize| film.around().map_or(0, |around| place.abs_diff(around));
        let step = ctx.input(|input| input.stable_dt).min(0.1);
        let settles = (-step / SETTLING).exp();
        let motion_id = Id::new("strip motion");
        let motion: Motion = ctx
            .data(|data| data.get_temp(motion_id))
            .unwrap_or_default();
        let pass = ctx.cumulative_pass_nr();
        let mut motion = motion.next(film.id(), pass, &on_screen, settles);
        let width = |place: usize| {
            let caption = film.caption(place);
            let wide = |font, least| {
                let caption = widgets::text_width(ui, &caption, &font).ceil() + 2.0;
                caption.clamp(least, WIDEST)
            };
            let big = motion.big(film.path(place));
            let small = wide(theme::text(CAPTION), SMALL.x);
            if big == 0.0 {
                small
            } else {
                lerp(small..=wide(theme::strong(CAPTION), BIG.x), big)
            }
        };
        let film_width = self.window.right() - AFTER_FILM - left;
        let cells = film.stand(film_width, width);
        if let Some(around) = film.around() {
            motion.glide(film.path(around), settles, |path| {
                let cell = cells.iter().find(|cell| film.path(cell.place) == path);
                cell.map(Cell::middle)
            });
        }
        if !motion.at_rest(&on_screen) {
            ctx.request_repaint();
        }
        let folds = Folds::of(count, &cells, line_right - left);
        let clip = Rect::from_min_max(
            pos2(left, edge - LINE[1]),
            pos2(
                self.window.right() - lerp(MARGIN..=AFTER_FILM, self.open),
                self.bottom(),
            ),
        );
        let line_height = lerp(LINE[0]..=LINE[1], pointed);
        let places = self.places(count, &cells, folds);
        let previews: Vec<Preview> = places
            .clone()
            .map(|place| {
                let big = motion.big(film.path(place));
                let off = motion.off;
                self.preview(place, &cells, folds, off, away(place), big, line_height)
            })
            .map(|preview| Preview {
                rect: on_pixels(preview.rect.translate(vec2(left, edge)), pixels_per_point),
                ..preview
            })
            .filter(|preview| preview.rect.intersects(clip) && preview.rect.width() > 0.0)
            .collect();

        // The line under the pieces, which goes as the row opens.
        let track = theme::mix(tone::LINE, tone::OUTLINE, pointed);
        let track = theme::mix(track, tone::PAGE, self.open);
        let line = Rect::from_min_max(pos2(left, edge - line_height), pos2(line_right, edge));
        let mut above = ui.new_child(UiBuilder::new().id_salt("film").max_rect(clip));
        above.set_clip_rect(clip.intersect(ui.clip_rect()));
        let painter = above.painter().clone();
        above.set_opacity(self.words());
        let lit_color = film.lit();
        if folds == Folds::Plain && self.open < 1.0 {
            let wide = (line.width() / count as f32).max(PLACE);
            let at = film.around().unwrap_or(0) as f32 / (count - 1).max(1) as f32;
            let lit = Rect::from_min_size(
                pos2(line.left() + (line.width() - wide) * at, line.top()),
                vec2(wide, line_height),
            );
            painter.rect_filled(lit, CornerRadius::ZERO, fade(lit_color, 1.0 - self.open));
        }

        let mut holes = Vec::new();
        for preview in &previews {
            let path = film.path(preview.place);
            let on = on_screen.contains(&path);
            let big = motion.big(path);
            let thumb = frame.thumbs.get(path);
            let mut hovered = false;
            if self.opens {
                let hit = Rect::from_min_max(
                    preview.rect.min - vec2(ENDS, 0.0),
                    pos2(preview.rect.right() + ENDS, self.bottom()),
                );
                // Clicks but no keyboard focus: the keys and the drop-downs
                // choose already.
                let clicks = film.clicks(preview.place);
                let sense = if clicks { Sense::CLICK } else { Sense::hover() };
                let response = above.interact(hit, Id::new(("preview", path)), sense);
                hovered = response.hovered() && !on;
                let hint = film.hint(preview.place);
                let mut response = response.on_hover_text(match thumb {
                    Some(Thumb::Failed(error)) => {
                        format!("{hint}\nCan't read this file: {error}")
                    }
                    _ => hint,
                });
                if clicks {
                    response = response.on_hover_cursor(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    shown.clicked = Some(Clicked::Preview(preview.place));
                }
            }
            let id = Id::new(("preview lit", path));
            let lit = ctx.animate_bool_with_time(id, hovered, 0.1).max(big);

            // What a piece of the folded line has over its picture, or
            // instead of it: the film's color for one on screen, grey for
            // the others.
            let folded = 1.0 - preview.open;
            let seen = preview.rect.intersect(clip);
            let radius = (4.0 * preview.open).round() as u8;
            if let Some(Thumb::Ready {
                facts,
                drawable: true,
            }) = thumb
            {
                let picture = covering(preview.rect.center(), preview.covers, facts.size);
                let bright = lerp(film.brightness(preview.place)..=1.0, lit);
                shown.draws.push(ThumbDraw {
                    path: path.to_owned(),
                    rect: physical(picture, pixels_per_point),
                    clip: physical(seen, pixels_per_point),
                    light: lerp(1.0..=light(bright), preview.open),
                    map: film.map(preview.place),
                });
                holes.push(seen);
                let cover = if folds == Folds::Plain {
                    fade(track, folded)
                } else {
                    let grey = theme::mix(tone::OUTLINE, tone::LINE, pointed);
                    fade(grey, folded * (1.0 - big) * lerp(0.6..=0.3, pointed))
                };
                painter.rect_filled(seen, CornerRadius::ZERO, cover);
                if folds != Folds::Plain {
                    let cover = fade(lit_color, folded * big);
                    painter.rect_filled(seen, CornerRadius::ZERO, cover);
                }
                // Between the line's pieces there is no room for it.
                if radius > 0 && self.open > 0.5 {
                    round_corners(&painter, preview.rect, radius, tone::PAGE);
                }
            } else {
                let piece = match folds {
                    Folds::Plain => track,
                    _ => theme::mix(EMPTY_PIECE, lit_color, big),
                };
                let fill = theme::mix(piece, tone::FIELD, preview.open);
                painter.rect_filled(preview.rect, CornerRadius::same(radius), fill);
                let icon = Rect::from_center_size(preview.rect.center(), Vec2::splat(16.0));
                match thumb {
                    Some(Thumb::Failed(_)) => Icon::Warning.paint(&above, icon, tone::ERROR),
                    _ if self.words() > 0.0
                        && widgets::still_loading(ui.ctx(), Id::new(("preview", path))) =>
                    {
                        Spinner::new().color(tone::MARK).paint_at(&above, icon);
                    }
                    _ => {}
                }
            }
            painter.rect_stroke(
                preview.rect.expand(RING_GAP),
                CornerRadius::same(5),
                Stroke::new(RING, fade(lit_color, big * preview.open)),
                StrokeKind::Outside,
            );
            if self.words() == 0.0 {
                continue;
            }
            if let Some((letter, disc)) = film.letter(preview.place) {
                let center = preview.rect.min + LETTER.center().to_vec2();
                let radius = LETTER.width() / 2.0;
                widgets::paint_letter(above.painter(), center, radius, letter, disc);
            }
            if let Some(tag) = film.tag(preview.place) {
                paint_tag(&above, tag, preview.rect, big);
            }
            let color = if on || hovered {
                tone::TEXT
            } else {
                tone::MUTED
            };
            let caption = film.caption(preview.place);
            let room = preview.covers.x + 2.0 * ENDS;
            let under = pos2(preview.rect.center().x, edge + FLOOR + CAPTION_MIDDLE);
            paint_caption(&above, &caption, on, color, room, under);
        }

        // The film's ends fade where it goes on.
        let hidden = |end: f32| (end / FADE).clamp(0.0, 1.0) * self.open;
        if let (Some(first), Some(last)) = (cells.first(), cells.last()) {
            let before = if first.place > 0 {
                FADE
            } else {
                ENDS - first.left - motion.off
            };
            let after = if last.place + 1 < count {
                FADE
            } else {
                last.right() + motion.off + ENDS - film_width
            };
            let top = edge - LINE[0];
            for (from, to, share) in [
                (clip.left(), clip.left() + FADE, hidden(before)),
                (clip.right(), clip.right() - FADE, hidden(after)),
            ] {
                painter.add(fade_out(from, to, top..self.bottom(), share));
            }
        }

        // Nearest first. The plain line needs none.
        if folds != Folds::Plain || self.open > 0.0 {
            let mut wanted: Vec<usize> = places.collect();
            wanted.sort_by_key(|place| away(*place));
            let wanted = wanted.into_iter().map(|place| film.path(place).to_owned());
            shown.wanted.extend(wanted);
        }
        shown.end = left + cells.last().map_or(0.0, Cell::right);
        ctx.data_mut(|data| data.insert_temp(motion_id, motion));
        self.paint_page(ui, Some((line, track)), &holes, pixels_per_point);
        shown
    }

    /// The film's places to draw: those laid out, or every one while they
    /// share the folded line.
    fn places(&self, count: usize, cells: &[Cell], folds: Folds) -> Range<usize> {
        match (folds, cells) {
            (Folds::Shared(_), _) if self.open < 1.0 => 0..count,
            (Folds::Plain, _) if self.open == 0.0 => 0..0,
            (_, [first, .., last]) => first.place..last.place + 1,
            (_, [only]) => only.place..only.place + 1,
            (_, []) => 0..0,
        }
    }

    /// Where a preview is now, from the film's left end and the bar's lower
    /// edge. Sideways they move together, so none passes another. They grow
    /// one after the other, first the one the film stands around.
    #[expect(clippy::too_many_arguments, reason = "all of it is geometry")]
    fn preview(
        &self,
        place: usize,
        cells: &[Cell],
        folds: Folds,
        off: f32,
        away: usize,
        big: f32,
        line: f32,
    ) -> Preview {
        let cell = standing(cells, place);
        let [left, width] = match folds {
            Folds::InPlace => [cell.left - cells[0].left + ENDS, cell.width],
            Folds::Shared(piece) => [place as f32 * (piece + PIECE_GAP), piece],
            Folds::Plain => [cell.left + off, cell.width],
        };
        let open = (1.6 * self.open - 0.06 * away.min(10) as f32).clamp(0.0, 1.0);
        let height = lerp(line..=lerp(SMALL.y..=BIG.y, big), open);
        let floor = FLOOR * open;
        Preview {
            place,
            rect: Rect::from_min_size(
                pos2(lerp(left..=cell.left + off, self.open), floor - height),
                vec2(lerp(width..=cell.width, self.open), height),
            ),
            covers: vec2(cell.width, lerp(SMALL.y..=BIG.y, big)),
            open,
        }
    }

    /// The page tone behind the bar and the row, and the folded line, both
    /// without the `holes` the previews show through.
    fn paint_page(
        &self,
        ui: &Ui,
        line: Option<(Rect, Color32)>,
        holes: &[Rect],
        pixels_per_point: f32,
    ) {
        let page = Rect::from_min_max(self.window.min, pos2(self.window.right(), self.bottom()));
        let mut mesh = Mesh::default();
        for (rect, color) in std::iter::once((page, tone::PAGE)).chain(line) {
            around(on_pixels(rect, pixels_per_point), holes, |part| {
                mesh.add_colored_rect(part, color);
            });
        }
        ui.painter().set(self.background, mesh);
    }
}

/// ⌃ at the row's right end, which folds the strip. Returns whether it was
/// clicked.
pub(super) fn fold_button(row: &mut Ui, accent: Accent) -> bool {
    let end = row.max_rect().right_top();
    let fold = Rect::from_min_size(
        end + vec2(-MARGIN - top_bar::BUTTON, 16.0),
        Vec2::splat(top_bar::BUTTON),
    );
    let mut corner = row.new_child(UiBuilder::new().id_salt("fold").max_rect(fold));
    let tooltip = "Fold the strip (V)";
    widgets::icon_button(&mut corner, accent, Icon::Fold, tooltip, false).clicked()
}

/// The image view's lines at the row's left end.
fn lines(row: &Ui, frame: &Frame<'_>) -> Option<Act> {
    let session = &*frame.session;
    let narrow = top_bar::is_narrow(row.ctx());
    let shows_folder = versions_shown(session).is_none();
    let path = folder_path(session).map(|path| path.display().to_string());
    let folder = Line {
        arrows: Arrows {
            icons: [Icon::Left, Icon::Right],
            hints: ["Previous image (Left)", "Next image (Right)"],
            lead: [true; 2],
        },
        name: folder_name(session),
        place: place(session.index + 1, session.files.len()),
        hint: format!("The images in {}", path.as_deref().unwrap_or("this folder")),
        lit: shows_folder,
        kept: 0.0,
    };
    let versions = match &session.versions {
        Some(versions) => Line {
            arrows: Arrows {
                icons: [Icon::Up, Icon::Down],
                hints: match versions.rule {
                    Rule::Set => [
                        "Previous image of the set (Up)",
                        "Next image of the set (Down)",
                    ],
                    Rule::Ending => ["Newer version (Up)", "Older version (Down)"],
                    Rule::Number | Rule::Name => ["Previous version (Up)", "Next version (Down)"],
                },
                lead: [true; 2],
            },
            name: versions.label().to_owned(),
            place: place(versions.at + 1, versions.files.len()),
            hint: match versions.rule {
                Rule::Set => "The images of this set. C compares them".to_owned(),
                _ => format!("Versions of this shot: {}", versions.how()),
            },
            lit: !shows_folder,
            kept: 0.0,
        },
        None => Line {
            arrows: Arrows {
                icons: [Icon::Up, Icon::Down],
                hints: ["No other version"; 2],
                lead: [false; 2],
            },
            name: "No other version".to_owned(),
            // Said in numbers where there is only room for them.
            place: if narrow { place(1, 1) } else { String::new() },
            hint: "No other file here shows the same thing, by its name".to_owned(),
            lit: false,
            kept: 0.0,
        },
    };

    let mut act = None;
    let mut rect = Rect::from_min_size(
        row.max_rect().min + vec2(LINES_LEFT, LINES_TOP),
        vec2(LINES[usize::from(narrow)], LINE_HEIGHT),
    );
    for (line, step, is_folder) in [
        (folder, Act::Step as fn(isize) -> Act, true),
        (versions, Act::StepVersion, false),
    ] {
        let clicked = line.show(row, rect, frame.accent, narrow);
        act = act.or(clicked.map(|part| match part {
            Part::Arrow(by) => step(by),
            Part::Name => Act::ShowFolder(is_folder),
        }));
        rect = rect.translate(vec2(0.0, LINE_HEIGHT));
    }
    act
}

/// Where a preview stands in the open film. One too far off to be laid out
/// is off the screen, so about where is enough.
fn standing(cells: &[Cell], place: usize) -> Cell {
    let (first, last) = (cells[0], cells[cells.len() - 1]);
    let step = SMALL.x + GAP;
    let left = if place < first.place {
        first.left - (first.place - place) as f32 * step
    } else if place > last.place {
        last.right() + GAP + (place - last.place - 1) as f32 * step
    } else {
        return cells[place - first.place];
    };
    Cell {
        place,
        left,
        width: SMALL.x,
    }
}

/// How bright a preview is in the image view, this far from the one on
/// screen.
fn beside(away: usize) -> f32 {
    (0.8 - 0.05 * away as f32).max(0.42)
}

/// The share of the light that looks this bright, as sRGB has it.
pub(super) fn light(brightness: f32) -> f32 {
    ((brightness + 0.055) / 1.055).powf(2.4)
}

/// An opaque color as a cover that lets some of what is under it through.
fn fade(color: Color32, share: f32) -> Color32 {
    let [r, g, b, _] = color.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, (share * 255.0).round() as u8)
}

/// Where a picture of `size` goes to cover `room` around `center` in its
/// own shape.
fn covering(center: Pos2, room: Vec2, size: [u32; 2]) -> Rect {
    let shape = size[0].max(1) as f32 / size[1].max(1) as f32;
    let width = room.x.max(room.y * shape);
    Rect::from_center_size(center, vec2(width, width / shape))
}

/// A rectangle on whole pixels, as wide and as high wherever it is, so a
/// gliding film doesn't tremble.
fn on_pixels(rect: Rect, pixels_per_point: f32) -> Rect {
    Rect::from_min_size(
        rect.min.round_to_pixels(pixels_per_point),
        rect.size().round_to_pixels(pixels_per_point),
    )
}

/// `rect` without the `holes`, which are in order from left to right, in
/// pieces.
fn around(rect: Rect, holes: &[Rect], mut piece: impl FnMut(Rect)) {
    let mut part = |min: Pos2, max: Pos2| {
        if max.x > min.x && max.y > min.y {
            piece(Rect::from_min_max(min, max));
        }
    };
    let mut left = rect.left();
    for hole in holes {
        let hole = hole.intersect(rect);
        if !hole.is_positive() || hole.right() <= left {
            continue;
        }
        let from = hole.left().max(left);
        part(pos2(left, rect.top()), pos2(from, rect.bottom()));
        part(pos2(from, rect.top()), pos2(hole.right(), hole.top()));
        part(pos2(from, hole.bottom()), pos2(hole.right(), rect.bottom()));
        left = hole.right();
    }
    part(pos2(left, rect.top()), rect.max);
}

/// The page tone over an end of the film, `share` of it at `from`, down to
/// nothing at `to`.
fn fade_out(from: f32, to: f32, height: Range<f32>, share: f32) -> Mesh {
    let mut mesh = Mesh::default();
    if share > 0.0 {
        for (x, color) in [(from, fade(tone::PAGE, share)), (to, Color32::TRANSPARENT)] {
            mesh.colored_vertex(pos2(x, height.start), color);
            mesh.colored_vertex(pos2(x, height.end), color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
    }
    mesh
}

/// A preview's caption, its middle at `under`, cut short with "…" past
/// `room`.
pub(super) fn paint_caption(ui: &Ui, text: &str, on: bool, color: Color32, room: f32, under: Pos2) {
    let font = if on {
        theme::strong(CAPTION)
    } else {
        theme::text(CAPTION)
    };
    let line = widgets::baseline(&font, under.y);
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(room);
    let galley = ui.painter().layout_job(job);
    let at = widgets::on_baseline(&galley, under.x - galley.size().x / 2.0, line);
    ui.painter().galley(at, galley, color);
}

/// A preview's tag. `big` is how much the preview is one on screen.
fn paint_tag(ui: &Ui, tag: &Tag, preview: Rect, big: f32) {
    let font = theme::strong(CAPTION);
    let color = theme::mix(TAG_OFF_SCREEN, tone::TEXT, big);
    let inset = lerp(TAG_INSET[0]..=TAG_INSET[1], big);
    let room = preview.width() - inset;
    let lay_out = |text: &str, word: &str| {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font.clone(), color);
        let quiet = TextFormat::simple(theme::text(CAPTION), tone::MUTED);
        job.append(word, 0.0, quiet);
        let galley = ui.painter().layout_job(job);
        let [least, most] = TAG_PADDING.map(|padding| galley.size().x + 2.0 * padding);
        let size = vec2(room.clamp(least, most), TAG_HEIGHT);
        let rect = Rect::from_min_size(preview.max - Vec2::splat(inset) - size, size);
        (galley, rect)
    };
    let (mut galley, mut rect) = match tag {
        Tag::Word(word) => lay_out(word, ""),
        Tag::Number(number, word) => lay_out(number, word),
    };
    let letter = LETTER.translate(preview.min.to_vec2()).expand(1.0);
    let too_wide = rect.width() > room;
    match tag {
        Tag::Word(_) if too_wide || rect.intersects(letter) => return,
        Tag::Number(number, _) if too_wide => (galley, rect) = lay_out(number, ""),
        _ => {}
    }
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), TAG_BACK);
    let line = widgets::baseline(&font, rect.center().y);
    let left = rect.center().x - galley.size().x / 2.0;
    let at = widgets::on_baseline(&galley, left, line);
    ui.painter().galley(at, galley, color);
}

/// The two arrows at a line's left end.
pub(super) struct Arrows {
    pub icons: [Icon; 2],
    pub hints: [&'static str; 2],
    /// Whether each leads anywhere.
    pub lead: [bool; 2],
}

impl Arrows {
    /// The width of both.
    pub const WIDTH: f32 = 2.0 * LINE_HEIGHT;

    /// Paint them in a `line`, in the accent when it is `lit`. Returns the
    /// step a click asks for: -1 or 1.
    pub fn show(&self, ui: &Ui, line: Rect, accent: Accent, lit: bool) -> Option<isize> {
        let id = ui.id().with(self.icons[0] as u8);
        let mut clicked = None;
        for (index, by) in [-1, 1].into_iter().enumerate() {
            let at = line.min + vec2(index as f32 * LINE_HEIGHT, 0.0);
            let rect = Rect::from_min_size(at, Vec2::splat(LINE_HEIGHT));
            let leads = self.lead[index];
            let response = ui.interact(rect, id.with(index), click_or_hover(leads));
            let color = match (leads, lit, pointed_at(ui, &response, rect, accent)) {
                (false, ..) => tone::MARK,
                (_, true, _) => accent.color,
                (_, _, true) => tone::TEXT,
                _ => tone::MUTED,
            };
            let icon = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            self.icons[index].paint(ui, icon, color);
            if response.on_hover_text(self.hints[index]).clicked() {
                clicked = Some(by);
            }
        }
        clicked
    }
}

pub(super) fn click_or_hover(clicks: bool) -> Sense {
    if clicks {
        Sense::click()
    } else {
        Sense::hover()
    }
}

/// The fill of a part of a line that is pointed at, if a click on it does
/// something, and its focus ring. Returns whether it is.
pub(super) fn pointed_at(ui: &Ui, response: &egui::Response, rect: Rect, accent: Accent) -> bool {
    let hovered = response.hovered() && response.sense.senses_click();
    if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
    }
    widgets::focus_ring(ui, response.has_focus(), rect.shrink(2.0), 4, accent);
    hovered
}

/// One of the lines at the left end: a way to step, what it goes through and
/// the place there.
pub(super) struct Line {
    pub arrows: Arrows,
    pub name: String,
    pub place: String,
    pub hint: String,
    /// Whether the film shows it.
    pub lit: bool,
    /// The room kept at its right end for a control of its own.
    pub kept: f32,
}

/// What of a [`Line`] was clicked.
pub(super) enum Part {
    /// An arrow, by the step it asks for: -1 or 1.
    Arrow(isize),
    Name,
}

impl Line {
    pub fn show(&self, ui: &Ui, rect: Rect, accent: Accent, narrow: bool) -> Option<Part> {
        if self.lit {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), accent.fill);
        }
        let arrow = self.arrows.show(ui, rect, accent, self.lit);
        let mut clicked = arrow.map(Part::Arrow);

        let id = ui.id().with((self.arrows.icons[0] as u8, "name"));
        let rect = rect
            .with_min_x(rect.left() + Arrows::WIDTH)
            .with_max_x(rect.right() - self.kept);
        let leads = self.arrows.lead.contains(&true);
        let clicks = leads && !self.lit;
        let mut response = ui.interact(rect, id, click_or_hover(clicks));
        let color = match (self.lit, leads, pointed_at(ui, &response, rect, accent)) {
            (true, ..) => accent.color,
            (_, false, _) => tone::MARK,
            (_, _, true) => tone::TEXT,
            _ => tone::MUTED,
        };
        // The place comes first, and the name takes what is left. A narrow
        // window has room for one of them.
        let font = theme::text(theme::BODY);
        let line = widgets::baseline(&font, rect.center().y);
        let number = ui.painter().layout_no_wrap(self.place.clone(), font, color);
        let left = rect.left() + 6.0;
        let number_left = if narrow {
            left
        } else {
            rect.right() - 8.0 - number.size().x
        };
        if !narrow {
            let font = if self.lit {
                theme::strong(theme::BODY)
            } else {
                theme::text(theme::BODY)
            };
            let mut job = LayoutJob::simple_singleline(self.name.clone(), font, color);
            job.wrap = TextWrapping::truncate_at_width((number_left - 8.0 - left).max(0.0));
            let name = ui.painter().layout_job(job);
            let at = widgets::on_baseline(&name, left, line);
            ui.painter().galley(at, name, color);
        }
        if !self.place.is_empty() {
            let at = widgets::on_baseline(&number, number_left, line);
            ui.painter().galley(at, number, color);
        }
        if clicks {
            response = response.on_hover_cursor(CursorIcon::PointingHand);
        }
        if response.on_hover_text(&self.hint).clicked() {
            clicked = Some(Part::Name);
        }
        clicked
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashMap;

    use egui::{Event, Key, Modifiers, PointerButton, RawInput};
    use theia_core::color::Viewing;

    use super::*;
    use crate::library::Library;
    use crate::thumbs::Facts;
    use crate::views::{self, Compared, Current, Stats};

    /// The image view or Compare in a window, a frame at a time.
    pub(in crate::views) struct Window {
        pub ctx: egui::Context,
        pub session: Session,
        pub library: Library,
        pub thumbs: HashMap<PathBuf, Thumb>,
        pub size: Vec2,
        time: f64,
        pub fullscreen: bool,
    }

    /// What a frame drew.
    pub(in crate::views) struct Drawn {
        pub texts: Vec<(String, Rect)>,
        pub thumbs: Vec<ThumbDraw>,
        pub wanted: Vec<String>,
        /// Where the picture is, or Compare's first one. The library has none.
        pub image_area: Rect,
        /// Whether it asked for another frame right after.
        pub goes_on: bool,
    }

    impl Drawn {
        pub fn text(&self, text: &str) -> Rect {
            let found = self.texts.iter().find(|(shown, _)| shown == text);
            found
                .unwrap_or_else(|| panic!("no “{text}”: {:?}", self.texts))
                .1
        }

        pub fn shows(&self, text: &str) -> bool {
            self.texts.iter().any(|(shown, _)| shown == text)
        }

        /// A preview's rectangle and light.
        pub fn preview(&self, name: &str) -> (Rect, f32) {
            let draw = self
                .thumbs
                .iter()
                .find(|draw| folder::file_name(&draw.path) == name)
                .unwrap_or_else(|| panic!("no preview of {name}"));
            let clip = draw.clip;
            let rect =
                Rect::from_min_size(pos2(clip.left, clip.top), vec2(clip.width, clip.height));
            (rect, draw.light)
        }
    }

    impl Window {
        /// A folder of these files, all with thumbnails, on `files[index]`.
        pub fn new(files: &[&str], index: usize) -> Self {
            let folder = PathBuf::from("coast");
            let files: Vec<PathBuf> = files.iter().map(|name| folder.join(name)).collect();
            let ctx = egui::Context::default();
            egui_extras::install_image_loaders(&ctx);
            theme::install(&ctx, Accent::from_rgb([0x40, 0xac, 0xff]));
            let ready = Thumb::Ready {
                facts: Facts {
                    size: [512, 288],
                    peak: 1000.0,
                    relative: false,
                    hdr_file: true,
                },
                drawable: true,
            };
            let thumbs = files
                .iter()
                .map(|path| (path.clone(), ready.clone()))
                .collect();
            let mut session = Session::new(Viewing::default());
            session.view(Some(folder), files, index);
            let mut window = Self {
                ctx,
                session,
                library: Library::default(),
                thumbs,
                size: vec2(1440.0, 810.0),
                time: 0.0,
                fullscreen: false,
            };
            window.frame(Vec::new());
            window
        }

        /// 42 runs of a lake and 40 of a bridge, on run 31's lake.
        fn renders() -> Self {
            let mut files = Vec::new();
            for run in 1..=42 {
                if run <= 40 {
                    files.push(format!("run{run}_bridge.png"));
                }
                files.push(format!("run{run}_lake.png"));
            }
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            let index = files.iter().position(|name| *name == "run31_lake.png");
            Self::new(&files, index.unwrap())
        }

        /// A folder of `count` images that share nothing.
        fn folder(count: usize) -> Self {
            let files: Vec<String> = (0..count).map(|n| format!("shot {n}.png")).collect();
            let files: Vec<&str> = files.iter().map(String::as_str).collect();
            Self::new(&files, 0)
        }

        pub fn frame(&mut self, events: Vec<Event>) -> Drawn {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..RawInput::default()
            };
            self.time += 1.0 / 60.0;
            let mut thumbs = Vec::new();
            let mut wanted = Vec::new();
            let mut area = None;
            let marks: Vec<PathBuf> = self.session.marks().iter().map(PathBuf::from).collect();
            // As the app tells the views.
            let focused = self.ctx.memory(|memory| memory.focused().is_some());
            let mut drawn = self.ctx.run_ui(input, |ui| {
                // Compare's panes have no pictures, and don't wait for any.
                let unread = |path: &PathBuf| {
                    let current = Current::Failed("not read");
                    let stats = Stats::Measuring;
                    (path.clone(), Compared { current, stats })
                };
                let mut frame = Frame {
                    fullscreen: self.fullscreen,
                    control_focused: focused,
                    compared: marks.iter().map(unread).collect(),
                    ..Frame::test(&mut self.session, &mut self.library, &self.thumbs)
                };
                views::show(ui, &mut frame);
                thumbs = std::mem::take(&mut frame.thumb_draws);
                wanted = std::mem::take(&mut frame.thumbs_wanted);
                area = frame.image_area;
            });
            drawn.textures_delta.clear();
            let texts = drawn.shapes.iter().filter_map(|clipped| {
                let egui::Shape::Text(shape) = &clipped.shape else {
                    return None;
                };
                let rows = shape.galley.rows.iter().map(|row| row.text());
                let rect = Rect::from_min_size(shape.pos, shape.galley.size());
                Some((rows.collect(), rect))
            });
            let comparison = self.session.comparison.as_ref();
            let area = area.or_else(|| comparison?.last_pane);
            let next = &drawn.viewport_output[&egui::ViewportId::ROOT];
            Drawn {
                goes_on: next.repaint_delay.is_zero(),
                texts: texts.collect(),
                thumbs,
                wanted: wanted.iter().map(|path| folder::file_name(path)).collect(),
                image_area: area.map_or(Rect::NOTHING, |area| {
                    Rect::from_min_size(pos2(area.left, area.top), vec2(area.width, area.height))
                }),
            }
        }

        /// Frames until everything has stopped moving.
        pub fn settle(&mut self) -> Drawn {
            for _ in 0..60 {
                self.frame(Vec::new());
            }
            self.frame(Vec::new())
        }

        pub fn press(&mut self, key: Key) -> Drawn {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }])
        }

        pub fn hover(&mut self, at: Pos2) -> Drawn {
            self.frame(vec![Event::PointerMoved(at)]);
            self.settle()
        }

        pub fn click(&mut self, at: Pos2) -> Drawn {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            self.frame(vec![Event::PointerGone]);
            self.settle()
        }

        fn image(&self) -> String {
            self.session.current().map(folder::file_name).unwrap()
        }
    }

    /// The row takes its 72 points from the image, and the film shows the
    /// versions: the image on screen above the picture's middle, bigger and
    /// at full brightness, and the others beside it on one line, dimmer the
    /// further they are.
    #[test]
    fn the_film_shows_the_versions_around_the_image() {
        let mut window = Window::renders();
        for (details, middle) in [(false, 720.0), (true, 510.0)] {
            window.session.details_open = details;
            let drawn = window.settle();
            assert_eq!(drawn.image_area.top(), 128.0);
            assert_eq!(drawn.image_area.center().x, middle);
            assert!(drawn.shows("12 of 42") && drawn.shows("62 of 82"));

            let (own, light) = drawn.preview("run31_lake.png");
            assert!((own.center().x - middle).abs() <= 1.0, "{own:?}");
            assert_eq!((own.size(), own.bottom(), light), (BIG, 102.0, 1.0));
            let mut before = own;
            let mut brightest = 1.0;
            for run in (24..31).rev() {
                let (rect, light) = drawn.preview(&format!("run{run}_lake.png"));
                assert_eq!((rect.size(), rect.bottom()), (SMALL, 102.0));
                assert_eq!(rect.left() - before.right(), GAP, "run{run}");
                assert!(light < brightest, "run{run}: {light}");
                (before, brightest) = (rect, light);
                let caption = drawn.text(&format!("run{run}"));
                assert!((caption.center().x - rect.center().x).abs() <= 1.0);
                assert!(caption.top() > rect.bottom() && caption.bottom() < 128.0);
            }
            assert!((drawn.preview("run32_lake.png").0.right() + GAP - own.left()).abs() < 1.5);
            assert!(!drawn.shows("run31_bridge"), "only the versions");
        }
    }

    /// Near its ends the film stops, and the ring moves on; a short one
    /// starts at its left end.
    #[test]
    fn the_film_stays_within_its_ends() {
        let mut window = Window::renders();
        window.session.go_to(window.session.files.len() - 1);
        assert_eq!(window.image(), "run42_lake.png");
        let drawn = window.settle();
        assert_eq!(drawn.preview("run42_lake.png").0.left(), 300.0);
        window.session.go_to(1);
        assert_eq!(window.image(), "run1_lake.png");
        let drawn = window.settle();
        assert_eq!(drawn.preview("run1_lake.png").0.right(), 1376.0);

        // A caption longer than its preview widens it, to a point.
        let long = format!("01c {}.png", "very ".repeat(20));
        let set = ["01a.png", "01b a longer name.png", &long];
        let mut window = Window::new(&set, 0);
        let drawn = window.settle();
        let [a, b, c] = set.map(|name| drawn.preview(name).0);
        assert_eq!((a.left(), a.size()), (300.0, BIG));
        assert_eq!(b.left(), a.right() + GAP);
        assert!(b.width() > SMALL.x && b.width() < WIDEST, "{b:?}");
        assert_eq!((c.width(), c.height()), (WIDEST, SMALL.y));
        let cut = |(text, _): &&(String, Rect)| text.starts_with("c very") && text.ends_with('…');
        assert!(drawn.texts.iter().any(|text| cut(&text)));
    }

    /// Wherever the picture's middle is, the image's preview is clear of
    /// the ends that fade.
    #[test]
    fn the_image_on_screen_is_never_in_a_fading_end() {
        for count in [1, 2, 5, 40] {
            for current in 0..count {
                for middle in [-200.0, 0.0, 300.0, 700.0, 900.0] {
                    for film in [40.0, 400.0, 800.0] {
                        let cells = stand(count, current, middle, film, |_| SMALL.x);
                        let places: Vec<usize> = cells.iter().map(|cell| cell.place).collect();
                        let first = places[0];
                        assert_eq!(places, (first..first + cells.len()).collect::<Vec<_>>());
                        let own = cells[current - first];
                        let length = count as f32 * (SMALL.x + GAP) - GAP + 2.0 * ENDS;
                        let state = format!("{current} of {count}, {middle} in {film}: {own:?}");
                        if length <= film {
                            assert_eq!(cells[0].left, ENDS, "{state}");
                            continue;
                        }
                        let end = if current == 0 { ENDS } else { FADE };
                        assert!(own.left >= end - 0.01, "{state}");
                        let end = if current + 1 == count { ENDS } else { FADE };
                        assert!(film < 200.0 || own.right() <= film - end + 0.01, "{state}");
                        // It is full, from one end to the other.
                        assert!(cells[0].left <= ENDS, "{state}");
                        assert!(cells[cells.len() - 1].right() >= film - ENDS, "{state}");
                    }
                }
            }
        }
    }

    /// A click on a preview shows that image, and one under the pointer
    /// gets its full brightness.
    #[test]
    fn a_click_on_a_preview_shows_it() {
        let mut window = Window::renders();
        let drawn = window.settle();
        let (rect, light) = drawn.preview("run28_lake.png");
        assert!(light < 0.5);
        let drawn = window.hover(rect.center());
        assert_eq!(drawn.preview("run28_lake.png").1, 1.0);
        assert_eq!(drawn.preview("run29_lake.png").1, super::light(beside(2)));
        // Its caption is a part of it.
        let caption = drawn.text("run28").center();
        let drawn = window.click(caption);
        assert_eq!(window.image(), "run28_lake.png");
        let (rect, _) = drawn.preview("run28_lake.png");
        assert!(
            (rect.center().x - 720.0).abs() <= 1.0,
            "it came to the middle"
        );
        // The one on screen stays, and nothing took the keys.
        window.click(rect.center());
        assert_eq!(window.image(), "run28_lake.png");
        window.press(Key::ArrowDown);
        assert_eq!(window.image(), "run27_lake.png");
    }

    /// The two lines step, and a click on the other one shows it in the
    /// film, also after stepping.
    #[test]
    fn the_lines_step_and_pick_the_film() {
        let mut window = Window::renders();
        window.settle();
        let arrow = |right: bool, line: usize| {
            pos2(if right { 58.0 } else { 30.0 }, 78.0 + 28.0 * line as f32)
        };
        for (at, image) in [
            (arrow(true, 0), "run32_bridge.png"),
            (arrow(false, 0), "run31_lake.png"),
            (arrow(true, 1), "run30_lake.png"),
            (arrow(false, 1), "run31_lake.png"),
            (arrow(false, 1), "run32_lake.png"),
        ] {
            window.click(at);
            assert_eq!(window.image(), image);
        }
        let drawn = window.settle();
        assert!(drawn.shows("coast") && drawn.shows("lake"));
        let drawn = window.click(drawn.text("coast").center());
        assert!(drawn.shows("run32_lake") && drawn.shows("run32_bridge"));
        window.press(Key::ArrowDown);
        let drawn = window.settle();
        assert_eq!(window.image(), "run31_lake.png");
        assert!(drawn.shows("run31_bridge"), "still the folder");
        let drawn = window.click(drawn.text("12 of 42").center());
        assert!(!drawn.shows("run31_bridge") && drawn.shows("run31"));
    }

    /// Without another version the second line says so and does nothing,
    /// and the film shows the folder.
    #[test]
    fn a_lone_image_shows_its_folder() {
        let mut window = Window::folder(312);
        let drawn = window.settle();
        assert!(drawn.shows("1 of 312"));
        let line = drawn.text("No other version");
        assert!(drawn.shows("shot 0") && drawn.shows("shot 3"));
        window.click(line.center());
        window.click(pos2(58.0, 106.0));
        assert_eq!(window.image(), "shot 0.png");
        assert!(!window.session.film_shows_folder);
        window.press(Key::ArrowDown);
        assert_eq!(window.image(), "shot 0.png");
        window.press(Key::ArrowRight);
        assert_eq!(window.image(), "shot 1.png");

        // A narrow window has room for the numbers alone.
        window.size.x = 800.0;
        let drawn = window.settle();
        assert!(drawn.shows("2 of 312") && drawn.shows("1 of 1"));
        assert!(!drawn.shows("coast") && !drawn.shows("No other version"));
        assert!((drawn.preview("shot 0.png").0.left() - 188.0).abs() <= 1.0);
    }

    /// V, the button and a click on the line fold the strip and open it.
    /// Folded it takes no height, and leaves a line in the bar's lower edge.
    #[test]
    fn the_strip_folds_into_a_line() {
        let mut window = Window::renders();
        let whole = |drawn: &Drawn| (drawn.image_area.top(), drawn.shows("lake"));
        assert_eq!(whole(&window.settle()), (128.0, true));
        window.press(Key::V);
        let drawn = window.settle();
        assert_eq!(whole(&drawn), (56.0, false));
        assert!(!window.library.strip_open);
        // The pieces share the line from the film's start to the margin.
        assert_eq!(drawn.thumbs.len(), 42);
        let (first, light) = drawn.preview("run42_lake.png");
        assert_eq!(
            (first.left(), first.top(), first.bottom()),
            (296.0, 53.0, 56.0)
        );
        assert_eq!(light, 1.0, "a grey cover dims it");
        let (last, _) = drawn.preview("run1_lake.png");
        assert!((last.right() - 1428.0).abs() <= 1.0, "{last:?}");
        // Pointed at, it grows into the bar and says what it is.
        let drawn = window.hover(pos2(800.0, 50.0));
        let (piece, _) = drawn.preview("run20_lake.png");
        assert_eq!((piece.top(), piece.bottom()), (47.0, 56.0));
        assert!(drawn.shows("Versions of this shot: 12 of 42. Click to open the strip (V)"));
        let drawn = window.click(pos2(800.0, 58.0));
        assert!(window.library.strip_open);
        assert_eq!(whole(&drawn), (128.0, true));
        window.press(Key::ArrowDown);
        assert_eq!(window.image(), "run30_lake.png", "the keys are free");
        window.press(Key::ArrowUp);
        window.click(pos2(1408.0, 92.0));
        assert!(!window.library.strip_open);

        // With the keyboard: Enter opens it, and the arrows step again.
        let line = Id::new("strip line");
        window.ctx.memory_mut(|memory| memory.request_focus(line));
        assert_eq!(window.settle().preview("run20_lake.png").0.top(), 47.0);
        window.press(Key::Enter);
        assert_eq!(whole(&window.settle()), (128.0, true));
        window.press(Key::ArrowDown);
        assert_eq!(window.image(), "run30_lake.png");
        window.press(Key::ArrowUp);
        window.press(Key::V);

        // Typed in Go to folder, or hidden in full screen, V does nothing.
        window.library.go_to.open = true;
        window.press(Key::V);
        window.library.go_to.open = false;
        window.fullscreen = true;
        let drawn = window.press(Key::V);
        assert!(!window.library.strip_open);
        assert_eq!(drawn.image_area.top(), 0.0);
        assert!(drawn.thumbs.is_empty(), "nor is there a line");
        window.press(Key::ArrowUp);
        assert_eq!(window.image(), "run32_lake.png", "but the arrows step");
    }

    /// Few pieces lie where their previews stand; a big folder is a plain
    /// line, which needs no pictures.
    #[test]
    fn few_pieces_stay_in_place_and_many_are_a_line() {
        let mut window = Window::new(&["01a.png", "01b lake SDR.png", "01c.png"], 1);
        let names = ["01a.png", "01b lake SDR.png", "01c.png"];
        let sides = |drawn: &Drawn| names.map(|name| drawn.preview(name).0.x_range());
        let open = sides(&window.settle());
        window.press(Key::V);
        assert_eq!(sides(&window.settle()), open);

        let mut window = Window::folder(188);
        window.press(Key::V);
        let drawn = window.settle();
        assert_eq!((drawn.thumbs.len(), drawn.wanted.len()), (188, 188));
        let mut window = Window::folder(200);
        window.press(Key::V);
        let drawn = window.settle();
        assert_eq!((drawn.thumbs.len(), drawn.wanted.len()), (0, 0));
    }

    /// Opening and folding, the row never jumps, no preview passes another or
    /// leaves the row, and turning back halfway goes on from there.
    #[test]
    fn the_strip_opens_in_one_move() {
        for new in [
            Window::renders as fn() -> Window,
            || Window::folder(9),
            || Window::folder(900),
        ] {
            let mut window = new();
            let mut before = window.settle().image_area.top();
            for frames in [30, 4, 30] {
                for frame in 0..frames {
                    let drawn = match frame {
                        0 => window.press(Key::V),
                        _ => window.frame(Vec::new()),
                    };
                    let bottom = drawn.image_area.top();
                    let moved = bottom - before;
                    assert!(moved.abs() <= 24.0, "{moved} in frame {frame}");
                    let clips = || drawn.thumbs.iter().map(|draw| draw.clip);
                    let rights = clips().map(|clip| clip.left + clip.width);
                    let lefts = clips().skip(1).map(|clip| clip.left);
                    assert!(rights.zip(lefts).all(|(right, left)| right < left));
                    for clip in clips() {
                        assert!(clip.top + clip.height <= bottom, "{clip:?}");
                        assert!(clip.left >= 296.0, "{clip:?}");
                    }
                    before = bottom;
                }
            }
            assert_eq!(before, 56.0, "folded, opened a little and folded again");
        }
    }

    /// A step glides: the film goes on from where it was, and settles.
    #[test]
    fn a_step_glides() {
        let mut window = Window::renders();
        let middle = |drawn: &Drawn, run: u32| {
            let (rect, _) = drawn.preview(&format!("run{run}_lake.png"));
            rect.center().x
        };
        let start = middle(&window.settle(), 30);
        let mut before = start;
        window.press(Key::ArrowDown);
        for _ in 0..20 {
            let now = middle(&window.frame(Vec::new()), 30);
            assert!(now <= before && now >= 719.0, "{before} to {now}");
            before = now;
        }
        assert!(start > 785.0 && (before - 720.0).abs() <= 1.0);
        // Another film, or this one after a while elsewhere, is there at
        // once.
        window.press(Key::ArrowLeft);
        assert_eq!(window.image(), "run30_bridge.png");
        let now = window.frame(Vec::new());
        let (rect, _) = now.preview("run30_bridge.png");
        assert!((rect.center().x - 720.0).abs() <= 1.0);
    }

    /// It asks for frames while something moves, and then for no more.
    #[test]
    fn at_rest_it_asks_for_no_frames() {
        for new in [Window::renders as fn() -> Window, || Window::folder(900)] {
            let mut window = new();
            for open in [true, false] {
                window.library.strip_open = open;
                assert!(!window.settle().goes_on, "open: {open}");
                assert!(!window.hover(pos2(800.0, 52.0)).goes_on, "pointed at");
                window.press(Key::ArrowRight);
                assert!(window.frame(Vec::new()).goes_on, "a step glides");
                assert!(!window.settle().goes_on, "and is done");
                window.press(Key::V);
                assert!(window.frame(Vec::new()).goes_on, "it opens or folds");
            }
        }
    }

    /// The thumbnails nearest the image come first.
    #[test]
    fn the_nearest_thumbnails_are_asked_for_first() {
        let mut window = Window::renders();
        let drawn = window.settle();
        assert_eq!(drawn.wanted[0], "run31_lake.png");
        let mut beside = [drawn.wanted[1].as_str(), &drawn.wanted[2]];
        beside.sort_unstable();
        assert_eq!(beside, ["run30_lake.png", "run32_lake.png"]);
        let on_screen = drawn.thumbs.len();
        assert!(drawn.wanted.len() > on_screen && drawn.wanted.len() < 42);
        // In full screen there are none.
        window.fullscreen = true;
        assert!(window.settle().wanted.is_empty());
    }

    /// A preview that is still being made, or can't be, has a tile of its
    /// own, and can be opened too.
    #[test]
    fn a_preview_without_a_picture_still_opens() {
        let mut window = Window::renders();
        let failed = Thumb::Failed("the file ends early".to_owned());
        let render = |run: u32| PathBuf::from("coast").join(format!("run{run}_lake.png"));
        window.thumbs.insert(render(30), failed);
        window.thumbs.remove(&render(29));
        let drawn = window.settle();
        let shown = |run: u32| drawn.thumbs.iter().any(|draw| draw.path == render(run));
        assert!(!shown(30) && !shown(29) && shown(28));
        window.click(drawn.text("run30").center() - vec2(0.0, 30.0));
        assert_eq!(window.image(), "run30_lake.png");
    }

    /// The page tone covers what is around the previews, and none of it
    /// twice.
    #[test]
    fn the_page_goes_around_the_previews() {
        let rect =
            |left, top, right, bottom| Rect::from_min_max(pos2(left, top), pos2(right, bottom));
        let page = rect(0.0, 0.0, 100.0, 40.0);
        let holes = [
            rect(-5.0, 10.0, 10.0, 20.0),
            rect(12.0, 0.0, 30.0, 50.0),
            rect(30.0, 15.0, 40.0, 40.0),
            rect(60.0, 60.0, 70.0, 70.0),
            rect(90.0, 5.0, 120.0, 6.0),
        ];
        let mut parts = Vec::new();
        around(page, &holes, |part| parts.push(part));
        let cut: f32 = holes
            .iter()
            .map(|hole| hole.intersect(page))
            .filter(|hole| hole.is_positive())
            .map(|hole| hole.area())
            .sum();
        let covered: f32 = parts.iter().map(|part| part.area()).sum();
        assert_eq!(covered, page.area() - cut);
        for (index, part) in parts.iter().enumerate() {
            let others = parts[index + 1..].iter().chain(&holes);
            for other in others {
                assert!(!part.intersect(*other).is_positive(), "{part:?}, {other:?}");
            }
        }
        // Without holes it is one piece.
        parts.clear();
        around(page, &[], |part| parts.push(part));
        assert_eq!(parts, [page]);
    }
}
