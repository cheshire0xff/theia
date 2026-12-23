//! Zoom and pan in the image view (FR-3.6). Everything is in physical
//! pixels, so 1:1 shows one image pixel per screen pixel at any display
//! scale.

/// The rectangle the image is shown in, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn center(&self) -> [f32; 2] {
        [self.left + self.width / 2.0, self.top + self.height / 2.0]
    }

    /// Left, top, right and bottom.
    pub fn rectangle(&self) -> [f32; 4] {
        [
            self.left,
            self.top,
            self.left + self.width,
            self.top + self.height,
        ]
    }
}

/// How the image sits in its area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Viewport {
    /// The whole image, centered, never enlarged.
    Fit,
    /// `scale` screen pixels per image pixel, with the image point `center`
    /// at the center of the area.
    Zoomed { scale: f32, center: [f32; 2] },
}

/// The largest zoom: 32 screen pixels per image pixel.
pub const MAX_SCALE: f32 = 32.0;

/// One wheel notch: four double the size.
pub const WHEEL_STEP: f32 = 1.189_207_1;

/// One press of + or −: two double the size.
pub const KEY_STEP: f32 = std::f32::consts::SQRT_2;

/// Where the image lands on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The image's top-left corner, in physical pixels.
    pub origin: [f32; 2],
    /// Screen pixels per image pixel.
    pub scale: f32,
    /// The image's size in pixels.
    pub image: [f32; 2],
}

impl Placement {
    /// Left, top, right and bottom on screen.
    pub fn rectangle(&self) -> [f32; 4] {
        [
            self.origin[0],
            self.origin[1],
            self.origin[0] + self.image[0] * self.scale,
            self.origin[1] + self.image[1] * self.scale,
        ]
    }

    /// The image point under a screen point, in image pixels.
    pub fn image_point(&self, screen: [f32; 2]) -> [f32; 2] {
        [
            (screen[0] - self.origin[0]) / self.scale,
            (screen[1] - self.origin[1]) / self.scale,
        ]
    }

    /// The screen point of an image point.
    pub fn screen_point(&self, image: [f32; 2]) -> [f32; 2] {
        [
            self.origin[0] + image[0] * self.scale,
            self.origin[1] + image[1] * self.scale,
        ]
    }

    /// The pixel under a screen point, if it is on the image.
    pub fn pixel_at(&self, screen: [f32; 2]) -> Option<[u32; 2]> {
        let [x, y] = self.image_point(screen);
        (x >= 0.0 && y >= 0.0 && x < self.image[0] && y < self.image[1])
            .then(|| [x.floor() as u32, y.floor() as u32])
    }
}

impl Viewport {
    /// The scale that shows the whole image, at most 1:1.
    pub fn fit_scale(area: Area, image: [u32; 2]) -> f32 {
        let [width, height] = image.map(|side| side.max(1) as f32);
        (area.width / width)
            .min(area.height / height)
            .clamp(f32::MIN_POSITIVE, 1.0)
    }

    /// The smallest zoom: half the fit.
    fn min_scale(area: Area, image: [u32; 2]) -> f32 {
        Self::fit_scale(area, image) / 2.0
    }

    pub fn scale(&self, area: Area, image: [u32; 2]) -> f32 {
        match self {
            Self::Fit => Self::fit_scale(area, image),
            Self::Zoomed { scale, .. } => *scale,
        }
    }

    pub fn is_fit(&self) -> bool {
        matches!(self, Self::Fit)
    }

    pub fn placement(&self, area: Area, image: [u32; 2]) -> Placement {
        let size = image.map(|side| side as f32);
        let (scale, center) = match self {
            Self::Fit => (Self::fit_scale(area, image), [size[0] / 2.0, size[1] / 2.0]),
            Self::Zoomed { scale, center } => (*scale, *center),
        };
        let [middle_x, middle_y] = area.center();
        // Whole-pixel corners keep 1:1 and enlarged views sharp.
        Placement {
            origin: [
                (middle_x - center[0] * scale).round(),
                (middle_y - center[1] * scale).round(),
            ],
            scale,
            image: size,
        }
    }

    /// Zoom to `scale`, keeping the image point under `anchor` (a screen
    /// point) where it is.
    pub fn zoom_to(&mut self, scale: f32, anchor: [f32; 2], area: Area, image: [u32; 2]) {
        let before = self.placement(area, image);
        let point = before.image_point(anchor);
        let mut scale = scale.clamp(Self::min_scale(area, image), MAX_SCALE);
        // Repeated steps drift; land exactly on 1:1 when close.
        if (scale - 1.0).abs() < 1.0e-3 {
            scale = 1.0;
        }
        let [middle_x, middle_y] = area.center();
        let center = [
            point[0] - (anchor[0] - middle_x) / scale,
            point[1] - (anchor[1] - middle_y) / scale,
        ];
        *self = Self::Zoomed {
            scale,
            center: clamp_center(center, image),
        };
    }

    /// Zoom by a factor around a screen point.
    pub fn zoom_by(&mut self, factor: f32, anchor: [f32; 2], area: Area, image: [u32; 2]) {
        let scale = self.scale(area, image) * factor;
        self.zoom_to(scale, anchor, area, image);
    }

    /// Move the image by a screen distance.
    pub fn pan(&mut self, delta: [f32; 2], area: Area, image: [u32; 2]) {
        let placement = self.placement(area, image);
        let scale = placement.scale;
        let center = placement.image_point(area.center());
        *self = Self::Zoomed {
            scale,
            center: clamp_center(
                [center[0] - delta[0] / scale, center[1] - delta[1] / scale],
                image,
            ),
        };
    }
}

/// The image point at the area's center stays on the image, so it can't be
/// dragged out of view.
fn clamp_center(center: [f32; 2], image: [u32; 2]) -> [f32; 2] {
    [
        center[0].clamp(0.0, image[0] as f32),
        center[1].clamp(0.0, image[1] as f32),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Area = Area {
        left: 100.0,
        top: 50.0,
        width: 1920.0,
        height: 1080.0,
    };
    const IMAGE: [u32; 2] = [3840, 2160];

    #[test]
    fn fit_shows_the_whole_image_centered() {
        let placement = Viewport::Fit.placement(AREA, IMAGE);
        assert_eq!(placement.scale, 0.5);
        assert_eq!(placement.rectangle(), [100.0, 50.0, 2020.0, 1130.0]);
    }

    #[test]
    fn fit_never_enlarges() {
        let placement = Viewport::Fit.placement(AREA, [640, 480]);
        assert_eq!(placement.scale, 1.0);
        assert_eq!(placement.origin, [740.0, 350.0]);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor() {
        let mut viewport = Viewport::Fit;
        let cursor = [700.0, 400.0];
        let before = viewport.placement(AREA, IMAGE).image_point(cursor);
        viewport.zoom_by(WHEEL_STEP * WHEEL_STEP, cursor, AREA, IMAGE);
        let after = viewport.placement(AREA, IMAGE);
        let moved = after.screen_point(before);
        // Within the rounding of the corner to whole pixels.
        assert!((moved[0] - cursor[0]).abs() <= 0.5 && (moved[1] - cursor[1]).abs() <= 0.5);
        assert!((after.scale - 0.5 * WHEEL_STEP * WHEEL_STEP).abs() < 1.0e-6);
    }

    #[test]
    fn stepping_in_and_out_lands_on_one_to_one() {
        let mut viewport = Viewport::Fit;
        let anchor = AREA.center();
        for _ in 0..4 {
            viewport.zoom_by(WHEEL_STEP, anchor, AREA, IMAGE);
        }
        assert_eq!(viewport.scale(AREA, IMAGE), 1.0);
    }

    #[test]
    fn zoom_is_limited() {
        let mut viewport = Viewport::Fit;
        viewport.zoom_to(1000.0, AREA.center(), AREA, IMAGE);
        assert_eq!(viewport.scale(AREA, IMAGE), MAX_SCALE);
        viewport.zoom_to(0.0, AREA.center(), AREA, IMAGE);
        assert_eq!(viewport.scale(AREA, IMAGE), 0.25);
    }

    #[test]
    fn pixel_under_cursor_follows_zoom_and_pan() {
        let mut viewport = Viewport::Fit;
        // At fit, screen (100, 50) is the image's corner; (101, 51) is still
        // pixel (2, 2) at half scale.
        let placement = viewport.placement(AREA, IMAGE);
        assert_eq!(placement.pixel_at([100.0, 50.0]), Some([0, 0]));
        assert_eq!(placement.pixel_at([101.0, 51.0]), Some([2, 2]));
        assert_eq!(placement.pixel_at([99.0, 50.0]), None);

        // 1:1 at the area's center, then pan 10 px right: the pixel under
        // the center moves 10 to the left.
        viewport.zoom_to(1.0, AREA.center(), AREA, IMAGE);
        let center = AREA.center();
        let before = viewport.placement(AREA, IMAGE).pixel_at(center).unwrap();
        viewport.pan([10.0, 0.0], AREA, IMAGE);
        let after = viewport.placement(AREA, IMAGE).pixel_at(center).unwrap();
        assert_eq!(after, [before[0] - 10, before[1]]);
    }

    #[test]
    fn panning_keeps_the_image_in_view() {
        let mut viewport = Viewport::Fit;
        viewport.zoom_to(1.0, AREA.center(), AREA, IMAGE);
        viewport.pan([100_000.0, 100_000.0], AREA, IMAGE);
        let Viewport::Zoomed { center, .. } = viewport else {
            panic!("panning zooms");
        };
        assert_eq!(center, [0.0, 0.0]);
    }
}
