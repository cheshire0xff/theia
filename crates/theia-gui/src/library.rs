//! The library (FR-4.1): the folders opened, kept between runs, and the
//! place being browsed, either All folders or a folder inside one of them,
//! with how its tiles are sorted, filtered and sized. See
//! docs/design/README.md, Library.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::folder::{self, natural_order};
use crate::thumbs::nanos;

/// Where the library is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Place {
    /// Every folder opened.
    Home,
    /// A folder: one opened, or one inside it.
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
    /// Subfolders with images, or at All folders, every folder opened.
    pub folders: Vec<FolderTile>,
    pub images: Vec<ImageFile>,
    /// Why the folder couldn't be read.
    pub error: Option<String>,
}

impl Listing {
    /// Read a place: a folder's subfolders and images, or at All folders,
    /// each opened folder's summary.
    pub fn read(place: &Place, opened: &[PathBuf]) -> Self {
        match place {
            Place::Home => Self {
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
                images: Vec::new(),
                error: None,
            },
            Place::Folder(path) => match read_folder(path) {
                Ok((folders, images)) => Self {
                    place: place.clone(),
                    folders: folders
                        .iter()
                        .filter_map(|folder| summarize(folder, 1).ok())
                        .filter(|tile| tile.images > 0 || tile.folders > 0)
                        .collect(),
                    images,
                    error: None,
                },
                Err(error) => Self {
                    place: place.clone(),
                    folders: Vec::new(),
                    images: Vec::new(),
                    error: Some(error.to_string()),
                },
            },
        }
    }
}

/// A folder's visible subfolders and its supported images.
fn read_folder(path: &Path) -> io::Result<(Vec<PathBuf>, Vec<ImageFile>)> {
    let mut folders = Vec::new();
    let mut images = Vec::new();
    for entry in fs::read_dir(path)? {
        let Ok(entry) = entry else { continue };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        if metadata.is_dir() {
            if !is_hidden(&path) {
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
    let (folders, images) = read_folder(path)?;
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

pub struct Library {
    /// The folders opened, most recent first.
    pub opened: Vec<PathBuf>,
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
}

impl Default for Library {
    fn default() -> Self {
        Self {
            opened: Vec::new(),
            place: Place::Home,
            listing: None,
            sort: Sort::NameUp,
            filter: String::new(),
            kind: Kind::All,
            names: false,
            tile_width: DEFAULT_TILE_WIDTH,
            zoom: 0.0,
            focus: None,
            reveal_focus: false,
            seen: None,
            columns: 1,
            grid_width: 0.0,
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

    /// The opened folder a path is in, the innermost if several.
    pub fn root_of(&self, path: &Path) -> Option<&PathBuf> {
        self.opened
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
    }

    /// Open a folder: it becomes the place, and unless it is inside a
    /// folder already opened, it is added to All folders, taking in those
    /// opened inside it. Either way, its opened folder moves to the front.
    pub fn open_folder(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let root = self.root_of(&path).cloned().unwrap_or_else(|| path.clone());
        self.opened.retain(|opened| !opened.starts_with(&root));
        self.opened.insert(0, root);
        self.go(Place::Folder(path));
    }

    /// Browse a place. The filter belongs to the folder it was typed in.
    pub fn go(&mut self, place: Place) {
        if place != self.place {
            self.filter.clear();
            self.place = place;
        }
    }

    /// Up one folder: to the parent within its opened folder, or from an
    /// opened folder to All folders.
    pub fn go_up(&mut self) {
        let Place::Folder(path) = &self.place else {
            return;
        };
        let up = match (self.root_of(path), path.parent()) {
            (Some(root), Some(parent)) if path != root => Place::Folder(parent.to_owned()),
            _ => Place::Home,
        };
        self.go(up);
    }

    /// Take a folder off All folders. Its files stay.
    pub fn forget(&mut self, root: &Path) {
        self.opened.retain(|opened| opened != root);
        if let Place::Folder(path) = &self.place
            && path.starts_with(root)
            && self.root_of(path).is_none()
        {
            self.go(Place::Home);
        }
    }

    /// The path from the opened folder to the place: each folder's name
    /// and path, the opened folder first.
    pub fn trail(&self) -> Vec<(String, PathBuf)> {
        let Place::Folder(path) = &self.place else {
            return Vec::new();
        };
        let Some(root) = self.root_of(path) else {
            return vec![(folder::file_name(path), path.clone())];
        };
        let mut trail = vec![(folder::file_name(root), root.clone())];
        let mut at = root.clone();
        if let Ok(inside) = path.strip_prefix(root) {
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
    pub fn image_tiles(&self, is_hdr: impl Fn(&Path) -> Option<bool>) -> Vec<&ImageFile> {
        let Some(listing) = self.current_listing() else {
            return Vec::new();
        };
        let mut tiles: Vec<&ImageFile> = listing
            .images
            .iter()
            .filter(|image| matches(&image.name(), &self.filter))
            .filter(|image| match self.kind {
                Kind::All => true,
                Kind::Hdr => is_hdr(&image.path) == Some(true),
                Kind::Sdr => is_hdr(&image.path) == Some(false),
            })
            .collect();
        tiles.sort_by(|a, b| {
            self.sort.order(
                (&folder::file_name(&a.path), a.modified),
                (&folder::file_name(&b.path), b.modified),
            )
        });
        tiles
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
            "# Theia's library: the folders opened, most recent first, and how it was left.\n",
        );
        for folder in &self.opened {
            text.push_str(&format!("folder={}\n", folder.display()));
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
        text
    }

    /// The library saved by [`Self::to_text`]. Lines it doesn't know are
    /// skipped, and a place outside every opened folder is dropped.
    pub fn from_text(text: &str) -> Self {
        let mut library = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "folder" if !value.is_empty() => library.opened.push(PathBuf::from(value)),
                "place" if !value.is_empty() => library.place = Place::Folder(PathBuf::from(value)),
                "sort" => {
                    if let Some(sort) = Sort::ALL.into_iter().find(|sort| sort.key() == value) {
                        library.sort = sort;
                    }
                }
                "names" => library.names = value == "on",
                "size" => {
                    if let Ok(width) = value.parse::<f32>() {
                        library.tile_width = width.clamp(*TILE_WIDTHS.start(), MAX_TILE_WIDTH);
                    }
                }
                _ => {}
            }
        }
        if let Place::Folder(path) = &library.place
            && library.root_of(path).is_none()
        {
            library.place = Place::Home;
        }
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
        let listing = Listing::read(&Place::Folder(nvidia.clone()), &[]);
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
        let home = Listing::read(&Place::Home, &[nvidia.clone(), tree.0.join("gone")]);
        assert_eq!(home.folders[0].count(), "2 folders");
        assert!(home.folders[0].cover.is_some());
        assert!(home.folders[1].error.is_some());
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
            images: vec![
                image("shot 10.jxr", 3),
                image("shot 9.jxr", 1),
                image("Forza 2.avif", 2),
            ],
            error: None,
        });
        let names = |library: &Library, is_hdr: &dyn Fn(&Path) -> Option<bool>| {
            library
                .image_tiles(is_hdr)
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

    #[test]
    fn the_library_is_kept_between_runs() {
        let mut library = Library::default();
        let nvidia = std::path::absolute("NVIDIA").unwrap();
        library.open_folder(&std::path::absolute("Converted").unwrap());
        library.open_folder(&nvidia.join("Cyberpunk 2077"));
        library.sort = Sort::Newest;
        library.names = true;
        library.tile_width = 300.0;
        let again = Library::from_text(&library.to_text());
        assert_eq!(again.opened, library.opened);
        assert_eq!(again.place, library.place);
        assert_eq!(again.sort, Sort::Newest);
        assert!(again.names);
        assert_eq!(again.tile_width, 300.0);
        // A place outside every opened folder is dropped.
        let stray = Library::from_text("place=C:\\elsewhere\nsize=9999\nnonsense\n");
        assert_eq!(stray.place, Place::Home);
        assert_eq!(stray.tile_width, MAX_TILE_WIDTH);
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
