//! The application: window events, the frame loop, and what is loaded.
//! Frames are drawn only when something changes (NFR-1.4): input, a
//! decoded image or thumbnail arriving, a folder changing on disk, or an
//! animation egui asks for.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_winit::State as EguiWinitState;
use rfd::FileDialog;
use theia_codecs::{Analysis, DecodedImage, RELATIVE_WHITE_NITS, Samples};
use theia_core::color::{
    ColorDescription, ColorOrigin, DEFAULT_SDR_WHITE_NITS, Output, Primaries, ProfilePreset,
    SCRGB_WHITE_NITS, Transfer, Viewing,
};
use theia_render_wgpu::gfx::pipeline::ImageUniform;
use theia_render_wgpu::gfx::texture::GfxTexture;
use theia_render_wgpu::gfx::ui_layer::{PQ_MAX_NITS, PQ_REFERENCE_WHITE_NITS};
use tracing::{debug, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, WindowAttributes, WindowId};

use crate::about::{self, About, Build, Reporter};
use crate::app_icon;
use crate::builtins::Plugin;
use crate::compare::{self, Alignment};
use crate::display_info::{DisplayInfo, DisplayReader};
use crate::front;
use crate::gpu::{self, FrameDraw, Gpu, ImageDraw};
use crate::indexer::Indexer;
use crate::instance::{Inbox, Instance, Request};
use crate::library::{Library, Place};
use crate::loader::{Analyzer, LoadedImage, Loader, Measured, ThumbJob, Thumbed};
use crate::recycle::{Done, Recycle};
use crate::remembered::{self, Remembered};
use crate::repaint_loop::{self, RepaintLoop};
use crate::runs::Runs;
use crate::scale_change;
use crate::session::{Page, Session, SettingsTab};
use crate::temp_folder::{self, WriteTo};
use crate::theme::{self, Accent, tone};
use crate::thumbs::{self, Cache, Entry, Facts, Stamp};
use crate::timings::{self, FrameParts, Timings};
use crate::title_bar;
use crate::tools::{self, ToolsFile};
use crate::viewport::Area;
use crate::views::{self, Action, Compared, Current, PaneDraw, Stats, Thumb, ThumbDraw};
use crate::watcher::Watcher;
use crate::{dirs, folder, reveal};

const INITIAL_SIZE: PhysicalSize<u32> = PhysicalSize::new(1440, 900);
/// The thumbnails kept on the GPU, in bytes, beyond those on screen: about
/// 450 at their largest.
const THUMBNAIL_TEXTURES: usize = 256 << 20;
/// Decoded images kept beyond those wanted, in bytes, once in RAM and once
/// on the GPU (NFR-2.1): about 15 4K captures, so going back is instant.
const IMAGE_MEMORY: usize = 1 << 30;
/// Go to folder's covers kept beyond those it shows.
const COVERS_KEPT: usize = 64;
/// A cover's width in pixels at least: 64 points, at twice the scale.
const COVER_WIDTH: usize = 128;

/// Events sent to the event loop from other threads.
#[derive(Clone, Copy, Debug)]
pub enum AppEvent {
    /// A decoder finished.
    Decoded,
    /// Statistics were measured.
    Measured,
    /// The library's place was read, and differs from before.
    Listed,
    /// Go to folder's index was read.
    Indexed,
    /// The system says the window's display changed (Linux).
    DisplayChanged,
    /// A tool's run printed a line or ended.
    Ran,
    /// Images were moved to the Recycle Bin, or put back.
    Recycled,
    /// Another Theia handed over what it was asked to open.
    Asked,
}

/// A decoded image, uploaded and ready to show, or why it can't be.
enum Slot {
    Ready(Box<Shown>),
    Failed(String),
}

struct Shown {
    loaded: LoadedImage,
    texture: GfxTexture,
    /// The statistics and the color they were measured in.
    stats: Option<(ColorDescription, Result<Arc<Analysis>, String>)>,
    /// The color statistics are being measured in.
    measuring: Option<ColorDescription>,
}

impl Shown {
    /// The statistics for `color`, as far as they have arrived.
    fn stats_for(&self, color: &ColorDescription) -> Stats<'_> {
        match &self.stats {
            Some((measured, Ok(analysis))) if measured == color => Stats::Ready(analysis),
            Some((measured, Err(error))) if measured == color => Stats::Failed(error),
            _ => Stats::Measuring,
        }
    }
}

/// A thumbnail on the GPU.
struct ThumbTexture {
    texture: GfxTexture,
    /// The last frame it was wanted in.
    used: u64,
    bytes: usize,
}

/// How the app starts.
pub struct Options {
    /// An image or folder to open.
    pub open_at_start: Option<PathBuf>,
    /// Log how long events and frames take.
    pub timings: bool,
    /// The hold on being the one window, when this is it.
    pub instance: Option<Instance>,
}

pub struct App {
    proxy: EventLoopProxy<AppEvent>,
    options: Options,
    /// What other Theias hand over, until the window closes.
    asked: Option<Inbox>,
    /// Handed over before the window was made.
    asked_early: Vec<Request>,
    running: Option<Running>,
    /// The tools' runs once the window has closed, for [`App::finish_tools`].
    closed_runs: Option<Runs>,
}

impl App {
    pub fn new(proxy: EventLoopProxy<AppEvent>, mut options: Options) -> Self {
        let asked = options.instance.take().map(|instance| {
            let proxy = proxy.clone();
            instance.listen(move || {
                proxy.send_event(AppEvent::Asked).ok();
            })
        });
        Self {
            proxy,
            options,
            asked,
            asked_early: Vec::new(),
            running: None,
            closed_runs: None,
        }
    }

    /// After the window has closed, wait for tools still running. Theia
    /// reads what they print: were it to end, their next line would end
    /// them, half done (SIGPIPE on Linux, a broken pipe on Windows). Files
    /// Keep is still moving are waited for too.
    pub fn finish_tools(&mut self) {
        if let Some(mut runs) = self.closed_runs.take() {
            runs.wait_for_all();
        }
    }
}

struct Running {
    /// First, so it's dropped before the window it reads for: fields drop
    /// in order.
    display_reader: DisplayReader,
    gpu: Gpu,
    egui: egui::Context,
    egui_state: EguiWinitState,
    session: Session,
    loader: Loader,
    analyzer: Analyzer,
    images: HashMap<PathBuf, Slot>,
    /// The size of the image shown last, to keep the view for same-size
    /// images.
    shown_size: Option<[u32; 2]>,
    shown_path: Option<PathBuf>,
    /// When each image was last wanted, for letting go of the longest
    /// unwanted.
    image_used: HashMap<PathBuf, u64>,
    display: DisplayInfo,
    /// The display the window is on, to notice when it moves to another.
    monitor: Option<MonitorHandle>,
    accent: Accent,
    fullscreen: bool,
    dropped: Vec<PathBuf>,
    /// When egui wants the next frame, if not on the next input.
    repaint_at: Option<Instant>,
    /// An error to show on the library's start page, such as a file that
    /// couldn't be opened.
    notice: Option<String>,
    library: Library,
    /// Where the library is kept between runs, and what was saved last.
    library_file: Option<PathBuf>,
    library_saved: String,
    watcher: Watcher,
    indexer: Indexer,
    /// The library's folders and the recent ones outside it, sorted, that
    /// the index was last asked for.
    index_asked: (Vec<PathBuf>, Vec<PathBuf>),
    /// Go to folder's covers, in SDR, and the frame each was last wanted.
    covers: HashMap<PathBuf, egui::TextureHandle>,
    cover_used: HashMap<PathBuf, u64>,
    /// The covers asked for in the last frame, made when they arrive.
    covers_wanted: HashSet<PathBuf>,
    /// The SDR white the covers were made at.
    covers_white: f32,
    /// The thumbnails known, as the views see them.
    thumbs: HashMap<PathBuf, Thumb>,
    /// The version of each file its thumbnail is of.
    thumb_stamps: HashMap<PathBuf, Stamp>,
    thumb_textures: HashMap<PathBuf, ThumbTexture>,
    /// What the loader was last asked for, so it is asked again only when
    /// that changes.
    thumbs_requested: Vec<ThumbJob>,
    /// Frames drawn, for the thumbnails' last use.
    frames: u64,
    /// Whether a frame has reached the screen yet, logged once to time the
    /// start.
    first_frame_shown: bool,
    timings: Option<Timings>,
    /// Warns of frames egui keeps asking for while nothing happens.
    repaint_loop: RepaintLoop,
    /// The tools file, read again when it changes on disk.
    tools: ToolsFile,
    /// When the tools file was last looked at, to look at most once a
    /// second.
    tools_checked: Instant,
    /// The tools running and their notices.
    runs: Runs,
    /// Moves to the Recycle Bin, and the last one's notice (FR-4.5).
    recycle: Recycle,
    /// What the plugins' dialogs remember, read again when it changes.
    remembered: Remembered,
    /// How Copy command starts its line.
    cli: String,
    /// What Settings' About tab shows; its display facts are set before
    /// each frame.
    about: About,
    /// The thumbnail cache, for its size in About.
    thumb_cache: Arc<Cache>,
    /// What the temporary folder holds, for About.
    temp_usage: temp_folder::UsageCheck,
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        let attributes = WindowAttributes::default()
            .with_title("Theia")
            .with_inner_size(INITIAL_SIZE)
            // Room for the top bar's controls and a short name.
            .with_min_inner_size(LogicalSize::new(720.0, 480.0));
        let window = Arc::new(
            event_loop
                .create_window(app_icon::with_icon(attributes))
                .expect("failed to create the window"),
        );
        title_bar::tint(&window, tone::PAGE);
        scale_change::follow_windows(&window);
        // The display first: it decides which surface to ask for.
        let proxy = self.proxy.clone();
        let mut display_reader = DisplayReader::new(&window, move || {
            proxy.send_event(AppEvent::DisplayChanged).ok();
        });
        let screen = display_reader.read(&window);
        let gpu = pollster::block_on(Gpu::new(window.clone(), gpu::hdr_encoding(&screen)))
            .expect("GPU setup failed");
        let egui = egui::Context::default();
        egui_extras::install_image_loaders(&egui);
        egui.options_mut(|options| {
            // + and − zoom the image, not the UI.
            options.zoom_with_keyboard = false;
        });
        let accent = Accent::from_system();
        theme::install(&egui, accent);
        let egui_state = EguiWinitState::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        // SDR white starts where the system puts it in HDR mode (FR-3.4).
        let sdr_white_nits = match (screen.hdr_enabled, screen.sdr_white_nits) {
            (Some(true), Some(nits)) => nits,
            _ => DEFAULT_SDR_WHITE_NITS,
        };
        info!(?screen, sdr_white_nits, "display");
        // Without a cache folder, beside the temporary folder rather than in
        // it, where files go after a week and About counts them as trials.
        let cache = Arc::new(Cache::new(
            dirs::cache_dir()
                .unwrap_or_else(|| std::env::temp_dir().join("theia-cache"))
                .join("thumbnails"),
        ));
        trim_in_background(Arc::clone(&cache));
        // Files from trying settings go after a week.
        let temp_root = temp_folder::root();
        temp_folder::clean_in_background(temp_root.clone());
        let about = About {
            build: Build::this(),
            reporter: Reporter::this(),
            system: about::system(),
            graphics: gpu.graphics(),
            surface: gpu.surface(),
            hdr_enabled: screen.hdr_enabled,
            sdr_white_nits: None,
            config_dir: dirs::config_dir(),
            thumbnails_dir: Some(cache.dir().to_owned()),
            thumbnails_size: None,
            temp_folder: temp_root,
            temp_usage: None,
        };
        info!(graphics = ?about.graphics, "graphics card");
        let thumb_cache = Arc::clone(&cache);
        let proxy = self.proxy.clone();
        let loader = Loader::new(2, cache, move || {
            proxy.send_event(AppEvent::Decoded).ok();
        });
        let proxy = self.proxy.clone();
        let analyzer = Analyzer::new(move || {
            proxy.send_event(AppEvent::Measured).ok();
        });
        let proxy = self.proxy.clone();
        let watcher = Watcher::new(move || {
            proxy.send_event(AppEvent::Listed).ok();
        });
        let proxy = self.proxy.clone();
        let indexer = Indexer::new(move || {
            proxy.send_event(AppEvent::Indexed).ok();
        });
        let library_file = dirs::config_dir().map(|dir| dir.join("library.txt"));
        let library = library_file
            .as_deref()
            .map(Library::load)
            .unwrap_or_default();
        let library_saved = library.to_text();
        // Go to folder's index is read at start, so it is ready when asked.
        indexer.read(&library.opened, &library.visited_outside());
        let tools = dirs::config_dir()
            .map(|dir| {
                let path = dir.join(tools::FILE_NAME);
                tools::write_ready_made(&path);
                ToolsFile::load(path)
            })
            .unwrap_or_default();
        let proxy = Mutex::new(self.proxy.clone());
        let runs = Runs::new(Arc::new(move || {
            if let Ok(proxy) = proxy.lock() {
                proxy.send_event(AppEvent::Ran).ok();
            }
        }));
        let remembered = dirs::config_dir()
            .map(|dir| Remembered::load(dir.join(remembered::FILE_NAME)))
            .unwrap_or_default();
        let proxy = Mutex::new(self.proxy.clone());
        let recycle = Recycle::new(Arc::new(move || {
            if let Ok(proxy) = proxy.lock() {
                proxy.send_event(AppEvent::Recycled).ok();
            }
        }));
        let index_asked = index_key(&library);
        let mut running = Running {
            gpu,
            egui,
            egui_state,
            session: Session::new(Viewing {
                sdr_white_nits,
                ..Viewing::default()
            }),
            loader,
            analyzer,
            images: HashMap::new(),
            shown_size: None,
            shown_path: None,
            image_used: HashMap::new(),
            display: screen,
            display_reader,
            monitor: window.current_monitor(),
            accent,
            fullscreen: false,
            dropped: Vec::new(),
            repaint_at: None,
            notice: None,
            library,
            library_file,
            library_saved,
            watcher,
            indexer,
            index_asked,
            covers: HashMap::new(),
            cover_used: HashMap::new(),
            covers_wanted: HashSet::new(),
            covers_white: sdr_white_nits,
            thumbs: HashMap::new(),
            thumb_stamps: HashMap::new(),
            thumb_textures: HashMap::new(),
            thumbs_requested: Vec::new(),
            frames: 0,
            first_frame_shown: false,
            timings: self.options.timings.then(Timings::default),
            repaint_loop: RepaintLoop::default(),
            tools,
            tools_checked: Instant::now(),
            runs,
            recycle,
            remembered,
            cli: crate::builtins::cli_program(),
            about,
            thumb_cache,
            temp_usage: temp_folder::UsageCheck::default(),
        };
        if let Some(path) = self.options.open_at_start.take() {
            running.open(&path);
        }
        for asked in std::mem::take(&mut self.asked_early) {
            running.asked(asked);
        }
        running.redraw("start");
        self.running = Some(running);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        if running.gpu.window.id() != window_id {
            return;
        }
        let started = Instant::now();
        let kind = timings::kind(&event);
        if let Some(timings) = running.timings.as_mut() {
            timings.report_when_due();
            if let WindowEvent::Moved(to) = event {
                timings.moved(to);
            }
        }
        let response = running
            .egui_state
            .on_window_event(&running.gpu.window, &event);
        // egui asks for a frame on the frame's own event too; eframe ignores
        // that, or every frame would ask for the next. And moving the window
        // changes nothing in it: a frame for each step of a drag, each
        // waiting for the display's refresh, holds the drag up.
        if response.repaint
            && !matches!(event, WindowEvent::RedrawRequested | WindowEvent::Moved(_))
        {
            running.redraw(kind);
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                running.gpu.reconfigure(size);
                running.redraw(kind);
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                running.gpu.reconfigure(running.gpu.window.inner_size());
                running.redraw(kind);
            }
            WindowEvent::Moved(_) => {
                if running.gpu.window.current_monitor() != running.monitor {
                    running.check_display();
                }
            }
            // Windows' HDR settings may have changed meanwhile.
            WindowEvent::Focused(true) => running.check_display(),
            WindowEvent::DroppedFile(path) => {
                running.dropped.push(path);
                running.redraw(kind);
            }
            WindowEvent::RedrawRequested => running.frame(),
            _ => {}
        }
        // A frame times itself.
        if kind != "RedrawRequested"
            && let Some(timings) = running.timings.as_mut()
        {
            timings.event(kind, started.elapsed());
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        if let AppEvent::Asked = event {
            let asked: Vec<Request> = self
                .asked
                .as_ref()
                .map(|asked| asked.try_iter().collect())
                .unwrap_or_default();
            match self.running.as_mut() {
                Some(running) => asked.into_iter().for_each(|asked| running.asked(asked)),
                None => self.asked_early.extend(asked),
            }
            return;
        }
        let Some(running) = self.running.as_mut() else {
            return;
        };
        match event {
            AppEvent::Decoded => {
                running.receive_decoded();
                running.receive_thumbnails();
                running.redraw("decoded");
            }
            AppEvent::Listed => {
                running.receive_listing();
                running.redraw("listed");
            }
            AppEvent::Measured => {
                running.receive_measured();
                running.redraw("measured");
            }
            AppEvent::Indexed => {
                if let Some(index) = running.indexer.try_next() {
                    running.library.index = Some(index);
                    running.redraw("indexed");
                }
            }
            AppEvent::DisplayChanged => running.check_display(),
            AppEvent::Ran => running.redraw("tool"),
            AppEvent::Recycled => running.redraw("recycled"),
            AppEvent::Asked => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        if let Some(timings) = running.timings.as_mut() {
            timings.report_when_due();
        }
        match running.repaint_at {
            Some(at) if at <= Instant::now() => {
                running.repaint_at = None;
                running.redraw(repaint_loop::EGUI_LATER);
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }

    /// Lets go of the window and everything tied to it while the event
    /// loop still runs. On Wayland, egui's clipboard has a thread that
    /// uses winit's display connection; dropped after `run_app` returns,
    /// when that connection is closed, the thread crashes. The tools' runs
    /// stay, for [`App::finish_tools`]. The inbox goes too: while the
    /// tools finish, a Theia started meanwhile opens a window of its own.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.asked = None;
        if let Some(running) = self.running.take() {
            self.closed_runs = Some(running.runs);
        }
    }
}

/// What Go to folder's index is read for: the library's folders, and the
/// recent folders outside it, sorted so that visiting them in another
/// order doesn't read the index again.
fn index_key(library: &Library) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut visited = library.visited_outside();
    visited.sort();
    (library.opened.clone(), visited)
}

impl Running {
    /// Read the display again, and pick the surface for it: after the
    /// window moves to another display, or comes back to the front.
    fn check_display(&mut self) {
        self.monitor = self.gpu.window.current_monitor();
        let screen = self.display_reader.read(&self.gpu.window);
        self.gpu.set_hdr(gpu::hdr_encoding(&screen));
        let reconfigured = self.gpu.reconfigure(self.gpu.window.inner_size());
        let changed = screen != self.display;
        if changed {
            info!(?screen, "display changed");
            self.display = screen;
        }
        if changed || reconfigured {
            self.redraw("display");
        }
    }

    /// Ask for a frame, for `why`; `--timings` counts the reasons.
    fn redraw(&mut self, why: &'static str) {
        if let Some(timings) = self.timings.as_mut() {
            timings.asked(why);
        }
        self.repaint_loop.asked(why);
        self.gpu.window.request_redraw();
    }

    /// What the image pipeline's output means: HDR on an HDR surface (scRGB,
    /// or PQ, which the composite pass converts to) while the display runs
    /// in HDR, otherwise SDR, where SDR white is the display's white.
    fn output(&self) -> Output {
        match (self.gpu.mode().output(), self.display.hdr_enabled) {
            (Output::ScRgb, Some(true) | None) => Output::ScRgb,
            _ => Output::Sdr,
        }
    }

    /// The nits of the UI's white: the system's SDR white in HDR (Windows'
    /// SDR content brightness, or the compositor's reference white on
    /// Linux), as other windows are shown.
    fn ui_white_nits(&self) -> f32 {
        match self.output() {
            Output::ScRgb => self
                .display
                .sdr_white_nits
                .unwrap_or(DEFAULT_SDR_WHITE_NITS),
            Output::Sdr => self.session.viewing.sdr_white_nits,
        }
    }

    /// The brightest the window can show: the display's peak in HDR, SDR
    /// white in SDR (FR-3.7).
    fn peak_nits(&self) -> Option<f32> {
        match self.output() {
            Output::ScRgb => self.session.peak_override.or(self.display.peak_nits),
            Output::Sdr => Some(self.session.viewing.sdr_white_nits),
        }
    }

    /// What another Theia handed over: open its path, and come to the
    /// front.
    fn asked(&mut self, asked: Request) {
        if let Some(path) = &asked.path {
            self.open(path);
        }
        let window = &self.gpu.window;
        if window.is_minimized() == Some(true) {
            window.set_minimized(false);
        }
        front::bring(window, asked.token.as_deref());
        self.redraw("asked");
    }

    /// Open a folder in the library, or an image in the image view, its
    /// folder becoming the library's place. Opened from outside, such as
    /// from Explorer, the command line or a drop, a folder outside the
    /// library is a visit: it shows under Recent and isn't kept.
    fn open(&mut self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        if path.is_dir() {
            self.notice = None;
            self.library.visit(&path);
            self.session.page = Page::Library;
            return;
        }
        match self.session.open(&path) {
            Ok(()) => {
                self.notice = None;
                if let Some(parent) = path.parent() {
                    self.library.visit(parent);
                }
                self.request_wanted();
            }
            Err(error) => {
                warn!(path = %path.display(), %error, "could not open");
                self.notice = Some(error.to_string());
                self.session.page = Page::Library;
            }
        }
    }

    /// The library's place, read again because it changed on disk.
    fn receive_listing(&mut self) {
        let Some(listing) = self.watcher.try_next() else {
            return;
        };
        // A file written again since its thumbnail was made: make it again,
        // and read the image again rather than show what it was. So too a
        // file that was missing when its thumbnail was asked for, such as
        // one put back from the Recycle Bin.
        let mut rewritten = false;
        for image in &listing.images {
            let changed = match self.thumb_stamps.get(&image.path) {
                Some(stamp) => (stamp.size, stamp.modified) != (image.size, image.modified),
                None => matches!(self.thumbs.get(&image.path), Some(Thumb::Failed(_))),
            };
            if changed {
                self.forget_thumbnail(&image.path);
                rewritten |= self.images.remove(&image.path).is_some();
                self.image_used.remove(&image.path);
            }
        }
        let steps_here = matches!(
            &listing.place,
            Place::Folder(path) if self.session.folder.as_ref() == Some(path)
        );
        self.library.listing = Some(listing);
        if steps_here {
            self.refresh_files();
        }
        if rewritten {
            self.request_wanted();
        }
    }

    /// The image view steps through the library's place in the library's
    /// order: a new capture joins it, and the current image stays.
    fn refresh_files(&mut self) {
        let white = self.session.viewing.sdr_white_nits;
        let thumbs = &self.thumbs;
        let files: Vec<PathBuf> = self
            .library
            .image_tiles(|path| is_hdr(thumbs, path, white))
            .into_iter()
            .map(|image| image.path.clone())
            .collect();
        // An image opened on its own that the library leaves out, such as
        // one of an unusual extension, keeps its own list.
        let keeps_current = self
            .session
            .current()
            .is_none_or(|current| files.iter().any(|file| file == current) || !current.exists());
        if keeps_current && files != self.session.files {
            self.session.refresh_files(files);
            self.request_wanted();
        }
    }

    fn forget_thumbnail(&mut self, path: &Path) {
        self.thumbs.remove(path);
        self.thumb_stamps.remove(path);
        self.thumb_textures.remove(path);
        self.covers.remove(path);
        self.cover_used.remove(path);
    }

    fn receive_thumbnails(&mut self) {
        while let Some(Thumbed { path, made }) = self.loader.try_next_thumbnail() {
            // Ask again next frame even if the list looks the same: the
            // loader left this path out while it was being made, and a
            // result thrown away below, or one without the pixels wanted
            // since, would otherwise never be asked for again.
            self.thumbs_requested.clear();
            // The file changed while it was being made: make it again.
            let listed = self
                .library
                .listing
                .iter()
                .flat_map(|listing| &listing.images)
                .find(|image| image.path == path);
            if let (Some(image), Some(stamp)) = (listed, made.stamp)
                && (stamp.size, stamp.modified) != (image.size, image.modified)
            {
                continue;
            }
            if let Some(stamp) = made.stamp {
                self.thumb_stamps.insert(path.clone(), stamp);
            }
            let thumb = match made.entry {
                Entry::Made { facts, pixels } => {
                    if let Some(pixels) = &pixels
                        && self.covers_wanted.contains(&path)
                    {
                        let picture = thumbs::sdr_picture(
                            &facts,
                            pixels,
                            self.session.viewing.sdr_white_nits,
                            COVER_WIDTH,
                        );
                        let texture = self.egui.load_texture(
                            format!("cover {}", path.display()),
                            picture,
                            egui::TextureOptions::LINEAR,
                        );
                        self.covers.insert(path.clone(), texture);
                        self.cover_used.insert(path.clone(), self.frames);
                    }
                    if let Some(pixels) = pixels {
                        match self.gpu.upload_thumbnail(facts.size, &pixels) {
                            Ok(texture) => {
                                let bytes = pixels.len() * 4;
                                self.thumb_textures.insert(
                                    path.clone(),
                                    ThumbTexture {
                                        texture,
                                        used: self.frames,
                                        bytes,
                                    },
                                );
                            }
                            Err(error) => {
                                self.thumbs.insert(path, Thumb::Failed(error.to_string()));
                                continue;
                            }
                        }
                    }
                    Thumb::Ready {
                        facts,
                        drawable: self.thumb_textures.contains_key(&path),
                    }
                }
                Entry::Failed(error) => Thumb::Failed(error),
            };
            self.thumbs.insert(path, thumb);
        }
        self.trim_thumbnail_textures();
    }

    /// Let go of the thumbnails longest unseen while there are more on the
    /// GPU than [`THUMBNAIL_TEXTURES`]; those wanted in the last frame
    /// stay.
    fn trim_thumbnail_textures(&mut self) {
        let mut total: usize = self.thumb_textures.values().map(|thumb| thumb.bytes).sum();
        if total <= THUMBNAIL_TEXTURES {
            return;
        }
        let mut unseen: Vec<(u64, PathBuf)> = self
            .thumb_textures
            .iter()
            .filter(|(_, thumb)| thumb.used < self.frames)
            .map(|(path, thumb)| (thumb.used, path.clone()))
            .collect();
        unseen.sort();
        for (_, path) in unseen {
            if total <= THUMBNAIL_TEXTURES {
                break;
            }
            if let Some(thumb) = self.thumb_textures.remove(&path) {
                total -= thumb.bytes;
            }
            if let Some(Thumb::Ready { drawable, .. }) = self.thumbs.get_mut(&path) {
                *drawable = false;
            }
        }
    }

    /// Ask the loader for the covers Go to folder shows and doesn't have
    /// and the thumbnails the library shows or will soon, with their
    /// pixels, then the facts of the rest of its place.
    fn request_thumbnails(&mut self, wanted: &[PathBuf], covers: &[PathBuf]) {
        for path in wanted {
            if let Some(thumb) = self.thumb_textures.get_mut(path) {
                thumb.used = self.frames;
            }
        }
        let mut jobs = Vec::new();
        let mut asked = HashSet::new();
        self.covers_wanted.clear();
        for path in covers {
            let failed = matches!(self.thumbs.get(path), Some(Thumb::Failed(_)));
            if !self.covers.contains_key(path) && !failed && asked.insert(path) {
                self.covers_wanted.insert(path.clone());
                jobs.push(ThumbJob {
                    path: path.clone(),
                    pixels: true,
                });
            }
        }
        for path in wanted {
            let ready = matches!(
                self.thumbs.get(path),
                Some(Thumb::Failed(_) | Thumb::Ready { drawable: true, .. })
            );
            if !ready && asked.insert(path) {
                jobs.push(ThumbJob {
                    path: path.clone(),
                    pixels: true,
                });
            }
        }
        for path in self
            .library
            .current_listing()
            .iter()
            .flat_map(|listing| place_thumbnails(listing))
        {
            if !self.thumbs.contains_key(path) && asked.insert(path) {
                jobs.push(ThumbJob {
                    path: path.clone(),
                    pixels: false,
                });
            }
        }
        if jobs != self.thumbs_requested {
            self.loader.request_thumbnails(jobs.clone());
            self.thumbs_requested = jobs;
        }
    }

    /// Go to folder's covers: made again when SDR white changes, and those
    /// longest unwanted let go of past [`COVERS_KEPT`]. `shown` are the
    /// covers it shows this frame.
    fn keep_covers(&mut self, shown: &[PathBuf]) {
        let white = self.session.viewing.sdr_white_nits;
        if white != self.covers_white {
            self.covers_white = white;
            self.covers.clear();
            self.cover_used.clear();
        }
        for path in shown {
            if let Some(used) = self.cover_used.get_mut(path) {
                *used = self.frames;
            }
        }
        if self.covers.len() <= COVERS_KEPT {
            return;
        }
        let mut unseen: Vec<(u64, PathBuf)> = self
            .cover_used
            .iter()
            .filter(|(_, used)| **used < self.frames)
            .map(|(path, used)| (*used, path.clone()))
            .collect();
        unseen.sort();
        for (_, path) in unseen {
            if self.covers.len() <= COVERS_KEPT {
                break;
            }
            self.covers.remove(&path);
            self.cover_used.remove(&path);
        }
    }

    /// Thumbnails done and needed for the library's place, while some are
    /// still being made.
    fn making(&self) -> Option<[usize; 2]> {
        let listing = self.library.current_listing()?;
        let needed: Vec<&PathBuf> = place_thumbnails(listing).collect();
        let done = needed
            .iter()
            .filter(|path| self.thumbs.contains_key(**path))
            .count();
        (done < needed.len()).then_some([done, needed.len()])
    }

    /// Keep the library between runs. Not while dragging, such as the size
    /// slider: when it is let go.
    fn save_library(&mut self) {
        if self.egui.input(|input| input.pointer.any_down()) {
            return;
        }
        let text = self.library.to_text();
        if text == self.library_saved {
            return;
        }
        if let Some(file) = &self.library_file {
            let written = file
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(file, &text));
            if let Err(error) = written {
                warn!(file = %file.display(), %error, "could not save the library");
            }
        }
        self.library_saved = text;
    }

    /// Ask the loader for the current image and its neighbors, or the
    /// comparison's. Others stay decoded within [`IMAGE_MEMORY`].
    fn request_wanted(&mut self) {
        let wanted = self.session.wanted();
        for path in &wanted {
            self.image_used.insert(path.clone(), self.frames);
        }
        let held: Vec<(PathBuf, usize, u64)> = self
            .images
            .iter()
            .map(|(path, slot)| {
                let bytes = match slot {
                    Slot::Ready(shown) => image_bytes(&shown.loaded.image),
                    Slot::Failed(_) => 0,
                };
                let used = self.image_used.get(path).copied().unwrap_or(0);
                (path.clone(), bytes, used)
            })
            .collect();
        for path in to_let_go(&held, &wanted, IMAGE_MEMORY) {
            self.images.remove(&path);
            self.image_used.remove(&path);
        }
        // A file that failed is read again when it is wanted again.
        self.images
            .retain(|path, slot| !matches!(slot, Slot::Failed(_)) || wanted.contains(path));
        let images = &self.images;
        self.loader
            .request(&wanted, |path| images.contains_key(path));
    }

    fn receive_decoded(&mut self) {
        let wanted = self.session.wanted();
        while let Some(loaded) = self.loader.try_next() {
            if !wanted.contains(&loaded.path) {
                debug!(path = %loaded.path.display(), "decoded but no longer wanted");
                continue;
            }
            let slot = match loaded.result {
                Ok(image) => match timed(|| self.gpu.upload(&image.image)) {
                    (Ok(texture), upload_time) => {
                        info!(
                            path = %loaded.path.display(),
                            width = image.image.width,
                            height = image.image.height,
                            color = %image.image.color,
                            decode_ms = image.decode_time.as_millis(),
                            upload_ms = upload_time.as_millis(),
                            "image ready"
                        );
                        // Statistics in the file's own color; Show as starts
                        // over for each image.
                        let color = image.image.color.clone();
                        self.analyzer.request(
                            loaded.path.clone(),
                            Arc::clone(&image.image),
                            color.clone(),
                        );
                        Slot::Ready(Box::new(Shown {
                            loaded: image,
                            texture,
                            stats: None,
                            measuring: Some(color),
                        }))
                    }
                    (Err(error), _) => Slot::Failed(error.to_string()),
                },
                Err(error) => Slot::Failed(error),
            };
            self.images.insert(loaded.path, slot);
        }
    }

    fn receive_measured(&mut self) {
        while let Some(Measured {
            path,
            color,
            result,
        }) = self.analyzer.try_next()
        {
            // Keep only the latest request's result.
            if let Some(Slot::Ready(shown)) = self.images.get_mut(&path)
                && shown.measuring.as_ref() == Some(&color)
            {
                shown.measuring = None;
                shown.stats = Some((color, result));
            }
        }
    }

    /// Measure the images on show in the color they are shown in: the
    /// current image, which Show as may change, or the comparison's, each
    /// in its own color.
    fn measure_shown(&mut self) {
        match self.session.page {
            Page::Compare => {
                let paths: Vec<PathBuf> = self
                    .session
                    .comparison
                    .iter()
                    .flat_map(|comparison| comparison.images.iter().map(|entry| entry.path.clone()))
                    .collect();
                for path in paths {
                    self.measure(&path, None);
                }
            }
            _ => {
                if let Some(path) = self.session.current().map(Path::to_owned) {
                    self.measure(&path, self.session.show_as);
                }
            }
        }
    }

    /// Measure an image in its color, or what `show_as` forces on it,
    /// unless that is measured or being measured.
    fn measure(&mut self, path: &Path, show_as: Option<ProfilePreset>) {
        let Some(Slot::Ready(shown)) = self.images.get_mut(path) else {
            return;
        };
        let color = color_as(show_as, &shown.loaded);
        let measured = matches!(&shown.stats, Some((measured, _)) if *measured == color);
        if !measured && shown.measuring.as_ref() != Some(&color) {
            self.analyzer.request(
                path.to_owned(),
                Arc::clone(&shown.loaded.image),
                color.clone(),
            );
            shown.measuring = Some(color);
        }
    }

    fn frame(&mut self) {
        let started = Instant::now();
        let size = self.gpu.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.frames += 1;
        if !self.dropped.is_empty() {
            let dropped = std::mem::take(&mut self.dropped);
            match (self.session.page, self.session.comparison.as_mut()) {
                // Dropped on the compare view, they join the comparison.
                (Page::Compare, Some(comparison)) => {
                    for path in dropped
                        .into_iter()
                        .filter(|path| folder::is_supported(path))
                    {
                        comparison.add(path);
                    }
                    self.request_wanted();
                }
                // Several files dropped at once: open the first.
                _ => self.open(&dropped[0]),
            }
        }

        self.settle_alignment();
        self.check_tools();
        self.forget_written();
        self.follow_recycled();

        let wanted_before = self.session.wanted();
        let raw_input = self.egui_state.take_egui_input(&self.gpu.window);
        let output = self.output();
        let ui_white_nits = self.ui_white_nits();
        let current_path = self.session.current().map(Path::to_owned);
        let peak_nits = self.peak_nits();
        let (current, stats) = match current_path.as_ref().and_then(|path| self.images.get(path)) {
            Some(Slot::Ready(shown)) => (
                Current::Ready(&shown.loaded),
                shown.stats_for(&active_color(&self.session, &shown.loaded)),
            ),
            Some(Slot::Failed(error)) => (Current::Failed(error), Stats::Measuring),
            None if current_path.is_some() => (Current::Loading, Stats::Measuring),
            None => (Current::None, Stats::Measuring),
        };
        let compared = match (&self.session.page, &self.session.comparison) {
            (Page::Compare, Some(comparison)) => comparison
                .images
                .iter()
                .map(|entry| (entry.path.clone(), compared(self.images.get(&entry.path))))
                .collect(),
            _ => HashMap::new(),
        };
        let making = self.making();
        let runs = self.runs.views();
        let recycled = self.recycle.notice().cloned();
        self.about.surface = self.gpu.surface();
        self.about.hdr_enabled = self.display.hdr_enabled;
        self.about.sdr_white_nits = self
            .display
            .sdr_white_nits
            .filter(|_| self.display.hdr_enabled == Some(true));
        self.about.thumbnails_size = self.thumb_cache.size();
        // Measured only while About shows it.
        if self.session.page == Page::Settings && self.session.settings_tab == SettingsTab::About {
            self.about.temp_usage = self.temp_usage.get(&self.about.temp_folder);
        }
        let mut view = views::Frame {
            session: &mut self.session,
            library: &mut self.library,
            thumbs: &self.thumbs,
            covers: &self.covers,
            making,
            current,
            stats,
            accent: self.accent,
            output,
            ui_white_nits,
            peak_nits,
            system_peak_nits: self.display.peak_nits,
            system_sdr_white: self.display.hdr_enabled == Some(true)
                && self.display.sdr_white_nits.is_some(),
            fullscreen: self.fullscreen,
            control_focused: self.egui.memory(|memory| memory.focused().is_some()),
            notice: self.notice.as_deref(),
            tools: &self.tools,
            runs: &runs,
            recycled: recycled.as_ref(),
            remembered: &self.remembered,
            cli: &self.cli,
            about: &self.about,
            actions: Vec::new(),
            image_area: None,
            compared,
            panes: Vec::new(),
            thumb_draws: Vec::new(),
            thumbs_wanted: Vec::new(),
            covers_shown: Vec::new(),
        };
        let mut full_output = self.egui.run_ui(raw_input, |ui| views::show(ui, &mut view));
        let causes = self.egui.repaint_causes();
        // Before this frame's actions ask for the next.
        if let Some(warning) = self.repaint_loop.frame(Instant::now(), &causes) {
            warn!("{warning}");
        }
        let actions = std::mem::take(&mut view.actions);
        let image_area = view.image_area;
        let panes = std::mem::take(&mut view.panes);
        let thumb_draws = std::mem::take(&mut view.thumb_draws);
        let thumbs_wanted = std::mem::take(&mut view.thumbs_wanted);
        let covers_shown = std::mem::take(&mut view.covers_shown);
        drop(view);

        self.egui_state.handle_platform_output(
            &self.gpu.window,
            std::mem::take(&mut full_output.platform_output),
        );
        for action in actions {
            self.act(action);
        }
        if self.session.wanted() != wanted_before {
            self.request_wanted();
        }
        self.track_shown();
        self.measure_shown();
        // Recent is read only for All folders, where it shows.
        let recent = match self.library.place {
            Place::Home => self.library.recent_at_home(),
            Place::Folder(_) => Vec::new(),
        };
        self.watcher
            .watch(&self.library.place, &self.library.opened, &recent);
        let index_key = index_key(&self.library);
        if self.library.go_to.take_reindex() || self.index_asked != index_key {
            self.indexer
                .read(&self.library.opened, &self.library.visited_outside());
            self.index_asked = index_key;
        }
        self.keep_covers(&covers_shown);
        self.request_thumbnails(&thumbs_wanted, &covers_shown);
        self.save_library();

        let ui = started.elapsed();
        if let Some(timings) = self.timings.as_mut() {
            timings.egui_causes(&causes);
        }
        let pixels_per_point = full_output.pixels_per_point;
        let paint_jobs = self.egui.tessellate(full_output.shapes, pixels_per_point);
        let tessellate = started.elapsed() - ui;
        let ui_brightness = match output {
            Output::ScRgb => ui_white_nits / SCRGB_WHITE_NITS,
            Output::Sdr => 1.0,
        };
        // A PQ surface's white is sent at 203 nits, which the compositor
        // shows at the display's SDR white, the UI's white here.
        let pq_unit_nits = match output {
            Output::ScRgb => SCRGB_WHITE_NITS * PQ_REFERENCE_WHITE_NITS / ui_white_nits,
            Output::Sdr => PQ_REFERENCE_WHITE_NITS,
        };
        // The brightest Theia sends on a PQ surface: the peak it fits
        // images to, or white in SDR.
        // An unknown peak is PQ's limit, as if nothing were said. Never
        // below white, which the UI always sends.
        self.gpu.set_content_peak(match output {
            Output::ScRgb => peak_nits.map_or(PQ_MAX_NITS, |peak| {
                (peak * PQ_REFERENCE_WHITE_NITS / ui_white_nits).max(PQ_REFERENCE_WHITE_NITS)
            }),
            Output::Sdr => PQ_REFERENCE_WHITE_NITS,
        });
        // The library's tiles and Settings sit on the page tone; the views'
        // images on the panel's.
        let background = match self.session.page {
            Page::Library | Page::Settings => tone::PAGE,
            Page::Image | Page::Compare => tone::PANEL,
        };
        let background = [background.r(), background.g(), background.b()]
            .map(|channel| f64::from(theme::linear_from_srgb(channel) * ui_brightness));
        let images = match self.session.page {
            Page::Image => image_draw(
                &self.session,
                &self.images,
                self.gpu.size(),
                image_area,
                output,
                peak_nits,
            )
            .into_iter()
            .collect(),
            Page::Compare => panes
                .iter()
                .filter_map(|pane| {
                    pane_draw(
                        pane,
                        &self.session,
                        &self.images,
                        self.gpu.size(),
                        output,
                        peak_nits,
                    )
                })
                .collect(),
            Page::Library => thumb_draws
                .iter()
                .filter_map(|draw| {
                    thumb_draw(
                        draw,
                        &self.thumbs,
                        &self.thumb_textures,
                        self.session.viewing.sdr_white_nits,
                        self.gpu.size(),
                        output,
                    )
                })
                .collect(),
            Page::Settings => Vec::new(),
        };
        let result = self.gpu.render(FrameDraw {
            paint_jobs: &paint_jobs,
            textures_delta: &full_output.textures_delta,
            pixels_per_point,
            images,
            ui_brightness,
            pq_unit_nits,
            background,
        });
        full_output.textures_delta.clear();
        if let Some(timings) = self.timings.as_mut() {
            timings.frame(FrameParts {
                ui,
                tessellate,
                gpu: self.gpu.last_frame,
                total: started.elapsed(),
            });
        }
        match result {
            Ok(()) => {
                if !self.first_frame_shown {
                    self.first_frame_shown = true;
                    info!(api = self.about.graphics.api, "first frame shown");
                }
            }
            Err(
                egui_wgpu::wgpu::SurfaceStatus::Lost | egui_wgpu::wgpu::SurfaceStatus::Outdated,
            ) => {
                self.gpu.reconfigure(self.gpu.window.inner_size());
                self.redraw("surface lost");
            }
            Err(status) => debug!(?status, "frame skipped"),
        }

        let delay = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap_or(Duration::MAX);
        if delay.is_zero() {
            self.redraw(repaint_loop::EGUI_NOW);
        } else if let Some(at) = Instant::now().checked_add(delay) {
            self.repaint_at = Some(self.repaint_at.map_or(at, |earlier| earlier.min(at)));
        }
    }

    /// When a different image comes on screen: keep or reset the view, and
    /// name the window after it.
    fn track_shown(&mut self) {
        let current = self.session.current().map(Path::to_owned);
        let size = match current.as_ref().and_then(|path| self.images.get(path)) {
            Some(Slot::Ready(shown)) => [shown.loaded.image.width, shown.loaded.image.height],
            _ => return,
        };
        if self.shown_path != current {
            self.session.image_changed(self.shown_size, size);
            self.shown_size = Some(size);
            let title = current
                .as_deref()
                .map(|path| format!("{} – Theia", folder::file_name(path)))
                .unwrap_or_else(|| "Theia".to_owned());
            self.gpu.window.set_title(&title);
            self.shown_path = current;
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::OpenImageDialog => {
                let mut dialog = FileDialog::new()
                    .set_title("Open an image")
                    .add_filter("Images", folder::EXTENSIONS);
                if let Some(folder) = self.dialog_folder() {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(path) = dialog.pick_file() {
                    self.open(&path);
                }
            }
            Action::OpenFolderDialog => {
                let mut dialog = FileDialog::new().set_title("Add a folder to the library");
                if let Some(folder) = self.dialog_folder() {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(path) = dialog.pick_folder() {
                    self.notice = None;
                    self.library.open_folder(&path);
                    self.session.page = Page::Library;
                }
            }
            Action::AddToComparisonDialog => {
                let mut dialog = FileDialog::new()
                    .set_title("Add images to the comparison")
                    .add_filter("Images", folder::EXTENSIONS);
                if let Some(folder) = &self.session.folder {
                    dialog = dialog.set_directory(folder);
                }
                if let (Some(paths), Some(comparison)) =
                    (dialog.pick_files(), self.session.comparison.as_mut())
                {
                    for path in paths.into_iter().filter(|path| folder::is_supported(path)) {
                        comparison.add(path);
                    }
                }
            }
            Action::SetFullscreen(on) => {
                self.fullscreen = on;
                self.gpu
                    .window
                    .set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
            }
            Action::ShowInExplorer(paths) => reveal::show_in_file_manager(paths),
            Action::RunTool {
                tool,
                input,
                values,
                write_to,
            } => {
                if let Some(tool) = self.tools.tools.get(tool) {
                    if tool.asks() {
                        let values = tools::values_for(tool, &values);
                        self.remembered.save(
                            &remembered::tool_section(&tool.name),
                            &values,
                            &[(WriteTo::KEY, write_to.text())],
                        );
                    }
                    // Only a tool with a dialog can be sent to the
                    // temporary folder.
                    let temp = (write_to == WriteTo::Temp && tool.asks())
                        .then_some(self.about.temp_folder.as_path());
                    match tools::prepare(tool, &input, &values, temp) {
                        Ok(prepared) => self.runs.start(prepared),
                        Err(why) => self.runs.not_started(&tool.name, &input, why),
                    }
                }
            }
            Action::RunPlugin {
                plugin,
                input,
                values,
                write_to,
            } => self.run_plugin(plugin, &input, &values, write_to),
            Action::StopRun(id) => self.runs.stop(id),
            Action::DismissRun(id) => self.runs.dismiss(id),
            Action::CompareRun(id) => {
                if let Some((input, Some(output))) = self.runs.paths(id)
                    && self.session.compare_pair(&input, &output)
                {
                    self.request_wanted();
                }
            }
            Action::KeepRun(id) => self.runs.keep(id),
            Action::CopyRunOutput(id) => {
                if let Some(printed) = self.runs.printed(id) {
                    self.egui_state.set_clipboard_text(printed);
                }
            }
            Action::OpenImage(path) => self.open(&path),
            Action::EditToolsFile => {
                if let Some(path) = &self.tools.path {
                    // Deleted since: the ready-made file again, to edit.
                    tools::write_ready_made(path);
                    reveal::open_in_default_app(path.clone());
                }
            }
            Action::OpenFolder(folder) => reveal::open_folder(folder),
            Action::MoveToBin(paths) => self.recycle.move_to_bin(paths, false),
            Action::AlsoMoveToBin(path) => self.recycle.move_to_bin(vec![path], true),
            Action::PutBack => self.recycle.put_back(),
            Action::DismissRecycled => self.recycle.dismiss(),
        }
        self.redraw("action");
    }

    /// Run one of Theia's own plugins on `input` (step 10b), remembering
    /// the values and where it writes for the next time. Into the
    /// temporary folder, the run knows where its file would have gone next
    /// to the image, for Keep.
    fn run_plugin(
        &mut self,
        plugin: Plugin,
        input: &Path,
        values: &theia_plugins::Values,
        write_to: WriteTo,
    ) {
        self.remembered
            .save(plugin.section(), values, &[(WriteTo::KEY, write_to.text())]);
        let next = plugin.output(input, values);
        let (output, keep_to) = match write_to {
            WriteTo::Next => (next, None),
            WriteTo::Temp => (
                temp_folder::redirect(&self.about.temp_folder, &next, input),
                Some(next),
            ),
        };
        if tools::same_file(&output, input)
            || keep_to
                .as_deref()
                .is_some_and(|to| tools::same_file(to, input))
        {
            self.runs.not_started(
                plugin.name(),
                input,
                "Its file would be the image itself.".to_owned(),
            );
            return;
        }
        info!(plugin = plugin.name(), input = %input.display(), output = %output.display(), ?values, "converting");
        let work = plugin.work(input, &output, values);
        self.runs
            .start_built_in(plugin.name(), input, output, keep_to, work);
    }

    /// Read the tools file again when it changed on disk, looking at most
    /// once a second. Settings asks for a frame each second, so its list
    /// follows edits while it shows. plugins.toml too.
    fn check_tools(&mut self) {
        if self.tools_checked.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.tools_checked = Instant::now();
        if self.remembered.changed()
            && let Some(path) = self.remembered.path().map(Path::to_owned)
        {
            info!(path = %path.display(), "plugins.toml changed");
            self.remembered = Remembered::load(path);
        }
        if self.tools.changed()
            && let Some(path) = self.tools.path.clone()
        {
            info!(path = %path.display(), "tools file changed");
            self.tools = ToolsFile::load(path);
        }
    }

    /// A tool's output written again: forget what was read of it before,
    /// so Compare, Open and the library show the new file. Its folder is
    /// often not the library's, whose watch would catch it, and hdrshot
    /// gives the file its input's modified time, which hides the change.
    ///
    /// A file Keep moved next to its image is followed there by the
    /// comparison and the images being stepped through, and both its
    /// places are read again: the new one may have held an older file of
    /// the same name.
    fn forget_written(&mut self) {
        let written = self.runs.take_written();
        let kept = self.runs.take_kept();
        if written.is_empty() && kept.is_empty() {
            return;
        }
        let mut forgot = false;
        for path in &written {
            info!(path = %path.display(), "a tool wrote it: read it again");
            forgot |= self.forget_file(path);
        }
        for (from, to) in &kept {
            self.session.moved(from, to);
            forgot |= self.forget_file(from);
            forgot |= self.forget_file(to);
        }
        if forgot || !kept.is_empty() {
            self.request_wanted();
        }
    }

    /// Forget what was read of a file and its thumbnail. Returns whether
    /// the image itself was read.
    fn forget_file(&mut self, path: &Path) -> bool {
        self.forget_thumbnail(path);
        self.loader.forget_stored_thumbnail(path);
        self.image_used.remove(path);
        self.images.remove(path).is_some()
    }

    /// Follow moves to the Recycle Bin: moved images leave the views and
    /// the caches, and Undo shows the image again in the image view.
    fn follow_recycled(&mut self) {
        for done in self.recycle.take_done() {
            match done {
                Done::Moved(paths) => {
                    self.session.remove_files(&paths);
                    for path in &paths {
                        self.forget_thumbnail(path);
                        self.images.remove(path);
                        self.image_used.remove(path);
                    }
                    self.request_wanted();
                }
                Done::PutBack(paths) => {
                    // Opening it would also send the library to its folder,
                    // leaving All folders and the filter.
                    if self.session.page == Page::Image
                        && let Some(first) = paths.first()
                    {
                        if self.session.put_back(first) {
                            self.request_wanted();
                        } else {
                            self.open(first);
                        }
                    }
                }
            }
            // The library shows the change without waiting for its next look.
            self.watcher.read_now();
        }
    }

    /// Once both images of a tool's comparison are read, scale the smaller
    /// up when the other is a whole multiple of its size, such as an
    /// upscale's 2×. An alignment set by hand stays.
    fn settle_alignment(&mut self) {
        let Some(comparison) = self.session.comparison.as_mut() else {
            return;
        };
        let Some((image, output)) = comparison.align_on_load.clone() else {
            return;
        };
        let size = |shown: &Shown| [shown.loaded.image.width, shown.loaded.image.height];
        let sizes = match (self.images.get(&image), self.images.get(&output)) {
            (Some(Slot::Ready(a)), Some(Slot::Ready(b))) => Some((size(a), size(b))),
            // Still being read.
            (None, _) | (_, None) => return,
            // One can't be read: nothing to line up.
            _ => None,
        };
        comparison.align_on_load = None;
        let Some((first_larger, factor)) = sizes.and_then(|(a, b)| compare::multiple(a, b)) else {
            return;
        };
        let smaller = if first_larger { &output } else { &image };
        if let Some(entry) = comparison
            .images
            .iter_mut()
            .find(|entry| entry.path == *smaller)
            && entry.alignment == Alignment::default()
        {
            entry.alignment.scale = factor as f32;
        }
    }

    /// Where the open dialogs start: the library's folder in the library,
    /// otherwise the image view's.
    fn dialog_folder(&self) -> Option<&Path> {
        match (&self.session.page, &self.library.place) {
            (Page::Library, Place::Folder(path)) => Some(path),
            _ => self.session.folder.as_deref(),
        }
    }
}

/// An image's samples in bytes, with its gain map's: as much again on the
/// GPU.
fn image_bytes(image: &DecodedImage) -> usize {
    let samples = match &image.samples {
        Samples::U8(samples) => samples.len(),
        Samples::U16(samples) => samples.len() * 2,
        Samples::F16(samples) => samples.len() * 2,
    };
    samples + image.gain_map.as_ref().map_or(0, |map| map.samples.len())
}

/// Of the images held, each with its bytes and when it was last wanted,
/// those to let go of so the ones not wanted fit in `budget`: the longest
/// unwanted first. Wanted images always stay.
fn to_let_go(held: &[(PathBuf, usize, u64)], wanted: &[PathBuf], budget: usize) -> Vec<PathBuf> {
    let mut unwanted: Vec<&(PathBuf, usize, u64)> = held
        .iter()
        .filter(|(path, ..)| !wanted.contains(path))
        .collect();
    let mut total: usize = unwanted.iter().map(|(_, bytes, _)| bytes).sum();
    unwanted.sort_by_key(|(_, _, used)| *used);
    let mut gone = Vec::new();
    for (path, bytes, _) in unwanted {
        if total <= budget {
            break;
        }
        total -= bytes;
        gone.push(path.clone());
    }
    gone
}

/// Trim the thumbnail cache to its cap, off the event loop.
fn trim_in_background(cache: Arc<Cache>) {
    let spawned = std::thread::Builder::new()
        .name("theia-trim".to_owned())
        .spawn(move || {
            if let Err(error) = cache.trim(thumbs::SIZE_CAP) {
                debug!(%error, "the thumbnail cache was not trimmed");
            }
        });
    if let Err(error) = spawned {
        warn!(%error, "the cache trimming thread did not start");
    }
}

/// The thumbnails a place needs: its images', then its folders' covers.
fn place_thumbnails(listing: &crate::library::Listing) -> impl Iterator<Item = &PathBuf> {
    listing.images.iter().map(|image| &image.path).chain(
        listing
            .folders
            .iter()
            .filter_map(|folder| folder.cover.as_ref()),
    )
}

/// Whether an image is brighter than SDR white somewhere, once known.
fn is_hdr(thumbs: &HashMap<PathBuf, Thumb>, path: &Path, sdr_white_nits: f32) -> Option<bool> {
    match thumbs.get(path) {
        Some(Thumb::Ready { facts, .. }) => Some(facts.brighter_than_sdr_white(sdr_white_nits)),
        _ => None,
    }
}

/// A library thumbnail to draw, if its pixels are on the GPU.
fn thumb_draw<'a>(
    draw: &ThumbDraw,
    thumbs: &HashMap<PathBuf, Thumb>,
    textures: &'a HashMap<PathBuf, ThumbTexture>,
    sdr_white_nits: f32,
    target: [u32; 2],
    output: Output,
) -> Option<ImageDraw<'a>> {
    let texture = textures.get(&draw.path)?;
    let Some(Thumb::Ready { facts, .. }) = thumbs.get(&draw.path) else {
        return None;
    };
    Some(ImageDraw {
        texture: &texture.texture,
        uniform: thumbnail_uniform(facts, draw.rect, sdr_white_nits, target, output),
        area: scissor(draw.clip),
    })
}

/// A thumbnail's PQ Rec. 2020 pixels shown as captured, at `rect` of a
/// `target` of physical pixels: no exposure or SDR preview, and relative
/// content's white at SDR white.
pub fn thumbnail_uniform(
    facts: &Facts,
    rect: Area,
    sdr_white_nits: f32,
    target: [u32; 2],
    output: Output,
) -> ImageUniform {
    let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
    let viewing = Viewing {
        sdr_white_nits,
        exposure_stops: if facts.relative {
            (sdr_white_nits / RELATIVE_WHITE_NITS).log2()
        } else {
            0.0
        },
        // Thumbnails are packed PQ: a gain map is already in them.
        ..Viewing::default()
    };
    ImageUniform::new(&color, &viewing, output).placed(
        [
            rect.left,
            rect.top,
            rect.left + rect.width,
            rect.top + rect.height,
        ],
        target,
        rect.width / facts.size[0].max(1) as f32,
    )
}

/// The image to draw under the UI, placed in its area. `peak_nits` sets
/// how much of a gain map shows.
fn image_draw<'a>(
    session: &Session,
    images: &'a HashMap<PathBuf, Slot>,
    target: [u32; 2],
    area: Option<Area>,
    output: Output,
    peak_nits: Option<f32>,
) -> Option<ImageDraw<'a>> {
    let area = area?;
    let path = session.current()?;
    let Some(Slot::Ready(shown)) = images.get(path) else {
        return None;
    };
    let image = &shown.loaded.image;
    let placement = session
        .viewport
        .placement(area, [image.width, image.height]);
    let color = active_color(session, &shown.loaded);
    let look = crate::inspect::sdr_look(
        image,
        &color,
        shown.stats_for(&color).ready(),
        &session.viewing,
        output,
        peak_nits,
    );
    let uniform = ImageUniform::new(&color, &session.viewing, output)
        .with_gain_map_of(image, &session.viewing, peak_nits)
        .with_sdr_look(look.as_ref(), &session.viewing, output)
        .placed(placement.rectangle(), target, placement.scale);
    Some(ImageDraw {
        texture: &shown.texture,
        uniform,
        area: scissor(area),
    })
}

/// A compare view pane's image, in its own color.
fn pane_draw<'a>(
    pane: &PaneDraw,
    session: &Session,
    images: &'a HashMap<PathBuf, Slot>,
    target: [u32; 2],
    output: Output,
    peak_nits: Option<f32>,
) -> Option<ImageDraw<'a>> {
    let Some(Slot::Ready(shown)) = images.get(&pane.path) else {
        return None;
    };
    let image = &shown.loaded.image;
    let look = crate::inspect::sdr_look(
        image,
        &image.color,
        shown.stats_for(&image.color).ready(),
        &session.viewing,
        output,
        peak_nits,
    );
    let uniform = ImageUniform::new(&image.color, &session.viewing, output)
        .with_gain_map_of(image, &session.viewing, peak_nits)
        .with_sdr_look(look.as_ref(), &session.viewing, output)
        .placed(pane.placement.rectangle(), target, pane.placement.scale);
    Some(ImageDraw {
        texture: &shown.texture,
        uniform,
        area: scissor(pane.clip),
    })
}

/// An area as whole pixels: left, top, width and height.
fn scissor(area: Area) -> [u32; 4] {
    let left = area.left.max(0.0).round() as u32;
    let top = area.top.max(0.0).round() as u32;
    let right = (area.left + area.width).max(0.0).round() as u32;
    let bottom = (area.top + area.height).max(0.0).round() as u32;
    [
        left,
        top,
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    ]
}

/// A comparison's image as the compare view sees it.
fn compared(slot: Option<&Slot>) -> Compared<'_> {
    match slot {
        Some(Slot::Ready(shown)) => Compared {
            current: Current::Ready(&shown.loaded),
            stats: shown.stats_for(&shown.loaded.image.color),
        },
        Some(Slot::Failed(error)) => Compared {
            current: Current::Failed(error),
            stats: Stats::Measuring,
        },
        None => Compared {
            current: Current::Loading,
            stats: Stats::Measuring,
        },
    }
}

/// The image's color, or what Show as forces on it.
fn active_color(session: &Session, loaded: &LoadedImage) -> ColorDescription {
    color_as(session.show_as, loaded)
}

fn color_as(show_as: Option<ProfilePreset>, loaded: &LoadedImage) -> ColorDescription {
    match show_as {
        Some(preset) => preset.apply_to(&loaded.image.color),
        None => loaded.image.color.clone(),
    }
}

/// What `work` gives, and how long it took.
fn timed<T>(work: impl FnOnce() -> T) -> (T, Duration) {
    let started = Instant::now();
    let result = work();
    (result, started.elapsed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_not_wanted_go_longest_unwanted_first() {
        let path = |name: &str| PathBuf::from(name);
        let held = [
            (path("current.jxr"), 60, 9),
            (path("old.jxr"), 60, 1),
            (path("older.jxr"), 60, 0),
            (path("recent.jxr"), 60, 8),
        ];
        let wanted = [path("current.jxr")];
        // Three unwanted, 180 bytes, in 120: the oldest goes.
        assert_eq!(to_let_go(&held, &wanted, 120), [path("older.jxr")]);
        assert_eq!(
            to_let_go(&held, &wanted, 60),
            [path("older.jxr"), path("old.jxr")]
        );
        // Wanted images stay, however large.
        assert_eq!(to_let_go(&held, &wanted, 0).len(), 3);
        assert!(to_let_go(&held, &wanted, 1000).is_empty());
    }
}
