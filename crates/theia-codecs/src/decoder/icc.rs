use moxcms::{ColorProfile as MoxcmsColorProfile, Xyz};

use theia_core::color::{
    Chromaticity, ICC_TRANSFER_LUT_SIZE, IccTransferLut, Matrix3, Primaries, WhitePoint,
};

pub struct ParsedIccColorimetry {
    pub primaries: Option<Primaries>,
    pub transfer_lut: Option<IccTransferLut>,
}

/// Parse ICC matrix colorants and RGB tone-reproduction curves. Binary tag
/// extraction is essential for custom profiles from cameras, browsers, and
/// display calibrators: their names are not reliable identifiers, while their
/// measured XYZ colorants and TRCs are the actual colorimetry.
///
/// moxcms 0.2 exposes the parsed colorants as fields. It validates the ICC
/// container and tag bounds before returning the profile, so this function only
/// needs to reject missing or unusable XYZ values.
pub fn parse_icc_primaries(icc_bytes: &[u8]) -> Option<Primaries> {
    parse_icc_colorimetry(icc_bytes)?.primaries
}

pub fn parse_icc_colorimetry(icc_bytes: &[u8]) -> Option<ParsedIccColorimetry> {
    let profile = MoxcmsColorProfile::new_from_slice(icc_bytes).ok()?;
    let primaries = parse_primaries(&profile);
    let transfer_lut = parse_transfer_lut(&profile);
    Some(ParsedIccColorimetry {
        primaries,
        transfer_lut,
    })
}

fn parse_primaries(profile: &MoxcmsColorProfile) -> Option<Primaries> {
    let white_point = profile.white_point?;
    let adaptation = bradford_adaptation(profile.image_white_point, white_point)?;
    Some(Primaries::new(
        xyz_array_to_chromaticity(adaptation.multiply_vector(xyz_to_array(profile.red_colorant)))?,
        xyz_array_to_chromaticity(
            adaptation.multiply_vector(xyz_to_array(profile.green_colorant)),
        )?,
        xyz_array_to_chromaticity(adaptation.multiply_vector(xyz_to_array(profile.blue_colorant)))?,
        xyz_to_white_point(white_point)?,
    ))
}

fn parse_transfer_lut(profile: &MoxcmsColorProfile) -> Option<IccTransferLut> {
    IccTransferLut::from_channels(
        profile
            .build_r_linearize_table::<ICC_TRANSFER_LUT_SIZE>()
            .ok()?
            .to_vec(),
        profile
            .build_g_linearize_table::<ICC_TRANSFER_LUT_SIZE>()
            .ok()?
            .to_vec(),
        profile
            .build_b_linearize_table::<ICC_TRANSFER_LUT_SIZE>()
            .ok()?
            .to_vec(),
    )
}

fn xyz_to_array(xyz: Xyz) -> [f64; 3] {
    [f64::from(xyz.x), f64::from(xyz.y), f64::from(xyz.z)]
}

fn bradford_adaptation(source_white: Xyz, destination_white: Xyz) -> Option<Matrix3> {
    let bradford = Matrix3::new([
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ]);
    let source_cone = bradford.multiply_vector(xyz_to_array(source_white));
    let destination_cone = bradford.multiply_vector(xyz_to_array(destination_white));
    if source_cone
        .iter()
        .any(|value| !value.is_finite() || value.abs() <= f64::EPSILON)
    {
        return None;
    }
    let scale = Matrix3::new([
        [destination_cone[0] / source_cone[0], 0.0, 0.0],
        [0.0, destination_cone[1] / source_cone[1], 0.0],
        [0.0, 0.0, destination_cone[2] / source_cone[2]],
    ]);
    Some(bradford.inverse()?.multiply(scale).multiply(bradford))
}

/// Normalize XYZ into chromaticity coordinates. XYZ contains an arbitrary
/// scale, so dividing X and Y by the sum makes the result invariant to that
/// scale: x = X/(X+Y+Z), y = Y/(X+Y+Z).
fn xyz_to_chromaticity(xyz: Xyz) -> Option<Chromaticity> {
    xyz_array_to_chromaticity(xyz_to_array(xyz))
}

fn xyz_array_to_chromaticity(xyz: [f64; 3]) -> Option<Chromaticity> {
    let sum = xyz[0] + xyz[1] + xyz[2];
    if !sum.is_finite() || sum <= 0.0 {
        return None;
    }

    let x = xyz[0] / sum;
    let y = xyz[1] / sum;
    if !x.is_finite() || !y.is_finite() || !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return None;
    }
    Some(Chromaticity { x, y })
}

fn xyz_to_white_point(xyz: Xyz) -> Option<WhitePoint> {
    let chromaticity = xyz_to_chromaticity(xyz)?;
    Some(WhitePoint {
        x: chromaticity.x,
        y: chromaticity.y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xyz_chromaticity_is_scale_invariant() {
        let first = xyz_to_chromaticity(Xyz {
            x: 0.68,
            y: 0.32,
            z: 0.0,
        })
        .expect("valid XYZ");
        let second = xyz_to_chromaticity(Xyz {
            x: 6.8,
            y: 3.2,
            z: 0.0,
        })
        .expect("valid XYZ");
        assert!((first.x - second.x).abs() < 0.000_001);
        assert!((first.y - second.y).abs() < 0.000_001);
    }

    #[test]
    fn invalid_xyz_is_rejected() {
        assert!(xyz_to_chromaticity(Xyz::default()).is_none());
    }
}
