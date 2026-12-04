//! The pages of docs/design/README.md, drawn each frame from the session.

mod compare;
mod compare_details;
mod details;
mod histogram;
mod image;
mod start;

use std::collections::HashMap;
use std::path::PathBuf;

use theia_codecs::Analysis;
use theia_core::color::{ColorDescription, Output};

use crate::loader::LoadedImage;
use crate::session::{Page, Session};
use crate::theme::Accent;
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

/// What a frame needs from the app and gives back to it.
pub struct Frame<'a> {
    pub session: &'a mut Session,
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
    /// A problem to show on the start page, such as a folder without images.
    pub notice: Option<&'a str>,
    pub actions: Vec<Action>,
    /// Where the image goes this frame, in physical pixels.
    pub image_area: Option<Area>,
    /// The comparison's images, by path.
    pub compared: HashMap<PathBuf, Compared<'a>>,
    /// The compare view's images this frame.
    pub panes: Vec<PaneDraw>,
}

/// Things a view asks the app to do after the frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    OpenImageDialog,
    OpenFolderDialog,
    /// Choose files to add to the comparison.
    AddToComparisonDialog,
    SetFullscreen(bool),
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
    shortcuts(ui.ctx(), frame);
    match frame.session.page {
        Page::Start => start::show(ui, frame),
        Page::Image => image::show(ui, frame),
        Page::Compare => compare::show(ui, frame),
    }
}

/// Keys that work on every page.
fn shortcuts(ctx: &egui::Context, frame: &mut Frame<'_>) {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let open_folder = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::O);
    let open_image = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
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
