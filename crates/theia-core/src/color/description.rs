use std::fmt::{Display, Formatter};

use super::gain_map::PixelGain;
use super::matrix::Matrix3;
use super::primaries::Primaries;
use super::sdr_look::SdrLook;
use super::transfer::{Luminance, Transfer};
use super::viewing::{Output, PixelReading, SCRGB_WHITE_NITS, Viewing};

/// Where an image's color description came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorOrigin {
    /// The file describes its color: an ICC profile, CICP or a color chunk.
    Embedded,
    /// The file says nothing, and its format defines a default, such as sRGB
    /// for JPEG. The color is assumed.
    FormatDefault,
    /// The user chose the description in the viewer.
    Override,
    /// Nothing describes the color. Displayed as sRGB.
    Unknown,
}

impl ColorOrigin {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Embedded => "tagged",
            Self::FormatDefault => "assumed, format default",
            Self::Override => "override",
            Self::Unknown => "untagged, shown as sRGB",
        }
    }
}

/// What an image's sample values mean: its primaries, its transfer and where
/// that knowledge came from.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorDescription {
    /// `None` when unknown; displayed as sRGB primaries.
    pub primaries: Option<Primaries>,
    pub transfer: Transfer,
    pub origin: ColorOrigin,
}

impl ColorDescription {
    pub const fn new(primaries: Primaries, transfer: Transfer, origin: ColorOrigin) -> Self {
        Self {
            primaries: Some(primaries),
            transfer,
            origin,
        }
    }

    pub const fn srgb(origin: ColorOrigin) -> Self {
        Self::new(Primaries::SRGB, Transfer::Srgb, origin)
    }

    pub const fn unknown() -> Self {
        Self {
            primaries: None,
            transfer: Transfer::Unknown,
            origin: ColorOrigin::Unknown,
        }
    }

    /// What a file's color metadata says. Primaries that don't describe a
    /// real RGB space are dropped, and a file that says nothing usable is
    /// untagged rather than tagged.
    pub fn embedded(primaries: Option<Primaries>, transfer: Transfer) -> Self {
        let primaries = primaries.filter(Primaries::is_usable);
        if primaries.is_none() && transfer == Transfer::Unknown {
            return Self::unknown();
        }
        Self {
            primaries,
            transfer,
            origin: ColorOrigin::Embedded,
        }
    }

    /// The primaries used for display: the known ones, or sRGB.
    pub fn display_primaries(&self) -> Primaries {
        self.primaries.unwrap_or(Primaries::SRGB)
    }

    pub fn to_scrgb_matrix(&self) -> Matrix3 {
        self.display_primaries().to_scrgb_matrix()
    }

    pub fn luminance_weights(&self) -> [f32; 3] {
        self.display_primaries()
            .luminance_weights()
            .map(|weight| weight as f32)
    }

    pub const fn luminance(&self) -> Luminance {
        self.transfer.luminance()
    }

    /// The transfer stage: encoded values to linear light in the source
    /// primaries, in the units of [`Transfer::decode`].
    pub fn linearize(&self, encoded: [f32; 3]) -> [f32; 3] {
        self.transfer.decode(encoded, self.luminance_weights())
    }

    /// The transfer stage and then a gain map, if the image has one: linear
    /// light in the source primaries.
    pub fn linearize_with_gain(&self, encoded: [f32; 3], gain: Option<PixelGain>) -> [f32; 3] {
        let base = self.linearize(encoded);
        match gain {
            Some(gain) => gain.apply(base),
            None => base,
        }
    }

    /// Encoded values to linear light in sRGB primaries, before any
    /// brightness scaling: the part shared by the display and the inspector.
    fn to_linear_scrgb_primaries(&self, encoded: [f32; 3], gain: Option<PixelGain>) -> [f32; 3] {
        self.to_scrgb_matrix()
            .multiply_vector_f32(self.linearize_with_gain(encoded, gain))
    }

    /// The CPU reference for the image shader: the value written to the
    /// output surface for one encoded sample. The shader mirrors this, and a
    /// test checks that both agree.
    pub fn display(&self, encoded: [f32; 3], viewing: &Viewing, output: Output) -> [f32; 3] {
        self.display_with_gain(encoded, None, viewing, output, None)
    }

    /// [`Self::display`] for a pixel of a gain-map image, and with the
    /// image's SDR look, as [`Viewing::sdr_look`] gives it: then light
    /// above SDR white rolls off toward it instead of clipping.
    pub fn display_with_gain(
        &self,
        encoded: [f32; 3],
        gain: Option<PixelGain>,
        viewing: &Viewing,
        output: Output,
        look: Option<&SdrLook>,
    ) -> [f32; 3] {
        let scale = viewing.display_scale(self.luminance(), output);
        let shown = self
            .to_linear_scrgb_primaries(encoded, gain)
            .map(|channel| channel * scale);
        if let Some(look) = look {
            let white = viewing.sdr_white_output(output);
            return look
                .apply(shown.map(|channel| channel / white))
                .map(|channel| channel * white);
        }
        match viewing.output_limit(output) {
            Some(limit) => shown.map(|channel| channel.clamp(0.0, limit)),
            None => shown,
        }
    }

    /// What the window shows for one sample, in linear scRGB (1.0 is 80
    /// nits), for the inspector: after exposure and SDR preview, and after
    /// an SDR surface clips everything outside black to SDR white. A display
    /// may still clip HDR values above its own peak.
    pub fn on_screen(&self, encoded: [f32; 3], viewing: &Viewing, output: Output) -> [f32; 3] {
        self.on_screen_with_gain(encoded, None, viewing, output, None)
    }

    /// [`Self::on_screen`] for a pixel of a gain-map image, with as much of
    /// the map as the window shows, and with the image's SDR look.
    pub fn on_screen_with_gain(
        &self,
        encoded: [f32; 3],
        gain: Option<PixelGain>,
        viewing: &Viewing,
        output: Output,
        look: Option<&SdrLook>,
    ) -> [f32; 3] {
        let shown = self.display_with_gain(encoded, gain, viewing, Output::ScRgb, look);
        match output {
            Output::ScRgb => shown,
            Output::Sdr => {
                let white = viewing.sdr_white_output(Output::ScRgb);
                shown.map(|channel| channel.clamp(0.0, white))
            }
        }
    }

    /// The source light of one sample for the pixel inspector. Exposure never
    /// changes it. Relative content needs an SDR white to have nits at all,
    /// so its reading depends on `sdr_white_nits`; absolute content ignores it.
    pub fn read(&self, encoded: [f32; 3], sdr_white_nits: f32) -> PixelReading {
        self.read_with_gain(encoded, None, sdr_white_nits)
    }

    /// [`Self::read`] for a pixel of a gain-map image. The inspector reads
    /// the HDR rendition in full, so `gain` has the map's HDR weight.
    pub fn read_with_gain(
        &self,
        encoded: [f32; 3],
        gain: Option<PixelGain>,
        sdr_white_nits: f32,
    ) -> PixelReading {
        let unit_nits = self.luminance().unit_nits(sdr_white_nits);
        let linear_scrgb = self
            .to_linear_scrgb_primaries(encoded, gain)
            .map(|channel| channel * unit_nits / SCRGB_WHITE_NITS);
        let weights = Primaries::SRGB.luminance_weights();
        let nits = SCRGB_WHITE_NITS
            * linear_scrgb
                .iter()
                .zip(weights)
                .map(|(channel, weight)| channel * weight as f32)
                .sum::<f32>();
        PixelReading {
            encoded,
            linear_scrgb,
            nits,
            sdr_white_fraction: nits / sdr_white_nits,
        }
    }
}

impl Display for ColorDescription {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        let primaries = match self.primaries {
            Some(primaries) => primaries.name().unwrap_or("custom primaries"),
            None => "unknown primaries",
        };
        write!(
            formatter,
            "{primaries}, {} ({})",
            self.transfer,
            self.origin.label()
        )
    }
}

/// Named spaces the user can force on an image in the viewer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfilePreset {
    Srgb,
    DisplayP3,
    AdobeRgb,
    Rec2020,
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

    /// What the user sees when forcing this preset on an image. The preset
    /// replaces the primaries and the curve of SDR content, but PQ, HLG and
    /// linear scRGB keep their curve: no preset offers one, and an SDR curve
    /// would show HDR content as SDR.
    pub fn apply_to(self, image: &ColorDescription) -> ColorDescription {
        let preset = self.description();
        match image.transfer {
            Transfer::Pq | Transfer::Hlg | Transfer::LinearScrgb => ColorDescription {
                transfer: image.transfer.clone(),
                ..preset
            },
            _ => preset,
        }
    }

    pub const fn description(self) -> ColorDescription {
        let (primaries, transfer) = match self {
            Self::Srgb => (Primaries::SRGB, Transfer::Srgb),
            Self::DisplayP3 => (Primaries::DISPLAY_P3, Transfer::Srgb),
            Self::AdobeRgb => (
                Primaries::ADOBE_RGB,
                Transfer::Gamma(Transfer::ADOBE_RGB_GAMMA),
            ),
            Self::Rec2020 => (Primaries::REC2020, Transfer::Bt709),
        };
        ColorDescription::new(primaries, transfer, ColorOrigin::Override)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::SdrHighlights;

    fn pq_code(nits: f32) -> f32 {
        let y = (nits / 10_000.0).powf(2610.0 / 16384.0);
        ((0.835_937_5 + 18.851_562 * y) / (1.0 + 18.6875 * y)).powf(78.843_75)
    }

    #[test]
    fn pq_gray_reads_its_encoded_nits() {
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        for nits in [1.0, 100.0, 203.0, 1000.0, 4000.0] {
            let reading = color.read([pq_code(nits); 3], 203.0);
            assert!(
                (reading.nits - nits).abs() / nits < 1.0e-3,
                "{nits}: {}",
                reading.nits
            );
            // A different SDR white does not change absolute content.
            assert_eq!(color.read([pq_code(nits); 3], 480.0).nits, reading.nits);
        }
    }

    #[test]
    fn absolute_content_displays_at_encoded_luminance() {
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let viewing = Viewing {
            sdr_white_nits: 300.0,
            ..Viewing::default()
        };
        let shown = color.display([pq_code(1000.0); 3], &viewing, Output::ScRgb);
        assert!(
            shown
                .iter()
                .all(|value| (value * 80.0 - 1000.0).abs() < 1.0)
        );

        let brighter = Viewing {
            exposure_stops: 1.0,
            ..viewing
        };
        let shown = color.display([pq_code(1000.0); 3], &brighter, Output::ScRgb);
        assert!(
            shown
                .iter()
                .all(|value| (value * 80.0 - 2000.0).abs() < 2.0)
        );
    }

    #[test]
    fn sdr_white_lands_on_the_chosen_level() {
        let color = ColorDescription::srgb(ColorOrigin::FormatDefault);
        let viewing = Viewing {
            sdr_white_nits: 240.0,
            ..Viewing::default()
        };
        let shown = color.display([1.0; 3], &viewing, Output::ScRgb);
        assert!(
            shown
                .iter()
                .all(|value| (value * 80.0 - 240.0).abs() < 1.0e-3)
        );
        let reading = color.read([1.0; 3], 240.0);
        assert!((reading.nits - 240.0).abs() < 1.0e-3);
        assert!((reading.sdr_white_fraction - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn sdr_surface_puts_sdr_white_at_one() {
        let viewing = Viewing {
            sdr_white_nits: 200.0,
            ..Viewing::default()
        };
        let sdr = ColorDescription::srgb(ColorOrigin::Embedded);
        assert!(
            sdr.display([1.0; 3], &viewing, Output::Sdr)
                .iter()
                .all(|value| (value - 1.0).abs() < 1.0e-6)
        );

        let scrgb = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        );
        // 400 nits on a surface whose 1.0 is 200 nits.
        let shown = scrgb.display([5.0; 3], &viewing, Output::Sdr);
        assert!(shown.iter().all(|value| (value - 2.0).abs() < 1.0e-6));
    }

    #[test]
    fn the_sdr_look_rolls_highlights_off_in_either_output() {
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let viewing = Viewing {
            sdr_preview: true,
            ..Viewing::default()
        };
        let look = viewing
            .sdr_look(Output::ScRgb, true, Some(2000.0))
            .expect("tone curve is the default");
        // 400 nits is below the 800-nit white, so it stays below SDR white,
        // where clipping would make it white.
        let grey = [pq_code(400.0); 3];
        let scrgb = pq.display_with_gain(grey, None, &viewing, Output::ScRgb, Some(&look));
        let white = 203.0 / SCRGB_WHITE_NITS;
        assert!(
            scrgb
                .iter()
                .all(|channel| *channel > 0.5 * white && *channel < 0.9 * white)
        );
        // An SDR surface shows the same, in its own units.
        let sdr = pq.display_with_gain(grey, None, &viewing, Output::Sdr, Some(&look));
        for channel in 0..3 {
            assert!((sdr[channel] * white - scrgb[channel]).abs() < 1.0e-5);
        }
        assert_eq!(
            pq.on_screen_with_gain(grey, None, &viewing, Output::Sdr, Some(&look)),
            scrgb
        );
        // 1000 nits is past the white.
        let bright = pq.display_with_gain(
            [pq_code(1000.0); 3],
            None,
            &viewing,
            Output::Sdr,
            Some(&look),
        );
        assert!(bright.iter().all(|channel| (channel - 1.0).abs() < 1.0e-5));
    }

    #[test]
    fn the_sdr_look_applies_only_to_hdr_light_in_sdr() {
        let viewing = Viewing::default();
        // HDR output, no preview: nothing to tone-map.
        assert_eq!(viewing.sdr_look(Output::ScRgb, true, Some(1000.0)), None);
        // An SDR display tone-maps HDR images, but not SDR ones.
        assert!(viewing.sdr_look(Output::Sdr, true, Some(1000.0)).is_some());
        assert_eq!(viewing.sdr_look(Output::Sdr, false, Some(1000.0)), None);
        // Until the statistics arrive, highlights clip.
        assert_eq!(viewing.sdr_look(Output::Sdr, true, None), None);
        let clip = Viewing {
            sdr_highlights: SdrHighlights::Clip,
            sdr_preview: true,
            ..viewing
        };
        assert_eq!(clip.sdr_look(Output::ScRgb, true, Some(1000.0)), None);
        assert!(Transfer::Pq.is_hdr() && Transfer::Hlg.is_hdr() && Transfer::LinearScrgb.is_hdr());
        assert!(!Transfer::Srgb.is_hdr() && !Transfer::Bt709.is_hdr());
    }

    #[test]
    fn sdr_preview_limits_output_to_sdr_white() {
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let viewing = Viewing {
            sdr_white_nits: 200.0,
            sdr_preview: true,
            ..Viewing::default()
        };
        // 1000 nits stops at 200 nits: 2.5 in scRGB, 1.0 on an SDR surface.
        let shown = pq.display([pq_code(1000.0); 3], &viewing, Output::ScRgb);
        assert!(shown.iter().all(|value| (value - 2.5).abs() < 1.0e-6));
        let shown = pq.display([pq_code(1000.0); 3], &viewing, Output::Sdr);
        assert!(shown.iter().all(|value| (value - 1.0).abs() < 1.0e-6));
        // Colors outside sRGB lose their negative channels.
        let scrgb = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        );
        assert_eq!(
            scrgb.display([-0.5, 0.5, 1.0], &viewing, Output::ScRgb),
            [0.0, 0.5, 1.0]
        );
        // Without the preview nothing is limited.
        let open = Viewing {
            sdr_preview: false,
            ..viewing
        };
        assert_eq!(
            scrgb.display([-0.5, 0.5, 4.0], &open, Output::ScRgb),
            [-0.5, 0.5, 4.0]
        );
    }

    #[test]
    fn on_screen_is_scrgb_as_the_output_shows_it() {
        let scrgb = ColorDescription::new(
            Primaries::SRGB,
            Transfer::LinearScrgb,
            ColorOrigin::Embedded,
        );
        let viewing = Viewing {
            sdr_white_nits: 160.0,
            exposure_stops: 1.0,
            ..Viewing::default()
        };
        let encoded = [-0.25, 0.5, 3.0];
        // HDR output: exposure only.
        assert_eq!(
            scrgb.on_screen(encoded, &viewing, Output::ScRgb),
            [-0.5, 1.0, 6.0]
        );
        // SDR output clips at SDR white, 2.0 in scRGB.
        assert_eq!(
            scrgb.on_screen(encoded, &viewing, Output::Sdr),
            [0.0, 1.0, 2.0]
        );
    }

    #[test]
    fn untagged_images_display_as_srgb() {
        let viewing = Viewing::default();
        let encoded = [0.2, 0.5, 0.8];
        assert_eq!(
            ColorDescription::unknown().display(encoded, &viewing, Output::ScRgb),
            ColorDescription::srgb(ColorOrigin::Embedded).display(encoded, &viewing, Output::ScRgb)
        );
    }

    #[test]
    fn overrides_keep_hdr_curves() {
        let pq = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        let shown = ProfilePreset::DisplayP3.apply_to(&pq);
        assert_eq!(shown.primaries, Some(Primaries::DISPLAY_P3));
        assert_eq!(shown.transfer, Transfer::Pq);
        assert_eq!(shown.origin, ColorOrigin::Override);

        let sdr = ColorDescription::srgb(ColorOrigin::FormatDefault);
        assert_eq!(
            ProfilePreset::AdobeRgb.apply_to(&sdr),
            ProfilePreset::AdobeRgb.description()
        );
    }

    #[test]
    fn embedded_drops_unusable_primaries() {
        let same = crate::color::Chromaticity { x: 0.3, y: 0.3 };
        let broken = Primaries::new(same, same, same, same);
        assert_eq!(
            ColorDescription::embedded(Some(broken), Transfer::Unknown),
            ColorDescription::unknown()
        );
        let gamma = ColorDescription::embedded(Some(broken), Transfer::Gamma(2.2));
        assert_eq!(gamma.primaries, None);
        assert_eq!(gamma.origin, ColorOrigin::Embedded);
    }

    #[test]
    fn description_names_space_transfer_and_origin() {
        let color = ColorDescription::new(Primaries::REC2020, Transfer::Pq, ColorOrigin::Embedded);
        assert_eq!(color.to_string(), "Rec.2020, PQ (tagged)");
        assert_eq!(
            ColorDescription::unknown().to_string(),
            "unknown primaries, unknown (untagged, shown as sRGB)"
        );
    }
}
