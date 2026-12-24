//! A comparison (FR-6.1): up to 8 chosen images, lettered A to H in their
//! order, of which up to 4, the candidates, are compared at once in a
//! split, side by side or a 2×2 grid. docs/design/README.md describes it.
//!
//! The images, their order and their labels are what a set keeps (sets.rs).
//! The rest is how they are being looked at.

use std::path::{Path, PathBuf};

use theia_sets::{Image, Set};

use crate::folder;
use crate::versions::caption_beside;
use crate::viewport::{Area, Placement, Viewport};

pub const MAX_IMAGES: usize = 8;
pub const MAX_CANDIDATES: usize = 4;

/// The images' letters, by their place in the order.
pub fn letter(index: usize) -> char {
    char::from(b'A' + (index.min(25)) as u8)
}

/// The scale that lines up two images when one is a whole multiple of the
/// other's size, such as an upscale: `Some((false, 2))` when the second is
/// twice the first, so the first is shown at 200%; `true` when the first is
/// the larger. `None` for the same size or sizes that aren't multiples.
pub fn multiple(a: [u32; 2], b: [u32; 2]) -> Option<(bool, u32)> {
    let whole = |small: [u32; 2], large: [u32; 2]| {
        let factor = large[0].checked_div(small[0])?;
        (factor >= 2
            && factor as f32 <= Alignment::MAX_SCALE
            && small[0] * factor == large[0]
            && small[1] * factor == large[1])
            .then_some(factor)
    };
    whole(a, b)
        .map(|factor| (false, factor))
        .or_else(|| whole(b, a).map(|factor| (true, factor)))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    /// Two candidates with a divider.
    Split,
    /// Every candidate in its own column.
    Side,
    /// 2×2, for three or four candidates.
    Grid,
}

impl Layout {
    pub const ALL: [Self; 3] = [Self::Split, Self::Side, Self::Grid];

    /// Whether the layout can show this many candidates.
    pub fn fits(self, candidates: usize) -> bool {
        match self {
            Self::Split => candidates >= 2,
            Self::Side => candidates >= 1,
            Self::Grid => (3..=MAX_CANDIDATES).contains(&candidates),
        }
    }

    /// The layout that follows the candidates: one shows alone, two
    /// split, three or four in the grid.
    pub fn for_count(candidates: usize) -> Self {
        match candidates {
            0 | 1 => Self::Side,
            2 => Self::Split,
            _ => Self::Grid,
        }
    }
}

/// Scale and offset that line an image up with the others, such as 150%
/// for a 2560-wide shot beside 3840-wide ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alignment {
    /// 1.0 is 100%.
    pub scale: f32,
    /// Right and down, in the image's own pixels.
    pub offset: [f32; 2],
}

impl Default for Alignment {
    fn default() -> Self {
        Self {
            scale: 1.0,
            offset: [0.0, 0.0],
        }
    }
}

impl Alignment {
    pub const MIN_SCALE: f32 = 0.1;
    pub const MAX_SCALE: f32 = 8.0;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Where an image of `size` lands when the canvas's point `canvas_point`
    /// is shown: images are centered on the canvas, scaled, then moved.
    fn canvas_point(&self, image_point: [f32; 2], size: [u32; 2], canvas: [u32; 2]) -> [f32; 2] {
        std::array::from_fn(|axis| {
            canvas[axis] as f32 / 2.0
                + (image_point[axis] - size[axis] as f32 / 2.0 + self.offset[axis]) * self.scale
        })
    }

    fn image_point(&self, canvas_point: [f32; 2], size: [u32; 2], canvas: [u32; 2]) -> [f32; 2] {
        std::array::from_fn(|axis| {
            (canvas_point[axis] - canvas[axis] as f32 / 2.0) / self.scale + size[axis] as f32 / 2.0
                - self.offset[axis]
        })
    }
}

/// One image of a comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// Whether it is being compared, or left out for now.
    pub candidate: bool,
    /// Shown in place of the file name; empty for none.
    pub label: String,
    pub alignment: Alignment,
}

impl Entry {
    fn new(path: PathBuf, candidate: bool) -> Self {
        Self {
            path,
            candidate,
            label: String::new(),
            alignment: Alignment::default(),
        }
    }
}

/// Why an image is the original, the one the others are measured against.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OriginalBy {
    /// It is the comparison's only JPEG XR.
    OnlyJpegXr,
    /// It is the first image.
    First,
    /// It was opened with a copy made from it: see
    /// [`Comparison::show_pair`].
    Converted,
    /// It was chosen by hand.
    Choice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    /// The images in order, at least one.
    pub images: Vec<Entry>,
    /// The layout chosen, or `None` to follow the candidates.
    pub layout: Option<Layout>,
    /// The split's left and right images, as asked; [`Self::sides`] makes
    /// them two different candidates.
    split: [usize; 2],

    /// Where the split's divider is, as a share of the width.
    pub divider: f32,
    /// Whether one image is shown at a time, in place of the layout.
    pub flipping: bool,
    /// While flipping, the image shown, as a place in [`Self::on_screen`].
    flip_at: usize,
    /// The image the details show.
    pub picked: usize,
    /// The image whose options box is open.
    pub options: Option<usize>,
    /// The shared zoom and pan, over the canvas (FR-6.2).
    pub viewport: Viewport,
    /// The canvas point under the cursor, which the pixel rows read.
    pub inspect_at: Option<[f32; 2]>,
    /// The canvas the viewport was last placed on.
    canvas: Option<[u32; 2]>,
    /// A pane's image area in the last frame, for controls laid out before
    /// the panes, such as the zoom readout.
    pub last_pane: Option<Area>,
    /// An image and a tool's output, to line up by scale once both have
    /// been read: see [`multiple`].
    pub align_on_load: Option<(PathBuf, PathBuf)>,
    /// Whether the images show where they differ from the original
    /// (FR-6.4).
    pub difference: bool,
    /// Whether that was on before: the details keep its section.
    pub difference_seen: bool,
    /// The original when it doesn't follow the usual rule, and why: see
    /// [`Self::original`].
    chosen_original: Option<(usize, OriginalBy)>,
}

impl Comparison {
    /// A comparison of `paths` in order, leaving out repeats and those past
    /// the eighth. The first four are candidates. `None` without paths.
    pub fn new(paths: impl IntoIterator<Item = PathBuf>) -> Option<Self> {
        let mut images: Vec<Entry> = Vec::new();
        for path in paths {
            if images.len() < MAX_IMAGES && !images.iter().any(|entry| entry.path == path) {
                let candidate = images.len() < MAX_CANDIDATES;
                images.push(Entry::new(path, candidate));
            }
        }
        if images.is_empty() {
            return None;
        }
        Some(Self {
            images,
            layout: None,
            split: [0, 1],
            divider: 0.5,
            flipping: false,
            flip_at: 0,
            picked: 0,
            options: None,
            viewport: Viewport::Fit,
            inspect_at: None,
            canvas: None,
            last_pane: None,
            align_on_load: None,
            difference: false,
            difference_seen: false,
            chosen_original: None,
        })
    }

    /// A set's images with their labels. Its first two line up by scale as a
    /// tool's pair does: see [`multiple`].
    pub fn of_set(images: &[Image]) -> Option<Self> {
        let mut comparison = Self::new(images.iter().map(|image| image.path.clone()))?;
        for image in images {
            comparison.set_label(&image.path, &image.label);
        }
        if let [first, second, ..] = images {
            comparison.align_on_load = Some((first.path.clone(), second.path.clone()));
        }
        Some(comparison)
    }

    /// Another set's images as these are looked at: the layout, the images
    /// at the split's sides, the zoom, flipping and Difference stay.
    pub fn with_set(&self, images: &[Image]) -> Option<Self> {
        let set = Self::of_set(images)?;
        let mut next = Self {
            picked: self.picked.min(set.images.len() - 1),
            images: set.images,
            align_on_load: set.align_on_load,
            options: None,
            chosen_original: None,
            ..self.clone()
        };
        next.picked = next.flipped().unwrap_or(next.picked);
        Some(next)
    }

    /// The images as a set keeps them.
    pub fn as_set(&self) -> Set {
        let images = self.images.iter().map(|entry| Image {
            path: entry.path.clone(),
            label: entry.label.clone(),
        });
        Set {
            images: images.collect(),
        }
    }

    /// Give an image its label, if it is here.
    pub fn set_label(&mut self, path: &Path, label: &str) {
        if let Some(entry) = self.images.iter_mut().find(|entry| entry.path == path) {
            label.clone_into(&mut entry.label);
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.images.iter().any(|entry| entry.path == path)
    }

    /// A file moved: its image follows it. Where the place it moved to is
    /// here already, that one stays and this one goes.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let Some(index) = self.images.iter().position(|entry| entry.path == from) else {
            return;
        };
        if self.contains(to) {
            self.remove(index);
            return;
        }
        to.clone_into(&mut self.images[index].path);
        if let Some(pair) = self.align_on_load.as_mut() {
            for path in [&mut pair.0, &mut pair.1] {
                if path == from {
                    to.clone_into(path);
                }
            }
        }
    }

    pub fn is_full(&self) -> bool {
        self.images.len() >= MAX_IMAGES
    }

    /// The candidates' indices, in order.
    pub fn candidates(&self) -> Vec<usize> {
        (0..self.images.len())
            .filter(|index| self.images[*index].candidate)
            .collect()
    }

    /// The layout shown: the one chosen if it fits the candidates,
    /// otherwise the one that follows them.
    pub fn layout_shown(&self) -> Layout {
        let count = self.candidates().len();
        match self.layout {
            Some(layout) if layout.fits(count) => layout,
            _ => Layout::for_count(count),
        }
    }

    /// The split's left and right images: two different candidates, as
    /// asked where possible. With one candidate, it is both.
    pub fn sides(&self) -> [usize; 2] {
        let candidates = self.candidates();
        let pick = |wanted: usize, other: Option<usize>| {
            if candidates.contains(&wanted) && Some(wanted) != other {
                wanted
            } else {
                candidates
                    .iter()
                    .copied()
                    .find(|index| Some(*index) != other)
                    .unwrap_or(0)
            }
        };
        let left = pick(self.split[0], None);
        let right = if candidates.len() > 1 {
            pick(self.split[1], Some(left))
        } else {
            left
        };
        [left, right]
    }

    /// Show where the images differ from the original, or their pictures
    /// again.
    pub fn toggle_difference(&mut self) {
        self.difference = !self.difference;
        self.difference_seen = true;
    }

    /// The image the others are measured against, and why it is.
    pub fn original(&self) -> (usize, OriginalBy) {
        self.chosen_original
            .unwrap_or_else(|| self.usual_original())
    }

    /// The original unless it was chosen or opened with its copy: the only
    /// JPEG XR, as copies are made from a game's capture, or else the first
    /// image.
    pub fn usual_original(&self) -> (usize, OriginalBy) {
        let mut captures =
            (0..self.images.len()).filter(|index| folder::is_jpeg_xr(&self.images[*index].path));
        match (captures.next(), captures.next()) {
            (Some(only), None) => (only, OriginalBy::OnlyJpegXr),
            _ => (0, OriginalBy::First),
        }
    }

    /// Measure the others against this image. Choosing the usual one takes
    /// back an earlier choice.
    pub fn choose_original(&mut self, index: usize) {
        self.chosen_original =
            (index != self.usual_original().0).then_some((index, OriginalBy::Choice));
    }

    /// The images the layout shows, in their places: the split's two
    /// sides, or every candidate.
    pub fn on_screen(&self) -> Vec<usize> {
        match self.layout_shown() {
            Layout::Split => self.sides().to_vec(),
            Layout::Side | Layout::Grid => self.candidates(),
        }
    }

    /// While flipping, the image shown.
    pub fn flipped(&self) -> Option<usize> {
        let on_screen = self.on_screen();
        self.flipping
            .then(|| on_screen[self.flip_at.min(on_screen.len() - 1)])
    }

    /// Show one image at a time, starting with the one picked, or step
    /// through them while flipping. The details follow the image shown.
    pub fn flip(&mut self, by: isize) {
        let on_screen = self.on_screen();
        let count = on_screen.len() as isize;
        if self.flipping {
            let at = self.flip_at.min(on_screen.len() - 1) as isize;
            self.flip_at = (at + by).rem_euclid(count) as usize;
        } else {
            self.flipping = true;
            self.flip_at = on_screen
                .iter()
                .position(|index| *index == self.picked)
                .unwrap_or(0);
        }
        self.picked = on_screen[self.flip_at];
    }

    /// While flipping, show this image. One the layout doesn't show joins
    /// it: on the split's right, or as a candidate.
    pub fn flip_to(&mut self, index: usize) {
        if !self.on_screen().contains(&index) {
            if self.layout_shown() == Layout::Split {
                self.show_right(index);
            } else {
                self.make_candidate(index, &[]);
            }
        }
        if let Some(at) = self.on_screen().iter().position(|shown| *shown == index) {
            self.flipping = true;
            self.flip_at = at;
            self.picked = index;
        }
    }

    /// The letter of the image flipping shows after the current one.
    pub fn next_flipped(&self) -> Option<usize> {
        let on_screen = self.on_screen();
        self.flipping
            .then(|| on_screen[(self.flip_at.min(on_screen.len() - 1) + 1) % on_screen.len()])
    }

    /// The label, or else the file name.
    pub fn name(&self, index: usize) -> String {
        let entry = &self.images[index];
        if entry.label.is_empty() {
            self.file_name(index)
        } else {
            entry.label.clone()
        }
    }

    /// The label, or else the end of the file name, where captures differ:
    /// NVIDIA's names differ only after the last " - ".
    pub fn short_name(&self, index: usize) -> String {
        let entry = &self.images[index];
        if !entry.label.is_empty() {
            return entry.label.clone();
        }
        let name = folder::file_name(&entry.path);
        self.with_folder(index, name_end(&name))
    }

    /// The label, or else what the image view's strip would have under the
    /// image's preview: the name without its extension, or of a capture only
    /// its time. What tells it apart from an image of the same name follows,
    /// the format or the folder.
    pub fn caption(&self, index: usize) -> String {
        let entry = &self.images[index];
        if entry.label.is_empty() {
            self.shot(index)
        } else {
            entry.label.clone()
        }
    }

    /// The caption of an image without a label.
    pub fn shot(&self, index: usize) -> String {
        let paths = self.images.iter().map(|entry| &entry.path);
        self.with_folder(index, caption_beside(&self.images[index].path, paths))
    }

    /// The file name, and when another image in the comparison has the
    /// same name, the nearest folder where their paths differ, as Go to
    /// folder tells folders apart: "shot.png (Run 2)".
    pub fn file_name(&self, index: usize) -> String {
        self.with_folder(index, folder::file_name(&self.images[index].path))
    }

    /// Whether the name ends with a folder: the image has no label, and
    /// another image has the same file name.
    pub fn shows_folder(&self, index: usize) -> bool {
        self.images[index].label.is_empty() && self.folder(index).is_some()
    }

    fn with_folder(&self, index: usize, name: String) -> String {
        match self.folder(index) {
            Some(part) => format!("{name} ({part})"),
            None => name,
        }
    }

    fn folder(&self, index: usize) -> Option<String> {
        let paths: Vec<PathBuf> = self.images.iter().map(|entry| entry.path.clone()).collect();
        folder::told_apart(&paths, &self.images[index].path)
    }

    /// Whether the eye can change: the last candidate stays, and no more
    /// than four are candidates.
    pub fn can_toggle(&self, index: usize) -> bool {
        let count = self.candidates().len();
        if self.images[index].candidate {
            count > 1
        } else {
            count < MAX_CANDIDATES
        }
    }

    /// Make an image a candidate or leave it out. Returns whether it
    /// changed.
    pub fn toggle_candidate(&mut self, index: usize) -> bool {
        if index >= self.images.len() || !self.can_toggle(index) {
            return false;
        }
        let entry = &mut self.images[index];
        entry.candidate = !entry.candidate;
        if entry.candidate && !self.sides().contains(&index) {
            // A new candidate joins the split on the right.
            self.split[1] = index;
        }
        self.list_changed();
        true
    }

    /// Add an image at the end, a candidate if there is room. Returns
    /// whether it was added: not when full or already there.
    pub fn add(&mut self, path: PathBuf) -> bool {
        if self.is_full() || self.contains(&path) {
            return false;
        }
        let candidate = self.candidates().len() < MAX_CANDIDATES;
        self.images.push(Entry::new(path, candidate));
        self.list_changed();
        true
    }

    /// Remove an image; the last one stays. If no candidate is left, the
    /// first image becomes one.
    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.images.len() || self.images.len() == 1 {
            return false;
        }
        self.images.remove(index);
        self.remap(|old| match old.cmp(&index) {
            std::cmp::Ordering::Less => Some(old),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(old - 1),
        });
        if !self.images.iter().any(|entry| entry.candidate) {
            self.images[0].candidate = true;
        }
        self.list_changed();
        true
    }

    /// Move an image to another place in the order.
    pub fn move_image(&mut self, from: usize, to: usize) {
        let count = self.images.len();
        if from >= count || to >= count || from == to {
            return;
        }
        let entry = self.images.remove(from);
        self.images.insert(to, entry);
        self.remap(|old| {
            Some(if old == from {
                to
            } else if from < to && (from + 1..=to).contains(&old) {
                old - 1
            } else if to < from && (to..from).contains(&old) {
                old + 1
            } else {
                old
            })
        });
        self.list_changed();
    }

    /// Swap two images' places, as choosing another pane's image does.
    /// What was picked, its options and the split's sides follow the
    /// images.
    pub fn swap(&mut self, a: usize, b: usize) {
        let count = self.images.len();
        if a >= count || b >= count || a == b {
            return;
        }
        self.images.swap(a, b);
        self.remap(|old| {
            Some(if old == a {
                b
            } else if old == b {
                a
            } else {
                old
            })
        });
        self.flipping = false;
    }

    /// Choose a side's image in the split. Choosing the other side's image
    /// swaps the sides.
    pub fn choose_side(&mut self, side: usize, chosen: usize) {
        let mut sides = self.sides();
        if sides[1 - side] == chosen {
            sides.swap(0, 1);
        } else {
            sides[side] = chosen;
        }
        self.split = sides;
        self.flipping = false;
    }

    /// Show an image and a copy made from it split side by side. Both become
    /// candidates, leaving out others when four already are. The image
    /// becomes the original, as the usual one may be another conversion's.
    /// Returns whether both are in the comparison.
    pub fn show_pair(&mut self, image: &Path, copy: &Path) -> bool {
        let find = |path: &Path| self.images.iter().position(|entry| entry.path == path);
        let (Some(left), Some(right)) = (find(image), find(copy)) else {
            return false;
        };
        for index in [left, right] {
            self.make_candidate(index, &[left, right]);
        }
        self.layout = Some(Layout::Split);
        self.split = [left, right];
        self.flipping = false;
        self.picked = right;
        self.chosen_original = Some((left, OriginalBy::Converted));
        true
    }

    /// Show an image on the split's right, leaving the left as it is. One
    /// left out becomes a candidate. The layout stays the split, also where
    /// it only followed the candidates.
    pub fn show_right(&mut self, index: usize) {
        let [left, _] = self.sides();
        if index == left {
            return;
        }
        self.make_candidate(index, &[left]);
        self.layout = Some(Layout::Split);
        self.split = [left, index];
    }

    /// Make an image a candidate, in place of the last one not in `keep`
    /// when four already are.
    fn make_candidate(&mut self, index: usize, keep: &[usize]) {
        if self.images[index].candidate {
            return;
        }
        let candidates = self.candidates();
        if candidates.len() >= MAX_CANDIDATES
            && let Some(last) = candidates.iter().rev().find(|other| !keep.contains(other))
        {
            self.images[*last].candidate = false;
        }
        self.images[index].candidate = true;
    }

    pub fn swap_sides(&mut self) {
        let [left, right] = self.sides();
        self.split = [right, left];
    }

    /// In the split, step the right side through the candidates, past the
    /// left side's.
    pub fn step_right(&mut self, by: isize) {
        let candidates = self.candidates();
        let [left, right] = self.sides();
        let others: Vec<usize> = candidates
            .into_iter()
            .filter(|index| *index != left)
            .collect();
        if others.is_empty() {
            return;
        }
        let at = others.iter().position(|index| *index == right).unwrap_or(0) as isize;
        let next = (at + by).clamp(0, others.len() as isize - 1) as usize;
        self.split = [left, others[next]];
    }

    /// After the order or the candidates changed: stop flipping and close
    /// the options box, as the panes move.
    fn list_changed(&mut self) {
        self.flipping = false;
        self.options = None;
        self.picked = self.picked.min(self.images.len() - 1);
    }

    /// Follow images to their new places after the order changed.
    fn remap(&mut self, map: impl Fn(usize) -> Option<usize>) {
        self.picked = map(self.picked).unwrap_or(0);
        self.options = self.options.and_then(&map);
        self.split = self.split.map(|side| map(side).unwrap_or(usize::MAX));
        self.chosen_original = self
            .chosen_original
            .and_then(|(index, by)| Some((map(index)?, by)));
    }

    /// The canvas the images are placed on: wide and tall enough for each
    /// image the layout shows, at its alignment's scale. `size` gives an
    /// image's size once decoded.
    pub fn canvas(&self, size: impl Fn(usize) -> Option<[u32; 2]>) -> Option<[u32; 2]> {
        self.on_screen()
            .into_iter()
            .filter_map(|index| {
                let scale = self.images[index].alignment.scale;
                size(index).map(|size| size.map(|side| (side as f32 * scale).round() as u32))
            })
            .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])
            .map(|canvas| canvas.map(|side| side.max(1)))
    }

    /// The canvas the viewport was last placed on.
    pub fn placed_canvas(&self) -> Option<[u32; 2]> {
        self.canvas
    }

    /// Keep the view's center on the same spot when the canvas grows or
    /// shrinks, as images centered on it stay put.
    pub fn place_on(&mut self, canvas: [u32; 2]) {
        if let (Some(old), Viewport::Zoomed { center, .. }) = (self.canvas, &mut self.viewport) {
            for axis in 0..2 {
                center[axis] += (canvas[axis] as f32 - old[axis] as f32) / 2.0;
            }
        }
        self.canvas = Some(canvas);
    }

    /// Where an image lands in a pane's area.
    pub fn placement(
        &self,
        index: usize,
        size: [u32; 2],
        area: Area,
        canvas: [u32; 2],
    ) -> Placement {
        let alignment = self.images[index].alignment;
        let base = self.viewport.placement(area, canvas);
        let corner = alignment.canvas_point([0.0, 0.0], size, canvas);
        Placement {
            // Whole-pixel corners keep 1:1 and enlarged views sharp.
            origin: std::array::from_fn(|axis| {
                (base.origin[axis] + corner[axis] * base.scale).round()
            }),
            scale: base.scale * alignment.scale,
            image: size.map(|side| side as f32),
        }
    }

    /// The pixel of an image at a canvas point, if the image covers it.
    pub fn pixel_at(
        &self,
        index: usize,
        size: [u32; 2],
        canvas: [u32; 2],
        point: [f32; 2],
    ) -> Option<[u32; 2]> {
        let alignment = self.images[index].alignment;
        let [x, y] = alignment.image_point(point, size, canvas);
        (x >= 0.0 && y >= 0.0 && x < size[0] as f32 && y < size[1] as f32)
            .then(|| [x.floor() as u32, y.floor() as u32])
    }
}

/// The end of a file name, where captures differ: NVIDIA's names differ
/// only after the last " - ".
pub fn name_end(name: &str) -> String {
    match name.rfind(" - ") {
        Some(at) if at + 3 < name.len() => format!("…{}", &name[at + 3..]),
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(count: usize) -> Vec<PathBuf> {
        (0..count)
            .map(|index| PathBuf::from(format!("Game - 12.18.{index:02}.jxr")))
            .collect()
    }

    #[test]
    fn whole_multiples_line_up() {
        assert_eq!(multiple([1920, 1080], [3840, 2160]), Some((false, 2)));
        assert_eq!(multiple([3840, 2160], [1280, 720]), Some((true, 3)));
        assert_eq!(multiple([1920, 1080], [1920, 1080]), None);
        assert_eq!(
            multiple([2560, 1440], [3840, 2160]),
            None,
            "150% is not whole"
        );
        assert_eq!(multiple([1920, 1080], [3840, 2100]), None, "cropped");
        assert_eq!(multiple([100, 100], [1000, 1000]), None, "past 800%");
        assert_eq!(multiple([0, 0], [10, 10]), None);
    }

    /// Five images, four candidates: a pair split side by side takes the
    /// place of a candidate when it has to.
    #[test]
    fn a_pair_is_split_side_by_side() {
        let mut comparison = Comparison::new(paths(5)).unwrap();
        let all = paths(5);
        assert!(!comparison.images[4].candidate);
        assert!(comparison.show_pair(&all[4], &all[0]));
        assert_eq!(comparison.layout_shown(), Layout::Split);
        assert_eq!(comparison.sides(), [4, 0]);
        assert_eq!(comparison.candidates().len(), MAX_CANDIDATES);
        assert!(!comparison.show_pair(&all[0], Path::new("not there.png")));
    }

    fn comparison(count: usize) -> Comparison {
        Comparison::new(paths(count)).unwrap()
    }

    #[test]
    fn holds_up_to_eight_and_four_candidates() {
        let mut more = paths(10);
        more.insert(2, more[0].clone());
        let comparison = Comparison::new(more).unwrap();
        assert_eq!(comparison.images.len(), MAX_IMAGES);
        assert_eq!(comparison.candidates(), [0, 1, 2, 3]);
        assert_eq!(letter(7), 'H');
        assert!(Comparison::new(Vec::new()).is_none());
    }

    #[test]
    fn the_layout_follows_the_candidates_until_one_is_chosen() {
        let mut comparison = comparison(4);
        assert_eq!(comparison.layout_shown(), Layout::Grid);
        comparison.layout = Some(Layout::Split);
        assert_eq!(comparison.layout_shown(), Layout::Split);
        assert_eq!(comparison.on_screen(), [0, 1]);
        comparison.toggle_candidate(3);
        comparison.toggle_candidate(2);
        comparison.toggle_candidate(1);
        // One candidate: the split doesn't fit, so it shows alone.
        assert_eq!(comparison.candidates(), [0]);
        assert_eq!(comparison.layout_shown(), Layout::Side);
        assert_eq!(comparison.on_screen(), [0]);
        assert!(!comparison.toggle_candidate(0), "the last candidate stays");
        comparison.layout = Some(Layout::Grid);
        comparison.toggle_candidate(1);
        assert_eq!(comparison.layout_shown(), Layout::Split);
    }

    #[test]
    fn a_fifth_candidate_is_refused() {
        let mut comparison = comparison(6);
        assert!(!comparison.can_toggle(4));
        assert!(!comparison.toggle_candidate(4));
        comparison.toggle_candidate(1);
        assert!(comparison.toggle_candidate(4));
        assert_eq!(comparison.candidates(), [0, 2, 3, 4]);
    }

    #[test]
    fn choosing_the_other_sides_image_swaps_the_sides() {
        let mut comparison = comparison(3);
        comparison.layout = Some(Layout::Split);
        assert_eq!(comparison.sides(), [0, 1]);
        comparison.choose_side(1, 2);
        assert_eq!(comparison.sides(), [0, 2]);
        comparison.choose_side(1, 0);
        assert_eq!(comparison.sides(), [2, 0]);
        comparison.swap_sides();
        assert_eq!(comparison.sides(), [0, 2]);
        // ← and → step the right side past the left one.
        comparison.step_right(-1);
        assert_eq!(comparison.sides(), [0, 1]);
        comparison.step_right(-1);
        assert_eq!(comparison.sides(), [0, 1]);
        comparison.step_right(5);
        assert_eq!(comparison.sides(), [0, 2]);
    }

    /// Showing an image on the right keeps the left one and the split. One
    /// left out takes the last candidate's place, and the next one its.
    #[test]
    fn an_image_is_shown_on_the_right() {
        let mut six = comparison(6);
        six.layout = Some(Layout::Split);
        for (shown, sides, candidates) in [
            (3, [0, 3], [0, 1, 2, 3]),
            (5, [0, 5], [0, 1, 2, 5]),
            (4, [0, 4], [0, 1, 2, 4]),
            (0, [0, 4], [0, 1, 2, 4]),
        ] {
            six.show_right(shown);
            assert_eq!(six.sides(), sides);
            assert_eq!(six.candidates(), candidates);
        }
        six.swap_sides();
        six.show_right(5);
        assert_eq!(six.sides(), [4, 5]);
        assert_eq!(six.candidates(), [0, 1, 4, 5], "not the left one's");

        // Two candidates of three split without being asked to.
        let mut three = comparison(3);
        three.toggle_candidate(2);
        assert_eq!(three.layout_shown(), Layout::Split);
        three.show_right(2);
        assert_eq!(three.layout_shown(), Layout::Split);
        assert_eq!(three.sides(), [0, 2]);
    }

    #[test]
    fn choosing_another_panes_image_swaps_the_panes() {
        let mut comparison = comparison(4);
        comparison.picked = 1;
        comparison.options = Some(3);
        comparison.swap(1, 3);
        assert_eq!(comparison.images[1].path, paths(4)[3]);
        assert_eq!(comparison.images[3].path, paths(4)[1]);
        // The picked image and its options follow it.
        assert_eq!(comparison.picked, 3);
        assert_eq!(comparison.options, Some(1));
    }

    #[test]
    fn removing_and_moving_keep_what_follows_the_images() {
        let mut comparison = comparison(5);
        comparison.picked = 3;
        comparison.move_image(3, 0);
        assert_eq!(comparison.images[0].path, paths(5)[3]);
        assert_eq!(comparison.picked, 0);
        comparison.move_image(0, 4);
        assert_eq!(comparison.picked, 4);
        assert_eq!(comparison.images[4].path, paths(5)[3]);
        assert!(comparison.remove(4));
        assert_eq!(comparison.picked, 0);
        // Removing the only candidate makes the first image one.
        let mut comparison = Comparison::new(paths(3)).unwrap();
        comparison.toggle_candidate(0);
        comparison.toggle_candidate(1);
        assert_eq!(comparison.candidates(), [2]);
        comparison.remove(2);
        assert_eq!(comparison.candidates(), [0]);
        comparison.remove(0);
        assert!(!comparison.remove(0), "the last image stays");
        assert_eq!(comparison.images.len(), 1);
    }

    /// The original is the only JPEG XR, or the first image, or the one
    /// chosen or opened with its copy, which it stays when the order
    /// changes.
    #[test]
    fn the_original_is_the_capture_or_the_first_or_the_one_chosen() {
        let named = |names: &[&str]| Comparison::new(names.iter().map(PathBuf::from)).unwrap();
        let mut comparison = named(&["lake.jpg", "lake.avif", "lake.JXR"]);
        assert_eq!(comparison.original(), (2, OriginalBy::OnlyJpegXr));
        comparison.add(PathBuf::from("sea.jxr"));
        assert_eq!(comparison.original(), (0, OriginalBy::First), "two of them");
        assert_eq!(named(&["a.png", "b.png"]).original().0, 0);

        comparison.choose_original(3);
        assert_eq!(comparison.original(), (3, OriginalBy::Choice));
        comparison.swap(3, 1);
        assert_eq!(comparison.original(), (1, OriginalBy::Choice));
        comparison.move_image(1, 0);
        assert_eq!(comparison.original(), (0, OriginalBy::Choice));
        comparison.remove(0);
        assert_eq!(comparison.original(), (1, OriginalBy::OnlyJpegXr));

        // Choosing the usual one takes back a choice.
        comparison.choose_original(2);
        assert_eq!(comparison.original(), (2, OriginalBy::Choice));
        comparison.choose_original(1);
        assert_eq!(comparison.original(), (1, OriginalBy::OnlyJpegXr));

        // An image opened with its copy takes the place of one chosen.
        comparison.choose_original(2);
        assert!(comparison.show_pair(Path::new("lake.jpg"), Path::new("lake.avif")));
        assert_eq!(comparison.original(), (0, OriginalBy::Converted));
        comparison.move_image(0, 2);
        assert_eq!(comparison.original(), (2, OriginalBy::Converted));
        comparison.remove(2);
        assert_eq!(comparison.original(), (0, OriginalBy::OnlyJpegXr));
    }

    #[test]
    fn added_images_are_candidates_while_there_is_room() {
        let mut comparison = comparison(3);
        assert!(comparison.add(PathBuf::from("d.png")));
        assert!(!comparison.add(PathBuf::from("d.png")));
        assert!(comparison.add(PathBuf::from("e.png")));
        assert_eq!(comparison.candidates(), [0, 1, 2, 3]);
        for name in ["f", "g", "h", "i"] {
            comparison.add(PathBuf::from(name));
        }
        assert_eq!(comparison.images.len(), MAX_IMAGES);
    }

    #[test]
    fn flipping_steps_through_the_images_the_layout_shows() {
        let mut comparison = comparison(4);
        comparison.layout = Some(Layout::Split);
        comparison.choose_side(1, 2);
        comparison.picked = 2;
        comparison.flip(1);
        assert_eq!(comparison.flipped(), Some(2), "starts at the picked image");
        assert_eq!(comparison.next_flipped(), Some(0));
        comparison.flip(1);
        assert_eq!(comparison.flipped(), Some(0));
        assert_eq!(comparison.picked, 0, "the details follow");
        comparison.flip(-1);
        assert_eq!(comparison.flipped(), Some(2));
        comparison.flipping = false;
        assert_eq!(comparison.flipped(), None);
    }

    /// An image the layout doesn't show joins it when flipped to.
    #[test]
    fn flipping_to_an_image_off_the_screen_brings_it_in() {
        let mut split = comparison(4);
        split.layout = Some(Layout::Split);
        split.flip(1);
        split.flip_to(3);
        assert_eq!((split.flipped(), split.picked), (Some(3), 3));
        assert_eq!(split.on_screen(), [0, 3]);
        split.flip(1);
        assert_eq!(split.flipped(), Some(0));

        let mut grid = comparison(6);
        grid.flip(1);
        grid.flip_to(5);
        assert_eq!(grid.flipped(), Some(5));
        assert_eq!(grid.on_screen(), [0, 1, 2, 5]);
        assert_eq!(grid.layout_shown(), Layout::Grid);
    }

    #[test]
    fn short_names_keep_the_end_of_a_capture_name() {
        let mut comparison = Comparison::new([
            PathBuf::from("Cyberpunk 2077 Screenshot 2026.11.29 - 12.18.20.56.jxr"),
            PathBuf::from("plain.png"),
        ])
        .unwrap();
        assert_eq!(comparison.short_name(0), "…12.18.20.56.jxr");
        assert_eq!(comparison.short_name(1), "plain.png");
        comparison.images[1].label = "AVIF q90".to_owned();
        assert_eq!(comparison.name(1), "AVIF q90");
        assert_eq!(comparison.short_name(1), "AVIF q90");
    }

    #[test]
    fn images_with_the_same_name_show_their_folder() {
        let shot = "Cyberpunk 2077 Screenshot 2026.11.29 - 12.18.20.56.jxr";
        let mut comparison = Comparison::new([
            Path::new("Shots").join("Run 2").join(shot),
            Path::new("Shots").join("Run 3").join(shot),
            Path::new("Shots").join("Run 3").join("other.png"),
        ])
        .unwrap();
        assert_eq!(comparison.name(0), format!("{shot} (Run 2)"));
        assert_eq!(comparison.name(1), format!("{shot} (Run 3)"));
        assert_eq!(comparison.short_name(0), "…12.18.20.56.jxr (Run 2)");
        assert_eq!(comparison.name(2), "other.png");
        // A label replaces the name; the file name under it keeps the folder.
        comparison.images[0].label = "Ultra".to_owned();
        assert_eq!(comparison.name(0), "Ultra");
        assert_eq!(comparison.file_name(0), format!("{shot} (Run 2)"));
        assert_eq!(comparison.name(1), format!("{shot} (Run 3)"));
    }

    /// Captions are short, and still tell the images apart.
    #[test]
    fn captions_tell_the_images_apart() {
        let shots = [
            "Run 2/shot.png",
            "Run 3/shot.png",
            "Run 3/shot.jxr",
            "Run 3/run31_lake.png",
            "Run 3/Game 2026.12.18 - 20.17.42.07.jxr",
        ];
        let mut comparison = Comparison::new(shots.map(PathBuf::from)).unwrap();
        let captions = |comparison: &Comparison| -> Vec<String> {
            (0..comparison.images.len())
                .map(|index| comparison.caption(index))
                .collect()
        };
        assert_eq!(
            captions(&comparison),
            [
                "shot · PNG (Run 2)",
                "shot · PNG (Run 3)",
                "shot · JPEG XR",
                "run31_lake",
                "20.17.42"
            ]
        );
        comparison.remove(2);
        comparison.images[0].label = "Ultra".to_owned();
        assert_eq!(captions(&comparison)[..2], ["Ultra", "shot (Run 3)"]);
    }

    const AREA: Area = Area {
        left: 0.0,
        top: 0.0,
        width: 1920.0,
        height: 1080.0,
    };

    #[test]
    fn aligned_images_meet_on_the_canvas() {
        let mut comparison = comparison(2);
        // A 2560-wide shot at 150% beside a 3840-wide one.
        comparison.images[1].alignment.scale = 1.5;
        let sizes = [[3840, 2160], [2560, 1440]];
        let canvas = comparison.canvas(|index| Some(sizes[index])).unwrap();
        assert_eq!(canvas, [3840, 2160]);
        let big = comparison.placement(0, sizes[0], AREA, canvas);
        let small = comparison.placement(1, sizes[1], AREA, canvas);
        assert_eq!(big.rectangle(), small.rectangle());
        // The same canvas point reads matching pixels.
        let point = [1920.0, 1080.0];
        assert_eq!(
            comparison.pixel_at(0, sizes[0], canvas, point),
            Some([1920, 1080])
        );
        assert_eq!(
            comparison.pixel_at(1, sizes[1], canvas, point),
            Some([1280, 720])
        );

        // Moving it 10 of its pixels right moves it 15 canvas pixels.
        comparison.images[1].alignment.offset = [10.0, 0.0];
        assert_eq!(
            comparison.pixel_at(1, sizes[1], canvas, point),
            Some([1270, 720])
        );
        comparison
            .viewport
            .zoom_to(1.0, AREA.center(), AREA, canvas);
        let moved = comparison.placement(1, sizes[1], AREA, canvas);
        let still = comparison.placement(0, sizes[0], AREA, canvas);
        assert_eq!(moved.origin[0] - still.origin[0], 15.0);
        assert_eq!(moved.scale, 1.5);
    }

    #[test]
    fn a_smaller_image_sits_in_the_middle() {
        let comparison = comparison(2);
        let sizes = [[3840, 2160], [1920, 1080]];
        let canvas = comparison.canvas(|index| Some(sizes[index])).unwrap();
        let point = [1920.5, 1080.5];
        assert_eq!(
            comparison.pixel_at(1, sizes[1], canvas, point),
            Some([960, 540])
        );
        assert_eq!(comparison.pixel_at(1, sizes[1], canvas, [10.0, 10.0]), None);
    }

    #[test]
    fn the_view_stays_on_its_spot_when_the_canvas_grows() {
        let mut comparison = comparison(2);
        comparison.place_on([1920, 1080]);
        comparison.viewport = Viewport::Zoomed {
            scale: 1.0,
            center: [100.0, 100.0],
        };
        comparison.place_on([3840, 2160]);
        assert_eq!(
            comparison.viewport,
            Viewport::Zoomed {
                scale: 1.0,
                center: [1060.0, 640.0]
            }
        );
    }
}
