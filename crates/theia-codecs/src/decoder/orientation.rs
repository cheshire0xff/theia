//! Turning pictures upright: AVIF's `irot` and `imir` boxes and EXIF's
//! Orientation say how a file's picture lies.
//!
//! Adapted from the orientation code of `input/mod.rs` in hdrshot-core
//! 2.5.0 (https://github.com/snaketech-tu/hdrshot), licensed under the
//! Apache License, Version 2.0; see LICENSE-APACHE in the `avif`
//! directory. Changed for Theia: it reads from a slice, and knows EXIF's
//! numbers.

use rayon::prelude::*;

use super::Samples;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Orientation {
    /// Quarter turns clockwise, after mirroring.
    pub turns: u8,
    /// Left and right swapped.
    pub mirror: bool,
}

impl Orientation {
    pub const UPRIGHT: Self = Self {
        turns: 0,
        mirror: false,
    };

    /// EXIF's Orientation, 1 to 8. Any other number is upright.
    pub fn from_exif(value: u32) -> Self {
        let (mirror, turns) = match value {
            2 => (true, 0),
            3 => (false, 2),
            4 => (true, 2),
            5 => (true, 3),
            6 => (false, 1),
            7 => (true, 1),
            8 => (false, 3),
            _ => (false, 0),
        };
        Self { turns, mirror }
    }

    pub fn is_upright(self) -> bool {
        self == Self::UPRIGHT
    }

    /// A `width` by `height` picture's size once it is upright.
    pub fn size(self, width: u32, height: u32) -> (u32, u32) {
        if self.turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Turns a `width` by `height` picture upright, into one of
    /// [`Self::size`].
    pub fn apply<T: Copy + Send + Sync>(self, pixels: &[T], width: u32, height: u32) -> Vec<T> {
        let (w, h) = (width as usize, height as usize);
        let (out_w, out_h) = self.size(width, height);
        let (out_w, out_h) = (out_w as usize, out_h as usize);
        (0..out_w * out_h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % out_w, i / out_w);
                // Undo the turn, then the mirror.
                let (sx, sy) = match self.turns {
                    1 => (y, h - 1 - x),
                    2 => (w - 1 - x, h - 1 - y),
                    3 => (w - 1 - y, x),
                    _ => (x, y),
                };
                let sx = if self.mirror { w - 1 - sx } else { sx };
                pixels[sy * w + sx]
            })
            .collect()
    }

    /// [`Self::apply`] for RGBA samples.
    pub fn apply_to_samples(self, samples: Samples, width: u32, height: u32) -> Samples {
        fn turned<T: Copy + Send + Sync>(
            orientation: Orientation,
            values: &[T],
            width: u32,
            height: u32,
        ) -> Vec<T> {
            orientation
                .apply(values.as_chunks::<4>().0, width, height)
                .into_flattened()
        }
        match samples {
            Samples::U8(values) => Samples::U8(turned(self, &values, width, height)),
            Samples::U16(values) => Samples::U16(turned(self, &values, width, height)),
            Samples::F16(values) => Samples::F16(turned(self, &values, width, height)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_swaps_dimensions() {
        // 3 wide, 2 high, turned clockwise.
        let turn = Orientation::from_exif(6);
        assert_eq!(turn.size(3, 2), (2, 3));
        assert_eq!(turn.apply(&[1, 2, 3, 4, 5, 6], 3, 2), [4, 1, 5, 2, 6, 3]);
    }

    /// EXIF names each number by where the picture's first row and first
    /// column are when it is upright.
    #[test]
    fn every_exif_orientation_comes_out_upright() {
        // Upright: 1 2 3
        //          4 5 6
        // stored as each number says.
        for (value, stored, width) in [
            (1, [1, 2, 3, 4, 5, 6], 3),
            // First column at the right.
            (2, [3, 2, 1, 6, 5, 4], 3),
            // First row at the bottom, first column at the right.
            (3, [6, 5, 4, 3, 2, 1], 3),
            // First row at the bottom.
            (4, [4, 5, 6, 1, 2, 3], 3),
            // Rows are the upright picture's columns: from the left, from
            // the top.
            (5, [1, 4, 2, 5, 3, 6], 2),
            // From the right side: the first stored row is the last column.
            (6, [3, 6, 2, 5, 1, 4], 2),
            (7, [6, 3, 5, 2, 4, 1], 2),
            // From the left side: the first stored row is the first
            // column, from the bottom.
            (8, [4, 1, 5, 2, 6, 3], 2),
        ] {
            let orientation = Orientation::from_exif(value);
            let height = 6 / width;
            assert_eq!(orientation.size(width, height), (3, 2), "{value}");
            assert_eq!(
                orientation.apply(&stored, width, height),
                [1, 2, 3, 4, 5, 6],
                "{value}"
            );
        }
        assert!(Orientation::from_exif(0).is_upright());
        assert!(Orientation::from_exif(9).is_upright());
    }
}
