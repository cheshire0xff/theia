//! The application: window events, the frame loop, and what is loaded.
//! Frames are drawn only when something changes (NFR-1.4): input, a
//! decoded image arriving, or an animation egui asks for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_winit::State as EguiWinitState;
use rfd::FileDialog;
use theia_codecs::Analysis;
use theia_core::color::{
    ColorDescription, DEFAULT_SDR_WHITE_NITS, Output, ProfilePreset, SCRGB_WHITE_NITS, Viewing,
};
use theia_render_wgpu::gfx::pipeline::ImageUniform;
use theia_render_wgpu::gfx::swapchain::SurfaceMode;
use theia_render_wgpu::gfx::texture::GfxTexture;
use tracing::{debug, info, warn};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::{Fullscreen, Window, WindowAttributes, WindowId};

use crate::display_info::{self, DisplayInfo};
use crate::folder;
use crate::gpu::{FrameDraw, Gpu, ImageDraw};
use crate::loader::{Analyzer, LoadedImage, Loader, Measured};
use crate::session::{Page, Session};
use crate::theme::{self, Accent, tone};
use crate::views::{self, Action, Compared, Current, PaneDraw, Stats};

const INITIAL_SIZE: PhysicalSize<u32> = PhysicalSize::new(1440, 900);

/// Events sent to the event loop from other threads.
#[derive(Clone, Copy, Debug)]
pub enum AppEvent {
    /// A decoder finished.
    Decoded,
    /// Statistics were measured.
    Measured,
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

pub struct App {
    proxy: EventLoopProxy<AppEvent>,
    open_at_start: Option<PathBuf>,
    running: Option<Running>,
}

impl App {
    pub fn new(proxy: EventLoopProxy<AppEvent>, open_at_start: Option<PathBuf>) -> Self {
        Self {
            proxy,
            open_at_start,
            running: None,
        }
    }
}

struct Running {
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
    display: DisplayInfo,
    accent: Accent,
    fullscreen: bool,
    dropped: Vec<PathBuf>,
    /// When egui wants the next frame, if not on the next input.
    repaint_at: Option<Instant>,
    /// An error to show on the start page, such as a folder without images.
    notice: Option<String>,
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_some() {
            return;
        }
        let window = Arc::new(
            event_loop
                .create_window(
                    WindowAttributes::default()
                        .with_title("Theia")
                        .with_inner_size(INITIAL_SIZE)
                        // Room for the top bar's controls and a short name.
                        .with_min_inner_size(LogicalSize::new(720.0, 480.0)),
                )
                .expect("failed to create the window"),
        );
        let gpu = pollster::block_on(Gpu::new(window.clone())).expect("GPU setup failed");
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
        let screen = read_display(&window);
        // SDR white starts where Windows puts it in HDR mode (FR-3.4).
        let sdr_white_nits = match (screen.hdr_enabled, screen.sdr_white_nits) {
            (Some(true), Some(nits)) => nits,
            _ => DEFAULT_SDR_WHITE_NITS,
        };
        info!(?screen, sdr_white_nits, "display");
        let proxy = self.proxy.clone();
        let loader = Loader::new(2, move || {
            proxy.send_event(AppEvent::Decoded).ok();
        });
        let proxy = self.proxy.clone();
        let analyzer = Analyzer::new(move || {
            proxy.send_event(AppEvent::Measured).ok();
        });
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
            display: screen,
            accent,
            fullscreen: false,
            dropped: Vec::new(),
            repaint_at: None,
            notice: None,
        };
        if let Some(path) = self.open_at_start.take() {
            running.open(&path);
        }
        running.gpu.window.request_redraw();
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
        let response = running
            .egui_state
            .on_window_event(&running.gpu.window, &event);
        if response.repaint {
            running.gpu.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                running.gpu.reconfigure(size);
                running.gpu.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                running.gpu.reconfigure(running.gpu.window.inner_size());
                running.gpu.window.request_redraw();
            }
            WindowEvent::Moved(_) | WindowEvent::Focused(true) => {
                // Another display, or Windows' HDR settings changed.
                running.gpu.reconfigure(running.gpu.window.inner_size());
                let screen = read_display(&running.gpu.window);
                if screen != running.display {
                    info!(?screen, "display changed");
                    running.display = screen;
                    running.gpu.window.request_redraw();
                }
            }
            WindowEvent::DroppedFile(path) => {
                running.dropped.push(path);
                running.gpu.window.request_redraw();
            }
            WindowEvent::RedrawRequested => running.frame(),
            _ => {}
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        match event {
            AppEvent::Decoded => {
                running.receive_decoded();
                running.gpu.window.request_redraw();
            }
            AppEvent::Measured => {
                running.receive_measured();
                running.gpu.window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        match running.repaint_at {
            Some(at) if at <= Instant::now() => {
                running.repaint_at = None;
                running.gpu.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn read_display(window: &Window) -> DisplayInfo {
    #[cfg(windows)]
    {
        use winit::platform::windows::MonitorHandleExtWindows;
        if let Some(monitor) = window.current_monitor() {
            return display_info::read(&monitor.native_id());
        }
    }
    let _ = window;
    DisplayInfo::default()
}

impl Running {
    /// What the image pipeline's output means: HDR on an scRGB surface
    /// while the display runs in HDR, otherwise SDR, where SDR white is the
    /// display's white.
    fn output(&self) -> Output {
        match (self.gpu.mode(), self.display.hdr_enabled) {
            (SurfaceMode::ScRgb, Some(true) | None) => Output::ScRgb,
            _ => Output::Sdr,
        }
    }

    /// The nits of the UI's white: Windows' SDR white in HDR, as other
    /// windows are shown.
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

    fn open(&mut self, path: &Path) {
        match self.session.open(path) {
            Ok(()) => {
                self.notice = None;
                self.request_wanted();
            }
            Err(error) => {
                warn!(path = %path.display(), %error, "could not open");
                self.notice = Some(error.to_string());
                self.session.page = Page::Start;
            }
        }
    }

    /// Ask the loader for the current image and its neighbors, and let go of
    /// the others.
    fn request_wanted(&mut self) {
        let wanted = self.session.wanted();
        self.images.retain(|path, _| wanted.contains(path));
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
                Ok(image) => match self.gpu.upload(&image.image) {
                    Ok(texture) => {
                        info!(
                            path = %loaded.path.display(),
                            width = image.image.width,
                            height = image.image.height,
                            color = %image.image.color,
                            decode_ms = image.decode_time.as_millis(),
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
                    Err(error) => Slot::Failed(error.to_string()),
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
        let size = self.gpu.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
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
        let mut view = views::Frame {
            session: &mut self.session,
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
            actions: Vec::new(),
            image_area: None,
            compared,
            panes: Vec::new(),
        };
        let mut full_output = self.egui.run_ui(raw_input, |ui| views::show(ui, &mut view));
        let actions = std::mem::take(&mut view.actions);
        let image_area = view.image_area;
        let panes = std::mem::take(&mut view.panes);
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

        let pixels_per_point = full_output.pixels_per_point;
        let paint_jobs = self.egui.tessellate(full_output.shapes, pixels_per_point);
        let ui_brightness = match output {
            Output::ScRgb => ui_white_nits / SCRGB_WHITE_NITS,
            Output::Sdr => 1.0,
        };
        let panel = [tone::PANEL.r(), tone::PANEL.g(), tone::PANEL.b()]
            .map(|channel| f64::from(theme::linear_from_srgb(channel) * ui_brightness));
        let images = match self.session.page {
            Page::Image => image_draw(
                &self.session,
                &self.images,
                self.gpu.size(),
                image_area,
                output,
            )
            .into_iter()
            .collect(),
            Page::Compare => panes
                .iter()
                .filter_map(|pane| {
                    pane_draw(pane, &self.session, &self.images, self.gpu.size(), output)
                })
                .collect(),
            Page::Start => Vec::new(),
        };
        let result = self.gpu.render(FrameDraw {
            paint_jobs: &paint_jobs,
            textures_delta: &full_output.textures_delta,
            pixels_per_point,
            images,
            ui_brightness,
            background: panel,
        });
        full_output.textures_delta.clear();
        match result {
            Ok(()) => {}
            Err(
                egui_wgpu::wgpu::SurfaceStatus::Lost | egui_wgpu::wgpu::SurfaceStatus::Outdated,
            ) => {
                self.gpu.reconfigure(self.gpu.window.inner_size());
                self.gpu.window.request_redraw();
            }
            Err(status) => debug!(?status, "frame skipped"),
        }

        let delay = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|viewport| viewport.repaint_delay)
            .unwrap_or(Duration::MAX);
        if delay.is_zero() {
            self.gpu.window.request_redraw();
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
                if let Some(folder) = &self.session.folder {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(path) = dialog.pick_file() {
                    self.open(&path);
                }
            }
            Action::OpenFolderDialog => {
                let mut dialog = FileDialog::new().set_title("Open a folder");
                if let Some(folder) = &self.session.folder {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(path) = dialog.pick_folder() {
                    self.open(&path);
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
        }
        self.gpu.window.request_redraw();
    }
}

/// The image to draw under the UI, placed in its area.
fn image_draw<'a>(
    session: &Session,
    images: &'a HashMap<PathBuf, Slot>,
    target: [u32; 2],
    area: Option<crate::viewport::Area>,
    output: Output,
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
    let uniform = ImageUniform::new(&color, &session.viewing, output).placed(
        placement.rectangle(),
        target,
        placement.scale,
    );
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
) -> Option<ImageDraw<'a>> {
    let Some(Slot::Ready(shown)) = images.get(&pane.path) else {
        return None;
    };
    let uniform = ImageUniform::new(&shown.loaded.image.color, &session.viewing, output).placed(
        pane.placement.rectangle(),
        target,
        pane.placement.scale,
    );
    Some(ImageDraw {
        texture: &shown.texture,
        uniform,
        area: scissor(pane.clip),
    })
}

/// An area as whole pixels: left, top, width and height.
fn scissor(area: crate::viewport::Area) -> [u32; 4] {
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
