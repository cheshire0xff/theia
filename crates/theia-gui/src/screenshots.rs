//! Headless screenshots of the views, to check their layout by eye without
//! opening a window. They draw with the app's own renderer into an SDR
//! texture and are written to `target/screenshots`. Run them with
//! `cargo test -p theia-gui screenshots -- --ignored`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use egui::{Event, Key, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use egui_wgpu::wgpu;
use theia_codecs::Exif;
use theia_codecs::exif::{Group, IMAGE_DESCRIPTION, SOFTWARE, Tag, Value};
use theia_codecs::{
    DecodedImage, Samples, SourceFormat, SourceInfo, THUMBNAIL_MAX, make_thumbnail,
};
use theia_core::color::{
    ColorDescription, ColorOrigin, Output, Primaries, SdrHighlights, Transfer, Viewing,
};
use theia_render_wgpu::gfx::swapchain::SurfaceMode;
use theia_sets::{Image, Set};

use crate::about::{About, Build, Graphics, Reporter};
use crate::compare::Layout;
use crate::difference::{self, Maps};
use crate::draw::{self, Drawing, Shown, Slot, ThumbTexture};
use crate::gpu::{self, ApiChoice, FrameDraw, Renderer};
use crate::library::{FolderTile, ImageFile, Library, Listing, Place};
use crate::loader::{LoadedImage, decode};
use crate::recycle::{Notice, Problem};
use crate::runs::{End, RunView};
use crate::session::{CompareTab, DetailsTab, Page, Session, SettingsTab};
use crate::sets::{FolderSets, SetHere};
use crate::theme::{self, Accent};
use crate::thumbs::{Entry, Facts, entry_of};
use crate::tools::{self, ToolsFile};
use crate::views::{self, Frame, Thumb};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// A test picture: a sky, a sun and hills, tinted per image.
fn picture(name: &str, size: [u32; 2], tint: [f32; 3]) -> LoadedImage {
    let [width, height] = size;
    let mut samples = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let hill = 0.62 + 0.06 * (u * 11.0).sin() + 0.03 * (u * 23.0).cos();
            let sun = ((u - 0.62).powi(2) + (v - 0.45).powi(2)).sqrt();
            let rgb = if v > hill {
                [0.08, 0.06, 0.12]
            } else if sun < 0.05 {
                [1.0, 0.97, 0.9]
            } else {
                let glow = (0.3 - sun).max(0.0) * 2.0;
                [
                    0.15 + 0.8 * v + glow,
                    0.2 + 0.5 * v + glow * 0.7,
                    0.45 + 0.2 * v,
                ]
            };
            for (channel, value) in rgb.iter().enumerate() {
                samples.push(((value * tint[channel]).clamp(0.0, 1.0) * 255.0) as u8);
            }
            samples.push(255);
        }
    }
    LoadedImage {
        image: Arc::new(DecodedImage {
            path: PathBuf::from(name),
            width,
            height,
            samples: Samples::U8(samples),
            color: ColorDescription::srgb(ColorOrigin::FormatDefault),
            gain_map: None,
            source: SourceInfo::new(SourceFormat::Png, 8),
        }),
        file_bytes: 3_250_000,
        decode_time: Duration::ZERO,
    }
}

/// The test picture as an HDR capture: the same light, in linear scRGB.
fn capture(name: &str, size: [u32; 2], tint: [f32; 3], format: SourceFormat) -> LoadedImage {
    let mut capture = picture(name, size, tint);
    let image = Arc::get_mut(&mut capture.image).expect("no one else has it");
    let Samples::U8(samples) = &image.samples else {
        unreachable!("8-bit samples");
    };
    // 1.0 is 80 nits there, and the picture's white 203.
    let light = |value: f32| Transfer::Srgb.decode_channel(0, value) * 203.0 / 80.0;
    let samples = samples.iter().enumerate().map(|(index, value)| {
        let value = f32::from(*value) / 255.0;
        let is_alpha = index % 4 == 3;
        half::f16::from_f32(if is_alpha { value } else { light(value) })
    });
    image.samples = Samples::F16(samples.collect());
    image.color = ColorDescription::new(
        Primaries::SRGB,
        Transfer::LinearScrgb,
        ColorOrigin::FormatDefault,
    );
    image.source = SourceInfo::new(format, 16);
    capture
}

/// A copy of the test picture with noise that grows to the right and down,
/// up to `most` codes, so that its map has every color.
fn noisy_copy(name: &str, size: [u32; 2], most: f32) -> LoadedImage {
    let mut copy = picture(name, size, [1.0; 3]);
    let image = Arc::get_mut(&mut copy.image).expect("no one else has it");
    let Samples::U8(samples) = &mut image.samples else {
        unreachable!("8-bit samples");
    };
    let [width, height] = size;
    let (pixels, _) = samples.as_chunks_mut::<4>();
    for (index, pixel) in pixels.iter_mut().enumerate() {
        let (x, y) = (index as u32 % width, index as u32 / width);
        // Grains of 3 by 3 pixels: finer ones mostly average out.
        let mut hash = (x / 3).wrapping_mul(0x9e37_79b1) ^ (y / 3).wrapping_mul(0x85eb_ca77);
        hash = (hash ^ (hash >> 15)).wrapping_mul(0x2c1b_3c6d);
        let noise = (hash >> 24) as f32 / 127.5 - 1.0;
        let amount = most * noise * (x as f32 / width as f32) * (y as f32 / height as f32);
        for channel in &mut pixel[..3] {
            *channel = (f32::from(*channel) + amount).clamp(0.0, 255.0) as u8;
        }
    }
    copy
}

const NAMES: [&str; 5] = [
    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.18.20.56.jxr",
    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.18.20.56.avif",
    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.18.20.56 enhanced.png",
    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.18.20.56.jpg",
    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.19.02.11.jxr",
];

const TINTS: [[f32; 3]; 5] = [
    [1.0, 1.0, 1.0],
    [0.9, 1.0, 1.1],
    [1.15, 0.95, 0.85],
    [0.8, 0.9, 1.2],
    [1.0, 0.8, 1.0],
];

/// The test pictures, named as if in `folder`.
fn pictures(folder: &str) -> Vec<LoadedImage> {
    NAMES
        .iter()
        .zip(TINTS)
        .enumerate()
        .map(|(index, (name, tint))| {
            // One smaller shot, as a 2560-wide capture beside 3840-wide ones.
            let size = if index == 2 { [640, 360] } else { [960, 540] };
            picture(&format!("{folder}{name}"), size, tint)
        })
        .collect()
}

/// The same, with the JPEG XR and AVIF ones in HDR.
fn captures(folder: &str) -> Vec<LoadedImage> {
    let mut images = pictures(folder);
    for (image, tint) in images.iter_mut().zip(TINTS) {
        let name = image.image.path.display().to_string();
        let format = crate::folder::format_of(&image.image.path);
        if let Some(format @ (SourceFormat::JpegXr | SourceFormat::Avif)) = format {
            *image = capture(&name, [960, 540], tint, format);
        }
    }
    images
}

struct Shooter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The test pictures' paths in order, and the pictures as the app keeps
    /// its images.
    paths: Vec<PathBuf>,
    images: HashMap<PathBuf, Slot>,
    /// What each test picture's thumbnail measured, and its pixels.
    thumbnails: Vec<(Facts, Vec<u32>)>,
    /// The maps of Difference, unless the shots are of measuring them.
    maps: Maps,
    measuring: bool,
    /// Each test picture as Go to folder's SDR cover.
    covers: Vec<egui::ColorImage>,
    renderer: Renderer,
    folder: PathBuf,
    /// The library the next shots show.
    library: Library,
    /// What All folders holds, for [`Self::library_home`].
    home_listing: Option<Listing>,
    thumbs: HashMap<PathBuf, Thumb>,
    thumb_textures: HashMap<PathBuf, ThumbTexture>,
    /// The test picture each library image shows.
    pictures: HashMap<PathBuf, usize>,
    /// Thumbnails made and in all, shown in a folder of images.
    making: Option<[usize; 2]>,
    /// The output and peak the views are told the window has. The pictures
    /// still draw in SDR.
    display: (Output, Option<f32>),
    /// The tools file and the runs' notices the views show.
    tools: ToolsFile,
    runs: Vec<RunView>,
    /// The Recycle Bin's notice the views show.
    recycled: Option<Notice>,
    /// What Settings' About tab shows.
    about: About,
    /// What the plugins' dialogs remember: where each writes.
    remembered: crate::remembered::Remembered,
    /// Inter in place of Segoe UI, as on Linux.
    inter: bool,
    /// Seconds from one frame to the next: half of one, so popups have
    /// faded in, and less to catch something moving.
    step: f64,
}

impl Shooter {
    /// The test pictures, shot into `target/screenshots`.
    fn new() -> Option<Self> {
        Self::in_folder("")
    }

    /// The test pictures, named as if in `folder`.
    fn in_folder(folder: &str) -> Option<Self> {
        Self::of(pictures(folder))
    }

    /// `images`, shot into `target/screenshots`.
    fn of(images: Vec<LoadedImage>) -> Option<Self> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
        let mut shooter = Self::with(images, folder)?;
        shooter.making = Some([268, 312]);
        Some(shooter)
    }

    /// Shoots `images` into `folder`, or None without a GPU adapter.
    fn with(images: Vec<LoadedImage>, folder: PathBuf) -> Option<Self> {
        let (device, queue) = gpu::test_device()?;
        let renderer = Renderer::new(&device, &queue, FORMAT, [1, 1]);
        let mut covers = Vec::new();
        let thumbnails = images
            .iter()
            .map(|loaded| {
                let thumbnail = make_thumbnail(&loaded.image, &loaded.image.color, THUMBNAIL_MAX);
                let Entry::Made {
                    facts,
                    pixels: Some(pixels),
                } = entry_of(&thumbnail, loaded.image.is_hdr())
                else {
                    unreachable!("a thumbnail has pixels");
                };
                covers.push(crate::thumbs::sdr_picture(&facts, &pixels, 203.0, 128));
                (facts, pixels)
            })
            .collect();
        let paths = images
            .iter()
            .map(|loaded| loaded.image.path.clone())
            .collect();
        let images = images
            .into_iter()
            .map(|loaded| {
                let texture = renderer
                    .upload(&device, &queue, &loaded.image)
                    .expect("fits");
                let path = loaded.image.path.clone();
                (path, Slot::Ready(Box::new(Shown::test(loaded, texture))))
            })
            .collect();
        std::fs::create_dir_all(&folder).ok()?;
        let mut shooter = Self {
            device,
            queue,
            paths,
            images,
            maps: Maps::default(),
            measuring: false,
            thumbnails,
            covers,
            renderer,
            folder,
            library: Library::default(),
            home_listing: None,
            thumbs: HashMap::new(),
            thumb_textures: HashMap::new(),
            pictures: HashMap::new(),
            making: None,
            display: (Output::Sdr, Some(203.0)),
            tools: ToolsFile::default(),
            runs: Vec::new(),
            recycled: None,
            about: About::test(),
            remembered: Default::default(),
            inter: false,
            step: 0.5,
        };
        // For the strip.
        for (index, path) in shooter.paths.clone().into_iter().enumerate() {
            let thumb = Thumb::Ready {
                facts: shooter.thumbnails[index].0,
                drawable: true,
            };
            shooter.add_thumbnail(path, index, thumb);
        }
        Some(shooter)
    }

    /// A library of captures: three game folders opened, the first with
    /// two subfolders and 14 images of the test pictures. Some are HDR,
    /// one couldn't be read and one is still being made.
    fn fill_library(&mut self) {
        let root = PathBuf::from(r"D:\Captures");
        let games = ["Cyberpunk 2077", "Alan Wake 2", "Forza Horizon 5"];
        let opened: Vec<PathBuf> = games.iter().map(|game| root.join(game)).collect();
        let cyberpunk = opened[0].clone();
        let mut images = Vec::new();
        for index in 0..14u32 {
            let minute = 18 + index / 3;
            let second = (index * 17) % 60;
            let extension = ["jxr", "avif", "png", "jxr", "jpg"][index as usize % 5];
            let name = if index == 4 {
                format!(
                    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.{minute:02}.{second:02}.11 photo mode enhanced.{extension}"
                )
            } else {
                format!(
                    "Cyberpunk 2077 Screenshot 2026.11.29 - 12.{minute:02}.{second:02}.11.{extension}"
                )
            };
            images.push(ImageFile {
                path: cyberpunk.join(name),
                size: 3_000_000,
                modified: u64::from(index) * 1_000_000_000,
            });
        }
        let folder_tile =
            |path: PathBuf, images: usize, folders: usize, cover: Option<PathBuf>| FolderTile {
                path,
                images,
                folders,
                cover,
                newest: 0,
                error: None,
            };
        let subfolders = vec![
            folder_tile(
                cyberpunk.join("Photo mode"),
                48,
                0,
                Some(cyberpunk.join("Photo mode").join("a.jxr")),
            ),
            folder_tile(
                cyberpunk.join("Benchmarks"),
                12,
                2,
                Some(cyberpunk.join("Benchmarks").join("b.png")),
            ),
        ];
        let roots = vec![
            folder_tile(opened[0].clone(), 14, 2, Some(images[13].path.clone())),
            folder_tile(
                opened[1].clone(),
                230,
                0,
                Some(root.join("Alan Wake 2").join("c.jxr")),
            ),
            folder_tile(opened[2].clone(), 0, 0, None),
        ];
        let mut library = Library {
            opened: opened.clone(),
            place: Place::Folder(cyberpunk.clone()),
            ..Library::default()
        };
        library.listing = Some(Listing {
            place: library.place.clone(),
            folders: subfolders.clone(),
            recent: Vec::new(),
            images: images.clone().into(),
            error: None,
        });
        // Go to folder's index: the opened folders, their subfolders, and
        // an old PC's Cyberpunk 2077 opened too, so two share a name.
        let old = PathBuf::from(r"E:\Old PC\Captures\Cyberpunk 2077");
        let cover = |index: usize| Some(images[index].path.clone());
        library.opened.push(old.clone());
        library.index = Some(crate::library::FolderIndex {
            opened: library.opened.clone(),
            folders: subfolders
                .iter()
                .cloned()
                .chain([
                    folder_tile(opened[0].clone(), 14, 2, cover(13)),
                    folder_tile(opened[1].clone(), 230, 0, cover(1)),
                    folder_tile(opened[2].clone(), 88, 0, cover(2)),
                    folder_tile(old.join("Photo mode"), 95, 0, cover(6)),
                    folder_tile(old.clone(), 31, 1, cover(7)),
                ])
                .collect(),
        });
        // A visit: a folder opened from Explorer, not kept, with a long
        // path to cut in the middle.
        let visit = PathBuf::from(r"E:\Unreal Engine\ForestBenchmark\Saved\Inspect");
        library.visits = vec![visit.clone()];
        library.recent = vec![
            visit.clone(),
            opened[2].clone(),
            cyberpunk.join("Photo mode"),
            opened[1].clone(),
            old.join("Photo mode"),
        ];
        let recent = vec![
            folder_tile(visit, 9, 0, cover(5)),
            subfolders[0].clone(),
            folder_tile(old.join("Photo mode"), 95, 0, cover(6)),
        ];
        self.library = library;
        self.home_listing = Some(Listing {
            place: Place::Home,
            folders: roots,
            recent,
            images: std::sync::Arc::default(),
            error: None,
        });
        self.thumbs.clear();
        self.thumb_textures.clear();
        self.pictures.clear();
        let covers = subfolders
            .iter()
            .chain(
                self.home_listing
                    .iter()
                    .flat_map(|listing| listing.folders.iter().chain(&listing.recent)),
            )
            .filter_map(|folder| folder.cover.clone());
        let paths: Vec<PathBuf> = images
            .iter()
            .map(|image| image.path.clone())
            .chain(covers)
            .collect();
        for (index, path) in paths.into_iter().enumerate() {
            let picture = index % self.thumbnails.len();
            let mut facts = self.thumbnails[picture].0;
            // The JPEG XR captures are HDR, brighter than SDR white, and
            // the others SDR, whichever test picture they show.
            facts.hdr_file = path.extension().is_some_and(|extension| extension == "jxr");
            if facts.hdr_file {
                facts.relative = false;
                facts.peak = 1_560.0 - 130.0 * (index % 4) as f32;
            }
            let thumb = match index {
                // Not readable, and still being made.
                9 => Thumb::Failed("the file ends early".to_owned()),
                11 => continue,
                _ => Thumb::Ready {
                    facts,
                    drawable: true,
                },
            };
            self.add_thumbnail(path, picture, thumb);
        }
    }

    /// Show a test picture as the thumbnail of `path`.
    fn add_thumbnail(&mut self, path: PathBuf, picture: usize, thumb: Thumb) {
        let (facts, pixels) = &self.thumbnails[picture];
        let texture = ThumbTexture {
            texture: self
                .renderer
                .upload_thumbnail(&self.device, &self.queue, facts.size, pixels)
                .expect("fits"),
            used: 0,
            bytes: 0,
        };
        self.thumbs.insert(path.clone(), thumb);
        self.thumb_textures.insert(path.clone(), texture);
        self.pictures.insert(path, picture);
    }

    /// Browse All folders.
    fn library_home(&mut self) {
        self.library.place = Place::Home;
        self.library.listing = self.home_listing.clone();
    }

    fn session(&self, page: Page, count: usize) -> Session {
        let mut session = Session::new(Viewing::default());
        let folder = self.paths[0].parent().map(Path::to_owned);
        session.view(folder, self.paths.clone(), 0);
        for file in &self.paths[..count] {
            session.toggle_mark_of(file);
        }
        match page {
            Page::Compare => assert!(session.start_comparing()),
            Page::Library => session.page = Page::Library,
            Page::Settings => session.open_settings(),
            Page::Image => {}
        }
        session
    }

    /// The library page, with `marked` of the library's images marked.
    fn library_session(&self, marked: &[usize]) -> Session {
        let mut session = Session::new(Viewing::default());
        let images = self
            .library
            .listing
            .iter()
            .flat_map(|listing| listing.images.iter())
            .map(|image| image.path.clone())
            .collect::<Vec<_>>();
        for index in marked {
            session.toggle_mark_of(&images[*index]);
        }
        session
    }

    /// Work out the maps a comparison wants, as the app does in the
    /// background.
    fn work_out_maps(&mut self, session: &Session) {
        let Some(comparison) = session.comparison.as_ref().filter(|_| !self.measuring) else {
            return;
        };
        let compared = draw::compared(session, &self.images);
        let wanted = difference::wanted(comparison, session.viewing.sdr_white_nits, |index| {
            compared[&comparison.images[index].path].current
        });
        for couple in wanted.into_iter().flatten() {
            if !self.maps.has(&couple) {
                let worked = difference::work_out(&couple);
                self.maps.add(couple, worked, |map| {
                    let upload = self.renderer.upload_map(&self.device, &self.queue, map);
                    Some(upload.expect("fits"))
                });
            }
        }
    }

    /// Run frames with the events of each, then draw the last into
    /// `name.png`, `size` points large at `scale` pixels per point.
    fn shoot(
        &mut self,
        name: &str,
        session: &mut Session,
        size: [f32; 2],
        scale: f32,
        frames: Vec<Vec<Event>>,
    ) {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        let accent = Accent::from_rgb([0x00, 0x78, 0xd4]);
        theme::install(&ctx, accent);
        if self.inter {
            theme::use_inter(&ctx);
        }
        let pixels = [(size[0] * scale) as u32, (size[1] * scale) as u32];
        self.renderer.resize(&self.device, pixels);
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Screenshot"),
            size: wgpu::Extent3d {
                width: pixels[0],
                height: pixels[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        // Go to folder's covers, as the app makes them.
        let covers: HashMap<PathBuf, egui::TextureHandle> = self
            .pictures
            .iter()
            .map(|(path, picture)| {
                let texture = ctx.load_texture(
                    path.display().to_string(),
                    self.covers[*picture].clone(),
                    egui::TextureOptions::LINEAR,
                );
                (path.clone(), texture)
            })
            .collect();
        // Icons load in the first frames; then the given ones.
        let mut all = vec![Vec::new(), Vec::new()];
        all.extend(frames);
        all.push(Vec::new());
        for (number, events) in all.into_iter().enumerate() {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0], size[1]))),
                time: Some(number as f64 * self.step),
                predicted_dt: self.step as f32,
                events,
                viewports: std::iter::once((
                    egui::ViewportId::ROOT,
                    egui::ViewportInfo {
                        native_pixels_per_point: Some(scale),
                        ..Default::default()
                    },
                ))
                .collect(),
                ..RawInput::default()
            };
            self.work_out_maps(session);
            let images = &self.images;
            let maps = &self.maps;
            let library = &mut self.library;
            let thumbs = &self.thumbs;
            let covers = &covers;
            let making = self.making;
            let tools = &self.tools;
            let runs = &self.runs[..];
            let recycled = self.recycled.as_ref();
            let about = &self.about;
            let remembered = &self.remembered;
            let (output_kind, peak_nits) = self.display;
            let mut panes = Vec::new();
            let mut thumb_draws = Vec::new();
            let mut image_area = None;
            let output = ctx.run_ui(input, |ui| {
                let (current, stats) = draw::current(session, images);
                let compared = draw::compared(session, images);
                // Thumbnails being made, in a folder of images.
                let making = making.filter(|_| {
                    library
                        .current_listing()
                        .is_some_and(|listing| !listing.images.is_empty())
                });
                let mut frame = Frame {
                    current,
                    stats,
                    accent,
                    output: output_kind,
                    peak_nits,
                    system_peak_nits: Some(993.5),
                    system_sdr_white: true,
                    compared,
                    maps,
                    making,
                    covers,
                    tools,
                    runs,
                    recycled,
                    about,
                    remembered,
                    ..Frame::test(&mut *session, &mut *library, thumbs)
                };
                views::show(ui, &mut frame);
                panes = std::mem::take(&mut frame.panes);
                thumb_draws = std::mem::take(&mut frame.thumb_draws);
                image_area = frame.image_area;
            });
            let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
            let mut textures_delta = output.textures_delta;
            // Screenshots are SDR, whose peak is SDR white.
            let drawing = Drawing {
                session,
                images: &self.images,
                thumbs: &self.thumbs,
                thumb_textures: &self.thumb_textures,
                size: pixels,
                output: Output::Sdr,
                peak_nits: Some(session.viewing.sdr_white_nits),
                maps: &self.maps,
            };
            self.renderer.render(
                &self.device,
                &self.queue,
                &view,
                pixels,
                &FrameDraw {
                    paint_jobs: &jobs,
                    textures_delta: &textures_delta,
                    pixels_per_point: output.pixels_per_point,
                    images: drawing.draws(image_area, &panes, &thumb_draws),
                    maps: drawing.map_draws(&panes, &thumb_draws),
                    ui_brightness: 1.0,
                    pq_unit_nits: 0.0,
                    background: draw::background(session.page, 1.0),
                },
            );
            textures_delta.clear();
        }
        self.save(&target, pixels, &self.folder.join(format!("{name}.png")));
    }

    fn save(&self, target: &wgpu::Texture, [width, height]: [u32; 2], path: &Path) {
        let row_bytes = (width * 4).next_multiple_of(256);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Screenshot Readback"),
            size: u64::from(row_bytes * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| {
            result.expect("readback buffer maps");
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("GPU finishes");
        let bytes = slice.get_mapped_range().expect("readback buffer is mapped");
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in bytes.chunks(row_bytes as usize) {
            pixels.extend_from_slice(&row[..(width * 4) as usize]);
        }
        let file = std::fs::File::create(path).expect("the screenshot is written");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&pixels))
            .expect("the PNG is written");
    }
}

fn hover(x: f32, y: f32) -> Vec<Event> {
    vec![Event::PointerMoved(pos2(x, y))]
}

fn click(x: f32, y: f32) -> Vec<Vec<Event>> {
    click_with(x, y, PointerButton::Primary)
}

fn click_with(x: f32, y: f32, button: PointerButton) -> Vec<Vec<Event>> {
    let press = |pressed| Event::PointerButton {
        pos: pos2(x, y),
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![hover(x, y), vec![press(true)], vec![press(false)]]
}

fn key(key: Key) -> Vec<Event> {
    vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]
}

#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn library_screenshots() {
    let Some(mut shooter) = Shooter::new() else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    let size = [1440.0, 900.0];

    // Nothing opened: All folders is the start page, and Image and Compare
    // are faint.
    let mut session = Session::new(Viewing::default());
    shooter.shoot("library-start", &mut session, size, 1.0, Vec::new());

    // All folders, one gone.
    shooter.fill_library();
    shooter.library_home();
    if let Some(listing) = shooter.library.listing.as_mut() {
        listing.folders[2].error = Some("The system cannot find the path specified.".to_owned());
    }
    let mut session = shooter.library_session(&[]);
    shooter.shoot(
        "library-home",
        &mut session,
        size,
        1.0,
        vec![hover(800.0, 500.0)],
    );
    // A visit's menu under Recent: Add to library, Remove from Recent.
    shooter.shoot(
        "library-home-recent-menu",
        &mut session,
        size,
        1.0,
        click_with(160.0, 250.0, PointerButton::Secondary),
    );
    // In a visit: Add to library follows the path, then once pressed, "In
    // the library".
    shooter.fill_library();
    let visit = shooter.library.visits[0].clone();
    shooter.library.place = Place::Folder(visit);
    if let Some(listing) = shooter.library.listing.as_mut() {
        listing.place = shooter.library.place.clone();
        listing.folders.clear();
    }
    let mut session = shooter.library_session(&[]);
    shooter.shoot("library-visit", &mut session, size, 1.0, Vec::new());
    shooter.library.keep_visit();
    shooter.shoot("library-visit-added", &mut session, size, 1.0, Vec::new());

    // A folder: subfolders, then images, two marked, one hovered and the
    // focus ring moved by the arrows.
    shooter.fill_library();
    let mut session = shooter.library_session(&[1, 3]);
    shooter.shoot(
        "library-folder",
        &mut session,
        size,
        1.0,
        vec![key(Key::End), key(Key::ArrowUp), hover(560.0, 560.0)],
    );
    // With every name, and its context menu.
    shooter.library.names = true;
    shooter.shoot(
        "library-names-menu",
        &mut session,
        size,
        1.0,
        click_with(320.0, 420.0, PointerButton::Secondary),
    );
    // The sort.
    shooter.library.names = false;
    shooter.shoot("library-sort", &mut session, size, 1.0, click(1305.0, 19.0));

    // Filtered by name, matches in bold.
    shooter.fill_library();
    shooter.library.filter = "12.2".to_owned();
    let mut session = shooter.library_session(&[]);
    shooter.shoot("library-filter", &mut session, size, 1.0, Vec::new());
    // Nothing matches.
    shooter.library.filter = "benchmark 4".to_owned();
    shooter.shoot("library-filter-none", &mut session, size, 1.0, Vec::new());

    // Go to folder from Ctrl+P: the recent folders.
    shooter.fill_library();
    let mut session = shooter.library_session(&[]);
    let ctrl_p = vec![Event::Key {
        key: Key::P,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }];
    shooter.shoot(
        "library-go-to",
        &mut session,
        size,
        1.0,
        vec![ctrl_p.clone(), Vec::new()],
    );
    // A name typed: both opened Cyberpunk 2077 folders have labels.
    shooter.library.go_to = Default::default();
    shooter.shoot(
        "library-go-to-search",
        &mut session,
        size,
        1.0,
        vec![
            ctrl_p.clone(),
            vec![Event::Text("photo".to_owned())],
            key(Key::ArrowDown),
        ],
    );
    // A pasted path outside the library, in the narrowest window.
    shooter.library.go_to = Default::default();
    shooter.shoot(
        "library-go-to-path",
        &mut session,
        [720.0, 480.0],
        1.0,
        vec![
            ctrl_p.clone(),
            vec![Event::Paste(r#""F:\Exports\Benchmarks""#.to_owned())],
        ],
    );
    // In the image view, from its icon: the list has its own field.
    let mut image = shooter.library_session(&[]);
    image.view(
        Some(PathBuf::from(r"D:\Captures\Cyberpunk 2077")),
        shooter.paths.clone(),
        0,
    );
    shooter.library.go_to = Default::default();
    shooter.shoot(
        "image-go-to",
        &mut image,
        size,
        1.0,
        vec![
            ctrl_p.clone(),
            Vec::new(),
            vec![Event::Text("cyb".to_owned())],
        ],
    );
    // No match.
    shooter.library.go_to = Default::default();
    shooter.shoot(
        "library-go-to-none",
        &mut session,
        size,
        1.0,
        vec![ctrl_p, vec![Event::Text("zzz".to_owned())]],
    );

    // The narrowest window, at the largest tiles.
    shooter.fill_library();
    shooter.library.place = Place::Folder(PathBuf::from(r"D:\Captures\Cyberpunk 2077"));
    shooter.library.tile_width = crate::library::MAX_TILE_WIDTH;
    let mut session = shooter.library_session(&[0]);
    shooter.shoot(
        "library-narrowest",
        &mut session,
        [720.0, 480.0],
        1.0,
        Vec::new(),
    );
    // Small tiles at 150%.
    shooter.library.tile_width = 160.0;
    shooter.shoot(
        "library-small-150",
        &mut session,
        [1280.0, 800.0],
        1.5,
        Vec::new(),
    );
}

#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn screenshots() {
    let Some(mut shooter) = Shooter::in_folder(r"D:\Captures\Cyberpunk 2077\") else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    let size = [1440.0, 900.0];

    // The image view with three images marked.
    let mut session = shooter.session(Page::Image, 3);
    session.go_to(1);
    shooter.shoot("image-marked", &mut session, size, 1.0, Vec::new());
    // The narrowest window.
    shooter.shoot(
        "image-narrowest",
        &mut session,
        [720.0, 480.0],
        1.0,
        Vec::new(),
    );
    let mut narrow = shooter.session(Page::Compare, 3);
    shooter.shoot(
        "compare-narrowest",
        &mut narrow,
        [720.0, 480.0],
        1.0,
        Vec::new(),
    );

    // The grid of four, and with the details open on a pixel.
    let mut session = shooter.session(Page::Compare, 4);
    shooter.shoot(
        "compare-grid",
        &mut session,
        size,
        1.0,
        vec![hover(400.0, 300.0)],
    );
    session.compare_details_open = true;
    session.comparison.as_mut().unwrap().picked = 1;
    shooter.shoot(
        "compare-grid-details",
        &mut session,
        size,
        1.0,
        vec![hover(400.0, 300.0)],
    );

    // Three candidates: the grid's fourth cell adds an image.
    let mut session = shooter.session(Page::Compare, 3);
    session.comparison.as_mut().unwrap().images[2]
        .alignment
        .scale = 1.5;
    shooter.shoot("compare-grid-three", &mut session, size, 1.0, Vec::new());

    // Side by side, in a narrow window, at 125%.
    let mut session = shooter.session(Page::Compare, 3);
    session.comparison.as_mut().unwrap().layout = Some(Layout::Side);
    shooter.shoot(
        "compare-side-narrow",
        &mut session,
        [1000.0, 640.0],
        1.25,
        Vec::new(),
    );

    // The split, then its right image's options, labeled.
    let mut session = shooter.session(Page::Compare, 2);
    shooter.shoot(
        "compare-split",
        &mut session,
        size,
        1.0,
        vec![hover(900.0, 400.0)],
    );
    {
        let comparison = session.comparison.as_mut().unwrap();
        comparison.images[1].label = "AVIF q90".to_owned();
        comparison.images[1].alignment.offset = [4.0, -2.0];
        comparison.options = Some(1);
    }
    shooter.shoot("compare-split-options", &mut session, size, 1.0, Vec::new());

    // Flipping, and the split's drop-down open.
    let mut session = shooter.session(Page::Compare, 3);
    session.comparison.as_mut().unwrap().layout = Some(Layout::Split);
    shooter.shoot(
        "compare-split-menu",
        &mut session,
        size,
        1.0,
        click(120.0, 146.0),
    );
    session.comparison.as_mut().unwrap().flip(1);
    shooter.shoot("compare-flip", &mut session, size, 1.0, Vec::new());

    // The Images tab with one left out, and the folder's images to add.
    let mut session = shooter.session(Page::Compare, 4);
    session.compare_details_open = true;
    session.compare_tab = CompareTab::Images;
    session.compare_adding = true;
    {
        let comparison = session.comparison.as_mut().unwrap();
        comparison.toggle_candidate(3);
        comparison.images[0].label = "Original".to_owned();
    }
    shooter.shoot("compare-images", &mut session, size, 1.0, Vec::new());
    // A short window scrolls the details, with the scroll bar pointed at.
    shooter.shoot(
        "compare-images-short",
        &mut session,
        [1200.0, 560.0],
        1.0,
        Vec::new(),
    );
    shooter.shoot(
        "compare-images-short-hover",
        &mut session,
        [1200.0, 560.0],
        1.0,
        vec![hover(1191.0, 140.0)],
    );
    session.compare_tab = CompareTab::Viewing;
    shooter.shoot("compare-viewing", &mut session, size, 1.0, Vec::new());
}

/// Difference in the compare view (approved on 2026-12-23), in the states of
/// its boards in docs/design/mockups.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn difference_screenshots() {
    const SIZE: [u32; 2] = [1920, 1080];
    let shot = "Screenshot 2026.11.28 - 21.14.03.62";
    let images = vec![
        picture("Lake at dusk.jxr", SIZE, [1.0; 3]),
        noisy_copy("Lake at dusk q90.avif", SIZE, 24.0),
        picture("Lake at dusk Ultra HDR.jpg", SIZE, [0.99, 1.0, 1.02]),
        noisy_copy("Lake at dusk q98.avif", SIZE, 5.0),
        picture("Lake at dusk 1440p.avif", [1280, 720], [1.0; 3]),
        picture("02a lake curve A.png", SIZE, [0.94, 0.97, 1.0]),
        picture("02b lake curve B.png", SIZE, [1.0, 0.96, 0.9]),
        picture("02c lake original.png", SIZE, [1.0; 3]),
        picture(&format!("{shot}.jxr"), SIZE, [1.0; 3]),
        noisy_copy(&format!("{shot} q90.avif"), SIZE, 24.0),
        picture(&format!("{shot} 1000 nits.avif"), SIZE, [1.0, 0.995, 0.99]),
        noisy_copy("Lake at dusk q99.avif", SIZE, 1.6),
        picture("lake.jxr", SIZE, [1.0; 3]),
        noisy_copy("q90.avif", SIZE, 24.0),
        noisy_copy("q98.avif", SIZE, 5.0),
        picture("curve A.png", SIZE, [0.94, 0.97, 1.0]),
        picture("curve B.png", SIZE, [1.0, 0.96, 0.9]),
        noisy_copy("q99.avif", SIZE, 1.6),
    ];
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    let Some(mut shooter) = Shooter::with(images, folder) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    shooter.display = (Output::ScRgb, Some(993.5));
    let size = [1440.0, 900.0];
    // These images, with Difference on.
    let session = |shooter: &Shooter, images: &[usize]| {
        let mut session = Session::new(Viewing::default());
        session.files = images
            .iter()
            .map(|index| shooter.paths[*index].clone())
            .collect();
        for file in session.files.clone() {
            session.toggle_mark_of(&file);
        }
        assert!(session.start_comparing());
        session.comparison.as_mut().unwrap().toggle_difference();
        session
    };
    let still = Vec::new;

    let mut pair = session(&shooter, &[0, 1]);
    shooter.measuring = true;
    shooter.shoot("difference-measuring", &mut pair, size, 1.0, still());
    shooter.measuring = false;
    pair.comparison.as_mut().unwrap().toggle_difference();
    // A tooltip waits for the pointer to rest.
    let rest = |x, y| vec![hover(x, y), Vec::new(), Vec::new()];
    let on_button = rest(229.0, 92.0);
    shooter.shoot("difference-off", &mut pair, size, 1.0, on_button.clone());
    pair.comparison.as_mut().unwrap().toggle_difference();
    shooter.shoot("difference-split", &mut pair, size, 1.0, still());
    let number = rest(780.0, 146.0);
    shooter.shoot("difference-split-number", &mut pair, size, 1.0, number);
    let zoomed = vec![
        vec![Event::PointerMoved(pos2(1100.0, 700.0))],
        key(Key::Num1),
    ];
    shooter.shoot("difference-split-1to1", &mut pair, size, 1.0, zoomed);

    let mut four = session(&shooter, &[0, 1, 2, 3]);
    shooter.shoot("difference-grid", &mut four, size, 1.0, still());
    let narrow = [1000.0, 640.0];
    shooter.shoot("difference-grid-narrow", &mut four, narrow, 1.25, still());
    let least = [720.0, 480.0];
    shooter.shoot("difference-narrowest", &mut four, least, 1.0, still());
    four.compare_details_open = true;
    four.comparison.as_mut().unwrap().picked = 1;
    let on_image = vec![hover(900.0, 400.0)];
    shooter.shoot("difference-details", &mut four, size, 1.0, on_image);
    shooter.inter = true;
    let list = click(1392.0, 203.0);
    shooter.shoot("difference-details-list-inter", &mut four, size, 1.0, list);
    shooter.inter = false;
    // The sidebar at its narrowest, by its edge.
    let edge = |x: f32, pressed: Option<bool>| -> Vec<Event> {
        let at = pos2(x, 600.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let moved = Event::PointerMoved(at);
        vec![moved].into_iter().chain(pressed.map(button)).collect()
    };
    let drag = [
        (1023.0, None),
        (1023.0, Some(true)),
        (1200.0, None),
        (1200.0, Some(false)),
    ];
    let drag = drag.map(|(x, pressed)| edge(x, pressed)).to_vec();
    shooter.shoot("difference-details-narrow", &mut four, size, 1.0, drag);
    four.comparison.as_mut().unwrap().picked = 0;
    shooter.shoot("difference-details-original", &mut four, size, 1.0, still());

    let mut long = session(&shooter, &[8, 9, 10]);
    long.comparison.as_mut().unwrap().layout = Some(Layout::Side);
    shooter.shoot("difference-side-long", &mut long, size, 1.0, still());
    let mut flip = session(&shooter, &[0, 1]);
    flip.comparison.as_mut().unwrap().flip(1);
    shooter.shoot("difference-flip-original", &mut flip, size, 1.0, still());
    flip.comparison.as_mut().unwrap().flip(1);
    shooter.shoot("difference-flip-copy", &mut flip, size, 1.0, still());

    let mut curves = session(&shooter, &[5, 6, 7]);
    let comparison = curves.comparison.as_mut().unwrap();
    comparison.layout = Some(Layout::Side);
    comparison.options = Some(2);
    shooter.shoot("difference-options", &mut curves, size, 1.0, still());
    curves.comparison.as_mut().unwrap().choose_original(2);
    shooter.shoot("difference-options-chosen", &mut curves, size, 1.0, still());

    // The original off screen, another size, a scaled one, and nothing to
    // compare.
    let mut curves = session(&shooter, &[5, 6, 7]);
    let comparison = curves.comparison.as_mut().unwrap();
    comparison.layout = Some(Layout::Split);
    comparison.choose_original(2);
    shooter.shoot("difference-original-off", &mut curves, size, 1.0, still());
    let mut odd = session(&shooter, &[0, 2, 4, 1]);
    odd.comparison.as_mut().unwrap().images[1].alignment.scale = 1.1;
    shooter.shoot("difference-odd-ones", &mut odd, size, 1.0, still());
    for (name, images) in [("one-image", &[0][..]), ("other-sizes", &[0, 4])] {
        let mut session = session(&shooter, &[0, 4]);
        let comparison = session.comparison.as_mut().unwrap();
        comparison.toggle_difference();
        if images.len() == 1 {
            comparison.remove(1);
        }
        let name = format!("difference-{name}");
        shooter.shoot(&name, &mut session, size, 1.0, on_button.clone());
    }

    // Its part of the strip's row (approved on 2026-12-23), as the window and
    // the number of images leave room, and of the folded line.
    let all = [0, 1, 2, 3, 4, 5, 11, 6];
    for (count, widths) in [
        (2, &[1440.0, 1000.0, 930.0, 929.0, 720.0][..]),
        (5, &[1440.0, 1000.0, 720.0]),
        (8, &[1920.0, 1440.0, 720.0]),
    ] {
        let mut some = session(&shooter, &all[..count]);
        for width in widths {
            for (state, open) in [("row", true), ("folded", false)] {
                shooter.library.compare_strip_open = open;
                let name = format!("difference-{state}-{count}-{width}");
                shooter.shoot(&name, &mut some, [*width, 330.0], 1.0, still());
            }
        }
    }
    shooter.library.compare_strip_open = true;
    let wide = [1440.0, 330.0];
    let on_a_copy = rest(400.0, 90.0);
    shooter.shoot("difference-row-hover", &mut pair, wide, 1.0, on_a_copy);
    shooter.shoot(
        "difference-row-125",
        &mut four,
        [1152.0, 330.0],
        1.25,
        still(),
    );
    // Short names, whose previews are the smallest.
    let mut short = session(&shooter, &[12, 13, 14, 15, 16, 17]);
    short.comparison.as_mut().unwrap().layout = Some(Layout::Split);
    shooter.shoot("difference-row-short", &mut short, wide, 1.0, still());
    shooter.inter = true;
    shooter.shoot("difference-row-short-inter", &mut short, wide, 1.0, still());
    shooter.shoot("difference-row-inter", &mut four, wide, 1.0, still());
    shooter.inter = false;
    let mut eight = session(&shooter, &all);
    shooter.measuring = true;
    shooter.maps = Maps::default();
    shooter.shoot("difference-row-measuring", &mut eight, wide, 1.0, still());
    shooter.measuring = false;

    // The bar's steps while the strip is folded, on either side of each.
    shooter.library.compare_strip_open = false;
    for (inter, widths) in [
        (false, [1132, 1131, 930, 929, 791, 790, 734, 733]),
        (true, [1163, 1162, 930, 929, 798, 797, 739, 738]),
    ] {
        shooter.inter = inter;
        for width in widths {
            let font = if inter { "inter" } else { "segoe" };
            let name = format!("difference-bar-{font}-{width}");
            let size = [width as f32, 200.0];
            shooter.shoot(&name, &mut four, size, 1.0, still());
        }
    }
}

/// The top bar (approved on 2026-12-22) as its window gets narrower: with an
/// HDR image, with all the image bar can show, on an SDR screen, and with
/// Inter, the font on Linux. Then the ⋯ menu from a right-click.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn bar_screenshots() {
    let Some(mut shooter) = Shooter::in_folder(r"D:\Captures\Cyberpunk 2077\") else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    let hdr_screen = (Output::ScRgb, Some(993.5));
    let sdr_screen = shooter.display;
    let plain = |shooter: &Shooter| shooter.session(Page::Image, 0);
    let all = |shooter: &Shooter| {
        let mut session = shooter.session(Page::Image, 3);
        session.viewing.sdr_preview = true;
        session.viewing.sdr_highlights = SdrHighlights::Clip;
        session.viewing.exposure_stops = 0.5;
        session
    };
    let compare = |shooter: &Shooter| shooter.session(Page::Compare, 4);
    type New<'a> = &'a dyn Fn(&Shooter) -> Session;
    let states = [
        ("image-hdr", hdr_screen, false, &plain as New),
        ("image-all", hdr_screen, false, &all),
        ("image-sdr-screen", sdr_screen, false, &all),
        ("image-inter", hdr_screen, true, &all),
        ("compare-hdr", hdr_screen, false, &compare),
        ("compare-sdr-screen", sdr_screen, false, &compare),
        ("compare-inter", hdr_screen, true, &compare),
    ];
    for (name, display, inter, new) in states {
        shooter.display = display;
        shooter.inter = inter;
        for width in [1440, 1200, 1100, 960, 900, 720] {
            let mut session = new(&shooter);
            shooter.shoot(
                &format!("bar-{name}-{width}"),
                &mut session,
                [width as f32, 480.0],
                1.0,
                Vec::new(),
            );
        }
    }
    shooter.display = hdr_screen;
    shooter.inter = false;
    let mut session = plain(&shooter);
    shooter.shoot(
        "bar-menu-right-click",
        &mut session,
        [1440.0, 900.0],
        1.0,
        click_with(620.0, 300.0, PointerButton::Secondary),
    );
    // The narrowest window: the menu has Details, and scrolls.
    shooter.shoot(
        "bar-menu-narrowest",
        &mut session,
        [720.0, 480.0],
        1.0,
        vec![key(Key::T), hover(400.0, 130.0), Vec::new()],
    );
}

/// The strip under the image view's bar: a view's renders, a comparison set,
/// one with no other version and a big folder, open, folded, pointed at and
/// on the way between, narrow, beside the details and with Inter.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn strip_screenshots() {
    let folder = PathBuf::from(r"D:\Renders\coast");
    let sets = PathBuf::from(r"D:\Projects\comparisons");
    // The images shown, and the test picture each thumbnail repeats.
    let shown = [
        folder.join("run31_lake.png"),
        folder.join("run31_lens test.png"),
        sets.join("01b lake SDR peak800.jpg"),
        folder.join("run28_bridge.png"),
        folder.join("run3_lake.png"),
    ];
    let pictures = shown.iter().zip(TINTS);
    let pictures =
        pictures.map(|(path, tint)| picture(&path.to_string_lossy(), [1920, 1080], tint));
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    let Some(mut shooter) = Shooter::with(pictures.collect(), target) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    shooter.display = (Output::ScRgb, Some(993.5));

    // 42 runs of a lake, 40 of a bridge and one lens test.
    let mut renders = Vec::new();
    for run in 1..=42 {
        if run <= 40 {
            renders.push(folder.join(format!("run{run}_bridge.png")));
        }
        renders.push(folder.join(format!("run{run}_lake.png")));
        if run == 31 {
            renders.push(folder.join("run31_lens test.png"));
        }
    }
    let variants = [
        "a lake Ultra HDR white203",
        "b lake SDR peak800",
        "c lake SDR peak500",
        "d lake",
    ];
    let set: Vec<PathBuf> = variants
        .iter()
        .map(|variant| sets.join(format!("01{variant}.jpg")))
        .collect();
    for (index, path) in renders.iter().chain(&set).enumerate() {
        let own = shown.iter().position(|shown| shown == path);
        let picture = own.unwrap_or(index * 3 % 5);
        let thumb = Thumb::Ready {
            facts: shooter.thumbnails[picture].0,
            drawable: true,
        };
        shooter.add_thumbnail(path.clone(), picture, thumb);
    }
    // One can't be read, and two are still being made.
    let failed = Thumb::Failed("the file ends early".to_owned());
    shooter.thumbs.insert(folder.join("run30_lake.png"), failed);
    shooter.thumbs.remove(&folder.join("run35_lake.png"));
    shooter.thumbs.remove(&folder.join("run36_lake.png"));

    let session = |files: &[PathBuf], image: &Path| {
        let mut session = Session::new(Viewing::default());
        let index = files.iter().position(|file| file == image);
        let folder = image.parent().map(Path::to_owned);
        session.view(folder, files.to_vec(), index.expect("it is there"));
        for run in [31, 25] {
            session.toggle_mark_of(&folder_file(&renders, run));
        }
        session
    };
    let wide = [1440.0, 330.0];
    // A folder too big for a piece each.
    let more = (0..400).map(|number| folder.join(format!("shot {number}.png")));
    let many: Vec<PathBuf> = renders.iter().cloned().chain(more).collect();
    let films = [
        ("versions", session(&renders, &shown[0])),
        ("last", session(&renders, &shown[4])),
        ("set", session(&set, &shown[2])),
        ("lone", session(&renders, &shown[1])),
        ("many", session(&many, &shown[1])),
        ("folder", {
            let mut session = session(&renders, &shown[3]);
            session.film_shows_folder = true;
            session
        }),
    ];
    for (name, mut session) in films {
        for (state, open, events) in [
            ("open", true, Vec::new()),
            ("folded", false, Vec::new()),
            ("pointed", false, vec![hover(700.0, 53.0), Vec::new()]),
        ] {
            shooter.library.strip_open = open;
            let name = format!("strip-{name}-{state}");
            shooter.shoot(&name, &mut session, wide, 1.0, events);
        }
    }

    shooter.library.strip_open = true;
    let mut versions = session(&renders, &shown[0]);
    let on_a_preview = vec![hover(560.0, 90.0), Vec::new()];
    shooter.shoot("strip-hover", &mut versions, wide, 1.0, on_a_preview);
    shooter.shoot("strip-narrow", &mut versions, [900.0, 330.0], 1.0, vec![]);
    shooter.shoot("strip-125", &mut versions, [1152.0, 330.0], 1.25, vec![]);
    versions.details_open = true;
    shooter.shoot("strip-details", &mut versions, wide, 1.0, Vec::new());
    versions.details_open = false;
    shooter.inter = true;
    shooter.shoot("strip-inter", &mut versions, wide, 1.0, Vec::new());
    shooter.inter = false;

    // Opening, frame by frame.
    shooter.step = 0.02;
    for (name, image, folder) in [
        ("versions", &shown[0], false),
        ("folder", &shown[3], true),
        ("set", &shown[2], false),
    ] {
        let files = if name == "set" { &set } else { &renders };
        for frames in [1, 2, 4, 7] {
            shooter.library.strip_open = false;
            let mut session = session(files, image);
            session.film_shows_folder = folder;
            let mut events = vec![Vec::new(); frames];
            events[0] = key(Key::V);
            let name = format!("strip-opening-{name}-{frames}");
            shooter.shoot(&name, &mut session, wide, 1.0, events);
        }
    }
}

/// The strip under Compare's bar: in every layout, with an image left out,
/// flipping, folded, pointed at and on the way between, with as many images
/// as fit, with captures' names, narrow, beside the details and with Inter.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn compare_strip_screenshots() {
    let folder = PathBuf::from(r"D:\Renders\coast");
    let lake = |run: u32| folder.join(format!("run{run}_lake.png"));
    let lakes = [31, 25, 19, 13, 7, 4, 2, 1].map(lake);
    let captures = NAMES.map(|name| Path::new(r"D:\Captures\Cyberpunk 2077").join(name));
    let settings = [
        "a lake Ultra HDR white203",
        "b lake Ultra HDR white300",
        "c lake SDR JPEG peak500 white203",
        "d lake SDR JPEG peak800 white203",
        "e lake AVIF quality 90",
        "f lake AVIF quality 75",
        "g lake JPEG XL lossless",
        "h lake",
    ];
    let settings =
        settings.map(|name| Path::new(r"D:\Projects\comparisons").join(format!("01{name}.jpg")));
    let paths = lakes.iter().chain(&captures).chain(&settings);
    let pictures = paths.zip(TINTS.iter().cycle());
    let pictures =
        pictures.map(|(path, tint)| picture(&path.to_string_lossy(), [1920, 1080], *tint));
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    let Some(mut shooter) = Shooter::with(pictures.collect(), target) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    shooter.display = (Output::ScRgb, Some(993.5));

    let session = |files: &[PathBuf], layout: Option<Layout>| {
        let mut session = Session::new(Viewing::default());
        let folder = files[0].parent().map(Path::to_owned);
        session.view(folder, files.to_vec(), 0);
        for file in files {
            session.toggle_mark_of(file);
        }
        assert!(session.start_comparing());
        session.comparison.as_mut().unwrap().layout = layout;
        session
    };
    let wide = [1440.0, 330.0];
    let sets = [
        ("split", session(&lakes[..5], Some(Layout::Split))),
        ("side", session(&lakes[..3], Some(Layout::Side))),
        ("grid", session(&lakes[..5], None)),
        ("full", session(&lakes, None)),
        ("captures", session(&captures, Some(Layout::Split))),
        ("settings", session(&settings, None)),
        ("flip", {
            let mut session = session(&lakes[..5], Some(Layout::Split));
            session.comparison.as_mut().unwrap().flip_to(1);
            session
        }),
    ];
    for (name, mut session) in sets {
        for (state, open, events) in [
            ("open", true, Vec::new()),
            ("folded", false, Vec::new()),
            ("pointed", false, vec![hover(700.0, 53.0), Vec::new()]),
        ] {
            shooter.library.compare_strip_open = open;
            let name = format!("compare-strip-{name}-{state}");
            shooter.shoot(&name, &mut session, wide, 1.0, events);
        }
    }

    shooter.library.compare_strip_open = true;
    let mut split = session(&lakes[..5], Some(Layout::Split));
    let on_a_preview = vec![hover(520.0, 90.0), Vec::new()];
    shooter.shoot("compare-strip-hover", &mut split, wide, 1.0, on_a_preview);
    let on_plus = vec![hover(680.0, 86.0), Vec::new()];
    shooter.shoot("compare-strip-plus", &mut split, wide, 1.0, on_plus);
    split.compare_details_open = true;
    shooter.shoot("compare-strip-details", &mut split, wide, 1.0, Vec::new());
    for (name, files) in [
        ("two", &lakes[..2]),
        ("five", &lakes[..5]),
        ("full", &lakes[..]),
        ("captures", &captures[..]),
        ("settings", &settings[..]),
    ] {
        let mut session = session(files, None);
        let name = format!("compare-strip-narrow-{name}");
        shooter.shoot(&name, &mut session, [720.0, 330.0], 1.0, Vec::new());
    }
    let mut full = session(&lakes, None);
    shooter.shoot(
        "compare-strip-125",
        &mut full,
        [1152.0, 330.0],
        1.25,
        vec![],
    );
    shooter.inter = true;
    shooter.shoot("compare-strip-inter", &mut full, wide, 1.0, Vec::new());
    shooter.inter = false;

    // An image that can't be read, and one whose thumbnail isn't made yet.
    let failed = Thumb::Failed("the file ends early".to_owned());
    shooter.thumbs.insert(lake(19), failed);
    shooter.thumbs.remove(&lake(13));
    for (state, open) in [("open", true), ("folded", false)] {
        shooter.library.compare_strip_open = open;
        let mut session = session(&lakes[..5], None);
        let name = format!("compare-strip-unread-{state}");
        shooter.shoot(&name, &mut session, wide, 1.0, Vec::new());
    }

    // Opening, frame by frame, and an image coming on screen.
    shooter.step = 0.02;
    for frames in [1, 2, 4, 7] {
        shooter.library.compare_strip_open = false;
        let mut session = session(&lakes[..2], None);
        let mut events = vec![Vec::new(); frames];
        events[0] = key(Key::V);
        let name = format!("compare-strip-opening-{frames}");
        shooter.shoot(&name, &mut session, wide, 1.0, events);
    }
}

/// A run's render of the lake.
fn folder_file(renders: &[PathBuf], run: u32) -> PathBuf {
    let name = format!("run{run}_lake.png");
    let render = renders.iter().find(|path| path.ends_with(&name));
    render.expect("a render").clone()
}

/// Sets (FR-6.5): Compare's line, saved and not, its labels, the library's
/// button and the image view's line.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn sets_screenshots() {
    let folder = PathBuf::from(r"D:\Captures\Where Winds Meet");
    let times = [
        "00.07.07.12",
        "00.07.12.40",
        "00.10.33.08",
        "00.10.41.77",
        "00.10.52.31",
        "23.47.24.66",
        "23.47.30.05",
    ];
    let captures = times.map(|time| {
        let name = format!("Where Winds Meet Screenshot 2026.12.20 - {time}.avif");
        folder.join(name)
    });
    let pictures = captures.iter().zip(TINTS.iter().cycle());
    let pictures =
        pictures.map(|(path, tint)| picture(&path.to_string_lossy(), [1920, 1080], *tint));
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    let Some(mut shooter) = Shooter::with(pictures.collect(), target) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    shooter.display = (Output::ScRgb, Some(993.5));
    let set = |images: &[(usize, &str)]| {
        let images = images.iter().map(|(index, label)| Image {
            path: captures[*index].clone(),
            label: (*label).to_owned(),
        });
        let images: Vec<Image> = images.collect();
        SetHere {
            kept: Set {
                images: images.clone(),
            },
            images,
        }
    };
    let here = FolderSets {
        folder: folder.clone(),
        sets: vec![
            set(&[(0, "DLSS 5 off"), (1, "DLSS 5 on")]),
            set(&[(2, ""), (3, ""), (4, "")]),
        ],
        problem: None,
        readable: true,
    };
    let session = |marked: &[usize]| {
        let mut session = Session::new(Viewing::default());
        session.view(Some(folder.clone()), captures.to_vec(), 0);
        session.sets_read(here.clone());
        for index in marked {
            session.toggle_mark_of(&captures[*index]);
        }
        assert!(session.start_comparing());
        session
    };
    let wide = [1440.0, 330.0];
    let narrow = [720.0, 330.0];
    let split = |session: &mut Session| {
        session.comparison.as_mut().unwrap().layout = Some(Layout::Split);
    };

    let mut saved = session(&[]);
    split(&mut saved);
    let mut unsaved = session(&[5, 6]);
    split(&mut unsaved);
    for (name, session, at) in [
        ("saved", &mut saved, [266.0, 108.0]),
        ("unsaved", &mut unsaved, [140.0, 108.0]),
    ] {
        shooter.shoot(&format!("sets-{name}"), session, wide, 1.0, Vec::new());
        let pointed = vec![hover(at[0], at[1]), Vec::new(), Vec::new()];
        let name = |state: &str| format!("sets-{name}-{state}");
        shooter.shoot(&name("pointed"), session, wide, 1.0, pointed);
        shooter.shoot(&name("narrow"), session, narrow, 1.0, Vec::new());
        shooter.shoot(&name("125"), session, [1152.0, 330.0], 1.25, Vec::new());
        shooter.inter = true;
        shooter.shoot(&name("inter"), session, wide, 1.0, Vec::new());
        shooter.inter = false;
        let sets = session.sets.here.clone();
        session.sets_read(FolderSets {
            problem: Some("theia-sets.toml can't be written: Access is denied".to_owned()),
            ..sets.clone()
        });
        shooter.shoot(&name("problem"), session, wide, 1.0, Vec::new());
        session.sets_read(sets);
    }
    saved.comparison.as_mut().unwrap().options = Some(1);
    shooter.shoot("sets-label", &mut saved, [1440.0, 810.0], 1.0, Vec::new());

    let mut image = session(&[]);
    image.leave_compare();
    image.settle_set(false);
    shooter.shoot("sets-image", &mut image, wide, 1.0, Vec::new());
    shooter.shoot("sets-image-narrow", &mut image, narrow, 1.0, Vec::new());

    let place = Place::Folder(folder.clone());
    let files = captures.iter().map(|path| ImageFile {
        path: path.clone(),
        size: 3_000_000,
        modified: 0,
    });
    shooter.library = Library {
        opened: vec![folder.clone()],
        place: place.clone(),
        listing: Some(Listing {
            place,
            folders: Vec::new(),
            recent: Vec::new(),
            images: files.collect::<Vec<_>>().into(),
            error: None,
        }),
        ..Library::default()
    };
    image.page = Page::Library;
    for (name, size) in [
        ("library", [1440.0, 400.0]),
        ("library-narrow", [720.0, 400.0]),
    ] {
        shooter.shoot(&format!("sets-{name}"), &mut image, size, 1.0, Vec::new());
    }
    // A visit, whose Add to library follows.
    shooter.library.opened.clear();
    shooter.library.visits = vec![folder.clone()];
    for (name, size) in [("visit", [1440.0, 400.0]), ("visit-narrow", [720.0, 400.0])] {
        shooter.shoot(&format!("sets-{name}"), &mut image, size, 1.0, Vec::new());
    }
    image.sets_read(FolderSets {
        sets: Vec::new(),
        problem: Some("theia-sets.toml, line 3: unclosed array, expected `]`".to_owned()),
        readable: false,
        ..here.clone()
    });
    shooter.shoot(
        "sets-unreadable",
        &mut image,
        [1440.0, 400.0],
        1.0,
        Vec::new(),
    );
}

/// External tools: the ⋯ menu, the runs' notices, Settings and the
/// library's tile menu.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn tools_screenshots() {
    let Some(mut shooter) = Shooter::of(captures(r"D:\Captures\Cyberpunk 2077\")) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    let size = [1440.0, 900.0];
    shooter.tools = ToolsFile::parse(&format!(
        r#"{}
[[tool]]
name = "Upscale 2×"
command = "python upscale.py ${{input}} ${{output}}"
output = "${{input.dir}}/upscaled/${{input.stem}}.png"

[[tool]]
name = "Open in Krita"
command = "krita ${{input}}"
detached = true

[[tool]]
name = "Upscale"
command = "python upscale.py ${{input}} ${{output}}"
output = "${{input.dir}}/upscaled/${{input.stem}} x${{scale}}.png"

[[tool.setting]]
key = "scale"
label = "Scale"
default = 2
min = 1
max = 4
unit = "×"

[[tool.setting]]
key = "denoise"
label = "Denoise"
default = 50
min = 0
max = 100
step = 5
unit = "%"
note = "How much noise the model takes out; 0 keeps it all"

[[tool]]
name = "Enhance"
command = "python enhance.py ${{input}}"

[[tool.setting]]
key = "strength"
label = "Strength"
default = 60
min = 0
max = 100
step = 5
unit = "%"
note = "How much the model sharpens and cleans up"

[[tool]]
name = "SDR JPEG"
command = "uv run --script ${{plugins}}/sdr_jpeg.py ${{input}}"
"#,
        tools::READY_MADE
    ));
    shooter.tools.path = Some(PathBuf::from(
        r"C:\Users\you\AppData\Roaming\Theia\tools.toml",
    ));

    // The ⋯ menu, opened by T.
    let mut session = shooter.session(Page::Image, 0);
    shooter.shoot(
        "tools-menu",
        &mut session,
        size,
        1.0,
        vec![key(Key::T), hover(1000.0, 140.0)],
    );
    // SDR JPEG set to the temporary folder says so (approved on
    // 2026-12-22).
    shooter.remembered.save(
        "sdr-jpeg",
        &Default::default(),
        &[(crate::temp_folder::WriteTo::KEY, "temp")],
    );
    shooter.shoot(
        "tools-menu-temp",
        &mut session,
        size,
        1.0,
        vec![key(Key::T), hover(1000.0, 140.0)],
    );
    shooter.remembered = Default::default();

    // The plugin dialogs (steps 10b and 10c): SDR JPEG, Ultra HDR, SDR to
    // HDR, and a tool that asks.
    let input = shooter.paths[0].clone();
    let upscale = shooter
        .tools
        .tools
        .iter()
        .position(|tool| tool.name == "Upscale")
        .unwrap();
    let tool_defaults = shooter.tools.tools[upscale].page().defaults();
    let dialog = |target| crate::session::Dialog {
        values: match &target {
            Target::Plugin(plugin) => plugin.start(&crate::remembered::Remembered::default()),
            Target::Tool(_) => tool_defaults.clone(),
        },
        target,
        input: input.clone(),
        texts: Default::default(),
        copied: false,
        write_to: crate::temp_folder::WriteTo::Next,
    };
    use crate::builtins::Plugin;
    use crate::launch::Target;
    use crate::temp_folder::{Destination, WriteTo};
    session.dialog = Some(dialog(Target::Plugin(Plugin::SdrJpeg)));
    shooter.shoot("plugin-sdr-jpeg", &mut session, size, 1.0, Vec::new());
    // Write to (approved on 2026-12-22): the temporary folder.
    session.dialog = Some(crate::session::Dialog {
        write_to: WriteTo::Temp,
        ..dialog(Target::Plugin(Plugin::SdrJpeg))
    });
    shooter.shoot("plugin-sdr-jpeg-temp", &mut session, size, 1.0, Vec::new());
    session.dialog = Some(dialog(Target::Plugin(Plugin::UltraHdr)));
    shooter.shoot("plugin-ultra-hdr", &mut session, size, 1.0, Vec::new());
    // On the JPEG: it takes SDR images only.
    session.dialog = Some(crate::session::Dialog {
        input: shooter.paths[3].clone(),
        ..dialog(Target::Plugin(Plugin::SdrToHdr))
    });
    shooter.shoot("plugin-sdr-to-hdr", &mut session, size, 1.0, Vec::new());
    session.dialog = Some(dialog(Target::Tool(shooter.tools.id(upscale))));
    shooter.shoot("plugin-tool", &mut session, size, 1.0, Vec::new());
    // A tool that names its own files can't go to the temporary folder.
    let enhance = shooter
        .tools
        .tools
        .iter()
        .position(|tool| tool.name == "Enhance")
        .unwrap();
    session.dialog = Some(crate::session::Dialog {
        values: shooter.tools.tools[enhance].page().defaults(),
        ..dialog(Target::Tool(shooter.tools.id(enhance)))
    });
    shooter.shoot("plugin-tool-own-files", &mut session, size, 1.0, Vec::new());
    shooter.shoot(
        "plugin-tool-narrowest",
        &mut session,
        [720.0, 480.0],
        1.0,
        Vec::new(),
    );
    session.dialog = None;

    // A notice in each state: running, done, failed, and done without its
    // output.
    let folder = input.parent().unwrap().to_owned();
    let stem = input.file_stem().unwrap().to_string_lossy().into_owned();
    let run = |id, name: &str, output: Option<PathBuf>, end| {
        RunView {
        id,
        name: name.to_owned(),
        input: input.clone(),
        output,
        elapsed: Duration::from_millis(2400),
        last_line: "Encoding the gain map: 62%".to_owned(),
        errors: "Traceback (most recent call last):\n  File \"upscale.py\", line 12, in <module>\n    model = load(\"x2.pth\")\nFileNotFoundError: x2.pth".to_owned(),
        printed_any: true,
        end,
        built_in: false,
        keep: None,
    }
    };
    shooter.runs = vec![
        run(
            1,
            "Upscale 2×",
            Some(folder.join("upscaled").join(format!("{stem}.png"))),
            Some(End::NotWritten),
        ),
        run(
            2,
            "Upscale 2×",
            Some(folder.join("upscaled").join(format!("{stem}.png"))),
            Some(End::Failed(Some(1))),
        ),
        run(
            3,
            "Ultra HDR to share",
            Some(
                folder
                    .join("conversions-ultra-hdr")
                    .join(format!("{stem}.jpg")),
            ),
            Some(End::Done),
        ),
        run(
            4,
            "AVIF to keep",
            Some(folder.join("conversions-avif").join(format!("{stem}.avif"))),
            None,
        ),
    ];
    shooter.shoot("tools-notices", &mut session, size, 1.0, Vec::new());
    // Into the temporary folder: Keep, then Kept.
    let trial = folder
        .join("conversions-sdr-jpeg")
        .join(format!("{stem} q95 white203 peak800.jpg"));
    let temp = Some(shooter.about.temp_folder.as_path());
    let in_temp = Destination::new(trial.clone(), temp, &input).output;
    let keep = |state| crate::runs::Keep {
        files: vec![crate::temp_folder::Move {
            from: in_temp.clone(),
            to: trial.clone(),
            replaces: true,
            done: state == crate::runs::Keeping::Kept,
        }],
        state,
    };
    shooter.runs = vec![
        RunView {
            keep: Some(keep(crate::runs::Keeping::Kept)),
            ..run(5, "SDR JPEG", Some(trial.clone()), Some(End::Done))
        },
        RunView {
            keep: Some(keep(crate::runs::Keeping::Ready)),
            ..run(6, "SDR JPEG", Some(in_temp.clone()), Some(End::Done))
        },
    ];
    shooter.shoot("tools-notices-temp", &mut session, size, 1.0, Vec::new());
    // In the library, they sit at the window's corner.
    shooter.fill_library();
    let mut library = shooter.library_session(&[]);
    shooter.shoot("tools-notices-library", &mut library, size, 1.0, Vec::new());
    shooter.runs.clear();

    // The library's tile menu, with the tools.
    shooter.shoot(
        "tools-library-menu",
        &mut library,
        size,
        1.0,
        click_with(320.0, 420.0, PointerButton::Secondary),
    );

    // Settings, the first tool open, and the narrowest window; then the
    // tool that asks.
    let mut session = shooter.session(Page::Settings, 0);
    shooter.shoot("settings", &mut session, size, 1.0, Vec::new());
    session.settings_tool = Some(upscale);
    shooter.shoot(
        "settings-tool-settings",
        &mut session,
        size,
        1.0,
        Vec::new(),
    );
    session.settings_tool = Some(2);
    shooter.shoot(
        "settings-narrowest",
        &mut session,
        [720.0, 480.0],
        1.0,
        Vec::new(),
    );

    // The About tab in HDR on Windows, and with WGPU_BACKEND set to vulkan;
    // then on KDE Plasma, from a debug build with changes not committed, and
    // in the narrowest window.
    let display = shooter.display;
    shooter.display = (Output::ScRgb, Some(993.5));
    session.settings_tab = SettingsTab::About;
    shooter.shoot("settings-about", &mut session, size, 1.0, Vec::new());
    // With WGPU_BACKEND set, the Graphics API row says so.
    shooter.about = About {
        graphics: Graphics {
            api: "Vulkan",
            choice: ApiChoice::Variable("vulkan".to_owned()),
            ..About::test().graphics
        },
        ..About::test()
    };
    shooter.shoot("settings-about-vulkan", &mut session, size, 1.0, Vec::new());
    let windows = About::test();
    shooter.about = About {
        build: Build {
            version: "0.2.0 (b5a8315-dirty)".to_owned(),
            debug: true,
            ..windows.build.clone()
        },
        reporter: Reporter::KWin,
        system: "Linux (KDE, wayland)".to_owned(),
        graphics: Graphics {
            api: "Vulkan",
            driver: "580.95.05".to_owned(),
            choice: ApiChoice::Wgpu,
            ..windows.graphics.clone()
        },
        surface: (SurfaceMode::Pq, wgpu::TextureFormat::Rgb10a2Unorm),
        config_dir: Some(PathBuf::from("/home/me/.config/theia")),
        thumbnails_dir: Some(PathBuf::from("/home/me/.cache/theia/thumbnails")),
        temp_folder: PathBuf::from("/tmp/theia"),
        ..windows
    };
    shooter.shoot(
        "settings-about-kde-debug",
        &mut session,
        size,
        1.0,
        Vec::new(),
    );
    shooter.shoot(
        "settings-about-narrowest",
        &mut session,
        [720.0, 480.0],
        1.0,
        Vec::new(),
    );
    // The thumbnails' limit: raised, one typed in settings.toml, and a
    // mistake there, also in the narrowest window.
    shooter.about = About {
        thumbnails_size: Some(7987 << 20),
        thumbnail_limit: Ok(10),
        ..About::test()
    };
    shooter.shoot("settings-about-limit", &mut session, size, 1.0, Vec::new());
    shooter.about.thumbnail_limit = Ok(50);
    shooter.shoot(
        "settings-about-limit-typed-narrowest",
        &mut session,
        [720.0, 1200.0],
        1.0,
        Vec::new(),
    );
    shooter.about.thumbnail_limit = Err(
        "settings.toml, line 2: thumbnail_limit has to be a whole number from 1 up.".to_owned(),
    );
    shooter.shoot(
        "settings-about-limit-mistake",
        &mut session,
        size,
        1.0,
        Vec::new(),
    );
    shooter.about = About::test();
    shooter.display = display;
    session.settings_tab = SettingsTab::Tools;

    // A file TOML can't read: Settings and the ⋯ menu say why.
    let path = shooter.tools.path.clone();
    shooter.tools = ToolsFile::parse(
        "[[tool]]\nname = \"Upscale\"\ncommand = \"C:\\Tools\\upscale.exe ${input}\"\n",
    );
    shooter.tools.path = path;
    shooter.shoot("settings-problem", &mut session, size, 1.0, Vec::new());
    let mut session = shooter.session(Page::Image, 0);
    shooter.shoot(
        "tools-menu-problem",
        &mut session,
        size,
        1.0,
        vec![key(Key::T)],
    );
}

/// Tools that take only some images (approved on 2026-12-28): the ⋯ menu on
/// an HDR and an SDR image, the library's menu, a dialog whose image turned
/// out not to fit, the notice, and Settings.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn accepts_screenshots() {
    use crate::builtins::Plugin;
    use crate::launch::Target;

    let Some(mut shooter) = Shooter::of(captures(r"D:\Captures\Cyberpunk 2077\")) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    let size = [1440.0, 900.0];
    shooter.tools = ToolsFile::parse(&format!(
        r#"{}
[[tool]]
name = "Upscale"
command = "upscale ${{input}} ${{output}} --model AnimeSharpV4.safetensors"
output = "${{input.dir}}/conversions-upscale/${{input.stem}} x${{scale}}.png"
accepts = ["sdr"]

[[tool.setting]]
key = "scale"
label = "Scale"
default = 2
min = 2
max = 4
step = 2
unit = "×"

[[tool]]
name = "Smaller AVIF"
command = "python smaller_avif.py ${{input}} ${{output}}"
output = "${{input.dir}}/smaller/${{input.stem}} q${{quality}}.avif"
accepts = ["hdr avif"]

[[tool.setting]]
key = "quality"
label = "Quality"
default = 80
min = 50
max = 100
unit = "%"

[[tool]]
name = "Web copy"
command = "python web_copy.py ${{input}} ${{output}}"
output = "${{input.dir}}/web/${{input.stem}}.jpg"
accepts = ["sdr", "hdr avif"]

[[tool]]
name = "Open in Krita"
command = "krita ${{input}}"
detached = true
accepts = ["png", "jpeg"]

[[tool]]
name = "Sharpen"
command = "python sharpen.py ${{input}} ${{output}}"
output = "${{input.dir}}/sharp/${{input.stem}}.png"
accepts = ["tiff"]
"#,
        tools::READY_MADE
    ));
    shooter.tools.path = Some(PathBuf::from("/home/me/.config/theia/tools.toml"));
    // As where every program is installed.
    for tool in &mut shooter.tools.tools {
        tool.problem = tool
            .problem
            .take()
            .filter(|problem| !problem.starts_with("Not found"));
    }

    let mut session = shooter.session(Page::Image, 0);
    let menu = vec![key(Key::T)];
    shooter.shoot("accepts-menu-hdr", &mut session, size, 1.0, menu.clone());
    let pointed = vec![
        key(Key::T),
        hover(1100.0, 443.0),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ];
    shooter.shoot("accepts-menu-tooltip", &mut session, size, 1.0, pointed);
    session.go_to(3);
    shooter.shoot("accepts-menu-sdr", &mut session, size, 1.0, menu);

    session.go_to(0);
    session.dialog = Some(crate::session::Dialog {
        target: Target::Plugin(Plugin::SdrToHdr),
        input: shooter.paths[0].clone(),
        values: Plugin::SdrToHdr.page().defaults(),
        texts: Default::default(),
        copied: false,
        write_to: crate::temp_folder::WriteTo::Next,
    });
    let pointed = vec![hover(888.0, 717.0), Vec::new(), Vec::new(), Vec::new()];
    shooter.shoot("accepts-dialog", &mut session, size, 1.0, pointed);
    session.dialog = None;

    shooter.runs = vec![RunView {
        id: 1,
        name: "Upscale".to_owned(),
        input: shooter.paths[0].clone(),
        output: None,
        elapsed: Duration::ZERO,
        last_line: String::new(),
        errors: String::new(),
        printed_any: false,
        end: Some(End::NotStarted(
            "This is an HDR JPEG XR, and Upscale takes only SDR images.".to_owned(),
        )),
        built_in: false,
        keep: None,
    }];
    shooter.shoot("accepts-notice", &mut session, size, 1.0, Vec::new());
    shooter.runs.clear();

    // Tall enough for all of it, then in the narrowest window's width.
    let mut session = shooter.session(Page::Settings, 0);
    for (name, size, open) in [
        ("accepts-settings", [1440.0, 1500.0], None),
        ("accepts-settings-open", [1440.0, 1500.0], Some(1)),
        ("accepts-settings-narrow", [720.0, 2200.0], None),
    ] {
        session.settings_tool = open;
        shooter.shoot(name, &mut session, size, 1.0, Vec::new());
    }

    shooter.fill_library();
    let mut library = shooter.library_session(&[]);
    let mut frames = click_with(40.0, 420.0, PointerButton::Secondary);
    frames.extend([hover(100.0, 515.0), Vec::new(), Vec::new(), Vec::new()]);
    shooter.shoot("accepts-library-menu", &mut library, size, 1.0, frames);
}

/// Move to Recycle Bin: the notice, a move that failed, and the library's
/// menu and marking bar.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn recycle_screenshots() {
    let Some(mut shooter) = Shooter::in_folder(r"D:\Captures\Cyberpunk 2077\") else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    let size = [1440.0, 900.0];
    // The JXR just moved, the next image shown, and its AVIF offered.
    let jxr = shooter.paths[0].clone();
    let avif = shooter.paths[1].clone();
    let mut session = shooter.session(Page::Image, 0);
    session.go_to(2);
    shooter.recycled = Some(Notice {
        moved: vec![jxr.clone()],
        partner: Some(avif.clone()),
        problem: None,
    });
    shooter.shoot("recycle-notice", &mut session, size, 1.0, Vec::new());
    // Also move took the AVIF too.
    shooter.recycled = Some(Notice {
        moved: vec![jxr.clone(), avif],
        partner: None,
        problem: None,
    });
    shooter.shoot("recycle-notice-both", &mut session, size, 1.0, Vec::new());
    // A network drive has no Recycle Bin.
    shooter.recycled = Some(Notice {
        moved: Vec::new(),
        partner: None,
        problem: Some(Problem {
            paths: vec![jxr],
            why: "Its drive has no Recycle Bin, and Theia never deletes a file for good."
                .to_owned(),
            putting_back: false,
        }),
    });
    shooter.shoot("recycle-problem", &mut session, size, 1.0, Vec::new());
    shooter.recycled = None;

    // The library: two marked, and a tile's menu.
    shooter.fill_library();
    let mut library = shooter.library_session(&[0, 1]);
    shooter.shoot(
        "recycle-library",
        &mut library,
        size,
        1.0,
        click_with(320.0, 420.0, PointerButton::Secondary),
    );
}

/// The Ultra HDR chart with the details open on each tab, as on a 1000-nit
/// display, to check the gain-map rows and the Full gain map switch.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn gain_map_screenshots() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let chart =
        decode(&workspace.join("test_assets/hdr-chart-ultrahdr.jpg")).expect("the chart decodes");
    let Some(mut shooter) = Shooter::with(vec![chart], workspace.join("target/screenshots")) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    shooter.display = (Output::ScRgb, Some(1000.0));
    let mut session = shooter.session(Page::Image, 0);
    session.details_open = true;
    for (tab, name) in [
        (DetailsTab::Inspect, "gain-map-inspect"),
        (DetailsTab::Image, "gain-map-image"),
        (DetailsTab::Viewing, "gain-map-viewing"),
    ] {
        session.tab = tab;
        shooter.shoot(
            name,
            &mut session,
            [1440.0, 900.0],
            1.0,
            vec![hover(420.0, 430.0)],
        );
    }
    session.viewing.full_gain_map = true;
    shooter.shoot(
        "gain-map-viewing-full",
        &mut session,
        [1440.0, 900.0],
        1.0,
        Vec::new(),
    );
}

/// The details' Image tab with EXIF: the short rows, the list open and
/// scrolled, a file made in steps, and damaged EXIF.
#[test]
#[ignore = "writes screenshots for checking the layout by eye"]
fn exif_screenshots() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let asset =
        |name: &str| decode(&workspace.join("test_assets").join(name)).expect("the asset decodes");
    // Images are known by their paths, so each needs its own.
    let with_exif = |name: &str, exif: Exif| {
        let mut loaded = asset("exif/phone.jpg");
        let image = Arc::get_mut(&mut loaded.image).expect("a fresh image has one owner");
        image.source.exif = Some(exif);
        renamed(loaded, PathBuf::from(name))
    };
    let text = |id: u16, text: &str| Tag {
        group: Group::Image,
        id,
        value: Value::Text(text.to_owned()),
    };
    let images = vec![
        asset("exif/phone.jpg"),
        asset("R2020-sRGB-color-ring.jpg"),
        with_exif(
            "/captures/steps.jpg",
            Exif {
                tags: vec![
                    text(
                        IMAGE_DESCRIPTION,
                        "Upscaled 2x with 2x-AnimeSharpV4_RCAN\n\
                     SDR to HDR with GMNet, q95, gain map q90, scale 1",
                    ),
                    text(SOFTWARE, "Theia 0.2.0"),
                ],
                damaged: false,
            },
        ),
        with_exif(
            "/captures/damaged.jpg",
            Exif {
                tags: Vec::new(),
                damaged: true,
            },
        ),
    ];
    let Some(mut shooter) = Shooter::with(images, workspace.join("target/screenshots")) else {
        eprintln!("no GPU adapter: no screenshots");
        return;
    };
    for (index, open, size, name) in [
        (0, false, [1440.0, 900.0], "exif-closed"),
        (0, true, [1440.0, 1200.0], "exif-open"),
        (1, true, [1440.0, 1200.0], "exif-thumbnail"),
        (2, true, [1440.0, 900.0], "exif-steps"),
        (3, false, [1440.0, 900.0], "exif-damaged"),
        (0, true, [900.0, 700.0], "exif-small-window"),
    ] {
        let mut session = shooter.session(Page::Image, 0);
        session.index = index;
        session.details_open = true;
        session.tab = DetailsTab::Image;
        session.exif_open = open;
        shooter.shoot(name, &mut session, size, 1.0, Vec::new());
    }
}

/// `loaded`, named `path` instead of where it was read from.
fn renamed(mut loaded: LoadedImage, path: PathBuf) -> LoadedImage {
    let Ok(mut image) = Arc::try_unwrap(loaded.image) else {
        panic!("a fresh image has one owner");
    };
    image.path = path;
    loaded.image = Arc::new(image);
    loaded
}

/// An HDR photo cut from one of Poly Haven's HDRIs.
struct HdrView {
    /// The HDRI's name; `scripts/readme_screenshots.py` downloads it as
    /// `target/readme-samples/hdri/{hdri}_4k.hdr`.
    hdri: &'static str,
    /// The photo's file name.
    name: &'static str,
    /// Where the camera looks: the HDRI's column, 0 to 1 from its left
    /// edge, and degrees above the horizon.
    yaw: f32,
    pitch: f32,
    /// What the scene's log-average luminance becomes, in nits.
    key_nits: f32,
    /// The brightest the photo gets, in nits: the sun and lamps roll off
    /// toward it, as in a capture graded for a display.
    peak_nits: f32,
}

const HDR_VIEWS: [HdrView; 4] = [
    HdrView {
        hdri: "the_sky_is_on_fire",
        name: "fiery-sunset.png",
        yaw: 0.67,
        pitch: 6.0,
        key_nits: 30.0,
        peak_nits: 1000.0,
    },
    HdrView {
        hdri: "shanghai_bund",
        name: "shanghai-night.png",
        yaw: 0.52,
        pitch: 4.0,
        key_nits: 12.0,
        peak_nits: 1500.0,
    },
    HdrView {
        hdri: "spruit_sunrise",
        name: "sunrise-field.png",
        yaw: 0.68,
        pitch: 2.0,
        key_nits: 50.0,
        peak_nits: 2000.0,
    },
    HdrView {
        hdri: "cobblestone_street_night",
        name: "street-night.png",
        yaw: 0.2,
        pitch: 0.0,
        key_nits: 15.0,
        peak_nits: 1200.0,
    },
];

/// The HDR photo's size and horizontal field of view, in degrees.
const HDR_SIZE: [u32; 2] = [1600, 900];
const HDR_FOV: f32 = 80.0;

/// Cuts `view` from its equirectangular HDRI, whose linear values have
/// BT.709 primaries, and writes it to `out` as a 16-bit BT.2020 PQ PNG.
fn write_hdr_photo(hdri: &Path, view: &HdrView, out: &Path) {
    use theia_core::color::{Primaries, pq_inverse_eotf};

    let source = image::open(hdri)
        .unwrap_or_else(|error| panic!("{} reads: {error}", hdri.display()))
        .into_rgb32f();
    let (source_width, source_height) = source.dimensions();
    // Bilinear, wrapping around left to right.
    let sample = |u: f32, v: f32| -> [f32; 3] {
        let x = u.rem_euclid(1.0) * source_width as f32 - 0.5;
        let y = (v * source_height as f32 - 0.5).clamp(0.0, source_height as f32 - 1.0);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let column = |x: f32| (x as i64).rem_euclid(i64::from(source_width)) as u32;
        let row = |y: f32| (y as u32).min(source_height - 1);
        let texel = |x: f32, y: f32| source.get_pixel(column(x), row(y)).0;
        let [a, b, c, d] = [
            texel(x0, y0),
            texel(x0 + 1.0, y0),
            texel(x0, y0 + 1.0),
            texel(x0 + 1.0, y0 + 1.0),
        ];
        std::array::from_fn(|channel| {
            let top = a[channel] + (b[channel] - a[channel]) * fx;
            let bottom = c[channel] + (d[channel] - c[channel]) * fx;
            top + (bottom - top) * fy
        })
    };

    // A pinhole camera: each pixel's ray, pitched up, to longitude and
    // latitude, then to the HDRI's column and row.
    let [width, height] = HDR_SIZE;
    let half = (HDR_FOV.to_radians() / 2.0).tan();
    let (sin_pitch, cos_pitch) = view.pitch.to_radians().sin_cos();
    let mut linear = Vec::with_capacity((width * height) as usize);
    for j in 0..height {
        for i in 0..width {
            let x = (2.0 * (i as f32 + 0.5) / width as f32 - 1.0) * half;
            let y = (1.0 - 2.0 * (j as f32 + 0.5) / height as f32) * half * height as f32
                / width as f32;
            let (y, z) = (y * cos_pitch + sin_pitch, cos_pitch - y * sin_pitch);
            let longitude = x.atan2(z);
            let latitude = y.atan2(x.hypot(z));
            linear.push(sample(
                view.yaw + longitude / std::f32::consts::TAU,
                0.5 - latitude / std::f32::consts::PI,
            ));
        }
    }

    // Exposed so the log-average luminance is the view's key.
    let luminance = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let log_average = (linear
        .iter()
        .map(|rgb| f64::from(luminance(*rgb).max(1e-6)).ln())
        .sum::<f64>()
        / linear.len() as f64)
        .exp() as f32;
    let scale = view.key_nits / log_average;
    let to_rec2020 = Primaries::REC2020
        .to_scrgb_matrix()
        .inverse()
        .expect("BT.2020 inverts");
    // Above half the peak, light rolls off smoothly toward the peak.
    let knee = view.peak_nits / 2.0;
    let roll_off = |nits: f32| {
        if nits <= knee {
            nits
        } else {
            knee + (view.peak_nits - knee)
                * (1.0 - (-(nits - knee) / (view.peak_nits - knee)).exp())
        }
    };
    let mut bytes = Vec::with_capacity(linear.len() * 6);
    for rgb in linear {
        let rec2020 = to_rec2020.multiply_vector_f32(rgb.map(|channel| channel * scale));
        for channel in rec2020 {
            let code = pq_inverse_eotf(roll_off(channel.max(0.0)) / 10_000.0);
            bytes.extend_from_slice(&((code * 65_535.0).round() as u16).to_be_bytes());
        }
    }

    let file = std::fs::File::create(out).expect("the HDR photo is written");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Sixteen);
    let mut writer = encoder.write_header().expect("the PNG header is written");
    // BT.2020 primaries, PQ, RGB, full range.
    writer
        .write_chunk(png::chunk::cICP, &[9, 16, 0, 1])
        .expect("cICP is written");
    writer.write_image_data(&bytes).expect("the PNG is written");
}

/// The photo the README shows in the image view.
const README_VIEWED: &str = "fiery-sunset.png";
/// The photo it compares with a strongly compressed copy.
const README_COMPARED: &str = "sunset-boats.jpg";
/// The copy's JPEG quality.
const README_QUALITY: u8 = 8;

/// The README's screenshots, of the stock photos that
/// `scripts/readme_screenshots.py` downloads into `target/readme-samples`.
/// They are written to `docs/screenshots`.
#[test]
#[ignore = "writes the README's screenshots; run scripts/readme_screenshots.py"]
fn readme_screenshots() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let samples = workspace.join("target/readme-samples");
    for view in &HDR_VIEWS {
        let hdri = samples.join("hdri").join(format!("{}_4k.hdr", view.hdri));
        assert!(
            hdri.is_file(),
            "no {}: run scripts/readme_screenshots.py",
            hdri.display()
        );
        write_hdr_photo(&hdri, view, &samples.join(view.name));
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&samples)
        .unwrap_or_else(|_| {
            panic!(
                "no {}: run scripts/readme_screenshots.py",
                samples.display()
            )
        })
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jpg" || extension == "png")
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no samples in {}", samples.display());

    // A made-up folder, so the screenshots don't show where the samples are.
    let folder = if cfg!(windows) {
        PathBuf::from(r"D:\Pictures\Wallpapers")
    } else {
        PathBuf::from("/home/me/Pictures/Wallpapers")
    };
    let mut images: Vec<LoadedImage> = files
        .iter()
        .map(|path| {
            let loaded = decode(path).expect("a sample decodes");
            renamed(loaded, folder.join(path.file_name().expect("a file")))
        })
        .collect();
    let photos = images.len();

    // The compared photo, compressed hard, beside it in the folder.
    let original = samples.join(README_COMPARED);
    let compressed_name = format!("sunset-boats q{README_QUALITY}.jpg");
    let compressed = samples.join("compressed").join(&compressed_name);
    std::fs::create_dir_all(compressed.parent().expect("a folder")).expect("folder made");
    let pixels = image::open(&original)
        .expect("the compared sample decodes")
        .to_rgb8();
    let file = std::fs::File::create(&compressed).expect("the copy is written");
    image::codecs::jpeg::JpegEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        README_QUALITY,
    )
    .encode_image(&pixels)
    .expect("the copy encodes");
    images.push(renamed(
        decode(&compressed).expect("the copy decodes"),
        folder.join(&compressed_name),
    ));

    // The library's folder of photos, without the copy.
    let listing_images: Vec<ImageFile> = images[..photos]
        .iter()
        .enumerate()
        .map(|(index, loaded)| ImageFile {
            path: loaded.image.path.clone(),
            size: loaded.file_bytes,
            modified: index as u64 * 1_000_000_000,
        })
        .collect();

    let out = workspace.join("docs/screenshots");
    let Some(mut shooter) = Shooter::with(images, out) else {
        panic!("no GPU adapter: no screenshots");
    };
    let size = [1440.0, 900.0];
    let paths = shooter.paths.clone();
    let index_of = |name: &str| {
        paths
            .iter()
            .position(|path| path.file_name().is_some_and(|file| file == name))
            .expect("a sample of that name")
    };

    // The library: the folder of photos, one hovered.
    let place = Place::Folder(folder.clone());
    shooter.library = Library {
        opened: vec![folder.clone()],
        place: place.clone(),
        listing: Some(Listing {
            place,
            folders: Vec::new(),
            recent: Vec::new(),
            images: listing_images.into(),
            error: None,
        }),
        // Larger tiles, to fill the window with the few photos.
        tile_width: 320.0,
        ..Library::default()
    };
    let mut session = shooter.library_session(&[]);
    shooter.shoot(
        "library",
        &mut session,
        size,
        1.0,
        vec![hover(560.0, 420.0)],
    );

    // The image view, with its details, in the folder without the copy.
    let mut session = Session::new(Viewing::default());
    let photos = paths[..photos].to_vec();
    session.view(Some(folder.clone()), photos, index_of(README_VIEWED));
    session.details_open = true;
    shooter.shoot("image", &mut session, size, 1.0, Vec::new());

    // The photo split with its compressed copy.
    let mut session = Session::new(Viewing::default());
    session.view(Some(folder), paths.clone(), index_of(README_COMPARED));
    session.toggle_mark_of(&paths[index_of(README_COMPARED)]);
    session.toggle_mark_of(&paths[index_of(&compressed_name)]);
    assert!(session.start_comparing());
    {
        let comparison = session.comparison.as_mut().expect("comparing");
        comparison.layout = Some(Layout::Split);
        comparison.images[0].label = "Original".to_owned();
        comparison.images[1].label = format!("JPEG q{README_QUALITY}");
    }
    shooter.shoot(
        "compare",
        &mut session,
        size,
        1.0,
        vec![hover(900.0, 400.0)],
    );
}
