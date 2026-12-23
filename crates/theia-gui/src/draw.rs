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

use crate::gpu::ImageDraw;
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
}

impl<'a> Drawing<'a> {
    /// The images of the page on show, where its view put them: the image
    /// view's in `image_area`, the compare view's in `panes`, and the
    /// library's and the strip's previews in `thumb_draws`.
    pub fn draws(
        &self,
        image_area: Option<Area>,
        panes: &[PaneDraw],
        thumb_draws: &[ThumbDraw],
    ) -> Vec<ImageDraw<'a>> {
        let thumbs = thumb_draws.iter().filter_map(|draw| self.thumb(draw));
        match self.session.page {
            Page::Image => image_area
                .and_then(|area| self.image(area))
                .into_iter()
                .chain(thumbs)
                .collect(),
            Page::Compare => {
                let panes = panes.iter().filter_map(|pane| self.pane(pane));
                panes.chain(thumbs).collect()
            }
            Page::Library => thumbs.collect(),
            Page::Settings => Vec::new(),
        }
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
        let rect = draw.rect;
        let uniform = ImageUniform::new(&color, &viewing, self.output)
            .dimmed(draw.light)
            .placed(
                [
                    rect.left,
                    rect.top,
                    rect.left + rect.width,
                    rect.top + rect.height,
                ],
                self.size,
                rect.width / facts.size[0].max(1) as f32,
            );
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
    use super::*;
    use crate::gpu;
    use crate::loader::decode;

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
}
