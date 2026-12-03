//! What the user has open and how they are looking at it.

use std::io;
use std::path::{Path, PathBuf};

use theia_core::color::{ProfilePreset, Viewing};

use crate::folder;
use crate::viewport::{Area, Viewport};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    /// The start page, with the navigation sidebar. The library grid comes
    /// in step 7.
    Start,
    Image,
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

    /// The paths to keep decoded, most wanted first: the current image,
    /// then the next and the previous for stepping (FR-4.3).
    pub fn wanted(&self) -> Vec<PathBuf> {
        let mut wanted = Vec::with_capacity(3);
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
