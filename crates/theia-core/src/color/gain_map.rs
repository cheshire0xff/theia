//! Gain maps (FR-1.7): a second image that says how much brighter each
//! pixel of the base image is in another rendition of the picture, as in
//! Ultra HDR JPEGs. ISO 21496-1 and Ultra HDR's `hdrgm` XMP describe it with
//! the same numbers, held here.
//!
//! The light is relative: 1.0 is SDR white, in the base image's primaries.

/// What turns a gain map's values into brightness factors. Gains are in
/// stops (base-2 logs), one value per channel; a one-channel map has the
/// same value in all three.
#[derive(Clone, Debug, PartialEq)]
pub struct GainMapParams {
    /// The gain at a map value of 0 and at 1.
    pub min_stops: [f32; 3],
    pub max_stops: [f32; 3],
    /// The map's encoding gamma: a value v stands for v^(1/gamma) of the
    /// way from the least gain to the most.
    pub gamma: [f32; 3],
    /// Added to the base before the gain and taken away after it, so black
    /// needs no endless gain.
    pub offset_base: [f32; 3],
    pub offset_alternate: [f32; 3],
    /// The headroom, in stops above SDR white, that the base rendition is
    /// made for (0 for an SDR base), and the one the other rendition needs
    /// to show in full.
    pub base_headroom: f32,
    pub alternate_headroom: f32,
}

impl GainMapParams {
    /// Whether the base is the SDR picture and the map brightens it, as in
    /// every Ultra HDR JPEG. Otherwise the base is already HDR.
    pub fn base_is_sdr(&self) -> bool {
        self.alternate_headroom > self.base_headroom
    }

    /// How much of the map applies on a display with `headroom` stops above
    /// SDR white: 0 shows the base, 1 the other rendition. ISO 21496-1
    /// moves between the two renditions' headrooms in stops, and every
    /// pixel's gain is scaled by the same share.
    pub fn weight(&self, headroom: f32) -> f32 {
        let span = self.alternate_headroom - self.base_headroom;
        if span == 0.0 {
            return 0.0;
        }
        ((headroom - self.base_headroom) / span).clamp(0.0, 1.0)
    }

    /// The weight that shows the HDR rendition in full: all of the map over
    /// an SDR base, none of it over an HDR one.
    pub fn hdr_weight(&self) -> f32 {
        if self.base_is_sdr() { 1.0 } else { 0.0 }
    }

    /// The most the map brightens any channel, in stops.
    pub fn max_gain_stops(&self) -> f32 {
        (0..3)
            .map(|channel| self.min_stops[channel].max(self.max_stops[channel]))
            .fold(0.0, f32::max)
    }

    /// The light of one pixel. `base` is the base image's linear light,
    /// `map` the map's values there as stored (0 to 1), and `weight` how
    /// much of the map applies. A weight of 0 gives back the base as it is.
    /// Light below 0 is clipped: the offsets let black take a gain, and a
    /// map value rounded below black's gives a sliver of negative light,
    /// which would read as a color outside the gamut. The shader mirrors
    /// this.
    pub fn apply(&self, base: [f32; 3], map: [f32; 3], weight: f32) -> [f32; 3] {
        if weight <= 0.0 {
            return base;
        }
        std::array::from_fn(|channel| {
            let share = map[channel].clamp(0.0, 1.0).powf(1.0 / self.gamma[channel]);
            let stops = self.min_stops[channel]
                + (self.max_stops[channel] - self.min_stops[channel]) * share;
            ((base[channel] + self.offset_base[channel]) * (stops * weight).exp2()
                - self.offset_alternate[channel])
                .max(0.0)
        })
    }
}

/// A gain map's part in one pixel, for the color reference: its numbers,
/// the map's values at the pixel and how much of it applies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelGain<'a> {
    pub params: &'a GainMapParams,
    pub map: [f32; 3],
    pub weight: f32,
}

impl PixelGain<'_> {
    pub fn apply(&self, base: [f32; 3]) -> [f32; 3] {
        self.params.apply(base, self.map, self.weight)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// hdrshot's parameters for the HDR chart: one channel, gamma 1, and the
    /// most gain needed only at 5.6 stops of headroom.
    pub(crate) fn chart() -> GainMapParams {
        GainMapParams {
            min_stops: [-0.015775; 3],
            max_stops: [5.600466; 3],
            gamma: [1.0; 3],
            offset_base: [1.0 / 64.0; 3],
            offset_alternate: [1.0 / 64.0; 3],
            base_headroom: 0.0,
            alternate_headroom: 5.600466,
        }
    }

    #[test]
    fn full_weight_restores_the_most_gain() {
        let params = GainMapParams {
            offset_base: [0.0; 3],
            offset_alternate: [0.0; 3],
            min_stops: [0.0; 3],
            max_stops: [3.0; 3],
            ..chart()
        };
        assert_eq!(params.apply([0.5; 3], [1.0; 3], 1.0), [4.0; 3]);
        assert_eq!(params.apply([0.5; 3], [0.0; 3], 1.0), [0.5; 3]);
        // Half the weight is half the stops.
        let half = params.apply([0.5; 3], [1.0; 3], 0.5);
        assert!((half[0] - 0.5 * 1.5f32.exp2()).abs() < 1.0e-6);
    }

    #[test]
    fn zero_weight_is_the_base_as_stored() {
        let params = GainMapParams {
            offset_alternate: [0.0; 3],
            ..chart()
        };
        assert_eq!(
            params.apply([0.25, 0.5, 1.0], [1.0; 3], 0.0),
            [0.25, 0.5, 1.0]
        );
    }

    /// The chart's 1000-nit word: an SDR white base and a map value of
    /// 0.408 give 1000 nits at SDR white 203.
    #[test]
    fn chart_word_reaches_1000_nits() {
        let light = chart().apply([1.0; 3], [0.408; 3], 1.0);
        assert!((light[0] * 203.0 - 1000.0).abs() < 10.0, "{light:?}");
    }

    /// The chart's least gain is below 0 stops, so black at a map value
    /// of 0 would come out just below 0, outside the gamut.
    #[test]
    fn black_never_goes_below_zero() {
        assert_eq!(chart().apply([0.0; 3], [0.0; 3], 1.0), [0.0; 3]);
    }

    #[test]
    fn gamma_spreads_the_map() {
        let params = GainMapParams {
            gamma: [0.5; 3],
            offset_base: [0.0; 3],
            offset_alternate: [0.0; 3],
            min_stops: [0.0; 3],
            max_stops: [4.0; 3],
            ..chart()
        };
        // 0.5^(1/0.5) = 0.25 of the way: one stop.
        assert!((params.apply([1.0; 3], [0.5; 3], 1.0)[0] - 2.0).abs() < 1.0e-6);
    }

    #[test]
    fn weight_follows_headroom_in_stops() {
        let params = chart();
        assert_eq!(params.weight(0.0), 0.0);
        assert_eq!(params.weight(-1.0), 0.0);
        assert!((params.weight(2.8002) - 0.5).abs() < 1.0e-4);
        assert_eq!(params.weight(6.0), 1.0);
        assert_eq!(params.hdr_weight(), 1.0);
    }

    /// With the base already HDR, more headroom means less of the map.
    #[test]
    fn hdr_base_weight_runs_the_other_way() {
        let params = GainMapParams {
            base_headroom: 3.0,
            alternate_headroom: 0.0,
            ..chart()
        };
        assert!(!params.base_is_sdr());
        assert_eq!(params.weight(3.0), 0.0);
        assert_eq!(params.weight(0.0), 1.0);
        assert!((params.weight(1.5) - 0.5).abs() < 1.0e-6);
        assert_eq!(params.hdr_weight(), 0.0);
    }

    #[test]
    fn viewing_picks_the_weight() {
        use crate::color::Viewing;
        let params = chart();
        let viewing = Viewing::default();
        // A 1000-nit display at SDR white 203 has 2.3 of the 5.6 stops.
        let weight = viewing.gain_map_weight(&params, Some(1000.0));
        assert!((weight - (1000.0f32 / 203.0).log2() / 5.600466).abs() < 1.0e-5);
        // An SDR surface's peak is SDR white: the SDR rendition.
        assert_eq!(viewing.gain_map_weight(&params, Some(203.0)), 0.0);
        // An unknown peak shows the HDR rendition.
        assert_eq!(viewing.gain_map_weight(&params, None), 1.0);
        let exposed = Viewing {
            exposure_stops: 2.0,
            ..viewing
        };
        assert_eq!(exposed.gain_map_weight(&params, Some(1000.0)), weight);
        let full = Viewing {
            full_gain_map: true,
            ..viewing
        };
        assert_eq!(full.gain_map_weight(&params, Some(1000.0)), 1.0);
        // SDR preview shows the SDR image, unless Full gain map is on: then
        // the HDR picture, tone-mapped or clipped.
        let preview = Viewing {
            sdr_preview: true,
            ..viewing
        };
        assert_eq!(preview.gain_map_weight(&params, Some(1000.0)), 0.0);
        let preview_full = Viewing {
            sdr_preview: true,
            ..full
        };
        assert_eq!(preview_full.gain_map_weight(&params, Some(1000.0)), 1.0);
    }

    #[test]
    fn max_gain_is_the_largest_channel() {
        let params = GainMapParams {
            max_stops: [4.23, 4.26, 4.29],
            ..chart()
        };
        assert_eq!(params.max_gain_stops(), 4.29);
    }
}
