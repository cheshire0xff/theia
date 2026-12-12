//! The other looks `theia-cli sdr-jpeg` can try, for comparing: another
//! curve (`--curve`), another drive (`--drive`) and another fade
//! (`--fade-strength`, `--fade-start`). They are the choices the look was
//! picked from on 2026-12-11, as the Python plugin of step 8d had them.
//!
//! They live here, not in `theia-core`, so SDR preview and its shader keep
//! the one look the user chose. At its defaults a [`Look`] is that look,
//! and the plugin then uses `theia-core`'s [`theia_core::color::SdrLook`]
//! itself, so a JPEG made without these flags matches the preview.
//!
//! Light here is in Rec. 2020, as multiples of SDR white, as in the
//! Python plugin.

use theia_core::color::{
    SDR_LOOK_BLACK, SDR_LOOK_FADE_EXPONENT, SDR_LOOK_FADE_START, SDR_LOOK_FADE_STRENGTH, hable,
};

/// The curve that maps light to SDR, with mpv's formulas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// John Hable's filmic curve, with his Uncharted 2 constants: the
    /// look's own.
    #[default]
    Hable,
    /// Zonerama's own curve, fitted on 243 images, as if SDR white were
    /// 203 nits. It ignores the peak.
    Zonerama,
    /// mpv's Reinhard at its default contrast, 0.5.
    Reinhard,
    /// mpv's Mobius: straight up to 0.3, then a curve that reaches the
    /// peak.
    Mobius,
    /// ITU-R BT.2390's EETF, in PQ, from the peak to SDR white.
    Bt2390,
    /// Krzysztof Narkowicz's fit of ACES. It ignores the peak.
    Aces,
}

impl Curve {
    pub const ALL: [Self; 6] = [
        Self::Hable,
        Self::Zonerama,
        Self::Reinhard,
        Self::Mobius,
        Self::Bt2390,
        Self::Aces,
    ];

    /// Its name on the command line and in file names.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hable => "hable",
            Self::Zonerama => "zonerama",
            Self::Reinhard => "reinhard",
            Self::Mobius => "mobius",
            Self::Bt2390 => "bt2390",
            Self::Aces => "aces",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|curve| curve.name() == name)
    }

    /// Whether the image's peak changes what it does: Zonerama's and
    /// ACES's don't, so their files leave the peak cap out of the name.
    pub const fn uses_peak(self) -> bool {
        !matches!(self, Self::Zonerama | Self::Aces)
    }

    /// `v` is light over SDR white, `peak` the light that becomes white,
    /// `white` SDR white in nits. It gives 0 to 1, or more for light above
    /// the peak, which is clipped later.
    pub fn apply(self, v: f32, peak: f32, white: f32) -> f32 {
        match self {
            Self::Hable => hable(v) / hable(peak),
            Self::Zonerama => zonerama(v),
            Self::Reinhard => v / (v + 1.0) * (peak + 1.0) / peak,
            Self::Mobius => mobius(v, peak),
            Self::Bt2390 => bt2390(v, peak, white),
            Self::Aces => {
                let x = v * 0.723;
                x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)
            }
        }
    }
}

fn mobius(v: f32, peak: f32) -> f32 {
    const J: f32 = 0.3;
    if peak <= 1.0 || v <= J {
        return v;
    }
    let a = -J * J * (peak - 1.0) / (J * J - 2.0 * J + peak);
    let b = (J * J - 2.0 * J * peak + peak) / (peak - 1.0).max(1e-6);
    (b * b + 2.0 * b * J + J * J) / (b - a) * (v + a) / (v + b)
}

fn bt2390(v: f32, peak: f32, white: f32) -> f32 {
    if peak <= 1.0 {
        return v;
    }
    let source_peak = nits_to_pq(peak * white);
    let e1 = nits_to_pq(v * white) / source_peak;
    let max_lum = nits_to_pq(white) / source_peak;
    let knee = 1.5 * max_lum - 0.5;
    let t = ((e1 - knee) / (1.0 - knee)).max(0.0);
    let spline = (2.0 * t.powi(3) - 3.0 * t.powi(2) + 1.0) * knee
        + (t.powi(3) - 2.0 * t.powi(2) + t) * (1.0 - knee)
        + (-2.0 * t.powi(3) + 3.0 * t.powi(2)) * max_lum;
    let e2 = if e1 < knee {
        e1
    } else if e1 > 1.0 {
        max_lum
    } else {
        spline
    };
    pq_to_nits(e2 * source_peak) / white
}

/// Zonerama's curve: a Hable curve with free constants, on nits over a
/// scale, white at its white (HDR_FINDINGS.md). Another SDR white works as
/// an exposure. Light above its white, about 3,700 nits, stays white.
fn zonerama(v: f32) -> f32 {
    const A: f32 = 5.90e-3;
    const B: f32 = 9.66e-2;
    const C: f32 = 1.1452;
    const D: f32 = 0.411;
    const E: f32 = 2.31e-2;
    const F: f32 = 0.6109;
    const SCALE: f32 = 88.4488;
    const WHITE: f32 = 42.1611;
    let h = |x: f32| (x * (A * x + C * B) + D * E) / (x * (A * x + B) + D * F) - E / F;
    let x = (v * 203.0 / SCALE).clamp(0.0, WHITE);
    h(x) / h(WHITE)
}

// SMPTE ST 2084, PQ, without theia-core's clamp at 10,000 nits, as the
// Python plugin had it.
const PQ_M1: f32 = 2610.0 / 16384.0;
const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f32 = 3424.0 / 4096.0;
const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;

fn nits_to_pq(nits: f32) -> f32 {
    let y = (nits.max(0.0) / 10_000.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

fn pq_to_nits(code: f32) -> f32 {
    let p = code.max(0.0).powf(1.0 / PQ_M2);
    10_000.0 * ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

/// What drives the curve: one number for a pixel, which the curve maps,
/// and every channel is scaled by as much. Each channel on its own is
/// the last; it changes colors, as SDR captures do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drive {
    /// The mean of R, G and B: the look's own.
    #[default]
    Mean,
    /// Rec. 2020's luminance.
    Luminance,
    /// The brightest channel.
    Max,
    /// Each channel on its own, with no fade.
    Channels,
}

impl Drive {
    pub const ALL: [Self; 4] = [Self::Mean, Self::Luminance, Self::Max, Self::Channels];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Mean => "mean",
            Self::Luminance => "luminance",
            Self::Max => "max",
            Self::Channels => "channels",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|drive| drive.name() == name)
    }

    /// The pixel's number. For each channel on its own, the brightest
    /// channel, which only sets the peak.
    pub fn of(self, light: [f32; 3]) -> f32 {
        let [r, g, b] = light;
        match self {
            Self::Mean => (r + g + b) / 3.0,
            Self::Luminance => 0.2627 * r + 0.6780 * g + 0.0593 * b,
            Self::Max | Self::Channels => r.max(g).max(b),
        }
    }
}

/// A look: a curve, what drives it, and how bright colors fade to white.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub curve: Curve,
    pub drive: Drive,
    /// How fast bright colors fade toward white; 0 turns the fade off.
    pub fade_strength: f32,
    /// The brightness, from 0 to 1 in the SDR image, where the fade
    /// starts.
    pub fade_start: f32,
}

impl Default for Look {
    /// Theia's SDR look, as SDR preview shows it.
    fn default() -> Self {
        Self {
            curve: Curve::Hable,
            drive: Drive::Mean,
            fade_strength: SDR_LOOK_FADE_STRENGTH,
            fade_start: SDR_LOOK_FADE_START,
        }
    }
}

impl Look {
    /// Whether this is Theia's SDR look.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// What differs from Theia's look, for a file name, as the Python
    /// plugin named them: "reinhard luminance nofade".
    pub fn changes(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if self.curve != Curve::Hable {
            parts.push(self.curve.name().to_owned());
        }
        if self.drive != Drive::Mean {
            parts.push(self.drive.name().to_owned());
        }
        if self.drive != Drive::Channels {
            if self.fade_strength <= 0.0 {
                parts.push("nofade".to_owned());
            } else {
                if self.fade_strength != SDR_LOOK_FADE_STRENGTH {
                    parts.push(format!("fade{}", self.fade_strength));
                }
                if self.fade_start != SDR_LOOK_FADE_START {
                    parts.push(format!("fadestart{}", self.fade_start));
                }
            }
        }
        parts
    }

    /// One pixel, Rec. 2020 light over SDR white, to SDR in Rec. 2020:
    /// each channel from 0 to 1. `peak` is the light that becomes white,
    /// `white` SDR white in nits.
    pub fn apply(&self, light: [f32; 3], peak: f32, white: f32) -> [f32; 3] {
        let light = light.map(|channel| channel.max(0.0));
        let bend = |v: f32| self.curve.apply(v, peak, white);
        let mapped = if self.drive == Drive::Channels {
            light.map(bend)
        } else {
            let driven = self.drive.of(light);
            let ratio = bend(driven) / driven.max(SDR_LOOK_BLACK);
            let scaled = light.map(|channel| channel * ratio);
            if self.fade_strength > 0.0 {
                // Bright colors move toward the curve on each channel,
                // which goes yellow, then white, as SDR does.
                let brightest = scaled[0].max(scaled[1]).max(scaled[2]);
                let fade = (self.fade_strength * (brightest - self.fade_start))
                    .clamp(0.0, 1.0)
                    .powf(SDR_LOOK_FADE_EXPONENT);
                std::array::from_fn(|channel| {
                    scaled[channel] * (1.0 - fade) + bend(light[channel]) * fade
                })
            } else {
                scaled
            }
        };
        mapped.map(|channel| channel.clamp(0.0, 1.0))
    }
}

/// The `quantile` of `values`, between the two nearest as NumPy's
/// `percentile` gives it. Reorders `values`; 0 when there are none.
pub fn quantile(values: &mut [f32], quantile: f64) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let at = quantile.clamp(0.0, 1.0) * (values.len() - 1) as f64;
    let low = at.floor() as usize;
    let (_, &mut below, above) = values.select_nth_unstable_by(low, f32::total_cmp);
    let next = above
        .iter()
        .copied()
        .min_by(f32::total_cmp)
        .unwrap_or(below);
    below + (next - below) * (at - low as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each curve at a peak of 4 and SDR white 203, against the Python
    /// plugin's numbers (step 8d's sdr_jpeg.py, float64).
    #[test]
    fn the_curves_match_the_python_plugin() {
        let at = [0.05_f32, 0.3, 1.0, 2.5, 4.0, 8.0];
        let python: [(Curve, [f32; 6]); 6] = [
            (
                Curve::Hable,
                [0.026_799, 0.152_260, 0.426_647, 0.788_609, 1.0, 1.287_13],
            ),
            (
                Curve::Zonerama,
                [
                    0.047_774, 0.241_724, 0.554_485, 0.812_551, 0.906_056, 0.980_075,
                ],
            ),
            (
                Curve::Reinhard,
                [0.059_524, 0.288_462, 0.625, 0.892_857, 1.0, 1.111_111],
            ),
            (
                Curve::Mobius,
                [0.05, 0.3, 0.686_567, 0.920_022, 1.0, 1.076_294],
            ),
            (Curve::Bt2390, [0.05, 0.3, 0.809_355, 0.991_527, 1.0, 1.0]),
            (
                Curve::Aces,
                [
                    0.026_532, 0.325_907, 0.726_121, 0.902_592, 0.950_815, 0.991_718,
                ],
            ),
        ];
        for (curve, expected) in python {
            for (v, expected) in at.into_iter().zip(expected) {
                let got = curve.apply(v, 4.0, 203.0);
                assert!(
                    (got - expected).abs() < 2e-4,
                    "{} at {v}: {got}, Python {expected}",
                    curve.name()
                );
            }
        }
    }

    #[test]
    fn the_default_look_is_theia_s() {
        let look = theia_core::color::SdrLook::new(4.0);
        for light in [[0.2, 0.5, 0.1], [3.0, 1.0, 0.2], [9.0, 8.0, 7.5], [0.0; 3]] {
            let ours = Look::default().apply(light, 4.0, 203.0);
            let core = look.apply_rec2020(light);
            for (a, b) in ours.iter().zip(core) {
                assert!((a - b).abs() < 1e-5, "{light:?}: {ours:?} and {core:?}");
            }
        }
        assert!(Look::default().is_default());
        assert!(Look::default().changes().is_empty());
    }

    #[test]
    fn changes_name_what_differs() {
        let look = Look {
            curve: Curve::Reinhard,
            drive: Drive::Luminance,
            fade_strength: 0.0,
            ..Look::default()
        };
        assert_eq!(look.changes(), ["reinhard", "luminance", "nofade"]);
        let look = Look {
            fade_strength: 0.5,
            fade_start: 0.1,
            ..Look::default()
        };
        assert_eq!(look.changes(), ["fade0.5", "fadestart0.1"]);
        // Each channel on its own has no fade to name.
        let look = Look {
            drive: Drive::Channels,
            fade_strength: 0.0,
            ..Look::default()
        };
        assert_eq!(look.changes(), ["channels"]);
        for curve in Curve::ALL {
            assert_eq!(Curve::from_name(curve.name()), Some(curve));
        }
        for drive in Drive::ALL {
            assert_eq!(Drive::from_name(drive.name()), Some(drive));
        }
    }

    #[test]
    fn quantiles_interpolate_as_numpy_does() {
        let mut values: Vec<f32> = (0..=10).rev().map(|i| i as f32).collect();
        assert_eq!(quantile(&mut values, 0.5), 5.0);
        assert_eq!(quantile(&mut values, 0.999), 9.99);
        assert_eq!(quantile(&mut values, 1.0), 10.0);
        let mut two = [1.0, 3.0];
        assert_eq!(quantile(&mut two, 0.25), 1.5);
        assert_eq!(quantile(&mut [], 0.5), 0.0);
    }
}
