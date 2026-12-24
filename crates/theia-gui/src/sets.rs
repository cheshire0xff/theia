//! A folder's sets (FR-6.5): images kept together for comparing, in one
//! small file beside them. The crate theia-sets says how it is written;
//! the watcher's thread reads and writes it (watcher.rs), and the views show
//! what it last had.
//!
//! Compare shows a set in place of the marks, which wait until it closes. A
//! saved set changes only when it is saved again, labeled or removed.
//! Comparing marks that are a set's images is comparing that set.

use std::path::{Path, PathBuf};

use theia_sets::{Change, Image, Set};

use crate::compare::{Comparison, MAX_CANDIDATES, MAX_IMAGES};
use crate::folder::{file_name, natural_order};
use crate::library::Place;
use crate::session::{Page, Session};

/// A folder's sets, as its file had them when it was last read.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FolderSets {
    pub folder: PathBuf,
    /// In the order of their first image's name.
    pub sets: Vec<SetHere>,
    /// Why the file can't be read, or why it doesn't have the last change.
    pub problem: Option<String>,
    /// Whether the file can be read, and so changed.
    pub readable: bool,
}

/// A set with two images or more that are there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SetHere {
    /// As the file has it, by which a change finds it.
    pub kept: Set,
    /// Those of its images that are there.
    pub images: Vec<Image>,
}

impl SetHere {
    fn first(&self) -> &Path {
        &self.images[0].path
    }

    fn has_only(&self, comparison: &Comparison) -> bool {
        let mut images = self.images.iter();
        self.images.len() == comparison.images.len()
            && images.all(|image| comparison.contains(&image.path))
    }
}

impl FolderSets {
    /// Read a folder's sets, which looks for each of their images.
    pub fn read(folder: &Path) -> Self {
        let (kept, problem) = match theia_sets::read(folder) {
            Ok(sets) => (sets, None),
            Err(problem) => (Vec::new(), Some(problem)),
        };
        let mut sets: Vec<SetHere> = kept
            .into_iter()
            .filter_map(|kept| {
                let there = kept.images.iter().filter(|image| image.path.is_file());
                let images: Vec<Image> = there.take(MAX_IMAGES).cloned().collect();
                (images.len() >= *theia_sets::IMAGES.start()).then_some(SetHere { kept, images })
            })
            .collect();
        sets.sort_by(|a, b| natural_order(&file_name(a.first()), &file_name(b.first())));
        Self {
            folder: folder.to_owned(),
            sets,
            readable: problem.is_none(),
            problem,
        }
    }
}

/// What the session has of sets.
#[derive(Debug, Default)]
pub struct Sets {
    /// Those of the folder at hand.
    pub here: FolderSets,
    /// The one Compare shows in place of the marks.
    open: Option<OpenSet>,
    /// The one last compared, or gone through in the image view.
    pub last: Option<Set>,
    /// For the watcher to write, oldest first.
    changes: Vec<Change>,
    /// Whether the last step from set to set went back: the next one that
    /// way is decoded ahead.
    back: bool,
}

#[derive(Debug)]
struct OpenSet {
    folder: PathBuf,
    /// As its file has it, or will once the changes made are written.
    kept: Set,
    /// The marks, which wait until it closes.
    marks: Option<Comparison>,
}

impl Sets {
    /// The set an image is in. In several, it is in the one last compared or
    /// gone through, or else in the first.
    pub fn with(&self, image: &Path) -> Option<usize> {
        let sets = self.here.sets.iter().enumerate();
        let has = |set: &SetHere| set.images.iter().any(|other| other.path == image);
        let is_last = |set: &SetHere| self.last.as_ref().is_some_and(|last| last.is(&set.kept));
        let mut found = sets.filter(|(_, set)| has(set));
        let last = found.clone().find(|(_, set)| is_last(set));
        last.or_else(|| found.next()).map(|(at, _)| at)
    }

    /// Add an image to those Compare shows. One the open set has, such as
    /// one taken out before, has its label again.
    pub fn add(&self, comparison: &mut Comparison, image: PathBuf) {
        let open = self.open.as_ref();
        let label = open.and_then(|open| open.kept.label_of(&image));
        if comparison.add(image.clone()) {
            comparison.set_label(&image, label.unwrap_or_default());
        }
    }

    /// The marks that wait while Compare shows a set.
    pub fn marks_waiting(&mut self) -> Option<&mut Option<Comparison>> {
        self.open.as_mut().map(|open| &mut open.marks)
    }
}

impl Session {
    /// The folder whose sets the page shows: the library's at `place`, the
    /// one stepped through in the image view, or the comparison's.
    pub fn sets_folder(&self, place: &Place) -> Option<PathBuf> {
        match (self.page_or_behind(), place) {
            (Page::Library, Place::Folder(folder)) => Some(folder.clone()),
            (Page::Image, _) => self.folder.clone(),
            (Page::Compare, _) => self.set_folder(self.comparison.as_ref()?),
            _ => None,
        }
    }

    /// The page, or while Settings shows, the one it was opened from.
    fn page_or_behind(&self) -> Page {
        match self.page {
            Page::Settings => self.settings_from,
            page => page,
        }
    }

    /// The folder that keeps a set of these images: the open set's, if it
    /// holds them all.
    pub fn set_folder(&self, comparison: &Comparison) -> Option<PathBuf> {
        let mut images = comparison.images.iter().map(|entry| entry.path.as_path());
        let open = self.sets.open.as_ref().map(|open| &open.folder);
        let open = open.filter(|folder| images.clone().all(|image| image.starts_with(folder)));
        open.cloned()
            .or_else(|| theia_sets::folder_of(images.by_ref()))
    }

    /// The sets of the comparison's folder; none until they are read.
    pub fn sets_beside(&self, comparison: &Comparison) -> &[SetHere] {
        let here = &self.sets.here;
        if self.set_folder(comparison).as_ref() == Some(&here.folder) {
            &here.sets
        } else {
            &[]
        }
    }

    /// The set that has these images and no others.
    pub fn saved_at(&self, comparison: &Comparison) -> Option<usize> {
        let sets = self.sets_beside(comparison);
        let open = self.sets.open.as_ref();
        let is_open = |set: &SetHere| open.is_some_and(|open| open.kept.is(&set.kept));
        // Two can be alike once an image of one is gone.
        sets.iter()
            .position(|set| is_open(set) && set.has_only(comparison))
            .or_else(|| sets.iter().position(|set| set.has_only(comparison)))
    }

    /// The set `by` places on, 1 for the next. Images that aren't a set
    /// stand where their first one would.
    pub fn set_beside(&self, comparison: &Comparison, by: isize) -> Option<usize> {
        let sets = self.sets_beside(comparison);
        let to = self.saved_at(comparison).map_or_else(
            || {
                let first = file_name(&comparison.images[0].path);
                let before =
                    |set: &&SetHere| natural_order(&file_name(set.first()), &first).is_le();
                let place = sets.iter().take_while(before).count();
                place.checked_add_signed(by.min(0))
            },
            |at| at.checked_add_signed(by),
        )?;
        (to < sets.len()).then_some(to)
    }

    /// Show a set of the folder at hand in Compare. The marks wait.
    pub fn open_set(&mut self, at: usize) {
        self.close_set();
        let Some(set) = self.sets.here.sets.get(at) else {
            return;
        };
        let Some(comparison) = Comparison::of_set(&set.images) else {
            return;
        };
        self.sets.open = Some(OpenSet {
            folder: self.sets.here.folder.clone(),
            kept: set.kept.clone(),
            marks: self.comparison.replace(comparison),
        });
        self.sets.back = false;
        self.show_compare();
    }

    /// Go from what Compare shows to the set `by` places on, looking at it
    /// the same way. Returns whether there is one.
    pub fn go_to_set(&mut self, comparison: &mut Comparison, by: isize) -> bool {
        self.keep_labels(comparison);
        let to = self.set_beside(comparison, by);
        let Some(set) = to.and_then(|at| self.sets.here.sets.get(at)) else {
            return false;
        };
        let Some(next) = comparison.with_set(&set.images) else {
            return false;
        };
        let folder = self.sets.here.folder.clone();
        let kept = set.kept.clone();
        let shown = std::mem::replace(comparison, next);
        let marks = match self.sets.open.take() {
            Some(open) => open.marks,
            None => Some(shown),
        };
        self.sets.open = Some(OpenSet {
            folder,
            kept,
            marks,
        });
        self.sets.back = by < 0;
        true
    }

    /// Before each frame: images that are a set are that set, its labels are
    /// kept once they are typed, and it closes when Compare does.
    pub fn settle_set(&mut self, typing: bool) {
        if self.page_or_behind() != Page::Compare {
            self.close_set();
            return;
        }
        let Some(mut comparison) = self.comparison.take() else {
            return;
        };
        if let Some(at) = self.saved_at(&comparison) {
            let kept = &self.sets.here.sets[at].kept;
            let open = self.sets.open.as_ref().map(|open| &open.kept);
            if !open.is_some_and(|open| open.is(kept)) {
                // Just saved, or compared by hand: these marks are the set.
                // Where it has no label, one typed here that no set has yet
                // becomes its own.
                for entry in &mut comparison.images {
                    let label = kept.label_of(&entry.path).unwrap_or_default();
                    let saved = open.and_then(|open| open.label_of(&entry.path));
                    if !label.is_empty() || saved == Some(&entry.label) {
                        label.clone_into(&mut entry.label);
                    }
                }
                self.sets.open = Some(OpenSet {
                    folder: self.sets.here.folder.clone(),
                    kept: kept.clone(),
                    marks: self.sets.open.take().and_then(|open| open.marks),
                });
            }
        }
        if !typing {
            self.keep_labels(&comparison);
        }
        self.comparison = Some(comparison);
    }

    /// The marks are the comparison again.
    pub fn close_set(&mut self) {
        if let Some(comparison) = self.comparison.take_if(|_| self.sets.open.is_some()) {
            self.keep_labels(&comparison);
        }
        if let Some(open) = self.sets.open.take() {
            self.comparison = open.marks;
            self.sets.last = Some(open.kept);
            self.find_versions();
        }
    }

    /// Write the labels that changed on screen, if this is a saved set.
    pub fn keep_labels(&mut self, comparison: &Comparison) {
        let Some(at) = self.saved_at(comparison) else {
            return;
        };
        let kept = &self.sets.here.sets[at].kept;
        let open = self.sets.open.as_mut();
        let Some(open) = open.filter(|open| open.kept.is(kept)) else {
            return;
        };
        let mut new = open.kept.clone();
        for image in &mut new.images {
            let mut shown = comparison.images.iter();
            if let Some(entry) = shown.find(|entry| entry.path == image.path) {
                image.label.clone_from(&entry.label);
            }
        }
        if new != open.kept {
            let old = std::mem::replace(&mut open.kept, new.clone());
            self.sets.changes.push(Change {
                folder: open.folder.clone(),
                old: Some(old),
                new: Some(new),
            });
        }
    }

    /// Save these images as a set: the open one, which had others, or else a
    /// new one.
    pub fn save_set(&mut self, comparison: &Comparison) {
        let Some(folder) = self.set_folder(comparison) else {
            return;
        };
        self.sets.changes.push(Change {
            folder,
            old: self.changed_set(comparison).cloned(),
            new: Some(comparison.as_set()),
        });
    }

    /// Whether saving these images changes the open set.
    pub fn changes_open_set(&self, comparison: &Comparison) -> bool {
        self.changed_set(comparison).is_some()
    }

    /// The open set, if it is still kept and these are images of its folder.
    fn changed_set(&self, comparison: &Comparison) -> Option<&Set> {
        let open = &self.sets.open.as_ref()?.kept;
        let mut sets = self.sets_beside(comparison).iter();
        sets.any(|set| set.kept.is(open)).then_some(open)
    }

    /// Take this set out of its file. Its images stay on screen.
    pub fn remove_set(&mut self, comparison: &Comparison) {
        let Some(at) = self.saved_at(comparison) else {
            return;
        };
        self.sets.changes.push(Change {
            folder: self.sets.here.folder.clone(),
            old: Some(self.sets.here.sets[at].kept.clone()),
            new: None,
        });
    }

    /// The changes made since, for the watcher to write.
    pub fn take_set_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.sets.changes)
    }

    /// The watcher read the sets again. Labels changed in the file, such as
    /// by an agent, show in the open set.
    pub fn sets_read(&mut self, here: FolderSets) {
        if let (Some(open), Some(comparison)) = (&mut self.sets.open, &mut self.comparison)
            && open.folder == here.folder
            && let Some(set) = here.sets.iter().find(|set| set.kept.is(&open.kept))
        {
            for image in &set.kept.images {
                if !open.kept.images.contains(image) {
                    comparison.set_label(&image.path, &image.label);
                }
            }
            open.kept.clone_from(&set.kept);
        }
        self.sets.here = here;
        self.find_versions();
    }

    /// The images to decode ahead while going from set to set: those of the
    /// next one, the way last gone, that Compare would put on screen.
    pub(crate) fn next_set(&self, comparison: &Comparison) -> &[Image] {
        let by = if self.sets.back { -1 } else { 1 };
        let open = self.sets.open.as_ref();
        let next = open.and_then(|_| self.set_beside(comparison, by));
        let images = next.map_or(&[][..], |at| &self.sets.here.sets[at].images);
        &images[..images.len().min(MAX_CANDIDATES)]
    }
}

#[cfg(test)]
mod tests {
    use theia_core::color::Viewing;

    use super::*;

    /// A folder of empty files and its sets, as the watcher's thread writes
    /// and reads them, and a session in its image view.
    struct Coast {
        folder: PathBuf,
        session: Session,
    }

    impl Drop for Coast {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.folder).ok();
        }
    }

    impl Coast {
        fn new(name: &str, files: &[&str]) -> Self {
            let folder =
                std::env::temp_dir().join(format!("theia-sets-{name}-{}", std::process::id()));
            std::fs::remove_dir_all(&folder).ok();
            std::fs::create_dir_all(&folder).unwrap();
            let paths: Vec<PathBuf> = files.iter().map(|file| folder.join(file)).collect();
            for path in &paths {
                std::fs::write(path, b"").unwrap();
            }
            let mut session = Session::new(Viewing::default());
            session.view(Some(folder.clone()), paths, 0);
            Self { folder, session }
        }

        fn set(&self, images: &[(&str, &str)]) -> Set {
            let images = images.iter().map(|(file, label)| Image {
                path: self.folder.join(file),
                label: (*label).to_owned(),
            });
            Set {
                images: images.collect(),
            }
        }

        /// Keep a set as theia-cli does, behind Theia's back.
        fn keep(&self, images: &[(&str, &str)]) {
            let change = Change {
                folder: self.folder.clone(),
                old: None,
                new: Some(self.set(images)),
            };
            change.write().unwrap();
        }

        /// A frame, what the watcher then does, and the next frame.
        fn settle(&mut self) -> &mut Self {
            self.session.settle_set(false);
            for change in self.session.take_set_changes() {
                change.write().unwrap();
            }
            let here = FolderSets::read(&self.folder);
            self.session.sets_read(here);
            self.session.settle_set(false);
            self
        }

        /// The file's sets: "a.png b.png=DLSS 5".
        fn file(&self) -> Vec<String> {
            let sets = theia_sets::read(&self.folder).unwrap();
            let sets = sets.iter().map(|set| in_words(&set.images));
            sets.collect()
        }

        /// What Compare shows, in the same words, or nothing elsewhere.
        fn compared(&self) -> String {
            if self.session.page != Page::Compare {
                return String::new();
            }
            in_words(&self.session.comparison.as_ref().unwrap().as_set().images)
        }

        fn marks(&self) -> Vec<String> {
            self.session.marks().into_iter().map(file_name).collect()
        }

        /// Work on the comparison as Compare does, out of the session.
        fn compare<R>(&mut self, act: impl FnOnce(&mut Session, &mut Comparison) -> R) -> R {
            let mut comparison = self.session.comparison.take().unwrap();
            let result = act(&mut self.session, &mut comparison);
            self.session.comparison = Some(comparison);
            result
        }

        fn go(&mut self, by: isize) -> bool {
            self.compare(|session, comparison| session.go_to_set(comparison, by))
        }

        fn is_saved(&mut self) -> bool {
            self.compare(|session, comparison| session.saved_at(comparison).is_some())
        }
    }

    fn in_words(images: &[Image]) -> String {
        let images = images.iter().map(|image| {
            let label = if image.label.is_empty() { "" } else { "=" };
            format!("{}{label}{}", file_name(&image.path), image.label)
        });
        images.collect::<Vec<_>>().join(" ")
    }

    const FILES: [&str; 6] = ["1.png", "2.png", "3.png", "4.png", "10.png", "11.png"];

    /// Sets are in the order of their first image, as the folder has them.
    /// Images that aren't there are skipped, and a set needs two.
    #[test]
    fn a_folder_has_the_sets_whose_images_are_there() {
        let coast = Coast::new("read", &FILES);
        coast.keep(&[("10.png", ""), ("11.png", "")]);
        coast.keep(&[("2.png", "on"), ("gone.png", ""), ("1.png", "")]);
        coast.keep(&[("3.png", ""), ("gone.png", "")]);
        let here = FolderSets::read(&coast.folder);
        let sets: Vec<String> = here.sets.iter().map(|set| in_words(&set.images)).collect();
        assert_eq!(sets, ["2.png=on 1.png", "10.png 11.png"]);
        assert_eq!(here.sets[0].kept.images.len(), 3, "the file has all three");
        assert!(here.readable && here.problem.is_none());
        let sets = Sets {
            here,
            ..Sets::default()
        };
        assert_eq!(sets.with(&coast.folder.join("11.png")), Some(1));
        assert_eq!(sets.with(&coast.folder.join("3.png")), None);

        std::fs::write(coast.folder.join(theia_sets::FILE_NAME), "[[set]").unwrap();
        let here = FolderSets::read(&coast.folder);
        assert!(here.sets.is_empty() && !here.readable);
        assert!(here.problem.unwrap().contains("line 1"));
    }

    /// C on an image of a set opens the set. Images added or taken out leave
    /// it as it is until it is saved, and leaving forgets them.
    #[test]
    fn a_set_changes_only_when_it_is_saved() {
        let mut coast = Coast::new("save", &FILES);
        coast.keep(&[("1.png", "off"), ("2.png", "")]);
        coast.settle();
        assert!(coast.session.start_comparing());
        assert_eq!(coast.compared(), "1.png=off 2.png");
        assert!(coast.is_saved());

        let third = coast.folder.join("3.png");
        coast.compare(|_, comparison| comparison.add(third.clone()));
        coast.settle();
        assert!(!coast.is_saved());
        assert_eq!(coast.file(), ["1.png=off 2.png"]);
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.marks(), [""; 0]);
        assert_eq!(coast.file(), ["1.png=off 2.png"]);

        coast.session.start_comparing();
        coast.compare(|session, comparison| {
            comparison.add(third);
            assert!(session.changes_open_set(comparison));
            session.save_set(comparison);
        });
        coast.settle();
        assert_eq!(coast.file(), ["1.png=off 2.png 3.png"]);
        assert!(coast.is_saved());
    }

    /// Marked images saved as a set are the set from then on, not marks. ✕
    /// takes it out of the file, and with its last set the file goes. The
    /// images stay on screen, so it can be saved again.
    #[test]
    fn saving_marks_makes_a_set_and_removing_it_keeps_the_images() {
        let mut coast = Coast::new("remove", &FILES);
        for file in ["3.png", "1.png"] {
            let path = coast.folder.join(file);
            coast.session.toggle_mark_of(&path);
        }
        assert!(coast.session.start_comparing());
        coast.settle();
        assert!(!coast.is_saved() && coast.file().is_empty());
        coast.compare(|session, comparison| {
            assert!(!session.changes_open_set(comparison), "a new one");
            session.save_set(comparison);
        });
        coast.settle();
        assert_eq!(coast.file(), ["3.png 1.png"]);
        assert!(coast.is_saved());

        coast.compare(|session, comparison| session.remove_set(comparison));
        coast.settle();
        assert!(!coast.folder.join(theia_sets::FILE_NAME).exists());
        assert_eq!(coast.compared(), "3.png 1.png");
        coast.compare(|session, comparison| session.save_set(comparison));
        coast.settle();
        assert_eq!(coast.file(), ["3.png 1.png"]);
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.marks(), [""; 0]);
    }

    /// Marks wait while a set shows, and come back as they were.
    #[test]
    fn marks_wait_while_a_set_shows() {
        let mut coast = Coast::new("marks", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.settle();
        let marked = coast.folder.join("4.png");
        coast.session.toggle_mark_of(&marked);
        coast.session.open_set(0);
        assert_eq!(coast.compared(), "1.png 2.png");
        // Settings, opened from Compare, comes back to it.
        coast.session.open_settings();
        coast.settle();
        coast.session.leave_settings();
        assert_eq!(coast.compared(), "1.png 2.png");
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.marks(), ["4.png"]);
        // With something marked, C compares the marks, not a set.
        assert!(coast.session.start_comparing());
        assert_eq!(coast.compared(), "4.png 1.png");
    }

    /// Comparing a set's images by hand is comparing the set, in any order.
    #[test]
    fn marks_that_are_a_sets_images_are_the_set() {
        let mut coast = Coast::new("by hand", &FILES);
        coast.keep(&[("1.png", "off"), ("2.png", "on")]);
        coast.settle();
        for file in ["2.png", "1.png"] {
            let path = coast.folder.join(file);
            coast.session.toggle_mark_of(&path);
        }
        assert!(coast.session.start_comparing());
        coast.settle();
        assert_eq!(coast.compared(), "2.png=on 1.png=off");
        assert!(coast.is_saved());
    }

    /// A tool's result isn't put into the set it was made from: it is
    /// compared with its image on its own, and the next one joins them.
    #[test]
    fn a_tools_results_are_compared_beside_the_set() {
        let mut coast = Coast::new("tool", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "on")]);
        coast.settle();
        coast.session.start_comparing();
        let image = coast.folder.join("2.png");
        for (output, shown) in [
            ("3.png", "2.png 3.png"),
            ("4.png", "2.png 3.png 4.png"),
            ("3.png", "2.png 3.png 4.png"),
        ] {
            let output = coast.folder.join(output);
            assert!(coast.session.compare_pair(&image, &output));
            coast.settle();
            assert_eq!(coast.compared(), shown);
            assert!(!coast.is_saved());
        }
        assert_eq!(coast.file(), ["1.png 2.png=on"]);
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.marks(), ["2.png", "3.png", "4.png"], "as today");

        // With eight marks there is no room for it, and the set stays.
        for more in 0..5 {
            let path = coast.folder.join(format!("more {more}.png"));
            coast.session.toggle_mark_of(&path);
        }
        assert_eq!(coast.marks().len(), 8);
        coast.session.open_set(0);
        let output = coast.folder.join("10.png");
        assert!(!coast.session.compare_pair(&image, &output));
        assert_eq!(coast.compared(), "1.png 2.png=on");
    }

    /// A label is written once it is typed, and those an agent writes show.
    #[test]
    fn labels_go_both_ways() {
        let mut coast = Coast::new("labels", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.settle();
        coast.session.start_comparing();
        let label = |coast: &mut Coast, index: usize, label: &str| {
            coast.compare(|_, comparison| comparison.images[index].label = label.to_owned());
        };
        label(&mut coast, 0, "DL");
        coast.session.settle_set(true);
        assert!(coast.session.take_set_changes().is_empty(), "being typed");
        label(&mut coast, 0, "DLSS off");
        coast.settle();
        assert_eq!(coast.file(), ["1.png=DLSS off 2.png"]);
        coast.settle();
        assert!(coast.session.take_set_changes().is_empty(), "written once");

        // The agent's label shows, also while another is typed.
        coast.keep(&[("1.png", "DLSS off"), ("2.png", "DLSS 5")]);
        label(&mut coast, 0, "typing");
        coast.session.settle_set(true);
        let here = FolderSets::read(&coast.folder);
        coast.session.sets_read(here);
        assert_eq!(coast.compared(), "1.png=typing 2.png=DLSS 5");
        // Typed last, and left at once.
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.file(), ["1.png=typing 2.png=DLSS 5"]);
    }

    /// Images labeled in Compare that turn out to be a set give it their
    /// labels where it has none: once the others are taken out, or when an
    /// agent keeps the same ones meanwhile. Another set's stay its own.
    #[test]
    fn labels_typed_before_it_was_a_set_stay() {
        let mut coast = Coast::new("typed", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        for file in ["1.png", "2.png", "3.png"] {
            let path = coast.folder.join(file);
            coast.session.toggle_mark_of(&path);
        }
        coast.session.start_comparing();
        coast.compare(|_, comparison| comparison.images[0].label = "off".to_owned());
        coast.settle();
        assert_eq!(coast.file(), ["1.png 2.png"]);
        coast.compare(|_, comparison| comparison.remove(2));
        coast.settle().settle();
        assert_eq!(coast.compared(), "1.png=off 2.png");
        assert_eq!(coast.file(), ["1.png=off 2.png"]);

        let third = coast.folder.join("3.png");
        coast.compare(|_, comparison| {
            comparison.add(third);
            comparison.images[2].label = "DLSS 5".to_owned();
        });
        coast.keep(&[("1.png", ""), ("2.png", "on"), ("3.png", "")]);
        coast.settle().settle();
        let wider = "1.png 2.png=on 3.png=DLSS 5";
        assert_eq!(coast.compared(), wider);
        assert_eq!(coast.file(), ["1.png=off 2.png", wider]);
    }

    /// ↓ and ↑ go through the sets in order and stop at the ends. Images that
    /// aren't a set stand among them by their first, and wait like marks.
    #[test]
    fn the_arrows_go_from_set_to_set() {
        let mut coast = Coast::new("step", &FILES);
        coast.keep(&[("10.png", ""), ("11.png", "")]);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.settle();
        for file in ["3.png", "4.png"] {
            let path = coast.folder.join(file);
            coast.session.toggle_mark_of(&path);
        }
        coast.session.start_comparing();
        assert!(coast.go(1));
        assert_eq!(coast.compared(), "10.png 11.png");
        assert!(!coast.go(1), "the last");
        assert!(coast.go(-1));
        assert_eq!(coast.compared(), "1.png 2.png");
        assert!(!coast.go(-1), "the first");
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.marks(), ["3.png", "4.png"]);
        coast.session.start_comparing();
        assert!(coast.go(-1));
        assert_eq!(coast.compared(), "1.png 2.png");
    }

    /// The next set is looked at as the last one was, and read ahead the way
    /// last gone.
    #[test]
    fn the_view_stays_from_set_to_set() {
        let files = [
            "1.png", "2.png", "3.png", "4.png", "5.png", "6.png", "7.png",
        ];
        let mut coast = Coast::new("view", &files);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.keep(&[("3.png", ""), ("4.png", ""), ("5.png", "")]);
        coast.keep(&[("6.png", ""), ("7.png", "")]);
        coast.settle();
        let wanted = |coast: &Coast| {
            let wanted = coast.session.wanted();
            let wanted: Vec<String> = wanted.iter().map(|path| file_name(path)).collect();
            wanted.join(" ")
        };
        coast.session.start_comparing();
        assert_eq!(wanted(&coast), "1.png 2.png 3.png 4.png 5.png");
        assert!(coast.go(1));
        assert_eq!(wanted(&coast), "3.png 4.png 5.png 6.png 7.png 1.png");
        let zoomed = crate::viewport::Viewport::Zoomed {
            scale: 2.0,
            center: [70.0, 30.0],
        };
        coast.compare(|_, comparison| {
            comparison.show_right(2);
            comparison.divider = 0.3;
            comparison.viewport = zoomed;
            comparison.difference = true;
            comparison.options = Some(1);
        });
        assert!(coast.go(1));
        coast.compare(|_, comparison| {
            assert_eq!(comparison.sides(), [0, 1], "it has no third");
            assert_eq!((comparison.divider, comparison.viewport), (0.3, zoomed));
            assert!(comparison.difference && comparison.options.is_none());
        });
        assert!(coast.go(-1));
        assert_eq!(wanted(&coast), "3.png 5.png 4.png 1.png 2.png");
        // Flipping stays on its place, or on the last one there is.
        coast.compare(|_, comparison| {
            assert_eq!(comparison.sides(), [0, 2], "the third again");
            comparison.flip(1);
            comparison.flip_to(2);
        });
        assert!(coast.go(1));
        coast.compare(|_, comparison| {
            assert_eq!((comparison.flipped(), comparison.picked), (Some(1), 1));
        });
    }

    /// An image in the bin leaves the set as it is in the file, where Undo
    /// finds it again. With one left it is no set, and as with marks, Compare
    /// stays on that one.
    #[test]
    fn images_can_go_while_their_set_shows() {
        let mut coast = Coast::new("bin", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", ""), ("3.png", "")]);
        coast.settle();
        let marked = coast.folder.join("4.png");
        coast.session.toggle_mark_of(&marked);
        coast.session.open_set(0);
        for (file, shown, saved) in [("3.png", "1.png 2.png", true), ("1.png", "2.png", false)] {
            let gone = coast.folder.join(file);
            std::fs::remove_file(&gone).unwrap();
            coast.session.remove_files(&[gone]);
            coast.settle();
            assert_eq!(
                (coast.compared().as_str(), coast.is_saved()),
                (shown, saved)
            );
            assert_eq!(coast.file(), ["1.png 2.png 3.png"]);
        }
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(coast.marks(), ["4.png"]);
    }

    /// In the image view a set comes before versions by name.
    #[test]
    fn a_sets_images_are_the_versions_of_each() {
        let mut coast = Coast::new("versions", &["1_lake.png", "2_lake.png", "9.png"]);
        let versions = |coast: &Coast| {
            let versions = coast.session.versions.as_ref().unwrap();
            (versions.label().to_owned(), versions.captions.join(" "))
        };
        coast.settle();
        assert_eq!(versions(&coast).0, "lake");
        coast.keep(&[("1_lake.png", ""), ("9.png", "DLSS 5")]);
        coast.settle();
        let set = ("Set".to_owned(), "1_lake DLSS 5".to_owned());
        assert_eq!(versions(&coast), set);
        coast.session.step_version(1);
        assert_eq!(coast.session.current().map(file_name).unwrap(), "9.png");
        assert_eq!(versions(&coast), set);
        coast.session.go_to(1);
        assert_eq!(versions(&coast).0, "lake");
    }

    /// An image in two sets stays in the one it was reached through, and C
    /// compares that one. So it does once the set has another image, or a new
    /// capture comes first in the folder.
    #[test]
    fn an_image_in_two_sets_stays_in_the_one_shown() {
        let mut coast = Coast::new("two sets", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.keep(&[("1.png", ""), ("3.png", "")]);
        coast.settle();
        let current = |coast: &Coast| coast.session.current().map(file_name).unwrap();
        for (index, other) in [(2, "3.png"), (1, "2.png")] {
            coast.session.go_to(index);
            coast.session.step_version(-1);
            assert_eq!(current(&coast), "1.png");
            assert!(coast.session.start_comparing());
            assert_eq!(coast.compared(), format!("1.png {other}"));
            let fourth = coast.folder.join("4.png");
            coast.compare(|session, comparison| {
                comparison.add(fourth);
                session.save_set(comparison);
            });
            coast.settle();
            coast.session.leave_compare();
            coast.settle();
            assert_eq!(current(&coast), "1.png");
            coast.session.step_version(1);
            assert_eq!(current(&coast), other);
        }
        assert_eq!(coast.file(), ["1.png 2.png 4.png", "1.png 3.png 4.png"]);

        coast.session.go_to(2);
        coast.session.step_version(-1);
        let mut files = coast.session.files.clone();
        files.insert(0, coast.folder.join("0.png"));
        coast.session.refresh_files(files);
        coast.session.step_version(1);
        assert_eq!(current(&coast), "3.png");
    }

    /// Labeling one image leaves the label an agent gave another a moment
    /// before, which Theia hasn't read yet.
    #[test]
    fn a_label_given_meanwhile_stays() {
        let mut coast = Coast::new("meanwhile", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.settle();
        coast.session.start_comparing();
        coast.settle();
        coast.keep(&[("1.png", ""), ("2.png", "on")]);
        coast.compare(|_, comparison| comparison.images[0].label = "off".to_owned());
        coast.settle().settle();
        assert_eq!(coast.file(), ["1.png=off 2.png=on"]);
        assert_eq!(coast.compared(), "1.png=off 2.png=on");
    }

    /// An image taken out of a set and added again keeps its label, also
    /// when the set is saved with another.
    #[test]
    fn an_image_added_again_has_its_label() {
        let mut coast = Coast::new("again", &FILES);
        coast.keep(&[("1.png", "on"), ("2.png", "off")]);
        coast.settle();
        coast.session.start_comparing();
        coast.settle();
        for (add, file) in [
            (&["2.png"][..], "1.png=on 2.png=off"),
            (&["3.png", "2.png"], "1.png=on 3.png 2.png=off"),
        ] {
            coast.compare(|_, comparison| comparison.remove(1));
            coast.settle();
            for name in add {
                let path = coast.folder.join(name);
                coast.compare(|session, comparison| session.sets.add(comparison, path));
            }
            coast.settle();
            if !coast.is_saved() {
                coast.compare(|session, comparison| session.save_set(comparison));
                coast.settle();
            }
            assert_eq!(coast.file(), [file]);
        }
    }

    /// Back from Compare, an image in several sets is in the one it showed
    /// last, in the image view as in the library.
    #[test]
    fn the_set_compare_showed_last_stays() {
        let mut coast = Coast::new("last", &FILES);
        coast.keep(&[("1.png", ""), ("2.png", "")]);
        coast.keep(&[("1.png", ""), ("3.png", "")]);
        coast.settle();
        let strip = |coast: &Coast| coast.session.versions.as_ref().unwrap().captions.join(" ");
        assert_eq!(strip(&coast), "1 2");
        coast.session.start_comparing();
        coast.settle();
        assert!(coast.go(1));
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(strip(&coast), "1 3");
        coast.session.start_comparing();
        assert_eq!(coast.compared(), "1.png 3.png");
        assert!(coast.go(-1));
        coast.session.leave_compare();
        coast.settle();
        assert_eq!(strip(&coast), "1 2");

        // The library, while the image view is on an image of another set.
        coast.keep(&[("10.png", ""), ("11.png", "")]);
        coast.settle();
        coast.session.go_to(4);
        coast.session.page = Page::Library;
        let first = coast.folder.join("1.png");
        let files = coast.session.files.clone();
        assert!(coast.session.compare_at(Some(&first), &files));
        assert!(coast.go(1));
        let shown = coast.compared();
        coast.session.leave_compare();
        coast.settle();
        assert!(coast.session.compare_at(Some(&first), &files));
        assert_eq!(coast.compared(), shown);
    }
}
