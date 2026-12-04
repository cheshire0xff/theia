//! What the user has open and how they are looking at it.

use std::io;
use std::path::{Path, PathBuf};

use theia_core::color::{ProfilePreset, Viewing};

use crate::compare::{Comparison, MAX_IMAGES};
use crate::folder;
use crate::viewport::{Area, Viewport};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    /// The start page, with the navigation sidebar. The library grid comes
    /// in step 7.
    Start,
    Image,
    Compare,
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
    /// The folder being stepped through.
    pub folder: Option<PathBuf>,
    /// Its images in name order, or the one file opened.
    pub files: Vec<PathBuf>,
    pub index: usize,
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
    /// Images marked for comparing, in the order marked. They stay while
    /// stepping.
    pub marks: Vec<PathBuf>,
    /// The comparison the compare view shows, kept when going back to the
    /// image view.
    pub comparison: Option<Comparison>,
    /// The compare view keeps its own details, open or not, and tab.
    pub compare_details_open: bool,
    pub compare_tab: CompareTab,
    /// Whether the Images tab lists the folder's images to add.
    pub compare_adding: bool,
}

impl Session {
    pub fn new(viewing: Viewing) -> Self {
        Self {
            page: Page::Start,
            folder: None,
            files: Vec::new(),
            index: 0,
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
            marks: Vec::new(),
            comparison: None,
            compare_details_open: false,
            compare_tab: CompareTab::Inspect,
            compare_adding: false,
        }
    }

    pub fn current(&self) -> Option<&Path> {
        self.files.get(self.index).map(PathBuf::as_path)
    }

    /// Open a file, or a folder at its first image, in the image view.
    pub fn open(&mut self, path: &Path) -> io::Result<()> {
        if path.is_dir() {
            let files = folder::list_images(path)?;
            if files.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{} has no images Theia can open", path.display()),
                ));
            }
            self.set_files(Some(path.to_owned()), files, 0);
        } else {
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty());
            let mut files = match parent {
                Some(parent) => folder::list_images(parent).unwrap_or_default(),
                None => Vec::new(),
            };
            // An unlisted file, such as one with an unusual extension, is
            // still opened on its own.
            let index = match files.iter().position(|file| same_file(file, path)) {
                Some(index) => index,
                None => {
                    files = vec![path.to_owned()];
                    0
                }
            };
            self.set_files(parent.map(Path::to_owned), files, index);
        }
        self.page = Page::Image;
        Ok(())
    }

    fn set_files(&mut self, folder: Option<PathBuf>, files: Vec<PathBuf>, index: usize) {
        // Marks belong to a folder; the comparison stays.
        if folder != self.folder {
            self.marks.clear();
        }
        self.folder = folder;
        self.files = files;
        self.index = index;
        self.viewport = Viewport::Fit;
        self.show_as = None;
        self.inspect_at = None;
    }

    /// Step through the folder, staying within it.
    pub fn step(&mut self, by: isize) {
        if self.files.is_empty() {
            return;
        }
        let last = self.files.len() as isize - 1;
        self.go_to((self.index as isize + by).clamp(0, last) as usize);
    }

    pub fn go_to(&mut self, index: usize) {
        if index < self.files.len() && index != self.index {
            self.index = index;
            self.show_as = None;
        }
    }

    /// The paths to keep decoded, most wanted first: in the compare view,
    /// the images on screen, then the comparison's others; then the
    /// current image, the next and the previous for stepping (FR-4.3).
    pub fn wanted(&self) -> Vec<PathBuf> {
        let mut wanted = Vec::with_capacity(3);
        if self.page == Page::Compare
            && let Some(comparison) = &self.comparison
        {
            let on_screen = comparison.on_screen();
            let others = (0..comparison.images.len()).filter(|index| !on_screen.contains(index));
            for index in on_screen.iter().copied().chain(others) {
                wanted.push(comparison.images[index].path.clone());
            }
            // Going back shows the image at once.
            if let Some(current) = self.current()
                && !wanted.iter().any(|path| path == current)
            {
                wanted.push(current.to_owned());
            }
            return wanted;
        }
        for offset in [0isize, 1, -1] {
            let index = self.index as isize + offset;
            if let Some(path) = usize::try_from(index)
                .ok()
                .and_then(|index| self.files.get(index))
                && !wanted.contains(path)
            {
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
    pub fn is_marked(&self, path: &Path) -> bool {
        self.marks.iter().any(|marked| marked == path)
    }

    /// Mark the current image for comparing, or unmark it. A ninth mark is
    /// refused. Returns whether the marks changed.
    pub fn toggle_mark(&mut self) -> bool {
        let Some(current) = self.current().map(Path::to_owned) else {
            return false;
        };
        if self.is_marked(&current) {
            self.marks.retain(|marked| *marked != current);
        } else if self.marks.len() < MAX_IMAGES {
            self.marks.push(current);
        } else {
            return false;
        }
        true
    }

    /// The image to compare the current one with when nothing is marked:
    /// the one with the same name in another format, or else the next
    /// image, or the previous one at the end.
    fn partner(&self) -> Option<PathBuf> {
        let current = self.current()?;
        let stem = current.file_stem()?;
        let same_name = self
            .files
            .iter()
            .find(|file| *file != current && file.file_stem() == Some(stem));
        same_name
            .or_else(|| self.files.get(self.index + 1))
            .or_else(|| {
                self.index
                    .checked_sub(1)
                    .and_then(|index| self.files.get(index))
            })
            .cloned()
    }

    /// Compare the marked images in the order marked, or with nothing
    /// marked the current image and its partner. One marked image is
    /// compared with the current one, or with its partner while it is the
    /// current one. A comparison of the same
    /// images is taken up again, labels and alignment kept. Returns whether
    /// the compare view opened.
    pub fn start_comparing(&mut self) -> bool {
        let paths = match self.marks.as_slice() {
            [] => match (self.current(), self.partner()) {
                (Some(current), Some(partner)) => vec![current.to_owned(), partner],
                _ => return false,
            },
            [marked] => {
                let other = match self.current() {
                    Some(current) if current != marked => Some(current.to_owned()),
                    _ => self.partner(),
                };
                match other {
                    Some(other) => vec![marked.clone(), other],
                    None => return false,
                }
            }
            _ => self.marks.clone(),
        };
        let same = self
            .comparison
            .as_ref()
            .is_some_and(|comparison| comparison.holds_exactly(&paths));
        if !same {
            self.comparison = Comparison::new(paths);
        }
        if self.comparison.is_some() {
            self.page = Page::Compare;
        }
        self.comparison.is_some()
    }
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

    fn session_with(count: usize) -> Session {
        let mut session = Session::new(Viewing::default());
        session.files = (0..count)
            .map(|index| PathBuf::from(format!("{index:02}.png")))
            .collect();
        session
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

    #[test]
    fn marks_stay_while_stepping_and_stop_at_eight() {
        let mut session = session_with(10);
        session.page = Page::Image;
        for _ in 0..9 {
            session.toggle_mark();
            session.step(1);
        }
        assert_eq!(session.marks.len(), MAX_IMAGES);
        assert!(!session.toggle_mark(), "a ninth mark is refused");
        session.go_to(3);
        assert!(session.toggle_mark());
        assert_eq!(session.marks.len(), MAX_IMAGES - 1);
        assert!(!session.is_marked(Path::new("03.png")));
    }

    #[test]
    fn c_compares_the_marks_or_the_other_format() {
        let mut session = Session::new(Viewing::default());
        session.files = ["01a.jxr", "01a.avif", "01b.png", "02.png"]
            .map(PathBuf::from)
            .to_vec();
        session.page = Page::Image;
        session.index = 0;
        assert!(session.start_comparing());
        assert_eq!(session.page, Page::Compare);
        let paths = |session: &Session| {
            session
                .comparison
                .as_ref()
                .unwrap()
                .images
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&session), ["01a.jxr", "01a.avif"].map(PathBuf::from));

        // Without another format, the next image; at the end, the previous.
        session.index = 2;
        session.start_comparing();
        assert_eq!(paths(&session), ["01b.png", "02.png"].map(PathBuf::from));
        // The same two images again are the same comparison.
        session.index = 3;
        session.start_comparing();
        assert_eq!(paths(&session), ["01b.png", "02.png"].map(PathBuf::from));
        session.comparison = None;
        session.start_comparing();
        assert_eq!(paths(&session), ["02.png", "01b.png"].map(PathBuf::from));

        // Marks, in the order marked; the same images keep their labels.
        session.marks = ["02.png", "01a.jxr", "01b.png"].map(PathBuf::from).to_vec();
        session.start_comparing();
        assert_eq!(paths(&session), session.marks);
        session.comparison.as_mut().unwrap().images[0].label = "kept".to_owned();
        session.page = Page::Image;
        session.start_comparing();
        assert_eq!(session.comparison.as_ref().unwrap().images[0].label, "kept");

        // In the compare view, its images are wanted first, then the image
        // view's.
        session.index = 1;
        assert_eq!(&session.wanted()[..3], &session.marks[..]);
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
        let paths = |session: &Session| {
            session
                .comparison
                .as_ref()
                .unwrap()
                .images
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(&session), ["01.png", "03.png"].map(PathBuf::from));
        // On the marked image itself, its partner.
        session.page = Page::Image;
        session.go_to(1);
        session.start_comparing();
        assert_eq!(paths(&session), ["01.png", "02.png"].map(PathBuf::from));
    }

    #[test]
    fn marks_clear_in_another_folder() {
        let mut session = session_with(3);
        session.folder = Some(PathBuf::from("x"));
        session.marks = vec![PathBuf::from("00.png")];
        session.set_files(Some(PathBuf::from("x")), session.files.clone(), 1);
        assert_eq!(session.marks.len(), 1, "the same folder keeps them");
        session.set_files(Some(PathBuf::from("y")), session.files.clone(), 0);
        assert!(session.marks.is_empty());
    }

    #[test]
    fn a_lone_image_has_nothing_to_compare_with() {
        let mut session = session_with(1);
        session.page = Page::Image;
        assert!(!session.start_comparing());
        assert_eq!(session.page, Page::Image);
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
