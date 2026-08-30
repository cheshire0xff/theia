//! Color-space definitions and RGB/XYZ matrix construction.
//!
//! The matrices in this module use row-major storage for readable CPU-side
//! calculations. `Matrix3::to_wgsl_columns` converts the result to the
//! column-major, 16-byte-column layout required by a WGSL `mat3x3<f32>`.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chromaticity {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WhitePoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RgbPrimaries {
    pub red: Chromaticity,
    pub green: Chromaticity,
    pub blue: Chromaticity,
}

/// Complete RGB colorimetry extracted from an ICC profile. This value
/// preserves custom camera, browser, and display calibrator primaries without
/// reducing them to a profile name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primaries {
    pub red: Chromaticity,
    pub green: Chromaticity,
    pub blue: Chromaticity,
    pub white: WhitePoint,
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

    pub const fn rgb(self) -> RgbPrimaries {
        RgbPrimaries {
            red: self.red,
            green: self.green,
            blue: self.blue,
        }
    }
}

pub const D65: WhitePoint = WhitePoint {
    x: 0.3127,
    y: 0.3290,
};

pub const SRGB_PRIMARIES: RgbPrimaries = RgbPrimaries {
    red: Chromaticity { x: 0.640, y: 0.330 },
    green: Chromaticity { x: 0.300, y: 0.600 },
    blue: Chromaticity { x: 0.150, y: 0.060 },
};

pub const DISPLAY_P3_PRIMARIES: RgbPrimaries = RgbPrimaries {
    red: Chromaticity { x: 0.680, y: 0.320 },
    green: Chromaticity { x: 0.265, y: 0.690 },
    blue: Chromaticity { x: 0.150, y: 0.060 },
};

pub const REC2020_PRIMARIES: RgbPrimaries = RgbPrimaries {
    red: Chromaticity { x: 0.708, y: 0.292 },
    green: Chromaticity { x: 0.170, y: 0.797 },
    blue: Chromaticity { x: 0.131, y: 0.046 },
};

pub const ADOBE_RGB_PRIMARIES: RgbPrimaries = RgbPrimaries {
    red: Chromaticity { x: 0.640, y: 0.330 },
    green: Chromaticity { x: 0.210, y: 0.710 },
    blue: Chromaticity { x: 0.150, y: 0.060 },
};

// These aliases make the reference white explicit for each supported profile.
// All three profiles use the D65 white point in this prototype.
pub const SRGB_WHITE_POINT: WhitePoint = D65;
pub const DISPLAY_P3_WHITE_POINT: WhitePoint = D65;
pub const REC2020_WHITE_POINT: WhitePoint = D65;
pub const ADOBE_RGB_WHITE_POINT: WhitePoint = D65;

pub const ICC_TRANSFER_LUT_SIZE: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct IccTransferLut {
    red: Vec<f32>,
    green: Vec<f32>,
    blue: Vec<f32>,
}

impl IccTransferLut {
    pub fn from_channels(red: Vec<f32>, green: Vec<f32>, blue: Vec<f32>) -> Option<Self> {
        if red.len() != ICC_TRANSFER_LUT_SIZE
            || green.len() != ICC_TRANSFER_LUT_SIZE
            || blue.len() != ICC_TRANSFER_LUT_SIZE
            || red
                .iter()
                .chain(&green)
                .chain(&blue)
                .any(|value| !value.is_finite())
        {
            return None;
        }
        Some(Self { red, green, blue })
    }

    pub fn linearize_rgb(&self, encoded: [f32; 3]) -> [f32; 3] {
        [
            Self::sample_channel(&self.red, encoded[0]),
            Self::sample_channel(&self.green, encoded[1]),
            Self::sample_channel(&self.blue, encoded[2]),
        ]
    }

    pub fn texture_samples(&self) -> Vec<f32> {
        let mut samples = Vec::with_capacity(ICC_TRANSFER_LUT_SIZE * 4);
        for index in 0..ICC_TRANSFER_LUT_SIZE {
            samples.extend_from_slice(&[self.red[index], self.green[index], self.blue[index], 1.0]);
        }
        samples
    }

    fn sample_channel(samples: &[f32], encoded: f32) -> f32 {
        let encoded = if encoded.is_finite() {
            encoded.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let position = encoded * (samples.len() - 1) as f32;
        let lower = position.floor() as usize;
        let upper = (lower + 1).min(samples.len() - 1);
        let fraction = position - lower as f32;
        samples[lower] + (samples[upper] - samples[lower]) * fraction
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfilePreset {
    Srgb,
    DisplayP3,
    AdobeRgb,
    Rec2020,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferFunction {
    Srgb,
    AdobeRgb,
    Rec2020,
    Linear,
    Unknown,
    Icc,
}

impl TransferFunction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Srgb => "sRGB / Rec.709",
            Self::AdobeRgb => "Adobe RGB (1998)",
            Self::Rec2020 => "Rec.2020",
            Self::Linear => "Linear",
            Self::Unknown => "Unknown",
            Self::Icc => "ICC tone curve",
        }
    }

    pub const fn uniform_value(self) -> f32 {
        match self {
            Self::Srgb => 0.0,
            Self::AdobeRgb => 1.0,
            Self::Rec2020 => 2.0,
            Self::Linear => 3.0,
            Self::Unknown => 4.0,
            Self::Icc => 5.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EotfType {
    LinearSrgb,
    Pq,
    Hlg,
}

impl EotfType {
    pub const fn label(self) -> &'static str {
        match self {
            Self::LinearSrgb => "Linear / sRGB",
            Self::Pq => "PQ (SMPTE ST 2084)",
            Self::Hlg => "HLG (ARIB STD-B67)",
        }
    }

    pub const fn uniform_value(self) -> f32 {
        match self {
            Self::LinearSrgb => 0.0,
            Self::Pq => 1.0,
            Self::Hlg => 2.0,
        }
    }
}

impl ProfilePreset {
    pub const ALL: [Self; 4] = [Self::Srgb, Self::DisplayP3, Self::AdobeRgb, Self::Rec2020];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Srgb => "sRGB / Rec.709",
            Self::DisplayP3 => "Display P3",
            Self::AdobeRgb => "Adobe RGB (1998)",
            Self::Rec2020 => "Rec.2020",
        }
    }

    pub const fn primaries(self) -> RgbPrimaries {
        // An enum describes the small set of valid profiles, and `match` makes
        // every selection explicit instead of passing unrelated strings around.
        match self {
            Self::Srgb => SRGB_PRIMARIES,
            Self::DisplayP3 => DISPLAY_P3_PRIMARIES,
            Self::AdobeRgb => ADOBE_RGB_PRIMARIES,
            Self::Rec2020 => REC2020_PRIMARIES,
        }
    }

    pub const fn definition(self) -> Primaries {
        Primaries::new(
            self.primaries().red,
            self.primaries().green,
            self.primaries().blue,
            self.white_point(),
        )
    }

    pub const fn white_point(self) -> WhitePoint {
        match self {
            Self::Srgb => SRGB_WHITE_POINT,
            Self::DisplayP3 => DISPLAY_P3_WHITE_POINT,
            Self::AdobeRgb => ADOBE_RGB_WHITE_POINT,
            Self::Rec2020 => REC2020_WHITE_POINT,
        }
    }

    pub fn matrix_to_scrgb(self) -> Matrix3 {
        source_to_scrgb_matrix(self)
    }

    pub const fn transfer_function(self) -> TransferFunction {
        match self {
            Self::Srgb | Self::DisplayP3 => TransferFunction::Srgb,
            Self::AdobeRgb => TransferFunction::AdobeRgb,
            Self::Rec2020 => TransferFunction::Rec2020,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix3 {
    values: [[f64; 3]; 3],
}

impl Matrix3 {
    pub const fn new(values: [[f64; 3]; 3]) -> Self {
        Self { values }
    }

    pub const fn identity() -> Self {
        Self::new([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[[f64; 3]; 3] {
        &self.values
    }

    pub fn multiply(self, right: Self) -> Self {
        let mut result = [[0.0; 3]; 3];
        for row_index in 0..3 {
            for column_index in 0..3 {
                for shared_index in 0..3 {
                    result[row_index][column_index] += self.values[row_index][shared_index]
                        * right.values[shared_index][column_index];
                }
            }
        }
        Self::new(result)
    }

    pub fn multiply_vector(self, vector: [f64; 3]) -> [f64; 3] {
        let mut result = [0.0; 3];
        for row_index in 0..3 {
            for column_index in 0..3 {
                result[row_index] += self.values[row_index][column_index] * vector[column_index];
            }
        }
        result
    }

    pub fn inverse(self) -> Option<Self> {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.values;
        let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);

        if determinant.abs() < f64::EPSILON {
            return None;
        }

        let inverse_determinant = 1.0 / determinant;
        Some(Self::new([
            [
                (e * i - f * h) * inverse_determinant,
                (c * h - b * i) * inverse_determinant,
                (b * f - c * e) * inverse_determinant,
            ],
            [
                (f * g - d * i) * inverse_determinant,
                (a * i - c * g) * inverse_determinant,
                (c * d - a * f) * inverse_determinant,
            ],
            [
                (d * h - e * g) * inverse_determinant,
                (b * g - a * h) * inverse_determinant,
                (a * e - b * d) * inverse_determinant,
            ],
        ]))
    }

    pub fn to_f32_rows(self) -> [[f32; 3]; 3] {
        [
            [
                self.values[0][0] as f32,
                self.values[0][1] as f32,
                self.values[0][2] as f32,
            ],
            [
                self.values[1][0] as f32,
                self.values[1][1] as f32,
                self.values[1][2] as f32,
            ],
            [
                self.values[2][0] as f32,
                self.values[2][1] as f32,
                self.values[2][2] as f32,
            ],
        ]
    }

    pub fn to_wgsl_columns(self) -> [f32; 12] {
        // WGSL matrices are column-major. Each vec3 column occupies a full
        // 16-byte slot in a uniform buffer, so the fourth value is padding.
        [
            self.values[0][0] as f32,
            self.values[1][0] as f32,
            self.values[2][0] as f32,
            0.0,
            self.values[0][1] as f32,
            self.values[1][1] as f32,
            self.values[2][1] as f32,
            0.0,
            self.values[0][2] as f32,
            self.values[1][2] as f32,
            self.values[2][2] as f32,
            0.0,
        ]
    }
}

fn chromaticity_to_xyz(chromaticity: Chromaticity) -> [f64; 3] {
    [
        chromaticity.x / chromaticity.y,
        1.0,
        (1.0 - chromaticity.x - chromaticity.y) / chromaticity.y,
    ]
}

pub fn rgb_to_xyz_matrix(primaries: RgbPrimaries, white_point: WhitePoint) -> Matrix3 {
    let red = chromaticity_to_xyz(primaries.red);
    let green = chromaticity_to_xyz(primaries.green);
    let blue = chromaticity_to_xyz(primaries.blue);
    let unscaled = Matrix3::new([
        [red[0], green[0], blue[0]],
        [red[1], green[1], blue[1]],
        [red[2], green[2], blue[2]],
    ]);
    let reference_white = chromaticity_to_xyz(Chromaticity {
        x: white_point.x,
        y: white_point.y,
    });
    let scale = unscaled
        .inverse()
        .expect("RGB primaries must form an invertible matrix")
        .multiply_vector(reference_white);

    Matrix3::new([
        [red[0] * scale[0], green[0] * scale[1], blue[0] * scale[2]],
        [red[1] * scale[0], green[1] * scale[1], blue[1] * scale[2]],
        [red[2] * scale[0], green[2] * scale[1], blue[2] * scale[2]],
    ])
}

pub fn xyz_to_rgb_matrix(primaries: RgbPrimaries, white_point: WhitePoint) -> Matrix3 {
    rgb_to_xyz_matrix(primaries, white_point)
        .inverse()
        .expect("RGB to XYZ matrix must be invertible")
}

pub fn source_to_scrgb_matrix(source_profile: ProfilePreset) -> Matrix3 {
    source_to_scrgb_matrix_for_primaries(source_profile.definition())
}

/// Build the source-to-scRGB transform from the actual colorants in an ICC
/// profile. Keeping the white point with the primaries ensures custom profiles
/// are transformed from their measured XYZ basis instead of a guessed label.
pub fn source_to_scrgb_matrix_for_primaries(source_primaries: Primaries) -> Matrix3 {
    // CIE 1931 XYZ is device-independent: it describes tristimulus values
    // relative to a reference observer rather than the behavior of one display.
    // Keeping XYZ as an unclipped intermediate lets us translate between wide
    // gamuts before the final result is represented in linear scRGB.
    let source_to_xyz = rgb_to_xyz_matrix(source_primaries.rgb(), source_primaries.white);

    // Linear scRGB uses the sRGB primaries and D65 white point, with floating
    // point values allowed outside the SDR [0, 1] range for HDR headroom.
    let xyz_to_scrgb = xyz_to_rgb_matrix(SRGB_PRIMARIES, D65);
    xyz_to_scrgb.multiply(source_to_xyz)
}

pub fn linearize_channel(encoded: f32, transfer: TransferFunction) -> f32 {
    let encoded = encoded.clamp(0.0, 1.0);
    match transfer {
        TransferFunction::Srgb => {
            if encoded <= 0.04045 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            }
        }
        TransferFunction::AdobeRgb => encoded.powf(563.0 / 256.0),
        TransferFunction::Rec2020 => {
            const ALPHA: f32 = 1.09929682680944;
            const BETA: f32 = 0.018053968510807;
            if encoded < BETA * 4.5 {
                encoded / 4.5
            } else {
                ((encoded + (ALPHA - 1.0)) / ALPHA).powf(1.0 / 0.45)
            }
        }
        TransferFunction::Linear | TransferFunction::Unknown | TransferFunction::Icc => encoded,
    }
}

pub fn linearize_rgb(encoded: [f32; 3], transfer: TransferFunction) -> [f32; 3] {
    encoded.map(|channel| linearize_channel(channel, transfer))
}

/// Decode a normalized AVIF transfer signal into linear scRGB units.
///
/// PQ is absolute: its normalized output represents 0 to 10,000 nits, while
/// linear scRGB uses 1.0 for the 80-nit SDR reference white. Therefore the
/// normalized PQ luminance is multiplied by 10,000 / 80 = 125.
pub fn eotf_channel(encoded: f32, eotf: EotfType) -> f32 {
    let encoded = encoded.max(0.0);
    match eotf {
        EotfType::LinearSrgb => linearize_channel(encoded, TransferFunction::Srgb),
        EotfType::Pq => eotf_pq(encoded) * 125.0,
        EotfType::Hlg => eotf_hlg(encoded),
    }
}

pub fn eotf_rgb(encoded: [f32; 3], eotf: EotfType) -> [f32; 3] {
    encoded.map(|channel| eotf_channel(channel, eotf))
}

pub fn eotf_pq(encoded: f32) -> f32 {
    const M1: f32 = 2610.0 / 16384.0;
    const M2: f32 = 2523.0 / 32.0;
    const C1: f32 = 3424.0 / 4096.0;
    const C2: f32 = 2413.0 / 128.0;
    const C3: f32 = 2392.0 / 128.0;

    let encoded = encoded.max(0.0);
    let powered = encoded.powf(1.0 / M2);
    ((powered - C1).max(0.0) / (C2 - C3 * powered).max(f32::EPSILON)).powf(1.0 / M1)
}

pub fn eotf_hlg(encoded: f32) -> f32 {
    const A: f32 = 0.17883277;
    const B: f32 = 0.28466892;
    const C: f32 = 0.55991073;

    let encoded = encoded.max(0.0);
    if encoded <= 0.5 {
        encoded * encoded / 3.0
    } else {
        (((encoded - C) / A).exp() + B) / 12.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1.0e-9, "{actual} != {expected}");
    }

    #[test]
    fn srgb_to_scrgb_is_identity() {
        let matrix = source_to_scrgb_matrix(ProfilePreset::Srgb);
        for (row_index, row) in matrix.rows().iter().enumerate() {
            for (column_index, value) in row.iter().enumerate() {
                let expected = if row_index == column_index { 1.0 } else { 0.0 };
                assert_close(*value, expected);
            }
        }
    }

    #[test]
    fn display_p3_transform_is_explicit() {
        let red = source_to_scrgb_matrix(ProfilePreset::DisplayP3).multiply_vector([1.0, 0.0, 0.0]);
        assert_close(red[0], 1.2249401762805598);
        assert_close(red[1], -0.04205695470968812);
        assert_close(red[2], -0.01963755459033444);
    }

    #[test]
    fn adobe_rgb_transform_is_explicit() {
        let red = source_to_scrgb_matrix(ProfilePreset::AdobeRgb).multiply_vector([1.0, 0.0, 0.0]);
        assert_close(red[0], 1.3983557439607786);
        assert_close(red[1], -0.00000000000000002949029909160572);
        assert_close(red[2], 0.0);
    }

    #[test]
    fn rec2020_transform_is_explicit() {
        let red = source_to_scrgb_matrix(ProfilePreset::Rec2020).multiply_vector([1.0, 0.0, 0.0]);
        assert_close(red[0], 1.660491002108889);
        assert_close(red[1], -0.124550474521262);
        assert_close(red[2], -0.018150763354329);
    }

    #[test]
    fn rgb_xyz_matrices_are_inverses() {
        let rgb_to_xyz = rgb_to_xyz_matrix(DISPLAY_P3_PRIMARIES, D65);
        let xyz_to_rgb = xyz_to_rgb_matrix(DISPLAY_P3_PRIMARIES, D65);
        let identity = rgb_to_xyz.multiply(xyz_to_rgb);

        for (row_index, row) in identity.rows().iter().enumerate() {
            for (column_index, value) in row.iter().enumerate() {
                let expected = if row_index == column_index { 1.0 } else { 0.0 };
                assert_close(*value, expected);
            }
        }
    }

    #[test]
    fn wgsl_matrix_has_padded_columns() {
        let columns = Matrix3::identity().to_wgsl_columns();
        assert_eq!(
            columns,
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,]
        );
    }

    #[test]
    fn hdr_eotfs_have_expected_endpoints() {
        assert_eq!(eotf_pq(0.0), 0.0);
        assert!((eotf_pq(1.0) - 1.0).abs() < 0.000_001);
        assert_eq!(eotf_hlg(0.0), 0.0);
        assert!((eotf_hlg(1.0) - 1.0).abs() < 0.000_001);
    }

    #[test]
    fn unknown_and_linear_transfers_preserve_encoded_values() {
        let encoded = [0.1, 0.5, 0.9];

        assert_eq!(linearize_rgb(encoded, TransferFunction::Linear), encoded);
        assert_eq!(linearize_rgb(encoded, TransferFunction::Unknown), encoded);
        assert_eq!(TransferFunction::Linear.uniform_value(), 3.0);
        assert_eq!(TransferFunction::Unknown.uniform_value(), 4.0);
    }

    #[test]
    fn icc_transfer_lut_keeps_channels_independent() {
        let mut red = vec![0.0; ICC_TRANSFER_LUT_SIZE];
        let mut green = vec![0.0; ICC_TRANSFER_LUT_SIZE];
        let mut blue = vec![0.0; ICC_TRANSFER_LUT_SIZE];
        for index in 0..ICC_TRANSFER_LUT_SIZE {
            let value = index as f32 / (ICC_TRANSFER_LUT_SIZE - 1) as f32;
            red[index] = value;
            green[index] = value * 0.5;
            blue[index] = value * 0.25;
        }
        let lut = IccTransferLut::from_channels(red, green, blue).expect("valid ICC LUT");
        let linear = lut.linearize_rgb([0.5, 0.5, 0.5]);

        assert!((linear[0] - 0.5).abs() < 0.001);
        assert!((linear[1] - 0.25).abs() < 0.001);
        assert!((linear[2] - 0.125).abs() < 0.001);
    }
}
