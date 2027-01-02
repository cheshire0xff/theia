//! The pages of docs/design/README.md, drawn each frame from the session.

#[cfg(test)]
mod bar_tests;
mod compare;
mod compare_details;
mod compare_strip;
mod controls;
mod details;
pub mod dialog;
mod difference;
mod exif;
mod go_to;
mod histogram;
mod image;
mod library;
mod recycle;
mod sets;
mod settings;
mod strip;
mod tools;
mod top_bar;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use theia_codecs::Analysis;
use theia_core::color::Output;

use crate::accepts::Kind;
use crate::difference::{Couple, Maps};
use crate::launch::Launch;
use crate::library::{Known, Library};
use crate::loader::LoadedImage;
use crate::runs::RunView;
use crate::session::{Page, Session};
use crate::theme::Accent;
use crate::thumbs::Facts;
use crate::tools::ToolsFile;
use crate::viewport::{Area, Placement};

/// The image the view shows, as far as it has arrived.
#[derive(Clone, Copy)]
pub enum Current<'a> {
    /// Nothing is open.
    None,
    Loading,
    Failed(&'a str),
    Ready(&'a LoadedImage),
}

/// The current image's statistics, for the color it is shown in.
#[derive(Clone, Copy)]
pub enum Stats<'a> {
    Measuring,
    Ready(&'a Analysis),
    Failed(&'a str),
}

impl<'a> Stats<'a> {
    /// The statistics, once they have arrived.
    pub fn ready(&self) -> Option<&'a Analysis> {
        match self {
            Self::Ready(analysis) => Some(analysis),
            _ => None,
        }
    }
}

/// An image of a comparison, as far as it has arrived, with its
/// statistics in its own color.
pub struct Compared<'a> {
    pub current: Current<'a>,
    pub stats: Stats<'a>,
}

/// An image the compare view puts on screen this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneDraw {
    pub path: PathBuf,
    pub placement: Placement,
    /// Nothing is drawn outside it, in physical pixels.
    pub clip: Area,
    /// What to draw the map of instead, while Difference is on (FR-6.4).
    pub map: Option<Couple>,
}

/// A thumbnail, as far as it has arrived.
#[derive(Clone, Debug, PartialEq)]
pub enum Thumb {
    /// What it measured, and whether its pixels are ready to draw.
    Ready {
        facts: Facts,
        drawable: bool,
    },
    Failed(String),
}

/// A thumbnail the library or the strip puts on screen this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ThumbDraw {
    pub path: PathBuf,
    /// Where it goes, in physical pixels.
    pub rect: Area,
    /// Nothing is drawn outside it, in physical pixels.
    pub clip: Area,
    /// The share of its light to show: 1 for all of it.
    pub light: f32,
    /// What to draw the map of instead, while Difference is on (FR-6.4).
    pub map: Option<Couple>,
}

/// A rectangle of the UI in physical pixels.
fn physical(rect: egui::Rect, pixels_per_point: f32) -> Area {
    Area {
        left: rect.left() * pixels_per_point,
        top: rect.top() * pixels_per_point,
        width: rect.width() * pixels_per_point,
        height: rect.height() * pixels_per_point,
    }
}

/// What a frame needs from the app and gives back to it.
pub struct Frame<'a> {
    pub session: &'a mut Session,
    pub library: &'a mut Library,
    /// The thumbnails known, by path.
    pub thumbs: &'a HashMap<PathBuf, Thumb>,
    /// Goes up when what is known of the images' brightness changes.
    pub thumbs_version: u64,
    /// Go to folder's covers in SDR, by path: its list floats over the
    /// library, where thumbnails drawn beneath the UI can't show.
    pub covers: &'a HashMap<PathBuf, egui::TextureHandle>,
    /// Thumbnails made of those the place needs, or in a big folder those
    /// near the screen: done and in all, while
    /// some are still being made.
    pub making: Option<[usize; 2]>,
    pub current: Current<'a>,
    pub stats: Stats<'a>,
    pub accent: Accent,
    /// What the window's output is: HDR (scRGB) or SDR.
    pub output: Output,
    /// The nits the UI's white is shown at.
    pub ui_white_nits: f32,
    /// The brightest the window can show, in nits: the display's peak in
    /// HDR, as set or as the system reports it, and SDR white in SDR.
    /// `None` when nothing says.
    pub peak_nits: Option<f32>,
    /// The display's peak as the system reports it.
    pub system_peak_nits: Option<f32>,
    /// Whether Windows reported the SDR white level the viewer started at.
    pub system_sdr_white: bool,
    pub fullscreen: bool,
    /// Whether a control had keyboard focus when the frame began. Then the
    /// arrow keys move the focus and Esc only lets go of it.
    pub control_focused: bool,
    pub actions: Vec<Action>,
    /// Where the image goes this frame, in physical pixels.
    pub image_area: Option<Area>,
    /// The comparison's images, by path.
    pub compared: HashMap<PathBuf, Compared<'a>>,
    /// The compare view's images this frame.
    pub panes: Vec<PaneDraw>,
    /// What Difference has measured of the comparison's images (FR-6.4).
    pub maps: &'a Maps,
    /// The library's thumbnails this frame, or the strip's.
    pub thumb_draws: Vec<ThumbDraw>,
    /// Thumbnails they want soon: those on screen or near it.
    pub thumbs_wanted: Vec<PathBuf>,
    /// Whether they are scrolled past too fast to make those not made yet.
    pub scrolled_fast: bool,
    /// The covers Go to folder shows this frame, made or not.
    pub covers_shown: Vec<PathBuf>,
    /// The tools file as last read (step 8).
    pub tools: &'a ToolsFile,
    /// The tools' runs, oldest first, until each notice is closed.
    pub runs: &'a [RunView],
    /// The last move to the Recycle Bin, until its notice is closed.
    pub recycled: Option<&'a crate::recycle::Notice>,
    /// What the plugins' dialogs remember, from plugins.toml (step 10b).
    pub remembered: &'a crate::remembered::Remembered,
    /// How Copy command starts its line: `theia-cli`, or its full path.
    pub cli: &'a str,
    /// What Settings' About tab shows of this build, the system and the
    /// folders (since 2026-12-22).
    pub about: &'a crate::about::About,
}

impl Frame<'_> {
    /// Whether an image is brighter than SDR white somewhere, once known.
    pub fn is_hdr(&self, path: &Path) -> Option<bool> {
        match self.thumbs.get(path)? {
            Thumb::Ready { facts, .. } => {
                Some(facts.brighter_than_sdr_white(self.session.viewing.sdr_white_nits))
            }
            Thumb::Failed(_) => None,
        }
    }

    /// What [`Self::is_hdr`]'s answers depend on.
    pub fn known(&self) -> Known {
        Known {
            version: self.thumbs_version,
            sdr_white_nits: self.session.viewing.sdr_white_nits,
        }
    }

    /// What the image at `path` is, as far as Theia knows it.
    pub fn kind_of(&self, path: &Path) -> Kind {
        let image = match self.current {
            // By its own path: a key may have stepped past it this frame.
            Current::Ready(loaded) if loaded.image.path == path => Some(&*loaded.image),
            _ => None,
        };
        Kind::of(path, image, self.thumbs.get(path))
    }
}

/// Things a view asks the app to do after the frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    OpenImageDialog,
    OpenFolderDialog,
    /// Choose files to add to the comparison.
    AddToComparisonDialog,
    SetFullscreen(bool),
    /// Show files or folders in the file manager, selected.
    ShowInExplorer(Vec<PathBuf>),
    /// Run one of Theia's own plugins or a tool on an image.
    Run(Launch),
    /// End a run's tool.
    StopRun(u64),
    /// Close a run's notice.
    DismissRun(u64),
    /// Compare a run's image with its output.
    CompareRun(u64),
    /// Keep: move a run's file from the temporary folder next to its image.
    KeepRun(u64),
    /// Copy all a run's tool printed.
    CopyRunOutput(u64),
    /// Open an image in the image view, such as a tool's output.
    OpenImage(PathBuf),
    /// Open the tools file in the default editor.
    EditToolsFile,
    /// Open a folder in the file manager, as About's Open folder does.
    OpenFolder(PathBuf),
    /// Keep up to this many GB of thumbnails, from About's Thumbnails row.
    SetThumbnailLimit(u64),
    /// Move images to the Recycle Bin, or the Trash on Linux (FR-4.5).
    MoveToBin(Vec<PathBuf>),
    /// Move the image with the same name in another format too, joining
    /// the last move, so Undo puts both back.
    AlsoMoveToBin(PathBuf),
    /// Undo: put back what the last move took.
    PutBack,
    /// Close the Recycle Bin's notice.
    DismissRecycled,
}

/// A version of the thumbnails no other frame has, for tests, which change
/// them between frames.
#[cfg(test)]
pub fn new_version() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
impl<'a> Frame<'a> {
    /// A frame for tests: nothing loaded, HDR output, nothing focused.
    pub fn test(
        session: &'a mut Session,
        library: &'a mut Library,
        thumbs: &'a HashMap<PathBuf, Thumb>,
    ) -> Self {
        Self {
            session,
            library,
            thumbs,
            thumbs_version: new_version(),
            covers: Box::leak(Box::default()),
            making: None,
            current: Current::None,
            stats: Stats::Measuring,
            accent: Accent::from_rgb([0x00, 0x78, 0xd4]),
            output: Output::ScRgb,
            ui_white_nits: 203.0,
            peak_nits: Some(1000.0),
            system_peak_nits: None,
            system_sdr_white: false,
            fullscreen: false,
            control_focused: false,
            actions: Vec::new(),
            image_area: None,
            compared: HashMap::new(),
            panes: Vec::new(),
            maps: Box::leak(Box::default()),
            thumb_draws: Vec::new(),
            thumbs_wanted: Vec::new(),
            scrolled_fast: false,
            covers_shown: Vec::new(),
            tools: Box::leak(Box::default()),
            runs: &[],
            recycled: None,
            remembered: Box::leak(Box::default()),
            cli: "theia-cli",
            about: Box::leak(Box::new(crate::about::About::test())),
        }
    }
}

pub fn show(ui: &mut egui::Ui, frame: &mut Frame<'_>) {
    // While the plugin dialog shows, the page under it gets no keys.
    let held = if frame.session.dialog.is_some() {
        dialog::hold_keys(ui.ctx())
    } else {
        Vec::new()
    };
    frame.session.settle_set(frame.control_focused);
    shortcuts(ui.ctx(), frame);
    go_to::keys(ui.ctx(), frame);
    match frame.session.page {
        Page::Library => library::show(ui, frame),
        Page::Image => image::show(ui, frame),
        Page::Compare => compare::show(ui, frame),
        Page::Settings => settings::show(ui, frame),
    }
    tools::notices(ui, frame);
    go_to::panel(ui, frame);
    dialog::show(ui, frame, held);
}

/// Keys that work on every page.
fn shortcuts(ctx: &egui::Context, frame: &mut Frame<'_>) {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let open_folder = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::O);
    let open_image = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
    let go_to = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
    if ctx.input_mut(|input| input.consume_shortcut(&go_to)) {
        go_to::open_by_key(frame);
    }
    ctx.input_mut(|input| {
        if input.consume_shortcut(&open_folder) {
            frame.actions.push(Action::OpenFolderDialog);
        } else if input.consume_shortcut(&open_image) {
            frame.actions.push(Action::OpenImageDialog);
        }
        if input.consume_key(Modifiers::NONE, Key::F11) {
            frame.actions.push(Action::SetFullscreen(!frame.fullscreen));
        }
    });
}
