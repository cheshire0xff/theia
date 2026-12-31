//! The library (FR-4.1): the folders added to it, kept between runs, the
//! folders visited, in it or not, and the place being browsed, either All
//! folders or a folder, with how its tiles are sorted, filtered and sized.
//! A folder opened from outside the library is a visit: it shows under
//! Recent and isn't kept. Go to folder's index, recent folders and
//! matching are here too, away from the UI. See docs/design/README.md,
//! Library, Recent and Visits, and Go to Folder.

use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use crate::folder::{self, natural_order};
use crate::thumbs::nanos;

/// The most images a folder has for all of them to be read ahead.
const READ_AHEAD: usize = 1000;
/// How often the HDR and SDR filters take in what was read meanwhile, in a
/// folder of more than [`READ_AHEAD`] images: going through them all takes
/// longer than a frame has.
const FILTERED_EVERY: Duration = Duration::from_millis(500);
/// How long thumbnails are missing before a tile shows its spinner and a big
/// folder its progress bar. Scrolling past, neither would do more than
/// flash.
pub const LOADING_SHOWS_AFTER: Duration = Duration::from_millis(300);

/// Where the library is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    /// All folders: Recent and the library's folders.
    Home,
    /// A folder: a library folder or one inside it, or a visit.
    Folder(PathBuf),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sort {
    NameUp,
    NameDown,
    Newest,
    Oldest,
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::NameUp, Self::NameDown, Self::Newest, Self::Oldest];

    pub fn label(self) -> &'static str {
        match self {
            Self::NameUp => "Name A–Z",
            Self::NameDown => "Name Z–A",
            Self::Newest => "Newest first",
            Self::Oldest => "Oldest first",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::NameUp => "name",
            Self::NameDown => "name-down",
            Self::Newest => "newest",
            Self::Oldest => "oldest",
        }
    }

    /// Order two items by name, or by when they were captured, newest
    /// meaning the latest modification time.
    fn order(self, a: (&str, u64), b: (&str, u64)) -> Ordering {
        match self {
            Self::NameUp => natural_order(a.0, b.0),
            Self::NameDown => natural_order(b.0, a.0),
            Self::Newest => b.1.cmp(&a.1).then_with(|| natural_order(a.0, b.0)),
            Self::Oldest => a.1.cmp(&b.1).then_with(|| natural_order(a.0, b.0)),
        }
    }
}

/// All, HDR or SDR: HDR keeps images brighter than SDR white somewhere.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    All,
    Hdr,
    Sdr,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::All, Self::Hdr, Self::Sdr];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Hdr => "HDR",
            Self::Sdr => "SDR",
        }
    }
}

/// An image in a folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImageFile {
    pub path: PathBuf,
    pub size: u64,
    /// Nanoseconds since 1970: when it was captured, as far as the library
    /// knows.
    pub modified: u64,
}

impl ImageFile {
    /// The name the library shows: the file name without its extension.
    pub fn name(&self) -> String {
        stem(&self.path)
    }
}

/// A folder's tile: what it holds and its cover.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FolderTile {
    pub path: PathBuf,
    pub images: usize,
    /// Subfolders with images.
    pub folders: usize,
    /// Its newest capture, its own or a subfolder's.
    pub cover: Option<PathBuf>,
    pub newest: u64,
    /// For an opened folder that is gone, why it can't be read.
    pub error: Option<String>,
}

impl FolderTile {
    pub fn name(&self) -> String {
        folder::file_name(&self.path)
    }

    /// "312 images", "5 folders", or both.
    pub fn count(&self) -> String {
        let plural = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        match (self.images, self.folders) {
            (0, 0) => "Empty".to_owned(),
            (images, 0) => plural(images, "image", "images"),
            (0, folders) => plural(folders, "folder", "folders"),
            (images, folders) => format!(
                "{} · {}",
                plural(folders, "folder", "folders"),
                plural(images, "image", "images")
            ),
        }
    }
}

/// What a place holds, as read from disk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Listing {
    pub place: Place,
    /// Subfolders with images, or at All folders, the library's folders.
    pub folders: Vec<FolderTile>,
    /// At All folders, the recent folders that aren't the library's own,
    /// newest first. Those that can't be read are left out.
    pub recent: Vec<FolderTile>,
    /// Shared, so that the tiles' order can be kept while it is the same.
    pub images: Arc<Vec<ImageFile>>,
    /// Why the folder couldn't be read.
    pub error: Option<String>,
}

impl Listing {
    /// Read a place: a folder's subfolders and images, or at All folders,
    /// each library folder's summary and the first `RECENT_SHOWN` of the
    /// `recent` folders that can be read. A folder deleted since doesn't
    /// take a place; it stays in the list, in case its drive comes back.
    pub fn read(place: &Place, opened: &[PathBuf], recent: &[PathBuf]) -> Self {
        match place {
            Place::Home => Self {
                recent: recent
                    .iter()
                    .filter_map(|folder| summarize(folder, 1).ok())
                    .take(RECENT_SHOWN)
                    .collect(),
                place: place.clone(),
                folders: opened
                    .iter()
                    .map(|root| {
                        summarize(root, 2).unwrap_or_else(|error| FolderTile {
                            path: root.clone(),
                            images: 0,
                            folders: 0,
                            cover: None,
                            newest: 0,
                            error: Some(error.to_string()),
                        })
                    })
                    .collect(),
                images: Arc::default(),
                error: None,
            },
            Place::Folder(path) => match read_folder(path, LinkedFolders::Shown) {
                Ok((folders, images)) => Self {
                    place: place.clone(),
                    folders: folders
                        .iter()
                        .filter_map(|folder| summarize(folder, 1).ok())
                        .filter(|tile| tile.images > 0 || tile.folders > 0)
                        .collect(),
                    recent: Vec::new(),
                    images: Arc::new(images),
                    error: None,
                },
                Err(error) => Self {
                    place: place.clone(),
                    folders: Vec::new(),
                    recent: Vec::new(),
                    images: Arc::default(),
                    error: Some(error.to_string()),
                },
            },
        }
    }
}

/// Whether reading a folder lists the links to folders in it, and
/// Windows' junctions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkedFolders {
    /// For the library's tiles, which look only a level or two down.
    Shown,
    /// For Go to folder's index, which looks at any depth: a link back to
    /// a folder above would lead it round in circles.
    Skipped,
}

/// A folder's visible subfolders and its supported images. A link counts
/// as what it leads to, with the size and time of the image there, as its
/// thumbnail has; one that leads nowhere is left out.
fn read_folder(
    path: &Path,
    linked_folders: LinkedFolders,
) -> io::Result<(Vec<PathBuf>, Vec<ImageFile>)> {
    let mut folders = Vec::new();
    let mut images = Vec::new();
    for entry in fs::read_dir(path)? {
        let Ok(entry) = entry else { continue };
        // The entry's own metadata: a link's isn't what it leads to.
        let Ok(mut metadata) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        let linked = metadata.is_symlink();
        if linked {
            let Ok(target) = fs::metadata(&path) else {
                continue;
            };
            metadata = target;
        }
        if metadata.is_dir() {
            let skipped = linked && linked_folders == LinkedFolders::Skipped;
            if !skipped && !is_hidden(&path) {
                folders.push(path);
            }
        } else if metadata.is_file() && folder::is_supported(&path) {
            images.push(ImageFile {
                size: metadata.len(),
                modified: metadata.modified().map(nanos).unwrap_or(0),
                path,
            });
        }
    }
    Ok((folders, images))
}

/// Folders a person doesn't browse: dot folders and Windows' own.
fn is_hidden(path: &Path) -> bool {
    let name = folder::file_name(path);
    name.starts_with('.')
        || name.eq_ignore_ascii_case("$RECYCLE.BIN")
        || name.eq_ignore_ascii_case("System Volume Information")
}

/// A folder's tile, looking `depth` levels into subfolders for theirs.
fn summarize(path: &Path, depth: u32) -> io::Result<FolderTile> {
    let (folders, images) = read_folder(path, LinkedFolders::Shown)?;
    let newest_image = images.iter().max_by_key(|image| image.modified);
    let mut tile = FolderTile {
        path: path.to_owned(),
        images: images.len(),
        folders: 0,
        cover: newest_image.map(|image| image.path.clone()),
        newest: newest_image.map_or(0, |image| image.modified),
        error: None,
    };
    if depth > 0 {
        for folder in folders {
            let Ok(sub) = summarize(&folder, depth - 1) else {
                continue;
            };
            if sub.images == 0 && sub.folders == 0 {
                continue;
            }
            tile.folders += 1;
            if sub.cover.is_some() && sub.newest >= tile.newest {
                tile.newest = sub.newest;
                tile.cover = sub.cover;
            }
        }
    }
    Ok(tile)
}

/// A file name without its extension.
pub fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder::file_name(path))
}

/// The size slider's ends, in points: from as many columns as fit tiles of
/// the first to as few as fit tiles of the second. Tiles stretch to fill
/// the row, so they end up wider.
pub const TILE_WIDTHS: std::ops::RangeInclusive<f32> = 160.0..=480.0;
/// The widest a tile is stretched to: about twice the widest end, since
/// one more column would fit otherwise.
pub const MAX_TILE_WIDTH: f32 = 2.0 * *TILE_WIDTHS.end();
/// Five columns in a 1440 px window.
pub const DEFAULT_TILE_WIDTH: f32 = 270.0;
/// Ctrl+wheel's zoom for one notch of the wheel, as a natural log: egui
/// turns a notch into 40 points of scrolling and zooms by e^(points / 200).
const ZOOM_NOTCH: f32 = 0.2;

/// A folder's images as the tiles show them: sorted and filtered.
#[derive(Debug, Default)]
pub struct ImageTiles {
    files: Vec<ImageFile>,
    /// Where each is, made when first asked for.
    places: OnceCell<HashMap<PathBuf, usize>>,
}

impl ImageTiles {
    pub fn new(files: Vec<ImageFile>) -> Self {
        Self {
            files,
            places: OnceCell::new(),
        }
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        let places = self.places.get_or_init(|| {
            let files = self.files.iter().enumerate();
            files.map(|(at, file)| (file.path.clone(), at)).collect()
        });
        places.get(path).copied()
    }
}

impl std::ops::Deref for ImageTiles {
    type Target = [ImageFile];

    fn deref(&self) -> &[ImageFile] {
        &self.files
    }
}

/// What is known of the images' brightness: a number that changes whenever
/// a thumbnail is made or forgotten, and SDR white. While both are the
/// same, so are the HDR filter's images and the HDR count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Known {
    pub version: u64,
    pub sdr_white_nits: f32,
}

/// The tiles of the last frame. Sorting tens of thousands of images takes
/// longer than a frame has, so it is done again only when something it
/// depends on changes.
#[derive(Default)]
pub struct Kept {
    sorted: Option<Sorted>,
    filtered: Option<Filtered>,
    hdr_count: Option<HdrCount>,
}

struct Sorted {
    of: Arc<Vec<ImageFile>>,
    sort: Sort,
    filter: String,
    tiles: Rc<ImageTiles>,
}

struct Filtered {
    of: Rc<ImageTiles>,
    kind: Kind,
    known: Known,
    tiles: Rc<ImageTiles>,
}

struct HdrCount {
    of: Arc<Vec<ImageFile>>,
    known: Known,
    count: Option<usize>,
}

/// What is left of [`Library::read_ahead`]. Kept between frames and
/// followed thumbnail by thumbnail: a folder can have tens of thousands of
/// images, too many to go through each frame.
#[derive(Default)]
pub struct ReadAhead {
    /// The listing it is of, and whether it is read whole.
    of: Option<(Arc<Vec<ImageFile>>, bool)>,
    missing: HashSet<PathBuf>,
    total: usize,
    /// The version of what is known that the filters go by, and since when.
    shown: Option<(u64, Instant)>,
}

impl ReadAhead {
    /// Follow the library. When what it reads ahead has changed, returns
    /// what of it isn't `known`, in order, for the loader.
    pub fn follow(
        &mut self,
        library: &Library,
        known: impl Fn(&Path) -> bool,
    ) -> Option<Vec<PathBuf>> {
        let listing = library.current_listing();
        let whole = library.reads_whole();
        let same = match (&self.of, listing) {
            (Some((images, was_whole)), Some(listing)) => {
                Arc::ptr_eq(images, &listing.images) && *was_whole == whole
            }
            (None, None) => true,
            _ => false,
        };
        if same {
            return None;
        }
        self.of = listing.map(|listing| (listing.images.clone(), whole));
        // A folder's cover can be one of the images too.
        let mut seen = HashSet::new();
        let ahead = library.read_ahead().filter(|path| seen.insert(*path));
        let mut total = 0;
        let missing: Vec<PathBuf> = ahead
            .inspect(|_| total += 1)
            .filter(|path| !known(path))
            .cloned()
            .collect();
        self.total = total;
        self.missing = missing.iter().cloned().collect();
        Some(missing)
    }

    /// The thumbnail of `path` is known now.
    pub fn read(&mut self, path: &Path) {
        self.missing.remove(path);
    }

    /// A thumbnail was forgotten or has to be made again: go through them
    /// all at the next [`Self::follow`].
    pub fn again(&mut self) {
        self.of = None;
        self.missing.clear();
        self.total = 0;
    }

    /// Done and in all, while some are missing.
    pub fn progress(&self) -> Option<[usize; 2]> {
        let missing = self.missing.len();
        (missing > 0).then_some([self.total - missing, self.total])
    }

    /// The version of what is known for the filters to go by: `version`
    /// itself, but while a big folder is read, a new one only every
    /// [`FILTERED_EVERY`].
    pub fn version(&mut self, version: u64, now: Instant) -> u64 {
        let reading = self.total > READ_AHEAD && !self.missing.is_empty();
        match self.shown {
            Some((shown, _)) if shown == version => shown,
            Some((shown, since)) if reading && now - since < FILTERED_EVERY => shown,
            _ => {
                self.shown = Some((version, now));
                version
            }
        }
    }
}

/// Whether the grid is scrolled so fast that thumbnails can't be made in
/// time to be seen: by more than a screen a second.
#[derive(Clone, Debug, Default)]
pub struct Scrolling {
    /// The grid, how far down it was and when, in egui's seconds.
    from: Option<(egui::Id, f32, f64)>,
    fast: bool,
}

impl Scrolling {
    /// The time its speed is taken over: a frame alone says little, as a
    /// turn of the wheel moves the grid in steps.
    pub const OVER: Duration = Duration::from_millis(100);

    /// The grid is at `offset` now, on a screen `height` high. Another
    /// `grid`, such as another folder's, begins at rest.
    pub fn follow(&mut self, grid: egui::Id, offset: f32, height: f32, time: f64) -> bool {
        match self.from {
            Some((of, from, since)) if of == grid => {
                let took = time - since;
                if took >= Self::OVER.as_secs_f64() {
                    self.fast = f64::from((offset - from).abs()) > f64::from(height) * took;
                    self.from = Some((grid, offset, time));
                }
            }
            _ => {
                self.fast = false;
                self.from = Some((grid, offset, time));
            }
        }
        self.fast
    }
}

/// The thumbnails on or near the screen, and when a big folder's progress
/// bar shows for them. Each row scrolled to starts its count again, so it
/// waits until they have stayed the same for [`LOADING_SHOWS_AFTER`].
#[derive(Default)]
pub struct Near {
    pub paths: Vec<PathBuf>,
    /// Since when these have been the ones, with some missing.
    since: Option<Instant>,
}

impl Near {
    /// The ones of this frame. Their order, nearest first, can change
    /// without any coming or going.
    pub fn follow(&mut self, paths: Vec<PathBuf>) {
        let same = self.paths == paths
            || self.paths.iter().collect::<HashSet<_>>() == paths.iter().collect();
        if !same {
            self.since = None;
        }
        self.paths = paths;
    }

    /// Whether some are `missing` at `now`. Returns when the bar will show,
    /// if it doesn't yet: a frame has to be drawn then.
    pub fn wait(&mut self, missing: bool, now: Instant) -> Option<Instant> {
        if !missing {
            self.since = None;
            return None;
        }
        let shows = *self.since.get_or_insert(now) + LOADING_SHOWS_AFTER;
        (shows > now).then_some(shows)
    }

    /// Whether the wait is over.
    pub fn shows(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|since| now >= since + LOADING_SHOWS_AFTER)
    }
}

pub struct Library {
    /// The library's folders, most recent first: the folders added to it.
    pub opened: Vec<PathBuf>,
    /// Visits: folders opened from outside the library, most recent
    /// first. Each is the top of its path row, as a library folder is.
    pub visits: Vec<PathBuf>,
    /// The folder just added from its visit, while it is the place, so the
    /// path row says it is in the library now.
    pub just_added: Option<PathBuf>,
    pub place: Place,
    /// The place's contents, once read.
    pub listing: Option<Listing>,
    pub sort: Sort,
    /// Filter by name, this folder only.
    pub filter: String,
    pub kind: Kind,
    /// Names on every tile.
    pub names: bool,
    /// The tile width chosen. The grid takes the column count whose
    /// stretched tiles come closest, so resizing the window keeps the size.
    pub tile_width: f32,
    /// Whether the image view's strip is open, and Compare's. They are those
    /// views', and here because the library's file is what Theia keeps
    /// between runs.
    pub strip_open: bool,
    pub compare_strip_open: bool,
    /// Ctrl+wheel's zoom not yet taken as a size step, as a natural log.
    pub zoom: f32,
    /// The tile in the focus ring: the image last viewed, or where the
    /// arrows moved it.
    pub focus: Option<PathBuf>,
    /// Scroll the focus ring into view next frame.
    pub reveal_focus: bool,
    /// The image view's image when the library last looked, so the focus
    /// ring can follow it.
    pub seen: Option<PathBuf>,
    /// The grid's columns in the last frame, for ↑ and ↓.
    pub columns: usize,
    /// The grid's width in the last frame, for the size slider drawn
    /// before it.
    pub grid_width: f32,
    /// The folders visited, at any depth, in the library or not, most
    /// recent first.
    pub recent: Vec<PathBuf>,
    /// Every folder with images under the library's folders, and the
    /// recent ones outside it, once read.
    pub index: Option<FolderIndex>,
    pub go_to: GoTo,
    pub kept: RefCell<Kept>,
    pub scrolling: Scrolling,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            opened: Vec::new(),
            visits: Vec::new(),
            just_added: None,
            place: Place::Home,
            listing: None,
            sort: Sort::NameUp,
            filter: String::new(),
            kind: Kind::All,
            names: false,
            tile_width: DEFAULT_TILE_WIDTH,
            strip_open: true,
            compare_strip_open: true,
            zoom: 0.0,
            focus: None,
            reveal_focus: false,
            seen: None,
            columns: 1,
            grid_width: 0.0,
            recent: Vec::new(),
            index: None,
            go_to: GoTo::default(),
            kept: RefCell::default(),
            scrolling: Scrolling::default(),
        }
    }
}

impl Library {
    /// The listing of the current place, if it has been read.
    pub fn current_listing(&self) -> Option<&Listing> {
        self.listing
            .as_ref()
            .filter(|listing| listing.place == self.place)
    }

    /// The images of the place to read before they come near the screen:
    /// all of them, then its folders' covers. The HDR count and the HDR and
    /// SDR filters need to know every image. A folder of more than
    /// [`READ_AHEAD`] images goes without the count, and is read only while
    /// a filter asks: reading it takes minutes, and its thumbnails would
    /// push the rest out of the cache.
    pub fn read_ahead(&self) -> impl Iterator<Item = &PathBuf> {
        let listing = self.current_listing();
        let images = listing
            .map(|listing| &listing.images[..])
            .filter(|_| self.reads_whole())
            .unwrap_or_default();
        let folders = listing.map_or(&[][..], |listing| &listing.folders);
        images
            .iter()
            .map(|image| &image.path)
            .chain(folders.iter().filter_map(|folder| folder.cover.as_ref()))
    }

    /// Whether every image of the place is read, not only those near the
    /// screen.
    pub fn reads_whole(&self) -> bool {
        self.kind != Kind::All
            || self
                .current_listing()
                .is_none_or(|listing| listing.images.len() <= READ_AHEAD)
    }

    /// Thumbnails done and in all, while some are still being made, in a
    /// place not read whole: its folders' covers and those `near` the
    /// screen. `known` says which are done. [`ReadAhead`] counts for a
    /// place read whole.
    pub fn making(&self, near: &[PathBuf], known: impl Fn(&Path) -> bool) -> Option<[usize; 2]> {
        // A folder's cover can be in both.
        let needed: HashSet<&PathBuf> = self.read_ahead().chain(near).collect();
        let done = needed.iter().filter(|path| known(path)).count();
        (done < needed.len()).then_some([done, needed.len()])
    }

    /// The library folder a path is in, the innermost if several.
    pub fn root_of(&self, path: &Path) -> Option<&PathBuf> {
        self.opened
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
    }

    /// The visit a path is in, outside the library, the innermost if
    /// several.
    pub fn visit_of(&self, path: &Path) -> Option<&PathBuf> {
        if self.root_of(path).is_some() {
            return None;
        }
        self.visits
            .iter()
            .filter(|visit| path.starts_with(visit))
            .max_by_key(|visit| visit.components().count())
    }

    /// The top of a folder's path row: its library folder, or its visit.
    pub fn top_of(&self, path: &Path) -> Option<&PathBuf> {
        self.root_of(path).or_else(|| self.visit_of(path))
    }

    /// Add a folder to the library (Add folder…) and go there.
    pub fn open_folder(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.keep(&path);
        self.go(Place::Folder(path));
    }

    /// Keep a folder in the library, with its subfolders, unless it is in a
    /// library folder already: that one moves to the front instead. Library
    /// folders inside it, and visits, are taken in.
    pub fn keep(&mut self, path: &Path) {
        let root = self
            .root_of(path)
            .cloned()
            .unwrap_or_else(|| path.to_owned());
        self.opened.retain(|opened| !opened.starts_with(&root));
        self.opened.insert(0, root.clone());
        self.visits.retain(|visit| !visit.starts_with(&root));
    }

    /// Keep the visit the place is in: Add to library in its path row.
    pub fn keep_visit(&mut self) {
        if let Place::Folder(path) = self.place.clone() {
            self.keep_visit_of(&path);
        }
    }

    /// Keep the visit a folder is in, the whole visit, as its path row's
    /// Add to library does: Add to library in a folder's menu under
    /// Recent. The path row then says it is in the library, while the
    /// place is in it.
    pub fn keep_visit_of(&mut self, path: &Path) {
        if let Some(visit) = self.visit_of(path).cloned() {
            self.keep(&visit);
            self.just_added = Some(visit);
        }
    }

    /// A visit around a library folder, opened from outside: its path row
    /// starts there, and Up from the library folder goes into it.
    fn visit_around(&self, root: &Path) -> Option<&PathBuf> {
        self.visits
            .iter()
            .filter(|visit| root.starts_with(visit) && root != visit.as_path())
            .max_by_key(|visit| visit.components().count())
    }

    /// Where a folder's path row starts: the visit around its library
    /// folder, if there is one, or else its top.
    fn row_top(&self, path: &Path) -> Option<&PathBuf> {
        self.root_of(path)
            .and_then(|root| self.visit_around(root))
            .or_else(|| self.top_of(path))
    }

    /// Open a folder from outside, such as Explorer, a drop or Ctrl+O's
    /// image: a folder in the library becomes the place, its library folder
    /// moving to the front; any other is visited, not kept.
    pub fn visit(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        if let Some(root) = self.root_of(&path).cloned() {
            self.opened.retain(|opened| *opened != root);
            self.opened.insert(0, root);
        } else {
            // In a visit already, it keeps that visit's top.
            let top = self
                .visit_of(&path)
                .cloned()
                .unwrap_or_else(|| path.clone());
            self.visits.retain(|visit| *visit != top);
            self.visits.insert(0, top);
            self.visits.truncate(RECENT_KEPT);
        }
        self.go(Place::Folder(path));
    }

    /// Browse a place. The filter belongs to the folder it was typed in. A
    /// folder becomes the most recent visit.
    pub fn go(&mut self, place: Place) {
        if place != self.place {
            self.filter.clear();
            if let Place::Folder(path) = &place {
                self.recent.retain(|visited| visited != path);
                self.recent.insert(0, path.clone());
                self.recent.truncate(RECENT_KEPT);
            }
            self.place = place;
            if let Some(added) = &self.just_added
                && !matches!(&self.place, Place::Folder(path) if path.starts_with(added))
            {
                self.just_added = None;
            }
            self.tidy();
        }
    }

    /// Up one folder: to the parent within its library folder or visit, or
    /// from the top to All folders.
    pub fn go_up(&mut self) {
        let Place::Folder(path) = &self.place else {
            return;
        };
        let up = match (self.row_top(path), path.parent()) {
            (Some(top), Some(parent)) if path != top => Place::Folder(parent.to_owned()),
            _ => Place::Home,
        };
        self.go(up);
    }

    /// Take a folder off the library. Its files stay, and so do the visits.
    pub fn forget(&mut self, root: &Path) {
        self.opened.retain(|opened| opened != root);
        self.tidy();
        if let Place::Folder(path) = &self.place
            && path.starts_with(root)
            && self.top_of(path).is_none()
        {
            self.go(Place::Home);
        }
    }

    /// Take a folder off Recent. Its files stay.
    pub fn forget_recent(&mut self, path: &Path) {
        self.recent.retain(|visited| visited != path);
        self.tidy();
    }

    /// Drop what nothing reaches any more: recent folders outside the
    /// library and its visits, and visits with nothing left in Recent,
    /// unless the place is in them.
    fn tidy(&mut self) {
        let place = match &self.place {
            Place::Folder(path) => Some(path.clone()),
            Place::Home => None,
        };
        let recent = &self.recent;
        self.visits.retain(|visit| {
            place.as_ref().is_some_and(|place| place.starts_with(visit))
                || recent.iter().any(|visited| visited.starts_with(visit))
        });
        let (opened, visits) = (&self.opened, &self.visits);
        self.recent.retain(|visited| {
            opened
                .iter()
                .chain(visits)
                .any(|top| visited.starts_with(top))
        });
    }

    /// The recent folders outside the library: the visits and the folders
    /// in them, newest first.
    pub fn visited_outside(&self) -> Vec<PathBuf> {
        self.recent
            .iter()
            .filter(|visited| self.root_of(visited).is_none())
            .cloned()
            .collect()
    }

    /// The folders All folders' Recent picks from: the folders visited
    /// last, in the library or not, without the library's own folders,
    /// which show under Library. The listing shows the first
    /// `RECENT_SHOWN` it can read.
    pub fn recent_at_home(&self) -> Vec<PathBuf> {
        self.recent
            .iter()
            .filter(|visited| !self.opened.contains(visited))
            .cloned()
            .collect()
    }

    /// Whether a folder is a recent one outside the library.
    pub fn is_visited_outside(&self, path: &Path) -> bool {
        self.root_of(path).is_none() && self.recent.iter().any(|visited| visited == path)
    }

    /// The path from the top, a library folder or a visit, to the place:
    /// each folder's name and path, the top first, with its label when
    /// another library folder has the same name.
    pub fn trail(&self) -> Vec<(String, PathBuf)> {
        let Place::Folder(path) = &self.place else {
            return Vec::new();
        };
        let Some(top) = self.row_top(path) else {
            return vec![(folder::file_name(path), path.clone())];
        };
        let label = if self.opened.contains(top) {
            root_label(&self.opened, top)
        } else {
            folder::file_name(top)
        };
        let mut trail = vec![(label, top.clone())];
        let mut at = top.clone();
        if let Ok(inside) = path.strip_prefix(top) {
            for part in inside.components() {
                at.push(part);
                trail.push((part.as_os_str().to_string_lossy().into_owned(), at.clone()));
            }
        }
        trail
    }

    /// The folder tiles in order: at All folders, most recently opened
    /// first; elsewhere sorted, and filtered by name.
    pub fn folder_tiles(&self) -> Vec<&FolderTile> {
        let Some(listing) = self.current_listing() else {
            return Vec::new();
        };
        let mut tiles: Vec<&FolderTile> = listing
            .folders
            .iter()
            .filter(|tile| self.place == Place::Home || matches(&tile.name(), &self.filter))
            .collect();
        if self.place != Place::Home {
            tiles.sort_by(|a, b| {
                self.sort
                    .order((&a.name(), a.newest), (&b.name(), b.newest))
            });
        }
        tiles
    }

    /// The image tiles in order: sorted, and filtered by name and kind.
    /// `is_hdr` says whether an image is brighter than SDR white, once
    /// known; the HDR and SDR filters leave out images not yet known.
    pub fn image_tiles(
        &self,
        known: Known,
        is_hdr: impl Fn(&Path) -> Option<bool>,
    ) -> Rc<ImageTiles> {
        let Some(listing) = self.current_listing() else {
            return Rc::default();
        };
        let kept = &mut *self.kept.borrow_mut();
        let sorted = match &kept.sorted {
            Some(sorted)
                if Arc::ptr_eq(&sorted.of, &listing.images)
                    && sorted.sort == self.sort
                    && sorted.filter == self.filter =>
            {
                sorted.tiles.clone()
            }
            _ => {
                let tiles = Rc::new(ImageTiles::new(self.sorted(&listing.images)));
                kept.sorted = Some(Sorted {
                    of: listing.images.clone(),
                    sort: self.sort,
                    filter: self.filter.clone(),
                    tiles: tiles.clone(),
                });
                tiles
            }
        };
        let wanted = match self.kind {
            Kind::All => return sorted,
            Kind::Hdr => Some(true),
            Kind::Sdr => Some(false),
        };
        if let Some(filtered) = &kept.filtered
            && Rc::ptr_eq(&filtered.of, &sorted)
            && (filtered.kind, filtered.known) == (self.kind, known)
        {
            return filtered.tiles.clone();
        }
        let files = sorted.iter().filter(|image| is_hdr(&image.path) == wanted);
        let tiles = Rc::new(ImageTiles::new(files.cloned().collect()));
        kept.filtered = Some(Filtered {
            of: sorted,
            kind: self.kind,
            known,
            tiles: tiles.clone(),
        });
        tiles
    }

    /// The images whose names match the filter, sorted.
    fn sorted(&self, images: &[ImageFile]) -> Vec<ImageFile> {
        let mut named: Vec<(String, &ImageFile)> = images
            .iter()
            .filter(|image| matches(&image.name(), &self.filter))
            .map(|image| (folder::file_name(&image.path), image))
            .collect();
        named.sort_by(|(a_name, a), (b_name, b)| {
            self.sort.order((a_name, a.modified), (b_name, b.modified))
        });
        named.into_iter().map(|(_, image)| image.clone()).collect()
    }

    /// How many of the place's images are brighter than SDR white, once
    /// `is_hdr` knows them all. A folder of more than [`READ_AHEAD`] images
    /// goes without.
    pub fn hdr_count(&self, known: Known, is_hdr: impl Fn(&Path) -> Option<bool>) -> Option<usize> {
        let images = &self.current_listing()?.images;
        if images.len() > READ_AHEAD {
            return None;
        }
        let kept = &mut *self.kept.borrow_mut();
        if let Some(count) = &kept.hdr_count
            && Arc::ptr_eq(&count.of, images)
            && count.known == known
        {
            return count.count;
        }
        let count = images.iter().try_fold(0, |count, image| {
            is_hdr(&image.path).map(|hdr| count + usize::from(hdr))
        });
        kept.hdr_count = Some(HdrCount {
            of: images.clone(),
            known,
            count,
        });
        count
    }

    /// Size steps for Ctrl+wheel's zoom this frame, bigger tiles positive:
    /// one per notch of the wheel, which egui spreads over a few frames. A
    /// step is taken halfway through its notch.
    pub fn zoom_steps(&mut self, factor: f32) -> isize {
        self.zoom += factor.ln();
        let steps = (self.zoom / ZOOM_NOTCH).round();
        self.zoom -= steps * ZOOM_NOTCH;
        steps as isize
    }

    /// The library as saved between runs.
    pub fn to_text(&self) -> String {
        let mut text = String::from(
            "# Theia's library: its folders, the folders opened from outside it, and those visited, most recent first, and how it was left.\n",
        );
        for folder in &self.opened {
            text.push_str(&format!("folder={}\n", folder.display()));
        }
        for folder in &self.visits {
            text.push_str(&format!("visit={}\n", folder.display()));
        }
        for folder in &self.recent {
            text.push_str(&format!("recent={}\n", folder.display()));
        }
        if let Place::Folder(path) = &self.place {
            text.push_str(&format!("place={}\n", path.display()));
        }
        text.push_str(&format!("sort={}\n", self.sort.key()));
        text.push_str(&format!(
            "names={}\n",
            if self.names { "on" } else { "off" }
        ));
        text.push_str(&format!("size={:.0}\n", self.tile_width));
        for (key, open) in [
            ("strip", self.strip_open),
            ("compare_strip", self.compare_strip_open),
        ] {
            let kept = if open { "open" } else { "folded" };
            text.push_str(&format!("{key}={kept}\n"));
        }
        text
    }

    /// The library saved by [`Self::to_text`]. Lines it doesn't know are
    /// skipped, and a place or recent folder outside the library and its
    /// visits is dropped.
    pub fn from_text(text: &str) -> Self {
        let mut library = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "folder" if !value.is_empty() => library.opened.push(PathBuf::from(value)),
                "visit" if !value.is_empty() && library.visits.len() < RECENT_KEPT => {
                    library.visits.push(PathBuf::from(value));
                }
                "recent" if !value.is_empty() && library.recent.len() < RECENT_KEPT => {
                    library.recent.push(PathBuf::from(value));
                }
                "place" if !value.is_empty() => library.place = Place::Folder(PathBuf::from(value)),
                "sort" => {
                    if let Some(sort) = Sort::ALL.into_iter().find(|sort| sort.key() == value) {
                        library.sort = sort;
                    }
                }
                "names" => library.names = value == "on",
                "strip" => library.strip_open = value != "folded",
                "compare_strip" => library.compare_strip_open = value != "folded",
                "size" => {
                    if let Ok(width) = value.parse::<f32>() {
                        library.tile_width = width.clamp(*TILE_WIDTHS.start(), MAX_TILE_WIDTH);
                    }
                }
                _ => {}
            }
        }
        if let Place::Folder(path) = &library.place
            && library.top_of(path).is_none()
        {
            library.place = Place::Home;
        }
        library.tidy();
        library
    }

    /// Read the saved library, or start empty.
    pub fn load(file: &Path) -> Self {
        match fs::read_to_string(file) {
            Ok(text) => Self::from_text(&text),
            Err(_) => Self::default(),
        }
    }
}

/// The visits kept, for the recent rows and to break ties.
const RECENT_KEPT: usize = 50;
/// The recent rows Go to folder shows with nothing typed.
pub const RECENT_SHOWN: usize = 8;
/// Folders this deep aren't indexed: a guard against a loop the link
/// checks miss.
const INDEX_DEPTH: usize = 64;

/// Every folder with images, at any depth, under the library's folders,
/// for Go to folder, and the recent folders outside the library, each by
/// itself. The library's folders are in it even when empty or gone.
/// Hidden folders are skipped, and so are links and junctions to folders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderIndex {
    /// The opened folders it was read for.
    pub opened: Vec<PathBuf>,
    /// Each folder's tile, with its cover from any depth.
    pub folders: Vec<FolderTile>,
}

impl FolderIndex {
    pub fn read(opened: &[PathBuf], visited: &[PathBuf]) -> Self {
        let mut folders = Vec::new();
        for root in opened {
            let tile = index_folder(root, 0, &mut folders).unwrap_or_else(|error| FolderTile {
                path: root.clone(),
                images: 0,
                folders: 0,
                cover: None,
                newest: 0,
                error: Some(error.to_string()),
            });
            folders.push(tile);
        }
        // A visit's subfolders aren't searched: it might be a whole drive.
        folders.extend(
            visited
                .iter()
                .filter_map(|folder| summarize(folder, 1).ok()),
        );
        Self {
            opened: opened.to_vec(),
            folders,
        }
    }
}

/// A folder's tile, adding it and every folder with images under it to
/// `index`, subfolders first.
fn index_folder(path: &Path, depth: usize, index: &mut Vec<FolderTile>) -> io::Result<FolderTile> {
    let (folders, images) = read_folder(path, LinkedFolders::Skipped)?;
    let newest_image = images.iter().max_by_key(|image| image.modified);
    let mut tile = FolderTile {
        path: path.to_owned(),
        images: images.len(),
        folders: 0,
        cover: newest_image.map(|image| image.path.clone()),
        newest: newest_image.map_or(0, |image| image.modified),
        error: None,
    };
    if depth >= INDEX_DEPTH {
        return Ok(tile);
    }
    for folder in folders {
        let Ok(sub) = index_folder(&folder, depth + 1, index) else {
            continue;
        };
        if sub.images == 0 && sub.folders == 0 {
            continue;
        }
        tile.folders += 1;
        if sub.cover.is_some() && sub.newest >= tile.newest {
            tile.newest = sub.newest;
            tile.cover = sub.cover.clone();
        }
        index.push(sub);
    }
    Ok(tile)
}

/// Go to folder while it is open. See docs/design/README.md, Go to Folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoTo {
    pub open: bool,
    pub query: String,
    /// The row picked by the arrows or the pointer.
    pub selected: usize,
    /// Opened by Ctrl+P: the field shows the focus ring.
    pub by_key: bool,
    /// Why the folder chosen couldn't be opened.
    pub error: Option<String>,
    /// Scroll the row picked into view.
    pub reveal: bool,
    /// Read the index again; the app takes it.
    pub reindex: bool,
}

impl GoTo {
    /// Open it with `query` typed in.
    pub fn show(&mut self, query: &str, by_key: bool) {
        *self = Self {
            open: true,
            query: query.to_owned(),
            by_key,
            reindex: true,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        let reindex = self.reindex;
        *self = Self {
            reindex,
            ..Self::default()
        };
    }

    /// Whether the app should read the index again, once.
    pub fn take_reindex(&mut self) -> bool {
        std::mem::take(&mut self.reindex)
    }
}

/// A row of Go to folder's list.
#[derive(Clone, Debug, PartialEq)]
pub struct GoToRow {
    pub path: PathBuf,
    /// Its name, or "Open folder".
    pub name: String,
    /// Where in the name the words typed are, as byte ranges.
    pub name_hits: Vec<Range<usize>>,
    /// Where it is: its library folder and any folders between, or for a
    /// library folder or a visit, its parent on disk.
    pub place: String,
    pub place_hits: Vec<Range<usize>>,
    /// "88 images", "Current folder", or what opening it does.
    pub count: String,
    pub cover: Option<PathBuf>,
    /// A pasted folder the index doesn't have, opened as a visit.
    pub opens: bool,
}

/// What Go to folder lists for the text typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GoToList {
    /// "Recent", or "All folders" before anything was visited, with
    /// nothing typed.
    pub heading: Option<&'static str>,
    pub rows: Vec<GoToRow>,
    /// The folders it looks through.
    pub folders: usize,
}

/// A folder each word typed matched.
struct Found<'a> {
    points: u32,
    /// Its place among the recent visits, `usize::MAX` if not visited.
    rank: usize,
    name: String,
    tile: &'a FolderTile,
    /// The bytes of its name and place matched.
    in_name: Vec<usize>,
    in_place: Vec<usize>,
}

/// A match's points: the whole name, then a match at the name's start, at
/// a word's start, inside a word, spread out, and in the path only.
const WHOLE_NAME: u32 = 100;
const NAME_START: u32 = 60;
const WORD_START: u32 = 50;
const INSIDE_WORD: u32 = 40;
const SPREAD_OUT: u32 = 20;
const IN_PATH: u32 = 10;

impl Library {
    /// Go to folder's list for `query`: the recent folders with nothing
    /// typed, the one folder of a pasted path, or every folder each word
    /// matches, best first.
    pub fn go_to_list(&self, query: &str) -> GoToList {
        let folders: Vec<&FolderTile> = self
            .index
            .iter()
            .flat_map(|index| &index.folders)
            .filter(|tile| {
                self.root_of(&tile.path).is_some() || self.is_visited_outside(&tile.path)
            })
            .collect();
        let mut list = GoToList {
            folders: folders.len(),
            ..GoToList::default()
        };
        let current = match &self.place {
            Place::Folder(path) => Some(path.as_path()),
            Place::Home => None,
        };
        let typed = query.trim();
        if let Some(path) = pasted_path(typed) {
            let known = folders.iter().find(|tile| same_path(&tile.path, &path));
            list.rows.push(match known {
                Some(tile) => self.go_to_row(tile, current, &[], &[]),
                None => GoToRow {
                    name: "Open folder".to_owned(),
                    name_hits: Vec::new(),
                    place: path.display().to_string(),
                    place_hits: Vec::new(),
                    count: if self.root_of(&path).is_none() {
                        "Shows it under Recent".to_owned()
                    } else {
                        String::new()
                    },
                    cover: None,
                    opens: true,
                    path,
                },
            });
            return list;
        }
        if typed.is_empty() {
            let by_path: HashMap<&Path, &FolderTile> = folders
                .iter()
                .map(|tile| (tile.path.as_path(), *tile))
                .collect();
            list.rows = self
                .recent
                .iter()
                .filter(|visited| Some(visited.as_path()) != current)
                .filter_map(|visited| by_path.get(visited.as_path()))
                .take(RECENT_SHOWN)
                .map(|tile| self.go_to_row(tile, current, &[], &[]))
                .collect();
            if list.rows.is_empty() {
                // Nothing visited yet: the library's folders.
                list.rows = self
                    .opened
                    .iter()
                    .filter_map(|root| by_path.get(root.as_path()))
                    .map(|tile| self.go_to_row(tile, current, &[], &[]))
                    .collect();
                list.heading = (!list.rows.is_empty()).then_some("All folders");
            } else {
                list.heading = Some("Recent");
            }
            return list;
        }
        let terms: Vec<Vec<char>> = typed
            .split_whitespace()
            .map(|term| fold(term).chars)
            .collect();
        let joined: Vec<char> = fold(&terms_text(typed)).chars;
        let recent: HashMap<&Path, usize> = self
            .recent
            .iter()
            .enumerate()
            .map(|(rank, path)| (path.as_path(), rank))
            .collect();
        let mut found: Vec<Found<'_>> = folders
            .iter()
            .filter_map(|tile| {
                let name = tile.name();
                let place = self.place_of(&tile.path);
                let folded_name = fold(&name);
                let folded_place = fold(&place);
                let mut points = 0;
                let mut in_name = Vec::new();
                let mut in_place = Vec::new();
                for term in &terms {
                    if let Some((score, hits)) = find(&folded_name.chars, term) {
                        points += score;
                        in_name.extend(hits.into_iter().map(|hit| folded_name.at[hit].clone()));
                    } else {
                        // A visit is found by its name only.
                        self.root_of(&tile.path)?;
                        let (_, hits) = find(&folded_place.chars, term)?;
                        points += IN_PATH;
                        in_place.extend(hits.into_iter().map(|hit| folded_place.at[hit].clone()));
                    }
                }
                if folded_name.chars == joined {
                    points += WHOLE_NAME;
                }
                let rank = recent
                    .get(tile.path.as_path())
                    .copied()
                    .unwrap_or(usize::MAX);
                Some(Found {
                    points,
                    rank,
                    name,
                    tile,
                    in_name: in_name.into_iter().flatten().collect(),
                    in_place: in_place.into_iter().flatten().collect(),
                })
            })
            .collect();
        found.sort_by(|a, b| {
            b.points
                .cmp(&a.points)
                .then(a.rank.cmp(&b.rank))
                .then_with(|| natural_order(&a.name, &b.name))
                .then_with(|| a.tile.path.cmp(&b.tile.path))
        });
        list.rows = found
            .into_iter()
            .map(|found| self.go_to_row(found.tile, current, &found.in_name, &found.in_place))
            .collect();
        list
    }

    /// A folder's row, with the bytes of its name and place to show in
    /// bold.
    fn go_to_row(
        &self,
        tile: &FolderTile,
        current: Option<&Path>,
        in_name: &[usize],
        in_place: &[usize],
    ) -> GoToRow {
        GoToRow {
            path: tile.path.clone(),
            name: tile.name(),
            name_hits: byte_runs(in_name),
            place: self.place_of(&tile.path),
            place_hits: byte_runs(in_place),
            count: if current == Some(tile.path.as_path()) {
                "Current folder".to_owned()
            } else if tile.error.is_some() {
                "Can't be read".to_owned()
            } else {
                tile.count()
            },
            cover: tile.cover.clone(),
            opens: false,
        }
    }

    /// Where a folder is, as Go to folder shows it: a library folder's or a
    /// visit's parent on disk, or for one inside the library, its library
    /// folder's label and the folders between, "NVIDIA (D:) › Cyberpunk
    /// 2077". All folders' tiles show the parent on disk instead.
    fn place_of(&self, path: &Path) -> String {
        match self.root_of(path) {
            Some(root) if root != path => {
                let mut parts = vec![root_label(&self.opened, root)];
                if let Some(between) = path
                    .strip_prefix(root)
                    .ok()
                    .and_then(|inside| inside.parent())
                {
                    parts.extend(
                        between
                            .components()
                            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
                    );
                }
                parts.join(" › ")
            }
            _ => path
                .parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default(),
        }
    }

    /// Go to a row's folder: one in the library becomes the place; one
    /// outside it is visited, showing under Recent. Fails when there is no
    /// folder there.
    pub fn go_to_folder(&mut self, row: &GoToRow) -> Result<(), String> {
        if row.opens || self.root_of(&row.path).is_none() {
            if !row.path.is_dir() {
                return Err(format!("There is no folder at “{}”.", row.path.display()));
            }
            self.visit(&row.path);
        } else {
            self.go(Place::Folder(row.path.clone()));
        }
        self.focus = None;
        Ok(())
    }
}

/// An opened folder's name, and when another opened folder has the same
/// name, the nearest part of its path where the two differ: "NVIDIA (D:)"
/// and "NVIDIA (Old PC)".
pub fn root_label(opened: &[PathBuf], root: &Path) -> String {
    let name = folder::file_name(root);
    match folder::told_apart(opened, root) {
        Some(part) => format!("{name} ({part})"),
        None => name,
    }
}

/// Whether two paths are the same folder: case ignored on Windows, and
/// either slash.
fn same_path(a: &Path, b: &Path) -> bool {
    let text = |path: &Path| {
        let text = path.to_string_lossy();
        if cfg!(windows) {
            text.replace('/', "\\").to_lowercase()
        } else {
            text.into_owned()
        }
    };
    text(a) == text(b)
}

/// The folder typed, when the text is a path: on Windows it starts with a
/// drive or `\\`, elsewhere with `/`. Quotes around it, as Explorer's Copy
/// as path adds, and separators at its end are dropped.
pub fn pasted_path(typed: &str) -> Option<PathBuf> {
    let typed = typed.trim();
    let typed = typed
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(typed)
        .trim();
    let bytes = typed.as_bytes();
    // "D:" alone or before a separator: "D:shots" would be relative to the
    // drive's current folder, so it is a search.
    let drive = cfg!(windows)
        && bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes
            .get(2)
            .is_none_or(|&next| next == b'\\' || next == b'/');
    let share = cfg!(windows) && (typed.starts_with(r"\\") || typed.starts_with("//"));
    let rooted = !cfg!(windows) && typed.starts_with('/');
    if !(drive || share || rooted) {
        return None;
    }
    let trimmed = typed.trim_end_matches(['\\', '/']);
    // A drive keeps its separator: "D:" alone is the drive's current folder.
    let path = if drive && trimmed.len() == 2 {
        format!("{trimmed}{}", std::path::MAIN_SEPARATOR)
    } else if trimmed.is_empty() {
        typed.to_owned()
    } else {
        trimmed.to_owned()
    };
    Some(PathBuf::from(path))
}

/// The words typed joined by single spaces.
fn terms_text(typed: &str) -> String {
    typed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text for matching: each character lower case and without its accent,
/// with the bytes it came from.
struct Folded {
    chars: Vec<char>,
    at: Vec<Range<usize>>,
}

fn fold(text: &str) -> Folded {
    let mut folded = Folded {
        chars: Vec::with_capacity(text.len()),
        at: Vec::with_capacity(text.len()),
    };
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        // A combining accent goes with the letter before it.
        if ('\u{300}'..='\u{36f}').contains(&c) {
            if let Some(last) = folded.at.last_mut() {
                last.end = end;
            }
            continue;
        }
        folded.chars.push(fold_char(c));
        folded.at.push(at..end);
    }
    folded
}

/// The base letters of U+00C0 to U+017F, lower case: Latin-1's and Latin
/// Extended-A's accented letters, Polish ł included. Letters without a
/// base, such as æ, stay.
static BASE_LETTERS: LazyLock<Vec<char>> = LazyLock::new(|| {
    concat!(
        "aaaaaaæceeeeiiiidnooooo×ouuuuyþß",
        "aaaaaaæceeeeiiiidnooooo÷ouuuuyþy",
        "aaaaaaccccccccdd",
        "ddeeeeeeeeeegggg",
        "gggghhhhiiiiiiii",
        "iiĳĳjjkkĸlllllll",
        "lllnnnnnnnŋŋoooo",
        "ooœœrrrrrrssssss",
        "ssttttttuuuuuuuu",
        "uuuuwwyyyzzzzzzs",
    )
    .chars()
    .collect()
});

fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match (lower as usize).checked_sub(0xc0) {
        Some(at) if at < BASE_LETTERS.len() => BASE_LETTERS[at],
        _ => lower,
    }
}

/// Where a word typed is in folded text: its points and the characters it
/// covers. A run of letters counts more than letters spread out, and a run
/// at a word's start more than one inside a word.
fn find(text: &[char], term: &[char]) -> Option<(u32, Vec<usize>)> {
    if term.is_empty() {
        return Some((0, Vec::new()));
    }
    let mut best: Option<(u32, usize)> = None;
    if term.len() <= text.len() {
        for at in 0..=text.len() - term.len() {
            if text[at..at + term.len()] != *term {
                continue;
            }
            let points = if at == 0 {
                NAME_START
            } else if !text[at - 1].is_alphanumeric() {
                WORD_START
            } else {
                INSIDE_WORD
            };
            if best.is_none_or(|(most, _)| points > most) {
                best = Some((points, at));
            }
            if points == NAME_START {
                break;
            }
        }
    }
    if let Some((points, at)) = best {
        return Some((points, (at..at + term.len()).collect()));
    }
    let mut hits = Vec::with_capacity(term.len());
    let mut from = 0;
    for &letter in term {
        let at = from + text[from..].iter().position(|&each| each == letter)?;
        hits.push(at);
        from = at + 1;
    }
    Some((SPREAD_OUT, hits))
}

/// Bytes as sorted runs, for the parts to show in bold.
fn byte_runs(bytes: &[usize]) -> Vec<Range<usize>> {
    let mut sorted = bytes.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut runs: Vec<Range<usize>> = Vec::new();
    for byte in sorted {
        match runs.last_mut() {
            Some(run) if run.end == byte => run.end = byte + 1,
            _ => runs.push(byte..byte + 1),
        }
    }
    runs
}

/// Whether a name contains the filter, case ignored.
pub fn matches(name: &str, filter: &str) -> bool {
    let filter = filter.trim();
    filter.is_empty() || name.to_lowercase().contains(&filter.to_lowercase())
}

/// Where the filter is found in a name, as a byte range of the name.
pub fn match_range(name: &str, filter: &str) -> Option<std::ops::Range<usize>> {
    let filter = filter.trim();
    if filter.is_empty() {
        return None;
    }
    // Lowercasing can change byte lengths; search char by char.
    let lower_filter: Vec<char> = filter.chars().flat_map(char::to_lowercase).collect();
    for (start, _) in name.char_indices() {
        let mut matched = 0;
        for (at, c) in name[start..].char_indices() {
            let lower: Vec<char> = c.to_lowercase().collect();
            if lower_filter.len() < matched + lower.len()
                || lower_filter[matched..matched + lower.len()] != lower[..]
            {
                break;
            }
            matched += lower.len();
            if matched == lower_filter.len() {
                return Some(start..start + at + c.len_utf8());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder tree in the temporary folder, removed afterwards.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str, files: &[&str]) -> Self {
            let root =
                std::env::temp_dir().join(format!("theia-library-{name}-{}", std::process::id()));
            fs::remove_dir_all(&root).ok();
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                if !file.ends_with('/') {
                    fs::write(&path, b"").unwrap();
                }
            }
            Self(root)
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn a_folder_of_folders_lists_its_games() {
        let tree = Tree::new(
            "games",
            &[
                "NVIDIA/Cyberpunk 2077/a.jxr",
                "NVIDIA/Cyberpunk 2077/b.jxr",
                "NVIDIA/Forza Horizon 5/c.png",
                "NVIDIA/Empty/",
                "NVIDIA/.thumbs/d.png",
                "NVIDIA/notes.txt",
            ],
        );
        let nvidia = tree.0.join("NVIDIA");
        let listing = Listing::read(&Place::Folder(nvidia.clone()), &[], &[]);
        assert!(listing.images.is_empty());
        let names: Vec<String> = listing.folders.iter().map(FolderTile::name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(sorted, ["Cyberpunk 2077", "Forza Horizon 5"]);
        let cyberpunk = listing
            .folders
            .iter()
            .find(|tile| tile.name() == "Cyberpunk 2077")
            .unwrap();
        assert_eq!(cyberpunk.count(), "2 images");
        assert!(cyberpunk.cover.is_some());

        // At All folders, NVIDIA counts its games and takes a cover from one.
        let home = Listing::read(
            &Place::Home,
            &[nvidia.clone(), tree.0.join("gone")],
            &[nvidia.join("Forza Horizon 5"), tree.0.join("gone too")],
        );
        assert_eq!(home.folders[0].count(), "2 folders");
        assert!(home.folders[0].cover.is_some());
        assert!(home.folders[1].error.is_some());
        // Recent leaves out a folder that is gone.
        let recent: Vec<String> = home.recent.iter().map(FolderTile::name).collect();
        assert_eq!(recent, ["Forza Horizon 5"]);
        // Nor does it take one of Recent's places.
        let mut many: Vec<PathBuf> = (0..RECENT_SHOWN)
            .map(|n| tree.0.join(format!("gone {n}")))
            .collect();
        many.push(nvidia.join("Forza Horizon 5"));
        let home = Listing::read(&Place::Home, &[], &many);
        assert_eq!(home.recent.len(), 1);
    }

    #[test]
    fn opening_inside_an_opened_folder_keeps_one_entry() {
        let mut library = Library::default();
        let nvidia = std::path::absolute("NVIDIA").unwrap();
        library.open_folder(&nvidia);
        library.open_folder(&std::path::absolute("Converted").unwrap());
        library.open_folder(&nvidia.join("Cyberpunk 2077"));
        assert_eq!(library.opened.len(), 2);
        assert_eq!(library.opened[0], nvidia);
        assert_eq!(library.place, Place::Folder(nvidia.join("Cyberpunk 2077")));
        let trail: Vec<String> = library.trail().into_iter().map(|(name, _)| name).collect();
        assert_eq!(trail, ["NVIDIA", "Cyberpunk 2077"]);

        library.filter = "forza".to_owned();
        library.go_up();
        assert_eq!(library.place, Place::Folder(nvidia.clone()));
        assert!(
            library.filter.is_empty(),
            "the filter stays with its folder"
        );
        library.go_up();
        assert_eq!(library.place, Place::Home);

        library.go(Place::Folder(nvidia.join("Cyberpunk 2077")));
        library.forget(&nvidia);
        assert_eq!(library.place, Place::Home);
        assert_eq!(library.opened.len(), 1);
    }

    #[test]
    fn opening_around_an_opened_folder_takes_it_in() {
        let mut library = Library::default();
        let nvidia = std::path::absolute("NVIDIA").unwrap();
        let cyberpunk = nvidia.join("Cyberpunk 2077");
        let converted = std::path::absolute("Converted").unwrap();
        // As opening one of its images does.
        library.open_folder(&cyberpunk);
        library.open_folder(&converted);
        library.open_folder(&nvidia);
        assert_eq!(library.opened, [nvidia.clone(), converted]);

        library.go(Place::Folder(cyberpunk));
        let trail: Vec<String> = library.trail().into_iter().map(|(name, _)| name).collect();
        assert_eq!(trail, ["NVIDIA", "Cyberpunk 2077"]);
        library.go_up();
        assert_eq!(library.place, Place::Folder(nvidia));
    }

    #[test]
    fn sorting_and_filtering() {
        let mut library = Library::default();
        let image = |name: &str, modified: u64| ImageFile {
            path: PathBuf::from(name),
            size: 1,
            modified,
        };
        library.place = Place::Folder(PathBuf::from("."));
        library.listing = Some(Listing {
            place: library.place.clone(),
            folders: Vec::new(),
            recent: Vec::new(),
            images: Arc::new(vec![
                image("shot 10.jxr", 3),
                image("shot 9.jxr", 1),
                image("Forza 2.avif", 2),
            ]),
            error: None,
        });
        // What is known changes each time.
        let version = std::cell::Cell::new(0);
        let names = |library: &Library, is_hdr: &dyn Fn(&Path) -> Option<bool>| {
            version.set(version.get() + 1);
            let known = Known {
                version: version.get(),
                sdr_white_nits: 203.0,
            };
            library
                .image_tiles(known, is_hdr)
                .iter()
                .map(|image| image.name())
                .collect::<Vec<_>>()
        };
        let all = |_: &Path| None;
        assert_eq!(names(&library, &all), ["Forza 2", "shot 9", "shot 10"]);
        library.sort = Sort::Newest;
        assert_eq!(names(&library, &all), ["shot 10", "Forza 2", "shot 9"]);
        library.sort = Sort::NameDown;
        assert_eq!(names(&library, &all), ["shot 10", "shot 9", "Forza 2"]);
        library.filter = "SHOT".to_owned();
        assert_eq!(names(&library, &all), ["shot 10", "shot 9"]);
        library.filter.clear();
        library.kind = Kind::Hdr;
        let hdr = |path: &Path| Some(path.to_string_lossy().contains("shot"));
        assert_eq!(names(&library, &hdr), ["shot 10", "shot 9"]);
        library.kind = Kind::Sdr;
        assert_eq!(names(&library, &hdr), ["Forza 2"]);
        assert!(names(&library, &all).is_empty(), "unknown images wait");
    }

    /// The tiles stay as they are while nothing they depend on changes, and
    /// follow each thing that does.
    #[test]
    fn tiles_are_kept_between_frames() {
        let files = |names: &[&str]| {
            let files = names.iter().map(|name| ImageFile {
                path: PathBuf::from(name),
                size: 1,
                modified: 1,
            });
            Some(Listing {
                place: Place::Folder(PathBuf::from(".")),
                folders: Vec::new(),
                recent: Vec::new(),
                images: Arc::new(files.collect()),
                error: None,
            })
        };
        let mut library = Library {
            place: Place::Folder(PathBuf::from(".")),
            listing: files(&["b.jxr", "a.jxr"]),
            ..Library::default()
        };
        let known = |version| Known {
            version,
            sdr_white_nits: 203.0,
        };
        let is_a = |path: &Path| Some(path == Path::new("a.jxr"));
        let none = |_: &Path| None;
        let first = library.image_tiles(known(1), is_a);
        assert_eq!(first.position(Path::new("b.jxr")), Some(1));
        assert_eq!(first.position(Path::new("c.jxr")), None);
        // What is known of the images matters only to the filters.
        assert!(Rc::ptr_eq(&first, &library.image_tiles(known(2), none)));
        library.kind = Kind::Hdr;
        let hdr = library.image_tiles(known(2), is_a);
        assert_eq!(hdr.len(), 1);
        assert!(Rc::ptr_eq(&hdr, &library.image_tiles(known(2), is_a)));
        assert!(library.image_tiles(known(3), none).is_empty());
        library.kind = Kind::Sdr;
        assert_eq!(library.image_tiles(known(3), is_a)[0].name(), "b");
        library.kind = Kind::All;
        // The count waits until every image is known.
        assert_eq!(library.hdr_count(known(3), none), None);
        assert_eq!(library.hdr_count(known(4), is_a), Some(1));
        // The same images read again, another sort, another filter.
        library.listing = files(&["b.jxr", "a.jxr", "c.jxr"]);
        assert_eq!(library.image_tiles(known(4), is_a).len(), 3);
        library.sort = Sort::NameDown;
        assert_eq!(library.image_tiles(known(4), is_a)[0].name(), "c");
        library.filter = "b".to_owned();
        assert_eq!(library.image_tiles(known(4), is_a).len(), 1);
    }

    /// A folder of up to 1,000 images is read whole, for its HDR count. A
    /// bigger one waits until the HDR or SDR filter needs it, though its
    /// folders' covers don't.
    #[test]
    fn big_folders_are_not_read_ahead() {
        let mut library = Library {
            place: Place::Folder(PathBuf::from(".")),
            ..Library::default()
        };
        let mut read = |count: usize, kind: Kind| {
            library.kind = kind;
            library.listing = Some(Listing {
                place: library.place.clone(),
                folders: vec![FolderTile {
                    path: PathBuf::from("folder"),
                    images: 1,
                    folders: 0,
                    cover: Some(PathBuf::from("cover.jxr")),
                    newest: 1,
                    error: None,
                }],
                recent: Vec::new(),
                images: Arc::new(
                    (0..count)
                        .map(|index| ImageFile {
                            path: PathBuf::from(format!("{index}.jxr")),
                            size: 1,
                            modified: 1,
                        })
                        .collect(),
                ),
                error: None,
            });
            library.read_ahead().count()
        };
        assert_eq!(read(1000, Kind::All), 1001);
        assert_eq!(read(1001, Kind::All), 1, "only the cover");
        assert_eq!(read(1001, Kind::Hdr), 1002);
        assert_eq!(read(1001, Kind::Sdr), 1002);

        // The progress bar counts what is being read: here the cover and
        // the two images near the screen, or with a filter, everything.
        let near = ["cover.jxr", "0.jxr", "1.jxr"].map(PathBuf::from);
        let one = |path: &Path| path == Path::new("0.jxr");
        library.kind = Kind::All;
        assert_eq!(library.making(&near, one), Some([1, 3]));
        assert_eq!(library.making(&near, |_| true), None);
        library.kind = Kind::Hdr;
        let mut ahead = ReadAhead::default();
        assert_eq!(ahead.follow(&library, one).map(|all| all.len()), Some(1001));
        assert_eq!(ahead.progress(), Some([1, 1002]));
    }

    #[test]
    fn fast_scrolling_is_told_from_slow() {
        let (grid, other) = (egui::Id::new("grid"), egui::Id::new("other"));
        let mut scrolling = Scrolling::default();
        assert!(!scrolling.follow(grid, 5000.0, 800.0, 10.0), "at rest");
        // 400 points a second, then 8,000, on a screen of 800.
        assert!(!scrolling.follow(grid, 5050.0, 800.0, 10.125));
        assert!(!scrolling.follow(grid, 5500.0, 800.0, 10.1875), "too soon");
        assert!(scrolling.follow(grid, 6050.0, 800.0, 10.25));
        assert!(scrolling.follow(grid, 6050.0, 800.0, 10.3125), "too soon");
        assert!(!scrolling.follow(grid, 6050.0, 800.0, 10.375), "it stopped");
        // Up counts as down does.
        assert!(scrolling.follow(grid, 5050.0, 800.0, 10.5));
        assert!(
            !scrolling.follow(other, 0.0, 800.0, 10.625),
            "another folder"
        );
    }

    /// The progress bar waits until the scrolling stops, and starts to wait
    /// again when it goes on.
    #[test]
    fn the_bar_waits_for_the_scrolling() {
        let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let start = Instant::now();
        let after = |millis: u64| start + Duration::from_millis(millis);
        let mut near = Near::default();
        near.follow(paths(&["a", "b"]));
        assert_eq!(near.wait(true, start), Some(after(300)));
        assert!(!near.shows(after(299)));
        // The next row came near before the wait was over.
        near.follow(paths(&["b", "c"]));
        assert_eq!(near.wait(true, after(200)), Some(after(500)));
        assert!(!near.shows(after(400)));
        // Only their order changed.
        near.follow(paths(&["c", "b"]));
        assert_eq!(near.wait(true, after(450)), Some(after(500)));
        assert!(near.shows(after(500)));
        assert_eq!(near.wait(true, after(500)), None, "it shows already");
        assert_eq!(near.wait(false, after(600)), None);
        assert!(!near.shows(after(600)), "all are made");
    }

    /// What is read ahead is gone through once, then followed thumbnail by
    /// thumbnail, until the place, the filter or a file changes.
    #[test]
    fn reading_ahead_is_followed() {
        let place = Place::Folder(PathBuf::from("."));
        let listing = |count: usize| {
            let images = (0..count).map(|index| ImageFile {
                path: PathBuf::from(format!("{index}.jxr")),
                size: 1,
                modified: 1,
            });
            Some(Listing {
                place: place.clone(),
                folders: vec![FolderTile {
                    path: PathBuf::from("folder"),
                    images: 1,
                    folders: 0,
                    // Also one of the images: it counts once.
                    cover: Some(PathBuf::from("0.jxr")),
                    newest: 1,
                    error: None,
                }],
                recent: Vec::new(),
                images: Arc::new(images.collect()),
                error: None,
            })
        };
        let paths = |numbers: std::ops::Range<usize>| -> Vec<PathBuf> {
            let names = numbers.map(|number| PathBuf::from(format!("{number}.jxr")));
            names.collect()
        };
        let none = |_: &Path| false;
        let mut library = Library {
            place: place.clone(),
            listing: listing(3),
            ..Library::default()
        };
        let mut ahead = ReadAhead::default();
        assert_eq!(ahead.follow(&library, none), Some(paths(0..3)));
        assert_eq!(ahead.follow(&library, none), None, "nothing changed");
        assert_eq!(ahead.progress(), Some([0, 3]));
        ahead.read(Path::new("1.jxr"));
        ahead.read(Path::new("1.jxr"));
        ahead.read(Path::new("elsewhere.jxr"));
        assert_eq!(ahead.progress(), Some([1, 3]));
        ahead.read(Path::new("0.jxr"));
        ahead.read(Path::new("2.jxr"));
        assert_eq!(ahead.progress(), None);

        // A thumbnail forgotten, though the listing is the same.
        ahead.again();
        let two = |path: &Path| path != Path::new("2.jxr");
        assert_eq!(ahead.follow(&library, two), Some(paths(2..3)));
        // Another place, still being read.
        library.place = Place::Home;
        assert_eq!(ahead.follow(&library, none), Some(Vec::new()));
        assert_eq!(ahead.progress(), None);

        // A big folder: only the cover, until a filter needs the rest.
        library.place = place.clone();
        library.listing = listing(READ_AHEAD + 1);
        assert_eq!(ahead.follow(&library, none), Some(paths(0..1)));
        library.kind = Kind::Hdr;
        assert_eq!(ahead.follow(&library, none), Some(paths(0..READ_AHEAD + 1)));
        // The filters take in what is read twice a second, and at once
        // when all of it is.
        let start = Instant::now();
        assert_eq!(ahead.version(1, start), 1);
        assert_eq!(ahead.version(2, start + FILTERED_EVERY / 2), 1);
        assert_eq!(ahead.version(3, start + FILTERED_EVERY), 3);
        for path in paths(0..READ_AHEAD + 1) {
            ahead.read(&path);
        }
        assert_eq!(ahead.version(4, start + FILTERED_EVERY), 4);
        library.kind = Kind::All;
        let known = Known {
            version: 4,
            sdr_white_nits: 203.0,
        };
        assert_eq!(library.hdr_count(known, |_| Some(true)), None);
    }

    #[test]
    fn the_library_is_kept_between_runs() {
        let mut library = Library::default();
        let nvidia = std::path::absolute("NVIDIA").unwrap();
        library.open_folder(&std::path::absolute("Converted").unwrap());
        library.open_folder(&nvidia.join("Cyberpunk 2077"));
        library.sort = Sort::Newest;
        library.names = true;
        library.tile_width = 300.0;
        library.strip_open = false;
        let again = Library::from_text(&library.to_text());
        assert!(again.compare_strip_open, "each keeps its own");
        library.compare_strip_open = false;
        let again = Library::from_text(&library.to_text());
        assert_eq!(again.opened, library.opened);
        assert_eq!(again.place, library.place);
        assert_eq!(again.sort, Sort::Newest);
        assert!(again.names);
        assert_eq!(again.tile_width, 300.0);
        assert!(!again.strip_open && !again.compare_strip_open);
        // A place outside every opened folder is dropped. A file from before
        // the strip has it open.
        let stray = Library::from_text("place=C:\\elsewhere\nsize=9999\nnonsense\n");
        assert_eq!(stray.place, Place::Home);
        assert_eq!(stray.tile_width, MAX_TILE_WIDTH);
        assert!(stray.strip_open && stray.compare_strip_open);
    }

    #[test]
    fn a_wheel_notch_is_one_size_step() {
        let mut library = Library::default();
        // egui spreads a notch over frames: e^0.2 in all.
        let frames = [0.08, 0.06, 0.04, 0.02];
        let up: isize = frames
            .iter()
            .map(|log: &f32| library.zoom_steps(log.exp()))
            .sum();
        assert_eq!(up, 1);
        let down: isize = frames
            .iter()
            .chain(&frames)
            .map(|log| library.zoom_steps((-log).exp()))
            .sum();
        assert_eq!(down, -2);
        // A pinch's small steady zoom adds up the same way: ln 1.05 ten
        // times is 2.4 notches.
        let pinch: isize = (0..10).map(|_| library.zoom_steps(1.05)).sum();
        assert_eq!(pinch, 2);
    }

    /// A folder on a drive: "D:\Videos" on Windows, "/d/Videos" elsewhere.
    fn on(drive: char, rest: &str) -> PathBuf {
        let mut path = if cfg!(windows) {
            PathBuf::from(format!("{drive}:\\"))
        } else {
            PathBuf::from(format!("/{}", drive.to_ascii_lowercase()))
        };
        for part in rest.split('/') {
            path.push(part);
        }
        path
    }

    fn tile(path: PathBuf, images: usize, folders: usize) -> FolderTile {
        FolderTile {
            path,
            images,
            folders,
            cover: None,
            newest: 0,
            error: None,
        }
    }

    /// The design's library: NVIDIA's games, hdr-comparisons and
    /// Converted, indexed.
    fn sample() -> Library {
        let nvidia = on('D', "Videos/NVIDIA");
        let comparisons = on('D', "Projects/hdr-comparisons");
        let converted = on('D', "Pictures/Converted");
        let mut library = Library {
            opened: vec![nvidia.clone(), comparisons.clone(), converted.clone()],
            ..Library::default()
        };
        library.index = Some(FolderIndex {
            opened: library.opened.clone(),
            folders: vec![
                tile(nvidia.join("Alan Wake 2"), 57, 0),
                tile(nvidia.join("Cyberpunk 2077"), 312, 0),
                tile(nvidia.join("Desktop"), 12, 0),
                tile(nvidia.join("Forza Horizon 5"), 88, 0),
                tile(nvidia.join("The Last of Us Part II"), 146, 0),
                tile(nvidia, 0, 5),
                tile(comparisons, 24, 0),
                tile(converted.join("Cyberpunk 2077"), 24, 0),
                tile(converted.join("Forza Horizon 5"), 16, 0),
                tile(converted, 0, 2),
            ],
        });
        library
    }

    /// Byte ranges as (start, end).
    fn spans(ranges: &[Range<usize>]) -> Vec<(usize, usize)> {
        ranges
            .iter()
            .map(|range| (range.start, range.end))
            .collect()
    }

    /// Each row as "name | where it is".
    fn rows(list: &GoToList) -> Vec<String> {
        list.rows
            .iter()
            .map(|row| format!("{} | {}", row.name, row.place))
            .collect()
    }

    #[test]
    fn go_to_matches_names_paths_and_spread_letters() {
        let library = sample();
        let list = library.go_to_list("tlou");
        assert_eq!(rows(&list), ["The Last of Us Part II | NVIDIA"]);
        // T, L, o and U in bold.
        assert_eq!(
            spans(&list.rows[0].name_hits),
            [(0, 1), (4, 5), (9, 10), (12, 13)]
        );

        // "conv" is only in the path, "cyb" in the name.
        let list = library.go_to_list("conv cyb");
        assert_eq!(rows(&list), ["Cyberpunk 2077 | Converted"]);
        assert_eq!(spans(&list.rows[0].name_hits), [(0, 3)]);
        assert_eq!(spans(&list.rows[0].place_hits), [(0, 4)]);
        assert_eq!(list.rows[0].count, "24 images");

        // Every word must match somewhere.
        assert!(library.go_to_list("conv tlou").rows.is_empty());
        assert!(library.go_to_list("zzz").rows.is_empty());
        assert_eq!(library.go_to_list("zzz").folders, 10);
        // File names aren't looked at, and neither is the disk path of a
        // folder inside an opened one.
        assert!(library.go_to_list("videos cyber").rows.is_empty());
    }

    #[test]
    fn go_to_ignores_case_and_accents() {
        let root = on('C', "Zdjęcia");
        let mut library = Library {
            opened: vec![root.clone()],
            ..Library::default()
        };
        library.index = Some(FolderIndex {
            opened: library.opened.clone(),
            folders: vec![
                tile(root.join("Łódź 2026"), 3, 0),
                tile(root.join("Cafe\u{301} night"), 2, 0),
                tile(root.clone(), 0, 2),
            ],
        });
        let list = library.go_to_list("LODZ");
        assert_eq!(rows(&list), ["Łódź 2026 | Zdjęcia"]);
        // Ł, ó and ź take two bytes each.
        assert_eq!(spans(&list.rows[0].name_hits), [(0, 7)]);
        let list = library.go_to_list("café");
        assert_eq!(rows(&list), ["Cafe\u{301} night | Zdjęcia"]);
        // The combining accent is in bold with its letter.
        assert_eq!(spans(&list.rows[0].name_hits), [(0, 6)]);
        assert_eq!(rows(&library.go_to_list("zdjecia")).len(), 3);
    }

    #[test]
    fn go_to_orders_by_how_well_it_matches_then_visits() {
        let root = on('C', "Shots");
        let mut library = Library {
            opened: vec![root.clone()],
            ..Library::default()
        };
        library.index = Some(FolderIndex {
            opened: library.opened.clone(),
            folders: [
                "Underdesk",
                "Dark Ends Sky",
                "Desktops",
                "Old desktop",
                "Desktop",
                "desk",
                "desk/Photos",
            ]
            .iter()
            .map(|name| {
                let mut path = root.clone();
                path.extend(name.split('/'));
                tile(path, 1, 0)
            })
            .chain([tile(root.clone(), 0, 6)])
            .collect(),
        });
        let names = |library: &Library| -> Vec<String> {
            library
                .go_to_list("desk")
                .rows
                .into_iter()
                .map(|row| row.name)
                .collect()
        };
        // The whole name, the name's start, a word's start, inside a word,
        // spread out, and in the path only.
        assert_eq!(
            names(&library),
            [
                "desk",
                "Desktop",
                "Desktops",
                "Old desktop",
                "Underdesk",
                "Dark Ends Sky",
                "Photos"
            ]
        );
        // A visit breaks the tie between Desktop and Desktops.
        library.go(Place::Folder(root.join("Desktops")));
        library.go(Place::Home);
        assert_eq!(names(&library)[1..3], ["Desktops", "Desktop"]);
        assert_eq!(
            library.go_to_list("desk").rows[6].place,
            "Shots › desk",
            "the folders between show where it is"
        );
    }

    #[test]
    fn opened_folders_with_the_same_name_get_labels() {
        let mut library = sample();
        let nvidia = on('D', "Videos/NVIDIA");
        let old = on('E', "Old PC/Videos/NVIDIA");
        library.opened.push(old.clone());
        let index = library.index.as_mut().unwrap();
        index
            .folders
            .push(tile(old.join("Forza Horizon 5"), 203, 0));
        index.folders.push(tile(old.clone(), 0, 4));

        let drive = if cfg!(windows) { "D:" } else { "d" };
        assert_eq!(
            root_label(&library.opened, &nvidia),
            format!("NVIDIA ({drive})")
        );
        assert_eq!(root_label(&library.opened, &old), "NVIDIA (Old PC)");
        assert_eq!(
            root_label(&library.opened, &on('D', "Pictures/Converted")),
            "Converted"
        );
        // The nearest part that differs. Windows ignores case in names, so
        // these share one; on Linux the names already differ.
        let twins = [on('D', "A/Shots/nvidia"), on('D', "B/Shots/NVIDIA")];
        let (a, b) = if cfg!(windows) {
            ("nvidia (A)", "NVIDIA (B)")
        } else {
            ("nvidia", "NVIDIA")
        };
        assert_eq!(root_label(&twins, &twins[0]), a);
        assert_eq!(root_label(&twins, &twins[1]), b);

        assert_eq!(
            rows(&library.go_to_list("forza")),
            [
                "Forza Horizon 5 | Converted".to_owned(),
                format!("Forza Horizon 5 | NVIDIA ({drive})"),
                "Forza Horizon 5 | NVIDIA (Old PC)".to_owned(),
            ]
        );
        // The label is matched too: "old" narrows it to the old PC's.
        assert_eq!(
            rows(&library.go_to_list("old forza")),
            ["Forza Horizon 5 | NVIDIA (Old PC)"]
        );
        // An opened folder shows its parent on disk.
        let list = library.go_to_list("nvidia");
        assert_eq!(list.rows[0].place, on('D', "Videos").display().to_string());
        assert_eq!(list.rows[0].count, "5 folders");

        library.go(Place::Folder(old.join("Forza Horizon 5")));
        let trail: Vec<String> = library.trail().into_iter().map(|(name, _)| name).collect();
        assert_eq!(trail, ["NVIDIA (Old PC)", "Forza Horizon 5"]);
    }

    #[test]
    fn a_pasted_path_goes_to_its_folder_or_opens_it() {
        let mut library = sample();
        let cyberpunk = on('D', "Videos/NVIDIA/Cyberpunk 2077");
        let typed = format!("{}{}", cyberpunk.display(), std::path::MAIN_SEPARATOR);
        let list = library.go_to_list(&typed);
        assert_eq!(rows(&list), ["Cyberpunk 2077 | NVIDIA"]);
        assert!(!list.rows[0].opens);
        if cfg!(windows) {
            // As Explorer's Copy as path gives it, in any case.
            let list = library.go_to_list(r#""d:\videos\nvidia\CYBERPUNK 2077""#);
            assert_eq!(rows(&list), ["Cyberpunk 2077 | NVIDIA"]);
            assert_eq!(pasted_path("D:"), Some(PathBuf::from("D:\\")));
            assert_eq!(pasted_path("D:/Videos"), Some(PathBuf::from("D:/Videos")));
            // Relative to the drive's current folder: a search.
            assert_eq!(pasted_path("d:shots"), None);
        } else {
            // A name may hold a colon or a backslash here.
            assert_eq!(pasted_path("re:zero"), None);
            assert_eq!(pasted_path(r"D:\Videos"), None);
            assert_eq!(pasted_path(r"\\server\share"), None);
            assert_eq!(pasted_path("/"), Some(PathBuf::from("/")));
        }
        assert_eq!(pasted_path("forza"), None);

        // A folder outside the library is visited, showing under Recent.
        let tree = Tree::new("pasted", &["Elsewhere/a.png"]);
        let elsewhere = tree.0.join("Elsewhere");
        let list = library.go_to_list(&elsewhere.display().to_string());
        assert_eq!(list.rows.len(), 1);
        let row = &list.rows[0];
        assert!(row.opens);
        assert_eq!(row.name, "Open folder");
        assert_eq!(row.count, "Shows it under Recent");
        let opened = library.opened.clone();
        library.go_to_folder(row).unwrap();
        assert_eq!(library.opened, opened, "not kept");
        assert_eq!(library.visits, std::slice::from_ref(&elsewhere));
        assert_eq!(library.place, Place::Folder(elsewhere));

        let gone = library.go_to_list(&tree.0.join("Gone").display().to_string());
        assert!(library.go_to_folder(&gone.rows[0]).is_err());
    }

    #[test]
    fn a_visit_shows_under_recent_until_it_is_added() {
        let mut library = sample();
        let nvidia = on('D', "Videos/NVIDIA");
        let curves = on('E', "Unreal/tonemap-curves-test");
        let jpeg = curves.join("conversions-sdr-jpeg");
        library.go(Place::Folder(nvidia.join("Forza Horizon 5")));
        library.visit(&curves);
        assert_eq!(library.opened.len(), 3, "a visit isn't kept");
        assert_eq!(library.visits, std::slice::from_ref(&curves));
        assert!(library.is_visited_outside(&curves));
        assert_eq!(
            library.place_of(&curves),
            on('E', "Unreal").display().to_string()
        );
        // Its subfolders are part of it: the path row starts at the visit.
        library.go(Place::Folder(jpeg.clone()));
        let trail: Vec<String> = library.trail().into_iter().map(|(name, _)| name).collect();
        assert_eq!(trail, ["tonemap-curves-test", "conversions-sdr-jpeg"]);
        library.go_up();
        assert_eq!(library.place, Place::Folder(curves.clone()));
        library.go_up();
        assert_eq!(library.place, Place::Home);
        // Recent, newest first, leaves out the library's own folders.
        library.go(Place::Folder(nvidia.clone()));
        library.go(Place::Home);
        assert_eq!(
            library.recent_at_home(),
            [curves.clone(), jpeg.clone(), nvidia.join("Forza Horizon 5")]
        );
        assert_eq!(library.visited_outside(), [curves.clone(), jpeg.clone()]);
        // Opened again from outside, a folder in a visit keeps its top.
        library.visit(&jpeg);
        assert_eq!(library.visits, std::slice::from_ref(&curves));
        library.go(Place::Home);

        // Kept between runs.
        let again = Library::from_text(&library.to_text());
        assert_eq!(again.visits, library.visits);
        assert_eq!(again.recent, library.recent);

        // Go to folder finds a visit by its name, not by where it is.
        let mut index = library.index.take().unwrap();
        index.folders.push(tile(curves.clone(), 18, 1));
        library.index = Some(index);
        assert_eq!(
            rows(&library.go_to_list("curves")),
            [format!(
                "tonemap-curves-test | {}",
                on('E', "Unreal").display()
            )]
        );
        assert!(library.go_to_list("unreal").rows.is_empty());

        // Taken off Recent, a visit goes once nothing of it is left.
        library.forget_recent(&jpeg);
        assert_eq!(library.visits, std::slice::from_ref(&curves));
        library.forget_recent(&curves);
        assert!(library.visits.is_empty());
        assert!(library.go_to_list("curves").rows.is_empty());

        // Added to the library from its path row, it is kept, and says so
        // while open.
        library.visit(&curves);
        library.keep_visit();
        assert_eq!(library.opened[0], curves);
        assert!(library.visits.is_empty());
        assert_eq!(library.just_added, Some(curves.clone()));
        library.go(Place::Folder(jpeg));
        assert_eq!(library.just_added, Some(curves.clone()));
        library.go(Place::Home);
        assert_eq!(library.just_added, None);
        assert!(
            !library.recent_at_home().contains(&curves),
            "now under Library"
        );

        // A folder in the library opened from outside isn't a visit.
        library.visit(&nvidia.join("Desktop"));
        assert!(library.visits.is_empty());
        assert_eq!(library.opened[0], nvidia);

        // Under Recent, Add to library on a folder in a visit keeps the
        // whole visit, as its path row does.
        let other = on('E', "Unreal/other-test");
        library.visit(&other);
        library.go(Place::Folder(other.join("sub")));
        library.go(Place::Home);
        library.keep_visit_of(&other.join("sub"));
        assert_eq!(library.opened[0], other);
        assert!(library.visits.is_empty());

        // A visit around a library folder: the path row starts at the
        // visit, and Up from the library folder goes into it.
        let around = on('F', "Shots");
        let kept = around.join("Kept");
        library.keep(&kept);
        library.visit(&around);
        library.go(Place::Folder(kept.join("A")));
        let trail: Vec<String> = library.trail().into_iter().map(|(name, _)| name).collect();
        assert_eq!(trail, ["Shots", "Kept", "A"]);
        library.go_up();
        library.go_up();
        assert_eq!(library.place, Place::Folder(around));
        library.go_up();
        assert_eq!(library.place, Place::Home);
    }

    #[test]
    fn recent_folders_are_kept_and_the_current_one_left_out() {
        let mut library = sample();
        // Nothing visited yet: the opened folders.
        let list = library.go_to_list("");
        assert_eq!(list.heading, Some("All folders"));
        assert_eq!(list.rows.len(), 3);

        let nvidia = on('D', "Videos/NVIDIA");
        let converted = on('D', "Pictures/Converted");
        library.go(Place::Folder(nvidia.join("Forza Horizon 5")));
        library.go(Place::Folder(nvidia.join("Alan Wake 2")));
        library.go(Place::Folder(nvidia.join("Forza Horizon 5")));
        library.go(Place::Folder(converted.join("Cyberpunk 2077")));
        let list = library.go_to_list("  ");
        assert_eq!(list.heading, Some("Recent"));
        assert_eq!(
            rows(&list),
            ["Forza Horizon 5 | NVIDIA", "Alan Wake 2 | NVIDIA"],
            "newest first, once each, without the one open now"
        );
        // Typed, the current folder is found and says so.
        let list = library.go_to_list("cyberpunk");
        assert_eq!(list.rows[0].place, "Converted");
        assert_eq!(list.rows[0].count, "Current folder");

        let mut text = library.to_text();
        text.push_str(&format!("recent={}\n", on('Z', "Elsewhere").display()));
        let again = Library::from_text(&text);
        assert_eq!(
            again.recent, library.recent,
            "outside the library and its visits dropped"
        );

        library.forget(&nvidia);
        assert_eq!(library.recent, [converted.join("Cyberpunk 2077")]);
    }

    /// A folder kept as links, such as favorites from other folders, shows
    /// as any other does. A link's size and time are its image's, which
    /// its thumbnail goes by.
    #[test]
    fn links_show_as_what_they_lead_to() {
        let tree = Tree::new("links", &["Kept/a.png", "Kept/b.png"]);
        let (kept, shots) = (tree.0.join("Kept"), tree.0.join("Shots"));
        let favs = shots.join("Favs");
        fs::create_dir_all(&favs).unwrap();
        fs::write(kept.join("a.png"), b"twelve bytes").unwrap();
        if !folder::link_file(&kept.join("a.png"), &favs.join("fav.png")) {
            return;
        }
        folder::link_file(&kept.join("gone.png"), &favs.join("gone.png"));
        link_folder(&kept, &favs.join("folder.png"));
        link_folder(&kept, &shots.join("Linked"));
        // Back to the folder it is in, which must not go on for ever.
        link_folder(&shots, &shots.join("Loop"));

        let listing = Listing::read(&Place::Folder(favs.clone()), &[], &[]);
        let real = fs::metadata(kept.join("a.png")).unwrap();
        assert_eq!(
            *listing.images,
            [ImageFile {
                path: favs.join("fav.png"),
                size: 12,
                modified: nanos(real.modified().unwrap()),
            }],
            "one that leads nowhere is left out"
        );

        let listing = Listing::read(&Place::Folder(shots.clone()), &[], &[]);
        let mut tiles: Vec<String> = listing
            .folders
            .iter()
            .map(|tile| format!("{} {}", tile.name(), tile.count()))
            .collect();
        tiles.sort();
        // folder.png leads to a folder, so it is one.
        assert_eq!(
            tiles,
            [
                "Favs 1 folder · 1 image",
                "Linked 2 images",
                "Loop 2 folders"
            ]
        );

        // Go to folder finds the folder of links, but not through links.
        let index = FolderIndex::read(std::slice::from_ref(&shots), &[]);
        let mut found: Vec<String> = index.folders.iter().map(FolderTile::name).collect();
        found.sort();
        assert_eq!(found, ["Favs", "Shots"]);
    }

    /// A junction on Windows, which any user can make; a link elsewhere.
    fn link_folder(to: &Path, link: &Path) {
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(to)
            .output()
            .is_ok_and(|output| output.status.success());
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(to, link).is_ok();
        assert!(linked, "the link was made");
    }

    #[test]
    fn the_index_skips_hidden_folders_and_links() {
        let tree = Tree::new(
            "index",
            &[
                "NVIDIA/Cyberpunk 2077/a.jxr",
                "NVIDIA/Cyberpunk 2077/Photo mode/b.png",
                "NVIDIA/Cyberpunk 2077/Photo mode/c.png",
                "NVIDIA/Forza Horizon 5/d.png",
                "NVIDIA/.thumbs/e.png",
                "NVIDIA/Empty/",
            ],
        );
        let nvidia = tree.0.join("NVIDIA");
        // A link back to NVIDIA: followed, it would never end.
        link_folder(&nvidia, &nvidia.join("Forza Horizon 5").join("Loop"));

        let index = FolderIndex::read(std::slice::from_ref(&nvidia), &[]);
        let mut found: Vec<String> = index
            .folders
            .iter()
            .map(|tile| {
                let inside = tile.path.strip_prefix(&tree.0).unwrap();
                format!("{} {}", inside.display(), tile.count())
                    .replace(std::path::MAIN_SEPARATOR, "/")
            })
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                "NVIDIA 2 folders",
                "NVIDIA/Cyberpunk 2077 1 folder · 1 image",
                "NVIDIA/Cyberpunk 2077/Photo mode 2 images",
                "NVIDIA/Forza Horizon 5 1 image",
            ]
        );
        let root = index
            .folders
            .iter()
            .find(|tile| tile.path == nvidia)
            .unwrap();
        assert!(root.cover.is_some(), "a cover from any depth");

        // An opened folder that's gone is still listed, with why.
        let gone = FolderIndex::read(&[tree.0.join("Gone")], &[]);
        assert!(gone.folders[0].error.is_some());
    }

    #[test]
    fn matches_ignore_case() {
        assert!(matches("Forza Horizon", " forza "));
        assert!(!matches("Cyberpunk", "forza"));
        assert_eq!(match_range("Forza Horizon", "HORIZON"), Some(6..13));
        assert_eq!(match_range("Straße 2", "SSE"), None);
        assert_eq!(match_range("Ärger", "är"), Some(0..3));
        assert_eq!(match_range("abc", ""), None);
    }
}
