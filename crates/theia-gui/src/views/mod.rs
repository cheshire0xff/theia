//! The pages of docs/design/README.md, drawn each frame from the session.

#[cfg(test)]
mod bar_tests;
mod compare;
mod compare_details;
mod controls;
mod details;
pub mod dialog;
mod go_to;
mod histogram;
mod image;
mod library;
mod recycle;
mod settings;
mod tools;
mod top_bar;

use std::collections::HashMap;
use std::path::PathBuf;

use theia_codecs::Analysis;
use theia_core::color::{ColorDescription, Output};

use crate::library::Library;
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

/// A thumbnail the library puts on screen this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ThumbDraw {
    pub path: PathBuf,
    /// Where it goes, in physical pixels.
    pub rect: Area,
    /// Nothing is drawn outside it, in physical pixels.
    pub clip: Area,
}

/// What a frame needs from the app and gives back to it.
pub struct Frame<'a> {
    pub session: &'a mut Session,
    pub library: &'a mut Library,
    /// The thumbnails known, by path.
    pub thumbs: &'a HashMap<PathBuf, Thumb>,
    /// Go to folder's covers in SDR, by path: its list floats over the
    /// library, where thumbnails drawn beneath the UI can't show.
    pub covers: &'a HashMap<PathBuf, egui::TextureHandle>,
    /// Thumbnails made of those the place needs: done and in all, while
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
    /// A problem to show on the library's start page, such as a file that
    /// couldn't be opened.
    pub notice: Option<&'a str>,
    pub actions: Vec<Action>,
    /// Where the image goes this frame, in physical pixels.
    pub image_area: Option<Area>,
    /// The comparison's images, by path.
    pub compared: HashMap<PathBuf, Compared<'a>>,
    /// The compare view's images this frame.
    pub panes: Vec<PaneDraw>,
    /// The library's thumbnails this frame.
    pub thumb_draws: Vec<ThumbDraw>,
    /// Thumbnails the library wants soon: those on screen or near it.
    pub thumbs_wanted: Vec<PathBuf>,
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
    /// Run a tool, by its place in the tools file, on an image, at the
    /// values of its settings (none for a tool that asks for none), next to
    /// the image or into the temporary folder.
    RunTool {
        tool: usize,
        input: PathBuf,
        values: theia_plugins::Values,
        write_to: crate::temp_folder::WriteTo,
    },
    /// Run one of Theia's own plugins on an image, at these values (step
    /// 10b), next to the image or into the temporary folder.
    RunPlugin {
        plugin: crate::builtins::Plugin,
        input: PathBuf,
        values: theia_plugins::Values,
        write_to: crate::temp_folder::WriteTo,
    },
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
            notice: None,
            actions: Vec::new(),
            image_area: None,
            compared: HashMap::new(),
            panes: Vec::new(),
            thumb_draws: Vec::new(),
            thumbs_wanted: Vec::new(),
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

impl Frame<'_> {
    /// The current image's color, or what Show as forces on it.
    pub fn active_color(&self, loaded: &LoadedImage) -> ColorDescription {
        match self.session.show_as {
            Some(preset) => preset.apply_to(&loaded.image.color),
            None => loaded.image.color.clone(),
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
