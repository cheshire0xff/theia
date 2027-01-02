//! The library (docs/design/README.md, Library, and Recent and Visits):
//! All folders, with Recent above the library's folders, or a folder's
//! subfolders and images as tiles under the top bar, with the path to
//! climb back up, the filter, marking, and a bar for the marked images.
//! Thumbnails are drawn beneath the UI, as the image view's image is, in
//! the rectangles this view reports; the tiles leave them uncovered.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame as Panel, Key, Layout, Margin,
    Modifiers, PointerButton, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2,
    vec2,
};

use super::recycle;
use super::sets::InLibrary;
use super::tools::explorer_label;
use super::top_bar::{self, Tab, Under};
use super::{Action, Frame, Thumb, ThumbDraw, physical};
use crate::folder;
use crate::icons::Icon;
use crate::inspect;
use crate::launch::Target;
use crate::library::{
    self, FolderTile, ImageFile, ImageTiles, Kind, Place, Scrolling, Sort, TILE_WIDTHS,
};
use crate::session::Missing;
use crate::theme::{self, Accent, tone};
use crate::widgets::{self, text_width};

/// Between tiles, each way.
const GAP: f32 = 12.0;
/// The card edges above a folder tile.
const STACK: f32 = 10.0;
/// The grid's margins: room for the marking bar under the last row.
const GRID_MARGIN: Margin = Margin {
    left: 24,
    right: 8,
    top: 4,
    bottom: 96,
};
/// A marked image shrinks to 88%: 6% off each side.
const MARKED_INSET: f32 = 0.06;
/// Black at 85% under names, so HDR highlights don't outshine them.
const BAND: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 217);
/// Black at 72% under the format and peak.
const PILL: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 184);
/// A section's heading at All folders, with the space under it.
const HEADING: f32 = 40.0;
/// Between All folders' two sections.
const SECTION_GAP: f32 = 32.0;

/// A tile: a folder or an image.
#[derive(Clone, Debug)]
enum Tile {
    Folder(FolderTile),
    Image(ImageFile),
}

impl Tile {
    fn path(&self) -> &Path {
        match self {
            Self::Folder(folder) => &folder.path,
            Self::Image(image) => &image.path,
        }
    }
}

/// The place's tiles this frame: at All folders Recent first, then the
/// folders, then the images.
struct Tiles {
    /// At All folders, Recent's one row.
    recent: Vec<FolderTile>,
    folders: Vec<FolderTile>,
    images: Rc<ImageTiles>,
    /// The folder's images before filtering.
    all_images: usize,
}

impl Tiles {
    fn of(frame: &Frame<'_>) -> Self {
        let library = &*frame.library;
        // Recent as read, without what has left it since.
        let recent = match library.current_listing() {
            Some(listing) if library.place == Place::Home => listing
                .recent
                .iter()
                .filter(|tile| {
                    library.recent.contains(&tile.path) && !library.opened.contains(&tile.path)
                })
                .take(library.columns.max(1))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        Self {
            recent,
            folders: library.folder_tiles().into_iter().cloned().collect(),
            images: library.image_tiles(frame.known(), |path| frame.is_hdr(path)),
            all_images: library
                .current_listing()
                .map_or(0, |listing| listing.images.len()),
        }
    }

    fn len(&self) -> usize {
        self.recent.len() + self.folders.len() + self.images.len()
    }

    fn get(&self, index: usize) -> Option<Tile> {
        let Some(index) = index.checked_sub(self.recent.len()) else {
            return self.recent.get(index).cloned().map(Tile::Folder);
        };
        match index.checked_sub(self.folders.len()) {
            None => self.folders.get(index).cloned().map(Tile::Folder),
            Some(index) => self.images.get(index).cloned().map(Tile::Image),
        }
    }

    fn position(&self, path: &Path) -> Option<usize> {
        let recent = self.recent.len();
        self.recent
            .iter()
            .position(|folder| folder.path == path)
            .or_else(|| {
                self.folders
                    .iter()
                    .position(|folder| folder.path == path)
                    .map(|index| index + recent)
            })
            .or_else(|| {
                self.images
                    .position(path)
                    .map(|index| index + recent + self.folders.len())
            })
    }

    fn image_paths(&self) -> Vec<PathBuf> {
        self.images.iter().map(|image| image.path.clone()).collect()
    }
}

/// The tile sizes the size slider offers at a grid width: one per column
/// count, from as many columns as fit tiles of [`TILE_WIDTHS`]' start to as
/// few as fit its end. Tiles stretch to fill the row, so each count is a
/// size, and nothing between two counts is.
struct Sizes {
    width: f32,
    fewest: usize,
    most: usize,
}

impl Sizes {
    fn new(width: f32) -> Self {
        let fit = |tile: f32| (((width + GAP) / (tile + GAP)).floor() as usize).max(1);
        Self {
            width,
            fewest: fit(*TILE_WIDTHS.end()),
            most: fit(*TILE_WIDTHS.start()),
        }
    }

    /// How many sizes the slider has.
    fn count(&self) -> usize {
        self.most - self.fewest + 1
    }

    /// A column's width when `columns` of them fill the row.
    fn column(&self, columns: usize) -> f32 {
        ((self.width - GAP * (columns - 1) as f32) / columns as f32).max(1.0)
    }

    /// The column count whose tiles come closest to `tile_width`.
    fn columns(&self, tile_width: f32) -> usize {
        (self.fewest..=self.most)
            .min_by(|&a, &b| {
                let off = |columns| (self.column(columns) - tile_width).abs();
                off(a).total_cmp(&off(b))
            })
            .unwrap_or(self.fewest)
    }

    /// The slider's step for `tile_width`, 0 the smallest tiles.
    fn step(&self, tile_width: f32) -> usize {
        self.most - self.columns(tile_width)
    }

    /// The tile width at a step, clamped to the slider's.
    fn width_at(&self, step: isize) -> f32 {
        let step = step.clamp(0, self.count() as isize - 1) as usize;
        self.column(self.most - step)
    }
}

/// Where the tiles go: the size's columns stretched to fill the row, 16:9
/// cells, the folders' rows taller by their card edges, images from a new
/// row. At All folders, Recent's row and the library's folders each follow
/// a heading.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    columns: usize,
    column: f32,
    cell: f32,
    /// At All folders, Recent's tiles.
    recent: usize,
    folders: usize,
    /// At All folders: the headings, and the "Add folder…" tile after the
    /// folders.
    home: bool,
    images: usize,
}

impl Grid {
    fn new(width: f32, tile_width: f32, tiles: [usize; 3], home: bool) -> Self {
        let sizes = Sizes::new(width);
        let columns = sizes.columns(tile_width);
        let column = sizes.column(columns);
        let [recent, folders, images] = tiles;
        Self {
            columns,
            column,
            cell: column * 9.0 / 16.0,
            recent,
            folders,
            home,
            images,
        }
    }

    fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.columns)
    }

    fn folder_row(&self) -> f32 {
        STACK + self.cell + GAP
    }

    /// Recent's heading and rows, and the gap after them.
    fn recent_height(&self) -> f32 {
        if self.recent == 0 {
            return 0.0;
        }
        HEADING + self.rows(self.recent) as f32 * self.folder_row() - GAP + SECTION_GAP
    }

    /// The top of the library's first row of folders.
    fn folders_top(&self) -> f32 {
        self.recent_height() + if self.home { HEADING } else { 0.0 }
    }

    /// The top of the headings: Recent's, then the library's.
    fn headings(&self) -> [Option<f32>; 2] {
        [
            (self.recent > 0).then_some(0.0),
            self.home.then_some(self.recent_height()),
        ]
    }

    fn folder_rows_height(&self) -> f32 {
        let rows = self.rows(self.folders + usize::from(self.home));
        self.folders_top() + rows as f32 * self.folder_row()
    }

    fn height(&self) -> f32 {
        let images = self.rows(self.images) as f32 * (self.cell + GAP);
        (self.folder_rows_height() + images - GAP).max(0.0)
    }

    /// A tile's whole rectangle from the grid's top left: the folders'
    /// include their card edges above the cell. Recent's come first, and
    /// the "Add folder…" tile is the one after the folders.
    fn tile(&self, index: usize) -> Rect {
        let folder_tiles = self.folders + usize::from(self.home);
        let in_row = |index: usize, top: f32, row: f32| {
            (
                index % self.columns,
                top + (index / self.columns) as f32 * row,
            )
        };
        let (column, top, height) = if index < self.recent {
            let (column, top) = in_row(index, HEADING, self.folder_row());
            (column, top, STACK + self.cell)
        } else if index - self.recent < folder_tiles {
            let (column, top) = in_row(index - self.recent, self.folders_top(), self.folder_row());
            (column, top, STACK + self.cell)
        } else {
            let index = index - self.recent - folder_tiles;
            let (column, top) = in_row(index, self.folder_rows_height(), self.cell + GAP);
            (column, top, self.cell)
        };
        Rect::from_min_size(
            pos2(column as f32 * (self.column + GAP), top),
            vec2(self.column, height),
        )
    }

    /// The tile at `index` of the tiles, Recent's, the folders, then the
    /// images, skipping the "Add folder…" tile.
    fn tile_of(&self, index: usize) -> Rect {
        if index < self.recent + self.folders {
            self.tile(index)
        } else {
            self.tile(index + usize::from(self.home))
        }
    }

    /// The first `count` tiles from `top` to `bottom`. Asked every frame,
    /// so it doesn't look at each of them: a tile further on is never
    /// higher up.
    fn tiles_between(&self, top: f32, bottom: f32, count: usize) -> Range<usize> {
        let first = |past: &dyn Fn(Rect) -> bool| {
            let (mut low, mut high) = (0, count);
            while low < high {
                let middle = low + (high - low) / 2;
                if past(self.tile_of(middle)) {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            low
        };
        let start = first(&|tile| tile.bottom() >= top);
        start..first(&|tile| tile.top() > bottom).max(start)
    }

    /// The "Add folder…" tile, after the library's folders.
    fn add_tile(&self) -> Rect {
        self.tile(self.recent + self.folders)
    }
}

pub fn show(ui: &mut Ui, frame: &mut Frame<'_>) {
    follow_the_image_view(frame);
    let tiles = Tiles::of(frame);
    keys(ui.ctx(), frame, &tiles);
    top_bar(ui, frame, &tiles);
    egui::CentralPanel::default()
        .frame(Panel::NONE)
        .show(ui, |ui| {
            // Recent's folders may all be gone: then the listing has none.
            let no_recent = match frame.library.current_listing() {
                Some(listing) => listing.recent.is_empty(),
                None => frame.library.recent_at_home().is_empty(),
            };
            let start =
                frame.library.opened.is_empty() && frame.library.place == Place::Home && no_recent;
            // The grid always leaves the scroll bar's column, shown or not.
            // Laid out wider when the bar hides, its 16:9 rows would be
            // taller too: a grid that only just overflows would show the
            // bar, fit beside it, hide it, overflow again, and swap between
            // the two layouts every frame.
            let scroll_bar = ui.spacing().scroll.allocated_width();
            frame.library.grid_width = (ui.available_width()
                - f32::from(GRID_MARGIN.left + GRID_MARGIN.right)
                - scroll_bar)
                .max(1.0);
            toolbar(ui, frame, start);
            if start {
                start_panel(ui, frame);
                return;
            }
            let area = ui.available_rect_before_wrap();
            body(ui, frame, &tiles);
            marking_bar(ui, frame, area);
        });
}

/// The focus ring follows the image view: back from it, the ring is on the
/// image last viewed.
fn follow_the_image_view(frame: &mut Frame<'_>) {
    let current = frame.session.current().map(Path::to_owned);
    if current != frame.library.seen {
        frame.library.seen = current.clone();
        if let Some(current) = current {
            frame.library.focus = Some(current);
            frame.library.reveal_focus = true;
        }
    }
}

/// The library's keys (docs/design/README.md, Keyboard and Mouse).
fn keys(ctx: &egui::Context, frame: &mut Frame<'_>, tiles: &Tiles) {
    // Go to folder takes the keys while it is open.
    if frame.library.go_to.open {
        return;
    }
    let back = ctx.input(|input| input.pointer.button_pressed(PointerButton::Extra1));
    if back {
        frame.library.go_up();
    }
    if frame.control_focused || ctx.egui_wants_keyboard_input() {
        return;
    }
    let pressed = |key: Key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let library = &mut *frame.library;
    if !egui::Popup::is_any_open(ctx) && pressed(Key::Escape) {
        library.filter.clear();
    }
    let count = tiles.len();
    if count == 0 {
        return;
    }
    let focus = library
        .focus
        .as_deref()
        .and_then(|focus| tiles.position(focus));
    let columns = library.columns.max(1);
    let moved = if pressed(Key::ArrowRight) {
        Some(focus.map_or(0, |at| (at + 1).min(count - 1)))
    } else if pressed(Key::ArrowLeft) {
        Some(focus.map_or(0, |at| at.saturating_sub(1)))
    } else if pressed(Key::ArrowDown) {
        Some(focus.map_or(0, |at| row_step(tiles, at, columns, true)))
    } else if pressed(Key::ArrowUp) {
        Some(focus.map_or(0, |at| row_step(tiles, at, columns, false)))
    } else if pressed(Key::Home) {
        Some(0)
    } else if pressed(Key::End) {
        Some(count - 1)
    } else {
        None
    };
    if let Some(index) = moved {
        library.focus = tiles.get(index).map(|tile| tile.path().to_owned());
        library.reveal_focus = true;
    }
    let focused = focus.and_then(|at| tiles.get(at));
    if pressed(Key::Enter)
        && let Some(tile) = &focused
    {
        open(frame, tiles, tile);
        return;
    }
    if pressed(Key::M)
        && let Some(Tile::Image(image)) = &focused
    {
        frame.session.toggle_mark_of(&image.path);
    }
    if recycle::del_pressed(ctx)
        && let (Some(at), Some(Tile::Image(image))) = (focus, &focused)
    {
        focus_past(frame.library, tiles, at);
        frame
            .actions
            .push(Action::MoveToBin(vec![image.path.clone()]));
    }
    if pressed(Key::C) {
        compare(frame);
    }
}

/// C, and Compare on the marking bar and the top bar: as in the image view,
/// with the focused image as the current one among the images shown.
pub(super) fn compare(frame: &mut Frame<'_>) {
    let tiles = Tiles::of(frame);
    let current = focused_image(frame, &tiles);
    frame
        .session
        .compare_at(current.as_deref(), &tiles.image_paths());
}

/// Why [`compare`] would not open the compare view, such as in Home, which
/// has no images, or None when it would.
fn compare_missing(frame: &Frame<'_>, tiles: &Tiles) -> Option<Missing> {
    let current = focused_image(frame, tiles);
    frame
        .session
        .compare_missing(current.as_deref(), tiles.images.len())
}

/// The focused tile, when it is an image.
fn focused_image(frame: &Frame<'_>, tiles: &Tiles) -> Option<PathBuf> {
    let focus = frame.library.focus.as_ref()?;
    tiles.images.position(focus).map(|_| focus.clone())
}

/// The focus ring moves on from a tile moved to the Recycle Bin: to the
/// next tile, or the previous one at the end.
fn focus_past(library: &mut library::Library, tiles: &Tiles, at: usize) {
    let next = tiles
        .get(at + 1)
        .or_else(|| at.checked_sub(1).and_then(|at| tiles.get(at)));
    library.focus = next.map(|tile| tile.path().to_owned());
}

/// The tile a row down or up, in the same column where there is one:
/// Recent's row, the folders' rows and the images' rows count as one grid,
/// though each starts a row of its own.
fn row_step(tiles: &Tiles, at: usize, columns: usize, down: bool) -> usize {
    let mut sections = Vec::new();
    let mut start = 0;
    for len in [tiles.recent.len(), tiles.folders.len(), tiles.images.len()] {
        if len > 0 {
            sections.push((start, len));
        }
        start += len;
    }
    let Some(current) = sections
        .iter()
        .position(|&(start, len)| at >= start && at < start + len)
    else {
        return at;
    };
    let (start, len) = sections[current];
    let inside = at - start;
    let column = inside % columns;
    if down {
        if inside + columns < len {
            at + columns
        } else if let Some(&(next, next_len)) = sections.get(current + 1) {
            // From a section's last row to the next one's first.
            next + column.min(next_len - 1)
        } else {
            at
        }
    } else if inside >= columns {
        at - columns
    } else if let Some(&(previous, previous_len)) =
        current.checked_sub(1).and_then(|at| sections.get(at))
    {
        // From a section's first row to the last row of the one before.
        let last_row = (previous_len - 1) / columns * columns;
        previous + (last_row + column).min(previous_len - 1)
    } else {
        at
    }
}

/// Open a tile: a folder becomes the place, an image opens in the image
/// view, stepping through the tiles' images in their order.
fn open(frame: &mut Frame<'_>, tiles: &Tiles, tile: &Tile) {
    match tile {
        Tile::Folder(folder) => {
            frame.library.go(Place::Folder(folder.path.clone()));
            frame.library.focus = None;
        }
        Tile::Image(image) => {
            let files = tiles.image_paths();
            let index = files
                .iter()
                .position(|path| *path == image.path)
                .unwrap_or(0);
            let folder = image.path.parent().map(Path::to_owned);
            frame.library.focus = Some(image.path.clone());
            frame.library.seen = Some(image.path.clone());
            frame.session.view(folder, files, index);
            if let Some(listing) = frame.library.current_listing() {
                frame.session.read_times(listing);
            }
        }
    }
}

fn top_bar(ui: &mut Ui, frame: &mut Frame<'_>, tiles: &Tiles) {
    let accent = frame.accent;
    let compare = top_bar::Compare {
        marks: frame.session.mark_count(),
        missing: compare_missing(frame, tiles),
    };
    let count = count_text(frame, tiles);
    let making = frame.making;
    top_bar::show(
        ui,
        frame,
        Some(Tab::Library),
        compare,
        Under::Line,
        |_, _| (),
        |ui, frame, bar| {
            // Laid out right to left.
            if frame.library.current_listing().is_some() || frame.library.place == Place::Home {
                sort_menu(
                    ui,
                    accent,
                    &mut frame.library.sort,
                    frame.library.place == Place::Home,
                );
            }
            if let Some(count) = &count {
                widgets::label(ui, count, theme::text(theme::BODY), tone::MUTED);
            }
            if let Some([done, total]) = making {
                widgets::bar_separator(ui);
                progress(ui, accent, done, total, bar.narrow);
            }
        },
    );
}

/// "312 images · 268 HDR", "9 of 312 images" while filtering, or "5
/// folders". The HDR count shows once every image is known, and not in a big
/// folder ([`library::Library::hdr_count`]).
fn count_text(frame: &Frame<'_>, tiles: &Tiles) -> Option<String> {
    let listing = frame.library.current_listing()?;
    let plural = |count: usize, one: &str, many: &str| {
        format!("{count} {}", if count == 1 { one } else { many })
    };
    if listing.images.is_empty() {
        return Some(plural(tiles.folders.len(), "folder", "folders"));
    }
    let images = plural(tiles.all_images, "image", "images");
    let filtering = !frame.library.filter.trim().is_empty() || frame.library.kind != Kind::All;
    if filtering {
        return Some(format!("{} of {images}", tiles.images.len()));
    }
    // An image that can't be read isn't HDR.
    let hdr = frame.library.hdr_count(frame.known(), |path| {
        let thumb = frame.thumbs.get(path)?;
        Some(matches!(thumb, Thumb::Ready { .. }) && frame.is_hdr(path) == Some(true))
    });
    Some(match hdr {
        Some(hdr) => format!("{images} · {hdr} HDR"),
        None => images,
    })
}

/// "Making thumbnails · 9 of 312" and a bar, or in the narrowest window,
/// "9 of 312" and the bar. Laid out right to left.
fn progress(ui: &mut Ui, accent: Accent, done: usize, total: usize, narrow: bool) {
    let (bar, _) = ui.allocate_exact_size(vec2(96.0, 20.0), Sense::hover());
    let track = Rect::from_center_size(bar.center(), vec2(96.0, 4.0));
    ui.painter()
        .rect_filled(track, CornerRadius::same(2), tone::TRACK);
    let share = done as f32 / total.max(1) as f32;
    ui.painter().rect_filled(
        Rect::from_min_size(track.min, vec2(96.0 * share, 4.0)),
        CornerRadius::same(2),
        accent.color,
    );
    let label = if narrow {
        format!("{done} of {total}")
    } else {
        format!("Making thumbnails · {done} of {total}")
    };
    widgets::label(ui, label, theme::text(theme::BODY), tone::MUTED)
        .on_hover_text("Making thumbnails");
}

/// The sort, a flat drop-down. At All folders, folders stay in the order
/// opened, so it is left out.
fn sort_menu(ui: &mut Ui, accent: Accent, sort: &mut Sort, home: bool) {
    if home {
        return;
    }
    let galley = ui.painter().layout_no_wrap(
        sort.label().to_owned(),
        theme::text(theme::BODY),
        tone::TEXT,
    );
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 36.0, 36.0), Sense::click());
    let response = response.on_hover_text("Sort");
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
    }
    ui.painter().galley(
        pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tone::TEXT,
    );
    Icon::DropDown.paint(
        ui,
        Rect::from_center_size(
            pos2(rect.right() - 14.0, rect.center().y),
            Vec2::splat(14.0),
        ),
        tone::MUTED,
    );
    widgets::focus_ring(ui, response.has_focus(), rect, 4, accent);
    egui::Popup::menu(&response).width(180.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for choice in Sort::ALL {
            if menu_item(ui, accent, choice.label(), None, choice == *sort).clicked() {
                *sort = choice;
            }
        }
    });
}

/// A menu row: 32 px, its shortcut muted at the right.
fn menu_item(
    ui: &mut Ui,
    accent: Accent,
    label: &str,
    shortcut: Option<&str>,
    chosen: bool,
) -> Response {
    let width = ui.available_width().max(160.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let fill = if chosen {
        accent.fill
    } else if response.hovered() {
        tone::HOVER
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    let color = if chosen { accent.color } else { tone::TEXT };
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::text(theme::BODY),
        color,
    );
    if let Some(shortcut) = shortcut {
        ui.painter().text(
            pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            shortcut,
            theme::text(theme::SMALL),
            tone::MUTED,
        );
    }
    response
}

/// A menu row that can't be picked here, greyed: its tooltip says why.
fn greyed_item(ui: &mut Ui, label: &str, why: &str) {
    let width = ui.available_width().max(160.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::text(theme::BODY),
        tone::GREYED,
    );
    response.on_hover_text(why);
}

/// The row under the top bar: the path first, then for a folder the
/// filter and the kinds, and at the right end the Names switch and the
/// size. Where they don't fit, the last two go on a row of their own.
fn toolbar(ui: &mut Ui, frame: &mut Frame<'_>, start: bool) {
    let accent = frame.accent;
    let folder = !start && matches!(frame.library.place, Place::Folder(_));
    let has_images = folder
        && frame
            .library
            .current_listing()
            .is_some_and(|listing| !listing.images.is_empty());
    Panel::NONE
        .inner_margin(Margin {
            left: 24,
            right: 24,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            const SPACING: f32 = 12.0;
            let body = theme::text(theme::BODY);
            let kinds_width = if has_images {
                Kind::ALL
                    .iter()
                    .map(|kind| text_width(ui, kind.label(), &theme::strong(theme::BODY)) + 24.0)
                    .sum::<f32>()
                    + 6.0 * (Kind::ALL.len() - 1) as f32
                    + SPACING
            } else {
                0.0
            };
            let controls_width = if folder {
                let names = if has_images {
                    text_width(ui, "Names", &body) + SPACING + 44.0 + 2.0 * SPACING
                } else {
                    0.0
                };
                names + text_width(ui, "Size", &body) + SPACING + SLIDER_WIDTH
            } else {
                0.0
            };
            let mut controls_placed = !folder;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(SPACING, SPACING);
                ui.set_min_height(40.0);
                // The filter is at least 200 wide.
                let reserve = if folder {
                    FILTER_WIDTHS.0 + SPACING + kinds_width
                } else {
                    0.0
                };
                path_trail(ui, frame, reserve);
                if !folder {
                    return;
                }
                let room = ui.available_width();
                let controls_fit = room
                    >= FILTER_WIDTHS.0 + SPACING + kinds_width + SPACING * 2.0 + controls_width;
                let beside = if controls_fit {
                    SPACING * 2.0 + controls_width
                } else {
                    0.0
                };
                let filter_width =
                    (room - kinds_width - beside).clamp(FILTER_WIDTHS.0, FILTER_WIDTHS.1);
                filter_field(ui, accent, &mut frame.library.filter, filter_width);
                if has_images {
                    kinds(ui, accent, &mut frame.library.kind);
                }
                if controls_fit {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        names_and_size(ui, accent, frame.library, has_images);
                    });
                    controls_placed = true;
                }
            });
            if !controls_placed {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(SPACING, SPACING);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        names_and_size(ui, accent, frame.library, has_images);
                    });
                });
            }
        });
}

/// The filter field's narrowest and widest.
const FILTER_WIDTHS: (f32, f32) = (200.0, 360.0);
const SLIDER_WIDTH: f32 = 120.0;

/// All, HDR or SDR: a 40 px segmented choice.
fn kinds(ui: &mut Ui, accent: Accent, kind: &mut Kind) {
    let chosen = Kind::ALL.iter().position(|each| each == kind);
    let segments: Vec<(&str, &str)> = Kind::ALL
        .iter()
        .map(|each| {
            let hint = match each {
                Kind::All => "Every image",
                Kind::Hdr => "Images brighter than SDR white somewhere",
                Kind::Sdr => "Images no brighter than SDR white",
            };
            (each.label(), hint)
        })
        .collect();
    if let Some(clicked) = widgets::segmented(ui, accent, &segments, chosen, 40.0) {
        *kind = Kind::ALL[clicked];
    }
}

/// The Names switch and the size slider, laid out in either direction:
/// right to left at the end of the row, or left to right on their own.
fn names_and_size(ui: &mut Ui, accent: Accent, library: &mut library::Library, has_images: bool) {
    #[derive(Clone, Copy)]
    enum Part {
        NamesLabel,
        Switch,
        Gap,
        SizeLabel,
        Slider,
    }
    let mut parts = if has_images {
        vec![
            Part::NamesLabel,
            Part::Switch,
            Part::Gap,
            Part::SizeLabel,
            Part::Slider,
        ]
    } else {
        vec![Part::SizeLabel, Part::Slider]
    };
    if ui.layout().main_dir() == egui::Direction::RightToLeft {
        parts.reverse();
    }
    for part in parts {
        match part {
            Part::NamesLabel => {
                widgets::label(ui, "Names", theme::text(theme::BODY), tone::TEXT);
            }
            Part::Switch => {
                widgets::switch(ui, accent, &mut library.names).on_hover_text("Show every name");
            }
            Part::Gap => ui.add_space(12.0),
            Part::SizeLabel => {
                widgets::label(ui, "Size", theme::text(theme::BODY), tone::MUTED);
            }
            Part::Slider => {
                // A step per column count, so each step changes the grid.
                let sizes = Sizes::new(library.grid_width);
                let mut step = sizes.step(library.tile_width) as f32;
                let changed = ui
                    .scope(|ui| {
                        ui.set_width(SLIDER_WIDTH);
                        widgets::slider(
                            ui,
                            accent,
                            &mut step,
                            0.0..=(sizes.count() - 1) as f32,
                            1.0,
                            widgets::SliderFill::Start,
                        )
                        .on_hover_text("Thumbnail size (Ctrl+wheel)")
                        .changed()
                    })
                    .inner;
                if changed {
                    library.tile_width = sizes.width_at(step as isize);
                }
            }
        }
    }
}

/// The path: at All folders, a house and "All folders"; in a folder, a
/// house that goes to All folders, then each folder from the opened one,
/// the last the place, and the button that opens its sets, leaving `reserve`
/// of the row for what follows. In the narrowest window, or where the whole
/// path doesn't fit, the folders between become "…".
fn path_trail(ui: &mut Ui, frame: &mut Frame<'_>, reserve: f32) {
    let accent = frame.accent;
    // In a visit, Add to library follows the path; once pressed, "In the
    // library".
    let keep = keep_state(frame.library);
    let reserve = reserve
        + match keep {
            Some(Keep::Offer) => {
                8.0 + 24.0 + text_width(ui, ADD_TO_LIBRARY, &theme::text(theme::BODY)) + 24.0
            }
            Some(Keep::Done) => {
                8.0 + 22.0 + text_width(ui, IN_THE_LIBRARY, &theme::text(theme::SMALL)) + 24.0
            }
            None => 0.0,
        };
    let narrow = ui.ctx().content_rect().width() < top_bar::NARROW;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.set_min_height(40.0);
        let sets = InLibrary::of(frame, narrow);
        let reserve = reserve
            + sets
                .as_ref()
                .map_or(0.0, |sets| 8.0 + sets.width(ui) + 24.0);
        let trail = frame.library.trail();
        if trail.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(18.0, 40.0), Sense::hover());
            Icon::Home.paint(
                ui,
                Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
                tone::TEXT,
            );
            ui.add_space(6.0);
            widgets::label(ui, "All folders", theme::strong(15.0), tone::TEXT);
            return;
        }
        let (rect, home) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        let home = home.on_hover_text("All folders");
        if home.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), tone::HOVER);
        }
        Icon::Home.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
            if home.hovered() {
                tone::TEXT
            } else {
                tone::MUTED
            },
        );
        widgets::focus_ring(ui, home.has_focus(), rect, 4, accent);
        if home.clicked() {
            frame.library.go(Place::Home);
            return;
        }
        let room = (ui.available_width() - reserve).max(120.0);
        let last = trail.len() - 1;
        // A chevron and a folder name, each with its spacing.
        let step =
            |name: &str, font: &egui::FontId| 4.0 + 16.0 + 4.0 + text_width(ui, name, font) + 8.0;
        let whole: f32 = trail
            .iter()
            .enumerate()
            .map(|(index, (name, _))| {
                let font = if index == last {
                    theme::strong(15.0)
                } else {
                    theme::text(15.0)
                };
                step(name, &font)
            })
            .sum();
        let collapse = narrow || whole > room;
        let mut skipped = false;
        for (index, (name, path)) in trail.iter().enumerate() {
            let between = index > 0 && index < last;
            if collapse && between {
                if !skipped {
                    chevron(ui);
                    widgets::label(ui, "…", theme::text(15.0), tone::MUTED);
                    skipped = true;
                }
                continue;
            }
            chevron(ui);
            if index == last {
                let width = (ui.available_width() - reserve - 8.0).max(60.0);
                let mut job =
                    LayoutJob::simple_singleline(name.clone(), theme::strong(15.0), tone::TEXT);
                job.wrap = TextWrapping::truncate_at_width(width);
                let galley = ui.painter().layout_job(job);
                ui.add(egui::Label::new(galley))
                    .on_hover_text(path.display().to_string());
            } else {
                let mut job = LayoutJob::simple_singleline(
                    name.clone(),
                    theme::text(15.0),
                    Color32::PLACEHOLDER,
                );
                // An opened folder's long name gives way to the place's.
                job.wrap = TextWrapping::truncate_at_width(240.0);
                let galley = ui.painter().layout_job(job);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(galley.size().x + 8.0, 32.0), Sense::click());
                let response = response
                    .on_hover_text(path.display().to_string())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let color = if response.hovered() {
                    tone::TEXT
                } else {
                    tone::MUTED
                };
                ui.painter().galley(
                    pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0),
                    galley,
                    color,
                );
                if response.clicked() {
                    frame.library.go(Place::Folder(path.clone()));
                }
            }
        }
        if let Some(sets) = sets {
            ui.add_space(8.0);
            sets.show(ui, frame);
            if keep.is_some() {
                ui.add_space(8.0);
            }
        }
        match keep {
            Some(Keep::Offer) => {
                ui.add_space(8.0);
                let add = widgets::text_button(ui, accent, ADD_TO_LIBRARY, Some(Icon::AddFolder))
                    .on_hover_text(
                        "Keep this folder in the library, with its subfolders. Until then it \
                         shows under Recent.",
                    );
                if add.clicked() {
                    frame.library.keep_visit();
                }
            }
            Some(Keep::Done) => {
                ui.add_space(8.0);
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 32.0), Sense::hover());
                Icon::Done.paint(
                    ui,
                    Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                    tone::OK,
                );
                widgets::label(ui, IN_THE_LIBRARY, theme::text(theme::SMALL), tone::MUTED);
            }
            None => {}
        }
    });
}

const ADD_TO_LIBRARY: &str = "Add to library";
const IN_THE_LIBRARY: &str = "In the library";

/// What the path row offers after the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// In a visit: Add to library.
    Offer,
    /// Just added: "In the library".
    Done,
}

fn keep_state(library: &library::Library) -> Option<Keep> {
    let Place::Folder(path) = &library.place else {
        return None;
    };
    if library.visit_of(path).is_some() {
        Some(Keep::Offer)
    } else if library
        .just_added
        .as_ref()
        .is_some_and(|added| path.starts_with(added))
    {
        Some(Keep::Done)
    } else {
        None
    }
}

fn chevron(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 32.0), Sense::hover());
    Icon::Next.paint(
        ui,
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        tone::MARK,
    );
}

/// Filter by name: a 40 px field `width` wide with a funnel, so it doesn't
/// look like Go to folder, and ✕ to clear it.
fn filter_field(ui: &mut Ui, accent: Accent, filter: &mut String, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), tone::FIELD);
    Icon::Filter.paint(
        ui,
        Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), Vec2::splat(18.0)),
        tone::MUTED,
    );
    let field_rect = Rect::from_min_max(
        pos2(rect.left() + 40.0, rect.top()),
        pos2(rect.right() - 40.0, rect.bottom()),
    );
    // A child the row's cursor doesn't follow: the field's space is taken.
    let mut field = ui.new_child(UiBuilder::new().max_rect(field_rect));
    let response = field
        .scope(|ui| {
            ui.style_mut().visuals.extreme_bg_color = Color32::TRANSPARENT;
            let widgets = &mut ui.style_mut().visuals.widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                state.bg_stroke = Stroke::NONE;
            }
            ui.style_mut().visuals.selection.stroke = Stroke::NONE;
            ui.add_sized(
                field_rect.size(),
                egui::TextEdit::singleline(filter)
                    .id_salt("library filter")
                    .hint_text(egui::RichText::new("Filter by name").color(tone::MUTED))
                    .frame(Panel::NONE)
                    .vertical_align(Align::Center)
                    .font(theme::text(theme::BODY))
                    .text_color(tone::TEXT),
            )
        })
        .inner;
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, accent.color),
            StrokeKind::Inside,
        );
    }
    // The field lets go of the focus on Esc; Esc clears it too.
    if (response.has_focus() || response.lost_focus())
        && ui.input(|input| input.key_pressed(Key::Escape))
    {
        filter.clear();
    }
    if !filter.is_empty() {
        let close = Rect::from_center_size(
            pos2(rect.right() - 20.0, rect.center().y),
            Vec2::splat(28.0),
        );
        let clear = ui
            .interact(close, ui.id().with("clear filter"), Sense::click())
            .on_hover_text("Clear the filter (Esc)");
        if clear.hovered() {
            ui.painter()
                .rect_filled(close, CornerRadius::same(4), tone::HOVER);
        }
        Icon::Close.paint(
            ui,
            Rect::from_center_size(close.center(), Vec2::splat(16.0)),
            tone::MUTED,
        );
        if clear.clicked() {
            filter.clear();
        }
    }
}

/// With nothing in the library or in Recent: All folders is the start page.
fn start_panel(ui: &mut Ui, frame: &mut Frame<'_>) {
    let accent = frame.accent;
    let available = ui.available_rect_before_wrap();
    let panel = Rect::from_min_max(
        available.min + vec2(24.0, 4.0),
        available.max - vec2(24.0, 24.0),
    );
    ui.painter()
        .rect_filled(panel, CornerRadius::same(6), tone::PANEL);
    ui.scope_builder(UiBuilder::new().max_rect(panel.shrink(32.0)), |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            let content_height = 300.0;
            ui.add_space(((ui.available_height() - content_height) / 2.0).max(0.0));
            ui.set_max_width(460.0);
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
            Icon::Library.paint(ui, icon, tone::MUTED);
            ui.add_space(8.0);
            widgets::label(ui, "Nothing open yet", theme::strong(20.0), tone::TEXT);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Add a folder to browse its images, or open a single image. You can also \
                     drop images or a folder anywhere in this window. Folders you add are kept \
                     here; those you only open show under Recent.",
                )
                .color(tone::MUTED)
                .font(theme::text(theme::BODY)),
            );
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add_space(((ui.available_width() - 290.0) / 2.0).max(0.0));
                if widgets::solid_button(ui, accent, "Add folder…", Icon::AddFolder, true).clicked()
                {
                    frame.actions.push(Action::OpenFolderDialog);
                }
                if widgets::solid_button(ui, accent, "Open image", Icon::OpenImage, false).clicked()
                {
                    frame.actions.push(Action::OpenImageDialog);
                }
            });
            ui.add_space(12.0);
            widgets::label(
                ui,
                "Ctrl+O opens an image · Ctrl+Shift+O adds a folder",
                theme::text(theme::SMALL),
                tone::MUTED,
            );
        });
    });
}

/// The grid, or what stands in for it: the folder being read, why it
/// can't be, or that nothing matches.
fn body(ui: &mut Ui, frame: &mut Frame<'_>, tiles: &Tiles) {
    let accent = frame.accent;
    let Some(listing) = frame.library.current_listing() else {
        let rect = ui.available_rect_before_wrap();
        ui.put(
            Rect::from_center_size(rect.center(), vec2(32.0, 32.0)),
            egui::Spinner::new().size(32.0).color(tone::MUTED),
        );
        return;
    };
    if let Some(error) = &listing.error {
        message(
            ui,
            "Can't read this folder",
            &inspect::capitalized(error),
            accent,
            &[],
        );
        return;
    }
    let home = frame.library.place == Place::Home;
    if tiles.len() == 0 && !home {
        let filter = frame.library.filter.trim().to_owned();
        let filtered = !filter.is_empty() || frame.library.kind != Kind::All;
        if filtered && (tiles.all_images > 0 || !listing.folders.is_empty()) {
            // The filter leaves out images not read yet.
            let reading = frame.library.kind != Kind::All && frame.making.is_some();
            let title = if reading {
                format!("No {} images yet", frame.library.kind.label())
            } else if filter.is_empty() {
                format!("No {} images", frame.library.kind.label())
            } else {
                format!("No names contain “{filter}”")
            };
            let find = format!("Find folders named “{filter}”");
            let mut buttons = vec!["Clear the filter"];
            if !filter.is_empty() {
                buttons.push(&find);
            }
            match message(
                ui,
                &title,
                if reading {
                    "Theia is still reading this folder's images. They show here as they are found."
                } else {
                    "The filter looks at file names in this folder, not in its subfolders."
                },
                accent,
                &buttons,
            ) {
                Some(0) => {
                    frame.library.filter.clear();
                    frame.library.kind = Kind::All;
                }
                // Go to folder, with the name typed in.
                Some(_) => frame.library.go_to.show(&filter, false),
                None => {}
            }
        } else {
            message(
                ui,
                "No images here",
                "This folder has no images Theia can open, and no folders with any.",
                accent,
                &[],
            );
        }
        return;
    }
    grid(ui, frame, tiles);
}

/// A centered message with accent buttons side by side. Returns the
/// button clicked.
fn message(
    ui: &mut Ui,
    title: &str,
    text: &str,
    accent: Accent,
    buttons: &[&str],
) -> Option<usize> {
    let mut clicked = None;
    ui.add_space(96.0);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        widgets::label(ui, title, theme::strong(15.0), tone::TEXT);
        widgets::label(ui, text, theme::text(theme::BODY), tone::MUTED);
        if buttons.is_empty() {
            return;
        }
        const GAP: f32 = 24.0;
        let width: f32 = buttons
            .iter()
            .map(|label| text_width(ui, label, &theme::text(theme::BODY)))
            .sum::<f32>()
            + GAP * (buttons.len() - 1) as f32;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            for (index, label) in buttons.iter().enumerate() {
                if widgets::text_button(ui, accent, label, None).clicked() {
                    clicked = Some(index);
                }
            }
        });
    });
    clicked
}

/// What a tile did this frame.
enum TileAction {
    Open,
    ToggleMark,
    Focus,
    ShowInExplorer,
    /// Remove from library.
    Forget,
    /// Add a visit to the library, from its menu under Recent.
    Keep,
    /// Remove from Recent.
    ForgetRecent,
    /// One of Theia's plugins, or a tool.
    Pick(Target),
    MoveToBin,
}

/// The tiles in a scrolling grid. Only those on screen are drawn.
fn grid(ui: &mut Ui, frame: &mut Frame<'_>, tiles: &Tiles) {
    let home = frame.library.place == Place::Home;
    // Ctrl+wheel sizes the tiles, a size step per notch.
    let zoom = ui.ctx().input(|input| input.zoom_delta());
    let zoom_steps = if zoom != 1.0 && ui.rect_contains_pointer(ui.available_rect_before_wrap()) {
        frame.library.zoom_steps(zoom)
    } else {
        0
    };
    let id = ui
        .id()
        .with(("library grid", place_key(&frame.library.place)));
    let mut action = None;
    widgets::scroll(
        ui,
        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false),
        |ui| {
            Panel::NONE.inner_margin(GRID_MARGIN).show(ui, |ui| {
                let width = frame.library.grid_width;
                if zoom_steps != 0 {
                    let sizes = Sizes::new(width);
                    let step = sizes.step(frame.library.tile_width) as isize + zoom_steps;
                    frame.library.tile_width = sizes.width_at(step);
                }
                let grid = Grid::new(
                    width,
                    frame.library.tile_width,
                    [tiles.recent.len(), tiles.folders.len(), tiles.images.len()],
                    home,
                );
                frame.library.columns = grid.columns;
                let (area, _) = ui.allocate_exact_size(vec2(width, grid.height()), Sense::hover());
                let [recent_top, library_top] = grid.headings();
                if let Some(top) = recent_top {
                    let rect = Rect::from_min_size(area.min + vec2(0.0, top), vec2(width, 32.0));
                    let more = heading(
                        ui,
                        frame.accent,
                        rect,
                        "Recent",
                        "Folders you opened lately, newest first.",
                        true,
                    );
                    if more {
                        frame.library.go_to.show("", false);
                    }
                }
                if let Some(top) = library_top {
                    let rect = Rect::from_min_size(area.min + vec2(0.0, top), vec2(width, 32.0));
                    heading(
                        ui,
                        frame.accent,
                        rect,
                        "Library",
                        "Folders you added. They stay until you remove them.",
                        false,
                    );
                }
                let clip = ui.clip_rect();
                let time = ui.input(|input| input.time);
                let offset = clip.top() - area.top();
                let scrolling = &mut frame.library.scrolling;
                frame.scrolled_fast = scrolling.follow(id, offset, clip.height(), time);
                if frame.scrolled_fast {
                    // To see it stop.
                    ui.ctx().request_repaint_after(Scrolling::OVER);
                }
                // Tiles within a screen of the view get their thumbnails.
                let near = clip.expand2(vec2(0.0, clip.height()));
                if frame.library.reveal_focus {
                    frame.library.reveal_focus = false;
                    if let Some(at) = frame
                        .library
                        .focus
                        .as_deref()
                        .and_then(|focus| tiles.position(focus))
                    {
                        let rect = grid.tile_of(at).translate(area.min.to_vec2());
                        ui.scroll_to_rect(rect.expand(16.0), None);
                    }
                }
                let shown = grid.tiles_between(
                    near.top() - area.top(),
                    near.bottom() - area.top(),
                    tiles.len(),
                );
                let mut wanted = Vec::new();
                for index in shown {
                    let rect = grid.tile_of(index).translate(area.min.to_vec2());
                    let Some(tile) = tiles.get(index) else {
                        continue;
                    };
                    let picture = match &tile {
                        Tile::Folder(folder) => folder.cover.clone(),
                        Tile::Image(image) => Some(image.path.clone()),
                    };
                    let away = (clip.top() - rect.bottom()).max(rect.top() - clip.bottom());
                    wanted.extend(picture.map(|picture| (away.max(0.0), picture)));
                    if !clip.intersects(rect) {
                        continue;
                    }
                    let section = if !home {
                        Section::Inside
                    } else if index < tiles.recent.len() {
                        Section::Recent
                    } else {
                        Section::Library
                    };
                    let done = match &tile {
                        Tile::Folder(folder) => folder_tile(ui, frame, folder, rect, clip, section),
                        Tile::Image(image) => image_tile(ui, frame, image, rect, clip),
                    };
                    if let Some(done) = done {
                        action = Some((tile, done));
                    }
                }
                // Those on screen are made first, then the nearest to it.
                wanted.sort_by(|(a, _), (b, _)| a.total_cmp(b));
                let wanted = wanted.into_iter().map(|(_, picture)| picture);
                frame.thumbs_wanted.extend(wanted);
                if home {
                    let rect = grid.add_tile().translate(area.min.to_vec2());
                    if clip.intersects(rect) && add_folder_tile(ui, rect) {
                        frame.actions.push(Action::OpenFolderDialog);
                    }
                }
            });
        },
    );
    if let Some((tile, done)) = action {
        match done {
            TileAction::Open => open(frame, tiles, &tile),
            TileAction::ToggleMark => {
                frame.session.toggle_mark_of(tile.path());
                frame.library.focus = Some(tile.path().to_owned());
            }
            TileAction::Focus => frame.library.focus = Some(tile.path().to_owned()),
            TileAction::ShowInExplorer => {
                frame
                    .actions
                    .push(Action::ShowInExplorer(vec![tile.path().to_owned()]));
            }
            TileAction::Forget => frame.library.forget(tile.path()),
            TileAction::Keep => frame.library.keep_visit_of(tile.path()),
            TileAction::ForgetRecent => {
                if frame.library.focus.as_deref() == Some(tile.path()) {
                    frame.library.focus = None;
                }
                frame.library.forget_recent(tile.path());
            }
            TileAction::Pick(target) => super::tools::pick(frame, target, tile.path().to_owned()),
            TileAction::MoveToBin => {
                if let Some(at) = tiles.position(tile.path()) {
                    focus_past(frame.library, tiles, at);
                }
                frame
                    .actions
                    .push(Action::MoveToBin(vec![tile.path().to_owned()]));
            }
        }
    }
}

/// A section's heading at All folders: its name, a note after it, and for
/// Recent, "More in Go to folder". Returns whether that was clicked.
fn heading(ui: &mut Ui, accent: Accent, rect: Rect, name: &str, note: &str, more: bool) -> bool {
    let mut clicked = false;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            widgets::label(ui, name, theme::strong(theme::HEADING), tone::TEXT);
            widgets::label(ui, note, theme::text(theme::SMALL), tone::MUTED);
            if more {
                clicked = widgets::text_button(ui, accent, "More in Go to folder", None)
                    .on_hover_text(
                        "Go to folder (Ctrl+P): the last 8 folders opened, and any folder by name",
                    )
                    .clicked();
            }
        });
    });
    clicked
}

fn place_key(place: &Place) -> String {
    match place {
        Place::Home => String::new(),
        Place::Folder(path) => path.display().to_string(),
    }
}

/// A rectangle of `aspect` fitted inside `outer`, centered.
fn fit(outer: Rect, aspect: f32) -> Rect {
    let size = if outer.width() / outer.height() > aspect {
        vec2(outer.height() * aspect, outer.height())
    } else {
        vec2(outer.width(), outer.width() / aspect)
    };
    Rect::from_center_size(outer.center(), size)
}

/// Fill `outer` around `inner`, leaving `inner` for the thumbnail beneath.
fn fill_around(painter: &egui::Painter, outer: Rect, inner: Rect, color: Color32) {
    let inner = inner.intersect(outer);
    for rect in [
        Rect::from_min_max(outer.min, pos2(outer.right(), inner.top())),
        Rect::from_min_max(pos2(outer.left(), inner.bottom()), outer.max),
        Rect::from_min_max(
            pos2(outer.left(), inner.top()),
            pos2(inner.left(), inner.bottom()),
        ),
        Rect::from_min_max(
            pos2(inner.right(), inner.top()),
            pos2(outer.right(), inner.bottom()),
        ),
    ] {
        if rect.width() > 0.0 && rect.height() > 0.0 {
            painter.rect_filled(rect, CornerRadius::ZERO, color);
        }
    }
}

/// Round a rectangle's corners by painting what is around them in `outside`
/// over whatever is beneath, the thumbnail included.
pub(super) fn round_corners(painter: &egui::Painter, rect: Rect, radius: u8, outside: Color32) {
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(3.0, outside),
        StrokeKind::Outside,
    );
}

/// Report the thumbnail of `path` to draw in `rect`, inside `clip`, if its
/// pixels are ready. Returns its rectangle, fitted to its shape.
fn thumbnail(
    ui: &Ui,
    frame: &mut Frame<'_>,
    path: &Path,
    inside: Rect,
    clip: Rect,
) -> Option<Rect> {
    let Some(Thumb::Ready {
        facts,
        drawable: true,
    }) = frame.thumbs.get(path)
    else {
        return None;
    };
    let [width, height] = facts.size;
    let rect = fit(inside, width as f32 / height.max(1) as f32);
    let pixels_per_point = ui.ctx().pixels_per_point();
    let shown = rect.intersect(clip).intersect(inside);
    frame.thumb_draws.push(ThumbDraw {
        path: path.to_owned(),
        rect: physical(rect, pixels_per_point),
        clip: physical(shown, pixels_per_point),
        light: 1.0,
        map: None,
    });
    Some(rect)
}

/// An image's tile: its thumbnail fitted in a 16:9 cell, the format and
/// peak, the mark circle, and its name when shown.
fn image_tile(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    image: &ImageFile,
    rect: Rect,
    clip: Rect,
) -> Option<TileAction> {
    let accent = frame.accent;
    let path = &image.path;
    let id = ui.id().with(("tile", path));
    let response = ui.interact(rect, id, Sense::click());
    // Not `hovered`: the mark circle, on top, takes that from the tile, and
    // without the hover the circle would go and give it back, every frame.
    let hovered = response.contains_pointer() || response.context_menu_opened();
    let letter = frame.session.mark_letter(path);
    let any_marked = frame.session.mark_count() > 0;
    let focused = frame.library.focus.as_deref() == Some(path.as_path());
    let shrink = ui
        .ctx()
        .animate_bool_with_time(id.with("marked"), letter.is_some(), 0.12);
    let cell_fill = theme::mix(tone::PAGE, accent.color, 0.24 * shrink);
    let inner = rect.shrink2(vec2(
        rect.width() * MARKED_INSET * shrink,
        rect.height() * MARKED_INSET * shrink,
    ));
    let painter = ui.painter_at(clip);

    // The cell, around the thumbnail.
    let shown = thumbnail(ui, frame, path, inner, clip);
    match shown {
        Some(image_rect) => {
            fill_around(&painter, rect, inner, cell_fill);
            fill_around(&painter, inner, image_rect, tone::PANEL);
        }
        None => {
            painter.rect_filled(rect, CornerRadius::same(6), cell_fill);
            painter.rect_filled(inner, CornerRadius::same(4), tone::PANEL);
            match frame.thumbs.get(path) {
                Some(Thumb::Failed(error)) => {
                    // Between the pills and the name.
                    let free = Rect::from_min_max(
                        inner.min + vec2(0.0, 36.0),
                        inner.max - vec2(0.0, 32.0),
                    );
                    if failed(ui, &painter, free, "Can't read this file", error) {
                        response
                            .clone()
                            .on_hover_text(format!("Can't read this file: {error}"));
                    }
                }
                _ => {
                    let spinner = Rect::from_center_size(inner.center(), Vec2::splat(24.0));
                    if !frame.scrolled_fast
                        && widgets::still_loading(ui.ctx(), id)
                        && clip.contains_rect(spinner)
                    {
                        ui.put(spinner, egui::Spinner::new().size(24.0).color(tone::MARK));
                    }
                }
            }
        }
    }

    // The mark circle and the format at the top left, the peak at the top
    // right.
    let circle = Rect::from_min_size(inner.min + vec2(8.0, 8.0), Vec2::splat(24.0));
    let show_circle = hovered || any_marked || letter.is_some();
    let mut x = inner.left() + 8.0;
    let mut circle_clicked = false;
    if show_circle {
        let circle_response = ui
            .interact(circle, id.with("mark"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hint = match letter {
            Some(letter) => format!("Image {letter} in the comparison: unmark it (M)"),
            None if frame.session.mark_count() >= crate::compare::MAX_IMAGES => {
                "Up to 8 images can be marked".to_owned()
            }
            None => "Mark for comparing (M)".to_owned(),
        };
        let circle_response = circle_response.on_hover_text(hint);
        circle_clicked = circle_response.clicked();
        if letter.is_none() {
            painter.circle_filled(circle.center(), 12.0, Color32::from_black_alpha(90));
        }
        widgets::paint_mark(&painter, circle.center(), 12.0, letter, accent, tone::TEXT);
        x = circle.right() + 6.0;
    }
    // As the tile narrows, the peak shortens to "HDR", then the format
    // goes.
    let format = [(folder::format_label(path), false)];
    let nits = match frame.thumbs.get(path) {
        Some(Thumb::Ready { facts, .. }) if facts.hdr_file => {
            Some(facts.peak_nits(frame.session.viewing.sdr_white_nits))
        }
        _ => None,
    };
    let room = inner.right() - 8.0 - x;
    let format_width = pill_width(&painter, &format);
    let (show_format, peak) = match nits {
        None => (format_width <= room, None),
        Some(nits) => {
            let full = vec![
                ("HDR".to_owned(), true),
                (format!("{} nits", thousands(nits)), false),
            ];
            let short = vec![("HDR".to_owned(), true)];
            let short_width = pill_width(&painter, &short);
            if format_width + 6.0 + pill_width(&painter, &full) <= room {
                (true, Some(full))
            } else if format_width + 6.0 + short_width <= room {
                (true, Some(short))
            } else {
                (false, (short_width <= room).then_some(short))
            }
        }
    };
    if show_format {
        pill(
            &painter,
            pos2(x, inner.top() + 9.0),
            Align2::LEFT_TOP,
            &format,
        );
    }
    if let (Some(parts), Some(nits)) = (peak, nits) {
        let pill_rect = pill(
            &painter,
            pos2(inner.right() - 8.0, inner.top() + 9.0),
            Align2::RIGHT_TOP,
            &parts,
        );
        if ui.rect_contains_pointer(pill_rect) {
            response
                .clone()
                .on_hover_text(format!("Brightest pixel: {} nits", thousands(nits)));
        }
    }

    // The name, over the bottom of the image.
    let filter = frame.library.filter.trim().to_owned();
    let filtering = !filter.is_empty();
    if hovered || focused || filtering || frame.library.names {
        name_band(ui, &painter, inner, &image.name(), &filter, hovered);
    }

    round_corners(&painter, inner, if shrink > 0.0 { 4 } else { 6 }, cell_fill);
    if shrink > 0.0 {
        round_corners(&painter, rect, 6, tone::PAGE);
    }
    if focused {
        painter.rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(8),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }

    let mut action = None;
    let file = frame.tools;
    // Its rows close it themselves, so a click on a greyed one doesn't.
    let menu = egui::Popup::context_menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    menu.show(|ui| {
        ui.set_width(220.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        if menu_item(ui, accent, "Open", Some("Enter"), false).clicked() {
            action = Some(TileAction::Open);
            ui.close();
        }
        let mark = if letter.is_some() { "Unmark" } else { "Mark" };
        if menu_item(ui, accent, mark, Some("M"), false).clicked() {
            action = Some(TileAction::ToggleMark);
            ui.close();
        }
        menu_separator(ui);
        if menu_item(ui, accent, explorer_label(), None, false).clicked() {
            action = Some(TileAction::ShowInExplorer);
            ui.close();
        }
        if menu_item(ui, accent, "Copy path", None, false).clicked() {
            ui.ctx().copy_text(path.display().to_string());
            ui.close();
        }
        if menu_item(ui, accent, &recycle::label(), Some("Del"), false).clicked() {
            action = Some(TileAction::MoveToBin);
            ui.close();
        }
        // Theia's plugins and the tools, as in the image view's ⋯ menu
        // (since 2026-12-06; the plugins since step 10b).
        for (index, target) in super::tools::targets(file).into_iter().enumerate() {
            if index == 0 || index == crate::builtins::Plugin::ALL.len() {
                menu_separator(ui);
            }
            let name = super::tools::row_name(file, &target);
            if let Some(misfit) = super::tools::misfit(frame, &target, path) {
                greyed_item(ui, &name, &misfit.why);
                continue;
            }
            let item = menu_item(ui, accent, &name, None, false);
            if item.clicked() {
                ui.close();
            }
            // A tool with a problem doesn't run; its tooltip says why.
            let problem = match &target {
                Target::Tool(id) => file.get(id).and_then(|tool| tool.problem.as_ref()),
                Target::Plugin(_) => None,
            };
            if let Some(problem) = problem {
                item.on_hover_text(format!("Can't run: {problem}"));
            } else if item.clicked() {
                action = Some(TileAction::Pick(target));
            }
        }
    });
    if action.is_some() {
        return action;
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let ctrl = ui.input(|input| input.modifiers.command);
    if circle_clicked || (response.clicked() && ctrl) {
        Some(TileAction::ToggleMark)
    } else if response.clicked() {
        Some(TileAction::Open)
    } else if response.secondary_clicked() {
        Some(TileAction::Focus)
    } else {
        None
    }
}

/// A folder's tile: two card edges above a 16:9 cell with its newest
/// capture, and a band with its name and count; at All folders, where it
/// is.
fn folder_tile(
    ui: &mut Ui,
    frame: &mut Frame<'_>,
    folder: &FolderTile,
    rect: Rect,
    clip: Rect,
    section: Section,
) -> Option<TileAction> {
    let home = section != Section::Inside;
    let accent = frame.accent;
    let id = ui.id().with(("tile", &folder.path));
    let cell = Rect::from_min_max(pos2(rect.left(), rect.top() + STACK), rect.max);
    let response = ui.interact(cell, id, Sense::click());
    let focused = frame.library.focus.as_deref() == Some(folder.path.as_path());
    let painter = ui.painter_at(clip);

    let shown = folder
        .cover
        .as_deref()
        .and_then(|cover| thumbnail(ui, frame, cover, cell, clip));
    match shown {
        Some(image_rect) => fill_around(&painter, cell, image_rect, tone::PANEL),
        None => {
            painter.rect_filled(cell, CornerRadius::same(6), tone::PANEL);
            if let Some(error) = &folder.error {
                let free = Rect::from_min_max(
                    cell.min,
                    pos2(cell.right(), cell.bottom() - folder_band_height(home)),
                );
                if failed(ui, &painter, free, "Can't read this folder", error) {
                    response
                        .clone()
                        .on_hover_text(format!("Can't read this folder: {error}"));
                }
            }
        }
    }

    // The band: a folder icon, the name and the count; where it is under
    // them at All folders.
    let band_height = folder_band_height(home);
    let band = Rect::from_min_max(pos2(cell.left(), cell.bottom() - band_height), cell.max);
    painter.rect_filled(band, CornerRadius::ZERO, BAND);
    let line = pos2(band.left() + 12.0, band.top() + 18.0);
    Icon::Folder.paint(
        ui,
        Rect::from_center_size(pos2(line.x + 9.0, line.y), Vec2::splat(18.0)),
        tone::TEXT,
    );
    // The count, while the name keeps 64 points; a folder that is gone has
    // none.
    let room = band.width() - 24.0 - 28.0;
    let count = painter.layout_no_wrap(folder.count(), theme::text(theme::SMALL), tone::MUTED);
    let count_room = count.size().x + 10.0;
    let show_count = folder.error.is_none() && room - count_room >= 64.0;
    let name_room = if show_count { room - count_room } else { room };
    let mut job =
        LayoutJob::simple_singleline(folder.name(), theme::strong(theme::BODY), tone::TEXT);
    job.wrap = TextWrapping::truncate_at_width(name_room.max(20.0));
    let name = painter.layout_job(job);
    painter.galley(
        pos2(line.x + 28.0, line.y - name.size().y / 2.0),
        name,
        tone::TEXT,
    );
    if show_count {
        painter.galley(
            pos2(
                band.right() - 12.0 - count.size().x,
                line.y - count.size().y / 2.0,
            ),
            count,
            tone::MUTED,
        );
    }
    if home {
        let font = theme::text(12.0);
        let width = band.width() - 24.0 - 28.0;
        // Where it is on disk, for every tile on All folders.
        let parent = folder
            .path
            .parent()
            .map(|parent| parent.display().to_string())
            .unwrap_or_default();
        let place = cut_place(ui, &parent, &font, width);
        let mut job = LayoutJob::simple_singleline(place, font, tone::MUTED);
        job.wrap = TextWrapping::truncate_at_width(width);
        let path = painter.layout_job(job);
        painter.galley(pos2(line.x + 28.0, line.y + 9.0), path, tone::MUTED);
    }

    round_corners(&painter, cell, 6, tone::PAGE);
    // The card edges, above the cell only.
    for (inset, top, color) in [
        (16.0, 0.0, Color32::from_rgb(0x1f, 0x1f, 0x1f)),
        (8.0, 5.0, Color32::from_rgb(0x2e, 0x2e, 0x2e)),
    ] {
        let edge = Rect::from_min_max(
            pos2(rect.left() + inset, rect.top() + top),
            pos2(rect.right() - inset, cell.top()),
        );
        painter.rect_filled(
            edge,
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            },
            color,
        );
    }
    if focused {
        painter.rect_stroke(
            cell.expand(2.0),
            CornerRadius::same(8),
            Stroke::new(2.0, accent.color),
            StrokeKind::Outside,
        );
    }

    let mut action = None;
    response.context_menu(|ui| {
        ui.set_width(220.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        if menu_item(ui, accent, "Open", Some("Enter"), false).clicked() {
            action = Some(TileAction::Open);
            ui.close();
        }
        menu_separator(ui);
        if menu_item(ui, accent, explorer_label(), None, false).clicked() {
            action = Some(TileAction::ShowInExplorer);
            ui.close();
        }
        if menu_item(ui, accent, "Copy path", None, false).clicked() {
            ui.ctx().copy_text(folder.path.display().to_string());
            ui.close();
        }
        match section {
            Section::Inside => {}
            Section::Recent => {
                menu_separator(ui);
                // A folder inside a visit keeps the whole visit, as the
                // path row's Add to library does.
                if let Some(visit) = frame.library.visit_of(&folder.path) {
                    let hint = if *visit == folder.path {
                        "Keep it in the library, with its subfolders".to_owned()
                    } else {
                        format!(
                            "Keep {} in the library, with this folder",
                            crate::folder::file_name(visit)
                        )
                    };
                    if menu_item(ui, accent, "Add to library", None, false)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        action = Some(TileAction::Keep);
                        ui.close();
                    }
                }
                if menu_item(ui, accent, "Remove from Recent", None, false)
                    .on_hover_text("Take it off Recent. Its files stay.")
                    .clicked()
                {
                    action = Some(TileAction::ForgetRecent);
                    ui.close();
                }
            }
            Section::Library => {
                menu_separator(ui);
                if menu_item(ui, accent, "Remove from library", None, false)
                    .on_hover_text("Take it off the library. Its files stay.")
                    .clicked()
                {
                    action = Some(TileAction::Forget);
                    ui.close();
                }
            }
        }
    });
    let response = response
        .on_hover_text(folder.path.display().to_string())
        .on_hover_cursor(CursorIcon::PointingHand);
    if action.is_some() {
        action
    } else if response.clicked() {
        Some(TileAction::Open)
    } else if response.secondary_clicked() {
        Some(TileAction::Focus)
    } else {
        None
    }
}

/// Where a folder tile is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    /// In a folder.
    Inside,
    /// All folders' Recent.
    Recent,
    /// All folders' library folders.
    Library,
}

/// "Add folder…": a dashed 16:9 tile after the library's folders.
fn add_folder_tile(ui: &mut Ui, rect: Rect) -> bool {
    let cell = Rect::from_min_max(pos2(rect.left(), rect.top() + STACK), rect.max);
    let response = ui
        .interact(cell, ui.id().with("add folder tile"), Sense::click())
        .on_hover_text("Add a folder to the library (Ctrl+Shift+O)")
        .on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(cell, CornerRadius::same(6), tone::HOVER);
    }
    dashed_outline(painter, cell.shrink(0.5), tone::TRACK);
    let center = cell.center();
    Icon::Add.paint(
        ui,
        Rect::from_center_size(center - vec2(0.0, 26.0), Vec2::splat(24.0)),
        ui.visuals().hyperlink_color,
    );
    painter.text(
        center + vec2(0.0, 4.0),
        Align2::CENTER_CENTER,
        "Add folder…",
        theme::strong(theme::BODY),
        tone::TEXT,
    );
    painter.text(
        center + vec2(0.0, 26.0),
        Align2::CENTER_CENTER,
        "Ctrl+Shift+O",
        theme::text(theme::SMALL),
        tone::MUTED,
    );
    response.clicked()
}

/// A 1 px dashed outline with square corners cut by the 6 px rounding.
fn dashed_outline(painter: &egui::Painter, rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.0, color);
    let r = 6.0;
    let edges = [
        (
            pos2(rect.left() + r, rect.top()),
            pos2(rect.right() - r, rect.top()),
        ),
        (
            pos2(rect.left() + r, rect.bottom()),
            pos2(rect.right() - r, rect.bottom()),
        ),
        (
            pos2(rect.left(), rect.top() + r),
            pos2(rect.left(), rect.bottom() - r),
        ),
        (
            pos2(rect.right(), rect.top() + r),
            pos2(rect.right(), rect.bottom() - r),
        ),
    ];
    for (from, to) in edges {
        painter.extend(egui::Shape::dashed_line(&[from, to], stroke, 4.0, 3.0));
    }
    for (center, start) in [
        (pos2(rect.left() + r, rect.top() + r), 180.0f32),
        (pos2(rect.right() - r, rect.top() + r), 270.0),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
    ] {
        let points: Vec<egui::Pos2> = (0..=6)
            .map(|step| {
                let angle = (start + step as f32 * 15.0).to_radians();
                center + r * vec2(angle.cos(), angle.sin())
            })
            .collect();
        painter.add(egui::Shape::line(points, stroke));
    }
}

/// A folder's band: its name and count, and at All folders where it is.
fn folder_band_height(home: bool) -> f32 {
    if home { 54.0 } else { 36.0 }
}

/// A tile's error: a warning and why, in the error tone, centered in the
/// tile's `free` area. Where it doesn't fit, only the warning, and this
/// returns true so the tile says why when pointed at.
fn failed(ui: &Ui, painter: &egui::Painter, free: Rect, title: &str, error: &str) -> bool {
    let rect = free;
    let text = format!("{title}: {error}");
    let galley = painter.layout(
        text,
        theme::text(theme::SMALL),
        tone::ERROR,
        (rect.width() - 32.0).max(40.0),
    );
    let height = 22.0 + 6.0 + galley.size().y;
    if height + 8.0 > rect.height() {
        Icon::Warning.paint(
            ui,
            Rect::from_center_size(rect.center(), Vec2::splat(22.0)),
            tone::ERROR,
        );
        return true;
    }
    let top = rect.center().y - height / 2.0;
    Icon::Warning.paint(
        ui,
        Rect::from_center_size(pos2(rect.center().x, top + 11.0), Vec2::splat(22.0)),
        tone::ERROR,
    );
    painter.galley(
        pos2(rect.center().x - galley.size().x / 2.0, top + 28.0),
        galley,
        tone::ERROR,
    );
    false
}

/// A 22 px pill at `anchor`: black at 72% and 12 px text, its parts bold
/// or not. Returns its rectangle.
fn pill(
    painter: &egui::Painter,
    anchor: egui::Pos2,
    align: Align2,
    parts: &[(String, bool)],
) -> Rect {
    let galley = painter.layout_job(pill_job(parts));
    let size = vec2(galley.size().x + 16.0, 22.0);
    let rect = align.anchor_size(anchor, size);
    painter.rect_filled(rect, CornerRadius::same(11), PILL);
    painter.galley(
        pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tone::TEXT,
    );
    rect
}

fn pill_width(painter: &egui::Painter, parts: &[(String, bool)]) -> f32 {
    painter.layout_job(pill_job(parts)).size().x + 16.0
}

fn pill_job(parts: &[(String, bool)]) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (index, (text, bold)) in parts.iter().enumerate() {
        let font = if *bold {
            theme::strong(12.0)
        } else {
            theme::text(12.0)
        };
        let text = if index > 0 {
            format!(" {text}")
        } else {
            text.clone()
        };
        job.append(&text, 0.0, TextFormat::simple(font, tone::TEXT));
    }
    job
}

/// Nits with a thousands separator: 1,560.
pub(super) fn thousands(value: f32) -> String {
    let whole = value.max(0.0).round() as u64;
    let digits = whole.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The name over the bottom of an image, black at 85% under it: one line
/// cut in the middle, or around the filter's match, which is bold; the
/// tile under the pointer shows the full name, up to three lines.
fn name_band(ui: &Ui, painter: &egui::Painter, rect: Rect, name: &str, filter: &str, full: bool) {
    let width = rect.width() - 20.0;
    let font = theme::text(SMALL_NAME);
    let range = library::match_range(name, filter);
    let job = if full {
        let mut job = styled(name, range, width);
        job.wrap = TextWrapping {
            max_width: width,
            max_rows: 3,
            break_anywhere: false,
            overflow_character: Some('…'),
        };
        job
    } else {
        let shown = match &range {
            Some(range) => cut_around(ui, name, range.clone(), &font, width),
            None => cut_middle(ui, name, &font, width),
        };
        let range = library::match_range(&shown, filter);
        styled(&shown, range, f32::INFINITY)
    };
    let galley = painter.layout_job(job);
    let height = galley.size().y + 13.0;
    let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - height), rect.max);
    painter.rect_filled(band, CornerRadius::ZERO, BAND);
    painter.galley(
        pos2(band.left() + 10.0, band.top() + 6.0),
        galley,
        tone::TEXT,
    );
}

const SMALL_NAME: f32 = 13.0;

/// A name with its match in semibold.
fn styled(name: &str, range: Option<std::ops::Range<usize>>, width: f32) -> LayoutJob {
    let normal = TextFormat::simple(theme::text(SMALL_NAME), tone::TEXT);
    let bold = TextFormat::simple(theme::strong(SMALL_NAME), tone::TEXT);
    let mut job = LayoutJob::default();
    match range {
        Some(range) => {
            job.append(&name[..range.start], 0.0, normal.clone());
            job.append(&name[range.clone()], 0.0, bold);
            job.append(&name[range.end..], 0.0, normal);
        }
        None => job.append(name, 0.0, normal),
    }
    job.wrap.max_width = width;
    job
}

/// A name cut in the middle to fit `width`, keeping its start and end:
/// "Cyberpunk 2077 Screen…12.18.20.56".
fn cut_middle(ui: &Ui, name: &str, font: &egui::FontId, width: f32) -> String {
    if text_width(ui, name, font) <= width {
        return name.to_owned();
    }
    let chars: Vec<char> = name.chars().collect();
    let fits = |keep: usize| {
        let head = keep.div_ceil(2);
        let tail = keep / 2;
        let text: String = chars[..head]
            .iter()
            .chain(std::iter::once(&'…'))
            .chain(&chars[chars.len() - tail..])
            .collect();
        (text_width(ui, &text, font) <= width).then_some(text)
    };
    // The most characters that fit, by halving.
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(middle).is_some() {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    fits(low).unwrap_or_else(|| "…".to_owned())
}

/// Where a folder is on disk, cut in the middle to fit `width`: its drive
/// and as many of its last folders as fit, with "…" in place of the
/// folders between: "E:\…\ForestBenchmark\Saved".
/// On Linux a path in the home folder starts with "~", which is kept. A
/// last folder too long by itself is left for the line to cut at its end.
fn cut_place(ui: &Ui, place: &str, font: &egui::FontId, width: f32) -> String {
    let place = crate::folder::home_as_tilde(place);
    if text_width(ui, &place, font) <= width {
        return place;
    }
    let separator = std::path::MAIN_SEPARATOR_STR;
    let pieces: Vec<&str> = place.split(separator).collect();
    // A network path's start is its server and share: \\server\share.
    let kept = if place.starts_with(r"\\") { 4 } else { 1 };
    if pieces.len() <= kept + 1 {
        return place;
    }
    let head = format!("{}{separator}…{separator}", pieces[..kept].join(separator));
    let mut tail = pieces[pieces.len() - 1].to_owned();
    for piece in pieces[kept..pieces.len() - 1].iter().rev() {
        let longer = format!("{piece}{separator}{tail}");
        if text_width(ui, &format!("{head}{longer}"), font) > width {
            break;
        }
        tail = longer;
    }
    format!("{head}{tail}")
}

/// A name cut around the filter's match to fit `width`, keeping the match.
fn cut_around(
    ui: &Ui,
    name: &str,
    range: std::ops::Range<usize>,
    font: &egui::FontId,
    width: f32,
) -> String {
    if text_width(ui, name, font) <= width {
        return name.to_owned();
    }
    let before: Vec<char> = name[..range.start].chars().collect();
    let matched = &name[range.clone()];
    let after: Vec<char> = name[range.end..].chars().collect();
    let text = |left: usize, right: usize| {
        let mut text = String::new();
        if left < before.len() {
            text.push('…');
        }
        text.extend(&before[before.len() - left..]);
        text.push_str(matched);
        text.extend(&after[..right]);
        if right < after.len() {
            text.push('…');
        }
        text
    };
    // Grow the context on both sides while it fits.
    let (mut left, mut right) = (0, 0);
    loop {
        let grow_left =
            left < before.len() && text_width(ui, &text(left + 1, right), font) <= width;
        if grow_left {
            left += 1;
        }
        let grow_right =
            right < after.len() && text_width(ui, &text(left, right + 1), font) <= width;
        if grow_right {
            right += 1;
        }
        if !grow_left && !grow_right {
            break;
        }
    }
    text(left, right)
}

fn menu_separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(
        (rect.left() + 8.0)..=(rect.right() - 8.0),
        rect.center().y,
        Stroke::new(1.0, tone::OUTLINE),
    );
}

/// The bar for the marked images, floating at the bottom of a folder of
/// images: Compare, Copy paths, Show in Explorer, Move to Recycle Bin, and
/// the count with ✕.
fn marking_bar(ui: &mut Ui, frame: &mut Frame<'_>, area: Rect) {
    let marks = frame.session.mark_count();
    let has_images = frame
        .library
        .current_listing()
        .is_some_and(|listing| !listing.images.is_empty());
    if marks == 0 || !has_images {
        return;
    }
    let accent = frame.accent;
    let explorer = explorer_label();
    let bin = recycle::label();
    let count = format!("{marks} marked");
    let widths = [
        button_width(ui, "Compare", true),
        button_width(ui, "Copy paths", false),
        button_width(ui, explorer, false),
        button_width(ui, &bin, false),
        1.0 + 8.0,
        text_width(ui, &count, &theme::text(theme::BODY)) + 12.0 + 4.0 + 24.0 + 4.0,
    ];
    let width = widths.iter().sum::<f32>() + 4.0 * (widths.len() - 1) as f32 + 16.0;
    let bar = Rect::from_center_size(
        pos2(area.center().x, area.bottom() - 24.0 - 26.0),
        vec2(width, 52.0),
    );
    let paths: Vec<PathBuf> = frame
        .session
        .marks()
        .into_iter()
        .map(Path::to_owned)
        .collect();
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(bar)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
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
                .inner_margin(Margin::symmetric(8, 0))
                .show(ui, |ui| {
                    ui.set_height(50.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if bar_button(ui, accent, "Compare", Icon::Compare, true)
                        .on_hover_text("Compare the marked images (C)")
                        .clicked()
                    {
                        compare(frame);
                    }
                    if bar_button(ui, accent, "Copy paths", Icon::Copy, false)
                        .on_hover_text("Copy the marked images' paths")
                        .clicked()
                    {
                        let text = paths
                            .iter()
                            .map(|path| path.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.ctx().copy_text(text);
                    }
                    if bar_button(ui, accent, explorer, Icon::OpenFolder, false)
                        .on_hover_text("Show the marked images")
                        .clicked()
                    {
                        frame.actions.push(Action::ShowInExplorer(paths.clone()));
                    }
                    if bar_button(ui, accent, &bin, Icon::Bin, false)
                        .on_hover_text(format!(
                            "Move the marked images to the {}",
                            crate::recycle::bin_name()
                        ))
                        .clicked()
                    {
                        frame.actions.push(Action::MoveToBin(paths.clone()));
                    }
                    widgets::bar_separator(ui);
                    // "2 marked" and ✕ on the page tone.
                    let galley = ui.painter().layout_no_wrap(
                        count.clone(),
                        theme::text(theme::BODY),
                        tone::TEXT,
                    );
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(12.0 + galley.size().x + 4.0 + 24.0 + 4.0, 32.0),
                        Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(16), tone::PAGE);
                    ui.painter().galley(
                        pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0),
                        galley,
                        tone::TEXT,
                    );
                    let close = Rect::from_center_size(
                        pos2(rect.right() - 16.0, rect.center().y),
                        Vec2::splat(24.0),
                    );
                    let clear = ui
                        .interact(close, ui.id().with("unmark all"), Sense::click())
                        .on_hover_text("Unmark all");
                    if clear.hovered() {
                        ui.painter()
                            .circle_filled(close.center(), 12.0, tone::HOVER);
                    }
                    Icon::Close.paint(
                        ui,
                        Rect::from_center_size(close.center(), Vec2::splat(14.0)),
                        tone::TEXT,
                    );
                    if clear.clicked() {
                        frame.session.clear_marks();
                    }
                });
        },
    );
}

fn button_width(ui: &Ui, label: &str, main: bool) -> f32 {
    let font = if main {
        theme::strong(theme::BODY)
    } else {
        theme::text(theme::BODY)
    };
    let padding = if main { 14.0 } else { 12.0 };
    padding + 18.0 + 8.0 + text_width(ui, label, &font) + padding
}

/// A 36 px button on the marking bar: solid accent for Compare, flat for
/// the others.
fn bar_button(ui: &mut Ui, accent: Accent, label: &str, icon: Icon, main: bool) -> Response {
    let width = button_width(ui, label, main);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
    let (fill, color) = match (main, response.hovered()) {
        (true, false) => (accent.color, tone::PAGE),
        (true, true) => (accent.hover, tone::PAGE),
        (false, false) => (Color32::TRANSPARENT, tone::TEXT),
        (false, true) => (tone::OUTLINE, tone::TEXT),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    let padding = if main { 14.0 } else { 12.0 };
    icon.paint(
        ui,
        Rect::from_center_size(
            pos2(rect.left() + padding + 9.0, rect.center().y),
            Vec2::splat(18.0),
        ),
        color,
    );
    let font = if main {
        theme::strong(theme::BODY)
    } else {
        theme::text(theme::BODY)
    };
    ui.painter().text(
        pos2(rect.left() + padding + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        color,
    );
    widgets::focus_ring(ui, response.has_focus(), rect, 4, accent);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_fits_columns_and_starts_images_on_a_new_row() {
        let grid = Grid::new(1392.0, 270.0, [0, 2, 7], false);
        assert_eq!(grid.columns, 5);
        assert!((grid.column - (1392.0 - 48.0) / 5.0).abs() < 1e-3);
        // Folders are taller by their card edges.
        assert_eq!(grid.tile_of(0).height(), STACK + grid.cell);
        assert_eq!(grid.tile_of(1).left(), grid.column + GAP);
        // The first image starts a row of its own.
        let first_image = grid.tile_of(2);
        assert_eq!(first_image.left(), 0.0);
        assert_eq!(first_image.top(), STACK + grid.cell + GAP);
        assert_eq!(first_image.height(), grid.cell);
        let last = grid.tile_of(8);
        assert_eq!(last.bottom(), grid.height());
        // At All folders, Recent's row comes first under its heading, then
        // the library's heading, its folders and the "Add folder…" tile.
        let home = Grid::new(1392.0, 270.0, [3, 2, 0], true);
        let row = STACK + home.cell + GAP;
        assert_eq!(
            home.headings(),
            [Some(0.0), Some(HEADING + row - GAP + SECTION_GAP)]
        );
        assert_eq!(home.tile_of(0).top(), HEADING);
        assert_eq!(home.tile_of(2).left(), 2.0 * (home.column + GAP));
        let library_top = HEADING + row - GAP + SECTION_GAP + HEADING;
        assert_eq!(home.tile_of(3).top(), library_top);
        assert_eq!(home.tile_of(3).left(), 0.0);
        assert_eq!(home.add_tile().left(), 2.0 * (home.column + GAP));
        assert_eq!(home.add_tile().top(), library_top);
        assert_eq!(home.height(), library_top + STACK + home.cell);
        // With nothing in Recent, the library's heading is at the top.
        let empty = Grid::new(1392.0, 270.0, [0, 2, 0], true);
        assert_eq!(empty.headings(), [None, Some(0.0)]);
        assert_eq!(empty.tile_of(0).top(), HEADING);
        // Narrower than one column: still one.
        assert_eq!(Grid::new(100.0, 270.0, [0, 0, 3], false).columns, 1);
    }

    /// The tiles between two heights are found without looking at each, and
    /// are those a look at each finds.
    #[test]
    fn tiles_are_found_by_height() {
        for (tiles, home) in [
            ([0, 0, 200], false),
            ([0, 7, 200], false),
            ([3, 12, 0], true),
        ] {
            let grid = Grid::new(1392.0, 270.0, tiles, home);
            let count = tiles.iter().sum();
            for step in -10..(grid.height() / 37.0) as i32 + 40 {
                let (top, bottom) = (step as f32 * 37.0, step as f32 * 37.0 + 500.0);
                let each: Vec<usize> = (0..count)
                    .filter(|&index| {
                        let tile = grid.tile_of(index);
                        tile.bottom() >= top && tile.top() <= bottom
                    })
                    .collect();
                let found: Vec<usize> = grid.tiles_between(top, bottom, count).collect();
                assert_eq!(found, each, "{tiles:?} from {top}");
            }
        }
    }

    /// Jumping into the middle of a folder, the thumbnails on screen are
    /// asked for before those a screen above it.
    #[test]
    fn thumbnails_on_screen_come_first() {
        use std::collections::HashMap;

        use theia_core::color::Viewing;

        use crate::library::{Library, Listing};
        use crate::session::{Page, Session};

        let folder = PathBuf::from("captures");
        let images: Vec<ImageFile> = (0..500)
            .map(|index| ImageFile {
                path: folder.join(format!("{index}.png")),
                size: 0,
                modified: 0,
            })
            .collect();
        let at = |path: &PathBuf| images.iter().position(|image| image.path == *path);
        let mut library = Library {
            opened: vec![folder.clone()],
            place: Place::Folder(folder.clone()),
            focus: Some(images[250].path.clone()),
            reveal_focus: true,
            ..Library::default()
        };
        library.listing = Some(Listing {
            place: library.place.clone(),
            folders: Vec::new(),
            recent: Vec::new(),
            images: images.clone().into(),
            error: None,
        });
        let mut session = Session::new(Viewing::default());
        session.page = Page::Library;
        let thumbs = HashMap::new();
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut wanted = Vec::new();
        for step in 0..30 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                time: Some(f64::from(step) * 0.1),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut frame = Frame::test(&mut session, &mut library, &thumbs);
                crate::views::show(ui, &mut frame);
                wanted = std::mem::take(&mut frame.thumbs_wanted);
            });
            output.textures_delta.clear();
        }
        let places: Vec<usize> = wanted.iter().filter_map(at).collect();
        // Six rows of five on screen, the focus among them, then a row
        // below or above in turn.
        let on_screen: Vec<usize> = (places[0]..places[0] + 30).collect();
        assert_eq!(places[..30], on_screen);
        assert!(on_screen.contains(&250), "{places:?}");
        let mut next = places[30..40].to_vec();
        next.sort();
        let beside = (places[0] - 5..places[0]).chain(places[0] + 30..places[0] + 35);
        assert_eq!(next, beside.collect::<Vec<_>>());
    }

    /// Flung past, tiles show no spinner and thumbnails not made yet are
    /// left for later. Once the scrolling stops they are wanted, and tiles
    /// still without one after a moment show the spinner.
    #[test]
    fn scrolling_fast_holds_thumbnails_and_spinners() {
        use std::collections::HashMap;

        use theia_core::color::Viewing;

        use crate::library::{Library, Listing};
        use crate::session::{Page, Session};

        let folder = PathBuf::from("captures");
        let images: Vec<ImageFile> = (0..2000)
            .map(|index| ImageFile {
                path: folder.join(format!("{index}.png")),
                size: 0,
                modified: 0,
            })
            .collect();
        let mut library = Library {
            opened: vec![folder.clone()],
            place: Place::Folder(folder),
            ..Library::default()
        };
        library.listing = Some(Listing {
            place: library.place.clone(),
            folders: Vec::new(),
            recent: Vec::new(),
            images: images.into(),
            error: None,
        });
        let mut session = Session::new(Viewing::default());
        session.page = Page::Library;
        let thumbs = HashMap::new();
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut time = 0.0;
        // Frames of 1/64 s, each scrolling by `points`: whether they were
        // scrolled fast in the last, and its spinners.
        let mut run = |frames: usize, points: f32| {
            let mut last = (false, 0);
            for _ in 0..frames {
                time += 1.0 / 64.0;
                let mut events = vec![egui::Event::PointerMoved(pos2(700.0, 500.0))];
                if points != 0.0 {
                    events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, -points),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                    time: Some(time),
                    events,
                    ..egui::RawInput::default()
                };
                let mut fast = false;
                let mut output = ctx.run_ui(input, |ui| {
                    let mut frame = Frame::test(&mut session, &mut library, &thumbs);
                    crate::views::show(ui, &mut frame);
                    fast = frame.scrolled_fast;
                    assert!(!frame.thumbs_wanted.is_empty());
                });
                output.textures_delta.clear();
                let spinner = |shape: &egui::Shape| {
                    let mark = egui::epaint::ColorMode::Solid(tone::MARK);
                    matches!(shape, egui::Shape::Path(path) if path.stroke.color == mark)
                };
                let shapes = output.shapes.iter();
                last = (
                    fast,
                    shapes.filter(|clipped| spinner(&clipped.shape)).count(),
                );
            }
            last
        };
        assert_eq!(run(10, 0.0), (false, 0), "too soon for spinners");
        let (fast, spinners) = run(20, 0.0);
        assert!(!fast && spinners >= 15, "{spinners} spinners");
        // Slowly: those still on screen keep theirs.
        let (fast, spinners) = run(30, 2.0);
        assert!(!fast && spinners >= 15, "{spinners} spinners");
        assert_eq!(run(30, 100.0), (true, 0), "flung past");
        // It stops, and the wait begins again.
        assert_eq!(run(25, 0.0), (false, 0));
        let (fast, spinners) = run(25, 0.0);
        assert!(!fast && spinners >= 15, "{spinners} spinners");
    }

    #[test]
    fn each_size_step_is_a_column_count() {
        // A 1440 px window's grid: 8 columns of the narrowest tiles to 2 of
        // the widest, stretched to 698 px.
        let sizes = Sizes::new(1408.0);
        assert_eq!((sizes.fewest, sizes.most, sizes.count()), (2, 8, 7));
        let widths: Vec<f32> = (0..7).map(|step| sizes.width_at(step)).collect();
        assert!(widths.windows(2).all(|pair| pair[0] < pair[1]));
        assert!((widths[6] - 698.0).abs() < 1.0);
        // Each step's width gives back its step and its column count.
        for (step, &width) in widths.iter().enumerate() {
            assert_eq!(sizes.step(width), step);
            assert_eq!(Grid::new(1408.0, width, [0, 0, 1], false).columns, 8 - step);
        }
        // Past either end, the end.
        assert_eq!(sizes.width_at(-3), widths[0]);
        assert_eq!(sizes.width_at(40), widths[6]);
        // The default is 5 columns here.
        assert_eq!(sizes.columns(library::DEFAULT_TILE_WIDTH), 5);
        // A wider window keeps tiles about the size chosen: 3 columns of
        // 461 px become 4 of 463 px at 1888 px.
        assert_eq!(Sizes::new(1888.0).columns(widths[5]), 4);
        // Too narrow for two of the narrowest: one size, one column.
        let narrow = Sizes::new(300.0);
        assert_eq!(narrow.count(), 1);
        assert_eq!(narrow.width_at(1), 300.0);
    }

    /// Clicking the mark circle marks the image, however many frames the
    /// pointer rests on it first. Taking the tile's hover from egui's
    /// `hovered`, the circle on top took the hover, so went, so gave it
    /// back: the two took turns every frame, and a click could open the
    /// image.
    #[test]
    fn clicking_the_mark_circle_marks_the_image() {
        use std::collections::HashMap;

        use egui::{Event, RawInput};
        use theia_core::color::Viewing;

        use crate::library::{Library, Listing};
        use crate::session::{Page, Session};
        use crate::thumbs::Facts;

        let folder = PathBuf::from(r"D:\Captures\Game");
        let images: Vec<ImageFile> = (0..3)
            .map(|index| ImageFile {
                path: folder.join(format!("{index}.png")),
                size: 0,
                modified: index,
            })
            .collect();
        // 16:9, so each thumbnail fills its tile.
        let facts = Facts {
            size: [512, 288],
            peak: 1.0,
            relative: true,
            hdr_file: false,
        };
        let thumbs: HashMap<PathBuf, Thumb> = images
            .iter()
            .map(|image| {
                let ready = Thumb::Ready {
                    facts,
                    drawable: true,
                };
                (image.path.clone(), ready)
            })
            .collect();

        for resting in 1..=4 {
            let mut library = Library {
                opened: vec![folder.clone()],
                place: Place::Folder(folder.clone()),
                ..Library::default()
            };
            library.listing = Some(Listing {
                place: library.place.clone(),
                folders: Vec::new(),
                recent: Vec::new(),
                images: images.clone().into(),
                error: None,
            });
            let mut session = Session::new(Viewing::default());
            session.page = Page::Library;
            let ctx = egui::Context::default();
            egui_extras::install_image_loaders(&ctx);
            theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
            let mut time = 0.0;
            let mut run = |events: Vec<Event>| {
                time += 0.1;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                    time: Some(time),
                    events,
                    ..RawInput::default()
                };
                let mut draws = Vec::new();
                let mut output = ctx.run_ui(input, |ui| {
                    let mut frame = Frame::test(&mut session, &mut library, &thumbs);
                    crate::views::show(ui, &mut frame);
                    draws = std::mem::take(&mut frame.thumb_draws);
                });
                output.textures_delta.clear();
                draws
            };
            // Icons load in the first frames.
            run(Vec::new());
            let first = run(Vec::new()).swap_remove(0);
            let center = pos2(first.rect.left + 20.0, first.rect.top + 20.0);
            for _ in 0..resting {
                run(vec![Event::PointerMoved(center)]);
            }
            for pressed in [true, false] {
                run(vec![Event::PointerButton {
                    pos: center,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
            assert_eq!(session.page, Page::Library, "resting {resting} frames");
            assert!(
                session.mark_letter(&first.path).is_some(),
                "resting {resting} frames"
            );
        }
    }

    /// The HDR filter leaves out images not read yet, so while Theia reads
    /// them an empty page doesn't claim there are none.
    #[test]
    fn an_hdr_filter_still_reading_says_so() {
        use std::collections::HashMap;

        use theia_core::color::Viewing;

        use crate::library::{Library, Listing};
        use crate::session::{Page, Session};

        let folder = PathBuf::from("captures");
        let mut library = Library {
            opened: vec![folder.clone()],
            place: Place::Folder(folder.clone()),
            kind: Kind::Hdr,
            ..Library::default()
        };
        library.listing = Some(Listing {
            place: library.place.clone(),
            folders: Vec::new(),
            recent: Vec::new(),
            images: vec![ImageFile {
                path: folder.join("shot.png"),
                size: 0,
                modified: 0,
            }]
            .into(),
            error: None,
        });
        let mut session = Session::new(Viewing::default());
        session.page = Page::Library;
        let thumbs = HashMap::new();
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut says = |making: Option<[usize; 2]>, title: &str| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0))),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut frame = Frame::test(&mut session, &mut library, &thumbs);
                frame.making = making;
                crate::views::show(ui, &mut frame);
            });
            output.textures_delta.clear();
            output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == title)
            })
        };
        assert!(says(Some([0, 1]), "No HDR images yet"));
        assert!(says(None, "No HDR images"));
    }

    /// Compare in the library pairs the one marked image with the focused
    /// one, not with the image view's.
    #[test]
    fn comparing_in_the_library_takes_the_focused_image() {
        use std::collections::HashMap;

        use theia_core::color::Viewing;

        use crate::library::{Library, Listing};
        use crate::session::{Page, Session};

        let folder = PathBuf::from(r"D:\Captures\Game");
        let images: Vec<PathBuf> = (0..3)
            .map(|index| folder.join(format!("{index}.png")))
            .collect();
        let mut library = Library {
            opened: vec![folder.clone()],
            place: Place::Folder(folder.clone()),
            focus: Some(images[2].clone()),
            ..Library::default()
        };
        library.listing = Some(Listing {
            place: library.place.clone(),
            folders: Vec::new(),
            recent: Vec::new(),
            images: images
                .iter()
                .map(|path| ImageFile {
                    path: path.clone(),
                    size: 0,
                    modified: 0,
                })
                .collect::<Vec<_>>()
                .into(),
            error: None,
        });
        let mut session = Session::new(Viewing::default());
        // An image from elsewhere, viewed before.
        let elsewhere = PathBuf::from(r"D:\Other\x.png");
        session.view(None, vec![elsewhere], 0);
        session.page = Page::Library;
        session.toggle_mark_of(&images[0]);
        let thumbs = HashMap::new();
        // In Home, Compare in the top bar is faint: there is no image to
        // compare with the marked one, though one was viewed before.
        library.place = Place::Home;
        {
            let frame = Frame::test(&mut session, &mut library, &thumbs);
            let tiles = Tiles::of(&frame);
            assert_eq!(compare_missing(&frame, &tiles), Some(Missing::Image));
        }
        library.place = Place::Folder(folder.clone());
        {
            let frame = Frame::test(&mut session, &mut library, &thumbs);
            let tiles = Tiles::of(&frame);
            assert_eq!(compare_missing(&frame, &tiles), None);
        }
        compare(&mut Frame::test(&mut session, &mut library, &thumbs));
        assert_eq!(session.page, Page::Compare);
        assert_eq!(session.marks(), [images[0].as_path(), images[2].as_path()]);
        // Going back returns to the library, and so does unmarking all.
        session.leave_compare();
        assert_eq!(session.page, Page::Library);
        session.show_compare();
        session.clear_marks();
        assert_eq!(session.page, Page::Library);
    }

    fn folders(prefix: &str, count: usize) -> Vec<FolderTile> {
        (0..count)
            .map(|index| FolderTile {
                path: PathBuf::from(format!("{prefix}{index}")),
                images: 1,
                folders: 0,
                cover: None,
                newest: 0,
                error: None,
            })
            .collect()
    }

    #[test]
    fn rows_step_between_folders_and_images() {
        let tiles = Tiles {
            recent: Vec::new(),
            folders: folders("f", 3),
            images: Rc::new(ImageTiles::new(
                (0..7)
                    .map(|index| ImageFile {
                        path: PathBuf::from(format!("i{index}.png")),
                        size: 0,
                        modified: 0,
                    })
                    .collect(),
            )),
            all_images: 7,
        };
        // Five columns: folders 0 to 2, then images 3 to 7 and 8 to 9.
        assert_eq!(row_step(&tiles, 1, 5, true), 4);
        assert_eq!(row_step(&tiles, 4, 5, true), 9);
        assert_eq!(row_step(&tiles, 7, 5, true), 7);
        assert_eq!(row_step(&tiles, 9, 5, false), 4);
        assert_eq!(row_step(&tiles, 7, 5, false), 2);
        assert_eq!(row_step(&tiles, 1, 5, false), 1);

        // All folders: Recent's row of 3, then 7 library folders.
        let home = Tiles {
            recent: folders("r", 3),
            folders: folders("f", 7),
            images: Rc::default(),
            all_images: 0,
        };
        assert_eq!(
            row_step(&home, 2, 5, true),
            5,
            "into the library's first row"
        );
        assert_eq!(row_step(&home, 7, 5, false), 2, "back to Recent's");
        assert_eq!(row_step(&home, 4, 5, false), 1);
        assert_eq!(row_step(&home, 6, 5, false), 2, "a short row's last");
        assert_eq!(row_step(&home, 4, 5, true), 9);
        assert_eq!(row_step(&home, 9, 5, true), 9);
        assert_eq!(home.position(Path::new("f0")), Some(3));
        assert!(
            matches!(home.get(0), Some(Tile::Folder(folder)) if folder.path == Path::new("r0"))
        );
    }

    /// Where a folder is, cut in the middle by whole folders.
    #[test]
    fn long_places_are_cut_in_the_middle() {
        let ctx = egui::Context::default();
        theme::install(&ctx, Accent::from_rgb([0x00, 0x78, 0xd4]));
        let mut cuts = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            {
                let font = theme::text(12.0);
                let separator = std::path::MAIN_SEPARATOR_STR;
                let long = ["E:", "Unreal Engine", "ForestBenchmark", "Saved"].join(separator);
                let whole = text_width(ui, &long, &font);
                let cut = format!("E:{separator}…{separator}ForestBenchmark{separator}Saved");
                let room = text_width(ui, &cut, &font) + 1.0;
                cuts.push(cut_place(ui, &long, &font, whole + 1.0) == long);
                cuts.push(cut_place(ui, &long, &font, room) == cut);
                // One folder too long by itself stays whole, for the line to cut.
                let one = ["E:", "a-very-long-folder-name"].join(separator);
                cuts.push(cut_place(ui, &one, &font, 20.0) == one);
            }
        });
        output.textures_delta.clear();
        assert_eq!(cuts, [true; 3]);
    }

    #[test]
    fn numbers_get_thousands_separators() {
        assert_eq!(thousands(1560.4), "1,560");
        assert_eq!(thousands(203.0), "203");
        assert_eq!(thousands(10_000.0), "10,000");
        assert_eq!(thousands(1_234_567.0), "1,234,567");
    }
}
