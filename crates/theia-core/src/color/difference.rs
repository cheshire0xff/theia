//! How different two colors look, for Difference in the compare view
//! (FR-6.4; docs/design/README.md, Difference in Compare): the measure, the
//! steps a map is drawn in, and what a map's pixels look like.
//!
//! The measure is ΔE ITP (ITU-R BT.2124), made for HDR: 1 is about the
//! least difference an eye can see.

use super::transfer::{pq_inverse_eotf, srgb_eotf};

/// Stray light added to every channel before two colors are compared, in
/// nits. A screen in a room always has some. Without it, ΔE ITP calls
/// near-blacks that look the same very different.
pub const STRAY_LIGHT_NITS: f32 = 0.5;

/// The brightest light that counts, in nits: the most PQ holds.
pub const BRIGHTEST_NITS: f32 = 10_000.0;

/// A color as ΔE ITP compares it: its intensity and its two color axes, in
/// steps of about the least difference an eye can see.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Itp([f32; 3]);

impl Itp {
    /// A color in linear Rec. 2020 light, in nits, with
    /// [`STRAY_LIGHT_NITS`] added. Its channels are from 0 to
    /// [`BRIGHTEST_NITS`]; see [`comparable`].
    pub fn new(nits: [f32; 3]) -> Self {
        Self::with_pq(nits, |nits| pq_inverse_eotf(nits / BRIGHTEST_NITS))
    }

    /// [`Self::new`] with the PQ code of a light in nits from `pq`, so that
    /// whole images can use a table for it.
    pub fn with_pq(nits: [f32; 3], pq: impl Fn(f32) -> f32) -> Self {
        Self::without_stray_light(nits.map(|channel| channel + STRAY_LIGHT_NITS), pq)
    }

    /// ICtCp as BT.2100 defines it for PQ, with BT.2124's halved Ct and its
    /// scale.
    fn without_stray_light([r, g, b]: [f32; 3], pq: impl Fn(f32) -> f32) -> Self {
        let l = pq((1688.0 * r + 2146.0 * g + 262.0 * b) / 4096.0);
        let m = pq((683.0 * r + 2951.0 * g + 462.0 * b) / 4096.0);
        let s = pq((99.0 * r + 309.0 * g + 3688.0 * b) / 4096.0);
        let intensity = 0.5 * l + 0.5 * m;
        let tritan = (6610.0 * l - 13613.0 * m + 7003.0 * s) / 4096.0;
        let protan = (17933.0 * l - 17390.0 * m - 543.0 * s) / 4096.0;
        Self([intensity, 0.5 * tritan, protan].map(|axis| axis * 720.0))
    }

    /// ΔE ITP between two colors.
    pub fn difference(self, other: Self) -> f32 {
        let [i, t, p] = std::array::from_fn(|axis| self.0[axis] - other.0[axis]);
        (i * i + t * t + p * p).sqrt()
    }
}

/// A channel of linear Rec. 2020 light, in nits, as two images are compared:
/// from black to [`BRIGHTEST_NITS`], as files in PQ hold it. NaN, which only
/// a broken float image has, is black.
pub fn comparable(nits: f32) -> f32 {
    if nits.is_nan() {
        return 0.0;
    }
    nits.clamp(0.0, BRIGHTEST_NITS)
}

/// How different a pixel is, in the steps a map is drawn in.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DifferenceStep {
    /// Nothing an eye would see: a map shows the picture there, in gray.
    Same,
    /// Seen side by side, if one looks for it.
    Slight,
    Clear,
    Strong,
    VeryStrong,
}

impl DifferenceStep {
    pub const ALL: [Self; 5] = [
        Self::Same,
        Self::Slight,
        Self::Clear,
        Self::Strong,
        Self::VeryStrong,
    ];

    /// The least ΔE ITP of the step. The limits are a first guess from a
    /// few conversions; no one has checked them by eye yet.
    pub const fn from(self) -> f32 {
        match self {
            Self::Same => 0.0,
            Self::Slight => 2.0,
            Self::Clear => 4.0,
            Self::Strong => 8.0,
            Self::VeryStrong => 16.0,
        }
    }

    /// The step of a ΔE ITP.
    pub fn of(difference: f32) -> Self {
        if difference < Self::Slight.from() {
            Self::Same
        } else if difference < Self::Clear.from() {
            Self::Slight
        } else if difference < Self::Strong.from() {
            Self::Clear
        } else if difference < Self::VeryStrong.from() {
            Self::Strong
        } else {
            Self::VeryStrong
        }
    }

    /// Whether the step counts as clearly different.
    pub const fn is_clear(self) -> bool {
        matches!(self, Self::Clear | Self::Strong | Self::VeryStrong)
    }

    /// The step's color as sRGB codes. A map has the picture in gray in
    /// place of `Same`'s, which stands for it in a key. Each color is
    /// lighter than the one before, so strong spots stand out for
    /// color-blind eyes too.
    pub const fn srgb(self) -> [u8; 3] {
        match self {
            Self::Same => [0x5a, 0x5a, 0x5a],
            Self::Slight => [0x2f, 0x68, 0xd2],
            Self::Clear => [0xf2, 0x7d, 0x26],
            Self::Strong => [0xff, 0xda, 0x46],
            Self::VeryStrong => [0xff, 0xff, 0xff],
        }
    }
}

/// A pixel of a map that isn't compared, as the original has none there:
/// nothing is drawn.
pub const MAP_NOTHING: [u8; 2] = [0, 0];

/// The grays' sRGB codes, 0 to 1: black's, a little lighter than the page
/// so that the picture's edges show, and that of the brightest light.
pub const MAP_GRAYS: [f32; 2] = [0.08, 0.42];

/// The byte of a difference of 1 in a map, and how many bytes further each
/// doubling is.
pub const MAP_ONE: f32 = 64.0;
pub const MAP_DOUBLING: f32 = 32.0;

/// A pixel of a map: the copy's luminance, in nits, as a PQ code from 1 to
/// 255, and ΔE ITP on a log scale that reaches 62 and keeps every step's
/// limit exact.
pub fn map_pixel(difference: f32, luminance_nits: f32) -> [u8; 2] {
    map_bytes(pq_inverse_eotf(luminance_nits / BRIGHTEST_NITS), difference)
}

fn map_bytes(level: f32, difference: f32) -> [u8; 2] {
    [
        1 + (level * 254.0).round() as u8,
        // `as` limits it to 0 to 255.
        (MAP_ONE + MAP_DOUBLING * difference.log2()).floor() as u8,
    ]
}

/// The gray level, 0 to 1, and the difference that stand for `pixels` of a
/// map, each with the area that counts of it, or `None` where nothing is
/// compared.
///
/// It is the fourth-power mean of the differences. A small strong spot
/// still stands out, and the colors cover about as much of a shrunk map as
/// of the image. The strongest difference alone would color far more: 43%
/// of a map a quarter as wide where 16% of the pixels are clearly different.
fn map_mean(pixels: impl IntoIterator<Item = ([u8; 2], f32)>) -> Option<(f32, f32)> {
    let (mut area, mut level, mut powers) = (0.0, 0.0, 0.0);
    for (pixel, covered) in pixels {
        if pixel == MAP_NOTHING {
            continue;
        }
        let [gray, difference] = pixel.map(f32::from);
        area += covered;
        level += covered * (gray - 1.0) / 254.0;
        // The middle of what the byte stands for, so no step's limit hangs
        // on a rounding.
        powers += covered * (4.0 * (difference + 0.5 - MAP_ONE) / MAP_DOUBLING).exp2();
    }
    (area > 0.0).then(|| (level / area, (powers / area).powf(0.25)))
}

/// The pixel that stands for `pixels` of a map in a smaller copy of it.
pub fn map_together(pixels: impl IntoIterator<Item = [u8; 2]>) -> [u8; 2] {
    let whole = pixels.into_iter().map(|pixel| (pixel, 1.0));
    map_mean(whole).map_or(MAP_NOTHING, |(level, difference)| {
        map_bytes(level, difference)
    })
}

/// How a map looks at a screen pixel that covers `pixels` of it, each with
/// the area it has there: linear light in sRGB primaries, as a share of SDR
/// white, or `None` where nothing is compared. The map shader mirrors this.
pub fn map_light(pixels: &[([u8; 2], f32)]) -> Option<[f32; 3]> {
    let (level, difference) = map_mean(pixels.iter().copied())?;
    let step = DifferenceStep::of(difference);
    if step == DifferenceStep::Same {
        let [black, bright] = MAP_GRAYS;
        return Some([srgb_eotf(black + (bright - black) * level); 3]);
    }
    Some(step.srgb().map(|code| srgb_eotf(f32::from(code) / 255.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pq(nits: f32) -> f32 {
        pq_inverse_eotf(nits / BRIGHTEST_NITS)
    }

    /// The colour-science library's example for BT.2100's ICtCp, in nits.
    #[test]
    fn itp_matches_a_published_example() {
        let light = [0.456_205_2, 0.030_810_71, 0.040_919_52];
        let Itp(found) = Itp::without_stray_light(light, pq);
        let [i, ct, cp] = [0.073_513_6, 0.004_752_5, 0.093_516];
        for (found, expected) in found.into_iter().zip([i, ct / 2.0, cp]) {
            assert!(
                (found / 720.0 - expected).abs() < 1.0e-5,
                "{found} against {expected}"
            );
        }
    }

    /// The same library's example for ΔE ITP.
    #[test]
    fn difference_matches_a_published_example() {
        let color = |i: f32, ct: f32, cp: f32| Itp([i, ct / 2.0, cp].map(|axis| axis * 720.0));
        let one = color(0.488_546_8, -0.047_393_51, 0.074_754_01);
        let other = color(0.489_920_32, -0.045_675_08, 0.073_613_42);
        assert!((one.difference(other) - 1.426_57).abs() < 1.0e-3);
        assert_eq!(one.difference(one), 0.0);
    }

    /// A gray has no color, so its axes are 0 but for the first.
    #[test]
    fn grays_differ_in_intensity_alone() {
        for nits in [0.0, 1.0, 203.0, 10_000.0] {
            let Itp([_, t, p]) = Itp::new([nits; 3]);
            assert!(t.abs() < 0.1 && p.abs() < 0.1, "{nits} nits: {t}, {p}");
        }
    }

    /// Black and 0.02 nits look the same. Bare ΔE ITP calls them very
    /// different, and stray light brings them together. It changes nothing
    /// for brighter light, where 5% more is a slight difference.
    #[test]
    fn stray_light_quiets_the_shadows() {
        let step = |one: Itp, other: Itp| DifferenceStep::of(one.difference(other));
        let bare = |nits: f32| Itp::without_stray_light([nits; 3], pq);
        let lit = |nits: f32| Itp::new([nits; 3]);
        assert_eq!(step(bare(0.0), bare(0.02)), DifferenceStep::VeryStrong);
        assert_eq!(step(lit(0.0), lit(0.02)), DifferenceStep::Same);
        for nits in [203.0, 1000.0] {
            let more = nits * 1.05;
            assert_eq!(step(bare(nits), bare(more)), DifferenceStep::Slight);
            assert_eq!(step(lit(nits), lit(more)), DifferenceStep::Slight);
        }
    }

    #[test]
    fn light_no_file_in_pq_holds_doesnt_count() {
        assert_eq!(comparable(-3.0), 0.0);
        assert_eq!(comparable(f32::NAN), 0.0);
        assert_eq!(comparable(120.0), 120.0);
        assert_eq!(comparable(f32::INFINITY), BRIGHTEST_NITS);
    }

    #[test]
    fn steps_start_at_their_limits() {
        for step in DifferenceStep::ALL {
            assert_eq!(DifferenceStep::of(step.from()), step);
        }
        assert_eq!(DifferenceStep::of(1.99), DifferenceStep::Same);
        assert_eq!(DifferenceStep::of(15.99), DifferenceStep::Strong);
        assert_eq!(DifferenceStep::of(300.0), DifferenceStep::VeryStrong);
        let clear = DifferenceStep::ALL.map(DifferenceStep::is_clear);
        assert_eq!(clear, [false, false, true, true, true]);
    }

    /// A map pixel shown as itself has the color of its step, right from
    /// the step's limit, and otherwise its gray.
    #[test]
    fn a_map_pixel_keeps_its_step() {
        let shown = |difference: f32, nits: f32| {
            map_light(&[(map_pixel(difference, nits), 1.0)]).expect("compared")
        };
        for step in &DifferenceStep::ALL[1..] {
            let color = step.srgb().map(|code| srgb_eotf(f32::from(code) / 255.0));
            assert_eq!(shown(step.from(), 50.0), color);
            assert_ne!(shown(step.from() * 0.999, 50.0), color);
            assert_eq!(shown(step.from() * 1.99, 50.0), color);
        }
        assert_eq!(shown(500.0, 50.0), [1.0; 3]);
        assert_eq!(map_light(&[(MAP_NOTHING, 1.0)]), None);
        assert_eq!(map_light(&[]), None);

        // Grays get lighter with the light. The brightest is still darker
        // than Slight's blue, the darkest color.
        let luminance = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let mut last = 0.0;
        for nits in [0.0, 0.1, 1.0, 10.0, 100.0, 1000.0, 10_000.0] {
            let gray = luminance(shown(0.0, nits));
            assert!(gray > last, "{nits} nits");
            last = gray;
        }
        assert!(last < luminance(shown(2.0, 0.0)));
    }

    /// Shrunk, one very strong pixel in sixteen still shows, and one slight
    /// one doesn't.
    #[test]
    fn a_shrunk_map_keeps_small_strong_spots() {
        let step = |difference: f32, others: usize| {
            let mut pixels = vec![(map_pixel(0.5, 50.0), 1.0); others];
            pixels.push((map_pixel(difference, 50.0), 1.0));
            let light = map_light(&pixels).expect("compared");
            DifferenceStep::ALL
                .into_iter()
                .find(|step| light == step.srgb().map(|code| srgb_eotf(f32::from(code) / 255.0)))
                .unwrap_or(DifferenceStep::Same)
        };
        assert_eq!(step(20.0, 15), DifferenceStep::Strong);
        assert_eq!(step(3.0, 15), DifferenceStep::Same);
        // What isn't compared doesn't count, and a pixel counts by its area.
        let spot = map_pixel(9.0, 50.0);
        let quiet = map_pixel(0.0, 50.0);
        let strong = map_light(&[(spot, 1.0)]);
        assert_eq!(map_light(&[(spot, 1.0), (MAP_NOTHING, 15.0)]), strong);
        assert_eq!(map_light(&[(spot, 0.9), (quiet, 0.1)]), strong);
        assert_ne!(map_light(&[(spot, 0.1), (quiet, 0.9)]), strong);
    }

    /// A smaller copy's pixel looks as the pixels it stands for do together.
    #[test]
    fn one_map_pixel_stands_for_many() {
        // One alone, or many alike, stay what they are, whatever they are.
        for gray in [1, 2, 77, 255] {
            for difference in 0..=255 {
                let pixel = [gray, difference];
                assert_eq!(map_together([pixel]), pixel);
                assert_eq!(map_together([pixel; 57]), pixel);
                assert_eq!(map_together([pixel, MAP_NOTHING]), pixel);
            }
        }
        assert_eq!(map_together([MAP_NOTHING; 4]), MAP_NOTHING);
        assert_eq!(map_together([]), MAP_NOTHING);

        let quiet = map_pixel(0.5, 50.0);
        for strong in [3.0, 6.0, 12.0, 24.0, 60.0] {
            for others in [1, 3, 15, 50] {
                let mut pixels = vec![quiet; others];
                pixels.push(map_pixel(strong, 50.0));
                let whole: Vec<_> = pixels.iter().map(|pixel| (*pixel, 1.0)).collect();
                let [one, many] = [&[(map_together(pixels), 1.0)][..], &whole]
                    .map(|pixels| map_light(pixels).expect("compared"));
                let same = one.iter().zip(many).all(|(a, b)| (a - b).abs() < 1.0e-6);
                assert!(same, "{strong} beside {others}: {one:?}, {many:?}");
            }
        }
    }
}
