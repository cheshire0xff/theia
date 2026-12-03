use moxcms::{ColorProfile as MoxcmsColorProfile, Xyz};

use theia_core::color::{
    Chromaticity, ICC_TRANSFER_LUT_SIZE, IccTransferLut, Matrix3, Primaries, chromatic_adaptation,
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

/// The device's own primaries and white. ICC colorants are stored adapted
/// to the profile connection space's white (D50). A `chad` tag records that
/// adaptation, and version 4 display profiles always have one, because their
/// media white point is D50 too; undoing it gives the device's white. Without
/// `chad`, the media white point is the device's white, and Bradford stands
/// in for the adaptation.
fn parse_primaries(profile: &MoxcmsColorProfile) -> Option<Primaries> {
    let pcs_white = xyz_to_array(profile.image_white_point);
    let to_device = match profile.chromatic_adaptation {
        Some(chad) => Matrix3::new(chad.v.map(|row| row.map(f64::from))).inverse()?,
        None => chromatic_adaptation(
            xyz_array_to_chromaticity(pcs_white)?,
            xyz_to_chromaticity(profile.white_point?)?,
        )?,
    };
    let device = |xyz: [f64; 3]| xyz_array_to_chromaticity(to_device.multiply_vector(xyz));
    Some(Primaries::new(
        device(xyz_to_array(profile.red_colorant))?,
        device(xyz_to_array(profile.green_colorant))?,
        device(xyz_to_array(profile.blue_colorant))?,
        device(pcs_white)?,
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

    /// The Display P3 profile of a test asset, a version 2 profile whose
    /// media white point is D65.
    fn display_p3_v2_profile() -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test_assets/P3-sRGB-color-ring.png");
        let file = std::io::BufReader::new(std::fs::File::open(path).expect("asset opens"));
        let reader = png::Decoder::new(file).read_info().expect("PNG header");
        reader
            .info()
            .icc_profile
            .as_deref()
            .expect("asset has an ICC profile")
            .to_vec()
    }

    /// Writes `values` as s15Fixed16 numbers at `at`.
    fn write_fixed(profile: &mut [u8], at: usize, values: &[f64]) {
        for (index, value) in values.iter().enumerate() {
            let fixed = (value * 65536.0).round() as i32;
            profile[at + 4 * index..at + 4 * index + 4].copy_from_slice(&fixed.to_be_bytes());
        }
    }

    /// The same profile as version 4 writes it: D50 as the media white point
    /// and a `chad` tag (here in place of the copyright tag) with the
    /// adaptation from D65.
    fn display_p3_v4_profile() -> Vec<u8> {
        let mut profile = display_p3_v2_profile();
        let tag = |profile: &[u8], signature: &[u8; 4]| {
            let count = u32::from_be_bytes(profile[128..132].try_into().unwrap()) as usize;
            (0..count)
                .map(|index| 132 + 12 * index)
                .find(|&entry| &profile[entry..entry + 4] == signature)
                .expect("profile has the tag")
        };
        let wtpt = tag(&profile, b"wtpt");
        let wtpt_data =
            u32::from_be_bytes(profile[wtpt + 4..wtpt + 8].try_into().unwrap()) as usize;
        write_fixed(&mut profile, wtpt_data + 8, &[0.9642, 1.0, 0.8249]);

        let d65_to_d50 = chromatic_adaptation(theia_core::color::D65, theia_core::color::D50)
            .expect("valid whites");
        let chad_data = profile.len().next_multiple_of(4);
        profile.resize(chad_data + 44, 0);
        profile[chad_data..chad_data + 4].copy_from_slice(b"sf32");
        write_fixed(
            &mut profile,
            chad_data + 8,
            d65_to_d50.rows().as_flattened(),
        );
        let chad = tag(&profile, b"cprt");
        profile[chad..chad + 4].copy_from_slice(b"chad");
        profile[chad + 4..chad + 8].copy_from_slice(&(chad_data as u32).to_be_bytes());
        profile[chad + 8..chad + 12].copy_from_slice(&44u32.to_be_bytes());
        let size = profile.len() as u32;
        profile[0..4].copy_from_slice(&size.to_be_bytes());
        profile[8] = 4;
        profile
    }

    #[test]
    fn version_4_profiles_keep_their_device_white() {
        let v2 = parse_icc_primaries(&display_p3_v2_profile()).expect("v2 primaries");
        let v4 = parse_icc_primaries(&display_p3_v4_profile()).expect("v4 primaries");
        assert_eq!(v2.name(), Some("Display P3"));
        assert_eq!(v4.name(), Some("Display P3"), "{v4:?}");
    }
}
