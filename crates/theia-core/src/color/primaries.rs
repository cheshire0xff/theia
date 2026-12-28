use super::matrix::Matrix3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chromaticity {
    pub x: f64,
    pub y: f64,
}

pub type WhitePoint = Chromaticity;

pub const D65: WhitePoint = Chromaticity {
    x: 0.3127,
    y: 0.3290,
};

/// The ICC profile connection space's white.
pub const D50: WhitePoint = Chromaticity {
    x: 0.3457,
    y: 0.3585,
};

/// The chromaticities of an RGB space's three primaries and its white.
/// Custom profiles from cameras, browsers and calibrators keep their measured
/// values instead of being reduced to a named space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primaries {
    pub red: Chromaticity,
    pub green: Chromaticity,
    pub blue: Chromaticity,
    pub white: WhitePoint,
}

const fn xy(x: f64, y: f64) -> Chromaticity {
    Chromaticity { x, y }
}

impl Primaries {
    pub const fn new(
        red: Chromaticity,
        green: Chromaticity,
        blue: Chromaticity,
        white: WhitePoint,
    ) -> Self {
        Self {
            red,
            green,
            blue,
            white,
        }
    }

    /// sRGB and BT.709. Linear scRGB uses these primaries too.
    pub const SRGB: Self = Self::new(xy(0.640, 0.330), xy(0.300, 0.600), xy(0.150, 0.060), D65);
    pub const DISPLAY_P3: Self =
        Self::new(xy(0.680, 0.320), xy(0.265, 0.690), xy(0.150, 0.060), D65);
    pub const REC2020: Self = Self::new(xy(0.708, 0.292), xy(0.170, 0.797), xy(0.131, 0.046), D65);
    pub const ADOBE_RGB: Self =
        Self::new(xy(0.640, 0.330), xy(0.210, 0.710), xy(0.150, 0.060), D65);
    /// BT.601 for 625-line systems (BT.470 System B, G).
    pub const BT601_625: Self =
        Self::new(xy(0.640, 0.330), xy(0.290, 0.600), xy(0.150, 0.060), D65);
    /// BT.601 for 525-line systems (SMPTE 170M).
    pub const BT601_525: Self =
        Self::new(xy(0.630, 0.340), xy(0.310, 0.595), xy(0.155, 0.070), D65);

    /// Primaries for an ITU-T H.273 `ColourPrimaries` code, as used by CICP
    /// in AVIF and PNG. `None` for unspecified or unsupported codes.
    pub const fn from_cicp(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::SRGB),
            5 => Some(Self::BT601_625),
            6 | 7 => Some(Self::BT601_525),
            9 => Some(Self::REC2020),
            12 => Some(Self::DISPLAY_P3),
            _ => None,
        }
    }

    /// The name of a well-known space with exactly these primaries.
    pub fn name(&self) -> Option<&'static str> {
        [
            (Self::SRGB, "sRGB / Rec.709"),
            (Self::DISPLAY_P3, "Display P3"),
            (Self::REC2020, "Rec.2020"),
            (Self::ADOBE_RGB, "Adobe RGB"),
            (Self::BT601_625, "BT.601 625-line"),
            (Self::BT601_525, "BT.601 525-line"),
        ]
        .into_iter()
        .find(|(known, _)| known.approximately_equals(self))
        .map(|(_, name)| name)
    }

    /// ICC profiles store primaries with limited precision, so a profile of a
    /// named space differs from its exact values by up to about 0.001.
    fn approximately_equals(&self, other: &Self) -> bool {
        let close = |a: Chromaticity, b: Chromaticity| {
            (a.x - b.x).abs() < 0.002 && (a.y - b.y).abs() < 0.002
        };
        close(self.red, other.red)
            && close(self.green, other.green)
            && close(self.blue, other.blue)
            && close(self.white, other.white)
    }

    /// Whether these primaries describe a real RGB space: finite
    /// chromaticities, three primaries that span a triangle, and a white
    /// inside it. Primaries read from a file must pass this before use; the
    /// matrix functions below panic on ones that don't.
    pub fn is_usable(&self) -> bool {
        self.try_rgb_to_xyz().is_some()
    }

    /// The matrix from linear RGB in these primaries to linear scRGB. CIE XYZ
    /// is the device-independent intermediate, so wide gamuts convert without
    /// clipping; scRGB values outside 0 to 1 are colors outside sRGB. A white
    /// other than D65 is adapted to it, so the image's white stays neutral.
    pub fn to_scrgb_matrix(&self) -> Matrix3 {
        let xyz_to_scrgb = Self::SRGB
            .rgb_to_xyz()
            .inverse()
            .expect("sRGB primaries form an invertible matrix");
        let adaptation = chromatic_adaptation(self.white, D65)
            .expect("primaries are checked with is_usable before use");
        xyz_to_scrgb
            .multiply(adaptation)
            .multiply(self.rgb_to_xyz())
    }

    /// How much each linear channel contributes to luminance: the Y row of
    /// the RGB to XYZ matrix. HLG needs it for its system gamma.
    pub fn luminance_weights(&self) -> [f64; 3] {
        self.rgb_to_xyz().rows()[1]
    }

    fn rgb_to_xyz(&self) -> Matrix3 {
        self.try_rgb_to_xyz()
            .expect("primaries are checked with is_usable before use")
    }

    fn try_rgb_to_xyz(&self) -> Option<Matrix3> {
        let red = chromaticity_to_xyz(self.red)?;
        let green = chromaticity_to_xyz(self.green)?;
        let blue = chromaticity_to_xyz(self.blue)?;
        let unscaled = Matrix3::new([
            [red[0], green[0], blue[0]],
            [red[1], green[1], blue[1]],
            [red[2], green[2], blue[2]],
        ]);
        // Scale each primary so that RGB 1, 1, 1 lands on the white point.
        // A white outside the primaries' triangle needs a negative amount of
        // some primary.
        let scale = unscaled
            .inverse()?
            .multiply_vector(chromaticity_to_xyz(self.white)?);
        if !scale.iter().all(|value| value.is_finite() && *value > 0.0) {
            return None;
        }
        Some(Matrix3::new([
            [red[0] * scale[0], green[0] * scale[1], blue[0] * scale[2]],
            [red[1] * scale[0], green[1] * scale[1], blue[1] * scale[2]],
            [red[2] * scale[0], green[2] * scale[1], blue[2] * scale[2]],
        ]))
    }
}

/// XYZ with Y = 1 for a chromaticity; `None` where that has no meaning.
/// Primaries on the spectral locus' red end may round to x + y just over 1,
/// so that isn't rejected.
fn chromaticity_to_xyz(chromaticity: Chromaticity) -> Option<[f64; 3]> {
    let Chromaticity { x, y } = chromaticity;
    (x.is_finite() && y.is_finite() && y > 1.0e-6).then_some([x / y, 1.0, (1.0 - x - y) / y])
}

/// The Bradford transform of XYZ colors seen under white `from` to how they
/// look under white `to`, as ICC profiles and most color managers do it.
/// Identity when both whites are the same; `None` if either isn't a color.
pub fn chromatic_adaptation(from: WhitePoint, to: WhitePoint) -> Option<Matrix3> {
    const BRADFORD: Matrix3 = Matrix3::new([
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ]);
    let (from, to) = (chromaticity_to_xyz(from)?, chromaticity_to_xyz(to)?);
    if from == to {
        return Some(Matrix3::new([
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]));
    }
    let [from, to] = [from, to].map(|white| BRADFORD.multiply_vector(white));
    let scale = Matrix3::new([
        [to[0] / from[0], 0.0, 0.0],
        [0.0, to[1] / from[1], 0.0],
        [0.0, 0.0, to[2] / from[2]],
    ]);
    Some(BRADFORD.inverse()?.multiply(scale).multiply(BRADFORD))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1.0e-9, "{actual} != {expected}");
    }

    #[test]
    fn srgb_to_scrgb_is_identity() {
        let matrix = Primaries::SRGB.to_scrgb_matrix();
        for (row_index, row) in matrix.rows().iter().enumerate() {
            for (column_index, value) in row.iter().enumerate() {
                let expected = if row_index == column_index { 1.0 } else { 0.0 };
                assert_close(*value, expected);
            }
        }
    }

    #[test]
    fn wide_gamut_reds_match_published_matrices() {
        let p3 = Primaries::DISPLAY_P3
            .to_scrgb_matrix()
            .multiply_vector([1.0, 0.0, 0.0]);
        assert_close(p3[0], 1.2249401762805598);
        assert_close(p3[1], -0.04205695470968812);
        assert_close(p3[2], -0.01963755459033444);

        let rec2020 = Primaries::REC2020
            .to_scrgb_matrix()
            .multiply_vector([1.0, 0.0, 0.0]);
        assert_close(rec2020[0], 1.660491002108889);
        assert_close(rec2020[1], -0.124550474521262);
        assert_close(rec2020[2], -0.018150763354329);
    }

    #[test]
    fn rec2020_luminance_weights_match_bt2020() {
        let weights = Primaries::REC2020.luminance_weights();
        assert!((weights[0] - 0.2627).abs() < 1.0e-4);
        assert!((weights[1] - 0.6780).abs() < 1.0e-4);
        assert!((weights[2] - 0.0593).abs() < 1.0e-4);
    }

    #[test]
    fn cicp_codes_map_to_primaries() {
        assert_eq!(Primaries::from_cicp(1), Some(Primaries::SRGB));
        assert_eq!(Primaries::from_cicp(9), Some(Primaries::REC2020));
        assert_eq!(Primaries::from_cicp(12), Some(Primaries::DISPLAY_P3));
        assert_eq!(Primaries::from_cicp(2), None);
    }

    #[test]
    fn non_d65_white_stays_neutral() {
        // Display P3 described under D50, as an ICC v4 profile without its
        // `chad` tag would give it.
        let d50 = Primaries {
            white: D50,
            ..Primaries::DISPLAY_P3
        };
        let white = d50.to_scrgb_matrix().multiply_vector([1.0; 3]);
        for channel in white {
            assert!((channel - 1.0).abs() < 1.0e-9, "{white:?}");
        }
    }

    #[test]
    fn degenerate_primaries_are_unusable() {
        assert!(Primaries::REC2020.is_usable());
        let same = Chromaticity { x: 0.3, y: 0.3 };
        assert!(!Primaries::new(same, same, same, D65).is_usable());
        let mut zero_y = Primaries::SRGB;
        zero_y.green.y = 0.0;
        assert!(!zero_y.is_usable());
        let mut white_outside = Primaries::SRGB;
        white_outside.white = Chromaticity { x: 0.05, y: 0.9 };
        assert!(!white_outside.is_usable());
    }

    #[test]
    fn names_tolerate_icc_rounding() {
        let mut rounded = Primaries::DISPLAY_P3;
        rounded.red.x += 0.0008;
        assert_eq!(rounded.name(), Some("Display P3"));
        rounded.red.x += 0.01;
        assert_eq!(rounded.name(), None);
    }
}
