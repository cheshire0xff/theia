//! What the user has open and how they are looking at it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use theia_core::color::{ProfilePreset, Viewing};

use crate::compare::{Comparison, letter};
use crate::folder;
use crate::library::{Listing, Place};
use crate::sets::Sets;
use crate::versions::Versions;
use crate::viewport::{Area, Viewport};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    /// All folders, or a folder's tiles.
    Library,
    Image,
    Compare,
    /// Settings, a view of its own behind the gear (since 2026-12-06).
    Settings,
}

/// Settings' tabs (since 2026-12-22).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsTab {
    Tools,
    /// The version, the display and graphics card, and the data folders.
    About,
}

impl SettingsTab {
    pub const ALL: [Self; 2] = [Self::Tools, Self::About];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tools => "Tools",
            Self::About => "About",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetailsTab {
    Inspect,
    Image,
    Viewing,
}

impl DetailsTab {
    pub const ALL: [Self; 3] = [Self::Inspect, Self::Image, Self::Viewing];

    pub fn label(self) -> &'static str {
        match self {
            Self::Inspect => "Inspect",
            Self::Image => "Image",
            Self::Viewing => "Viewing",
        }
    }
}

/// The compare view's details tabs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompareTab {
    Inspect,
    Images,
    Viewing,
}

impl CompareTab {
    pub const ALL: [Self; 3] = [Self::Inspect, Self::Images, Self::Viewing];

    pub fn label(self) -> &'static str {
        match self {
            Self::Inspect => "Inspect",
            Self::Images => "Images",
            Self::Viewing => "Viewing",
        }
    }
}

/// A pinned pixel (FR-5.5). A pin keeps its number; a new one takes the
/// lowest free number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pin {
    pub number: u8,
    pub at: [u32; 2],
}

pub const MAX_PINS: usize = 9;

pub struct Session {
    pub page: Page,
    /// The page the compare view was opened from, which leaving it goes
    /// back to: the library or the image view.
    pub compare_from: Page,
    /// The folder being stepped through.
    pub folder: Option<PathBuf>,
    /// Its images in name order, or the one file opened.
    pub files: Vec<PathBuf>,
    pub index: usize,
    /// The current image's versions among the files, by their names, for ↑
    /// and ↓. Found again whenever the image or the files change.
    pub versions: Option<Versions>,
    /// When the files were written, in nanoseconds since 1970, as the
    /// library read it: renders go by it.
    written: HashMap<PathBuf, u64>,
    /// Whether the last step was among the versions, so their neighbors are
    /// decoded before the folder's.
    versions_first: bool,
    /// Whether the strip's film shows the folder even where there are
    /// versions: the folder's line was clicked last.
    pub film_shows_folder: bool,
    pub viewport: Viewport,
    pub viewing: Viewing,
    /// Show as: a color description forced on the current image.
    pub show_as: Option<ProfilePreset>,
    pub details_open: bool,
    pub tab: DetailsTab,
    /// The pixel the inspector reads: the last one under the cursor. It
    /// stays when stepping to an image of the same size, so a comparison set
    /// shows the same pixel.
    pub inspect_at: Option<[u32; 2]>,
    /// The image area of the last frame, for controls laid out before it.
    pub last_area: Option<Area>,
    /// Pinned pixels, by number, in the pixels of images of `pins_size`.
    /// Images of other sizes hide them.
    pub pins: Vec<Pin>,
    pub pins_size: Option<[u32; 2]>,
    /// Whether the histogram's vertical scale is logarithmic.
    pub histogram_log: bool,
    /// The display's peak in nits, set by hand over what the system
    /// reports (FR-3.7).
    pub peak_override: Option<f32>,
    /// The marked images: marking adds an image to the comparison, and
    /// unmarking takes it out. They stay while stepping and when the folder
    /// changes. While Compare shows a set, its images are here and the marks
    /// wait in `sets`.
    pub comparison: Option<Comparison>,
    /// The sets of the folder at hand (sets.rs).
    pub sets: Sets,
    /// The compare view keeps its own details, open or not, and tab.
    pub compare_details_open: bool,
    pub compare_tab: CompareTab,
    /// Whether the Images tab lists the folder's images to add.
    pub compare_adding: bool,
    /// The page Settings was opened from, which leaving it goes back to.
    pub settings_from: Page,
    /// The tool Settings shows the arguments of, by its place in the file.
    pub settings_tool: Option<usize>,
    /// Settings' tab: the one shown last, Tools at first.
    pub settings_tab: SettingsTab,
    /// What About copied last, by its row's name, to say "Copied" on its
    /// button until Settings closes.
    pub about_copied: Option<&'static str>,
    /// Whether the details list every EXIF tag. It stays while stepping.
    pub exif_open: bool,
    /// The image whose EXIF was copied last, and when, in egui's time, to
    /// say "Copied" for a moment.
    pub exif_copied: Option<(PathBuf, f64)>,
    /// The plugin dialog, while it shows (step 10b).
    pub dialog: Option<Dialog>,
}

/// The plugin dialog's state (views/dialog.rs).
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub target: crate::launch::Target,
    /// The image it runs on.
    pub input: PathBuf,
    /// Each setting's value, by key.
    pub values: theia_plugins::Values,
    /// A field's text while it is typed in, which may not be a value in
    /// range yet.
    pub texts: std::collections::BTreeMap<String, String>,
    /// Copy command was clicked: it says Copied.
    pub copied: bool,
    /// Next to the image or the temporary folder (since 2026-12-22).
    pub write_to: crate::temp_folder::WriteTo,
}

impl Session {
    pub fn new(viewing: Viewing) -> Self {
        Self {
            page: Page::Library,
            compare_from: Page::Image,
            folder: None,
            files: Vec::new(),
            index: 0,
            versions: None,
            written: HashMap::new(),
            versions_first: false,
            film_shows_folder: false,
            viewport: Viewport::Fit,
            viewing,
            show_as: None,
            details_open: false,
            tab: DetailsTab::Inspect,
            inspect_at: None,
            last_area: None,
            pins: Vec::new(),
            pins_size: None,
            histogram_log: false,
            peak_override: None,
            comparison: None,
            sets: Sets::default(),
            compare_details_open: false,
            compare_tab: CompareTab::Inspect,
            compare_adding: false,
            settings_from: Page::Library,
            settings_tool: Some(0),
            settings_tab: SettingsTab::Tools,
            about_copied: None,
            exif_open: false,
            exif_copied: None,
            dialog: None,
        }
    }

    pub fn current(&self) -> Option<&Path> {
        self.files.get(self.index).map(PathBuf::as_path)
    }

    /// Open an image in the image view, among those of its folder.
    pub fn open(&mut self, path: &Path) {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let mut files = match parent {
            Some(parent) => folder::list_images(parent).unwrap_or_default(),
            None => Vec::new(),
        };
        // The path itself first: another file here can be a link to the
        // same image.
        let index = files
            .iter()
            .position(|file| file == path)
            .or_else(|| files.iter().position(|file| same_file(file, path)));
        // An unlisted file, such as one with an unusual extension, is still
        // opened on its own.
        let index = match index {
            Some(index) => index,
            None => {
                files = vec![path.to_owned()];
                0
            }
        };
        self.set_files(parent.map(Path::to_owned), files, index);
        self.page = Page::Image;
    }

    /// Show `files[index]` in the image view, stepping through `files`, as
    /// opening a tile in the library does.
    pub fn view(&mut self, folder: Option<PathBuf>, files: Vec<PathBuf>, index: usize) {
        if index < files.len() {
            self.set_files(folder, files, index);
            self.page = Page::Image;
        }
    }

    /// The folder's images changed on disk, such as a new capture: step
    /// through the new list, staying on the current image if it is there.
    pub fn refresh_files(&mut self, files: Vec<PathBuf>) {
        let current = self.current().map(Path::to_owned);
        match current.and_then(|current| files.iter().position(|file| *file == current)) {
            Some(index) => {
                self.files = files;
                self.index = index;
            }
            None if !files.is_empty() => {
                self.index = self.index.min(files.len() - 1);
                self.files = files;
                self.show_as = None;
            }
            None => return,
        }
        self.find_versions();
    }

    /// The library read a folder: when its images were written, if it is the
    /// one being stepped through. Asking the disk for each here would make
    /// the window wait.
    pub fn read_times(&mut self, listing: &Listing) {
        if !matches!(&listing.place, Place::Folder(path) if self.folder.as_ref() == Some(path)) {
            return;
        }
        let times = listing.images.iter();
        self.written = times
            .map(|image| (image.path.clone(), image.modified))
            .collect();
        self.find_versions();
    }

    /// For an image of a set, the set's images. Among the others, a file
    /// whose time isn't known yet, as right after an image is opened from
    /// outside, goes last, and among such files the later name first.
    pub(crate) fn find_versions(&mut self) {
        let before = self.versions.take();
        let (files, index, before) = (&self.files, self.index, before.as_ref());
        let set = self.current().and_then(|image| self.sets.with(image));
        let set = set.map(|at| &self.sets.here.sets[at].images);
        let set = set.and_then(|images| Versions::of_set(files, index, images));
        self.versions = set.or_else(|| {
            Versions::find(files, index, before, |path| {
                self.written.get(path).copied().unwrap_or(0)
            })
        });
    }

    fn set_files(&mut self, folder: Option<PathBuf>, files: Vec<PathBuf>, index: usize) {
        self.folder = folder;
        self.files = files;
        self.index = index;
        self.viewport = Viewport::Fit;
        self.show_as = None;
        self.inspect_at = None;
        self.versions = None;
        self.find_versions();
    }

    /// Step through the folder, staying within it.
    pub fn step(&mut self, by: isize) {
        if self.files.is_empty() {
            return;
        }
        let last = self.files.len() as isize - 1;
        self.versions_first = false;
        self.go_to((self.index as isize + by).clamp(0, last) as usize);
    }

    /// Step through the versions of the current image, staying within them.
    pub fn step_version(&mut self, by: isize) {
        if let Some(versions) = &self.versions {
            self.versions_first = true;
            self.go_to_version(versions.step(by));
        }
    }

    pub fn go_to(&mut self, index: usize) {
        if index < self.files.len() && index != self.index {
            self.versions = None;
            self.go_to_version(index);
        }
    }

    /// Show one of the current image's versions. They stay the same ones,
    /// so stepping back leads where it came from, also over a render in two
    /// formats, which on its own is a version of its copy first.
    pub fn go_to_version(&mut self, index: usize) {
        if index < self.files.len() && index != self.index {
            if let Some(at) = self.current().and_then(|image| self.sets.with(image)) {
                self.sets.last = Some(self.sets.here.sets[at].kept.clone());
            }
            self.index = index;
            self.show_as = None;
            self.find_versions();
        }
    }

    /// The paths to keep decoded, most wanted first: in the compare view,
    /// the images on screen, then the comparison's others and, from set to
    /// set, the next set's; then the current image, and for stepping, the
    /// next and the previous in the folder and among its versions, the way
    /// stepped last first (FR-4.3).
    pub fn wanted(&self) -> Vec<PathBuf> {
        let mut wanted = Vec::with_capacity(5);
        if self.page == Page::Compare
            && let Some(comparison) = &self.comparison
        {
            let on_screen = comparison.on_screen();
            let others = (0..comparison.images.len()).filter(|index| !on_screen.contains(index));
            for index in on_screen.iter().copied().chain(others) {
                wanted.push(comparison.images[index].path.clone());
            }
            let next = self.next_set(comparison).iter().map(|image| &*image.path);
            // Going back shows the image at once.
            for path in next.chain(self.current()) {
                if !wanted.iter().any(|wanted| wanted == path) {
                    wanted.push(path.to_owned());
                }
            }
            return wanted;
        }
        let in_folder = [1, -1].map(|by| self.index.checked_add_signed(by));
        let versions = [1, -1].map(|by| self.versions.as_ref().map(|versions| versions.step(by)));
        let [first, then] = if self.versions_first {
            [versions, in_folder]
        } else {
            [in_folder, versions]
        };
        for path in std::iter::once(Some(self.index))
            .chain(first)
            .chain(then)
            .filter_map(|index| self.files.get(index?))
        {
            if !wanted.contains(path) {
                wanted.push(path.clone());
            }
        }
        wanted
    }

    /// Called when a different image is shown: keep the zoom, pan and
    /// inspected pixel for an image of the same size, fit others.
    pub fn image_changed(&mut self, previous_size: Option<[u32; 2]>, size: [u32; 2]) {
        if previous_size != Some(size) {
            self.viewport = Viewport::Fit;
            self.inspect_at = None;
        }
    }
}

impl Session {
    /// The marked images, in the comparison's order.
    pub fn marks(&self) -> Vec<&Path> {
        self.comparison
            .iter()
            .flat_map(|comparison| comparison.images.iter().map(|entry| entry.path.as_path()))
            .collect()
    }

    pub fn mark_count(&self) -> usize {
        self.comparison
            .as_ref()
            .map_or(0, |comparison| comparison.images.len())
    }

    /// A marked image's letter: its place in the comparison.
    pub fn mark_letter(&self, path: &Path) -> Option<char> {
        let comparison = self.comparison.as_ref()?;
        let index = comparison
            .images
            .iter()
            .position(|entry| entry.path == path)?;
        Some(letter(index))
    }

    /// Mark an image, adding it to the comparison, or unmark it. A ninth
    /// mark is refused. Returns whether the marks changed.
    pub fn toggle_mark_of(&mut self, path: &Path) -> bool {
        match &mut self.comparison {
            Some(comparison) => match comparison
                .images
                .iter()
                .position(|entry| entry.path == path)
            {
                Some(_) if comparison.images.len() == 1 => {
                    self.comparison = None;
                    true
                }
                Some(index) => comparison.remove(index),
                None => comparison.add(path.to_owned()),
            },
            None => {
                self.comparison = Comparison::new([path.to_owned()]);
                true
            }
        }
    }

    /// Mark the current image, or unmark it.
    pub fn toggle_mark(&mut self) -> bool {
        match self.current().map(Path::to_owned) {
            Some(current) => self.toggle_mark_of(&current),
            None => false,
        }
    }

    /// Unmark every image: the comparison ends.
    pub fn clear_marks(&mut self) {
        self.comparison = None;
        if self.page == Page::Compare {
            self.leave_compare();
        }
    }

    /// Images moved away, such as to the Recycle Bin: they leave the images
    /// being stepped through and the comparison. The image view shows the
    /// next image, or the previous one at the end, and the library once
    /// none is left.
    pub fn remove_files(&mut self, gone: &[PathBuf]) {
        let current = self.current().map(Path::to_owned);
        if self.files.iter().any(|file| gone.contains(file)) {
            let before = self.files[..self.index.min(self.files.len())]
                .iter()
                .filter(|file| !gone.contains(file))
                .count();
            self.files.retain(|file| !gone.contains(file));
            self.index = before.min(self.files.len().saturating_sub(1));
            if self.current() != current.as_deref() {
                self.show_as = None;
            }
            if self.files.is_empty() && self.page == Page::Image {
                self.page = Page::Library;
            }
            self.find_versions();
        }
        for marks in std::iter::once(&mut self.comparison).chain(self.sets.marks_waiting()) {
            let there = |comparison: &Comparison| {
                let mut images = comparison.images.iter();
                images.position(|entry| gone.contains(&entry.path))
            };
            while let Some(index) = marks.as_ref().and_then(there) {
                if !marks.as_mut().is_some_and(|marks| marks.remove(index)) {
                    *marks = None;
                }
            }
        }
        if self.comparison.is_none() && self.page == Page::Compare {
            self.leave_compare();
        }
    }

    /// A file moved, as Keep moves a run's file from the temporary folder
    /// next to its image: the images being stepped through and the
    /// comparison follow it. Where the place it moved to is there already,
    /// as an older file of that name, the comparison keeps that one.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        if !self.files.iter().any(|file| file == to) {
            for file in &mut self.files {
                if file == from {
                    to.clone_into(file);
                }
            }
            if let Some(time) = self.written.remove(from) {
                self.written.insert(to.to_owned(), time);
            }
            self.find_versions();
        }
        let waiting = self.sets.marks_waiting();
        for comparison in std::iter::once(&mut self.comparison)
            .chain(waiting)
            .flatten()
        {
            comparison.moved(from, to);
        }
    }

    /// An image put back, such as from the Recycle Bin, shows again where
    /// it was, until the next read of the folder puts it in the library's
    /// order. Returns false when it isn't from the folder being stepped
    /// through.
    pub fn put_back(&mut self, path: &Path) -> bool {
        if self.folder.is_none() || path.parent() != self.folder.as_deref() {
            return false;
        }
        let index = match self.files.iter().position(|file| file == path) {
            Some(index) => index,
            None => {
                let at = self.index.min(self.files.len());
                self.files.insert(at, path.to_owned());
                at
            }
        };
        self.index = index;
        self.show_as = None;
        self.find_versions();
        true
    }

    /// Show the compare view, keeping the page it was opened from. Opened
    /// from Settings, it keeps the page Settings was opened from instead,
    /// unless that was Compare: going back from Compare to Settings, and
    /// from Settings to Compare, would never reach the library.
    pub fn show_compare(&mut self) {
        let from = match self.page {
            Page::Settings => self.settings_from,
            page => page,
        };
        if from != Page::Compare {
            self.compare_from = from;
        }
        self.page = Page::Compare;
    }

    /// Go back from the compare view to the page it was opened from.
    pub fn leave_compare(&mut self) {
        self.page = self.compare_from;
    }

    /// Show Settings, keeping the page it was opened from.
    pub fn open_settings(&mut self) {
        if self.page != Page::Settings {
            self.settings_from = self.page;
        }
        self.page = Page::Settings;
    }

    /// Show Settings at the Tools tab, as Edit tools… does.
    pub fn open_tools_settings(&mut self) {
        self.settings_tab = SettingsTab::Tools;
        self.open_settings();
    }

    /// Go back from Settings to the page it was opened from.
    pub fn leave_settings(&mut self) {
        if self.page == Page::Settings {
            self.page = self.settings_from;
        }
        self.about_copied = None;
    }

    /// Compare an image with a tool's output: both marked and split side by
    /// side, the image as the original. Other marks stay in the comparison.
    /// A set on screen closes, as it was: this isn't a change to it.
    /// When they differ in size by a whole multiple, such as an upscale, the
    /// smaller is scaled up to line them up once both have been read. Returns
    /// whether compare opened.
    pub fn compare_pair(&mut self, image: &Path, output: &Path) -> bool {
        let marks = self.sets.marks_waiting().map(|marks| &*marks);
        let marks = marks.unwrap_or(&self.comparison).as_ref();
        let is_marked = |path: &Path| marks.is_some_and(|marks| marks.contains(path));
        let to_mark = [image, output].into_iter().filter(|path| !is_marked(path));
        let to_mark: Vec<&Path> = to_mark.collect();
        // Room for both first, so a full comparison doesn't keep one of
        // them marked when the other doesn't fit.
        let count = marks.map_or(0, |marks| marks.images.len());
        if count + to_mark.len() > crate::compare::MAX_IMAGES {
            return false;
        }
        self.close_set();
        for path in to_mark {
            if !self.toggle_mark_of(path) {
                return false;
            }
        }
        let Some(comparison) = self.comparison.as_mut() else {
            return false;
        };
        if !comparison.show_pair(image, output) {
            return false;
        }
        comparison.align_on_load = Some((image.to_owned(), output.to_owned()));
        self.show_compare();
        true
    }

    /// C: compare the marked images, or with nothing marked, the set the
    /// current image is in, or else mark it and its partner and compare them.
    /// With one marked, the current image is marked too, or the marked one's
    /// partner while it is the current one. Returns whether the compare view
    /// opened.
    pub fn start_comparing(&mut self) -> bool {
        let current = self.current().map(Path::to_owned);
        let files = self.files.clone();
        self.compare_at(current.as_deref(), &files)
    }

    /// C with `current` as the current image among `files`, such as the
    /// library's focus ring in its folder.
    pub fn compare_at(&mut self, current: Option<&Path>, files: &[PathBuf]) -> bool {
        if let Some(at) = self.set_to_compare(current) {
            self.open_set(at);
            return true;
        }
        let Ok(added) = self.to_mark(current, files) else {
            return false;
        };
        match self.comparison.as_mut() {
            Some(comparison) => {
                for path in added {
                    comparison.add(path);
                }
            }
            None => self.comparison = Comparison::new(added),
        }
        let comparing = self.mark_count() >= 2;
        if comparing {
            self.show_compare();
        }
        comparing
    }

    /// Why C would not open the compare view, or None when it would, so
    /// that Compare in the top bar is faint, with a tooltip saying what is
    /// missing, when a click would do nothing. `current` is one of `count`
    /// images: asked every frame, it doesn't look through them.
    pub fn compare_missing(&self, current: Option<&Path>, count: usize) -> Option<Missing> {
        let marks = self.marks();
        if self.set_to_compare(current).is_some() || marks.len() >= 2 {
            return None;
        }
        let Some(current) = current else {
            return Some(Missing::Image);
        };
        // Another marked image is the partner; else any other will do.
        let marked = marks.first().is_some_and(|marked| *marked != current);
        (!marked && count < 2).then_some(Missing::Partner)
    }

    /// The set C opens, with nothing marked.
    fn set_to_compare(&self, current: Option<&Path>) -> Option<usize> {
        let image = current.filter(|_| self.comparison.is_none())?;
        self.sets.with(image)
    }

    /// [`Self::compare_missing`] for C in the image view.
    pub fn start_comparing_missing(&self) -> Option<Missing> {
        self.compare_missing(self.current(), self.files.len())
    }

    /// What C marks before comparing: the current image and its partner
    /// with nothing marked, one more image with one marked, nothing with
    /// two or more.
    fn to_mark(&self, current: Option<&Path>, files: &[PathBuf]) -> Result<Vec<PathBuf>, Missing> {
        let partner = current.and_then(|current| partner(current, files));
        let marks = self.marks();
        if marks.len() >= 2 {
            return Ok(Vec::new());
        }
        let current = current.ok_or(Missing::Image)?;
        match marks.as_slice() {
            [marked] if current != *marked => Ok(vec![current.to_owned()]),
            [_] => Ok(vec![partner.ok_or(Missing::Partner)?]),
            _ => Ok(vec![current.to_owned(), partner.ok_or(Missing::Partner)?]),
        }
    }
}

/// Why C can't open the compare view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Missing {
    /// No current image, such as in the library's Home or with no image
    /// tile focused.
    Image,
    /// The current image has nothing to be compared with: it is alone in
    /// its folder.
    Partner,
}

/// The image to compare `current` with when nothing else is marked: the
/// one with the same name in another format, or else the next image in
/// `files`, or the previous one at the end.
fn partner(current: &Path, files: &[PathBuf]) -> Option<PathBuf> {
    let stem = current.file_stem()?;
    let same_name = files
        .iter()
        .find(|file| *file != current && file.file_stem() == Some(stem));
    let index = files.iter().position(|file| file == current);
    same_name
        .or_else(|| index.and_then(|index| files.get(index + 1)))
        .or_else(|| {
            index
                .and_then(|index| index.checked_sub(1))
                .and_then(|index| files.get(index))
        })
        .cloned()
}

impl Session {
    /// Pin a pixel of an image of `size`. Pins of another size make way.
    /// Returns whether a pin was added: not when all are used or the pixel
    /// is pinned already.
    pub fn pin(&mut self, at: [u32; 2], size: [u32; 2]) -> bool {
        // For a frame after another size arrives, the inspected pixel is
        // still the previous image's.
        if at[0] >= size[0] || at[1] >= size[1] {
            return false;
        }
        if self.pins_size != Some(size) {
            self.pins.clear();
            self.pins_size = Some(size);
        }
        if self.pins.len() >= MAX_PINS || self.pins.iter().any(|pin| pin.at == at) {
            return false;
        }
        let Some(number) =
            (1..=MAX_PINS as u8).find(|n| self.pins.iter().all(|pin| pin.number != *n))
        else {
            return false;
        };
        self.pins.push(Pin { number, at });
        self.pins.sort_by_key(|pin| pin.number);
        true
    }

    pub fn unpin(&mut self, number: u8) {
        self.pins.retain(|pin| pin.number != number);
    }

    /// The pins shown on an image of `size`.
    pub fn pins_for(&self, size: [u32; 2]) -> &[Pin] {
        if self.pins_size == Some(size) {
            &self.pins
        } else {
            &[]
        }
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::MAX_IMAGES;
    use crate::library::ImageFile;

    fn session_with(count: usize) -> Session {
        let mut session = Session::new(Viewing::default());
        session.files = (0..count)
            .map(|index| PathBuf::from(format!("{index:02}.png")))
            .collect();
        session
    }

    /// Two links to one image are two files: opening the second shows it,
    /// not the first.
    #[test]
    fn opening_a_link_shows_that_link() {
        let folder = std::env::temp_dir().join(format!("theia-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let image = folder.join("a.png");
        let link = folder.join("b.png");
        std::fs::write(&image, b"").unwrap();
        if folder::link_file(&image, &link) {
            let mut session = Session::new(Viewing::default());
            session.open(&link);
            assert_eq!(session.files, [image, link.clone()]);
            assert_eq!(session.current(), Some(link.as_path()));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn wants_current_then_next_then_previous() {
        let mut session = session_with(5);
        session.index = 2;
        assert_eq!(
            session.wanted(),
            ["02.png", "03.png", "01.png"].map(PathBuf::from)
        );
        session.index = 0;
        assert_eq!(session.wanted(), ["00.png", "01.png"].map(PathBuf::from));
    }

    #[test]
    fn stepping_stays_in_the_folder() {
        let mut session = session_with(3);
        session.step(-1);
        assert_eq!(session.index, 0);
        session.step(5);
        assert_eq!(session.index, 2);
    }

    /// A session at `files[index]`, in the folder "sets".
    fn session_at(files: &[&str], index: usize) -> Session {
        let folder = PathBuf::from("sets");
        let files = files.iter().map(|name| folder.join(name)).collect();
        let mut session = Session::new(Viewing::default());
        session.view(Some(folder), files, index);
        session
    }

    /// The current image's versions, by their captions.
    fn versions(session: &Session) -> Vec<&str> {
        let versions = session.versions.iter();
        versions
            .flat_map(|versions| versions.captions.iter().map(String::as_str))
            .collect()
    }

    /// ↑ and ↓ go through the versions and ← and → through the folder, and
    /// both keep the neighbors decoded.
    #[test]
    fn versions_are_stepped_through_in_the_folder() {
        let files = ["01a.png", "01b.png", "01c.png", "02a.png", "02b.png"];
        let mut session = session_at(&files, 1);
        assert_eq!(versions(&session), ["a", "b", "c"]);
        session.viewport = Viewport::Zoomed {
            scale: 2.0,
            center: [10.0, 10.0],
        };
        for (by, index) in [(1, 2), (1, 2), (-1, 1), (-1, 0), (-1, 0)] {
            session.step_version(by);
            assert_eq!(session.index, index);
        }
        assert!(!session.viewport.is_fit(), "the view stays");
        session.go_to(3);
        assert_eq!(versions(&session), ["a", "b"]);
        session.step_version(1);
        assert_eq!(session.index, 4);

        // The neighbors in the folder, then among the versions, and the
        // other way round after ↑ or ↓.
        let mut session = session_at(&["01a.png", "02a.png", "01b.png", "01c.png"], 2);
        let wanted = |session: &Session| -> Vec<String> {
            let wanted = session.wanted();
            wanted.iter().map(|path| folder::file_name(path)).collect()
        };
        assert_eq!(
            wanted(&session),
            ["01b.png", "01c.png", "02a.png", "01a.png"]
        );
        session.step_version(-1);
        assert_eq!(wanted(&session), ["01a.png", "01b.png", "02a.png"]);
        session.step(1);
        assert_eq!(wanted(&session), ["02a.png", "01b.png", "01a.png"]);
        assert_eq!(session.versions, None);
        session.step_version(1);
        assert_eq!(session.index, 1, "no other version");
    }

    /// Moving among the versions keeps them, though a render in two formats
    /// is a version of its copy first. Stepping through the folder doesn't.
    #[test]
    fn versions_stay_while_stepping_through_them() {
        let files = ["run1_lake.jxr", "run1_lake.png", "run2_lake.png"];
        let mut session = session_at(&files, 2);
        let runs = ["run2", "run1 · PNG", "run1 · JPEG XR"];
        assert_eq!(versions(&session), runs);
        for (by, index) in [(1, 1), (1, 0), (-1, 1), (-1, 2)] {
            session.step_version(by);
            assert_eq!((session.index, versions(&session)), (index, runs.to_vec()));
        }
        session.go_to_version(0);
        session.refresh_files(session.files.clone());
        assert_eq!(versions(&session), runs, "also when the folder changes");

        session.step(1);
        assert_eq!(versions(&session), ["JPEG XR", "PNG"]);
        session.step(1);
        assert_eq!(versions(&session), runs);
    }

    /// The versions follow the folder: a new render, one moved to the bin,
    /// one put back and one renamed.
    #[test]
    fn versions_follow_the_folder() {
        let mut session = session_at(&["run1_lake.png", "run2_lake.png", "run3_lake.png"], 0);
        assert_eq!(versions(&session), ["run3", "run2", "run1"]);
        let mut files = session.files.clone();
        files.push(PathBuf::from("sets").join("run4_lake.png"));
        session.refresh_files(files.clone());
        assert_eq!(versions(&session), ["run4", "run3", "run2", "run1"]);
        session.remove_files(&files[1..3]);
        assert_eq!(versions(&session), ["run4", "run1"]);
        assert!(session.put_back(&files[2]));
        assert_eq!(versions(&session), ["run4", "run3", "run1"]);
        session.moved(&files[0], &PathBuf::from("sets").join("run9_lake.png"));
        assert_eq!(versions(&session), ["run9", "run4", "run3"]);
    }

    /// Renders go newest first by when they were written, as the library
    /// read it, also when one is written again. A renamed one stays where
    /// it is.
    #[test]
    fn renders_go_by_when_they_were_written() {
        let mut session = session_at(&["run1_lake.png", "run2_lake.png", "run3_lake.png"], 0);
        assert_eq!(versions(&session), ["run3", "run2", "run1"], "not known");
        let files = session.files.clone();
        let read = |folder: &str, times: [u64; 3]| Listing {
            place: Place::Folder(folder.into()),
            folders: Vec::new(),
            recent: Vec::new(),
            images: files
                .iter()
                .zip(times)
                .map(|(path, modified)| ImageFile {
                    path: path.clone(),
                    size: 1,
                    modified,
                })
                .collect::<Vec<_>>()
                .into(),
            error: None,
        };
        let next_to_it = |session: &Session| session.wanted().contains(&files[2]);
        assert!(!next_to_it(&session));
        session.read_times(&read("sets", [2, 3, 1]));
        assert_eq!(versions(&session), ["run2", "run1", "run3"]);
        assert!(next_to_it(&session), "decoded for the next step");
        session.read_times(&read("elsewhere", [1, 2, 3]));
        assert_eq!(versions(&session), ["run2", "run1", "run3"]);
        session.moved(&files[1], &PathBuf::from("sets").join("run9_lake.png"));
        assert_eq!(versions(&session), ["run9", "run1", "run3"]);
        session.read_times(&read("sets", [2, 3, 4]));
        assert_eq!(versions(&session)[0], "run3");
    }

    #[test]
    fn pins_keep_their_numbers_and_belong_to_one_size() {
        let mut session = session_with(1);
        let size = [100, 50];
        assert!(session.pin([1, 1], size));
        assert!(session.pin([2, 2], size));
        assert!(!session.pin([2, 2], size), "a pixel is pinned once");
        assert!(session.pin([3, 3], size));
        session.unpin(2);
        assert!(session.pin([4, 4], size));
        let numbers: Vec<(u8, [u32; 2])> = session
            .pins
            .iter()
            .map(|pin| (pin.number, pin.at))
            .collect();
        assert_eq!(numbers, [(1, [1, 1]), (2, [4, 4]), (3, [3, 3])]);
        for index in 0..10 {
            session.pin([10 + index, 0], size);
        }
        assert_eq!(session.pins.len(), MAX_PINS);

        // Another size hides them; pinning there starts over, but only
        // inside that image.
        assert!(session.pins_for([50, 100]).is_empty());
        assert_eq!(session.pins_for(size).len(), MAX_PINS);
        assert!(!session.pin([60, 0], [50, 100]));
        assert!(!session.pin([0, 100], [50, 100]));
        assert_eq!(session.pins_for(size).len(), MAX_PINS);
        assert!(session.pin([0, 0], [50, 100]));
        assert_eq!(session.pins_for([50, 100]).len(), 1);
        assert!(session.pins_for(size).is_empty());
    }

    fn paths(session: &Session) -> Vec<PathBuf> {
        session.marks().into_iter().map(Path::to_owned).collect()
    }

    #[test]
    fn marks_stay_while_stepping_and_stop_at_eight() {
        let mut session = session_with(10);
        session.page = Page::Image;
        for _ in 0..9 {
            session.toggle_mark();
            session.step(1);
        }
        assert_eq!(session.mark_count(), MAX_IMAGES);
        assert!(!session.toggle_mark(), "a ninth mark is refused");
        session.go_to(3);
        assert_eq!(session.mark_letter(Path::new("03.png")), Some('D'));
        assert!(session.toggle_mark());
        assert_eq!(session.mark_count(), MAX_IMAGES - 1);
        assert_eq!(session.mark_letter(Path::new("03.png")), None);
        // Letters follow the order: the fifth image is now D.
        assert_eq!(session.mark_letter(Path::new("04.png")), Some('D'));
    }

    #[test]
    fn unmarking_the_last_ends_the_comparison() {
        let mut session = session_with(3);
        session.page = Page::Image;
        assert!(session.toggle_mark_of(Path::new("01.png")));
        assert_eq!(session.mark_count(), 1);
        assert!(session.toggle_mark_of(Path::new("01.png")));
        assert!(session.comparison.is_none());
        assert!(session.marks().is_empty());
    }

    #[test]
    fn c_compares_the_marks_or_the_other_format() {
        let mut session = Session::new(Viewing::default());
        session.files = ["01a.jxr", "01a.avif", "01b.png", "02.png"]
            .map(PathBuf::from)
            .to_vec();
        session.page = Page::Image;
        session.index = 0;
        // Nothing marked: the current image and its other format, now
        // marked.
        assert!(session.start_comparing());
        assert_eq!(session.page, Page::Compare);
        assert_eq!(paths(&session), ["01a.jxr", "01a.avif"].map(PathBuf::from));
        assert_eq!(session.mark_letter(Path::new("01a.avif")), Some('B'));

        // Without another format, the next image; at the end, the previous.
        session.clear_marks();
        assert_eq!(session.page, Page::Image);
        session.index = 2;
        session.start_comparing();
        assert_eq!(paths(&session), ["01b.png", "02.png"].map(PathBuf::from));
        session.clear_marks();
        session.index = 3;
        session.start_comparing();
        assert_eq!(paths(&session), ["02.png", "01b.png"].map(PathBuf::from));

        // Marked images, in the order marked, keep their labels.
        session.clear_marks();
        for path in ["02.png", "01a.jxr", "01b.png"] {
            session.toggle_mark_of(Path::new(path));
        }
        session.comparison.as_mut().unwrap().images[0].label = "kept".to_owned();
        session.page = Page::Image;
        assert!(session.start_comparing());
        assert_eq!(
            paths(&session),
            ["02.png", "01a.jxr", "01b.png"].map(PathBuf::from)
        );
        assert_eq!(session.comparison.as_ref().unwrap().images[0].label, "kept");

        // In the compare view, its images are wanted first, then the image
        // view's.
        session.index = 1;
        assert_eq!(&session.wanted()[..3], &paths(&session)[..]);
        assert_eq!(session.wanted()[3..], [PathBuf::from("01a.avif")]);
    }

    #[test]
    fn one_mark_is_compared_with_the_current_image_or_its_partner() {
        let mut session = session_with(5);
        session.page = Page::Image;
        session.index = 1;
        session.toggle_mark();
        session.go_to(3);
        assert!(session.start_comparing());
        assert_eq!(paths(&session), ["01.png", "03.png"].map(PathBuf::from));
        // On the marked image itself, its partner.
        session.clear_marks();
        session.go_to(1);
        session.toggle_mark();
        session.start_comparing();
        assert_eq!(paths(&session), ["01.png", "02.png"].map(PathBuf::from));
    }

    #[test]
    fn marks_stay_in_another_folder() {
        let mut session = session_with(3);
        session.folder = Some(PathBuf::from("x"));
        session.toggle_mark_of(Path::new("00.png"));
        session.view(Some(PathBuf::from("y")), vec![PathBuf::from("y/1.png")], 0);
        assert_eq!(paths(&session), [PathBuf::from("00.png")]);
        assert_eq!(session.page, Page::Image);
    }

    #[test]
    fn a_new_capture_keeps_the_current_image() {
        let mut session = session_with(3);
        session.index = 1;
        let mut files = session.files.clone();
        files.insert(0, PathBuf::from("new.png"));
        session.refresh_files(files);
        assert_eq!(session.current(), Some(Path::new("01.png")));
        assert_eq!(session.index, 2);
    }

    #[test]
    fn a_lone_image_has_nothing_to_compare_with() {
        let mut session = session_with(1);
        session.page = Page::Image;
        assert!(!session.start_comparing());
        assert_eq!(session.page, Page::Image);
        assert!(session.comparison.is_none());
        assert_eq!(session.start_comparing_missing(), Some(Missing::Partner));
    }

    /// Compare in the top bar is faint exactly when C would do nothing,
    /// and says why.
    #[test]
    fn compare_missing_says_what_c_would_do() {
        let mut session = session_with(3);
        let files = session.files.clone();
        let first = Some(files[0].as_path());
        let missing = |session: &Session, current, files: &[PathBuf]| {
            let missing = session.compare_missing(current, files.len());
            assert_eq!(missing, session.to_mark(current, files).err(), "as C does");
            missing
        };
        // Home: no images and no focus, with nothing or one marked.
        assert_eq!(missing(&session, None, &[]), Some(Missing::Image));
        session.toggle_mark_of(&files[0]);
        assert_eq!(missing(&session, None, &[]), Some(Missing::Image));
        // One marked and focused, with a partner beside it.
        assert_eq!(missing(&session, first, &files), None);
        // One marked and alone in its folder.
        assert_eq!(
            missing(&session, first, &files[..1]),
            Some(Missing::Partner)
        );
        session.clear_marks();
        assert_eq!(missing(&session, first, &files), None);
        assert_eq!(
            missing(&session, first, &files[..1]),
            Some(Missing::Partner)
        );
        // Two marked: the comparison opens wherever C is pressed.
        session.toggle_mark_of(&files[0]);
        session.toggle_mark_of(&files[1]);
        assert_eq!(missing(&session, None, &[]), None);
    }

    #[test]
    fn settings_go_back_to_where_they_were_opened() {
        let mut session = session_with(2);
        session.page = Page::Image;
        session.open_settings();
        assert_eq!(session.page, Page::Settings);
        session.open_settings();
        session.leave_settings();
        assert_eq!(session.page, Page::Image);
    }

    /// Moved to the Recycle Bin: the next image shows, or the previous at
    /// the end, and moved images leave the comparison.
    #[test]
    fn moved_images_leave_the_folder_and_the_comparison() {
        let mut session = session_with(4);
        session.page = Page::Image;
        let files = session.files.clone();
        session.toggle_mark_of(&files[1]);
        session.toggle_mark_of(&files[3]);
        session.go_to(1);
        session.remove_files(&files[1..2]);
        assert_eq!(
            session.files,
            [&files[0], &files[2], &files[3]].map(Clone::clone)
        );
        assert_eq!(session.current(), Some(files[2].as_path()), "the next one");
        assert_eq!(session.marks(), [files[3].as_path()]);

        session.go_to(2);
        session.remove_files(&files[3..4]);
        assert_eq!(
            session.current(),
            Some(files[2].as_path()),
            "the previous one"
        );
        assert_eq!(session.comparison, None);

        // One moved from the library, before the current image.
        session.remove_files(&files[0..1]);
        assert_eq!(session.current(), Some(files[2].as_path()));
        session.remove_files(&files[2..3]);
        assert!(session.files.is_empty());
        assert_eq!(session.page, Page::Library, "nothing left to show");
    }

    /// Keep moved a file from the temporary folder next to its image: the
    /// comparison and the images being stepped through follow it.
    #[test]
    fn a_kept_file_is_followed_where_it_moved() {
        let image = PathBuf::from("Game").join("a.jxr");
        let trial = PathBuf::from("temp").join("Game").join("a q95.jpg");
        let kept = PathBuf::from("Game").join("conversions").join("a q95.jpg");
        let mut session = Session::new(Viewing::default());
        session.files = vec![trial.clone()];
        session.page = Page::Image;
        assert!(session.compare_pair(&image, &trial));
        session.moved(&trial, &kept);
        assert_eq!(session.files, std::slice::from_ref(&kept));
        assert_eq!(paths(&session), [image.clone(), kept.clone()]);
        let comparison = session.comparison.as_ref().unwrap();
        assert_eq!(
            comparison.align_on_load,
            Some((image.clone(), kept.clone()))
        );

        // An older file of that name was marked already: it stays, once.
        let again = PathBuf::from("temp").join("Game").join("a q95 2.jpg");
        session.toggle_mark_of(&again);
        session.moved(&again, &kept);
        assert_eq!(paths(&session), [image, kept]);
    }

    /// Undo shows the image where it was, in the folder being stepped
    /// through; one from elsewhere is left to be opened.
    #[test]
    fn an_image_put_back_shows_where_it_was() {
        let folder = PathBuf::from("captures");
        let mut session = Session::new(Viewing::default());
        session.folder = Some(folder.clone());
        session.files = ["a.png", "b.png", "c.png"]
            .map(|name| folder.join(name))
            .to_vec();
        session.page = Page::Image;
        let files = session.files.clone();
        session.go_to(1);
        session.remove_files(&files[1..2]);
        assert_eq!(session.current(), Some(files[2].as_path()));

        assert!(session.put_back(&files[1]));
        assert_eq!(session.files, files);
        assert_eq!(session.current(), Some(files[1].as_path()));
        assert!(!session.put_back(Path::new("elsewhere/d.png")));
        assert_eq!(session.files, files);
    }

    /// Settings opened from Compare, then the Compare tab: going back
    /// still reaches the page Compare was first opened from.
    #[test]
    fn going_back_between_compare_and_settings_ends() {
        let mut session = session_with(2);
        session.page = Page::Library;
        session.show_compare();
        session.open_settings();
        session.show_compare();
        session.leave_compare();
        assert_eq!(session.page, Page::Library);

        // Settings first: Compare goes back where Settings would have.
        session.page = Page::Image;
        session.open_settings();
        session.show_compare();
        session.leave_compare();
        assert_eq!(session.page, Page::Image);
    }

    /// Compare on a finished tool's notice: the image and its output, as a
    /// split, with other marks kept.
    #[test]
    fn a_tool_output_is_compared_with_its_image() {
        use crate::compare::Layout;
        let mut session = session_with(4);
        session.page = Page::Image;
        for index in 0..3 {
            session.toggle_mark_of(&session.files[index].clone());
        }
        let image = session.files[1].clone();
        let output = PathBuf::from("out/01.avif");
        assert!(session.compare_pair(&image, &output));
        assert_eq!(session.page, Page::Compare);
        assert_eq!(session.mark_count(), 4);
        let comparison = session.comparison.as_ref().unwrap();
        assert_eq!(comparison.layout_shown(), Layout::Split);
        let sides = comparison
            .sides()
            .map(|index| comparison.images[index].path.clone());
        assert_eq!(sides, [image.clone(), output.clone()]);
        assert_eq!(comparison.align_on_load, Some((image, output)));

        // With room for only one of the two, neither is marked.
        let mut session = session_with(MAX_IMAGES + 1);
        session.page = Page::Image;
        for index in 0..MAX_IMAGES - 1 {
            session.toggle_mark_of(&session.files[index].clone());
        }
        let image = session.files[MAX_IMAGES].clone();
        assert!(!session.compare_pair(&image, Path::new("out/x.avif")));
        assert_eq!(session.mark_count(), MAX_IMAGES - 1);
        assert_eq!(session.page, Page::Image);
    }

    /// Compare on a second conversion's notice keeps the first one's images
    /// in the comparison. Difference still measures the copy against the
    /// image it was made from.
    #[test]
    fn a_conversion_is_measured_against_its_own_image() {
        let captures = [
            ("lake.jxr", "lake.jpg"),
            ("harbor.jxr", "harbor.jpg"),
            // The first again, with other settings.
            ("lake.jxr", "lake q90.avif"),
        ];
        // A tool may write the only JPEG XR.
        let chart = [("chart.png", "chart.jxr")];
        for conversions in [&captures[..], &chart] {
            let mut session = session_with(0);
            for (image, output) in conversions {
                assert!(session.compare_pair(Path::new(image), Path::new(output)));
                let comparison = session.comparison.as_ref().unwrap();
                let (original, _) = comparison.original();
                assert_eq!(comparison.images[original].path, Path::new(image));
            }
        }
    }

    #[test]
    fn same_size_keeps_the_view() {
        let mut session = session_with(2);
        session.viewport = Viewport::Zoomed {
            scale: 2.0,
            center: [10.0, 10.0],
        };
        session.inspect_at = Some([5, 5]);
        session.image_changed(Some([100, 100]), [100, 100]);
        assert!(!session.viewport.is_fit());
        assert_eq!(session.inspect_at, Some([5, 5]));
        session.image_changed(Some([100, 100]), [200, 100]);
        assert!(session.viewport.is_fit());
        assert_eq!(session.inspect_at, None);
    }
}
