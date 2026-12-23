//! The images in a frame: what the views are told of them, and drawing
//! them beneath the UI, each where its view put it. The screenshots
//! (screenshots.rs) use this too, so they show what the window does.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use theia_codecs::{Analysis, RELATIVE_WHITE_NITS};
use theia_core::color::{
    ColorDescription, ColorOrigin, Output, Primaries, ProfilePreset, Transfer, Viewing,
};
use theia_render_wgpu::gfx::pipeline::ImageUniform;
use theia_render_wgpu::gfx::texture::GfxTexture;

use crate::difference::Maps;
use crate::gpu::{ImageDraw, MapDraw};
use crate::inspect::Appearance;
use crate::loader::LoadedImage;
use crate::session::{Page, Session};
use crate::theme::{self, tone};
use crate::viewport::{Area, Placement};
use crate::views::{Compared, Current, PaneDraw, Stats, Thumb, ThumbDraw};

/// A decoded image, uploaded and ready to show, or why it can't be.
pub enum Slot {
    Ready(Box<Shown>),
    Failed(String),
}

/// A decoded image on the GPU, and its statistics once they are in.
pub struct Shown {
    pub loaded: LoadedImage,
    pub texture: GfxTexture,
    /// The statistics and the color they were measured in.
    pub stats: Option<(ColorDescription, Result<Arc<Analysis>, String>)>,
    /// The color statistics are being measured in.
    pub measuring: Option<ColorDescription>,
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

    /// An image measured in its own color.
    #[cfg(test)]
    pub fn test(loaded: LoadedImage, texture: GfxTexture) -> Self {
        let color = loaded.image.color.clone();
        let analysis = theia_codecs::analyze(&loaded.image, &color);
        Self {
            loaded,
            texture,
            stats: Some((color, Ok(Arc::new(analysis)))),
            measuring: None,
        }
    }
}

/// A thumbnail on the GPU.
pub struct ThumbTexture {
    pub texture: GfxTexture,
    /// The last frame it was wanted in.
    pub used: u64,
    pub bytes: usize,
}

/// The image view's image as the views see it, with its statistics.
pub fn current<'a>(
    session: &Session,
    images: &'a HashMap<PathBuf, Slot>,
) -> (Current<'a>, Stats<'a>) {
    match session.current() {
        Some(path) => arrived(images.get(path), session.show_as),
        None => (Current::None, Stats::Measuring),
    }
}

/// The comparison's images as the compare view sees them, by path.
pub fn compared<'a>(
    session: &Session,
    images: &'a HashMap<PathBuf, Slot>,
) -> HashMap<PathBuf, Compared<'a>> {
    match (&session.page, &session.comparison) {
        (Page::Compare, Some(comparison)) => comparison
            .images
            .iter()
            .map(|entry| {
                let (current, stats) = arrived(images.get(&entry.path), None);
                (entry.path.clone(), Compared { current, stats })
            })
            .collect(),
        _ => HashMap::new(),
    }
}

/// An image and its statistics, as far as they have arrived, in its own
/// color or in what `show_as` forces on it.
fn arrived(slot: Option<&Slot>, show_as: Option<ProfilePreset>) -> (Current<'_>, Stats<'_>) {
    match slot {
        Some(Slot::Ready(shown)) => (
            Current::Ready(&shown.loaded),
            shown.stats_for(&shown.loaded.color_as(show_as)),
        ),
        Some(Slot::Failed(error)) => (Current::Failed(error), Stats::Measuring),
        None => (Current::Loading, Stats::Measuring),
    }
}

/// What a frame's images are drawn from, and the window they are for.
pub struct Drawing<'a> {
    pub session: &'a Session,
    pub images: &'a HashMap<PathBuf, Slot>,
    pub thumbs: &'a HashMap<PathBuf, Thumb>,
    pub thumb_textures: &'a HashMap<PathBuf, ThumbTexture>,
    /// The window's size in physical pixels.
    pub size: [u32; 2],
    pub output: Output,
    /// The brightest the window can show, in nits, which sets how much of
    /// a gain map shows.
    pub peak_nits: Option<f32>,
    /// The maps of Difference (FR-6.4).
    pub maps: &'a Maps,
}

impl<'a> Drawing<'a> {
    /// The images of the page on show, where its view put them: the image
    /// view's in `image_area`, the compare view's in `panes`, and the
    /// library's and the strip's previews in `thumb_draws`. Those with a
    /// map in their place are in [`Self::map_draws`].
    pub fn draws(
        &self,
        image_area: Option<Area>,
        panes: &[PaneDraw],
        thumb_draws: &[ThumbDraw],
    ) -> Vec<ImageDraw<'a>> {
        let thumbs = thumb_draws
            .iter()
            .filter(|draw| self.thumb_map(draw).is_none())
            .filter_map(|draw| self.thumb(draw));
        match self.session.page {
            Page::Image => image_area
                .and_then(|area| self.image(area))
                .into_iter()
                .chain(thumbs)
                .collect(),
            Page::Compare => {
                let panes = panes
                    .iter()
                    .filter(|pane| self.pane_map(pane).is_none())
                    .filter_map(|pane| self.pane(pane));
                panes.chain(thumbs).collect()
            }
            Page::Library => thumbs.collect(),
            Page::Settings => Vec::new(),
        }
    }

    /// The maps of Difference, in place of the images of the compare view's
    /// panes and of its strip's previews.
    pub fn map_draws(&self, panes: &[PaneDraw], thumb_draws: &[ThumbDraw]) -> Vec<MapDraw<'a>> {
        let panes = panes.iter().filter_map(|pane| self.pane_map(pane));
        let thumbs = thumb_draws.iter().filter_map(|draw| self.thumb_map(draw));
        panes.chain(thumbs).collect()
    }

    /// A pane's map, once it is on the GPU.
    fn pane_map(&self, pane: &PaneDraw) -> Option<MapDraw<'a>> {
        Some(MapDraw {
            map: self.maps.of(pane.map.as_ref()?)?.map.as_ref()?,
            rectangle: pane.placement.rectangle(),
            scale: pane.placement.scale,
            light: 1.0,
            area: scissor(pane.clip),
        })
    }

    /// A preview's map, small as its picture is.
    fn thumb_map(&self, draw: &ThumbDraw) -> Option<MapDraw<'a>> {
        let map = self.maps.of(draw.map.as_ref()?)?.small.as_ref()?;
        Some(MapDraw {
            map,
            rectangle: draw.rect.rectangle(),
            scale: draw.rect.width / map.width as f32,
            light: draw.light,
            area: scissor(draw.clip),
        })
    }

    /// The image view's image, placed in its area.
    fn image(&self, area: Area) -> Option<ImageDraw<'a>> {
        let shown = self.shown(self.session.current()?)?;
        let size = [shown.loaded.image.width, shown.loaded.image.height];
        let placement = self.session.viewport.placement(area, size);
        Some(self.draw(shown, self.session.show_as, placement, area))
    }

    /// A compare view pane's image, in its own color.
    fn pane(&self, pane: &PaneDraw) -> Option<ImageDraw<'a>> {
        Some(self.draw(self.shown(&pane.path)?, None, pane.placement, pane.clip))
    }

    /// An image at `placement`, nothing of it outside `clip`.
    fn draw(
        &self,
        shown: &'a Shown,
        show_as: Option<ProfilePreset>,
        placement: Placement,
        clip: Area,
    ) -> ImageDraw<'a> {
        let color = shown.loaded.color_as(show_as);
        let appearance = Appearance::new(
            &shown.loaded.image,
            &color,
            shown.stats_for(&color).ready(),
            &self.session.viewing,
            self.output,
            self.peak_nits,
        );
        ImageDraw {
            texture: &shown.texture,
            uniform: appearance
                .uniform()
                .placed(placement.rectangle(), self.size, placement.scale),
            area: scissor(clip),
        }
    }

    /// The image of `path`, once it is ready.
    fn shown(&self, path: &Path) -> Option<&'a Shown> {
        match self.images.get(path) {
            Some(Slot::Ready(shown)) => Some(shown),
            _ => None,
        }
    }

    /// A thumbnail, if its pixels are on the GPU. They are PQ Rec. 2020 and
    /// show as captured, the strip's with less of their light: no exposure
    /// or SDR preview, and relative content's white at SDR white.
    fn thumb(&self, draw: &ThumbDraw) -> Option<ImageDraw<'a>> {
        let texture = &self.thumb_textures.get(&draw.path)?.texture;
        let Some(Thumb::Ready { facts, .. }) = self.thumbs.get(&draw.path) else {
            return None;
        };
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let sdr_white_nits = self.session.viewing.sdr_white_nits;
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
        let scale = draw.rect.width / facts.size[0].max(1) as f32;
        let uniform = ImageUniform::new(&color, &viewing, self.output)
            .dimmed(draw.light)
            .placed(draw.rect.rectangle(), self.size, scale);
        Some(ImageDraw {
            texture,
            uniform,
            area: scissor(draw.clip),
        })
    }
}

/// The color behind everything, in output values. The library's tiles and
/// Settings sit on the page tone, and the views' images on the panel's.
pub fn background(page: Page, ui_brightness: f32) -> [f64; 3] {
    let tone = match page {
        Page::Library | Page::Settings => tone::PAGE,
        Page::Image | Page::Compare => tone::PANEL,
    };
    [tone.r(), tone.g(), tone.b()]
        .map(|channel| f64::from(theme::linear_from_srgb(channel) * ui_brightness))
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use theia_codecs::{DecodedImage, Samples, SourceFormat, SourceInfo};
    use theia_render_wgpu::gfx::difference_map::GfxMap;

    use super::*;
    use crate::difference;
    use crate::gpu;
    use crate::loader::decode;
    use crate::thumbs::Facts;
    use crate::viewport::Viewport;

    /// An image looks the same in the image view and in a compare pane.
    /// Only Show as changes that: it is the image view's alone.
    #[test]
    fn a_pane_draws_an_image_as_the_image_view_does() {
        let Some((device, queue)) = gpu::test_device() else {
            return;
        };
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets/hdr-chart-ultrahdr.jpg");
        let loaded = decode(&path).expect("the chart decodes");
        let size = [loaded.image.width, loaded.image.height];
        let layout = GfxTexture::create_bind_group_layout(&device);
        let texture =
            GfxTexture::from_image(&device, &queue, &layout, &loaded.image).expect("fits");
        let slot = Slot::Ready(Box::new(Shown::test(loaded, texture)));
        let images = HashMap::from([(path.clone(), slot)]);

        // Its HDR picture in SDR, so its gain map and the SDR look both show.
        let mut session = Session::new(Viewing {
            sdr_preview: true,
            full_gain_map: true,
            ..Viewing::default()
        });
        session.files = vec![path.clone()];
        let area = Area {
            left: 10.4,
            top: 56.6,
            width: 800.0,
            height: 600.0,
        };
        let panes = [PaneDraw {
            path,
            placement: session.viewport.placement(area, size),
            clip: area,
            map: None,
        }];
        let mut drawn = |page, show_as| {
            session.page = page;
            session.show_as = show_as;
            let drawing = Drawing {
                session: &session,
                images: &images,
                thumbs: &HashMap::new(),
                thumb_textures: &HashMap::new(),
                size: [1000, 700],
                output: Output::ScRgb,
                peak_nits: Some(406.0),
                maps: &Maps::default(),
            };
            let draws = drawing.draws(Some(area), &panes, &[]);
            assert_eq!(draws.len(), 1);
            (draws[0].uniform, draws[0].area)
        };
        let own = drawn(Page::Image, None);
        assert!(own.0.gain_weight > 0.0 && own.0.sdr_look[0] > 0.0);
        assert_eq!(drawn(Page::Compare, None), own);
        let show_as = Some(ProfilePreset::Rec2020);
        assert_ne!(drawn(Page::Image, show_as), own);
        assert_eq!(drawn(Page::Compare, show_as), own);
    }

    /// Once a copy's map is on the GPU, it stands in for the picture: in its
    /// pane, and small in the strip's preview, which is as dim as before.
    #[test]
    fn a_map_stands_in_for_its_picture() {
        let Some((device, queue)) = gpu::test_device() else {
            return;
        };
        let paths = ["lake.jxr", "lake q90.avif"].map(PathBuf::from);
        let layout = GfxTexture::create_bind_group_layout(&device);
        let mut images = HashMap::new();
        let mut thumbs = HashMap::new();
        let mut thumb_textures = HashMap::new();
        for (path, gray) in paths.iter().zip([0, 255]) {
            let image = DecodedImage {
                path: path.clone(),
                width: 1024,
                height: 512,
                samples: Samples::U8([gray, gray, gray, 255].repeat(1024 * 512)),
                color: ColorDescription::srgb(ColorOrigin::FormatDefault),
                gain_map: None,
                source: SourceInfo::new(SourceFormat::Png, 8),
            };
            let upload = || GfxTexture::from_image(&device, &queue, &layout, &image).expect("fits");
            let [texture, thumb_texture] = [upload(), upload()];
            let loaded = LoadedImage {
                image: Arc::new(image),
                file_bytes: 0,
                decode_time: Duration::ZERO,
            };
            let slot = Slot::Ready(Box::new(Shown::test(loaded, texture)));
            images.insert(path.clone(), slot);
            let facts = Facts {
                size: [512, 256],
                peak: 203.0,
                relative: true,
                hdr_file: false,
            };
            let drawable = true;
            thumbs.insert(path.clone(), Thumb::Ready { facts, drawable });
            let thumb_texture = ThumbTexture {
                texture: thumb_texture,
                used: 0,
                bytes: 0,
            };
            thumb_textures.insert(path.clone(), thumb_texture);
        }
        let mut session = Session::new(Viewing::default());
        session.view(None, paths.to_vec(), 0);
        for path in &paths {
            session.toggle_mark_of(path);
        }
        assert!(session.start_comparing());
        let comparison = session.comparison.as_mut().unwrap();
        comparison.toggle_difference();
        let [on_screen, _] = difference::wanted(comparison, 203.0, |index| {
            arrived(images.get(&paths[index]), None).0
        });
        let couple = on_screen.first().expect("the copy's");

        let area = |left: f32, width: f32| Area {
            left,
            top: 56.0,
            width,
            height: width / 2.0,
        };
        let maps_of = [None, Some(couple.clone())];
        let panes = [0, 1].map(|index| {
            let clip = area(index as f32 * 520.0, 512.0);
            PaneDraw {
                path: paths[index].clone(),
                placement: Viewport::Fit.placement(clip, [1024, 512]),
                clip,
                map: maps_of[index].clone(),
            }
        });
        let previews = [0, 1].map(|index| ThumbDraw {
            path: paths[index].clone(),
            rect: area(index as f32 * 100.0, 96.0),
            clip: area(index as f32 * 100.0, 96.0),
            light: 0.6,
            map: maps_of[index].clone(),
        });
        let none = Maps::default();
        let mut maps = Maps::default();
        let layout = GfxMap::create_bind_group_layout(&device);
        maps.add(couple.clone(), difference::work_out(couple), |map| {
            Some(GfxMap::from_map(&device, &queue, &layout, map).expect("fits"))
        });
        let drawing = |maps| Drawing {
            session: &session,
            images: &images,
            thumbs: &thumbs,
            thumb_textures: &thumb_textures,
            size: [1040, 700],
            output: Output::Sdr,
            peak_nits: None,
            maps,
        };
        let pictures = |maps| drawing(maps).draws(None, &panes, &previews).len();
        assert_eq!(pictures(&none), 4, "none is measured yet");
        assert!(drawing(&none).map_draws(&panes, &previews).is_empty());
        assert_eq!(pictures(&maps), 2, "the original's");
        let draws = drawing(&maps).map_draws(&panes, &previews);
        let [pane, preview] = &draws[..] else {
            panic!("{} maps", draws.len());
        };
        assert_eq!((pane.map.width, preview.map.width), (1024, 512));
        assert_eq!((pane.light, preview.light), (1.0, 0.6));
        assert_eq!((pane.scale, preview.scale), (0.5, 96.0 / 512.0));
        assert_eq!(pane.rectangle, [520.0, 56.0, 1032.0, 312.0]);
        assert_eq!(preview.rectangle, [100.0, 56.0, 196.0, 104.0]);
        assert_eq!(pane.area, [520, 56, 512, 256]);
        assert_eq!(preview.area, [100, 56, 96, 48]);
    }
}
